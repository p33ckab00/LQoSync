//! The WAN step of one cycle: read the core router, plan, write the `via-` lists, save `wan.json`.

use crate::apply::write_if_changed;
use crate::corerouter::{CoreSnapshot, read_core};
use crate::cycle::Paths;
use crate::memory::Memory;
use crate::routeros::{CONNECT_TIMEOUT, Connector, PRINT_TIMEOUT, ReadError};
use crate::settings::{Router, Settings};
use crate::wan::{WanClient, WanLine, WanState, plan};
use crate::wanlist::{ListPlan, apply, describe, held, list_plan};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::Ipv4Addr;
use std::path::Path;

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct WanReport {
    pub lines: Vec<WanLine>,
    /// `off`, `written N`, `held: N removals (other changes written)`, `planned (check)`,
    /// `error: <text>` or `not configured`.
    pub writer: String,
    pub changes: Vec<String>,
    pub events: Vec<String>,
    pub warnings: Vec<String>,
    /// Balance moves in this cycle (home WAN changes).
    #[serde(default)]
    pub moves: usize,
    /// A WAN event or a written new address: the next cycle comes after the active interval.
    pub busy: bool,
    /// Circuit ID to WAN name: the planned lists, else the lists on the core router now.
    /// A removed client is only in the lists on the router.
    #[serde(skip)]
    pub circuit_wan: BTreeMap<String, String>,
}

/// `offline`: the routers that were not read in this cycle. `mem` is the memory after the build.
#[allow(clippy::too_many_arguments)]
pub async fn wan_step<C: Connector>(
    s: &Settings,
    c: &C,
    sessions: &mut BTreeMap<String, Option<C::Session>>,
    p: &Paths,
    mem: &Memory,
    offline: &[&str],
    now: u64,
    write: bool,
) -> WanReport {
    let mut r = WanReport::default();
    let Some(core) = s.core().filter(|_| !s.wan.is_empty()) else {
        r.writer = "not configured".into();
        return r;
    };
    let session = sessions.entry(core.name.clone()).or_default();
    let snap = match read(c, session, core, s).await {
        Ok(snap) => snap,
        Err(e) => {
            r.writer = format!("error: {e}");
            return r;
        }
    };
    let path = p.state.join("wan.json");
    let mut st = load(&path, &mut r.warnings);
    // A balance move changes a home; a writer-off cycle would pile them up in wan.json.
    // Check balances its unsaved copy: a preview of the first written cycle.
    // No balance in the first run: it adopts the WAN that each client uses today.
    let balance = (!write || s.writer.enabled) && !st.home.is_empty();
    let planned = plan(
        s,
        &snap,
        &clients(s, mem, offline, now),
        &mut st,
        now,
        balance,
    );
    let lp = list_plan(&snap.owned, &planned.entries);
    r.changes = describe(&lp, &snap.owned);
    let wan = |list: &str| {
        let w = s.wan.iter().find(|w| w.list == list);
        w.map_or(list, |w| w.name.as_str()).to_string()
    };
    // Later pairs win: the plan comes after the router.
    r.circuit_wan = (snap.owned.iter().map(|o| (o.circuit.clone(), wan(&o.list))))
        .chain(planned.entries.values().map(|(l, c)| (c.clone(), wan(l))))
        .collect();
    r.events = planned.events.iter().map(|e| e.text()).collect();
    r.busy = !r.events.is_empty();
    r.warnings.extend(planned.warnings);
    r.lines = planned.lines;
    r.moves = planned.moves;
    if !write {
        r.writer = "planned (check)".into();
        return r;
    }
    r.writer = if !s.writer.enabled {
        "off".into()
    } else {
        // Spec 10.1: the hold stops only removals; a failover (`set list=`) is never held.
        let hold = held(&lp, snap.owned.len(), &s.writer).then_some(lp.remove.len());
        let lp = match hold {
            Some(_) => ListPlan {
                remove: vec![],
                ..lp
            },
            None => lp,
        };
        // A new client or a reconnect. Only a written change counts: an unwritten one stays
        // in the plan, and the loop would never go back to the idle interval.
        let moved =
            |id: &String, a: &Ipv4Addr| snap.owned.iter().any(|o| o.id == *id && o.address != *a);
        r.busy |= !lp.add.is_empty()
            || lp.set.iter().any(|(_, _, a, _, _)| a.is_some())
            || lp.replace.iter().any(|(id, a, _, _)| moved(id, a));
        let sess = session.as_mut().expect("the read above set the session");
        match apply(sess, &lp).await {
            Ok(_) if let Some(n) = hold => format!("held: {n} removals (other changes written)"),
            Ok(n) => format!("written {n}"),
            Err(e) => {
                // A failed command can leave a late reply in the session.
                *session = None;
                format!("error: {e}")
            }
        }
    };
    // A failed write retries after the active interval, not the idle one.
    r.busy |= r.writer.starts_with("error");
    // An event names a move; say so when the lists do not show it yet.
    if !(r.writer.starts_with("written ") || r.writer.ends_with("(other changes written)")) {
        for e in &mut r.events {
            e.push_str(&format!(" (writer {})", r.writer));
        }
    }
    if let Err(e) = save(&p.state, &path, &st) {
        r.warnings.push(format!("{e:#}"));
    }
    r
}

