//! Source collection and WAN tray rules shared with native checks.
use crate::topology_studio_model::StudioDraft;
use web_contract::{source_studio::*, topology::TopologySummary};

pub(crate) fn classified_wan(
    cache: &std::collections::BTreeMap<String, RouterSourceConfig>,
    router: &str,
    interface: &str,
) -> bool {
    cache.get(router).is_some_and(|c| {
        c.wan_candidates.iter().any(|w| {
            w.interface == interface
                && matches!(
                    w.decision,
                    Some(WanCandidateDecision::Pin | WanCandidateDecision::Ignore)
                )
        })
    })
}
/// The first free row in the WAN column at `x`, at or below `bottom`. `height` gives the
/// height of each card: a Sankey card is taller than a candidate card.
pub(crate) fn draft_wan_top(
    points: &[(String, [f64; 2])],
    x: f64,
    bottom: f64,
    height: impl Fn(&str) -> f64,
) -> f64 {
    points
        .iter()
        .filter(|(_, p)| p[0] == x)
        .map(|(id, p)| p[1] + height(id) + 24.)
        .fold(bottom, f64::max)
}
pub(crate) fn collect_sources(d: &StudioDraft) -> Vec<SourceKind> {
    let mut sources: Vec<_> = d
        .policies
        .iter()
        .filter(|p| p.policy.enabled)
        .map(|p| p.policy.source)
        .collect();
    sources.sort();
    sources.dedup();
    sources
}
pub(crate) fn table_state(t: &TableEvidence, expired: bool) -> &'static str {
    match t.state {
        ReadState::Complete if expired => "stale",
        ReadState::Complete => "complete",
        ReadState::Partial => "partial",
        ReadState::Failed => "failed",
        ReadState::NotRequested => "not requested",
        ReadState::Stale => "stale",
    }
}
pub(crate) fn table_count(t: &TableEvidence, expired: bool) -> String {
    match t.state {
        ReadState::Failed => "Unknown".into(),
        ReadState::NotRequested => "Not read".into(),
        ReadState::Partial => format!("{} observed", t.records),
        ReadState::Stale => format!("{} cached", t.records),
        ReadState::Complete => format!(
            "{} {}",
            t.records,
            if expired { "cached" } else { "records" }
        ),
    }
}
pub(crate) fn draft_wans(c: &RouterSourceConfig, s: &TopologySummary) -> Vec<String> {
    c.wan_candidates
        .iter()
        .filter(|w| w.decision == Some(WanCandidateDecision::Pin))
        .filter(|w| wan_node(s, &c.router_id, &w.interface).is_none())
        .map(|w| w.interface.clone())
        .collect()
}
/// The saved WAN node of one router interface.
pub(crate) fn wan_node<'a>(
    s: &'a TopologySummary,
    router: &str,
    interface: &str,
) -> Option<&'a str> {
    s.sources
        .iter()
        .filter(|source| {
            source.kind == "wan"
                && source.router_id.as_deref() == Some(router)
                && source.endpoint.as_deref() == Some(interface)
        })
        .find_map(|source| {
            s.nodes
                .iter()
                .find(|n| n.kind == "wan" && n.source_id.as_deref() == Some(&source.id))
                .map(|n| n.id.as_str())
        })
}
/// All cards below the saved WAN node of one interface, or `None` without a WAN node.
pub(crate) fn wan_children(s: &TopologySummary, router: &str, interface: &str) -> Option<usize> {
    let root = wan_node(s, router, interface)?;
    let mut below = std::collections::BTreeSet::from([root]);
    // A cycle or a lost parent cannot loop: each pass must add a node.
    while let Some(n) = s.nodes.iter().find(|n| {
        !below.contains(n.id.as_str()) && n.parent.as_deref().is_some_and(|p| below.contains(p))
    }) {
        below.insert(&n.id);
    }
    Some(below.len() - 1)
}
/// `wan.create` accepts only an interface from the last WAN read of the service.
pub(crate) fn in_last_read(s: &TopologySummary, router: &str, interface: &str) -> bool {
    s.wan_candidates
        .iter()
        .any(|r| r.router_id == router && r.candidates.iter().any(|c| c.name == interface))
}
/// The `wan.create` edit of a WAN card. Empty factors inherit the topology default.
pub(crate) fn wan_create(
    router: &str,
    interface: &str,
    d: &crate::topology_model::Draft,
    factor: &[String; 2],
) -> Result<web_contract::topology::BuilderEdit, &'static str> {
    use web_contract::topology::BuilderEdit;
    let change =
        crate::topology_model::Change::CreateWan(router.into(), String::new(), interface.into());
    let factor_percent = match factor.each_ref().map(|f| f.trim()) {
        ["", ""] => None,
        [down, up] => match (down.parse::<u64>(), up.parse::<u64>()) {
            (Ok(down), Ok(up)) if down > 0 && up > 0 => Some([down, up]),
            _ => return Err("Enter both factors as whole percents above 0, or leave both empty."),
        },
    };
    match crate::topology_model::build_edit(&change, d)? {
        BuilderEdit::WanCreate {
            router_id,
            endpoint_ref,
            name,
            down_mbps,
            up_mbps,
            ..
        } => Ok(BuilderEdit::WanCreate {
            router_id,
            endpoint_ref,
            name,
            down_mbps,
            up_mbps,
            factor_percent,
        }),
        _ => Err("The WAN card makes only a WAN."),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::topology_studio_model::StudioDraft;
    use web_contract::topology::TopologySummary;
    fn config() -> RouterSourceConfig {
        let v: serde_json::Value = serde_json::from_str(include_str!(
            "../../web-contract/tests/fixtures/studio/normal.json"
        ))
        .unwrap();
        serde_json::from_value(v["source_configs"]["lq3-00000000000000a1"].clone()).unwrap()
    }
    #[test]
    fn classification_replaces_only_the_same_router_candidate() {
        let mut c = config();
        let id = c.router_id.clone();
        c.wan_candidates[0].decision = Some(WanCandidateDecision::Pin);
        let mut cache = std::collections::BTreeMap::from([(id.clone(), c)]);
        assert!(classified_wan(&cache, &id, "pppoe-out3"));
        assert!(!classified_wan(&cache, "another-router", "pppoe-out3"));
        cache.get_mut(&id).unwrap().wan_candidates[0].decision = Some(WanCandidateDecision::Ignore);
        assert!(classified_wan(&cache, &id, "pppoe-out3"));
        cache.get_mut(&id).unwrap().wan_candidates[0].decision = None;
        assert!(!classified_wan(&cache, &id, "pppoe-out3"));
    }
    #[test]
    fn draft_wan_cards_start_below_existing_first_column_cards() {
        let points = vec![
            (
                "candidate".into(),
                [crate::topology_canvas_model::MARGIN, 500.],
            ),
            ("other-column".into(), [500., 900.]),
        ];
        let card = |_: &str| crate::topology_canvas_model::CARD_H;
        assert_eq!(
            draft_wan_top(&points, crate::topology_canvas_model::MARGIN, 520., card),
            608.
        );
        assert_eq!(
            draft_wan_top(&points, 500., 520., card),
            1008.,
            "only the given column counts"
        );
        // A Sankey WAN card is taller than a candidate card: the draft goes below all of it.
        let tall = |id: &str| if id == "candidate" { 200. } else { 84. };
        assert_eq!(
            draft_wan_top(&points, crate::topology_canvas_model::MARGIN, 520., tall),
            724.,
            "the real card height counts"
        );
    }
    #[test]
    fn interrupted_reads_keep_the_request_until_actor_change() {
        let mut vault = crate::topology_studio_model::DraftVault::default();
        vault.bind_actor("reader");
        let d = StudioDraft::from(config());
        let stamp = crate::topology_studio_model::DraftStamp::new("reader", &d, "").unwrap();
        let request = StudioJobRequest {
            key: "collect-request-actor-test".into(),
            job: StudioJob::Collect {
                router_id: d.router_id.clone(),
                expected_config_digest: d.config_digest,
                sources: vec![SourceKind::Ppp],
            },
        };
        vault.reads.insert(
            d.router_id,
            crate::topology_studio_model::PendingRead { request, stamp },
        );
        vault.bind_actor("reader");
        assert_eq!(vault.reads.len(), 1);
        vault.bind_actor("other");
        assert!(vault.reads.is_empty());
    }
    #[test]
    fn unknown_wan_requests_are_bound_to_the_actor() {
        let mut vault = crate::topology_studio_model::DraftVault::default();
        vault.bind_actor("reader");
        vault.wan_edits.insert(
            "r1".into(),
            web_contract::topology::EditRequest {
                key: "wan-request-actor-test".into(),
                expected_revision: 42,
                edit: web_contract::topology::BuilderEdit::WanCandidateSet {
                    router_id: "r1".into(),
                    expected_config_digest: "digest".into(),
                    interface: "ether1".into(),
                    decision: WanCandidateDecision::Pin,
                },
            },
        );
        vault.bind_actor("other");
        assert!(vault.wan_edits.is_empty());
    }
    #[test]
    fn collection_uses_only_enabled_distinct_sources() {
        let mut d = StudioDraft::from(config());
        d.policies[0].policy.enabled = true;
        let mut other = d.policies[0].clone();
        other.policy.source = SourceKind::Dhcp;
        other.policy.enabled = false;
        d.policies = vec![d.policies[0].clone(), d.policies[0].clone(), other];
        assert_eq!(collect_sources(&d), vec![SourceKind::Ppp]);
    }
    #[test]
    fn incomplete_evidence_never_becomes_zero_complete_records() {
        let mut t = config().snapshots[0].tables[0].clone();
        t.records = 0;
        t.state = ReadState::Failed;
        assert_eq!(table_count(&t, false), "Unknown");
        t.state = ReadState::Partial;
        assert_eq!(table_count(&t, false), "0 observed");
        t.state = ReadState::NotRequested;
        assert_eq!(table_count(&t, false), "Not read");
        t.state = ReadState::Complete;
        assert_eq!(table_state(&t, true), "stale");
    }
    #[test]
    fn every_pin_gets_a_draft_until_a_wan_node_uses_it() {
        let mut c = config();
        c.wan_candidates[0].decision = Some(WanCandidateDecision::Pin);
        let mut second = c.wan_candidates[0].clone();
        second.interface = "pppoe-out4".into();
        c.wan_candidates.push(second);
        let s = TopologySummary::default();
        assert_eq!(draft_wans(&c, &s), vec!["pppoe-out3", "pppoe-out4"]);
        c.wan_candidates[0].decision = Some(WanCandidateDecision::Ignore);
        assert_eq!(draft_wans(&c, &s), vec!["pppoe-out4"]);
    }
    fn summary() -> TopologySummary {
        let node = |id: &str, parent: Option<&str>, kind: &str, source: Option<&str>| {
            serde_json::from_value(serde_json::json!({
                "id": id, "name": id, "parent": parent, "kind": kind, "source_id": source,
                "capacity": {"mode": "automatic"}, "alias": false, "active": true,
            }))
            .unwrap()
        };
        TopologySummary {
            sources: vec![
                serde_json::from_value(serde_json::json!({
                    "id": "s1", "name": "pppoe-out3", "kind": "wan",
                    "router_id": "r1", "endpoint": "pppoe-out3",
                }))
                .unwrap(),
            ],
            nodes: vec![
                node("wan", None, "wan", Some("s1")),
                node("router", Some("wan"), "intermediate", None),
                node("group", Some("router"), "group", None),
                node("other", None, "wan", None),
                node("a", Some("b"), "group", None),
                node("b", Some("a"), "group", None),
            ],
            ..TopologySummary::default()
        }
    }
    #[test]
    fn unpin_counts_every_card_below_the_saved_wan() {
        let s = summary();
        assert_eq!(wan_node(&s, "r1", "pppoe-out3"), Some("wan"));
        assert_eq!(wan_children(&s, "r1", "pppoe-out3"), Some(2));
        assert_eq!(wan_children(&s, "r2", "pppoe-out3"), None, "another router");
        assert_eq!(
            wan_children(&s, "r1", "ether7"),
            None,
            "a pin without a node"
        );
    }
    #[test]
    fn a_wan_card_builds_wan_create_with_an_optional_factor() {
        use web_contract::topology::BuilderEdit;
        let mut d = crate::topology_model::Draft {
            name: "Fiber 1".into(),
            mode: "fixed".into(),
            down: "500".into(),
            up: "100".into(),
            ..Default::default()
        };
        let none = [String::new(), String::new()];
        assert_eq!(
            wan_create("r1", "pppoe-out3", &d, &none),
            Ok(BuilderEdit::WanCreate {
                router_id: "r1".into(),
                endpoint_ref: "pppoe-out3".into(),
                name: "Fiber 1".into(),
                down_mbps: 500,
                up_mbps: 100,
                factor_percent: None,
            })
        );
        let factor = ["90".to_string(), "80".to_string()];
        assert!(matches!(
            wan_create("r1", "pppoe-out3", &d, &factor),
            Ok(BuilderEdit::WanCreate {
                factor_percent: Some([90, 80]),
                ..
            })
        ));
        assert!(wan_create("r1", "pppoe-out3", &d, &["90".into(), String::new()]).is_err());
        assert!(wan_create("r1", "pppoe-out3", &d, &["0".into(), "80".into()]).is_err());
        d.down.clear();
        assert!(
            wan_create("r1", "pppoe-out3", &d, &none).is_err(),
            "capacity is required"
        );
    }
    #[test]
    fn only_an_interface_of_the_last_read_skips_a_new_read() {
        let mut s = summary();
        assert!(!in_last_read(&s, "r1", "pppoe-out3"));
        s.wan_candidates = vec![
            serde_json::from_value(serde_json::json!({
                "router_id": "r1", "name": "Access-01", "state": "ok", "error": null,
                "candidates": [{"name": "pppoe-out3", "kind": "pppoe-out", "running": true,
                  "disabled": false, "suggested": true, "used_by": []}],
            }))
            .unwrap(),
        ];
        assert!(in_last_read(&s, "r1", "pppoe-out3"));
        assert!(!in_last_read(&s, "r2", "pppoe-out3"));
        assert!(!in_last_read(&s, "r1", "ether7"));
    }
}
