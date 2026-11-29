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

/// A copy of the selected PPP policy for one PPP profile: filter `account.profile = profile`, a
/// lower priority number, and its own capacity. Returns the new policy index.
pub(crate) fn split_for_profile(
    d: &mut StudioDraft,
    profile: &str,
    limit: usize,
) -> Result<usize, &'static str> {
    let profile = profile.trim();
    if profile.is_empty() {
        return Err("Enter the exact PPP profile name.");
    }
    let base = d.current().cloned().ok_or("Select a PPP policy first.")?;
    if base.policy.source != SourceKind::Ppp {
        return Err("Only a PPP policy can have rules for one profile.");
    }
    if !matches!(
        base.policy.group,
        GroupRule::ByField {
            field: FieldKey::AccountProfile
        }
    ) {
        return Err("Group the PPP policy by profile first.");
    }
    let own = FilterExpr::Match {
        field: FieldKey::AccountProfile,
        op: FilterOp::Eq,
        value: FilterValue::Text {
            value: profile.into(),
        },
    };
    if d.policies.iter().any(|p| p.policy.filter == own) {
        return Err("This profile already has its own rules.");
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
    policy.name = format!("{} · {profile}", policy.name);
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

/// The serde `kind` name of a rate source, as `rates_off` names it.
pub(crate) fn kind_of(r: &RateSource) -> String {
    serde_json::to_value(r)
        .ok()
        .and_then(|v| v["kind"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Apply one PPP order edit to the selected policy, then copy its order and switches to every
/// PPP policy of the router: a profile policy uses the order of the base policy (the service
/// refuses a difference), also when the policies differed before.
fn every_ppp(d: &mut StudioDraft, edit: impl Fn(&mut SourcePolicyDraft)) {
    let Some(i) = d.selected.filter(|&i| i < d.policies.len()) else {
        return;
    };
    edit(&mut d.policies[i].policy);
    let (rates, off) = (
        d.policies[i].policy.rates.clone(),
        d.policies[i].policy.rates_off.clone(),
    );
    for p in d
        .policies
        .iter_mut()
        .filter(|p| p.policy.source == SourceKind::Ppp)
    {
        p.policy.rates = rates.clone();
        p.policy.rates_off = off.clone();
    }
    d.epoch = d.epoch.wrapping_add(1);
}

/// Switch the PPP rate source at `index` on or off. It keeps its place. The subscriber override
/// stays on, and one source after it stays on.
pub(crate) fn toggle_rate(d: &mut StudioDraft, index: usize) -> Result<(), &'static str> {
    let p = &d.current().ok_or("Select a PPP policy first.")?.policy;
    if p.source != SourceKind::Ppp {
        return Err("Only the PPP order has switches.");
    }
    let r = p
        .rates
        .get(index)
        .ok_or("This rate source does not exist.")?;
    if *r == RateSource::SubscriberOverride {
        return Err("The subscriber override is always on.");
    }
    if *r == RateSource::Settings {
        return Err("The default rate is the PPP fallback: it stays on.");
    }
    let kind = kind_of(r);
    let off = p.rates_off.contains(&kind);
    let on_after = p.rates[1..]
        .iter()
        .filter(|x| !p.rates_off.contains(&kind_of(x)))
        .count();
    if !off && on_after <= 1 {
        return Err("Keep one rate source on.");
    }
    every_ppp(d, |p| {
        if off {
            p.rates_off.retain(|k| *k != kind);
        } else if !p.rates_off.contains(&kind) {
            p.rates_off.push(kind.clone());
        }
    });
    Ok(())
}

/// Move the PPP rate source at `index` by `delta` places. The subscriber override stays first.
pub(crate) fn move_ppp_rate(
    d: &mut StudioDraft,
    index: usize,
    delta: isize,
) -> Result<(), &'static str> {
    let len = d
        .current()
        .ok_or("Select a PPP policy first.")?
        .policy
        .rates
        .len();
    let to = index
        .checked_add_signed(delta)
        .ok_or("This rate source cannot move there.")?;
    if index == 0 || to == 0 || to >= len || index >= len {
        return Err("The subscriber override stays first.");
    }
    every_ppp(d, |p| {
        if index < p.rates.len() && to < p.rates.len() {
            p.rates.swap(index, to);
        }
    });
    Ok(())
}

/// Add a PPP rate source at the end of the order of every PPP policy.
pub(crate) fn add_ppp_rate(d: &mut StudioDraft, r: RateSource) -> Result<(), &'static str> {
    let p = &d.current().ok_or("Select a PPP policy first.")?.policy;
    if p.rates.iter().any(|x| kind_of(x) == kind_of(&r)) {
        return Err("This rate source is in the order already.");
    }
    every_ppp(d, |p| p.rates.push(r.clone()));
    Ok(())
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
    /// The fixture with its PPP policy as a base: no filter, a short PPP order.
    fn ppp_draft() -> StudioDraft {
        let mut d = draft();
        select_group_policy(&mut d, SourceKind::Ppp);
        let i = d.selected.unwrap();
        d.policies[i].policy.filter = FilterExpr::All { rules: vec![] };
        d.policies[i].policy.rates = vec![
            RateSource::SubscriberOverride,
            RateSource::ProfileName,
            RateSource::Settings,
        ];
        d
    }

    #[test]
    fn own_profile_rules_copy_the_base_with_a_profile_filter() {
        let mut d = ppp_draft();
        let base = d.current().unwrap().clone();
        let at = split_for_profile(&mut d, " Gold ", 32).unwrap();
        let own = &d.policies[at].policy;
        assert_eq!(
            own.filter,
            FilterExpr::Match {
                field: FieldKey::AccountProfile,
                op: FilterOp::Eq,
                value: FilterValue::Text {
                    value: "Gold".into()
                },
            }
        );
        assert_eq!(
            (own.rates.clone(), own.parent.clone()),
            (base.policy.rates, base.policy.parent)
        );
        assert_eq!(own.priority + 1, base.policy.priority);
        assert!(
            split_for_profile(&mut d, "Gold", 32).is_err(),
            "one rule set per profile"
        );
        let full = d.policies.len();
        assert!(split_for_profile(&mut d, "Silver", full).is_err(), "limit");
        assert!(split_for_profile(&mut d, " ", 32).is_err());
        let mut fixed = ppp_draft();
        let i = fixed.selected.unwrap();
        fixed.policies[i].policy.group = GroupRule::Fixed { name: "PPP".into() };
        assert!(
            split_for_profile(&mut fixed, "Gold", 32).is_err(),
            "base grouped by profile"
        );
    }

    #[test]
    fn toggle_rate_keeps_the_place_and_refuses_the_last_source() {
        let mut d = ppp_draft();
        split_for_profile(&mut d, "Gold", 32).unwrap();
        select_group_policy(&mut d, SourceKind::Ppp);
        // index 1 is profile_name; the order keeps it.
        toggle_rate(&mut d, 1).unwrap();
        for p in d
            .policies
            .iter()
            .filter(|p| p.policy.source == SourceKind::Ppp)
        {
            assert_eq!(p.policy.rates.len(), 3);
            assert_eq!(
                p.policy.rates_off,
                vec!["profile_name".to_string()],
                "every PPP policy"
            );
        }
        assert!(toggle_rate(&mut d, 2).is_err(), "the default rate stays on");
        assert!(
            toggle_rate(&mut d, 0).is_err(),
            "the subscriber override stays on"
        );
        toggle_rate(&mut d, 1).unwrap();
        assert!(d.current().unwrap().policy.rates_off.is_empty());
    }

    #[test]
    fn ppp_order_edits_apply_to_every_ppp_policy() {
        let mut d = ppp_draft();
        split_for_profile(&mut d, "Gold", 32).unwrap();
        move_ppp_rate(&mut d, 2, -1).unwrap();
        add_ppp_rate(&mut d, RateSource::ProfileRateLimit).unwrap();
        assert!(
            add_ppp_rate(&mut d, RateSource::ProfileRateLimit).is_err(),
            "once"
        );
        for p in d
            .policies
            .iter()
            .filter(|p| p.policy.source == SourceKind::Ppp)
        {
            assert_eq!(
                p.policy.rates,
                vec![
                    RateSource::SubscriberOverride,
                    RateSource::Settings,
                    RateSource::ProfileName,
                    RateSource::ProfileRateLimit,
                ]
            );
        }
        assert!(
            move_ppp_rate(&mut d, 1, -1).is_err(),
            "the subscriber override stays first"
        );
        // A profile policy that differs gets the order of the selected policy back.
        let gold = d.policies.len() - 1;
        d.policies[gold].policy.rates.pop();
        d.selected = d.policies.iter().position(|p| {
            p.policy.source == SourceKind::Ppp
                && matches!(&p.policy.filter, FilterExpr::All { rules } if rules.is_empty())
        });
        move_ppp_rate(&mut d, 2, 1).unwrap();
        let base = d.current().unwrap().policy.rates.clone();
        assert_eq!(d.policies[gold].policy.rates, base);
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
