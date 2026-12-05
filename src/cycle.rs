//! One cycle: read, build, write, ask for the import, prove it. Then the service loop.
use crate::apply::{request_import, write_if_changed, write_pair};
use crate::build::{Row, build, render_csv, render_network};
use crate::collect::{Kind, collect};
use crate::memory::{Memory, random_id, seed_from_csv};
use crate::mikrotik::MikrotikConnector;
use crate::proof::{Pending, control_plane_ok, dataplane_ok, read_dataplane};
use crate::routeros::{Connector, read_router};
use crate::settings::{Role, Settings};
use crate::speed::SpeedParser;
use crate::status::Status;
use crate::telegram::{Event, Summary, message, send, should_send};
use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Waiting cycles before `apply_failed` and a new import request.
const MAX_WAIT_CYCLES: u32 = 3;

pub struct Paths {
    pub state: PathBuf,
    pub lqos_dir: PathBuf,
    pub lqos_state: PathBuf,
    pub socket: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum Check {
    Ok,
    Waiting {
        since: u64,
    },
    Failed(String),
    #[default]
    NotNeeded,
}

impl Check {
    /// True while the proof has not passed.
    fn open(&self) -> bool {
        matches!(self, Check::Waiting { .. } | Check::Failed(_))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouterReport {
    pub name: String,
    pub role: Role,
    pub online: bool,
    pub ppp: usize,
    pub dhcp: usize,
    pub hotspot: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CycleReport {
    pub routers: Vec<RouterReport>,
    pub nodes: usize,
    pub devices: usize,
    pub excluded: BTreeMap<String, usize>,
    pub warnings: Vec<String>,
    pub changed: bool,
    pub summary: Summary,
    pub control_plane: Check,
    pub dataplane: Check,
    pub error: Option<String>,
    /// True when this cycle asked for the import again after `MAX_WAIT_CYCLES` waiting cycles.
    #[serde(default)]
    pub apply_failed: bool,
}

/// One cycle. `write = false` (`lqosync check`) reads and renders, and saves nothing.
pub async fn run_cycle<C: Connector>(
    s: &Settings,
    c: &C,
    sessions: &mut BTreeMap<String, Option<C::Session>>,
    p: &Paths,
    now: u64,
    write: bool,
) -> CycleReport {
    let mut rep = CycleReport::default();
    if let Err(e) = cycle(s, c, sessions, p, now, write, &mut rep).await {
        rep.error = Some(format!("{e:#}"));
    }
    rep
}

async fn cycle<C: Connector>(
    s: &Settings,
    c: &C,
    sessions: &mut BTreeMap<String, Option<C::Session>>,
    p: &Paths,
    now: u64,
    write: bool,
    rep: &mut CycleReport,
) -> Result<()> {
    let parser = SpeedParser::new(&s.speed)?;
    let ids = p.state.join("ids.json");
    let mut mem = Memory::load(&ids)?;

    let mut clients = Vec::new();
    for r in &s.router {
        let src = r.sources();
        if !(src.pppoe || src.dhcp || src.hotspot) {
            continue;
        }
        let session = sessions.entry(r.name.clone()).or_default();
        let mut rr = RouterReport {
            name: r.name.clone(),
            role: r.role,
            online: false,
            ppp: 0,
            dhcp: 0,
            hotspot: 0,
            error: None,
        };
        match read_router(c, session, r).await {
            Ok(snap) => {
                let got = collect(s, r, &snap, &parser);
                rr.online = true;
                for cl in &got.clients {
                    *match cl.kind {
                        Kind::Ppp => &mut rr.ppp,
                        Kind::Dhcp => &mut rr.dhcp,
                        Kind::Hotspot => &mut rr.hotspot,
                    } += 1;
                }
                for (rule, n) in got.excluded {
                    *rep.excluded.entry(rule).or_default() += n;
                }
                rep.warnings.extend(got.warnings);
                clients.extend(got.clients);
            }
            // The build keeps this router's clients from memory for the grace time.
            Err(e) => rr.error = Some(e.to_string()),
        }
        rep.routers.push(rr);
    }
    ensure!(
        rep.routers.iter().any(|r| r.online),
        "no router answered; the old files stay"
    );
    let defaulted = clients.iter().filter(|c| c.defaulted).count();
    if defaulted > 0 {
        rep.warnings
            .push(format!("{defaulted} clients use the default speed"));
    }

    let csv_path = p.lqos_dir.join("ShapedDevices.csv");
    let old_csv = read_or_empty(&csv_path)?;
    // First run: keep the IDs of the live file. `check` does this on its own copy of memory.
    if mem.entries.is_empty() {
        let bad = seed_from_csv(&mut mem, &old_csv, &clients);
        if bad > 0 {
            rep.warnings.push(format!(
                "{bad} rows of {} are not readable; they give no IDs",
                csv_path.display()
            ));
        }
    }
    let out = build(s, &clients, &mut mem, now)?;
    rep.warnings.extend(out.warnings);
    let network = render_network(&out.network);
    let csv = render_csv(&out.rows);
    rep.nodes = out.network.as_object().map_or(0, |m| m.len());
    rep.devices = out.rows.len();
    rep.summary = diff(&old_csv, &out.rows);

    let pending_path = p.state.join("pending.json");
    let mut pending: Option<Pending> = match read_or_empty(&pending_path)?.as_str() {
        "" => None,
        t => Some(
            serde_json::from_str(t).with_context(|| format!("read {}", pending_path.display()))?,
        ),
    };
    let mut fresh = false;
    if write {
        std::fs::create_dir_all(&p.state).with_context(|| format!("make {}", p.state.display()))?;
        // Memory first: if a file write fails, the next cycle uses the same IDs.
        mem.save(&ids)?;
        let backups = p.state.join("backups");
        rep.changed = write_pair(
            &p.lqos_dir,
            &network,
            &csv,
            &backups,
            s.runtime.keep_backups,
            now,
        )?;
        if rep.changed {
            // The generation fence. A new write replaces an old pending.
            let (generation_before, before_known) = match read_dataplane(&p.socket).await {
                Ok(d) => (d.map(|d| d.generation), true),
                Err(_) => (None, false),
            };
            let new = Pending {
                since: now,
                cycles: 0,
                generation_before,
                before_known,
                nonce: random_id()?,
            };
            if let Err(e) = request_import(&p.lqos_state, now, &new.nonce) {
                // The pending stays: the wait limit sends the request again.
                rep.error = Some(format!("{e:#}"));
            }
            write_if_changed(&pending_path, &serde_json::to_vec(&new)?)?;
            pending = Some(new);
            fresh = true;
        }
    } else {
        rep.changed = read_or_empty(&p.lqos_dir.join("network.json"))? != network || old_csv != csv;
    }

    let Some(pd) = pending.as_mut() else {
        return Ok(());
    };
    // A request from this cycle gets its first check in the next cycle.
    let waiting = Check::Waiting { since: pd.since };
    rep.control_plane = if !fresh && control_plane_ok(&p.lqos_state, &network, &out.rows) {
        Check::Ok
    } else {
        waiting.clone()
    };
    rep.dataplane = if !pd.before_known {
        Check::Failed("bridge not readable before import".into())
    } else if fresh {
        waiting
    } else {
        match read_dataplane(&p.socket).await {
            Ok(Some(d)) if dataplane_ok(&d, pd.generation_before.as_deref(), &out.rows) => {
                Check::Ok
            }
            Ok(_) => waiting,
            Err(e) => Check::Failed(format!("bridge read failed: {e:#}")),
        }
    };
    if rep.control_plane == Check::Ok && rep.dataplane == Check::Ok {
        if write {
            std::fs::remove_file(&pending_path)
                .with_context(|| format!("remove {}", pending_path.display()))?;
        }
        return Ok(());
    }
    let open: Vec<String> = [
        ("control plane", &rep.control_plane),
        ("dataplane", &rep.dataplane),
    ]
    .into_iter()
    .filter_map(|(name, c)| match c {
        Check::Failed(t) => Some(format!("{name} ({t})")),
        c if c.open() => Some(name.to_string()),
        _ => None,
    })
    .collect();
    rep.summary.waiting = Some(format!("{} since {}", open.join(", "), pd.since));
    if !write {
        return Ok(());
    }
    let mut asked = Ok(());
    if !fresh {
        pd.cycles += 1;
        if pd.cycles >= MAX_WAIT_CYCLES {
            rep.apply_failed = true;
            pd.cycles = 0;
            pd.nonce = random_id()?;
            asked = request_import(&p.lqos_state, now, &pd.nonce);
        }
    }
    write_if_changed(&pending_path, &serde_json::to_vec(pd)?)?;
    asked
}

/// File text. A missing file is empty.
fn read_or_empty(p: &Path) -> Result<String> {
    match std::fs::read_to_string(p) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e).with_context(|| format!("read {}", p.display())),
    }
}

/// Changes by Circuit ID between the CSV on disk and the new rows.
fn diff(old_csv: &str, new: &[Row]) -> Summary {
    let old: BTreeMap<String, Row> = csv::Reader::from_reader(old_csv.as_bytes())
        .deserialize::<Row>()
        .filter_map(Result::ok)
        .map(|r| (r.circuit_id.clone(), r))
        .collect();
    let mut s = Summary::default();
    let mut seen = BTreeSet::new();
    for r in new {
        seen.insert(r.circuit_id.as_str());
        // `kind` is not in the CSV, so it is not compared.
        let plain = Row {
            kind: None,
            ..r.clone()
        };
        match old.get(&r.circuit_id) {
            None => s.added.push(r.circuit_name.clone()),
            Some(o) if *o != plain => s.updated.push(r.circuit_name.clone()),
            Some(_) => {}
        }
    }
    s.removed = old
        .values()
        .filter(|o| !seen.contains(o.circuit_id.as_str()))
        .map(|o| o.circuit_name.clone())
        .collect();
    s
}

/// Take `<state>/lock` without waiting. None: another process holds it.
pub fn try_lock(state: &Path) -> Result<Option<std::fs::File>> {
    std::fs::create_dir_all(state).with_context(|| format!("make {}", state.display()))?;
    let path = state.join("lock");
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("open {}", path.display()))?;
    // SAFETY: flock only uses the open descriptor of `f`.
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(Some(f));
    }
    let e = std::io::Error::last_os_error();
    if e.raw_os_error() == Some(libc::EWOULDBLOCK) {
        Ok(None)
    } else {
        Err(e).with_context(|| format!("lock {}", path.display()))
    }
}

