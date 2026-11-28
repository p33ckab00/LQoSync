//! Topology reads from the service cache `topology.json`. Reading it starts no router I/O.
//! Filters run before the page cut; a cursor binds the snapshot, the filter, and the offset.
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};
use std::path::Path;
use web_contract::topology::*;

/// The topology part of a broker reply stays under this size. The reply limit is 64 KiB.
pub const BUDGET: usize = 60 * 1024;
/// The service cache grows with the subscriber count: about 400 bytes per subscriber.
const MAX_CACHE: u64 = 64 * 1024 * 1024;
/// Web changes in the summary, newest first.
const HISTORY: usize = 20;
/// The summary keeps this much room for the first conflicts.
const CONFLICT_BUDGET: usize = 8 * 1024;
/// Flow lines, and WAN counts with leaf labels, of the canvas.
const FLOW_BUDGET: usize = 8 * 1024;
const BALANCE_BUDGET: usize = 12 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Read {
    Summary,
    Assignments(PageQuery),
    Observations(PageQuery),
    Subscriber(String),
    /// The subscriber table: rows with their live rates.
    Subscribers(PageQuery),
}

impl Read {
    /// Bounded browser input. Longer values are not IDs that the service writes.
    pub fn valid(&self) -> bool {
        let short = |v: &Option<String>| v.as_ref().is_none_or(|s| s.len() <= 128);
        match self {
            Read::Summary => true,
            Read::Subscriber(id) => !id.is_empty() && id.len() <= 128,
            Read::Assignments(q) | Read::Observations(q) | Read::Subscribers(q) => [
                &q.kind,
                &q.router_id,
                &q.state,
                &q.link,
                &q.plan_id,
                &q.q,
                &q.cursor,
            ]
            .into_iter()
            .all(short),
        }
    }
}

/// The cache, or `None` when it is absent, too large, or another version.
// shortcut: parses the whole file on each read; cache it by mtime if 50k-subscriber reads are slow.
pub fn load(root: &Path) -> Option<TopologyView> {
    let view: TopologyView = crate::overview::read_within(root, CACHE, MAX_CACHE)?;
    (view.version == VERSION && view.updated > 0).then_some(view)
}

pub fn answer(view: &TopologyView, read: &Read) -> TopologyReply {
    match read {
        Read::Summary => TopologyReply::Summary(Box::new(summary(view))),
        Read::Assignments(q) => {
            let rows = view.subscribers.iter().filter(|s| subscriber_matches(s, q));
            match page(view, q, rows) {
                Some(p) => TopologyReply::Assignments(p),
                None => TopologyReply::Expired,
            }
        }
        Read::Observations(q) => {
            let rows = view
                .observations
                .iter()
                .filter(|o| observation_matches(o, q));
            match page(view, q, rows) {
                Some(p) => TopologyReply::Observations(p),
                None => TopologyReply::Expired,
            }
        }
        Read::Subscribers(q) => subscriber_rows(view, None, q, 0),
        Read::Subscriber(id) => match view.subscribers.iter().find(|s| s.id == *id) {
            Some(s) => TopologyReply::Subscriber(Box::new(SubscriberDetail {
                subscriber: s.clone(),
                observations: view
                    .observations
                    .iter()
                    .filter(|o| o.subscriber_id.as_ref() == Some(id))
                    .take(MAX_PAGE)
                    .cloned()
                    .collect(),
            })),
            None => TopologyReply::NotFound,
        },
    }
}

fn size<T: Serialize>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |b| b.len())
}