/// A kept session can be dead, so a failed read connects once more. With no kept session one
/// attempt only: an unreachable core must not delay the cycle twice.
async fn read<C: Connector>(
    c: &C,
    session: &mut Option<C::Session>,
    core: &Router,
    s: &Settings,
) -> Result<CoreSnapshot, ReadError> {
    let mut last = ReadError::Protocol("no attempt".into());
    let tries = if session.is_some() { 2 } else { 1 };
    for _ in 0..tries {
        if session.is_none() {
            let limit = CONNECT_TIMEOUT + PRINT_TIMEOUT;
            let conn = tokio::time::timeout(limit, c.connect(core))
                .await
                .unwrap_or_else(|_| {
                    Err(ReadError::Timeout(format!(
                        "connect and login took more than {} s",
                        limit.as_secs()
                    )))
                });
            match conn {
                Ok(x) => *session = Some(x),
                Err(e) => {
                    last = e;
                    continue;
                }
            }
        }
        match read_core(session.as_mut().expect("set above"), &s.wan).await {
            Ok(snap) => return Ok(snap),
            Err(e) => {
                *session = None;
                last = e;
            }
        }
    }
    Err(last)
}

/// Spec 10.1: the clients read in this cycle, and for the grace time the clients of a router
/// that was not read (a read failure must not remove their entries). Newest first, as the
/// planner keeps the first client of an address.
fn clients(s: &Settings, mem: &Memory, offline: &[&str], now: u64) -> Vec<WanClient> {
    let mut v: Vec<(u64, WanClient)> = (mem.entries.iter())
        .filter(|(k, e)| {
            let router = k.split('|').nth(1).unwrap_or("");
            e.last_seen == now
                || (offline.contains(&router)
                    && now.saturating_sub(e.last_seen) <= s.runtime.grace_seconds)
        })
        .filter_map(|(k, e)| {
            let ip = e.row.as_ref()?.ipv4.parse::<Ipv4Addr>().ok()?;
            let c = WanClient {
                key: k.clone(),
                circuit: e.circuit_id.clone(),
                ip,
                down: e.max.down,
            };
            Some((e.last_seen, c))
        })
        .collect();
    v.sort_by_key(|(seen, _)| std::cmp::Reverse(*seen));
    v.into_iter().map(|(_, c)| c).collect()
}

/// Missing: a new state. Not readable: a warning and a new state; the next save replaces the file.
fn load(path: &Path, warnings: &mut Vec<String>) -> WanState {
    let text = match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return WanState::default(),
        t => t.map_err(|e| e.to_string()),
    };
    match text.and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
        Ok(st) => st,
        Err(e) => {
            warnings.push(format!("wan.json is not readable ({e}); it is replaced"));
            WanState::default()
        }
    }
}

