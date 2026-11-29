//! Service events of the WAN failover for the history (UX Phase 5): failover, failback, and
//! the result of a Rebalance. A failover is no registry change, so the events have their own
//! file in the state directory.

use super::routing_balance::{ReasonKind, RoutingState};
use std::collections::BTreeMap;
use std::path::Path;

/// In the `topology-manager` folder of the state directory.
pub const FILE: &str = "wan-events.json";
/// The file keeps the last events only.
pub const MAX: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WanEvent {
    pub at: u64,
    pub text: String,
}

/// The saved events, oldest first. A missing or damaged file gives none.
pub fn load(dir: &Path) -> Vec<WanEvent> {
    std::fs::read(dir.join(FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Add `events` and keep the last `MAX`.
pub fn record(dir: &Path, events: &[WanEvent]) -> anyhow::Result<()> {
    if events.is_empty() {
        return Ok(());
    }
    let mut all = load(dir);
    all.extend_from_slice(events);
    let cut = all.len().saturating_sub(MAX);
    all.drain(..cut);
    crate::files::write_private(&dir.join(FILE), &serde_json::to_vec(&all)?)
}

/// The WAN name of each node ID of `catalog`, for `from_reasons`.
pub fn names(catalog: Option<&super::catalog::TopologyCatalog>) -> impl Fn(&str) -> String + '_ {
    move |id: &str| {
        catalog
            .and_then(|c| c.nodes.iter().find(|n| n.id == id))
            .map_or_else(|| id.to_string(), |n| n.name.clone())
    }
}

/// Subscriber ID to the WAN its shaping left and the WAN it uses (from the preview).
pub type Moves = BTreeMap<String, (String, String)>;

/// Events from the shaping moves of two cycles, for a service without the WAN writer (the
/// routing keeps no reason then): a new move is a failover, a move that ended a failback.
pub fn from_moves(
    previous: &Moves,
    next: &Moves,
    name: &dyn Fn(&str) -> String,
    now: u64,
) -> Vec<WanEvent> {
    let mut down: BTreeMap<(String, String), u64> = BTreeMap::new();
    let mut back: BTreeMap<String, u64> = BTreeMap::new();
    for (id, pair) in next {
        if previous.get(id) != Some(pair) {
            *down.entry(pair.clone()).or_default() += 1;
        }
    }
    for (id, (from, _)) in previous {
        if !next.contains_key(id) {
            *back.entry(from.clone()).or_default() += 1;
        }
    }
    let plural = |n: u64| if n == 1 { "" } else { "s" };
    down.into_iter()
        .map(|((from, to), n)| WanEvent {
            at: now,
            text: format!(
                "{} down · {n} subscriber{} to {}",
                name(&from),
                plural(n),
                name(&to)
            ),
        })
        .chain(back.into_iter().map(|(from, n)| WanEvent {
            at: now,
            text: format!(
                "{} back · {n} subscriber{} returned",
                name(&from),
                plural(n)
            ),
        }))
        .collect()
}

/// One event for each kind and WAN pair of the subscribers whose reason changed from
/// `previous` to `next`. `name`: the WAN name of a node ID.
pub fn from_reasons(
    previous: &RoutingState,
    next: &RoutingState,
    name: &dyn Fn(&str) -> String,
    now: u64,
) -> Vec<WanEvent> {
    let mut groups: BTreeMap<(u8, String, String), u64> = BTreeMap::new();
    for (id, reason) in &next.reasons {
        if previous.reasons.get(id) == Some(reason) {
            continue;
        }
        let (Some(from), Some(to)) = (reason.from.as_deref(), next.assigned.get(id)) else {
            continue;
        };
        let order = match reason.kind {
            ReasonKind::Failover => 0,
            ReasonKind::Failback => 1,
            ReasonKind::Rebalance => 2,
            _ => continue,
        };
        *groups
            .entry((order, from.to_string(), to.clone()))
            .or_default() += 1;
    }
    let plural = |n: u64| if n == 1 { "" } else { "s" };
    groups
        .into_iter()
        .map(|((order, from, to), n)| {
            let (from, to) = (name(&from), name(&to));
            let text = match order {
                0 => format!("{from} down · {n} subscriber{} to {to}", plural(n)),
                1 => format!("{to} back · {n} subscriber{} returned", plural(n)),
                _ => format!("Rebalanced · {n} subscriber{} {from} → {to}", plural(n)),
            };
            WanEvent { at: now, text }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topology_manager::routing_balance::WanReason;

    fn state(moves: &[(&str, &str, ReasonKind, &str)]) -> RoutingState {
        let mut s = RoutingState::default();
        for (id, to, kind, from) in moves {
            s.assigned.insert(id.to_string(), to.to_string());
            s.reasons.insert(
                id.to_string(),
                WanReason {
                    kind: *kind,
                    from: Some(from.to_string()),
                    at: 1,
                },
            );
        }
        s
    }

    fn upper(id: &str) -> String {
        id.to_uppercase()
    }

    #[test]
    fn events_group_moves_by_wan_pair() {
        let moves: Vec<(String, &str, ReasonKind, &str)> = (0..37)
            .map(|i| (format!("s{i}"), "wan2", ReasonKind::Failover, "wan1"))
            .collect();
        let refs: Vec<_> = moves
            .iter()
            .map(|(a, b, c, d)| (a.as_str(), *b, *c, *d))
            .collect();
        let next = state(&refs);
        let events = from_reasons(&RoutingState::default(), &next, &upper, 9);
        assert_eq!(
            events,
            vec![WanEvent {
                at: 9,
                text: "WAN1 down · 37 subscribers to WAN2".into()
            }]
        );
        assert!(
            from_reasons(&next, &next, &upper, 10).is_empty(),
            "no change, no event"
        );
        let back = state(&[("s0", "wan1", ReasonKind::Failback, "wan2")]);
        assert_eq!(
            from_reasons(&next, &back, &upper, 11)[0].text,
            "WAN1 back · 1 subscriber returned"
        );
        let moved = state(&[("s0", "wan2", ReasonKind::Rebalance, "wan1")]);
        assert_eq!(
            from_reasons(&RoutingState::default(), &moved, &upper, 12)[0].text,
            "Rebalanced · 1 subscriber WAN1 → WAN2"
        );
    }

    #[test]
    fn shaping_moves_give_failover_and_failback_events() {
        let moves = |n: usize| -> BTreeMap<String, (String, String)> {
            (0..n)
                .map(|i| (format!("s{i}"), ("wan1".to_string(), "wan2".to_string())))
                .collect()
        };
        let none = BTreeMap::new();
        assert_eq!(
            from_moves(&none, &moves(3), &upper, 5)[0].text,
            "WAN1 down · 3 subscribers to WAN2"
        );
        assert!(from_moves(&moves(3), &moves(3), &upper, 6).is_empty());
        assert_eq!(
            from_moves(&moves(3), &none, &upper, 7)[0].text,
            "WAN1 back · 3 subscribers returned"
        );
    }

    #[test]
    fn the_file_keeps_the_last_100() {
        let dir = tempfile::tempdir().unwrap();
        let events: Vec<_> = (0..150)
            .map(|i| WanEvent {
                at: i,
                text: format!("e{i}"),
            })
            .collect();
        record(dir.path(), &events[..120]).unwrap();
        record(dir.path(), &events[120..]).unwrap();
        let saved = load(dir.path());
        assert_eq!(saved.len(), MAX);
        assert_eq!(saved[0].at, 50);
        assert_eq!(saved[99].at, 149);
    }
}
