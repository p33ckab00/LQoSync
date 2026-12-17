//! One cycle: read, build, write, ask for the import, prove it. Then the service loop.
use crate::apply::{request_import, write_files, write_if_changed};
use crate::build::{HEADER, Row, build, render_csv, render_network};
use crate::collect::{Kind, collect};
use crate::listen::{SETTLE, TIMING, wait_next, watch};
use crate::lqnet::{
    LQNET_FILE, Source, read_source, render_libreqos_network, rows_from_libreqos_network,
};
use crate::memory::{Memory, random_id, seed_from_csv};
use crate::mikrotik::MikrotikConnector;
use crate::proof::{Pending, control_plane_ok, dataplane_ok, read_dataplane, read_runtime};
use crate::routeros::{Connector, read_router};
use crate::settings::{Role, Settings};
use crate::speed::SpeedParser;
use crate::status::Status;
use crate::telegram::{Event, Summary, local_time, message, send, should_send, wan_message};
use crate::wanstep::{WanReport, wan_step};
use anyhow::{Context, Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Waiting cycles before `apply_failed` and the one new import request.
const MAX_WAIT_CYCLES: u32 = 3;

pub struct Paths {
    pub state: PathBuf,
    pub lqos_dir: PathBuf,
    pub lqos_state: PathBuf,
    pub socket: PathBuf,
    /// LibreQoS config: the cycle reads `[topology] source` from it.
    pub lqos_conf: PathBuf,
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
    /// False when the router has no source on (for example a core router): it is not read.
    #[serde(default = "yes")]
    pub read: bool,
    pub online: bool,
    pub ppp: usize,
    pub dhcp: usize,
    pub hotspot: usize,
    pub error: Option<String>,
}

/// A client that the cycle added or removed, for the journal.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClientChange {
    pub added: bool,
    pub name: String,
    pub circuit: String,
    pub ipv4: String,
    pub mac: String,
    /// The WAN of the client from the lists of the core router. Empty: not known.
    pub wan: String,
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
    /// True when the `apply_failed` notice is due: the first repeat request of a pending.
    #[serde(default)]
    pub apply_failed: bool,
    /// True when the pending had its `apply_failed` notice. The loop then waits the idle interval.
    #[serde(default)]
    pub notified: bool,
    #[serde(default)]
    pub wans: WanReport,
    /// The LibreQoS topology source read in this cycle.
    #[serde(default)]
    pub lqos_source: Option<Source>,
    /// For each name in `summary.updated`: the changed CSV columns.
    #[serde(skip)]
    pub updated_columns: Vec<String>,
    /// The added and removed clients. Not in `status.json`, because all users can read that file.
    #[serde(skip)]
    pub clients: Vec<ClientChange>,
    /// `check` only: the rendered network and rows.
    #[serde(skip)]
    pub network: serde_json::Value,
    #[serde(skip)]
    pub rows: Vec<Row>,
}

