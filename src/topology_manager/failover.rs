//! The temporary branch of a WAN failover (UX Phase 5). When no target of a subscriber is below
//! a WAN that is up, placement uses a copy of the nodes below the down WAN, below a WAN that is
//! up. The copies are in the evaluation catalog only, never in the registry.

use super::catalog::TopologyCatalog;
use super::layout::NodeKind;
use super::wan_health::WanSnapshot;
use std::collections::{BTreeSet, HashMap};

/// The text between the original node ID and the WAN ID in the ID of a copy.
pub const TEMP_MARK: &str = "~via~";

/// The ID of the copy of `node_id` below `wan_id`.
pub fn temp_id(node_id: &str, wan_id: &str) -> String {
    format!("{node_id}{TEMP_MARK}{wan_id}")
}

pub fn is_temp(id: &str) -> bool {
    id.contains(TEMP_MARK)
}

/// The original node ID of a copy, or `id` itself.
pub fn origin_of(id: &str) -> &str {
    id.split(TEMP_MARK).next().unwrap_or(id)
}

/// The evaluation catalog, and for each node below a down WAN its alternatives below the WANs
/// that are up (a copy, or an existing node of the same source or router).
#[derive(Debug, Clone, Default)]
pub struct Failover {
    pub catalog: TopologyCatalog,
    pub alternatives: HashMap<String, Vec<String>>,
}

/// `routable`: the WANs that the routing can use (`None`: every WAN that is up). Without a down
/// WAN, or without a WAN that is up, the catalog stays as it is.
pub fn evaluation_catalog(
    c: &TopologyCatalog,
    wan: &WanSnapshot,
    routable: Option<&BTreeSet<String>>,
) -> Failover {
    let excluded = |id: &str| wan.0.get(id).is_some_and(|s| s.excluded());
    let wans: Vec<&str> = c
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Wan)
        .map(|n| n.id.as_str())
        .collect();
    let down: Vec<&str> = wans.iter().copied().filter(|w| excluded(w)).collect();
    let up: Vec<&str> = wans
        .iter()
        .copied()
        .filter(|w| !excluded(w) && routable.is_none_or(|r| r.contains(*w)))
        .collect();
    let mut out = Failover {
        catalog: c.clone(),
        alternatives: HashMap::new(),
    };
    if down.is_empty() || up.is_empty() {
        return out;
    }
    let mut children: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, n) in c.nodes.iter().enumerate() {
        if let Some(p) = n.parent.as_deref() {
            children.entry(p).or_default().push(i);
        }
    }
    for w in &down {
        for u in &up {
            // A subscriber placed on the WAN node itself (a router's own WAN) moves to an up WAN.
            out.alternatives
                .entry(w.to_string())
                .or_default()
                .push(u.to_string());
            let mut stack: Vec<(usize, String)> = children
                .get(w)
                .into_iter()
                .flatten()
                .map(|&i| (i, u.to_string()))
                .collect();
            while let Some((i, parent)) = stack.pop() {
                let orig = &c.nodes[i];
                // An existing node of the same source or router below `parent` takes the copy.
                let same = out.catalog.nodes.iter().find(|n| {
                    n.parent.as_deref() == Some(parent.as_str())
                        && n.kind == orig.kind
                        && ((orig.source_id.is_some() && n.source_id == orig.source_id)
                            || (orig.router_id.is_some() && n.router_id == orig.router_id))
                });
                let id = match same {
                    Some(n) => n.id.clone(),
                    None => {
                        let mut copy = orig.clone();
                        copy.id = temp_id(&orig.id, u);
                        copy.parent = Some(parent.clone());
                        copy.address_list = None;
                        let id = copy.id.clone();
                        out.catalog.nodes.push(copy);
                        id
                    }
                };
                out.alternatives
                    .entry(orig.id.clone())
                    .or_default()
                    .push(id.clone());
                stack.extend(
                    children
                        .get(orig.id.as_str())
                        .into_iter()
                        .flatten()
                        .map(|&c| (c, id.clone())),
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topology_manager::wan_health::{WanState, WanStatus};

    fn down(ids: &[&str]) -> WanSnapshot {
        WanSnapshot(
            ids.iter()
                .map(|id| {
                    (
                        id.to_string(),
                        WanStatus {
                            state: WanState::Unavailable,
                            quality: None,
                            down_since: None,
                        },
                    )
                })
                .collect(),
        )
    }

    #[test]
    fn ids_of_a_copy_round_trip() {
        let id = temp_id("group1", "wan2");
        assert!(is_temp(&id));
        assert!(!is_temp("group1"));
        assert_eq!(origin_of(&id), "group1");
        assert_eq!(origin_of("group1"), "group1");
    }

    #[test]
    fn an_existing_instance_takes_the_place_of_a_copy() {
        let c = crate::topology_manager::catalog::tests::catalog();
        let f = evaluation_catalog(&c, &down(&["wan1"]), None);
        assert_eq!(
            f.catalog.nodes.len(),
            c.nodes.len(),
            "group2 is below wan2 already"
        );
        assert_eq!(f.alternatives["group1"], vec!["group2".to_string()]);
    }

    #[test]
    fn no_copy_without_a_down_wan_or_without_an_up_wan() {
        let c = crate::topology_manager::catalog::tests::catalog();
        assert!(
            evaluation_catalog(&c, &WanSnapshot::default(), None)
                .alternatives
                .is_empty()
        );
        assert!(
            evaluation_catalog(&c, &down(&["wan1", "wan2"]), None)
                .alternatives
                .is_empty()
        );
    }
}