fn summary(v: &TopologyView) -> TopologySummary {
    let count = |kind: &str| v.observations.iter().filter(|o| o.kind == kind).count() as u64;
    let mut s = TopologySummary {
        updated: v.updated,
        fresh_for: v.fresh_for,
        snapshot_id: v.snapshot_id.clone(),
        registry_revision: v.registry_revision.clone(),
        mode: v.mode.clone(),
        writer: v.writer.clone(),
        enrolled: v.enrolled,
        frontend_initialized: v.frontend_initialized,
        observed: v.observed.clone(),
        output_target: v.output_target.clone(),
        nodes: Vec::new(),
        nodes_truncated: false,
        sources: v.sources.clone(),
        fallback: v.fallback.clone(),
        plans: v.plans.clone(),
        collection: v.collection.clone(),
        conflicts: Vec::new(),
        conflicts_total: v.conflicts.len() as u64,
        subscribers_total: v.subscribers.len() as u64,
        subscribers_active: v.subscribers.iter().filter(|s| s.active.is_some()).count() as u64,
        subscribers_fallback: v
            .subscribers
            .iter()
            .filter(|s| s.active.as_ref().is_some_and(|a| a.fallback))
            .count() as u64,
        ppp_total: count("ppp"),
        dhcp_total: count("dhcp"),
        speed: v.speed.clone(),
        factors: v.factors.clone(),
        allocation: v.allocation.clone(),
        auto_failback: v.auto_failback,
        wan_lists: v.wan_lists.clone(),
        publication: v.publication.clone(),
        history: v.history.iter().take(HISTORY).cloned().collect(),
        layout_revision: v.layout_revision.clone(),
        wan_candidates: v.wan_candidates.clone(),
        layout_direction: v.layout_direction,
        routing_moves: v.routing_moves,
        flows: Vec::new(),
        balance: Vec::new(),
    };
    // Canvas lines first, then the WAN counts of each card; leaf labels only while there is
    // room. The nodes get the rest of the budget.
    let mut room = FLOW_BUDGET;
    for f in &v.flows {
        let n = size(f) + 1;
        if n > room {
            break;
        }
        room -= n;
        s.flows.push(f.clone());
    }
    let mut room = BALANCE_BUDGET;
    for b in &v.balance {
        let mut b = b.clone();
        if size(&b) + 1 > room {
            b.more += b.leaves.len() as u64;
            b.leaves.clear();
        }
        let n = size(&b) + 1;
        if n > room {
            break;
        }
        room -= n;
        s.balance.push(b);
    }
    // Envelope: `{"summary":{...}}`. `size(&s)` includes the canvas lists above.
    let mut used = size(&s) + 16;
    let mut room = CONFLICT_BUDGET;
    for c in &v.conflicts {
        let n = size(c) + 1;
        if n > room {
            break;
        }
        room -= n;
        used += n;
        s.conflicts.push(c.clone());
    }
    for node in &v.nodes {
        let n = size(node) + 1;
        if used + n > BUDGET {
            s.nodes_truncated = true;
            break;
        }
        used += n;
        s.nodes.push(node.clone());
    }
    s
}

fn has(field: &Option<String>, value: &str) -> bool {
    field.as_ref().is_none_or(|f| f == value)
}

fn text(q: &PageQuery, values: &[&str]) -> bool {
    q.q.as_ref().is_none_or(|t| {
        let t = t.to_lowercase();
        values.iter().any(|v| v.to_lowercase().contains(&t))
    })
}

fn observation_matches(o: &Observation, q: &PageQuery) -> bool {
    has(&q.kind, &o.kind)
        && has(&q.router_id, &o.router_id)
        && has(&q.state, &o.state)
        && has(&q.link, &o.link)
        && q.plan_id
            .as_ref()
            .is_none_or(|p| o.plan_id.as_ref() == Some(p))
        && text(
            q,
            &[
                &o.name,
                &o.ipv4,
                &o.mac,
                o.subscriber_id.as_deref().unwrap_or_default(),
            ],
        )
}

fn subscriber_matches(s: &Subscriber, q: &PageQuery) -> bool {
    let state = if s.active.is_some() {
        "active"
    } else {
        "offline"
    };
    let refs: Vec<&str> = s
        .identities
        .iter()
        .map(|i| i.account_ref.as_str())
        .collect();
    has(&q.state, state)
        && q.plan_id
            .as_ref()
            .is_none_or(|p| s.plan_id.as_ref() == Some(p))
        && q.router_id
            .as_ref()
            .is_none_or(|r| s.identities.iter().any(|i| i.router_id == *r))
        && q.kind
            .as_ref()
            .is_none_or(|k| s.identities.iter().any(|i| i.kind == *k))
        && text(q, &[&[s.id.as_str()][..], &refs].concat())
}