/// The folder of `network.json` and `ShapedDevices.csv`. With the LibreQoS source
/// `libreqos_network`, LibreQoS moves these files to its quarantine at each reload
/// (LibreQoS 3.0.11), so lqosync keeps them in its own state folder.
pub fn classic_dir(p: &Paths, source: &Source) -> PathBuf {
    match source {
        Source::Network => p.state.join("classic"),
        _ => p.lqos_dir.clone(),
    }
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

fn yes() -> bool {
    true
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
    let source = read_source(&p.lqos_conf);
    match &source {
        Source::Classic | Source::Network => {}
        Source::Other(name) => rep.warnings.push(format!(
            "LibreQoS topology source is {name}: LibreQoS does not read the lqosync files"
        )),
        Source::Unknown(why) => rep
            .warnings
            .push(format!("LibreQoS topology source is unknown: {why}")),
    }
    rep.lqos_source = Some(source);
    let ids = p.state.join("ids.json");
    let mut mem = Memory::load(&ids)?;

    let mut clients = Vec::new();
    for r in &s.router {
        let src = r.sources();
        let mut rr = RouterReport {
            name: r.name.clone(),
            role: r.role,
            read: src.pppoe || src.dhcp || src.hotspot,
            online: false,
            ppp: 0,
            dhcp: 0,
            hotspot: 0,
            error: None,
        };
        if !rr.read {
            rep.routers.push(rr);
            continue;
        }
        let session = sessions.entry(r.name.clone()).or_default();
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
    // First run: the clients of a router that is down would lose their IDs from the live file.
    let first = mem.entries.is_empty();
    let down: Vec<&str> = rep
        .routers
        .iter()
        .filter(|r| r.read && !r.online)
        .map(|r| r.name.as_str())
        .collect();
    ensure!(
        !first || down.is_empty(),
        "first run needs every router online: {}",
        down.join(", ")
    );
    let defaulted = clients.iter().filter(|c| c.defaulted).count();
    if defaulted > 0 {
        rep.warnings
            .push(format!("{defaulted} clients use the default speed"));
    }

    let cdir = classic_dir(p, rep.lqos_source.as_ref().expect("set at the cycle start"));
    let csv_path = cdir.join("ShapedDevices.csv");
    let net_path = cdir.join("network.json");
    let lqnet_path = p.lqos_dir.join(LQNET_FILE);
    let mut old_csv = read_or_empty(&csv_path)?;
    // Source libreqos_network without the classic copy (a lost state folder): the IDs and the
    // change summary come from the LibreQoS file, so the circuits keep their IDs.
    if old_csv.is_empty() && cdir != p.lqos_dir {
        let rows = rows_from_libreqos_network(&read_or_empty(&lqnet_path)?);
        if !rows.is_empty() {
            old_csv = render_csv(&rows);
        }
    }
    // First run: keep the IDs of the live file. `check` does this on its own copy of memory.
    if first {
        seed_from_csv(&mut mem, &old_csv, &clients);
    }
    let out = build(s, &clients, &mut mem, now)?;
    rep.warnings.extend(out.warnings);
    let network = render_network(&out.network);
    let csv = render_csv(&out.rows);
    // Both formats every time: a LibreQoS source switch finds a current file at once.
    let (lqnet, lqnet_warnings) = render_libreqos_network(&out.network, &out.rows);
    rep.warnings.extend(lqnet_warnings);
    rep.nodes = out.network.as_object().map_or(0, |m| m.len());
    rep.devices = out.rows.len();
    let (summary, columns, bad, clients) = diff(&old_csv, &out.rows);
    rep.summary = summary;
    rep.clients = clients;
    rep.updated_columns = columns;
    if bad > 0 {
        rep.warnings.push(format!(
            "{bad} rows of {} are not readable{}",
            csv_path.display(),
            if first { "; they give no IDs" } else { "" }
        ));
    }
    rep.changed = old_csv != csv
        || read_or_empty(&net_path)? != network
        || read_or_empty(&lqnet_path)? != lqnet;
    // After the build (memory is final), before the check return: `check` shows the WAN plan.
    rep.wans = wan_step(s, c, sessions, p, &mem, &down, now, write).await;
    for x in &mut rep.clients {
        x.wan = rep
            .wans
            .circuit_wan
            .get(&x.circuit)
            .cloned()
            .unwrap_or_default();
    }
    // `check` only shows what would change: no proof checks.
    if !write {
        (rep.network, rep.rows) = (out.network, out.rows);
        return Ok(());
    }

    std::fs::create_dir_all(&p.state).with_context(|| format!("make {}", p.state.display()))?;
    // Memory first: if a file write fails, the next cycle uses the same IDs.
    mem.save(&ids)?;
    let pending_path = p.state.join("pending.json");
    let mut pending = load_pending(&pending_path, rep)?;
    if rep.changed {
        // The pending goes to disk before the files. After a crash between the two writes,
        // it waits MAX_WAIT_CYCLES and then asks for the import again.
        // A new write replaces an old pending.
        let new = Pending {
            since: now,
            cycles: 0,
            notified: false,
            nonce: random_id()?,
        };
        save_pending(&pending_path, &new)?;
        let backups = p.state.join("backups");
        std::fs::create_dir_all(&cdir).with_context(|| format!("make {}", cdir.display()))?;
        write_files(
            &[
                (&net_path, &network),
                (&csv_path, &csv),
                (&lqnet_path, &lqnet),
            ],
            &backups,
            s.runtime.keep_backups,
            now,
        )?;
        if let Err(e) = request_import(&p.lqos_state, now, &new.nonce) {
            rep.error = Some(format!("{e:#}"));
        }
        pending = Some(new);
    }
    match pending.as_mut() {
        Some(pd) => prove(p, pd, rep.changed, &network, &out.rows, now, rep).await,
        None => Ok(()),
    }
}

/// Check a pending import. Both checks pass: remove it. Else count the cycle;
/// at the limit, send the notice and ask for the import again one time. After that, only wait.
async fn prove(
    p: &Paths,
    pd: &mut Pending,
    fresh: bool,
    network: &str,
    rows: &[Row],
    now: u64,
    rep: &mut CycleReport,
) -> Result<()> {
    let path = p.state.join("pending.json");
    // A request from this cycle gets its first check in the next cycle.
    let waiting = Check::Waiting { since: pd.since };
    rep.control_plane = if !fresh && control_plane_ok(&p.lqos_state, network, rows) {
        Check::Ok
    } else {
        waiting.clone()
    };
    // The dataplane check starts when the import is proved and the runtime is ready.
    let runtime = read_runtime(&p.lqos_state).filter(|rt| rt.ready);
    rep.dataplane = match runtime {
        Some(rt) if rep.control_plane == Check::Ok => match read_dataplane(&p.socket).await {
            Ok(Some(d)) if dataplane_ok(&d, &rt, rows) => Check::Ok,
            Ok(_) => waiting,
            Err(e) => Check::Failed(format!("bridge read failed: {e:#}")),
        },
        _ => waiting,
    };
    if rep.control_plane == Check::Ok && rep.dataplane == Check::Ok {
        return std::fs::remove_file(&path).with_context(|| format!("remove {}", path.display()));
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
    rep.summary.waiting = Some(format!(
        "{} since {}",
        open.join(", "),
        local_time(pd.since)
    ));
    if !fresh && !pd.notified {
        pd.cycles += 1;
        if pd.cycles >= MAX_WAIT_CYCLES {
            pd.nonce = random_id()?;
            rep.apply_failed = true;
            pd.notified = true;
            rep.notified = true;
            save_pending(&path, pd)?;
            return request_import(&p.lqos_state, now, &pd.nonce);
        }
    }
    rep.notified = pd.notified;
    save_pending(&path, pd)
}

/// A corrupt file is a warning: it is removed and the cycle continues without a pending.
/// Only write mode calls this.
fn load_pending(path: &Path, rep: &mut CycleReport) -> Result<Option<Pending>> {
    let text = read_or_empty(path)?;
    if text.is_empty() {
        return Ok(None);
    }
    match serde_json::from_str(&text) {
        Ok(pd) => Ok(Some(pd)),
        Err(e) => {
            let w = format!("{} is not readable ({e}); it is ignored", path.display());
            rep.warnings.push(w);
            std::fs::remove_file(path).with_context(|| format!("remove {}", path.display()))?;
            Ok(None)
        }
    }
}

fn save_pending(path: &Path, pd: &Pending) -> Result<()> {
    write_if_changed(path, &serde_json::to_vec(pd)?).map(|_| ())
}

/// File text. A missing file is empty.
fn read_or_empty(p: &Path) -> Result<String> {
    match std::fs::read_to_string(p) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e).with_context(|| format!("read {}", p.display())),
    }
}

/// Changes by Circuit ID between the CSV on disk and the new rows, the changed columns
/// of each updated row, and the count of unreadable old rows.
fn diff(old_csv: &str, new: &[Row]) -> (Summary, Vec<String>, usize, Vec<ClientChange>) {
    let mut bad = 0;
    let old: BTreeMap<String, Row> = csv::Reader::from_reader(old_csv.as_bytes())
        .deserialize::<Row>()
        .filter_map(|r| r.map_err(|_| bad += 1).ok())
        .map(|r| (r.circuit_id.clone(), r))
        .collect();
    let mut s = Summary::default();
    let mut columns = Vec::new();
    let mut seen = BTreeSet::new();
    let mut clients = Vec::new();
    let change = |added, r: &Row| ClientChange {
        added,
        name: r.circuit_name.clone(),
        circuit: r.circuit_id.clone(),
        ipv4: r.ipv4.clone(),
        mac: r.mac.clone(),
        wan: String::new(),
    };
    for r in new {
        seen.insert(r.circuit_id.as_str());
        // `kind` is not in the CSV, so it is not compared.
        let plain = Row {
            kind: None,
            ..r.clone()
        };
        match old.get(&r.circuit_id) {
            None => {
                s.added.push(r.circuit_name.clone());
                clients.push(change(true, r));
            }
            Some(o) if *o != plain => {
                s.updated.push(r.circuit_name.clone());
                columns.push(changed_columns(o, &plain));
            }
            Some(_) => {}
        }
    }
    for o in old
        .values()
        .filter(|o| !seen.contains(o.circuit_id.as_str()))
    {
        s.removed.push(o.circuit_name.clone());
        clients.push(change(false, o));
    }
    (s, columns, bad, clients)
}

/// The changed CSV columns, with `old -> new` for the rate columns.
fn changed_columns(old: &Row, new: &Row) -> String {
    let (a, b) = (serde_json::json!(old), serde_json::json!(new));
    HEADER
        .iter()
        .filter(|h| a[h] != b[h])
        .map(|h| match h.ends_with("Mbps") {
            true => format!(
                "{h} {} -> {}",
                a[h].as_str().unwrap_or(""),
                b[h].as_str().unwrap_or("")
            ),
            false => h.to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ")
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
    let s = &r.summary;
    // A file change without a client change (a node rate, the first libreqos_network.json)
    // has nothing to list.
    if r.changed && !(s.added.is_empty() && s.updated.is_empty() && s.removed.is_empty()) {
        out.push((Event::Changes, s.clone()));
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
        .chain(
            r.wans
                .writer
                .strip_prefix("error: ")
                .map(|e| format!("wan writer: {e}")),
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

/// Messages that wait for the Telegram task. More are dropped: a long Telegram outage must
/// not fill the memory.
const TELEGRAM_QUEUE: usize = 32;

type TelegramQueue = tokio::sync::mpsc::Sender<(&'static str, String)>;

/// Send the Telegram messages in a task, in queue order. A slow or dead Telegram (10 s for
/// each send) then does not delay the cycles.
fn spawn_sender<F, Fut>(send: F) -> (TelegramQueue, tokio::task::JoinHandle<()>)
where
    F: Fn(String) -> Fut + Send + 'static,
    Fut: Future<Output = Result<(), String>> + Send + 'static,
{
    let (tx, mut rx) = tokio::sync::mpsc::channel::<(&'static str, String)>(TELEGRAM_QUEUE);
    let task = tokio::spawn(async move {
        while let Some((label, text)) = rx.recv().await {
            if let Err(e) = send(text).await {
                eprintln!("<3>lqosync: telegram {label}: {e}");
            }
        }
    });
    (tx, task)
}

/// Put a message in the Telegram queue. False when the queue is full: the message is dropped.
fn queue(tx: &TelegramQueue, label: &'static str, text: String) -> bool {
    let ok = tx.try_send((label, text)).is_ok();
    if !ok {
        eprintln!("<4>lqosync: telegram {label}: the queue is full; the message is dropped");
    }
    ok
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Stop when `lqosync3.service` is active: two writers of the same files must not run.
/// Only exit code 0 of `systemctl is-active` stops. Time limit: 5 s.
async fn old_service_stopped(systemctl: &str) -> Result<()> {
    let program = systemctl.to_string();
    let job = tokio::task::spawn_blocking(move || {
        std::process::Command::new(program)
            .args(["is-active", "--quiet", "lqosync3.service"])
            .status()
            .is_ok_and(|s| s.success())
    });
    let active = matches!(
        tokio::time::timeout(Duration::from_secs(5), job).await,
        Ok(Ok(true))
    );
    ensure!(
        !active,
        "lqosync3.service is active: stop it first (README step 2)"
    );
    Ok(())
}

/// The active interval while a change or an open proof waits.
/// The idle interval when nothing waits, or after the `apply_failed` notice.
fn wait_secs(rt: &crate::settings::Runtime, r: &CycleReport) -> u64 {
    let open = r.control_plane.open() || r.dataplane.open();
    if r.changed || r.wans.busy || (open && !r.notified) {
        rt.scan_interval_active
    } else {
        rt.scan_interval_idle
    }
}

/// The service loop. SIGTERM or SIGINT stops it after the current cycle.
pub async fn run(s: Settings, p: Paths) -> Result<()> {
    use tokio::signal::unix::{SignalKind, signal};
    old_service_stopped("systemctl").await?;
    let _lock = try_lock(&p.state)?.ok_or_else(|| anyhow!("another lqosync run is active"))?;
    let mut term = signal(SignalKind::terminate())?;
    let mut int = signal(SignalKind::interrupt())?;
    let started = unix_now();
    let mut sessions = BTreeMap::new();
    let mut last_errors = BTreeSet::new();
    let mut seen_warnings = BTreeSet::new();
    println!(
        "{}",
        crate::journal::with_priority(&crate::journal::start_line(&s))
    );
    let telegram = s.telegram.clone();
    let (tg, sender) = spawn_sender(move |text: String| {
        let t = telegram.clone();
        async move { send(&t, &text).await }
    });
    let notify = |ev: Event, sum: &Summary, now: u64| {
        if should_send(&s.telegram, ev) {
            queue(&tg, ev.name(), message(ev, sum, now));
        }
    };
    notify(Event::Start, &Summary::default(), started);
    let wake = std::sync::Arc::new(tokio::sync::Notify::new());
    for r in &s.router {
        let src = r.sources();
        if src.pppoe || src.dhcp || src.hotspot {
            tokio::spawn(watch(r.clone(), wake.clone(), TIMING));
        }
    }
    let gap = Duration::from_secs(s.runtime.scan_interval_active);
    loop {
        let now = unix_now();
        let report = run_cycle(&s, &MikrotikConnector, &mut sessions, &p, now, true).await;
        if let Some(e) = &report.error {
            eprintln!("<3>lqosync: cycle error: {e}");
        }
        for (ev, sum) in notices(&report, &mut last_errors) {
            notify(ev, &sum, now);
        }
        if !report.wans.events.is_empty() && should_send(&s.telegram, Event::Wan) {
            queue(&tg, "wan", wan_message(&report.wans.events, now));
        }
        let wait = wait_secs(&s.runtime, &report);
        let every = s.runtime.log_every_cycle;
        for line in crate::journal::cycle_lines(&report, wait, every, &mut seen_warnings) {
            println!("{}", crate::journal::with_priority(&line));
        }
        let status = Status {
            pid: std::process::id(),
            started,
            last_cycle: now,
            next_cycle: unix_now() + wait,
            report,
        };
        if let Err(e) = status.save(&p.state) {
            eprintln!("<3>lqosync: {e:#}");
        }
        tokio::select! {
            _ = wait_next(&wake, Duration::from_secs(wait), gap, SETTLE) => {}
            _ = term.recv() => break,
            _ = int.recv() => break,
        }
    }
    // Give the last messages a short time to go out.
    drop(tg);
    let _ = tokio::time::timeout(Duration::from_secs(15), sender).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lqnet::Source;
    use crate::proof::tests::{cbor, serve_each};
    use crate::routeros::{ReadError, RosRow, RouterSession};
    use crate::settings::Router;
    use serde_json::{Value, json};
    use std::os::unix::fs::PermissionsExt;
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
        async fn command(
            &mut self,
            _path: &str,
            _attrs: &[(&str, &str)],
        ) -> Result<Vec<RosRow>, ReadError> {
            Ok(vec![])
        }
    }

    struct FakeConnector {
        tables: Tables,
        down: Vec<String>,
    }
    impl Connector for FakeConnector {
        type Session = FakeSession;
        async fn connect(&self, r: &Router) -> Result<FakeSession, ReadError> {
            if self.down.contains(&r.name) {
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

    /// Routers named in `down` refuse the login.
    fn connector(down: &[&str]) -> FakeConnector {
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
            down: down.iter().map(|d| d.to_string()).collect(),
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
            lqos_conf: d.join("lqos.conf"),
        };
        std::fs::write(&p.lqos_conf, "[topology]\nsource = \"shaped_devices\"\n").unwrap();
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
        let r = run_cycle(&settings(), &connector(&[]), &mut sessions, &e.p, T0, true).await;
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
        // A request from this cycle gets its first check in the next cycle.
        assert_eq!(r.dataplane, Check::Waiting { since: T0 });
        assert_eq!(r.control_plane, Check::Waiting { since: T0 });
        assert!(e.p.state.join("ids.json").exists());
        // The core router has no source on, so it is listed but not read.
        assert_eq!(r.routers.len(), 2);
        assert!(r.routers[0].read && r.routers[0].online);
        assert!(!r.routers[1].read && !r.routers[1].online && r.routers[1].error.is_none());
        assert_eq!(r.routers[0].dhcp, 2);
        assert!(sessions["FSEHub-Distro"].is_some());
    }

    #[tokio::test]
    async fn second_cycle_with_same_routers_writes_nothing() {
        let e = env(None);
        let (s, c) = (settings(), connector(&[]));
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
                   OLD00001,DHCP-pc1,DEV00001,pc1,X,,,,100.64.0.1,,1,1,10,10,\n\
                   bad,row\n";
        std::fs::write(e.p.lqos_dir.join("ShapedDevices.csv"), old).unwrap();
        let r = run_cycle(
            &settings(),
            &connector(&[]),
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
        assert_eq!(
            r.updated_columns,
            [
                "Parent Node, Parent Node ID, MAC, Download Min Mbps 1 -> 5, Upload Min Mbps 1 -> 5, \
              Download Max Mbps 10 -> 50, Upload Max Mbps 10 -> 50, Comment"
            ]
        );
        assert_eq!(r.rows.len(), 2);
        assert!(r.network.get("DHCP-LAN-FSEHub-Distro").is_some());
        assert_eq!(r.summary.added, ["DHCP-pc2"]);
        assert!(
            r.warnings.iter().any(|w| w.starts_with("1 rows of")),
            "{:?}",
            r.warnings
        );
        assert!(!e.p.state.exists());
        assert!(!e.p.lqos_dir.join("network.json").exists());
        assert_eq!(read(&e.p.lqos_dir.join("ShapedDevices.csv")), old);
        assert!(!e.p.lqos_state.join("scheduler").exists());
        assert!(!e.p.lqos_dir.join("libreqos_network.json").exists());
        assert_eq!(r.lqos_source, Some(Source::Classic));
    }

    #[tokio::test]
    async fn first_cycle_writes_three_files() {
        let e = env(None);
        let r = run_cycle(
            &settings(),
            &connector(&[]),
            &mut BTreeMap::new(),
            &e.p,
            T0,
            true,
        )
        .await;
        assert_eq!(r.error, None);
        assert_eq!(r.lqos_source, Some(Source::Classic));
        let path = e.p.lqos_dir.join("libreqos_network.json");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o644);
        let doc: Value = serde_json::from_str(&read(&path)).unwrap();
        assert_eq!(doc["schema_version"], 2);
        assert_eq!(doc["circuits"].as_array().unwrap().len(), r.devices);
        let ours = |w: &&String| w.contains("LibreQoS") || w.contains("libreqos_network");
        assert!(!r.warnings.iter().any(|w| ours(&w)), "{:?}", r.warnings);
    }

    #[tokio::test]
    async fn network_source_puts_only_libreqos_network_in_the_lqos_dir() {
        let e = env(None);
        std::fs::write(
            &e.p.lqos_conf,
            "[topology]\nsource = \"libreqos_network\"\n",
        )
        .unwrap();
        let r = run_cycle(
            &settings(),
            &connector(&[]),
            &mut BTreeMap::new(),
            &e.p,
            T0,
            true,
        )
        .await;
        assert_eq!(r.error, None);
        assert_eq!(r.lqos_source, Some(Source::Network));
        assert!(e.p.lqos_dir.join("libreqos_network.json").exists());
        // LibreQoS moves the classic pair to its quarantine in this mode: lqosync keeps it in its state.
        assert!(!e.p.lqos_dir.join("network.json").exists());
        assert!(!e.p.lqos_dir.join("ShapedDevices.csv").exists());
        let classic = e.p.state.join("classic");
        assert!(read(&classic.join("ShapedDevices.csv")).contains("DHCP-pc1"));
        assert!(read(&classic.join("network.json")).contains("DHCP-LAN-FSEHub-Distro"));
    }

    #[tokio::test]
    async fn network_source_second_cycle_has_no_change() {
        let e = env(None);
        std::fs::write(
            &e.p.lqos_conf,
            "[topology]\nsource = \"libreqos_network\"\n",
        )
        .unwrap();
        let (s, c) = (settings(), connector(&[]));
        let mut sessions = BTreeMap::new();
        run_cycle(&s, &c, &mut sessions, &e.p, T0, true).await;
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 20, true).await;
        assert_eq!(r.error, None);
        assert!(!r.changed);
        assert!(r.summary.added.is_empty());
    }

    #[tokio::test]
    async fn network_source_without_state_keeps_ids_from_libreqos_network() {
        // The IDs that an earlier install gave, in the LibreQoS file only.
        let old = env(None);
        let (s, c) = (settings(), connector(&[]));
        run_cycle(&s, &c, &mut BTreeMap::new(), &old.p, T0, true).await;
        let lqnet = read(&old.p.lqos_dir.join("libreqos_network.json"));
        let ids = |text: &str| -> Vec<String> {
            let v: Value = serde_json::from_str(text).unwrap();
            v["circuits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["id"].to_string())
                .collect()
        };
        // A new state folder (no ids.json, no classic copy) and the source libreqos_network.
        let e = env(None);
        std::fs::write(
            &e.p.lqos_conf,
            "[topology]\nsource = \"libreqos_network\"\n",
        )
        .unwrap();
        std::fs::write(e.p.lqos_dir.join("libreqos_network.json"), &lqnet).unwrap();
        let r = run_cycle(&s, &c, &mut BTreeMap::new(), &e.p, T0 + 60, true).await;
        assert_eq!(r.error, None);
        assert!(r.summary.added.is_empty(), "{:?}", r.summary.added);
        assert_eq!(
            ids(&read(&e.p.lqos_dir.join("libreqos_network.json"))),
            ids(&lqnet)
        );
    }

    #[tokio::test]
    async fn telegram_queue_does_not_wait_and_keeps_the_order() {
        let got = Arc::new(Mutex::new(Vec::new()));
        let g = got.clone();
        let (tx, task) = spawn_sender(move |text: String| {
            let g = g.clone();
            async move {
                tokio::time::sleep(Duration::from_millis(50)).await;
                g.lock().unwrap().push(text);
                Ok(())
            }
        });
        let t0 = std::time::Instant::now();
        for i in 0..3 {
            assert!(queue(&tx, "x", format!("m{i}")));
        }
        assert!(t0.elapsed() < Duration::from_millis(40));
        drop(tx);
        task.await.unwrap();
        assert_eq!(*got.lock().unwrap(), ["m0", "m1", "m2"]);
    }

    #[tokio::test]
    async fn full_telegram_queue_drops_the_message() {
        // A send that never ends: the queue fills up.
        let (tx, _task) =
            spawn_sender(|_text: String| std::future::pending::<Result<(), String>>());
        assert!(queue(&tx, "x", "first".into()));
        // Let the task take the first message into its stuck send.
        for _ in 0..3 {
            tokio::task::yield_now().await;
        }
        let sent = (0..TELEGRAM_QUEUE + 5)
            .filter(|i| queue(&tx, "x", i.to_string()))
            .count();
        assert_eq!(sent, TELEGRAM_QUEUE);
    }

    #[test]
    fn classic_dir_follows_the_source() {
        let e = env(None);
        assert_eq!(classic_dir(&e.p, &Source::Classic), e.p.lqos_dir);
        assert_eq!(
            classic_dir(&e.p, &Source::Other("uisp".into())),
            e.p.lqos_dir
        );
        assert_eq!(
            classic_dir(&e.p, &Source::Unknown("x".into())),
            e.p.lqos_dir
        );
        assert_eq!(
            classic_dir(&e.p, &Source::Network),
            e.p.state.join("classic")
        );
    }

    #[tokio::test]
    async fn unchanged_world_does_not_rewrite_libreqos_network() {
        let e = env(None);
        let (s, c) = (settings(), connector(&[]));
        let mut sessions = BTreeMap::new();
        run_cycle(&s, &c, &mut sessions, &e.p, T0, true).await;
        let path = e.p.lqos_dir.join("libreqos_network.json");
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 20, true).await;
        assert!(!r.changed);
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            before
        );
    }

    #[tokio::test]
    async fn libreqos_network_change_alone_counts_as_change() {
        let e = env(None);
        let (s, c) = (settings(), connector(&[]));
        let mut sessions = BTreeMap::new();
        run_cycle(&s, &c, &mut sessions, &e.p, T0, true).await;
        let path = e.p.lqos_dir.join("libreqos_network.json");
        let text = read(&path);
        std::fs::remove_file(&path).unwrap();
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 20, true).await;
        assert_eq!(r.error, None);
        assert!(r.changed);
        assert_eq!(read(&path), text);
    }

    #[tokio::test]
    async fn unreadable_lqos_conf_is_a_warning_not_an_error() {
        let e = env(None);
        std::fs::remove_file(&e.p.lqos_conf).unwrap();
        let r = run_cycle(
            &settings(),
            &connector(&[]),
            &mut BTreeMap::new(),
            &e.p,
            T0,
            true,
        )
        .await;
        assert_eq!(r.error, None);
        assert!(matches!(r.lqos_source, Some(Source::Unknown(_))));
        assert!(e.p.lqos_dir.join("libreqos_network.json").exists());
        assert!(e.p.lqos_dir.join("ShapedDevices.csv").exists());
        let conf = e.p.lqos_conf.display().to_string();
        assert_eq!(
            r.warnings.iter().filter(|w| w.contains(&conf)).count(),
            1,
            "{:?}",
            r.warnings
        );
    }

    #[tokio::test]
    async fn crm_source_is_a_warning() {
        let e = env(None);
        std::fs::write(&e.p.lqos_conf, "[topology]\nsource = \"uisp\"\n").unwrap();
        let r = run_cycle(
            &settings(),
            &connector(&[]),
            &mut BTreeMap::new(),
            &e.p,
            T0,
            true,
        )
        .await;
        assert_eq!(r.error, None);
        assert_eq!(r.lqos_source, Some(Source::Other("uisp".into())));
        assert!(
            r.warnings.contains(
                &"LibreQoS topology source is uisp: LibreQoS does not read the lqosync files"
                    .to_string()
            ),
            "{:?}",
            r.warnings
        );
    }

    #[tokio::test]
    async fn collision_error_keeps_old_files() {
        let e = env(None);
        let s = settings();
        let c = connector(&[]);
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
        run_cycle(&s, &connector(&[]), &mut BTreeMap::new(), &e.p, T0, true).await;
        let csv = read(&e.p.lqos_dir.join("ShapedDevices.csv"));
        let r = run_cycle(
            &s,
            &connector(&["FSEHub-Distro"]),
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
        let tx = json!({"schema_version":6,"generation":GEN,"leaf_ops":ops});
        cbor(&json!({"Report":{"generation":GEN,"report_schema":1,"transaction":cbor(&tx)}}))
    }

    #[tokio::test]
    async fn pending_clears_when_both_proofs_pass() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (sock_dir, bridge) = serve_each(rx);
        let e = env(Some(sock_dir.path().join("analytics.sock")));
        let (s, c) = (settings(), connector(&[]));
        let mut sessions = BTreeMap::new();
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0, true).await;
        assert_eq!(r.dataplane, Check::Waiting { since: T0 });
        assert!(e.p.state.join("pending.json").exists());

        std::fs::write(
            e.p.lqos_state.join("topology/topology_import.json"),
            imported(&e.p),
        )
        .unwrap();
        runtime(&e.p, true);
        // The bridge has no report yet: still waiting.
        tx.send(cbor(&json!({"Unavailable":"x"}))).unwrap();
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 20, true).await;
        assert_eq!(r.dataplane, Check::Waiting { since: T0 });
        tx.send(applied_report(&e.p)).unwrap();
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 20, true).await;
        assert_eq!(r.error, None);
        assert_eq!(r.control_plane, Check::Ok);
        assert_eq!(r.dataplane, Check::Ok);
        assert!(!e.p.state.join("pending.json").exists());
        drop(tx);
        bridge.join().unwrap();
    }

    fn pending(p: &Paths) -> Pending {
        serde_json::from_str(&read(&p.state.join("pending.json"))).unwrap()
    }

    #[tokio::test]
    async fn waiting_cycles_request_again_and_notify_once() {
        let e = env(None);
        let (s, c) = (settings(), connector(&[]));
        let mut sessions = BTreeMap::new();
        run_cycle(&s, &c, &mut sessions, &e.p, T0, true).await;
        let first = pending(&e.p);
        // A crash after the file write and before the request: no request on disk.
        let req = e.p.lqos_state.join("scheduler/reload_request.json");
        std::fs::remove_file(&req).unwrap();
        let mut failed = Vec::new();
        let mut nonces = Vec::new();
        for i in 1..=6 {
            let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 20 * i, true).await;
            let since = format!("since {}", local_time(T0));
            assert!(r.summary.waiting.unwrap().ends_with(&since));
            failed.push(r.apply_failed);
            nonces.push(pending(&e.p).nonce);
        }
        // After 3 waiting cycles: one notice and one new request. After that it only waits.
        assert_eq!(failed, [false, false, true, false, false, false]);
        assert_ne!(nonces[2], first.nonce);
        assert_eq!(nonces[5], nonces[2]);
        let now = pending(&e.p);
        assert!(now.notified);
        assert_eq!(now.since, T0);
        assert!(read(&req).contains(&now.nonce));
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 140, true).await;
        assert!(r.notified && !r.apply_failed);
        assert_eq!(wait_secs(&s.runtime, &r), s.runtime.scan_interval_idle);
    }

    #[tokio::test]
    async fn pending_without_files_still_writes_and_requests() {
        let e = env(None);
        // A crash after the pending was saved and before the files were written.
        std::fs::create_dir_all(&e.p.state).unwrap();
        let old = Pending {
            since: 1,
            cycles: 2,
            notified: false,
            nonce: "old".into(),
        };
        std::fs::write(
            e.p.state.join("pending.json"),
            serde_json::to_vec(&old).unwrap(),
        )
        .unwrap();
        let r = run_cycle(
            &settings(),
            &connector(&[]),
            &mut BTreeMap::new(),
            &e.p,
            T0,
            true,
        )
        .await;
        assert!(r.changed);
        assert!(e.p.lqos_dir.join("ShapedDevices.csv").exists());
        let now = pending(&e.p);
        assert_eq!((now.since, now.cycles), (T0, 0));
        assert!(read(&e.p.lqos_state.join("scheduler/reload_request.json")).contains(&now.nonce));
    }

    #[tokio::test]
    async fn bridge_read_failure_recovers() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (sock_dir, bridge) = serve_each(rx);
        let mut e = env(None);
        let (s, c) = (settings(), connector(&[]));
        let mut sessions = BTreeMap::new();
        run_cycle(&s, &c, &mut sessions, &e.p, T0, true).await;
        std::fs::write(
            e.p.lqos_state.join("topology/topology_import.json"),
            imported(&e.p),
        )
        .unwrap();
        runtime(&e.p, true);
        // The bridge socket is missing: the dataplane check fails for this cycle.
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 20, true).await;
        assert_eq!(r.control_plane, Check::Ok);
        assert!(matches!(r.dataplane, Check::Failed(_)));
        e.p.socket = sock_dir.path().join("analytics.sock");
        tx.send(applied_report(&e.p)).unwrap();
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 40, true).await;
        assert_eq!((r.control_plane, r.dataplane), (Check::Ok, Check::Ok));
        assert!(!e.p.state.join("pending.json").exists());
        drop(tx);
        bridge.join().unwrap();
    }

    /// A 64-hex shaping generation, as the runtime and the bridge give it.
    const GEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn runtime(p: &Paths, ready: bool) {
        std::fs::write(
            p.lqos_state.join("topology/topology_runtime_status.json"),
            json!({"schema_version":1,"ready":ready,"shaping_generation":GEN}).to_string(),
        )
        .unwrap();
    }

    #[tokio::test]
    async fn same_generation_write_passes_when_runtime_is_ready() {
        let (tx, rx) = std::sync::mpsc::channel();
        let (sock_dir, bridge) = serve_each(rx);
        let mut e = env(None);
        let (s, c) = (settings(), connector(&[]));
        let mut sessions = BTreeMap::new();
        run_cycle(&s, &c, &mut sessions, &e.p, T0, true).await;
        // The cutover write: the same pair again. The bridge world and its generation stay.
        std::fs::remove_file(e.p.lqos_dir.join("network.json")).unwrap();
        e.p.socket = sock_dir.path().join("analytics.sock");
        // The bridge already applied this world before the write.
        tx.send(applied_report(&e.p)).unwrap();
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 20, true).await;
        assert!(r.changed);
        std::fs::write(
            e.p.lqos_state.join("topology/topology_import.json"),
            imported(&e.p),
        )
        .unwrap();
        runtime(&e.p, false);
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 40, true).await;
        assert_eq!(r.control_plane, Check::Ok);
        assert_eq!(r.dataplane, Check::Waiting { since: T0 + 20 });
        runtime(&e.p, true);
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 60, true).await;
        assert_eq!((r.control_plane, r.dataplane), (Check::Ok, Check::Ok));
        assert!(!e.p.state.join("pending.json").exists());
        drop(tx);
        bridge.join().unwrap();
    }

    #[tokio::test]
    async fn first_run_needs_every_router_online() {
        let e = env(None);
        let mut s = settings();
        s.router[1].dhcp = Some(true);
        let r = run_cycle(
            &s,
            &connector(&["FSE-CORE"]),
            &mut BTreeMap::new(),
            &e.p,
            T0,
            true,
        )
        .await;
        assert_eq!(
            r.error.as_deref(),
            Some("first run needs every router online: FSE-CORE")
        );
        assert!(!e.p.state.join("ids.json").exists());
        assert!(!e.p.lqos_dir.join("ShapedDevices.csv").exists());
    }

    #[tokio::test]
    async fn corrupt_pending_is_a_warning() {
        let e = env(None);
        let (s, c) = (settings(), connector(&[]));
        let mut sessions = BTreeMap::new();
        run_cycle(&s, &c, &mut sessions, &e.p, T0, true).await;
        std::fs::write(e.p.state.join("pending.json"), "{broken").unwrap();
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 20, true).await;
        assert_eq!(r.error, None);
        assert!(
            r.warnings
                .iter()
                .any(|w| w.contains("pending.json is not readable"))
        );
        assert_eq!(r.control_plane, Check::NotNeeded);
        // Removed, so the warning comes once.
        assert!(!e.p.state.join("pending.json").exists());
    }

    #[tokio::test]
    async fn check_mode_skips_the_proof() {
        let e = env(None);
        let (s, c) = (settings(), connector(&[]));
        let mut sessions = BTreeMap::new();
        run_cycle(&s, &c, &mut sessions, &e.p, T0, true).await;
        let before = read(&e.p.state.join("pending.json"));
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0 + 20, false).await;
        assert_eq!(
            (r.control_plane, r.dataplane),
            (Check::NotNeeded, Check::NotNeeded)
        );
        assert!(!r.changed);
        assert_eq!(read(&e.p.state.join("pending.json")), before);
    }

    #[test]
    fn router_errors_are_sent_once() {
        let mut last = BTreeSet::new();
        let mut r = CycleReport::default();
        r.routers.push(RouterReport {
            name: "R".into(),
            role: crate::settings::Role::Distribution,
            read: true,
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
        r.summary.added = vec!["DHCP-pc1".into()];
        assert_eq!(
            events(&notices(&r, &mut last)),
            [Event::Changes, Event::Errors]
        );
    }

    #[test]
    fn file_change_without_client_change_sends_no_changes_notice() {
        // For example the first write of libreqos_network.json: no client was added, updated or removed.
        let r = CycleReport {
            changed: true,
            ..Default::default()
        };
        assert!(notices(&r, &mut BTreeSet::new()).is_empty());
    }

    #[test]
    fn open_proof_uses_the_active_interval_until_the_notice() {
        let rt = settings().runtime;
        let mut r = CycleReport::default();
        assert_eq!(wait_secs(&rt, &r), rt.scan_interval_idle);
        r.dataplane = Check::Waiting { since: 1 };
        assert_eq!(wait_secs(&rt, &r), rt.scan_interval_active);
        r.notified = true;
        assert_eq!(wait_secs(&rt, &r), rt.scan_interval_idle);
        r.changed = true;
        assert_eq!(wait_secs(&rt, &r), rt.scan_interval_active);
    }

    #[tokio::test]
    async fn active_lqosync3_stops_run() {
        // `true` exits 0 as an active unit does; `false` exits 1 as a stopped unit does.
        let e = old_service_stopped("true").await.unwrap_err();
        assert_eq!(
            e.to_string(),
            "lqosync3.service is active: stop it first (README step 2)"
        );
        assert!(old_service_stopped("false").await.is_ok());
        assert!(old_service_stopped("/nonexistent/systemctl").await.is_ok());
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

    #[tokio::test]
    async fn cycle_runs_the_wan_step() {
        let e = env(None);
        let (s, c) = (settings(), connector(&[]));
        let mut sessions = BTreeMap::new();
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0, false).await;
        assert_eq!(r.wans.writer, "planned (check)");
        assert_eq!(r.wans.changes.len(), 2, "{:?}", r.wans);
        let names: Vec<_> = r
            .clients
            .iter()
            .map(|c| (c.added, c.name.as_str()))
            .collect();
        assert_eq!(names, [(true, "DHCP-pc1"), (true, "DHCP-pc2")]);
        for c in &r.clients {
            assert!(!c.ipv4.is_empty() && !c.mac.is_empty(), "{c:?}");
            assert!(c.wan.starts_with("WAN"), "{c:?}");
        }
        assert!(!e.p.state.exists());
        let r = run_cycle(&s, &c, &mut sessions, &e.p, T0, true).await;
        assert_eq!(r.wans.writer, "off");
        assert!(e.p.state.join("wan.json").exists());
    }

    #[test]
    fn wan_writer_errors_are_sent_once() {
        let mut last = BTreeSet::new();
        let mut r = CycleReport::default();
        r.wans.writer = "error: 2 of 2 writes not done; first error: timeout: x".into();
        let n = notices(&r, &mut last);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].0, Event::Errors);
        assert_eq!(
            n[0].1.errors,
            ["wan writer: 2 of 2 writes not done; first error: timeout: x"]
        );
        assert!(notices(&r, &mut last).is_empty());
    }

    #[test]
    fn wan_busy_uses_the_active_interval() {
        let rt = settings().runtime;
        let mut r = CycleReport::default();
        r.wans.busy = true;
        assert_eq!(wait_secs(&rt, &r), rt.scan_interval_active);
    }
}
