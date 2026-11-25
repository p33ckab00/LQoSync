//! Group card rules: which source policy makes a canvas group, and the per-server split.
//! Service v1 limits: one PPP policy without a filter; DHCP filters only on `lease.server`.
use crate::topology_studio_model::{PolicyDraft, StudioDraft};
use web_contract::{source_studio::*, topology::TopologySummary};

/// The router and source kind of a group card, from its saved source. Hotspot has no v1 support.
pub(crate) fn group_source(s: &TopologySummary, node_id: &str) -> Option<(String, SourceKind)> {
    let node = s
        .nodes
        .iter()
        .find(|n| n.id == node_id && n.kind == "group")?;
    let source = s
        .sources
        .iter()
        .find(|x| Some(&x.id) == node.source_id.as_ref())?;
    let kind = match source.access.as_deref()? {
        "ppp" => SourceKind::Ppp,
        "dhcp" => SourceKind::Dhcp,
        _ => return None,
    };
    Some((source.router_id.clone()?, kind))
}

/// Select the first enabled policy of the kind (else the first policy of the kind).
pub(crate) fn select_group_policy(d: &mut StudioDraft, kind: SourceKind) -> bool {
    let of_kind = |p: &PolicyDraft| p.policy.source == kind;
    let found = d
        .policies
        .iter()
        .position(|p| of_kind(p) && p.policy.enabled)
        .or_else(|| d.policies.iter().position(of_kind));
    if found.is_some() && d.current().is_none_or(|p| !of_kind(p)) {
        d.selected = found;
    }
    found.is_some()
}

/// A copy of the selected DHCP policy for one server: filter `lease.server = server`, a lower
/// priority number, and its own parent and capacity. Returns the new policy index.
pub(crate) fn split_for_server(
    d: &mut StudioDraft,
    server: &str,
    limit: usize,
) -> Result<usize, &'static str> {
    let server = server.trim();
    if server.is_empty() {
        return Err("Enter the exact DHCP server name.");
    }
    let base = d.current().cloned().ok_or("Select a DHCP policy first.")?;
    if base.policy.source != SourceKind::Dhcp {
        return Err("Only a DHCP policy can have rules for one server.");
    }
    let own = FilterExpr::Match {
        field: FieldKey::LeaseServer,
        op: FilterOp::Eq,
        value: FilterValue::Text {
            value: server.into(),
        },
    };
    if d.policies.iter().any(|p| p.policy.filter == own) {
        return Err("This server already has its own rules.");
    }
    if d.policies.len() >= limit.min(MAX_POLICIES) {
        return Err("The router has the maximum number of source policies.");
    }
    let priority = base
        .policy
        .priority
        .checked_sub(1)
        .ok_or("Raise the priority number of this policy first: 0 is the lowest number.")?;
    let mut policy = base.policy;
    policy.id = None;
    policy.name = format!("{} · {server}", policy.name);
    policy.priority = priority;
    policy.filter = own;
    let local_token = d.next_policy;
    d.next_policy += 1;
    d.policies.push(PolicyDraft {
        local_token,
        priority: priority.to_string(),
        policy,
    });
    d.selected = Some(d.policies.len() - 1);
    d.epoch = d.epoch.wrapping_add(1);
    Ok(d.policies.len() - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn draft() -> StudioDraft {
        let v: serde_json::Value = serde_json::from_str(include_str!(
            "../../web-contract/tests/fixtures/studio/normal.json"
        ))
        .unwrap();
        StudioDraft::from(
            serde_json::from_value::<RouterSourceConfig>(
                v["source_configs"]["lq3-00000000000000a1"].clone(),
            )
            .unwrap(),
        )
    }
    #[test]
    fn a_group_card_finds_its_router_and_policy() {
        let node = |id: &str, kind: &str, source: &str| {
            serde_json::from_value(serde_json::json!({"id": id, "name": id, "parent": null,
                "kind": kind, "source_id": source, "capacity": {"mode": "automatic"},
                "alias": false, "active": true}))
            .unwrap()
        };
        let source = |id: &str, access: &str| {
            serde_json::from_value(
                serde_json::json!({"id": id, "name": id, "kind": "subscribers",
                "router_id": "r1", "access": access}),
            )
            .unwrap()
        };
        let s = TopologySummary {
            nodes: vec![
                node("g1", "group", "s-ppp"),
                node("g2", "group", "s-hs"),
                node("w1", "wan", "s-ppp"),
            ],
            sources: vec![source("s-ppp", "ppp"), source("s-hs", "hotspot")],
            ..TopologySummary::default()
        };
        assert_eq!(group_source(&s, "g1"), Some(("r1".into(), SourceKind::Ppp)));
        assert_eq!(group_source(&s, "g2"), None, "no v1 Hotspot rules");
        assert_eq!(group_source(&s, "w1"), None, "only group cards");
        let mut d = draft();
        d.selected = Some(0);
        assert!(select_group_policy(&mut d, SourceKind::Dhcp));
        assert_eq!(d.current().unwrap().policy.source, SourceKind::Dhcp);
        assert!(!select_group_policy(&mut d, SourceKind::Hotspot));
    }
    #[test]
    fn own_server_rules_copy_the_policy_with_a_server_filter_and_lower_priority() {
        let mut d = draft();
        select_group_policy(&mut d, SourceKind::Dhcp);
        let base = d.current().unwrap().clone();
        let i = split_for_server(&mut d, " site-a ", 32).unwrap();
        let p = &d.policies[i];
        assert_eq!(d.selected, Some(i));
        assert_eq!(p.policy.priority, base.policy.priority - 1);
        assert_eq!(p.priority, (base.policy.priority - 1).to_string());
        assert_eq!(p.policy.id, None);
        assert_eq!(p.policy.name, "DHCP clients · site-a");
        assert_eq!(p.policy.parent, base.policy.parent);
        assert!(matches!(&p.policy.filter,
            FilterExpr::Match { field: FieldKey::LeaseServer, op: FilterOp::Eq,
              value: FilterValue::Text { value } } if value == "site-a"));
        assert_ne!(p.local_token, base.local_token);
        assert!(
            split_for_server(&mut d, "site-a", 32).is_err(),
            "one split per server"
        );
        assert!(split_for_server(&mut d, "  ", 32).is_err());
    }
    #[test]
    fn the_split_keeps_the_policy_limit_and_rejects_ppp() {
        let mut d = draft();
        select_group_policy(&mut d, SourceKind::Ppp);
        assert!(
            split_for_server(&mut d, "site-a", 32).is_err(),
            "PPP has no v1 filter"
        );
        select_group_policy(&mut d, SourceKind::Dhcp);
        let base = d.selected;
        let count = d.policies.len();
        assert!(
            split_for_server(&mut d, "site-a", count).is_err(),
            "the caps limit"
        );
        for i in count..MAX_POLICIES {
            d.selected = base;
            split_for_server(&mut d, &format!("site-{i}"), 99).unwrap();
        }
        d.selected = base;
        assert_eq!(d.policies.len(), MAX_POLICIES);
        assert!(
            split_for_server(&mut d, "one-more", 99).is_err(),
            "32 per router"
        );
        d.selected = base;
        d.policies[base.unwrap()].policy.priority = 0;
        d.policies.truncate(2);
        assert!(
            split_for_server(&mut d, "site-z", 32).is_err(),
            "no priority below 0"
        );
    }
}