/// One page of the subscriber table. The live rate is the sum of the LibreQoS host rates of the
/// subscriber addresses, only from a fresh sample.
pub fn subscriber_rows(
    view: &TopologyView,
    telemetry: Option<&crate::throughput::Telemetry>,
    q: &PageQuery,
    now: u64,
) -> TopologyReply {
    let telemetry = telemetry.filter(|t| t.version == 1 && crate::throughput::fresh(t, now));
    // One pass over the observations and the hosts for each request, not one for each row.
    let mut linked: std::collections::HashMap<&str, Vec<&Observation>> =
        std::collections::HashMap::new();
    for o in &view.observations {
        if let Some(id) = &o.subscriber_id {
            linked.entry(id.as_str()).or_default().push(o);
        }
    }
    let mut rates: std::collections::HashMap<std::net::IpAddr, [u64; 2]> =
        std::collections::HashMap::new();
    for (ip, r) in telemetry
        .iter()
        .flat_map(|t| t.hosts.values())
        .flat_map(|h| h.iter())
    {
        let sum = rates.entry(*ip).or_default();
        sum[0] += crate::throughput::bps(r.down_mbps);
        sum[1] += crate::throughput::bps(r.up_mbps);
    }
    let rows: Vec<SubscriberRow> = view
        .subscribers
        .iter()
        .filter(|s| {
            q.kind
                .as_ref()
                .is_none_or(|k| s.identities.iter().any(|i| i.kind == *k))
        })
        .map(|s| {
            row(
                s,
                linked.get(s.id.as_str()).map_or(&[][..], Vec::as_slice),
                &rates,
            )
        })
        .filter(|r| {
            let state = match q.state.as_deref() {
                None => true,
                Some("fallback") => r.fallback,
                Some(state) => r.state == state,
            };
            let mut words = vec![r.id.as_str(), r.name.as_str()];
            words.extend(r.ips.iter().map(String::as_str));
            words.extend(r.macs.iter().map(String::as_str));
            state && text(q, &words)
        })
        .collect();
    match page(view, q, rows.iter()) {
        Some(p) => TopologyReply::Subscribers(p),
        None => TopologyReply::Expired,
    }
}

fn row(
    s: &Subscriber,
    linked: &[&Observation],
    rates: &std::collections::HashMap<std::net::IpAddr, [u64; 2]>,
) -> SubscriberRow {
    let first = s.identities.first();
    let name = linked.first().map(|o| o.name.clone()).unwrap_or_else(|| {
        first
            .map(|i| {
                i.account_ref
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_string()
            })
            .unwrap_or_else(|| s.id.clone())
    });
    let mut macs: Vec<String> = Vec::new();
    for o in linked {
        if !o.mac.is_empty() && !macs.contains(&o.mac) {
            macs.push(o.mac.clone());
        }
    }
    let ips = s.active.as_ref().map_or(Vec::new(), |a| a.ips.clone());
    let found: Vec<[u64; 2]> = ips
        .iter()
        .filter_map(|ip| ip.parse::<std::net::IpAddr>().ok())
        .filter_map(|ip| rates.get(&ip).copied())
        .collect();
    let live_bps =
        (!found.is_empty()).then(|| found.iter().fold([0, 0], |[d, u], r| [d + r[0], u + r[1]]));
    SubscriberRow {
        id: s.id.clone(),
        name,
        kind: first.map(|i| i.kind.clone()).unwrap_or_default(),
        router_id: first.map(|i| i.router_id.clone()),
        ips,
        macs,
        node: s.active.as_ref().map(|a| a.node.clone()),
        wan: s.active.as_ref().and_then(|a| a.wan.clone()),
        pin: s.pin.clone(),
        plan_id: s.plan_id.clone(),
        max_mbps: s.active.as_ref().map(|a| a.max_mbps),
        state: if s.active.is_some() {
            "online"
        } else {
            "offline"
        }
        .into(),
        fallback: s.active.as_ref().is_some_and(|a| a.fallback),
        live_bps,
        speed: s.active.as_ref().and_then(|a| a.speed.clone()),
        wan_reason: s.active.as_ref().and_then(|a| a.wan_reason.clone()),
    }
}

/// The filter without its cursor, as a short stable digest.
fn filter_digest(q: &PageQuery) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    PageQuery {
        cursor: None,
        ..q.clone()
    }
    .hash(&mut h);
    h.finish()
}

