//! Live throughput by placement: the LibreQoS circuit rates (`libreqos-circuits.json`) joined
//! by address to the placed subscribers of the cached topology view (`topology.json`), and the
//! MikroTik WAN interface rates (`wan-rates.json`) for the WAN and Core cards. It reads service
//! caches only: no router, bridge, or service call.
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::path::Path;
use web_contract::topology::{
    FlowThroughput, NodeThroughput, SOURCE_LIBREQOS, SOURCE_MIKROTIK, TopologyThroughput,
    TopologyView,
};

pub const TELEMETRY: &str = "libreqos-circuits.json";
pub const WAN_RATES: &str = "wan-rates.json";
/// The service reads the bus each 2 s; an older read is stale (`libreqos_circuits::MAX_AGE`).
const MAX_AGE: u64 = 10;

/// The WAN interface rates of the service (`wan_monitor::WanRates`).
#[derive(Debug, Default, Deserialize)]
pub struct WanRates {
    pub version: u32,
    pub interval: u64,
    #[serde(default)]
    pub wans: BTreeMap<String, WanRate>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct WanRate {
    pub down_bps: u64,
    pub up_bps: u64,
    pub at: u64,
}

/// The fields of the service host sample that this view reads.
#[derive(Debug, Default, Deserialize)]
pub struct Telemetry {
    pub version: u32,
    pub updated: u64,
    pub stale: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub hosts: BTreeMap<String, BTreeMap<IpAddr, HostRate>>,
    /// LibreQoS circuit rows that the service did not use (unknown or duplicate address).
    #[serde(default)]
    pub unparsed: u64,
    /// The bridge total in bits/s, down and up.
    #[serde(default)]
    pub bridge: Option<[u64; 2]>,
}

#[derive(Debug, Default, Clone, Deserialize)]
pub struct HostRate {
    #[serde(default)]
    pub down_mbps: Option<f64>,
    #[serde(default)]
    pub up_mbps: Option<f64>,
    #[serde(default)]
    pub rtt_ms: Option<f64>,
}

/// A LibreQoS sample that is not stale and not older than `MAX_AGE`.
pub(crate) fn fresh(t: &Telemetry, now: u64) -> bool {
    !t.stale && t.updated > 0 && now >= t.updated && now - t.updated <= MAX_AGE
}

pub(crate) fn bps(mbps: Option<f64>) -> u64 {
    mbps.filter(|v| v.is_finite() && *v >= 0.0)
        .map_or(0, |v| (v * 1_000_000.0).round() as u64)
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    Some((v[(n - 1) / 2] + v[n / 2]) / 2.0)
}

#[derive(Default)]
struct Sum {
    down: u64,
    up: u64,
    hosts: u64,
    rtt: Vec<f64>,
}

/// Join one host sample to one topology view. A node sum includes its subtree. A flow is one
/// WAN stream between two canvas cards: the sum of the hosts whose tree path crosses that pair.
/// The WAN of a host is the nearest WAN node on its path, else its routing WAN. A path without a
/// WAN node starts with a flow from the routing WAN card.
pub fn compute(
    view: &TopologyView,
    circuits: Option<&Telemetry>,
    wan: Option<&WanRates>,
    now: u64,
) -> TopologyThroughput {
    let mut out = match circuits.filter(|t| t.version == 1) {
        Some(t) => {
            let mut out = join(view, t, now);
            out.bridge_bps = t.bridge.filter(|_| !out.stale);
            out
        }
        None => TopologyThroughput {
            stale: true,
            reason: Some("no LibreQoS sample".into()),
            ..Default::default()
        },
    };
    overlay_wans(&mut out, view, wan, now);
    out
}

/// The WAN and Core values from the MikroTik WAN rates, when they are fresh: a WAN node takes
/// its interface rate, and a parent above WANs (the Core) takes the sum of their rates.
fn overlay_wans(
    out: &mut TopologyThroughput,
    view: &TopologyView,
    wan: Option<&WanRates>,
    now: u64,
) {
    out.wan_stale = true;
    let Some(w) = wan.filter(|w| w.version == 1) else {
        return;
    };
    let max_age = 3 * w.interval.max(1);
    // Only the WAN nodes of this view count: a rate for another ID has no card.
    let in_view: Vec<(&str, WanRate)> = view
        .nodes
        .iter()
        .filter(|n| n.kind == "wan")
        .filter_map(|n| Some((n.id.as_str(), *w.wans.get(&n.id)?)))
        .collect();
    let fresh: BTreeMap<&str, WanRate> = in_view
        .iter()
        .filter(|(_, r)| now >= r.at && now - r.at <= max_age)
        .copied()
        .collect();
    out.wan_updated = in_view.iter().map(|(_, r)| r.at).max().unwrap_or(0);
    out.wan_stale = fresh.is_empty();
    let find = |id: &str| view.nodes.iter().find(|n| n.id == id);
    let card = |n: &web_contract::topology::Node| {
        if n.card_id.is_empty() {
            n.id.clone()
        } else {
            n.card_id.clone()
        }
    };
    let mut set =
        |id: &str, down: u64, up: u64| match out.nodes.iter_mut().find(|n| n.node_id == id) {
            Some(n) => {
                (n.down_bps, n.up_bps) = (down, up);
                n.source = SOURCE_MIKROTIK.into();
            }
            None => out.nodes.push(NodeThroughput {
                node_id: id.to_string(),
                down_bps: down,
                up_bps: up,
                hosts: 0,
                rtt_ms: None,
                source: SOURCE_MIKROTIK.into(),
            }),
        };
    let mut cores: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    let mut lines: Vec<FlowThroughput> = Vec::new();
    for n in view.nodes.iter().filter(|n| n.kind == "wan") {
        let Some(r) = fresh.get(n.id.as_str()) else {
            continue;
        };
        set(&n.id, r.down_bps, r.up_bps);
        let Some(p) = n
            .parent
            .as_deref()
            .and_then(find)
            .filter(|p| p.kind != "wan")
        else {
            continue;
        };
        let c = cores.entry(p.id.as_str()).or_default();
        c.0 = c.0.saturating_add(r.down_bps);
        c.1 = c.1.saturating_add(r.up_bps);
        lines.push(FlowThroughput {
            from: card(p),
            to: card(n),
            wan: Some(n.id.clone()),
            down_bps: r.down_bps,
            up_bps: r.up_bps,
            source: SOURCE_MIKROTIK.into(),
        });
    }
    // The Core value is the sum of all its WAN interfaces: with one stale, it keeps LibreQoS.
    for (id, (down, up)) in cores {
        let all_fresh = view
            .nodes
            .iter()
            .filter(|c| c.kind == "wan" && c.parent.as_deref() == Some(id))
            .all(|c| fresh.contains_key(c.id.as_str()));
        if all_fresh {
            set(id, down, up);
        }
    }
    for line in lines {
        out.flows
            .retain(|f| !(f.from == line.from && f.to == line.to && f.wan == line.wan));
        out.flows.push(line);
    }
    out.nodes.sort_by(|a, b| a.node_id.cmp(&b.node_id));
    out.flows
        .sort_by(|a, b| (&a.from, &a.to, &a.wan).cmp(&(&b.from, &b.to, &b.wan)));
}

/// The LibreQoS part: circuit rates by placement.
fn join(view: &TopologyView, t: &Telemetry, now: u64) -> TopologyThroughput {
    let live = fresh(t, now);
    let owner: HashMap<IpAddr, (&str, Option<&str>)> = view
        .subscribers
        .iter()
        .filter_map(|s| s.active.as_ref())
        .flat_map(|a| {
            a.ips
                .iter()
                .filter_map(|ip| Some((ip.parse().ok()?, (a.node.as_str(), a.wan.as_deref()))))
        })
        .collect();
    let parent: HashMap<&str, &str> = view
        .nodes
        .iter()
        .filter_map(|n| Some((n.id.as_str(), n.parent.as_deref()?)))
        .collect();
    let is_wan: HashMap<&str, bool> = view
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), n.kind == "wan"))
        .collect();
    // The canvas card of a node; an older cache without one uses the node ID.
    let card: HashMap<&str, &str> = view
        .nodes
        .iter()
        .map(|n| {
            (
                n.id.as_str(),
                if n.card_id.is_empty() {
                    n.id.as_str()
                } else {
                    n.card_id.as_str()
                },
            )
        })
        .collect();
    let card_of = |id: &'_ str| card.get(id).copied().unwrap_or(id).to_string();
    let mut sums: HashMap<&str, Sum> = HashMap::new();
    let mut lines: BTreeMap<(String, String, Option<String>), (u64, u64)> = BTreeMap::new();
    let mut unmapped = 0u64;
    for (ip, rate) in t.hosts.values().flat_map(|ips| ips.iter()) {
        let Some((node, routing_wan)) = owner.get(ip) else {
            unmapped += 1;
            continue;
        };
        let (down, up) = (bps(rate.down_mbps), bps(rate.up_mbps));
        // The path from the host node up to the root. A parent cycle cannot loop: at most one
        // step for each node.
        let mut path: Vec<&str> = Vec::new();
        let mut at = Some(*node);
        for _ in 0..=view.nodes.len() {
            let Some(id) = at else { break };
            let s = sums.entry(id).or_default();
            s.down = s.down.saturating_add(down);
            s.up = s.up.saturating_add(up);
            s.hosts += 1;
            s.rtt
                .extend(rate.rtt_ms.filter(|v| v.is_finite() && *v >= 0.0));
            path.push(id);
            at = parent.get(id).copied();
        }
        let tree_wan = path
            .iter()
            .copied()
            .find(|id| is_wan.get(id) == Some(&true));
        let wan = tree_wan.or(*routing_wan);
        let mut cards: Vec<String> = path.iter().rev().map(|id| card_of(id)).collect();
        if let (None, Some(w)) = (tree_wan, wan) {
            cards.insert(0, card_of(w));
        }
        cards.dedup();
        for pair in cards.windows(2) {
            let line = lines
                .entry((pair[0].clone(), pair[1].clone(), wan.map(str::to_string)))
                .or_default();
            line.0 = line.0.saturating_add(down);
            line.1 = line.1.saturating_add(up);
        }
    }
    let placement_current = view.observed.as_ref().is_some_and(|o| !o.stale);
    let mut nodes: Vec<NodeThroughput> = view
        .nodes
        .iter()
        .filter_map(|n| {
            let s = sums.remove(n.id.as_str())?;
            Some(NodeThroughput {
                node_id: n.id.clone(),
                down_bps: s.down,
                up_bps: s.up,
                hosts: s.hosts,
                rtt_ms: median(s.rtt),
                source: SOURCE_LIBREQOS.into(),
            })
        })
        .collect();
    nodes.sort_by(|a, b| a.node_id.cmp(&b.node_id));
    TopologyThroughput {
        updated: t.updated,
        stale: !live,
        complete: live && placement_current && unmapped == 0 && t.unparsed == 0,
        reason: if live {
            None
        } else {
            Some(
                t.reason
                    .clone()
                    .unwrap_or_else(|| "the LibreQoS sample is old".into()),
            )
        },
        nodes,
        flows: lines
            .into_iter()
            .map(|((from, to, wan), (down, up))| FlowThroughput {
                from,
                to,
                wan,
                down_bps: down,
                up_bps: up,
                source: SOURCE_LIBREQOS.into(),
            })
            .collect(),
        unmapped_hosts: unmapped,
        ..Default::default()
    }
}