/// The Telegram events for one cycle. An error text is sent once, until it goes away.
fn notices(r: &CycleReport, last: &mut BTreeSet<String>) -> Vec<(Event, Summary)> {
    let mut out = Vec::new();
    if r.changed {
        out.push((Event::Changes, r.summary.clone()));
    }
    let errors: BTreeSet<String> = r
        .error
        .iter()
        .cloned()
        .chain(
            r.routers
                .iter()
                .filter_map(|x| x.error.as_ref().map(|e| format!("router {}: {e}", x.name))),
        )
        .collect();
    let new: Vec<String> = errors.difference(last).cloned().collect();
    if !new.is_empty() {
        out.push((
            Event::Errors,
            Summary {
                errors: new,
                ..Default::default()
            },
        ));
    }
    *last = errors;
    if r.apply_failed {
        out.push((
            Event::ApplyFailed,
            Summary {
                waiting: r.summary.waiting.clone(),
                ..Default::default()
            },
        ));
    }
    out
}

async fn notify(s: &Settings, ev: Event, sum: &Summary) {
    if should_send(&s.telegram, ev)
        && let Err(e) = send(&s.telegram, &message(ev, sum)).await
    {
        eprintln!("lqosync: telegram {}: {e}", ev.name());
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The service loop. SIGTERM or SIGINT stops it after the current cycle.
pub async fn run(s: Settings, p: Paths) -> Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    let _lock = try_lock(&p.state)?.ok_or_else(|| anyhow!("another lqosync run is active"))?;
    let mut term = signal(SignalKind::terminate())?;
    let mut int = signal(SignalKind::interrupt())?;
    let started = unix_now();
    let mut sessions = BTreeMap::new();
    let mut last_errors = BTreeSet::new();
    notify(&s, Event::Start, &Summary::default()).await;
    loop {
        let now = unix_now();
        let report = run_cycle(&s, &MikrotikConnector, &mut sessions, &p, now, true).await;
        if let Some(e) = &report.error {
            eprintln!("lqosync: cycle error: {e}");
        }
        for (ev, sum) in notices(&report, &mut last_errors) {
            notify(&s, ev, &sum).await;
        }
        let busy = report.changed || report.control_plane.open() || report.dataplane.open();
        let wait = if busy {
            s.runtime.scan_interval_active
        } else {
            s.runtime.scan_interval_idle
        };
        let status = Status {
            pid: std::process::id(),
            started,
            last_cycle: now,
            next_cycle: now + wait,
            report,
        };
        if let Err(e) = status.save(&p.state) {
            eprintln!("lqosync: {e:#}");
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(wait)) => {}
            _ = term.recv() => break,
            _ = int.recv() => break,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proof::tests::{cbor, serve_each};
    use crate::routeros::{ReadError, RosRow, RouterSession};
    use crate::settings::Router;
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};

    type Tables = Arc<Mutex<BTreeMap<String, Vec<RosRow>>>>;

    struct FakeSession(Tables);
    impl RouterSession for FakeSession {
        async fn print(&mut self, path: &str, _p: &str) -> Result<Vec<RosRow>, ReadError> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .get(path)
                .cloned()
                .unwrap_or_default())
        }
    }

    struct FakeConnector {
        tables: Tables,
        down: bool,
    }
    impl Connector for FakeConnector {
        type Session = FakeSession;
        async fn connect(&self, _r: &Router) -> Result<FakeSession, ReadError> {
            if self.down {
                return Err(ReadError::Login("down".into()));
            }
            Ok(FakeSession(self.tables.clone()))
        }
    }

    fn row(kv: &[(&str, &str)]) -> RosRow {
        kv.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn lease(mac: &str, ip: &str, host: &str) -> RosRow {
        row(&[
            ("server", "LAN"),
            ("address", ip),
            ("mac-address", mac),
            ("host-name", host),
            ("status", "bound"),
        ])
    }

    /// The example settings: one distribution router (read) and one core router (not read).
    fn settings() -> Settings {
        toml::from_str(include_str!("../settings.example.toml")).unwrap()
    }

    fn connector(down: bool) -> FakeConnector {
        let mut t = BTreeMap::new();
        t.insert(
            "/ip/dhcp-server/lease".to_string(),
            vec![
                lease("AA:BB:CC:00:00:01", "100.64.0.1", "pc1"),
                lease("AA:BB:CC:00:00:02", "100.64.0.2", "pc2"),
            ],
        );
        FakeConnector {
            tables: Arc::new(Mutex::new(t)),
            down,
        }
    }

    struct Env {
        _dir: tempfile::TempDir,
        p: Paths,
    }

    fn env(socket: Option<PathBuf>) -> Env {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::create_dir_all(d.join("lq")).unwrap();
        std::fs::create_dir_all(d.join("lqstate/topology")).unwrap();
        let p = Paths {
            state: d.join("state"),
            lqos_dir: d.join("lq"),
            lqos_state: d.join("lqstate"),
            socket: socket.unwrap_or_else(|| d.join("missing.sock")),
        };
        Env { _dir: dir, p }
    }

    fn read(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap()
    }

    const T0: u64 = 1_700_000_000;

    #[tokio::test]
    async fn first_cycle_writes_pair_and_requests_import() {
        let e = env(None);
        let mut sessions = BTreeMap::new();
        let r = run_cycle(
            &settings(),
            &connector(false),
            &mut sessions,
            &e.p,
            T0,
            true,
        )
        .await;
        assert_eq!(r.error, None);
        assert!(r.changed);
        assert_eq!((r.nodes, r.devices), (1, 2));
        assert_eq!(r.summary.added, ["DHCP-pc1", "DHCP-pc2"]);
        assert!(read(&e.p.lqos_dir.join("ShapedDevices.csv")).contains("DHCP-pc1"));
        assert!(read(&e.p.lqos_dir.join("network.json")).contains("DHCP-LAN-FSEHub-Distro"));
        let req = read(&e.p.lqos_state.join("scheduler/reload_request.json"));
        let pending: Pending =
            serde_json::from_str(&read(&e.p.state.join("pending.json"))).unwrap();
        assert!(req.contains(&pending.nonce));
        // The bridge socket is missing: the files are written, but the dataplane cannot pass.
        assert!(!pending.before_known);
        assert!(matches!(r.dataplane, Check::Failed(_)));
        assert_eq!(r.control_plane, Check::Waiting { since: T0 });
        assert!(e.p.state.join("ids.json").exists());
        // The core router has no source on, so it is not read.
        assert_eq!(r.routers.len(), 1);
        assert!(r.routers[0].online);
        assert_eq!(r.routers[0].dhcp, 2);
        assert!(sessions["FSEHub-Distro"].is_some());
    }

    #[tokio::test]
    async fn second_cycle_with_same_routers_writes_nothing() {
        let e = env(None);
        let (s, c) = (settings(), connector(false));
        let mut sessions = BTreeMap::new();
        run_cycle(&s, &c, &mut sessions, &e.p, T0, true).await;
        let req = read(&e.p.lqos_state.join("scheduler/reload_request.json"));
        let csv = read(&e.p.lqos_dir.join("ShapedDevices.csv"));
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 20, true).await;
        assert_eq!(r.error, None);
        assert!(!r.changed);
        assert!(r.summary.added.is_empty() && r.summary.updated.is_empty());
        assert_eq!(
            read(&e.p.lqos_state.join("scheduler/reload_request.json")),
            req
        );
        assert_eq!(read(&e.p.lqos_dir.join("ShapedDevices.csv")), csv);
        let pending: Pending =
            serde_json::from_str(&read(&e.p.state.join("pending.json"))).unwrap();
        assert_eq!(pending.cycles, 1);
    }

    #[tokio::test]
    async fn check_mode_writes_nothing() {
        let e = env(None);
        let old = "Circuit ID,Circuit Name,Device ID,Device Name,Parent Node,Parent Node ID,Anchor Node ID,MAC,IPv4,IPv6,Download Min Mbps,Upload Min Mbps,Download Max Mbps,Upload Max Mbps,Comment\n\
                   OLD00001,DHCP-pc1,DEV00001,pc1,X,,,,100.64.0.1,,1,1,10,10,\n";
        std::fs::write(e.p.lqos_dir.join("ShapedDevices.csv"), old).unwrap();
        let r = run_cycle(
            &settings(),
            &connector(false),
            &mut BTreeMap::new(),
            &e.p,
            T0,
            false,
        )
        .await;
        assert_eq!(r.error, None);
        assert!(r.changed);
        // The seed from the live CSV shows the ID that the service would keep.
        assert_eq!(r.summary.updated, ["DHCP-pc1"]);
        assert_eq!(r.summary.added, ["DHCP-pc2"]);
        assert!(!e.p.state.exists());
        assert!(!e.p.lqos_dir.join("network.json").exists());
        assert_eq!(read(&e.p.lqos_dir.join("ShapedDevices.csv")), old);
        assert!(!e.p.lqos_state.join("scheduler").exists());
    }

    #[tokio::test]
    async fn collision_error_keeps_old_files() {
        let e = env(None);
        let s = settings();
        let c = connector(false);
        let mut sessions = BTreeMap::new();
        run_cycle(&s, &c, &mut sessions, &e.p, T0, true).await;
        let csv = read(&e.p.lqos_dir.join("ShapedDevices.csv"));
        let net = read(&e.p.lqos_dir.join("network.json"));
        let ids = read(&e.p.state.join("ids.json"));
        // A PPP profile "DHCP-LAN" gives the same node name as the DHCP server "LAN".
        {
            let mut t = c.tables.lock().unwrap();
            t.insert(
                "/ppp/secret".into(),
                vec![row(&[("name", "u1"), ("profile", "DHCP-LAN")])],
            );
            t.insert(
                "/ppp/active".into(),
                vec![row(&[("name", "u1"), ("address", "100.64.1.1")])],
            );
        }
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 20, true).await;
        assert!(r.error.unwrap().contains("node name collision"));
        assert!(!r.changed);
        assert_eq!(read(&e.p.lqos_dir.join("ShapedDevices.csv")), csv);
        assert_eq!(read(&e.p.lqos_dir.join("network.json")), net);
        assert_eq!(read(&e.p.state.join("ids.json")), ids);
    }

    #[tokio::test]
    async fn all_routers_down_keeps_old_files() {
        let e = env(None);
        let s = settings();
        run_cycle(&s, &connector(false), &mut BTreeMap::new(), &e.p, T0, true).await;
        let csv = read(&e.p.lqos_dir.join("ShapedDevices.csv"));
        let r = run_cycle(
            &s,
            &connector(true),
            &mut BTreeMap::new(),
            &e.p,
            T0 + 20,
            true,
        )
        .await;
        assert!(r.error.is_some());
        assert!(!r.routers[0].online);
        assert!(r.routers[0].error.as_ref().unwrap().contains("down"));
        assert_eq!(read(&e.p.lqos_dir.join("ShapedDevices.csv")), csv);
    }

    /// topology_import.json as LibreQoS writes it for this pair.
    fn imported(p: &Paths) -> String {
        let net: Value = serde_json::from_str(&read(&p.lqos_dir.join("network.json"))).unwrap();
        let rows: Vec<Row> = csv::Reader::from_path(p.lqos_dir.join("ShapedDevices.csv"))
            .unwrap()
            .deserialize()
            .map(Result::unwrap)
            .collect();
        let n = |s: &str| s.parse::<f64>().unwrap();
        let devices: Vec<Value> = rows
            .iter()
            .map(|r| {
                json!({
                    "circuit_id": r.circuit_id, "device_id": r.device_id,
                    "circuit_name": r.circuit_name, "device_name": r.device_name,
                    "parent_node": r.parent_node, "parent_node_id": r.parent_node_id,
                    "mac": r.mac, "comment": r.comment,
                    "ipv4": [[r.ipv4, 32]], "ipv6": [],
                    "download_min_mbps": n(&r.down_min), "upload_min_mbps": n(&r.up_min),
                    "download_max_mbps": n(&r.down_max), "upload_max_mbps": n(&r.up_max),
                })
            })
            .collect();
        json!({"schema_version":1,"imported":{"compatibility_network_json":net,"shaped_devices":devices}})
            .to_string()
    }

    fn applied_report(p: &Paths) -> Vec<u8> {
        let ops: Vec<Value> = csv::Reader::from_path(p.lqos_dir.join("ShapedDevices.csv"))
            .unwrap()
            .deserialize::<Row>()
            .map(|r| json!({"op":"upsert","circuit_id":r.unwrap().circuit_id}))
            .collect();
        let tx = json!({"schema_version":6,"generation":"g1","leaf_ops":ops});
        cbor(&json!({"Report":{"generation":"g1","report_schema":1,"transaction":cbor(&tx)}}))
    }

    #[tokio::test]
    async fn pending_clears_when_both_proofs_pass() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (sock_dir, bridge) = serve_each(rx);
        let e = env(Some(sock_dir.path().join("analytics.sock")));
        let (s, c) = (settings(), connector(false));
        let mut sessions = BTreeMap::new();
        // Before the import the bridge has no report yet.
        tx.send(cbor(&json!({"Unavailable":"x"}))).unwrap();
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0, true).await;
        assert_eq!(r.dataplane, Check::Waiting { since: T0 });
        let pending: Pending =
            serde_json::from_str(&read(&e.p.state.join("pending.json"))).unwrap();
        assert!(pending.before_known);
        assert_eq!(pending.generation_before, None);

        std::fs::write(
            e.p.lqos_state.join("topology/topology_import.json"),
            imported(&e.p),
        )
        .unwrap();
        tx.send(applied_report(&e.p)).unwrap();
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 20, true).await;
        assert_eq!(r.error, None);
        assert_eq!(r.control_plane, Check::Ok);
        assert_eq!(r.dataplane, Check::Ok);
        assert!(!e.p.state.join("pending.json").exists());
        drop(tx);
        bridge.join().unwrap();
    }

    #[tokio::test]
    async fn three_waiting_cycles_request_the_import_again() {
        let e = env(None);
        let (s, c) = (settings(), connector(false));
        let mut sessions = BTreeMap::new();
        run_cycle(&s, &c, &mut sessions, &e.p, T0, true).await;
        let first: Pending = serde_json::from_str(&read(&e.p.state.join("pending.json"))).unwrap();
        let mut failed = Vec::new();
        for i in 1..=3 {
            let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 20 * i, true).await;
            failed.push(r.apply_failed);
        }
        assert_eq!(failed, [false, false, true]);
        let now: Pending = serde_json::from_str(&read(&e.p.state.join("pending.json"))).unwrap();
        assert_eq!(now.cycles, 0);
        assert_eq!(now.since, T0);
        assert_ne!(now.nonce, first.nonce);
        assert!(read(&e.p.lqos_state.join("scheduler/reload_request.json")).contains(&now.nonce));
    }

    #[test]
    fn router_errors_are_sent_once() {
        let mut last = BTreeSet::new();
        let mut r = CycleReport::default();
        r.routers.push(RouterReport {
            name: "R".into(),
            role: crate::settings::Role::Distribution,
            online: false,
            ppp: 0,
            dhcp: 0,
            hotspot: 0,
            error: Some("timeout".into()),
        });
        let events = |n: &[(Event, Summary)]| n.iter().map(|(e, _)| *e).collect::<Vec<_>>();
        assert_eq!(events(&notices(&r, &mut last)), [Event::Errors]);
        assert!(notices(&r, &mut last).is_empty());
        r.routers[0].error = None;
        assert!(notices(&r, &mut last).is_empty());
        r.routers[0].error = Some("timeout".into());
        r.changed = true;
        assert_eq!(
            events(&notices(&r, &mut last)),
            [Event::Changes, Event::Errors]
        );
    }

    #[test]
    fn second_lock_is_busy() {
        let d = tempfile::tempdir().unwrap();
        let held = try_lock(d.path()).unwrap();
        assert!(held.is_some());
        assert!(try_lock(d.path()).unwrap().is_none());
        drop(held);
        assert!(try_lock(d.path()).unwrap().is_some());
    }
}