/// One page in service order. `None`: the cursor belongs to another snapshot or filter.
fn page<'a, T: Serialize + Clone + 'a>(
    view: &TopologyView,
    q: &PageQuery,
    rows: impl Iterator<Item = &'a T>,
) -> Option<Page<T>> {
    let digest = filter_digest(q);
    let start = match &q.cursor {
        None => 0,
        Some(c) => {
            let mut parts = c.rsplitn(3, '~');
            let offset: usize = parts.next()?.parse().ok()?;
            let filter = u64::from_str_radix(parts.next()?, 16).ok()?;
            (parts.next()? == view.snapshot_id && filter == digest).then_some(offset)?
        }
    };
    let rows: Vec<&T> = rows.collect();
    let mut out = Page {
        snapshot_id: view.snapshot_id.clone(),
        total: rows.len() as u64,
        items: Vec::new(),
        next_cursor: None,
    };
    // Envelope, snapshot ID, and the longest cursor.
    let mut used = size(&out) + 2 * view.snapshot_id.len() + 64;
    for (i, row) in rows.iter().enumerate().skip(start) {
        let n = size(row) + 1;
        if out.items.len() == MAX_PAGE || used + n > BUDGET {
            out.next_cursor = Some(format!("{}~{digest:016x}~{i}", view.snapshot_id));
            break;
        }
        used += n;
        out.items.push((*row).clone());
    }
    Some(out)
}

#[cfg(test)]
mod observation_filter_tests {
    use super::*;

    fn row() -> Observation {
        Observation {
            router_id: "router-a".into(),
            router: "Access A".into(),
            kind: "dhcp".into(),
            name: "account-a".into(),
            ipv4: "192.0.2.42".into(),
            mac: "AA:BB:CC:00:00:42".into(),
            state: "bound".into(),
            link: "verified".into(),
            subscriber_id: Some("sub-a".into()),
            plan_id: Some("plan-a".into()),
            pin: None,
            node: None,
        }
    }

    #[test]
    fn source_observations_search_endpoint_and_mac_without_changing_identity() {
        let o = row();
        for query in ["192.0.2.42", "aa:bb:cc", "account-a", "sub-a"] {
            assert!(
                observation_matches(
                    &o,
                    &PageQuery {
                        q: Some(query.into()),
                        ..Default::default()
                    }
                ),
                "query {query}"
            );
        }
        assert!(!observation_matches(
            &o,
            &PageQuery {
                q: Some("192.0.2.43".into()),
                ..Default::default()
            }
        ));
        assert_eq!(o.subscriber_id.as_deref(), Some("sub-a"));
    }

    #[test]
    fn source_observations_filter_plan_before_pagination() {
        let o = row();
        let q = |id: &str| PageQuery {
            plan_id: Some(id.into()),
            ..Default::default()
        };
        assert!(observation_matches(&o, &q("plan-a")));
        assert!(!observation_matches(&o, &q("plan-b")));
        let unlinked = Observation {
            plan_id: None,
            subscriber_id: None,
            link: "none".into(),
            ..o
        };
        assert!(!observation_matches(&unlinked, &q("plan-a")));
    }
}

#[cfg(test)]
mod status_field_tests {
    use super::*;
    use serde_json::json;

    /// A topology view as the service wrote it before `restored` and `output_target` existed.
    fn old_view() -> TopologyView {
        serde_json::from_value(json!({
            "version": 1, "updated": 1, "fresh_for": 60, "snapshot_id": "s",
            "registry_revision": "2", "mode": "apply", "writer": "topology", "enrolled": true,
            "observed": {"revision": "2", "collected_at": 1, "generation": 1, "state": "ok", "stale": false},
            "nodes": [], "sources": [], "plans": [], "observations": [], "collection": [],
            "conflicts": [], "subscribers": []
        }))
        .unwrap()
    }

    #[test]
    fn an_older_view_without_the_new_fields_still_parses() {
        let v = old_view();
        assert_eq!(v.output_target, None);
        assert!(!v.observed.unwrap().restored);
    }

