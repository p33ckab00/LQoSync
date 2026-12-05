//! WAN planner: health, home WAN, balance, failover. Pure: no I/O.

use crate::corerouter::CoreSnapshot;
use crate::settings::Settings;
use crate::speed::parse_rate;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::net::Ipv4Addr;

/// One online client with an IPv4 address.
#[derive(Clone, Debug)]
pub struct WanClient {
    /// Memory key: PPP user name, DHCP MAC or Hotspot user.
    pub key: String,
    pub circuit: String,
    pub ip: Ipv4Addr,
    /// Max download, Mbps.
    pub down: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct WanState {
    /// Client key to home WAN.
    pub home: BTreeMap<String, Home>,
    /// WAN name to health.
    pub health: BTreeMap<String, Health>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Home {
    pub wan: String,
    pub last_seen: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Health {
    pub down: bool,
    pub up_since: Option<u64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Event {
    Down {
        wan: String,
        moved: usize,
        to: Vec<String>,
    },
    Up {
        wan: String,
        moved: usize,
    },
    AllDown,
}

impl Event {
    pub fn text(&self) -> String {
        match self {
            Event::Down { wan, to, .. } if to.is_empty() => format!("{wan} down: no client moved"),
            Event::Down { wan, moved, to } => {
                format!("{wan} down: {moved} clients moved to {}", to.join(", "))
            }
            Event::Up { wan, moved } => format!("{wan} up: {moved} clients moved back"),
            Event::AllDown => "all WANs down: no client moved".into(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct WanLine {
    pub name: String,
    /// `up`, `down` or `unknown: <why>`.
    pub state: String,
    /// Download capacity, Mbps.
    pub capacity: f64,
    pub target_pct: f64,
    pub actual_pct: f64,
    pub clients: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Planned {
    /// Address to (list, circuit).
    pub entries: BTreeMap<Ipv4Addr, (String, String)>,
    pub events: Vec<Event>,
    pub lines: Vec<WanLine>,
    pub moves: usize,
    pub warnings: Vec<String>,
}

/// One cycle of WAN decisions (spec 10.2-10.4). Updates `st`; the caller saves it.
/// `balance`: allow balance moves (only in a cycle that writes the lists).
pub fn plan(
    s: &Settings,
    core: &CoreSnapshot,
    clients: &[WanClient],
    st: &mut WanState,
    now: u64,
    balance: bool,
) -> Planned {
    let mut out = Planned {
        warnings: core.warnings.clone(),
        ..Planned::default()
    };
    let n = s.wan.len();
    if n == 0 {
        return out;
    }
    let cap: Vec<f64> = (s.wan.iter())
        .map(|w| parse_rate(&w.capacity).map_or(0.0, |r| r.down))
        .collect();

    // 1. Health (spec 10.4). Unknown keeps the stored up/down flag; it only ends a recovery.
    let stored_down =
        |st: &WanState, i: usize| st.health.get(&s.wan[i].name).is_some_and(|h| h.down);
    let was_down: Vec<bool> = (0..n).map(|i| stored_down(st, i)).collect();
    // Stored down, and up (not unknown) in each cycle since `up_since`.
    let recovering = |st: &WanState| -> Vec<bool> {
        (s.wan.iter())
            .map(|w| (st.health.get(&w.name)).is_some_and(|h| h.down && h.up_since.is_some()))
            .collect()
    };
    let was_rec = recovering(st);
    let mut unknown: Vec<Option<String>> = vec![None; n];
    for (i, w) in s.wan.iter().enumerate() {
        let mut missing: Vec<&str> = Vec::new();
        if !core.running.contains_key(&w.interface) {
            missing.push(&w.interface);
        }
        missing.extend(
            w.netwatch
                .iter()
                .filter(|c| !core.netwatch.contains_key(*c))
                .map(String::as_str),
        );
        let probes = || w.netwatch.iter().map(|c| core.netwatch[c].as_str());
        let raw = if !missing.is_empty() {
            Err(format!(
                "{} not found on the core router",
                missing.join(", ")
            ))
        } else if !core.running[&w.interface] || probes().all(|p| p == "down") {
            Ok(false)
        } else if probes().any(|p| p == "up") {
            Ok(true)
        } else {
            Err("no netwatch entry up or down".to_string())
        };
        let up = match raw {
            Ok(up) => up,
            Err(why) => {
                out.warnings
                    .push(format!("WAN {}: health unknown: {why}", w.name));
                unknown[i] = Some(why);
                // Failback needs up "without a break": an unknown cycle is a break.
                if let Some(h) = st.health.get_mut(&w.name)
                    && h.down
                {
                    h.up_since = None;
                }
                continue;
            }
        };
        let h = st.health.entry(w.name.clone()).or_default();
        if !up {
            if !h.down {
                out.events.push(Event::Down {
                    wan: w.name.clone(),
                    moved: 0,
                    to: Vec::new(),
                });
            }
            h.down = true;
            h.up_since = None;
        } else if h.down {
            let since = *h.up_since.get_or_insert(now);
            if now.saturating_sub(since) >= s.failover.up_after_seconds {
                *h = Health::default();
                out.events.push(Event::Up {
                    wan: w.name.clone(),
                    moved: 0,
                });
            }
        }
    }
    let down: Vec<bool> = (0..n).map(|i| stored_down(st, i)).collect();
    let ok: Vec<bool> = down.iter().map(|d| !d).collect();

    // 2. One entry per address: the first client keeps it.
    let mut seen = HashSet::new();
    let mut cl: Vec<&WanClient> = Vec::new();
    for c in clients {
        if seen.insert(c.ip) {
            cl.push(c);
        } else {
            out.warnings.push(format!(
                "address {}: also used by another client, no entry for {}",
                c.ip, c.circuit
            ));
        }
    }
    let dl: Vec<f64> = cl.iter().map(|c| c.down).collect();

    // 3. Home: stored, else owned entry, else range list, else the largest gap.
    // During a failover the owned entries show the failover WAN, not the home.
    let failover = down.contains(&true);
    let pos = |f: &dyn Fn(&crate::settings::Wan) -> bool| s.wan.iter().position(f);
    let first: Vec<Option<usize>> = (cl.iter())
        .map(|c| {
            let ip = u32::from(c.ip);
            (st.home.get(&c.key).and_then(|h| pos(&|w| w.name == h.wan)))
                .or_else(|| {
                    core.owned
                        .iter()
                        .filter(|o| !failover && o.circuit == c.circuit)
                        .find_map(|o| pos(&|w| w.list == o.list))
                })
                .or_else(|| {
                    pos(&|w| {
                        core.ranges
                            .get(&w.ranges)
                            .is_some_and(|r| r.iter().any(|&(lo, hi)| (lo..=hi).contains(&ip)))
                    })
                })
        })
        .collect();
    let mut load = vec![0.0; n];
    for (k, h) in first.iter().enumerate() {
        if let Some(h) = *h {
            load[h] += dl[k];
        }
    }
    let fill = if ok.contains(&true) {
        ok.clone()
    } else {
        vec![true; n]
    };
    let mut home: Vec<usize> = Vec::with_capacity(cl.len());
    for (k, h) in first.into_iter().enumerate() {
        let h = h.unwrap_or_else(|| {
            let total: f64 = (0..n).filter(|&i| fill[i]).map(|i| load[i]).sum::<f64>() + dl[k];
            let i = largest_gap(&load, &fill, &cap, total);
            load[i] += dl[k];
            i
        });
        home.push(h);
    }

    // 4. Balance among WANs that are not down. Not in a cycle with a WAN event.
    if balance && out.events.is_empty() {
        let sumcap: f64 = (0..n).filter(|&i| ok[i]).map(|i| cap[i]).sum();
        while out.moves < s.balance.max_moves_per_cycle {
            let mut load = vec![0.0; n];
            for (k, &h) in home.iter().enumerate() {
                load[h] += dl[k];
            }
            let total: f64 = (0..n).filter(|&i| ok[i]).map(|i| load[i]).sum();
            if total <= 0.0 {
                break;
            }
            let excess = |i: usize| load[i] * 100.0 / total - cap[i] * 100.0 / sumcap;
            let by_excess = |a: &usize, b: &usize| excess(*a).total_cmp(&excess(*b));
            let oks = || (0..n).filter(|&i| ok[i]);
            let (Some(over), Some(under)) = (oks().max_by(by_excess), oks().min_by(by_excess))
            else {
                break;
            };
            if excess(over) <= s.balance.tolerance_pct {
                break;
            }
            let smallest = (0..cl.len())
                .filter(|&k| home[k] == over && dl[k] > 0.0)
                .min_by(|a, b| dl[*a].total_cmp(&dl[*b]));
            // A move that does not lower the top excess only swaps the problem (and drops connections).
            match smallest {
                Some(k) if excess(under) + dl[k] * 100.0 / total < excess(over) => {
                    home[k] = under;
                    out.moves += 1;
                }
                _ => break,
            }
        }
    }
    for (c, &h) in cl.iter().zip(&home) {
        st.home.insert(
            c.key.clone(),
            Home {
                wan: s.wan[h].name.clone(),
                last_seen: now,
            },
        );
    }
    let grace = s.runtime.grace_seconds;
    st.home
        .retain(|_, h| now.saturating_sub(h.last_seen) <= grace);

    // 5. Current WAN, and the clients each event moved.
    // A client whose home WAN recovers keeps its current list, if that WAN is up or also
    // recovers: an uneven recovery after an all-down must not move it away and back.
    let rec = recovering(st);
    let now_on: Vec<Option<usize>> = (cl.iter())
        .map(|c| {
            (core.owned.iter())
                .find(|o| o.circuit == c.circuit)
                .and_then(|o| pos(&|w| w.list == o.list))
        })
        .collect();
    let keep = |down: &[bool], rec: &[bool]| -> Vec<Option<usize>> {
        (0..cl.len())
            .map(|k| {
                let h = home[k];
                (down[h] && rec[h])
                    .then(|| now_on[k].filter(|&j| !down[j] || rec[j]))
                    .flatten()
            })
            .collect()
    };
    let pre = place(&home, &dl, &was_down, &cap, &keep(&was_down, &was_rec));
    let cur = place(&home, &dl, &down, &cap, &keep(&down, &rec));
    for e in &mut out.events {
        match e {
            Event::Down { wan, moved, to } => {
                let x = pos(&|w| &w.name == wan).unwrap_or(n);
                let ks: Vec<usize> = (0..cl.len())
                    .filter(|&k| pre[k] == x && cur[k] != x)
                    .collect();
                *moved = ks.len();
                *to = (0..n)
                    .filter(|i| ks.iter().any(|&k| cur[k] == *i))
                    .map(|i| s.wan[i].name.clone())
                    .collect();
            }
            Event::Up { wan, moved } => {
                let x = pos(&|w| &w.name == wan).unwrap_or(n);
                *moved = (0..cl.len())
                    .filter(|&k| home[k] == x && pre[k] != x && cur[k] == x)
                    .count();
            }
            Event::AllDown => {}
        }
    }
    let any_down_event = out.events.iter().any(|e| matches!(e, Event::Down { .. }));
    if !ok.contains(&true) && any_down_event {
        out.events.push(Event::AllDown);
    }

    // 6. Entries and status lines.
    for (k, c) in cl.iter().enumerate() {
        out.entries
            .insert(c.ip, (s.wan[cur[k]].list.clone(), c.circuit.clone()));
    }
    let total: f64 = dl.iter().sum();
    let sumcap: f64 = (0..n).filter(|&i| ok[i]).map(|i| cap[i]).sum();
    out.lines = (s.wan.iter().enumerate())
        .map(|(i, w)| {
            let on: Vec<usize> = (0..cl.len()).filter(|&k| cur[k] == i).collect();
            let used: f64 = on.iter().map(|&k| dl[k]).sum();
            WanLine {
                name: w.name.clone(),
                state: match (&unknown[i], down[i]) {
                    (Some(why), _) => format!("unknown: {why}"),
                    (None, true) => "down".into(),
                    (None, false) => "up".into(),
                },
                capacity: cap[i],
                target_pct: if ok[i] { cap[i] * 100.0 / sumcap } else { 0.0 },
                actual_pct: if total > 0.0 {
                    used * 100.0 / total
                } else {
                    0.0
                },
                clients: on.len(),
            }
        })
        .collect();
    out
}

/// The `ok` WAN furthest below its capacity share of `total`; the first one on a tie.
fn largest_gap(load: &[f64], ok: &[bool], cap: &[f64], total: f64) -> usize {
    let sumcap: f64 = (0..cap.len()).filter(|&i| ok[i]).map(|i| cap[i]).sum();
    let mut best: Option<(usize, f64)> = None;
    for i in (0..cap.len()).filter(|&i| ok[i]) {
        let gap = cap[i] / sumcap * total - load[i];
        if best.is_none_or(|(_, g)| gap > g) {
            best = Some((i, gap));
        }
    }
    best.map_or(0, |b| b.0)
}

/// Current WAN of each client: its home if not down, else `keep`, else the largest gap,
/// largest client first. All WANs down: everyone stays on the home WAN.
fn place(
    home: &[usize],
    dl: &[f64],
    down: &[bool],
    cap: &[f64],
    keep: &[Option<usize>],
) -> Vec<usize> {
    if down.iter().all(|d| *d) {
        return home.to_vec();
    }
    let ok: Vec<bool> = down.iter().map(|d| !d).collect();
    let mut cur = home.to_vec();
    for (k, j) in keep.iter().enumerate() {
        if let Some(j) = *j {
            cur[k] = j;
        }
    }
    let mut load = vec![0.0; cap.len()];
    for (k, &w) in cur.iter().enumerate() {
        if ok[w] {
            load[w] += dl[k];
        }
    }
    let total: f64 = dl.iter().sum();
    let mut out: Vec<usize> = (0..home.len())
        .filter(|&k| down[home[k]] && keep[k].is_none())
        .collect();
    out.sort_by(|a, b| dl[*b].total_cmp(&dl[*a]));
    for k in out {
        let i = largest_gap(&load, &ok, cap, total);
        cur[k] = i;
        load[i] += dl[k];
    }
    cur
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corerouter::Owned;

    const EX: &str = include_str!("../settings.example.toml");

    fn settings() -> Settings {
        toml::from_str(EX).unwrap()
    }

    /// Both WANs up. WAN1-CUSTOMERS = 10.1.0.0/16, WAN2-CUSTOMERS = 10.2.0.0/16.
    fn core() -> CoreSnapshot {
        let mut c = CoreSnapshot::default();
        for i in ["pppoe-out1", "pppoe-out2"] {
            c.running.insert(i.into(), true);
        }
        for n in [
            "lqosync wan1 a",
            "lqosync wan1 b",
            "lqosync wan2 a",
            "lqosync wan2 b",
        ] {
            c.netwatch.insert(n.into(), "up".into());
        }
        c.ranges
            .insert("WAN1-CUSTOMERS".into(), vec![(0x0A01_0000, 0x0A01_FFFF)]);
        c.ranges
            .insert("WAN2-CUSTOMERS".into(), vec![(0x0A02_0000, 0x0A02_FFFF)]);
        c
    }

    fn client(key: &str, ip: &str, down: f64) -> WanClient {
        WanClient {
            key: key.into(),
            circuit: format!("C-{key}"),
            ip: ip.parse().unwrap(),
            down,
        }
    }

    /// `n` clients of 10 Mbps in the range of WAN `w` (1 or 2).
    fn on(w: u8, n: usize) -> Vec<WanClient> {
        (0..n)
            .map(|i| client(&format!("w{w}c{i}"), &format!("10.{w}.0.{}", i + 1), 10.0))
            .collect()
    }

    fn list_of(p: &Planned, ip: &str) -> String {
        p.entries[&ip.parse::<Ipv4Addr>().unwrap()].0.clone()
    }

    /// The entries of `p` as owned entries: the core router after a written cycle.
    fn owned_from(p: &Planned) -> Vec<Owned> {
        (p.entries.iter().enumerate())
            .map(|(i, (a, (l, c)))| Owned {
                id: format!("*{i}"),
                list: l.clone(),
                address: *a,
                circuit: c.clone(),
                disabled: false,
            })
            .collect()
    }

    fn home(st: &WanState, key: &str) -> String {
        st.home[key].wan.clone()
    }

    #[test]
    fn first_run_adopts_range_wan() {
        let mut st = WanState::default();
        let c = vec![client("a", "10.2.0.5", 10.0), client("b", "10.1.0.5", 10.0)];
        let p = plan(&settings(), &core(), &c, &mut st, 1000, true);
        assert_eq!(list_of(&p, "10.2.0.5"), "via-WAN2");
        assert_eq!(list_of(&p, "10.1.0.5"), "via-WAN1");
        assert_eq!(p.entries[&c[0].ip].1, "C-a");
        assert_eq!(home(&st, "a"), "WAN2");
        assert_eq!(st.home["a"].last_seen, 1000);
        assert_eq!(p.moves, 0);
        assert!(p.events.is_empty());
    }

    #[test]
    fn owned_entry_beats_range() {
        let mut st = WanState::default();
        let mut core = core();
        core.owned.push(Owned {
            id: "*1".into(),
            list: "via-WAN1".into(),
            address: "10.2.0.9".parse().unwrap(),
            circuit: "C-a".into(),
            disabled: false,
        });
        let c = vec![client("a", "10.2.0.5", 10.0), client("b", "10.2.0.6", 10.0)];
        let p = plan(&settings(), &core, &c, &mut st, 1000, true);
        assert_eq!(list_of(&p, "10.2.0.5"), "via-WAN1");
        assert_eq!(list_of(&p, "10.2.0.6"), "via-WAN2");
        assert_eq!(home(&st, "a"), "WAN1");
        assert_eq!(p.moves, 0);
    }

    #[test]
    fn new_address_keeps_home() {
        let mut st = WanState::default();
        st.home.insert(
            "a".into(),
            Home {
                wan: "WAN1".into(),
                last_seen: 900,
            },
        );
        let c = vec![
            client("a", "10.2.0.77", 10.0),
            client("b", "10.2.0.6", 10.0),
        ];
        let p = plan(&settings(), &core(), &c, &mut st, 1000, true);
        assert_eq!(list_of(&p, "10.2.0.77"), "via-WAN1");
        assert_eq!(home(&st, "a"), "WAN1");
        assert_eq!(st.home["a"].last_seen, 1000);
    }

    #[test]
    fn balance_moves_smallest_first_and_respects_limit() {
        let mut st = WanState::default();
        // Out of input order on purpose: c1 has the smallest download.
        let c: Vec<_> = [7, 3, 10, 1, 5, 9, 2, 8, 4, 6]
            .iter()
            .map(|&d| client(&format!("c{d}"), &format!("10.2.0.{d}"), d as f64))
            .collect();
        let p = plan(&settings(), &core(), &c, &mut st, 1000, true);
        assert_eq!(p.moves, 5);
        for d in 1..=10 {
            let want = if d <= 5 { "WAN1" } else { "WAN2" };
            assert_eq!(home(&st, &format!("c{d}")), want, "c{d}");
            assert_eq!(list_of(&p, &format!("10.2.0.{d}")), format!("via-{want}"));
        }
        // Next cycle continues; it stops when the WANs are within tolerance.
        let p = plan(&settings(), &core(), &c, &mut st, 1020, true);
        assert_eq!(p.moves, 2);
        assert_eq!(home(&st, "c6"), "WAN1");
        assert_eq!(home(&st, "c7"), "WAN1");
        let p = plan(&settings(), &core(), &c, &mut st, 1040, true);
        assert_eq!(p.moves, 0);
    }

    #[test]
    fn within_tolerance_no_moves() {
        let mut st = WanState::default();
        // 59/41: WAN1 is 9 points above its target of 50.
        let c = vec![client("a", "10.1.0.1", 59.0), client("b", "10.2.0.1", 41.0)];
        let p = plan(&settings(), &core(), &c, &mut st, 1000, true);
        assert_eq!(p.moves, 0);
        assert_eq!(home(&st, "a"), "WAN1");
        assert_eq!(home(&st, "b"), "WAN2");
        let w1 = &p.lines[0];
        assert_eq!((w1.target_pct, w1.actual_pct, w1.clients), (50.0, 59.0, 1));
    }

    #[test]
    fn balance_does_not_swap_one_big_client() {
        let mut st = WanState::default();
        // Moving the only client makes WAN1 100 %: no better, so no move.
        let c = vec![client("a", "10.2.0.1", 100.0)];
        let p = plan(&settings(), &core(), &c, &mut st, 1000, true);
        assert_eq!(p.moves, 0);
        assert_eq!(home(&st, "a"), "WAN2");
    }

    #[test]
    fn down_moves_all_at_once_and_keeps_home() {
        let mut st = WanState::default();
        let c: Vec<_> = on(1, 7).into_iter().chain(on(2, 7)).collect();
        plan(&settings(), &core(), &c, &mut st, 1000, true);
        let mut core = core();
        core.running.insert("pppoe-out1".into(), false);
        let p = plan(&settings(), &core, &c, &mut st, 1020, true);
        assert!(p.entries.values().all(|(l, _)| l == "via-WAN2"));
        assert!(c[..7].iter().all(|x| home(&st, &x.key) == "WAN1"));
        assert_eq!(
            p.events,
            vec![Event::Down {
                wan: "WAN1".into(),
                moved: 7,
                to: vec!["WAN2".into()]
            }]
        );
        assert_eq!(p.events[0].text(), "WAN1 down: 7 clients moved to WAN2");
        assert_eq!(p.moves, 0);
        assert!(st.health["WAN1"].down);
        assert_eq!(p.lines[0].state, "down");
        assert_eq!(p.lines[1].actual_pct, 100.0);
        // Next cycle: no new event, still on WAN2, no balance back.
        let p = plan(&settings(), &core, &c, &mut st, 1040, true);
        assert!(p.events.is_empty());
        assert!(p.entries.values().all(|(l, _)| l == "via-WAN2"));
        assert_eq!(p.moves, 0);
    }

    #[test]
    fn failback_waits_up_after_seconds() {
        let mut st = WanState::default();
        let c: Vec<_> = on(1, 3).into_iter().chain(on(2, 3)).collect();
        let mut down = core();
        down.netwatch.insert("lqosync wan1 a".into(), "down".into());
        down.netwatch.insert("lqosync wan1 b".into(), "down".into());
        let p = plan(&settings(), &down, &c, &mut st, 0, true);
        assert_eq!(p.events.len(), 1);
        let t = 1000;
        let mut up = core();
        up.owned = owned_from(&p);
        let p = plan(&settings(), &up, &c, &mut st, t, true);
        assert!(p.events.is_empty());
        assert_eq!(st.health["WAN1"].up_since, Some(t));
        assert_eq!(list_of(&p, "10.1.0.1"), "via-WAN2");
        let p = plan(&settings(), &up, &c, &mut st, t + 119, true);
        assert!(p.events.is_empty());
        assert_eq!(list_of(&p, "10.1.0.1"), "via-WAN2");
        let p = plan(&settings(), &up, &c, &mut st, t + 120, true);
        assert_eq!(
            p.events,
            vec![Event::Up {
                wan: "WAN1".into(),
                moved: 3
            }]
        );
        assert_eq!(p.events[0].text(), "WAN1 up: 3 clients moved back");
        assert_eq!(list_of(&p, "10.1.0.1"), "via-WAN1");
        assert_eq!(list_of(&p, "10.2.0.1"), "via-WAN2");
        assert!(!st.health["WAN1"].down);
        assert_eq!(p.moves, 0);
    }

    #[test]
    fn flap_resets_up_since() {
        let mut st = WanState::default();
        let c = on(1, 2);
        let mut down = core();
        down.running.insert("pppoe-out1".into(), false);
        plan(&settings(), &down, &c, &mut st, 0, true);
        plan(&settings(), &core(), &c, &mut st, 100, true);
        assert_eq!(st.health["WAN1"].up_since, Some(100));
        let p = plan(&settings(), &down, &c, &mut st, 150, true);
        assert!(p.events.is_empty(), "already down: no second Down");
        assert_eq!(st.health["WAN1"].up_since, None);
        plan(&settings(), &core(), &c, &mut st, 200, true);
        let p = plan(&settings(), &core(), &c, &mut st, 220, true);
        assert!(
            p.events.is_empty(),
            "120 s after the first up is not enough"
        );
        assert!(st.health["WAN1"].down);
        let p = plan(&settings(), &core(), &c, &mut st, 320, true);
        assert!(matches!(p.events[..], [Event::Up { .. }]));
    }

    #[test]
    fn all_down_moves_nobody() {
        let mut st = WanState::default();
        let c: Vec<_> = on(1, 2).into_iter().chain(on(2, 2)).collect();
        plan(&settings(), &core(), &c, &mut st, 0, true);
        let mut down = core();
        down.running.insert("pppoe-out1".into(), false);
        down.running.insert("pppoe-out2".into(), false);
        let p = plan(&settings(), &down, &c, &mut st, 20, true);
        let all: Vec<_> = p.events.iter().filter(|e| **e == Event::AllDown).collect();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].text(), "all WANs down: no client moved");
        assert_eq!(p.events[0].text(), "WAN1 down: no client moved");
        for x in &c {
            let want = format!("via-{}", home(&st, &x.key));
            assert_eq!(p.entries[&x.ip].0, want);
        }
        assert_eq!(list_of(&p, "10.1.0.1"), "via-WAN1");
        let p = plan(&settings(), &down, &c, &mut st, 40, true);
        assert!(p.events.is_empty(), "AllDown only once");
        assert_eq!(list_of(&p, "10.2.0.1"), "via-WAN2");
    }

    #[test]
    fn missing_probe_is_unknown_not_down() {
        let mut st = WanState::default();
        let mut core = core();
        core.netwatch.remove("lqosync wan1 b");
        core.netwatch.insert("lqosync wan1 a".into(), "down".into());
        core.running.insert("pppoe-out1".into(), false);
        core.warnings.push("from core".into());
        let c: Vec<_> = on(1, 2).into_iter().chain(on(2, 2)).collect();
        let p = plan(&settings(), &core, &c, &mut st, 1000, true);
        assert!(p.events.is_empty());
        assert_eq!(list_of(&p, "10.1.0.1"), "via-WAN1");
        assert!(p.lines[0].state.starts_with("unknown: "));
        assert!(p.lines[0].state.contains("lqosync wan1 b"));
        assert_eq!(p.lines[0].target_pct, 50.0);
        assert!(p.warnings.contains(&"from core".to_string()));
        assert!(p.warnings.iter().any(|w| w.contains("lqosync wan1 b")));
        assert!(!st.health.get("WAN1").is_some_and(|h| h.down));
        // Unknown keeps the stored state: a stored down WAN stays failed over.
        st.health.insert(
            "WAN1".into(),
            Health {
                down: true,
                up_since: None,
            },
        );
        core.running.remove("pppoe-out1");
        let p = plan(&settings(), &core, &c, &mut st, 1020, true);
        assert!(p.events.is_empty());
        assert_eq!(list_of(&p, "10.1.0.1"), "via-WAN2");
        assert!(st.health["WAN1"].down);
        assert!(p.lines[0].state.contains("pppoe-out1"));
    }

    #[test]
    fn one_entry_per_address() {
        let mut st = WanState::default();
        let c = vec![client("a", "10.1.0.1", 10.0), client("b", "10.1.0.1", 10.0)];
        let p = plan(&settings(), &core(), &c, &mut st, 1000, true);
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.entries[&c[0].ip].1, "C-a");
        assert!(p.warnings.iter().any(|w| w.contains("C-b")));
        assert!(!st.home.contains_key("b"));
    }

    #[test]
    fn grace_prunes_old_homes() {
        let mut st = WanState::default();
        for (k, seen) in [("gone", 399), ("kept", 400)] {
            st.home.insert(
                k.into(),
                Home {
                    wan: "WAN1".into(),
                    last_seen: seen,
                },
            );
        }
        plan(&settings(), &core(), &[], &mut st, 1000, true);
        assert!(!st.home.contains_key("gone"));
        assert!(st.home.contains_key("kept"));
    }

    #[test]
    fn no_range_goes_to_largest_gap() {
        let mut st = WanState::default();
        let c = vec![
            client("a", "10.1.0.1", 30.0),
            client("b", "192.168.9.1", 10.0),
            client("c", "192.168.9.2", 10.0),
        ];
        let p = plan(&settings(), &core(), &c, &mut st, 1000, true);
        assert_eq!(list_of(&p, "192.168.9.1"), "via-WAN2");
        assert_eq!(list_of(&p, "192.168.9.2"), "via-WAN2");
    }

    #[test]
    fn down_spreads_by_capacity_largest_first() {
        let mut s = settings();
        let mut w3 = s.wan[1].clone();
        w3.name = "WAN3".into();
        w3.list = "via-WAN3".into();
        w3.ranges = "WAN3-CUSTOMERS".into();
        w3.interface = "pppoe-out3".into();
        w3.netwatch = vec!["lqosync wan3 a".into()];
        s.wan.push(w3);
        let mut core = core();
        core.running.insert("pppoe-out3".into(), true);
        core.netwatch.insert("lqosync wan3 a".into(), "up".into());
        let mut st = WanState::default();
        st.home.insert(
            "x".into(),
            Home {
                wan: "WAN3".into(),
                last_seen: 0,
            },
        );
        let c = vec![
            client("a", "10.1.0.1", 40.0),
            client("b", "10.1.0.2", 20.0),
            client("x", "10.9.0.1", 40.0),
            client("y", "10.2.0.1", 40.0),
        ];
        plan(&s, &core, &c, &mut st, 0, true);
        core.running.insert("pppoe-out1".into(), false);
        let p = plan(&s, &core, &c, &mut st, 20, true);
        // a (40) to WAN2 (first of two equal gaps), then b (20) to WAN3.
        assert_eq!(list_of(&p, "10.1.0.1"), "via-WAN2");
        assert_eq!(list_of(&p, "10.1.0.2"), "via-WAN3");
        assert_eq!(
            p.events[0].text(),
            "WAN1 down: 2 clients moved to WAN2, WAN3"
        );
        for (k, w) in [("a", "WAN1"), ("b", "WAN1"), ("x", "WAN3"), ("y", "WAN2")] {
            assert_eq!(home(&st, k), w, "{k}");
        }
    }

    #[test]
    fn up_after_all_down_counts_only_clients_back_home() {
        let mut st = WanState::default();
        let c: Vec<_> = on(1, 2).into_iter().chain(on(2, 2)).collect();
        let mut down = core();
        down.running.insert("pppoe-out1".into(), false);
        down.running.insert("pppoe-out2".into(), false);
        plan(&settings(), &down, &c, &mut st, 0, true);
        down.running.insert("pppoe-out1".into(), true);
        plan(&settings(), &down, &c, &mut st, 10, true);
        let p = plan(&settings(), &down, &c, &mut st, 130, true);
        // Only clients that go back to their home count: the WAN1 clients stayed on WAN1.
        assert_eq!(
            p.events,
            vec![Event::Up {
                wan: "WAN1".into(),
                moved: 0
            }]
        );
        // WAN2 is still down (not recovering): its two clients moved to WAN1.
        assert!(p.entries.values().all(|(l, _)| l == "via-WAN1"));
    }

    #[test]
    fn uneven_recovery_keeps_current_list() {
        let s = settings();
        let mut st = WanState::default();
        let c: Vec<_> = on(1, 2).into_iter().chain(on(2, 2)).collect();
        let p = plan(&s, &core(), &c, &mut st, 0, true);
        let with = |w1: bool, w2: bool, p: &Planned| {
            let mut x = core();
            x.running.insert("pppoe-out1".into(), w1);
            x.running.insert("pppoe-out2".into(), w2);
            x.owned = owned_from(p);
            x
        };
        let p = plan(&s, &with(false, false, &p), &c, &mut st, 10, true);
        assert!(p.events.contains(&Event::AllDown));
        // WAN1 comes back first; WAN2 starts to recover 20 s later.
        let p = plan(&s, &with(true, false, &p), &c, &mut st, 20, true);
        let p = plan(&s, &with(true, true, &p), &c, &mut st, 40, true);
        let before = p.entries.clone();
        let p = plan(&s, &with(true, true, &p), &c, &mut st, 140, true);
        assert_eq!(
            p.events,
            vec![Event::Up {
                wan: "WAN1".into(),
                moved: 0
            }]
        );
        assert!(st.health["WAN2"].down);
        assert_eq!(p.entries, before, "WAN2 clients stay on via-WAN2");
        assert_eq!(list_of(&p, "10.2.0.1"), "via-WAN2");
        let p = plan(&s, &with(true, true, &p), &c, &mut st, 160, true);
        assert_eq!(
            p.events,
            vec![Event::Up {
                wan: "WAN2".into(),
                moved: 0
            }]
        );
        assert_eq!(p.entries, before, "no extra move");
    }

    /// Cycle at 0 with all up, then WAN1 probes set to `probes`, interface running.
    fn wan1_probes(probes: [&str; 2]) {
        let mut st = WanState::default();
        let c: Vec<_> = on(1, 2).into_iter().chain(on(2, 2)).collect();
        let first = plan(&settings(), &core(), &c, &mut st, 0, true);
        let before = st.health.get("WAN1").cloned().unwrap_or_default();
        let mut core = core();
        core.netwatch
            .insert("lqosync wan1 a".into(), probes[0].into());
        core.netwatch
            .insert("lqosync wan1 b".into(), probes[1].into());
        let p = plan(&settings(), &core, &c, &mut st, 20, true);
        assert!(p.events.is_empty());
        let after = st.health.get("WAN1").cloned().unwrap_or_default();
        assert_eq!((after.down, after.up_since), (before.down, before.up_since));
        assert_eq!(p.entries, first.entries);
        assert_eq!(p.lines[0].state, "unknown: no netwatch entry up or down");
        assert!(p.warnings.iter().any(|w| w.contains("WAN1")));
    }

    #[test]
    fn all_unknown_probes_change_nothing() {
        wan1_probes(["unknown", "unknown"]);
    }

    #[test]
    fn unknown_and_down_mix_changes_nothing() {
        wan1_probes(["unknown", "down"]);
    }

    #[test]
    fn unknown_does_not_fail_back() {
        let mut st = WanState::default();
        let c: Vec<_> = on(1, 2).into_iter().chain(on(2, 2)).collect();
        let mut core = core();
        core.running.insert("pppoe-out1".into(), false);
        plan(&settings(), &core, &c, &mut st, 0, true);
        core.running.insert("pppoe-out1".into(), true);
        core.netwatch
            .insert("lqosync wan1 a".into(), "unknown".into());
        core.netwatch
            .insert("lqosync wan1 b".into(), "unknown".into());
        for t in [100, 300, 1000] {
            let p = plan(&settings(), &core, &c, &mut st, t, true);
            assert!(p.events.is_empty());
            assert_eq!(list_of(&p, "10.1.0.1"), "via-WAN2");
            assert!(st.health["WAN1"].down);
            assert_eq!(st.health["WAN1"].up_since, None);
        }
    }

    #[test]
    fn unknown_breaks_recovery() {
        let mut st = WanState::default();
        let c = on(1, 2);
        let mut down = core();
        down.running.insert("pppoe-out1".into(), false);
        let mut unknown = core();
        unknown.running.remove("pppoe-out1");
        plan(&settings(), &down, &c, &mut st, 0, true);
        plan(&settings(), &core(), &c, &mut st, 100, true);
        assert_eq!(st.health["WAN1"].up_since, Some(100));
        plan(&settings(), &unknown, &c, &mut st, 150, true);
        assert_eq!(st.health["WAN1"].up_since, None);
        assert!(st.health["WAN1"].down);
        plan(&settings(), &core(), &c, &mut st, 200, true);
        let p = plan(&settings(), &core(), &c, &mut st, 300, true);
        assert!(p.events.is_empty(), "the up time starts again at 200");
        let p = plan(&settings(), &core(), &c, &mut st, 320, true);
        assert!(matches!(p.events[..], [Event::Up { .. }]));
    }

    #[test]
    fn owned_entry_not_adopted_during_failover() {
        let mut st = WanState::default();
        let mut core = core();
        core.running.insert("pppoe-out1".into(), false);
        plan(&settings(), &core, &[], &mut st, 0, true);
        // The failover entry puts the client in via-WAN2; its range says WAN1.
        core.owned.push(Owned {
            id: "*1".into(),
            list: "via-WAN2".into(),
            address: "10.1.0.5".parse().unwrap(),
            circuit: "C-a".into(),
            disabled: false,
        });
        let c = vec![client("a", "10.1.0.5", 10.0)];
        let p = plan(&settings(), &core, &c, &mut st, 20, true);
        assert_eq!(home(&st, "a"), "WAN1");
        assert_eq!(list_of(&p, "10.1.0.5"), "via-WAN2");
    }
}