/// The broker answer: `None` when the service has written no topology view yet.
pub fn load(root: &Path, now: u64) -> Option<TopologyThroughput> {
    let view = crate::topology::load(root)?;
    let circuits: Option<Telemetry> = crate::overview::read(root, TELEMETRY);
    let wan: Option<WanRates> = crate::overview::read(root, WAN_RATES);
    Some(compute(&view, circuits.as_ref(), wan.as_ref(), now))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn view(stale_placement: bool) -> TopologyView {
        let node = |id: &str, parent: Option<&str>, kind: &str, card: &str| {
            json!({"id": id, "name": id, "parent": parent, "kind": kind, "source_id": null,
                   "capacity": {"mode": "automatic"}, "alias": false, "calculated_mbps": null,
                   "exported_mbps": null, "members": null, "card_id": card})
        };
        let sub = |id: &str, node: &str, ip: &str| {
            json!({"id": id, "identities": [], "plan_id": null, "pin": null, "assignment": null,
                   "active": {"node": node, "ips": [ip], "min_mbps": [1.0, 1.0], "max_mbps": [10.0, 10.0], "fallback": false}})
        };
        serde_json::from_value(json!({
            "version": 1, "updated": 1, "fresh_for": 60, "snapshot_id": "s", "registry_revision": "2",
            "mode": "apply", "writer": "topology", "enrolled": true,
            "observed": {"revision": "2", "collected_at": 1, "generation": 1, "state": "ok", "stale": stale_placement},
            "nodes": [
                node("wan-1", None, "wan", ""),
                node("wan-2", None, "wan", "wan-2"),
                node("ppp-1", Some("wan-1"), "group", "source:ppp"),
                node("ppp-2", Some("wan-2"), "group", "source:ppp"),
            ],
            "sources": [], "plans": [], "observations": [], "collection": [], "conflicts": [],
            "subscribers": [
                sub("s1", "ppp-1", "100.64.0.1"),
                sub("s2", "ppp-1", "100.64.0.2"),
                sub("s3", "ppp-2", "100.64.0.3"),
            ],
        }))
        .unwrap()
    }

    fn sample(now: u64, extra: &[&str]) -> Telemetry {
        let mut hosts = BTreeMap::new();
        for (i, ip) in ["100.64.0.1", "100.64.0.2", "100.64.0.3"]
            .iter()
            .chain(extra)
            .enumerate()
        {
            hosts.insert(
                format!("circuit-{i}"),
                BTreeMap::from([(
                    ip.parse().unwrap(),
                    HostRate {
                        down_mbps: Some(10.0 * (i + 1) as f64),
                        up_mbps: Some(1.5),
                        rtt_ms: Some(2.0 * (i + 1) as f64),
                    },
                )]),
            );
        }
        Telemetry {
            version: 1,
            updated: now,
            stale: false,
            reason: None,
            hosts,
            unparsed: 0,
            bridge: None,
        }
    }

    fn node<'a>(t: &'a TopologyThroughput, id: &str) -> &'a NodeThroughput {
        t.nodes.iter().find(|n| n.node_id == id).unwrap()
    }

    #[test]
    fn rates_roll_up_to_each_node_and_follow_the_canvas_flows() {
        let t = compute(&view(false), Some(&sample(100, &[])), None, 105);
        assert!(!t.stale && t.complete, "{t:?}");
        assert_eq!(
            (node(&t, "ppp-1").down_bps, node(&t, "ppp-1").hosts),
            (30_000_000, 2)
        );
        assert_eq!(
            node(&t, "wan-1").down_bps,
            30_000_000,
            "a WAN sums its subtree"
        );
        assert_eq!(node(&t, "wan-1").up_bps, 3_000_000);
        assert_eq!(node(&t, "wan-2").down_bps, 30_000_000);
        assert_eq!(node(&t, "ppp-1").rtt_ms, Some(3.0), "median of 2 and 4 ms");
        let flows: Vec<_> = t
            .flows
            .iter()
            .map(|f| (f.from.as_str(), f.to.as_str(), f.down_bps))
            .collect();
        assert_eq!(
            flows,
            [
                ("wan-1", "source:ppp", 30_000_000),
                ("wan-2", "source:ppp", 30_000_000)
            ]
        );
        assert_eq!(
            t.flows.iter().map(|f| f.wan.as_deref()).collect::<Vec<_>>(),
            [Some("wan-1"), Some("wan-2")]
        );
    }

    #[test]
    fn a_missing_part_is_never_complete() {
        // An old sample is stale; its values stay, labeled.
        let old = compute(&view(false), Some(&sample(100, &[])), None, 200);
        assert!(old.stale && !old.complete && old.reason.is_some());
        // A host that no placed subscriber owns is counted, in no node.
        let extra = compute(&view(false), Some(&sample(100, &["192.0.2.9"])), None, 101);
        assert_eq!(extra.unmapped_hosts, 1);
        assert!(!extra.complete);
        assert_eq!(node(&extra, "wan-1").down_bps, 30_000_000);
        // A stale placement makes the join uncertain.
        assert!(!compute(&view(true), Some(&sample(100, &[])), None, 101).complete);
        // No sample at all.
        let none = compute(&view(false), None, None, 101);
        assert!(none.stale && !none.complete && none.nodes.is_empty());
    }

    #[test]
    fn bad_values_count_as_zero_and_never_as_a_rate() {
        let mut t = sample(100, &[]);
        for ips in t.hosts.values_mut() {
            for r in ips.values_mut() {
                r.down_mbps = Some(f64::NAN);
                r.up_mbps = Some(-1.0);
                r.rtt_ms = Some(f64::INFINITY);
            }
        }
        let out = compute(&view(false), Some(&t), None, 101);
        assert_eq!(
            (node(&out, "wan-1").down_bps, node(&out, "wan-1").up_bps),
            (0, 0)
        );
        assert_eq!(node(&out, "wan-1").rtt_ms, None);
    }

    /// A view from `(id, parent, kind, card)` nodes and `(id, node, ip, routing wan)` subscribers.
    fn tree(
        nodes: &[(&str, Option<&str>, &str, &str)],
        subs: &[(&str, &str, &str, Option<&str>)],
    ) -> TopologyView {
        let mut v = view(false);
        v.nodes = nodes
            .iter()
            .map(|(id, parent, kind, card)| {
                serde_json::from_value(json!({"id": id, "name": id, "parent": parent, "kind": kind,
                    "source_id": null, "capacity": {"mode": "automatic"}, "alias": false,
                    "calculated_mbps": null, "exported_mbps": null, "members": null, "card_id": card}))
                .unwrap()
            })
            .collect();
        v.subscribers = subs
            .iter()
            .map(|(id, node, ip, wan)| {
                serde_json::from_value(json!({"id": id, "identities": [], "plan_id": null, "pin": null,
                    "assignment": null, "active": {"node": node, "ips": [ip], "min_mbps": [1.0, 1.0],
                    "max_mbps": [1.0, 1.0], "fallback": false, "wan": wan}}))
                .unwrap()
            })
            .collect();
        v
    }

    /// The three sample hosts 100.64.0.1..3 download 10, 20, and 30 Mbps.
    fn flows(t: &TopologyThroughput) -> Vec<(&str, &str, Option<&str>, u64)> {
        t.flows
            .iter()
            .map(|f| (f.from.as_str(), f.to.as_str(), f.wan.as_deref(), f.down_bps))
            .collect()
    }

    #[test]
    fn flows_split_by_wan_along_the_whole_path() {
        let v = tree(
            &[
                ("wan-1", None, "wan", "wan-1"),
                ("wan-2", None, "wan", "wan-2"),
                ("distro-1", Some("wan-1"), "intermediate", "router:distro"),
                ("distro-2", Some("wan-2"), "intermediate", "router:distro"),
                ("ppp-1", Some("distro-1"), "group", "source:ppp"),
                ("ppp-2", Some("distro-2"), "group", "source:ppp"),
            ],
            &[
                ("s1", "ppp-1", "100.64.0.1", None),
                ("s2", "ppp-1", "100.64.0.2", None),
                ("s3", "ppp-2", "100.64.0.3", None),
            ],
        );
        let t = compute(&v, Some(&sample(100, &[])), None, 101);
        assert_eq!(
            flows(&t),
            [
                ("router:distro", "source:ppp", Some("wan-1"), 30_000_000),
                ("router:distro", "source:ppp", Some("wan-2"), 30_000_000),
                ("wan-1", "router:distro", Some("wan-1"), 30_000_000),
                ("wan-2", "router:distro", Some("wan-2"), 30_000_000),
            ]
        );
    }

    #[test]
    fn a_display_parent_before_the_wan_carries_the_wan_stream() {
        let v = tree(
            &[
                ("core", None, "intermediate", "core"),
                ("wan-1", Some("core"), "wan", "wan-1"),
                ("ppp-1", Some("wan-1"), "group", "source:ppp"),
            ],
            &[("s1", "ppp-1", "100.64.0.1", None)],
        );
        let t = compute(&v, Some(&sample(100, &[])), None, 101);
        assert_eq!(
            flows(&t),
            [
                ("core", "wan-1", Some("wan-1"), 10_000_000),
                ("wan-1", "source:ppp", Some("wan-1"), 10_000_000),
            ]
        );
    }

    #[test]
    fn the_routing_wan_adds_the_first_edge_when_the_tree_has_no_wan() {
        let v = tree(
            &[
                ("wan-1", None, "wan", "wan-1"),
                ("distro", None, "intermediate", "distro"),
                ("ppp-1", Some("distro"), "group", "source:ppp"),
            ],
            &[("s1", "ppp-1", "100.64.0.1", Some("wan-1"))],
        );
        let t = compute(&v, Some(&sample(100, &[])), None, 101);
        assert_eq!(
            flows(&t),
            [
                ("distro", "source:ppp", Some("wan-1"), 10_000_000),
                ("wan-1", "distro", Some("wan-1"), 10_000_000),
            ]
        );
    }

    #[test]
    fn the_tree_wan_wins_when_routing_disagrees() {
        let v = tree(
            &[
                ("wan-1", None, "wan", "wan-1"),
                ("wan-2", None, "wan", "wan-2"),
                ("ppp-1", Some("wan-1"), "group", "source:ppp"),
            ],
            &[("s1", "ppp-1", "100.64.0.1", Some("wan-2"))],
        );
        let t = compute(&v, Some(&sample(100, &[])), None, 101);
        assert_eq!(
            flows(&t),
            [("wan-1", "source:ppp", Some("wan-1"), 10_000_000)]
        );
    }

    #[test]
    fn a_host_without_wan_has_a_none_stream() {
        let v = tree(
            &[
                ("distro", None, "intermediate", "distro"),
                ("ppp-1", Some("distro"), "group", "source:ppp"),
            ],
            &[("s1", "ppp-1", "100.64.0.1", None)],
        );
        let t = compute(&v, Some(&sample(100, &[])), None, 101);
        assert_eq!(flows(&t), [("distro", "source:ppp", None, 10_000_000)]);
        assert_eq!(t.unmapped_hosts, 2, "hosts 2 and 3 have no subscriber");
    }

    #[test]
    fn in_equals_out_for_every_card_and_wan() {
        let v = tree(
            &[
                ("core", None, "intermediate", "core"),
                ("wan-1", Some("core"), "wan", "wan-1"),
                ("wan-2", Some("core"), "wan", "wan-2"),
                ("distro-1", Some("wan-1"), "intermediate", "router:distro"),
                ("distro-2", Some("wan-2"), "intermediate", "router:distro"),
                ("ppp-1", Some("distro-1"), "group", "source:ppp"),
                ("ppp-2", Some("distro-2"), "group", "source:ppp"),
                ("dhcp-1", Some("distro-1"), "group", "source:dhcp"),
            ],
            &[
                ("s1", "ppp-1", "100.64.0.1", None),
                ("s2", "dhcp-1", "100.64.0.2", None),
                ("s3", "ppp-2", "100.64.0.3", None),
            ],
        );
        let t = compute(&v, Some(&sample(100, &[])), None, 101);
        let mut sums: BTreeMap<(&str, Option<&str>), (u64, u64)> = BTreeMap::new();
        for (from, to, wan, down) in flows(&t) {
            sums.entry((from, wan)).or_default().1 += down;
            sums.entry((to, wan)).or_default().0 += down;
        }
        for ((card, wan), (inflow, outflow)) in sums {
            if inflow > 0 && outflow > 0 {
                assert_eq!(inflow, outflow, "{card} {wan:?}");
            }
        }
    }

    #[test]
    fn the_512_row_limit_no_longer_marks_the_result_partial() {
        let ips: Vec<String> = (0..600)
            .map(|i| format!("10.0.{}.{}", i / 250, i % 250))
            .collect();
        let mut placed = view(false);
        for (i, ip) in ips.iter().enumerate() {
            placed.subscribers.push(serde_json::from_value(json!({"id": format!("x{i}"), "identities": [],
                "plan_id": null, "pin": null, "assignment": null, "active": {"node": "ppp-2", "ips": [ip],
                "min_mbps": [1.0, 1.0], "max_mbps": [1.0, 1.0], "fallback": false}})).unwrap());
        }
        let refs: Vec<&str> = ips.iter().map(String::as_str).collect();
        let full = compute(&placed, Some(&sample(100, &refs)), None, 101);
        assert_eq!(full.unmapped_hosts, 0);
        assert!(full.complete, "{full:?}");
    }

    #[test]
    fn circuit_rates_sum_by_placement_from_the_new_cache() {
        assert_eq!(TELEMETRY, "libreqos-circuits.json");
        let t = compute(&view(false), Some(&sample(100, &[])), None, 101);
        assert!(!t.stale);
        assert_eq!(node(&t, "ppp-1").down_bps, 30_000_000);
        assert_eq!(node(&t, "ppp-1").source, SOURCE_LIBREQOS);
        assert!(t.flows.iter().all(|f| f.source == SOURCE_LIBREQOS));
    }

    #[test]
    fn libreqos_rates_are_stale_after_ten_seconds() {
        assert!(!compute(&view(false), Some(&sample(100, &[])), None, 110).stale);
        let old = compute(&view(false), Some(&sample(100, &[])), None, 111);
        assert!(old.stale);
        assert_eq!(old.reason.as_deref(), Some("the LibreQoS sample is old"));
        let mut gone = sample(100, &[]);
        gone.stale = true;
        gone.reason = Some("LibreQoS bus unavailable".into());
        let t = compute(&view(false), Some(&gone), None, 101);
        assert_eq!(t.reason.as_deref(), Some("LibreQoS bus unavailable"));
    }

    fn wan_rates(rates: &[(&str, u64, u64)]) -> WanRates {
        WanRates {
            version: 1,
            interval: 10,
            wans: rates
                .iter()
                .map(|(id, down, at)| {
                    (
                        id.to_string(),
                        WanRate {
                            down_bps: *down,
                            up_bps: down / 10,
                            at: *at,
                        },
                    )
                })
                .collect(),
        }
    }

    /// `core` above `wan-1`; `wan-2` at the root. Hosts 1 and 2 (10 + 20 Mbps) under `wan-1`.
    fn core_view() -> TopologyView {
        tree(
            &[
                ("core", None, "intermediate", "core"),
                ("wan-1", Some("core"), "wan", "wan-1"),
                ("wan-2", None, "wan", "wan-2"),
                ("ppp-1", Some("wan-1"), "group", "source:ppp"),
                ("ppp-2", Some("wan-2"), "group", "source:ppp"),
            ],
            &[
                ("s1", "ppp-1", "100.64.0.1", None),
                ("s2", "ppp-1", "100.64.0.2", None),
                ("s3", "ppp-2", "100.64.0.3", None),
            ],
        )
    }

    fn flow<'a>(t: &'a TopologyThroughput, from: &str, to: &str) -> Option<&'a FlowThroughput> {
        t.flows.iter().find(|f| f.from == from && f.to == to)
    }

    #[test]
    fn a_wan_card_and_its_core_show_the_mikrotik_rate() {
        let w = wan_rates(&[("wan-1", 50_000_000, 105)]);
        let t = compute(&core_view(), Some(&sample(100, &[])), Some(&w), 110);
        assert!(!t.wan_stale);
        assert_eq!(t.wan_updated, 105);
        assert_eq!(
            (node(&t, "wan-1").down_bps, node(&t, "wan-1").up_bps),
            (50_000_000, 5_000_000)
        );
        assert_eq!(node(&t, "wan-1").source, SOURCE_MIKROTIK);
        assert_eq!(node(&t, "core").down_bps, 50_000_000);
        assert_eq!(node(&t, "core").source, SOURCE_MIKROTIK);
        let into = flow(&t, "core", "wan-1").unwrap();
        assert_eq!(
            (into.down_bps, into.source.as_str(), into.wan.as_deref()),
            (50_000_000, SOURCE_MIKROTIK, Some("wan-1"))
        );
        let below = flow(&t, "wan-1", "source:ppp").unwrap();
        assert_eq!(
            (below.down_bps, below.source.as_str()),
            (30_000_000, SOURCE_LIBREQOS)
        );
    }

    #[test]
    fn a_root_wan_gets_a_mikrotik_node_rate_without_a_flow() {
        let w = wan_rates(&[("wan-2", 40_000_000, 105)]);
        let t = compute(&core_view(), Some(&sample(100, &[])), Some(&w), 110);
        assert_eq!(node(&t, "wan-2").down_bps, 40_000_000);
        assert_eq!(node(&t, "wan-2").source, SOURCE_MIKROTIK);
        assert!(t.flows.iter().all(|f| f.to != "wan-2"));
        assert_eq!(
            node(&t, "core").source,
            SOURCE_LIBREQOS,
            "wan-1 has no WAN rate"
        );
    }

    #[test]
    fn each_source_keeps_its_own_freshness() {
        let w = wan_rates(&[("wan-1", 50_000_000, 105)]);
        let t = compute(&core_view(), Some(&sample(50, &[])), Some(&w), 110);
        assert!(t.stale && !t.wan_stale);
        assert_eq!(node(&t, "wan-1").source, SOURCE_MIKROTIK);
        let none = compute(&core_view(), None, Some(&w), 110);
        assert!(none.stale && !none.wan_stale);
        assert_eq!(node(&none, "core").down_bps, 50_000_000);
        let old = wan_rates(&[("wan-1", 50_000_000, 79)]);
        let t = compute(&core_view(), Some(&sample(105, &[])), Some(&old), 110);
        assert!(!t.stale && t.wan_stale);
        assert!(t.nodes.iter().all(|n| n.source == SOURCE_LIBREQOS));
        assert!(t.flows.iter().all(|f| f.source == SOURCE_LIBREQOS));
        assert!(compute(&core_view(), None, None, 110).wan_stale);
    }

    #[test]
    fn a_core_with_one_stale_wan_keeps_the_libreqos_sum() {
        let mut v = core_view();
        v.nodes[2].parent = Some("core".into()); // wan-2 under core too
        let w = wan_rates(&[("wan-1", 50_000_000, 105), ("wan-2", 40_000_000, 70)]);
        let t = compute(&v, Some(&sample(100, &[])), Some(&w), 110);
        assert_eq!(
            node(&t, "core").source,
            SOURCE_LIBREQOS,
            "wan-2 has no fresh rate"
        );
        assert_eq!(
            node(&t, "core").down_bps,
            60_000_000,
            "the LibreQoS sum of 10 + 20 + 30"
        );
        assert_eq!(node(&t, "wan-1").source, SOURCE_MIKROTIK);
        assert_eq!(flow(&t, "core", "wan-1").unwrap().source, SOURCE_MIKROTIK);
        let both = wan_rates(&[("wan-1", 50_000_000, 105), ("wan-2", 40_000_000, 105)]);
        let t = compute(&v, Some(&sample(100, &[])), Some(&both), 110);
        assert_eq!(
            (node(&t, "core").down_bps, node(&t, "core").source.as_str()),
            (90_000_000, SOURCE_MIKROTIK)
        );
    }

    #[test]
    fn a_fresh_rate_for_a_wan_outside_the_view_does_not_count() {
        let w = wan_rates(&[("wan-9", 50_000_000, 105)]);
        let t = compute(&core_view(), Some(&sample(100, &[])), Some(&w), 110);
        assert!(t.wan_stale);
        assert_eq!(t.wan_updated, 0);
    }

    #[test]
    fn unused_circuit_rows_make_the_result_partial() {
        let mut s = sample(100, &[]);
        s.unparsed = 1;
        let t = compute(&view(false), Some(&s), None, 101);
        assert!(!t.stale && !t.complete);
    }

    #[test]
    fn the_bridge_total_follows_the_cache_freshness() {
        let mut fresh = sample(100, &[]);
        fresh.bridge = Some([11_588_072, 2_449_288]);
        let t = compute(&view(false), Some(&fresh), None, 105);
        assert_eq!(t.bridge_bps, Some([11_588_072, 2_449_288]));
        let old = compute(&view(false), Some(&fresh), None, 111);
        assert_eq!(old.bridge_bps, None, "a stale bridge total is not shown");
    }

    #[test]
    fn a_clock_that_goes_back_makes_both_sources_stale() {
        let w = wan_rates(&[("wan-1", 50_000_000, 200)]);
        let t = compute(&core_view(), Some(&sample(200, &[])), Some(&w), 150);
        assert!(t.stale && t.wan_stale);
    }
}