fn save(dir: &Path, path: &Path, st: &WanState) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("make {}", dir.display()))?;
    write_if_changed(path, &serde_json::to_vec(st)?).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Row;
    use crate::collect::Kind;
    use crate::memory::Entry;
    use crate::routeros::{ReadError, RosRow, RouterSession};
    use crate::settings::Router;
    use crate::speed::Rate;
    use crate::telegram::wan_message;
    use std::sync::{Arc, Mutex};

    const NOW: u64 = 1_700_000_000;
    const R: &str = "FSEHub-Distro";

    /// A core router: shared print tables, the recorded commands, and a switch for offline.
    #[derive(Clone, Default)]
    struct Core {
        tables: Arc<Mutex<BTreeMap<String, Vec<RosRow>>>>,
        calls: Arc<Mutex<Vec<String>>>,
        offline: bool,
        /// Each write command times out.
        fail: bool,
        connects: Arc<Mutex<usize>>,
    }
    /// The second field: a dead session, each read fails.
    struct Session(Core, bool);
    impl RouterSession for Session {
        async fn print(&mut self, path: &str, _p: &str) -> Result<Vec<RosRow>, ReadError> {
            if self.1 {
                return Err(ReadError::Protocol("dead".into()));
            }
            Ok(self
                .0
                .tables
                .lock()
                .unwrap()
                .get(path)
                .cloned()
                .unwrap_or_default())
        }
        async fn command(
            &mut self,
            path: &str,
            attrs: &[(&str, &str)],
        ) -> Result<Vec<RosRow>, ReadError> {
            if self.0.fail {
                return Err(ReadError::Timeout("x".into()));
            }
            self.0
                .calls
                .lock()
                .unwrap()
                .push(format!("{path} {attrs:?}"));
            Ok(vec![])
        }
    }
    impl Connector for Core {
        type Session = Session;
        async fn connect(&self, _r: &Router) -> Result<Session, ReadError> {
            *self.connects.lock().unwrap() += 1;
            if self.offline {
                return Err(ReadError::Unreachable("no route".into()));
            }
            Ok(Session(self.clone(), false))
        }
    }

    fn row(kv: &[(&str, &str)]) -> RosRow {
        kv.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// Both WANs up; WAN1 has 10.0.1.0/24, WAN2 has 10.0.2.0/24; no owned entry.
    fn core(wan1_running: bool) -> Core {
        let on = |b: bool| if b { "true" } else { "false" };
        let t = BTreeMap::from([
            (
                "/interface".to_string(),
                vec![
                    row(&[("name", "pppoe-out1"), ("running", on(wan1_running))]),
                    row(&[("name", "pppoe-out2"), ("running", "true")]),
                ],
            ),
            (
                "/tool/netwatch".to_string(),
                [
                    "lqosync wan1 a",
                    "lqosync wan1 b",
                    "lqosync wan2 a",
                    "lqosync wan2 b",
                ]
                .iter()
                .map(|c| row(&[("comment", c), ("status", "up")]))
                .collect(),
            ),
            (
                "/ip/firewall/address-list".to_string(),
                vec![
                    row(&[
                        (".id", "*1"),
                        ("list", "WAN1-CUSTOMERS"),
                        ("address", "10.0.1.0/24"),
                    ]),
                    row(&[
                        (".id", "*2"),
                        ("list", "WAN2-CUSTOMERS"),
                        ("address", "10.0.2.0/24"),
                    ]),
                ],
            ),
        ]);
        Core {
            tables: Arc::new(Mutex::new(t)),
            ..Core::default()
        }
    }

    fn settings(enabled: bool) -> Settings {
        let mut s: Settings = toml::from_str(include_str!("../settings.example.toml")).unwrap();
        s.writer.enabled = enabled;
        s
    }

    fn entry(circuit: &str, ip: &str, last_seen: u64) -> Entry {
        let row = Row {
            circuit_id: circuit.into(),
            circuit_name: circuit.into(),
            device_id: format!("D-{circuit}"),
            device_name: circuit.into(),
            parent_node: String::new(),
            parent_node_id: String::new(),
            anchor_node_id: String::new(),
            mac: String::new(),
            ipv4: ip.into(),
            ipv6: String::new(),
            down_min: "5".into(),
            up_min: "5".into(),
            down_max: "50".into(),
            up_max: "50".into(),
            comment: String::new(),
            kind: None,
        };
        Entry {
            circuit_id: circuit.into(),
            device_id: format!("D-{circuit}"),
            last_seen,
            row: Some(row),
            max: Rate {
                down: 50.0,
                up: 50.0,
            },
            node: String::new(),
            node_id: String::new(),
            kind: Kind::Dhcp,
        }
    }

    /// C1 in the WAN1 range and C2 in the WAN2 range, both read this cycle.
    fn memory() -> Memory {
        let mut m = Memory::default();
        m.entries
            .insert(format!("dhcp|{R}|A"), entry("C1", "10.0.1.5", NOW));
        m.entries
            .insert(format!("dhcp|{R}|B"), entry("C2", "10.0.2.5", NOW));
        m
    }

    fn paths(dir: &tempfile::TempDir) -> Paths {
        let d = dir.path();
        Paths {
            state: d.join("state"),
            lqos_dir: d.join("lq"),
            lqos_state: d.join("lqstate"),
            socket: d.join("missing.sock"),
            lqos_conf: d.join("lqos.conf"),
        }
    }

    async fn step(s: &Settings, c: &Core, p: &Paths, mem: &Memory, write: bool) -> WanReport {
        let mut sessions = BTreeMap::new();
        wan_step(s, c, &mut sessions, p, mem, &[], NOW, write).await
    }

    fn calls(c: &Core) -> Vec<String> {
        c.calls.lock().unwrap().clone()
    }

    #[tokio::test]
    async fn writer_off_plans_and_saves_state() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(&dir);
        std::fs::create_dir_all(&p.state).unwrap();
        let state = p.state.join("wan.json");
        std::fs::write(&state, "garbage").unwrap();
        let c = core(true);
        let r = step(&settings(false), &c, &p, &memory(), true).await;
        assert_eq!(r.writer, "off");
        assert_eq!(
            r.changes,
            ["add 10.0.1.5 via-WAN1 (C1)", "add 10.0.2.5 via-WAN2 (C2)"]
        );
        assert_eq!(r.lines.len(), 2);
        assert_eq!(r.circuit_wan["C1"], "WAN1");
        assert_eq!(r.circuit_wan["C2"], "WAN2");
        assert!(r.events.is_empty());
        assert!(!r.busy, "a list change that is not written is not busy");
        assert!(
            (r.warnings.iter()).any(|w| w.contains("wan.json is not readable")),
            "{:?}",
            r.warnings
        );
        let saved: crate::wan::WanState =
            serde_json::from_str(&std::fs::read_to_string(&state).unwrap()).unwrap();
        assert_eq!(saved.home[&format!("dhcp|{R}|A")].wan, "WAN1");
        assert_eq!(saved.home[&format!("dhcp|{R}|B")].wan, "WAN2");
        assert!(calls(&c).is_empty());
    }

    #[tokio::test]
    async fn check_saves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(&dir);
        let c = core(true);
        let r = step(&settings(true), &c, &p, &memory(), false).await;
        assert_eq!(r.writer, "planned (check)");
        assert_eq!(r.changes.len(), 2);
        assert!(!p.state.exists());
        assert!(calls(&c).is_empty());
    }

    #[tokio::test]
    async fn writes_when_enabled() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(&dir);
        let c = core(true);
        let r = step(&settings(true), &c, &p, &memory(), true).await;
        assert_eq!(r.writer, "written 2");
        assert!(r.busy);
        assert_eq!(
            calls(&c),
            [
                r#"/ip/firewall/address-list/add [("list", "via-WAN1"), ("address", "10.0.1.5"), ("comment", "lqosync: C1")]"#,
                r#"/ip/firewall/address-list/add [("list", "via-WAN2"), ("address", "10.0.2.5"), ("comment", "lqosync: C2")]"#,
            ]
        );
        assert!(p.state.join("wan.json").exists());
    }

    #[tokio::test]
    async fn hold_skips_only_removals() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(&dir);
        let c = core(true);
        c.tables
            .lock()
            .unwrap()
            .get_mut("/ip/firewall/address-list")
            .unwrap()
            .push(row(&[
                (".id", "*9"),
                ("list", "via-WAN1"),
                ("address", "10.0.1.99"),
                ("comment", "lqosync: GONE"),
            ]));
        let r = step(&settings(true), &c, &p, &memory(), true).await;
        assert_eq!(r.writer, "held: 1 removals (other changes written)");
        assert!(r.changes.iter().any(|x| x.contains("10.0.1.99")));
        let all = calls(&c);
        assert_eq!(all.len(), 2, "{all:?}");
        assert!(all.iter().all(|x| x.contains("/add ")), "{all:?}");
        assert!(r.busy, "the adds were written");
        assert!(p.state.join("wan.json").exists());
    }

    /// 12 clients of 50 Mbps, all in the WAN2 range.
    fn unbalanced() -> Memory {
        let mut m = Memory::default();
        for i in 0..12 {
            let ip = format!("10.0.2.{}", i + 10);
            m.entries
                .insert(format!("dhcp|{R}|U{i}"), entry(&format!("U{i}"), &ip, NOW));
        }
        m
    }

    fn homes_on(p: &Paths, wan: &str) -> usize {
        let t = std::fs::read_to_string(p.state.join("wan.json")).unwrap();
        let st: crate::wan::WanState = serde_json::from_str(&t).unwrap();
        st.home.values().filter(|h| h.wan == wan).count()
    }

    #[tokio::test]
    async fn writer_off_makes_no_balance_move() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(&dir);
        let c = core(true);
        let m = unbalanced();
        for _ in 0..5 {
            let r = step(&settings(false), &c, &p, &m, true).await;
            assert_eq!((r.moves, homes_on(&p, "WAN1")), (0, 0));
        }
        // Check previews the balance of the first written cycle and saves nothing.
        let saved = std::fs::read(p.state.join("wan.json")).unwrap();
        let max = settings(true).balance.max_moves_per_cycle;
        let r = step(&settings(false), &c, &p, &m, false).await;
        assert!(r.moves > 0 && r.moves <= max, "{}", r.moves);
        assert!(
            r.changes.iter().any(|x| x.contains("via-WAN1")),
            "{:?}",
            r.changes
        );
        assert_eq!(std::fs::read(p.state.join("wan.json")).unwrap(), saved);
        step(&settings(true), &c, &p, &m, true).await;
        assert_eq!(homes_on(&p, "WAN1"), r.moves);
    }

    #[tokio::test]
    async fn first_run_makes_no_balance_move() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(&dir);
        let c = core(true);
        let m = unbalanced();
        let r = step(&settings(true), &c, &p, &m, true).await;
        assert_eq!((r.moves, homes_on(&p, "WAN1")), (0, 0));
        let r = step(&settings(true), &c, &p, &m, true).await;
        assert!(r.moves > 0);
        assert_eq!(r.moves, homes_on(&p, "WAN1"));
    }

    #[tokio::test]
    async fn core_offline_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(&dir);
        let c = Core {
            offline: true,
            ..core(true)
        };
        let r = step(&settings(true), &c, &p, &memory(), true).await;
        assert_eq!(r.writer, "error: unreachable: no route");
        assert!(r.changes.is_empty() && r.lines.is_empty() && !r.busy);
        assert!(!p.state.exists());
        assert!(calls(&c).is_empty());
        assert_eq!(
            *c.connects.lock().unwrap(),
            1,
            "no session: one attempt only"
        );
    }

    #[tokio::test]
    async fn dead_kept_session_connects_again() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(&dir);
        let c = core(true);
        let core_name = settings(false).core().unwrap().name.clone();
        let mut sessions = BTreeMap::from([(core_name, Some(Session(c.clone(), true)))]);
        let r = wan_step(
            &settings(false),
            &c,
            &mut sessions,
            &p,
            &memory(),
            &[],
            NOW,
            true,
        )
        .await;
        assert_eq!(r.writer, "off");
        assert_eq!(*c.connects.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn failover_event_sets_busy_and_message() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(&dir);
        let c = core(false);
        let r = step(&settings(true), &c, &p, &memory(), true).await;
        assert_eq!(r.events, ["WAN1 down: 1 clients moved to WAN2"]);
        assert!(r.busy);
        let text = wan_message(&r.events, NOW);
        assert!(text.starts_with("🌐 <b>lqosync: WAN</b>"), "{text}");
        assert!(text.contains("WAN1 down"), "{text}");
    }

    #[tokio::test]
    async fn unwritten_event_names_the_writer() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(&dir);
        let r = step(&settings(false), &core(false), &p, &memory(), true).await;
        assert_eq!(
            r.events,
            ["WAN1 down: 1 clients moved to WAN2 (writer off)"]
        );
        let dir = tempfile::tempdir().unwrap();
        let p = paths(&dir);
        let c = Core {
            fail: true,
            ..core(false)
        };
        let r = step(&settings(true), &c, &p, &memory(), true).await;
        assert!(r.writer.starts_with("error: "), "{}", r.writer);
        assert_eq!(
            r.events,
            [format!(
                "WAN1 down: 1 clients moved to WAN2 (writer {})",
                r.writer
            )]
        );
    }

    #[tokio::test]
    async fn failed_write_is_busy() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(&dir);
        let c = Core {
            fail: true,
            ..core(true)
        };
        // Both entries exist; one is disabled: an enable only, which alone is not busy.
        {
            let mut t = c.tables.lock().unwrap();
            let list = t.get_mut("/ip/firewall/address-list").unwrap();
            for (id, l, a, cid, dis) in [
                ("*8", "via-WAN1", "10.0.1.5", "C1", "true"),
                ("*9", "via-WAN2", "10.0.2.5", "C2", "false"),
            ] {
                let comment = format!("lqosync: {cid}");
                list.push(row(&[
                    (".id", id),
                    ("list", l),
                    ("address", a),
                    ("comment", &comment),
                    ("disabled", dis),
                ]));
            }
        }
        let r = step(&settings(true), &c, &p, &memory(), true).await;
        assert_eq!(r.changes, ["enable 10.0.1.5 (C1)"]);
        assert!(r.writer.starts_with("error: "), "{}", r.writer);
        assert!(r.busy, "a failed write retries after the active interval");
    }

    #[tokio::test]
    async fn no_wans_is_not_configured() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(&dir);
        let c = core(true);
        let mut s = settings(true);
        s.wan.clear();
        let r = step(&s, &c, &p, &memory(), true).await;
        assert_eq!(r.writer, "not configured");
        assert!(r.changes.is_empty() && calls(&c).is_empty() && !p.state.exists());
    }

    /// Spec 10.1: a router read failure keeps the entries of its clients for the grace time.
    #[tokio::test]
    async fn failed_router_keeps_its_clients_entries() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(&dir);
        let c = core(true);
        let s = settings(false);
        let mut m = memory();
        let old = NOW - 100;
        m.entries
            .insert("ppp|DOWN-R|u3".into(), entry("C3", "10.0.1.6", old));
        let late = NOW - s.runtime.grace_seconds - 1;
        m.entries
            .insert("ppp|DOWN-R|u5".into(), entry("C5", "10.0.1.8", late));
        // Its router answered: this client is offline.
        m.entries
            .insert(format!("ppp|{R}|u4"), entry("C4", "10.0.1.7", old));
        let mut sessions = BTreeMap::new();
        let r = wan_step(&s, &c, &mut sessions, &p, &m, &["DOWN-R"], NOW, true).await;
        let all = r.changes.join("\n");
        assert!(all.contains("(C3)"), "{all}");
        assert!(!all.contains("(C4)") && !all.contains("(C5)"), "{all}");
    }
}
