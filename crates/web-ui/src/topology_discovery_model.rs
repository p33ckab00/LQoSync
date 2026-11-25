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
pub(crate) fn draft_wan_top(points: &[(String, [f64; 2])], bottom: f64) -> f64 {
    points
        .iter()
        .filter(|(_, p)| p[0] == crate::topology_canvas_model::MARGIN)
        .map(|(_, p)| p[1] + crate::topology_canvas_model::CARD_H + 24.)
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
        .filter(|w| {
            !s.sources.iter().any(|source| {
                source.kind == "wan"
                    && source.router_id.as_deref() == Some(&c.router_id)
                    && source.endpoint.as_deref() == Some(&w.interface)
                    && s.nodes
                        .iter()
                        .any(|n| n.kind == "wan" && n.source_id.as_deref() == Some(&source.id))
            })
        })
        .map(|w| w.interface.clone())
        .collect()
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
        assert_eq!(draft_wan_top(&points, 520.), 608.);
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
}