    #[test]
    fn the_summary_names_the_output_target() {
        let mut v = old_view();
        v.output_target = Some("v3_pair".into());
        assert_eq!(summary(&v).output_target.as_deref(), Some("v3_pair"));
    }
}

#[cfg(test)]
mod subscriber_row_tests {
    use super::*;
    use crate::throughput::Telemetry;
    use serde_json::json;

    /// The four subscribers of the browser fixture and their observations.
    fn view() -> TopologyView {
        let ident = |kind: &str, r: &str| json!({"router_id": "lq3-a1", "source_id": format!("src-{kind}"), "kind": kind, "account_ref": r});
        let active = |node: &str, ip: &str, wan: &str| json!({"node": node, "ips": [ip], "min_mbps": [10.0, 5.0], "max_mbps": [100.0, 50.0], "fallback": false, "wan": wan});
        let obs = |kind: &str, name: &str, ip: &str, mac: &str, state: &str, sub: Option<&str>| json!({"router_id": "lq3-a1", "router": "Access-01", "kind": kind, "name": name, "ipv4": ip, "mac": mac, "state": state, "link": if sub.is_some() {"verified"} else {"none"}, "subscriber_id": sub});
        serde_json::from_value(json!({
            "version": 1, "updated": 1, "fresh_for": 60, "snapshot_id": "s",
            "registry_revision": "2", "mode": "apply", "writer": "topology", "enrolled": true,
            "nodes": [], "sources": [], "plans": [], "collection": [], "conflicts": [],
            "subscribers": [
                {"id": "sub-02", "identities": [ident("ppp", "ppp-name/v1/account-02"), ident("dhcp", "dhcp-mac/v1/02:00:00:00:00:02")], "plan_id": "plan-100", "pin": null, "assignment": null, "active": active("ppp-north", "192.0.2.12", "wan-north")},
                {"id": "sub-03", "identities": [ident("ppp", "ppp-name/v1/account-03")], "plan_id": "plan-100", "pin": "wan-south", "assignment": null, "active": active("ppp-north", "192.0.2.13", "wan-north")},
                {"id": "sub-04", "identities": [ident("ppp", "ppp-name/v1/account-04")], "plan_id": "plan-100", "pin": "wan-north", "assignment": null, "active": null},
                {"id": "sub-06", "identities": [ident("dhcp", "dhcp-mac/v1/02:00:00:00:00:06")], "plan_id": "plan-100", "pin": null, "assignment": null, "active": active("dhcp-south", "192.0.2.16", "wan-south")}
            ],
            "observations": [
                obs("ppp", "account-02", "192.0.2.12", "", "online", Some("sub-02")),
                obs("ppp", "account-03", "192.0.2.13", "", "online", Some("sub-03")),
                obs("ppp", "account-04", "", "", "offline", Some("sub-04")),
                obs("dhcp", "client-02", "192.0.2.22", "02:00:00:00:00:02", "bound", Some("sub-02")),
                obs("dhcp", "client-06", "192.0.2.16", "02:00:00:00:00:06", "bound", Some("sub-06")),
                obs("dhcp", "unknown-host", "192.0.2.30", "02:00:00:00:00:30", "bound", None)
            ]
        }))
        .unwrap()
    }

    fn ids(reply: TopologyReply) -> Vec<String> {
        match reply {
            TopologyReply::Subscribers(p) => p.items.into_iter().map(|r| r.id).collect(),
            other => panic!("not a subscriber page: {other:?}"),
        }
    }

    fn rows(view: &TopologyView, t: Option<&Telemetry>, q: PageQuery) -> Vec<SubscriberRow> {
        match subscriber_rows(view, t, &q, 100) {
            TopologyReply::Subscribers(p) => p.items,
            other => panic!("not a subscriber page: {other:?}"),
        }
    }

    fn q(f: impl FnOnce(&mut PageQuery)) -> PageQuery {
        let mut q = PageQuery::default();
        f(&mut q);
        q
    }

    #[test]
    fn subscriber_rows_filter_by_kind_and_list_two_identities_once() {
        let v = view();
        let ppp = q(|q| q.kind = Some("ppp".into()));
        assert_eq!(
            ids(subscriber_rows(&v, None, &ppp, 100)),
            ["sub-02", "sub-03", "sub-04"]
        );
        let dhcp = q(|q| q.kind = Some("dhcp".into()));
        assert_eq!(
            ids(subscriber_rows(&v, None, &dhcp, 100)),
            ["sub-02", "sub-06"]
        );
        let r = &rows(&v, None, ppp)[0];
        assert_eq!(r.name, "account-02");
        assert_eq!(r.kind, "ppp");
        assert_eq!(r.macs, ["02:00:00:00:00:02"]);
        assert_eq!(r.max_mbps, Some([100.0, 50.0]));
        assert_eq!(r.state, "online");
    }

    #[test]
    fn subscriber_rows_find_by_ip_and_mac() {
        let v = view();
        let find = |t: &str| ids(subscriber_rows(&v, None, &q(|q| q.q = Some(t.into())), 100));
        assert_eq!(find("192.0.2.16"), ["sub-06"]);
        assert_eq!(find("02:00:00:00:00:06"), ["sub-06"]);
        assert_eq!(find("ACCOUNT-03"), ["sub-03"]);
    }

    #[test]
    fn subscriber_rows_state_filter() {
        let mut v = view();
        let state = |v: &TopologyView, s: &str| {
            ids(subscriber_rows(
                v,
                None,
                &q(|q| q.state = Some(s.into())),
                100,
            ))
        };
        assert_eq!(state(&v, "offline"), ["sub-04"]);
        assert!(state(&v, "fallback").is_empty());
        v.subscribers[3].active.as_mut().unwrap().fallback = true;
        assert_eq!(state(&v, "fallback"), ["sub-06"]);
    }

    #[test]
    fn subscriber_rows_join_live_rates_only_when_fresh() {
        let v = view();
        let mut t: Telemetry =
            serde_json::from_value(json!({"version": 1, "updated": 98, "stale": false,
            "hosts": {"account-02": {"192.0.2.12": {"down_mbps": 40.0, "up_mbps": 5.0}}}}))
            .unwrap();
        let live = |t: &Telemetry| -> Vec<Option<[u64; 2]>> {
            rows(&v, Some(t), PageQuery::default())
                .into_iter()
                .map(|r| r.live_bps)
                .collect()
        };
        assert_eq!(live(&t), [Some([40_000_000, 5_000_000]), None, None, None]);
        t.stale = true;
        assert!(live(&t).iter().all(Option::is_none));
        t.stale = false;
        t.updated = 50;
        assert!(
            live(&t).iter().all(Option::is_none),
            "an old sample is stale"
        );
    }

    #[test]
    fn subscriber_rows_carry_the_explanation() {
        let mut v = view();
        let a = v.subscribers[0].active.as_mut().unwrap();
        a.speed = Some(SpeedExplain {
            source: "profile_name".into(),
            steps: vec![SpeedStepView {
                source: "profile_name".into(),
                text: "PPP-50M".into(),
                result: "used".into(),
                mbps: Some([50.0, 25.0]),
            }],
        });
        a.wan_reason = Some(WanReasonView {
            kind: "pin".into(),
            from: Some("wan-north".into()),
            at: 50,
        });
        let r = &rows(&v, None, PageQuery::default())[0];
        assert_eq!(r.speed.as_ref().unwrap().source, "profile_name");
        assert_eq!(r.wan_reason.as_ref().unwrap().kind, "pin");
    }

    #[test]
    fn rows_of_an_old_view_have_no_explanation() {
        let rows = rows(&view(), None, PageQuery::default());
        assert!(
            rows.iter()
                .all(|r| r.speed.is_none() && r.wan_reason.is_none())
        );
    }

    #[test]
    fn summary_counts_fallback_subscribers() {
        let mut v = view();
        assert_eq!(summary(&v).subscribers_fallback, 0);
        for i in [0, 3] {
            v.subscribers[i].active.as_mut().unwrap().fallback = true;
        }
        assert_eq!(summary(&v).subscribers_fallback, 2);
    }

    #[test]
    fn subscriber_read_input_is_bounded() {
        let long = Read::Subscribers(q(|q| q.q = Some("x".repeat(129))));
        assert!(!long.valid());
        assert!(Read::Subscribers(PageQuery::default()).valid());
    }
}
