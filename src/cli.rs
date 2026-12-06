//! The `lqosync` command line: parse the words, run one command, print plain text.
use crate::build::Row;
use crate::collect::Kind;
use crate::cycle::{Check, CycleReport, Paths, run, run_cycle, unix_now};
use crate::dpdk::{Dpdk, dpdk_warnings, read_dpdk};
use crate::mikrotik::MikrotikConnector;
use crate::proof::{read_dataplane, read_runtime};
use crate::routeros::Connector;
use crate::settings::{Role, SETTINGS_PATH, STATE_DIR, Settings, load};
use crate::status::Status;
use crate::table::render_table;
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

const SERVICE: &str = "lqosync.service";
const BRIDGE_SERVICE: &str = "libreqos-bridge.service";

#[derive(Debug, PartialEq)]
pub enum Command {
    Run,
    Enable,
    Disable,
    Start,
    Stop,
    Restart,
    Status,
    Check,
    Validate,
    Nodes,
    Devices {
        text: Option<String>,
        kind: Option<Kind>,
        node: Option<String>,
    },
    Journal {
        follow: bool,
        lines: Option<usize>,
        since: Option<String>,
        errors: bool,
    },
}

pub const USAGE: &str = "usage: lqosync <command>

  run                  run the service loop (systemd starts this)
  enable | disable     enable or disable the service, and start or stop it now
  start | stop | restart
  status               service, routers, files, control plane, dataplane and DPDK
  check                one dry cycle: show what would change, write nothing
  validate             log in to each router once
  nodes                list the group nodes in network.json
  devices [TEXT] [--type ppp|dhcp|hotspot] [--node NAME]
                       list the shaped devices
  journal [-f] [-n N] [--since TIME] [--errors]
                       show the service journal (last 100 lines by default)";

pub fn parse(args: &[String]) -> Result<Command, String> {
    let usage = || USAGE.to_string();
    let Some((word, rest)) = args.split_first() else {
        return Err(usage());
    };
    let simple = match word.as_str() {
        "run" => Command::Run,
        "enable" => Command::Enable,
        "disable" => Command::Disable,
        "start" => Command::Start,
        "stop" => Command::Stop,
        "restart" => Command::Restart,
        "status" => Command::Status,
        "check" => Command::Check,
        "validate" => Command::Validate,
        "nodes" => Command::Nodes,
        "devices" => return parse_devices(rest),
        "journal" => return parse_journal(rest),
        other => return Err(format!("unknown command '{other}'\n{}", usage())),
    };
    if rest.is_empty() {
        Ok(simple)
    } else {
        Err(format!("'{word}' takes no arguments\n{}", usage()))
    }
}

fn parse_journal(args: &[String]) -> Result<Command, String> {
    let (mut follow, mut lines, mut since, mut errors) = (false, None, None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-f" | "--follow" => follow = true,
            "--errors" => errors = true,
            "-n" | "--lines" => {
                let v = it.next().ok_or("-n needs a number")?;
                lines = Some(
                    v.parse()
                        .map_err(|_| format!("-n needs a number, not '{v}'"))?,
                );
            }
            "--since" => since = Some(it.next().ok_or("--since needs a time")?.clone()),
            f => return Err(format!("unknown option '{f}'\n{USAGE}")),
        }
    }
    Ok(Command::Journal {
        follow,
        lines,
        since,
        errors,
    })
}

/// The `journalctl` arguments. Without `-n` and `--since`: the last 100 lines.
fn journal_args(
    follow: bool,
    lines: Option<usize>,
    since: Option<&str>,
    errors: bool,
) -> Vec<String> {
    let mut v: Vec<String> = ["-u", SERVICE, "--no-pager", "-o", "short-iso"]
        .map(String::from)
        .to_vec();
    match (lines, since) {
        (Some(n), _) => v.extend(["-n".into(), n.to_string()]),
        (None, None) => v.extend(["-n".into(), "100".into()]),
        (None, Some(_)) => {}
    }
    if let Some(t) = since {
        v.extend(["--since".into(), t.into()]);
    }
    if errors {
        v.extend(["-p".into(), "warning".into()]);
    }
    if follow {
        v.push("-f".into());
    }
    v
}

fn parse_devices(args: &[String]) -> Result<Command, String> {
    let (mut text, mut kind, mut node) = (None, None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--type" | "--node" => {
                let v = it.next().ok_or(format!("{a} needs a value"))?;
                if a == "--node" {
                    node = Some(v.clone());
                } else {
                    kind = Some(match v.as_str() {
                        "ppp" => Kind::Ppp,
                        "dhcp" => Kind::Dhcp,
                        "hotspot" => Kind::Hotspot,
                        _ => return Err(format!("--type must be ppp, dhcp or hotspot, not '{v}'")),
                    });
                }
            }
            f if f.starts_with("--") => return Err(format!("unknown option '{f}'")),
            t if text.is_none() => text = Some(t.to_string()),
            _ => return Err("devices takes one TEXT only".into()),
        }
    }
    Ok(Command::Devices { text, kind, node })
}

/// The kind of a device, from its parent node name.
fn kind_of(node: &str) -> Kind {
    if node.starts_with("DHCP-") {
        Kind::Dhcp
    } else if node.starts_with("HS-") {
        Kind::Hotspot
    } else {
        Kind::Ppp
    }
}

pub fn filter_rows<'a>(
    rows: &'a [Row],
    text: Option<&str>,
    kind: Option<Kind>,
    node: Option<&str>,
) -> Vec<&'a Row> {
    let text = text.map(str::to_lowercase);
    rows.iter()
        .filter(|r| kind.is_none_or(|k| kind_of(&r.parent_node) == k))
        .filter(|r| node.is_none_or(|n| r.parent_node == n))
        .filter(|r| {
            text.as_ref().is_none_or(|t| {
                [&r.circuit_name, &r.device_name, &r.ipv4, &r.mac]
                    .iter()
                    .any(|f| f.to_lowercase().contains(t.as_str()))
            })
        })
        .collect()
}

/// The folder of `network.json` and `ShapedDevices.csv` for the current LibreQoS source.
fn files_dir(p: &Paths) -> PathBuf {
    crate::cycle::classic_dir(p, &crate::lqnet::read_source(&p.lqos_conf))
}

pub fn paths(s: &Settings) -> Paths {
    Paths {
        state: STATE_DIR.into(),
        lqos_dir: (&s.libreqos.directory).into(),
        lqos_state: (&s.libreqos.state_directory).into(),
        socket: (&s.libreqos.analytics_socket).into(),
        lqos_conf: (&s.libreqos.lqos_conf).into(),
    }
}

/// Run one command line. Returns the exit code.
pub async fn dispatch(args: &[String]) -> i32 {
    if args.first().is_some_and(|a| a == "help") {
        println!("{USAGE}");
        return 0;
    }
    let cmd = match parse(args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    match exec(cmd).await {
        Ok(code) => code,
        Err(e) => {
            eprintln!("lqosync: {e:#}");
            1
        }
    }
}

async fn exec(cmd: Command) -> Result<i32> {
    let settings = || load(Path::new(SETTINGS_PATH));
    match cmd {
        Command::Run => {
            let s = settings()?;
            let p = paths(&s);
            run(s, p).await?;
            Ok(0)
        }
        Command::Enable => systemctl(&["enable", "--now", SERVICE]),
        Command::Disable => systemctl(&["disable", "--now", SERVICE]),
        Command::Start => systemctl(&["start", SERVICE]),
        Command::Stop => systemctl(&["stop", SERVICE]),
        Command::Restart => systemctl(&["restart", SERVICE]),
        Command::Status => {
            let s = settings()?;
            print!("{}", status(&s).await);
            Ok(0)
        }
        Command::Check => check(&settings()?).await,
        Command::Validate => validate(&settings()?).await,
        Command::Journal {
            follow,
            lines,
            since,
            errors,
        } => {
            let st = std::process::Command::new("journalctl")
                .args(journal_args(follow, lines, since.as_deref(), errors))
                .status()
                .context("cannot run journalctl")?;
            Ok(st.code().unwrap_or(1))
        }
        Command::Nodes => {
            let s = settings()?;
            let dir = files_dir(&paths(&s));
            let net = read_network(&dir)?;
            let rows = read_rows(&dir)?;
            print!("{}", nodes_table(&net, &rows));
            Ok(0)
        }
        Command::Devices { text, kind, node } => {
            let s = settings()?;
            let rows = read_rows(&files_dir(&paths(&s)))?;
            let shown = filter_rows(&rows, text.as_deref(), kind, node.as_deref());
            let cells: Vec<Vec<String>> = shown
                .iter()
                .map(|r| {
                    [
                        &r.circuit_name,
                        &r.device_name,
                        &r.parent_node,
                        &r.ipv4,
                        &r.mac,
                        &r.down_max,
                        &r.up_max,
                    ]
                    .map(|c| c.to_string())
                    .to_vec()
                })
                .collect();
            let head = [
                "Circuit", "Device", "Parent", "IP", "MAC", "Down Max", "Up Max",
            ];
            print!("{}", render_table(&head, &cells));
            println!("{} of {} devices", shown.len(), rows.len());
            Ok(0)
        }
    }
}

fn systemctl(args: &[&str]) -> Result<i32> {
    let out = std::process::Command::new("systemctl")
        .args(args)
        .output()
        .context("cannot run systemctl")?;
    print!("{}", String::from_utf8_lossy(&out.stdout));
    if !out.status.success() {
        eprint!("{}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(out.status.code().unwrap_or(1))
}

fn read_rows(lqos_dir: &Path) -> Result<Vec<Row>> {
    let path = lqos_dir.join("ShapedDevices.csv");
    let mut rd =
        csv::Reader::from_path(&path).with_context(|| format!("read {}", path.display()))?;
    rd.deserialize()
        .collect::<Result<_, _>>()
        .with_context(|| format!("parse {}", path.display()))
}

fn read_network(lqos_dir: &Path) -> Result<serde_json::Value> {
    let path = lqos_dir.join("network.json");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))
}

pub fn nodes_table(network: &serde_json::Value, rows: &[Row]) -> String {
    // network.json has one level of top-level nodes (spec 8.4), and lqosync owns the file.
    let mut cells: Vec<Vec<String>> = network
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, n)| {
            let num = |k: &str| n[k].as_f64().map_or("?".into(), |v| v.to_string());
            vec![
                name.clone(),
                n["id"].as_str().unwrap_or("?").into(),
                n["type"].as_str().unwrap_or("?").into(),
                num("downloadBandwidthMbps"),
                num("uploadBandwidthMbps"),
                rows.iter()
                    .filter(|r| &r.parent_node == name)
                    .count()
                    .to_string(),
            ]
        })
        .collect();
    cells.sort();
    render_table(&["Node", "ID", "Type", "Down", "Up", "Clients"], &cells)
}

fn role_name(r: Role) -> &'static str {
    match r {
        Role::Distribution => "distribution",
        Role::AccessConcentrator => "access_concentrator",
        Role::Core => "core",
    }
}

fn router_state(r: &crate::cycle::RouterReport) -> String {
    match (r.read, r.online, &r.error) {
        (false, ..) => "not read".into(),
        (_, true, _) => "online".into(),
        (_, false, Some(e)) => format!("offline: {e}"),
        (_, false, None) => "offline".into(),
    }
}

fn router_table(rep: &CycleReport) -> String {
    let cells: Vec<Vec<String>> = rep
        .routers
        .iter()
        .map(|r| {
            vec![
                r.name.clone(),
                role_name(r.role).into(),
                router_state(r),
                r.ppp.to_string(),
                r.dhcp.to_string(),
                r.hotspot.to_string(),
            ]
        })
        .collect();
    render_table(
        &["Router", "Role", "State", "PPP", "DHCP", "Hotspot"],
        &cells,
    )
}

async fn check(s: &Settings) -> Result<i32> {
    let mut sessions = BTreeMap::new();
    let rep = run_cycle(
        s,
        &MikrotikConnector,
        &mut sessions,
        &paths(s),
        unix_now(),
        false,
    )
    .await;
    print!("{}", render_check(&rep));
    Ok(i32::from(rep.error.is_some()))
}

pub fn render_check(rep: &CycleReport) -> String {
    let mut out = router_table(rep);
    out.push_str(&format!(
        "\nchanged: {}\n",
        if rep.changed { "yes" } else { "no" }
    ));
    if let Some(src) = &rep.lqos_source {
        out.push_str(&format!("LibreQoS source: {src}\n"));
    }
    section(&mut out, "Nodes");
    out.push_str(&nodes_table(&rep.network, &rep.rows));
    for (title, names) in [
        ("Added", &rep.summary.added),
        ("Updated", &rep.summary.updated),
        ("Removed", &rep.summary.removed),
    ] {
        out.push_str(&format!("\n{title} ({})\n", names.len()));
        for (i, n) in names.iter().enumerate() {
            match rep.updated_columns.get(i).filter(|_| title == "Updated") {
                Some(cols) => out.push_str(&format!("  {n}: {cols}\n")),
                None => out.push_str(&format!("  {n}\n")),
            }
        }
    }
    if rep.wans.writer != "not configured" {
        out.push_str(&format!(
            "\nWAN list changes ({})\n",
            rep.wans.changes.len()
        ));
        for c in &rep.wans.changes {
            out.push_str(&format!("  {c}\n"));
        }
        out.push_str(&format!("balance moves: {}\n", rep.wans.moves));
        out.push_str(&format!("writer: {}\n", rep.wans.writer));
    }
    if !rep.warnings.is_empty() {
        out.push_str("\nWarnings\n");
        for w in &rep.warnings {
            out.push_str(&format!("  {w}\n"));
        }
    }
    if let Some(e) = &rep.error {
        out.push_str(&format!("\nError: {e}\n"));
    }
    out
}

/// Log in and read `/system/identity`: a user without read rights fails here. Time limit: 10 s.
async fn check_login<C: Connector>(c: &C, r: &crate::settings::Router) -> String {
    use crate::routeros::RouterSession;
    let job = async { c.connect(r).await?.print("/system/identity", "name").await };
    match tokio::time::timeout(Duration::from_secs(10), job).await {
        Ok(Ok(_)) => "ok".into(),
        Ok(Err(e)) => e.to_string(),
        Err(_) => "timeout: no answer in 10 s".into(),
    }
}

async fn validate(s: &Settings) -> Result<i32> {
    let mut failed = false;
    let mut any = false;
    for r in s.router.iter().filter(|r| {
        let src = r.sources();
        src.pppoe || src.dhcp || src.hotspot || r.role == Role::Core
    }) {
        let result = check_login(&MikrotikConnector, r).await;
        any = true;
        failed |= result != "ok";
        println!("{}: {result}", r.name);
    }
    if !any {
        println!("no routers to check");
        return Ok(1);
    }
    Ok(i32::from(failed))
}

pub struct ServiceInfo {
    pub name: String,
    pub active: String,
    pub since: String,
    pub restarts: String,
}

/// The live parts of the status: what the command reads now.
pub struct Live {
    pub services: Vec<ServiceInfo>,
    pub dpdk: Dpdk,
    pub dataplane: String,
    pub runtime: String,
    pub nodes: Option<usize>,
    pub devices: Option<usize>,
    pub csv_mtime: Option<u64>,
}

async fn service_info(name: &str) -> ServiceInfo {
    let unit = name.to_string();
    let job = tokio::task::spawn_blocking(move || {
        std::process::Command::new("systemctl")
            .args([
                "show",
                "-p",
                "ActiveState,ActiveEnterTimestamp,NRestarts",
                &unit,
            ])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    });
    // A hung systemctl is left behind; main exits right after the command.
    let out = tokio::time::timeout(Duration::from_secs(5), job)
        .await
        .map_or_else(|_| String::new(), Result::unwrap_or_default); // "?" on timeout
    let get = |k: &str| {
        out.lines()
            .find_map(|l| l.strip_prefix(k)?.strip_prefix('='))
            .filter(|v| !v.is_empty())
            .unwrap_or("?")
            .to_string()
    };
    ServiceInfo {
        name: name.into(),
        active: get("ActiveState"),
        since: get("ActiveEnterTimestamp"),
        restarts: get("NRestarts"),
    }
}

async fn status(s: &Settings) -> String {
    let p = paths(s);
    let bridge_env = Path::new(&s.libreqos.bridge_env);
    let env_d = bridge_env
        .parent()
        .unwrap_or(Path::new("/"))
        .join("bridge.env.d");
    let dataplane = match read_dataplane(&p.socket).await {
        Ok(Some(d)) => format!(
            "generation {}, {} circuits, capacity {}",
            short(&d.generation),
            d.circuits.len(),
            d.capacity.map_or("unknown".into(), |c| c.to_string())
        ),
        Ok(None) => "no report yet".into(),
        Err(e) => format!("{e:#}"),
    };
    let runtime = match read_runtime(&p.lqos_state) {
        Some(rt) => format!(
            "ready {}, shaping generation {}",
            if rt.ready { "yes" } else { "no" },
            short(&rt.shaping_generation)
        ),
        None => "no topology_runtime_status.json".into(),
    };
    let dir = files_dir(&p);
    let csv = dir.join("ShapedDevices.csv");
    let live = Live {
        services: vec![
            service_info(SERVICE).await,
            service_info(BRIDGE_SERVICE).await,
        ],
        dpdk: read_dpdk(
            bridge_env,
            &env_d,
            Path::new("/proc/meminfo"),
            Path::new("/sys/bus/pci/devices"),
        ),
        dataplane,
        runtime,
        nodes: read_network(&dir)
            .ok()
            .and_then(|n| n.as_object().map(|o| o.len())),
        devices: read_rows(&dir).ok().map(|r| r.len()),
        csv_mtime: std::fs::metadata(csv)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs()),
    };
    let st = load_status(&p.state);
    render_status(
        st.as_ref().map_err(String::as_str),
        &live,
        unix_now(),
        s.runtime.scan_interval_idle,
    )
}

/// The last status, or the text to show in its place.
fn load_status(state: &Path) -> Result<Status, String> {
    Status::load(state).map_err(|e| {
        if state.join("status.json").exists() {
            format!("{e:#}")
        } else {
            "the service has not run a cycle yet (no status.json)".into()
        }
    })
}

/// The first 12 characters of a generation.
fn short(generation: &str) -> &str {
    generation.get(..12).unwrap_or(generation)
}

/// `12 s ago` or `in 8 s`.
fn rel(now: u64, t: u64) -> String {
    if t <= now {
        format!("{} s ago", now - t)
    } else {
        format!("in {} s", t - now)
    }
}

fn check_text(c: &Check, now: u64) -> String {
    match c {
        Check::Ok => "ok".into(),
        Check::Waiting { since } => format!("waiting since {}", rel(now, *since)),
        Check::Failed(e) => format!("failed: {e}"),
        Check::NotNeeded => "not needed".into(),
    }
}

fn section(out: &mut String, title: &str) {
    out.push_str(&format!("\n{title}\n"));
}

/// `st`: the last status, or the text to show in its place.
pub fn render_status(
    st: Result<&Status, &str>,
    live: &Live,
    now: u64,
    idle_interval: u64,
) -> String {
    let mut warnings: Vec<String> = dpdk_warnings(&live.dpdk)
        .iter()
        .map(|w| w.to_uppercase())
        .collect();
    if let Ok(st) = st {
        if now > st.next_cycle + 2 * idle_interval {
            warnings.push(
                format!(
                    "status is stale: the next cycle was due {}",
                    rel(now, st.next_cycle)
                )
                .to_uppercase(),
            );
        }
        // The cycle warnings keep their case: they hold names.
        let w = &st.report.warnings;
        warnings.extend(w.iter().take(10).cloned());
        if w.len() > 10 {
            warnings.push(format!("… and {} more", w.len() - 10));
        }
        let w = &st.report.wans.warnings;
        warnings.extend(w.iter().take(10).cloned());
        if w.len() > 10 {
            warnings.push(format!("… and {} more", w.len() - 10));
        }
    }
    let mut out = String::new();
    if !warnings.is_empty() {
        out.push_str("WARNINGS\n");
        for w in &warnings {
            out.push_str(&format!("  {w}\n"));
        }
        out.push('\n');
    }
    out.push_str("Service\n");
    for sv in &live.services {
        out.push_str(&format!(
            "  {}: {} since {}, restarts {}\n",
            sv.name, sv.active, sv.since, sv.restarts
        ));
    }
    let st = match st {
        Ok(st) => st,
        Err(text) => {
            out.push_str(&format!("  {text}\n"));
            live_tail(&mut out, live, now);
            dataplane_section(&mut out, None, live, now);
            return out;
        }
    };
    out.push_str(&format!(
        "  pid {}, started {}, last cycle {}, next cycle {}\n",
        st.pid,
        rel(now, st.started),
        rel(now, st.last_cycle),
        rel(now, st.next_cycle)
    ));
    section(&mut out, "Routers");
    out.push_str(&router_table(&st.report));
    wans_section(&mut out, &st.report.wans);
    live_tail(&mut out, live, now);
    section(&mut out, "Exclusions");
    if st.report.excluded.is_empty() {
        out.push_str("  none\n");
    }
    for (k, n) in &st.report.excluded {
        out.push_str(&format!("  {k}: {n}\n"));
    }
    section(&mut out, "Control plane");
    if let Some(src) = &st.report.lqos_source {
        out.push_str(&format!("  LibreQoS source: {src}\n"));
    }
    out.push_str(&format!(
        "  {}\n",
        check_text(&st.report.control_plane, now)
    ));
    dataplane_section(&mut out, Some(&st.report.dataplane), live, now);
    section(&mut out, "Last error");
    out.push_str(&format!(
        "  {}\n",
        st.report.error.as_deref().unwrap_or("none")
    ));
    out
}

fn wans_section(out: &mut String, w: &crate::wanstep::WanReport) {
    if w.writer == "not configured" {
        out.push_str("\nWANs: not configured\n");
        return;
    }
    section(out, "WANs");
    let rows: Vec<Vec<String>> = w
        .lines
        .iter()
        .map(|l| {
            vec![
                l.name.clone(),
                l.state.clone(),
                format!("{}", l.capacity),
                format!("{:.1}", l.target_pct),
                format!("{:.1}", l.actual_pct),
                l.clients.to_string(),
            ]
        })
        .collect();
    out.push_str(&render_table(
        &[
            "WAN", "State", "Capacity", "Target %", "Actual %", "Clients",
        ],
        &rows,
    ));
    out.push_str(&format!("balance moves: {}\n", w.moves));
    out.push_str(&format!("writer: {}\n", w.writer));
    for e in &w.events {
        out.push_str(&format!("  {e}\n"));
    }
}

fn dataplane_section(out: &mut String, cycle: Option<&Check>, live: &Live, now: u64) {
    section(out, "Dataplane");
    if let Some(c) = cycle {
        out.push_str(&format!("  cycle check: {}\n", check_text(c, now)));
    }
    out.push_str(&format!("  runtime: {}\n", live.runtime));
    out.push_str(&format!("  bridge: {}\n", live.dataplane));
    dpdk_text(out, &live.dpdk);
}

fn live_tail(out: &mut String, live: &Live, now: u64) {
    section(out, "Files");
    let n = |v: Option<usize>| v.map_or("unreadable".into(), |v| v.to_string());
    out.push_str(&format!(
        "  nodes {}, devices {}, ShapedDevices.csv changed {}\n",
        n(live.nodes),
        n(live.devices),
        live.csv_mtime.map_or("never".into(), |t| rel(now, t))
    ));
}

fn dpdk_text(out: &mut String, d: &Dpdk) {
    out.push_str(&format!(
        "  DPDK: engine {}, queue mode {}, hugepages {} free of {} ({} kB each)\n",
        d.engine, d.queue_mode, d.huge_free, d.huge_total, d.huge_size_kb
    ));
    for (role, bdf, driver) in &d.nics {
        let driver = if driver.is_empty() {
            "no driver"
        } else {
            driver
        };
        out.push_str(&format!("  {role} {bdf}: {driver}\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cycle::RouterReport;
    fn a(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    fn row(circuit: &str, device: &str, node: &str, ip: &str, mac: &str) -> Row {
        Row {
            circuit_id: "1".into(),
            circuit_name: circuit.into(),
            device_id: "1".into(),
            device_name: device.into(),
            parent_node: node.into(),
            parent_node_id: String::new(),
            anchor_node_id: String::new(),
            mac: mac.into(),
            ipv4: ip.into(),
            ipv6: String::new(),
            down_min: "1".into(),
            up_min: "1".into(),
            down_max: "2".into(),
            up_max: "2".into(),
            comment: String::new(),
            kind: None,
        }
    }
    #[test]
    fn parse_devices_filters() {
        assert_eq!(
            parse(&a(&["devices", "juan", "--type", "dhcp"])),
            Ok(Command::Devices {
                text: Some("juan".into()),
                kind: Some(Kind::Dhcp),
                node: None
            })
        );
    }
    #[test]
    fn parse_journal_options() {
        assert_eq!(
            parse(&a(&["journal"])),
            Ok(Command::Journal {
                follow: false,
                lines: None,
                since: None,
                errors: false
            })
        );
        assert_eq!(
            parse(&a(&[
                "journal",
                "-f",
                "-n",
                "500",
                "--since",
                "1 hour ago",
                "--errors"
            ])),
            Ok(Command::Journal {
                follow: true,
                lines: Some(500),
                since: Some("1 hour ago".into()),
                errors: true
            })
        );
        assert!(parse(&a(&["journal", "-n", "x"])).is_err());
        assert!(parse(&a(&["journal", "-n"])).is_err());
        assert!(parse(&a(&["journal", "--bogus"])).is_err());
    }

    #[test]
    fn journal_args_for_journalctl() {
        let base = ["-u", "lqosync.service", "--no-pager", "-o", "short-iso"];
        assert_eq!(
            journal_args(false, None, None, false),
            [&base[..], &["-n", "100"]].concat()
        );
        assert_eq!(
            journal_args(true, Some(20), None, true),
            [&base[..], &["-n", "20", "-p", "warning", "-f"]].concat()
        );
        // With --since and no -n: all lines since that time.
        assert_eq!(
            journal_args(false, None, Some("today"), false),
            [&base[..], &["--since", "today"]].concat()
        );
    }

    #[test]
    fn unknown_command_shows_usage() {
        assert!(parse(&a(&["frobnicate"])).unwrap_err().contains("usage"));
    }
    #[test]
    fn filter_by_kind_and_text() {
        let rows = vec![
            row("Juan Pérez", "d1", "DHCP-A", "10.0.0.1", "AA:BB"),
            row("Juan", "d2", "PPP-1", "10.0.0.2", "CC:DD"),
            row("Ana", "d3", "HS-X", "10.0.0.3", "EE:FF"),
        ];
        assert_eq!(
            filter_rows(&rows, Some("JUAN"), Some(Kind::Dhcp), None).len(),
            1
        );
        assert_eq!(
            filter_rows(&rows, Some("cc:dd"), None, None)[0].device_name,
            "d2"
        );
        assert_eq!(filter_rows(&rows, None, Some(Kind::Hotspot), None).len(), 1);
        assert_eq!(filter_rows(&rows, None, None, Some("PPP-1")).len(), 1);
        assert_eq!(filter_rows(&rows, Some("10.0.0.3"), None, None).len(), 1);
    }

    #[test]
    fn parse_all_commands_and_errors() {
        for (w, c) in [
            ("run", Command::Run),
            ("enable", Command::Enable),
            ("disable", Command::Disable),
            ("start", Command::Start),
            ("stop", Command::Stop),
            ("restart", Command::Restart),
            ("status", Command::Status),
            ("check", Command::Check),
            ("validate", Command::Validate),
            ("nodes", Command::Nodes),
        ] {
            assert_eq!(parse(&a(&[w])), Ok(c));
        }
        assert!(parse(&a(&[])).unwrap_err().contains("usage"));
        assert!(parse(&a(&["status", "x"])).is_err());
        assert!(parse(&a(&["devices", "--type", "bad"])).is_err());
        assert!(parse(&a(&["devices", "--type"])).is_err());
        assert!(parse(&a(&["devices", "a", "b"])).is_err());
        assert!(parse(&a(&["devices", "--nope"])).is_err());
        assert_eq!(
            parse(&a(&["devices", "--node", "HS-X"])),
            Ok(Command::Devices {
                text: None,
                kind: None,
                node: Some("HS-X".into())
            })
        );
    }

    fn report() -> CycleReport {
        let mut r = CycleReport::default();
        r.routers.push(RouterReport {
            name: "R1".into(),
            role: Role::Distribution,
            read: true,
            online: true,
            ppp: 3,
            dhcp: 2,
            hotspot: 1,
            error: None,
        });
        r.routers.push(RouterReport {
            name: "C1".into(),
            role: Role::Core,
            read: false,
            online: false,
            ppp: 0,
            dhcp: 0,
            hotspot: 0,
            error: None,
        });
        r.nodes = 4;
        r.devices = 6;
        r.warnings = vec!["w1".into()];
        r.excluded.insert("names".into(), 2);
        r.control_plane = Check::Ok;
        r.dataplane = Check::Waiting { since: 90 };
        r.error = Some("boom".into());
        r
    }

    #[test]
    fn status_renders_sections_in_order() {
        let st = Status {
            pid: 7,
            started: 0,
            last_cycle: 88,
            next_cycle: 108,
            report: report(),
        };
        let live = Live {
            services: vec![ServiceInfo {
                name: "lqosync.service".into(),
                active: "active".into(),
                since: "Fri 2026-12-05 09:00:00 UTC".into(),
                restarts: "0".into(),
            }],
            dpdk: Dpdk {
                engine: "af_packet".into(),
                queue_mode: "single".into(),
                huge_total: 8,
                huge_free: 0,
                huge_size_kb: 2048,
                nics: vec![],
            },
            dataplane: "no report yet".into(),
            runtime: "ready yes, shaping generation 0123456789ab".into(),
            nodes: Some(4),
            devices: Some(6),
            csv_mtime: Some(80),
        };
        let out = render_status(Ok(&st), &live, 100, 120);
        let at = |s: &str| out.find(s).unwrap_or_else(|| panic!("missing {s}\n{out}"));
        assert!(at("WARNINGS") < at("Service"));
        assert!(at("Service") < at("Routers"));
        assert!(at("Routers") < at("Files"));
        assert!(at("Files") < at("Exclusions"));
        assert!(at("Exclusions") < at("Control plane"));
        assert!(at("Control plane") < at("Dataplane"));
        assert!(at("Dataplane") < at("Last error"));
        assert!(out.contains("12 s ago"));
        assert!(out.contains("in 8 s"));
        assert!(out.contains("not read"));
        assert!(out.contains("boom"));
        assert!(!out.contains("STALE"));
        let stale = render_status(Ok(&st), &live, 108 + 241, 120);
        assert!(stale.contains("STATUS IS STALE"));
        // The warning texts show as written, 10 at most.
        assert!(out.contains("\n  w1\n"), "{out}");
        let mut many = st.clone();
        many.report.warnings = (1..=12).map(|i| format!("w{i}")).collect();
        let out = render_status(Ok(&many), &live, 100, 120);
        assert!(out.contains("  w10\n  … and 2 more\n"), "{out}");
        assert!(!out.contains("w11"));
        let dir = tempfile::tempdir().unwrap();
        let first = render_status(
            load_status(dir.path()).as_ref().map_err(String::as_str),
            &live,
            100,
            120,
        );
        assert!(first.contains("has not run a cycle yet"));
        assert!(first.contains("DPDK"));
        assert!(first.contains("bridge: no report yet"));
        assert!(first.contains("runtime: ready yes, shaping generation 0123456789ab"));
        std::fs::write(dir.path().join("status.json"), "{broken").unwrap();
        let bad = load_status(dir.path()).unwrap_err();
        assert!(
            bad.contains("status.json") && !bad.contains("has not run"),
            "{bad}"
        );
        assert!(render_status(Err(&bad), &live, 100, 120).contains(&bad));
    }

    fn live0() -> Live {
        Live {
            services: vec![],
            dpdk: Dpdk {
                engine: "af_packet".into(),
                queue_mode: "single".into(),
                huge_total: 0,
                huge_free: 0,
                huge_size_kb: 2048,
                nics: vec![],
            },
            dataplane: String::new(),
            runtime: String::new(),
            nodes: None,
            devices: None,
            csv_mtime: None,
        }
    }

    fn st_with(r: CycleReport) -> Status {
        Status {
            pid: 1,
            started: 0,
            last_cycle: 88,
            next_cycle: 108,
            report: r,
        }
    }

    #[test]
    fn status_shows_wans_section() {
        let mut r = report();
        r.wans.writer = "written 2".into();
        r.wans.lines = vec![crate::wan::WanLine {
            name: "WAN1".into(),
            state: "up".into(),
            capacity: 320.0,
            target_pct: 50.0,
            actual_pct: 48.5,
            clients: 7,
        }];
        r.wans.events = vec!["WAN2 down".into()];
        r.wans.moves = 3;
        r.wans.warnings = vec!["wan warn".into()];
        let out = render_status(Ok(&st_with(r)), &live0(), 100, 120);
        let at = |s: &str| out.find(s).unwrap_or_else(|| panic!("missing {s}\n{out}"));
        assert!(at("Routers") < at("WANs"), "{out}");
        assert!(at("WANs") < at("Files"), "{out}");
        assert!(at("wan warn") < at("Service"), "{out}");
        assert!(
            out.contains("WAN   State  Capacity  Target %  Actual %  Clients\n"),
            "{out}"
        );
        assert!(
            out.contains("WAN1  up     320       50.0      48.5      7\n"),
            "{out}"
        );
        assert!(
            out.contains("balance moves: 3\nwriter: written 2\n  WAN2 down\n"),
            "{out}"
        );
    }

    #[test]
    fn files_dir_follows_the_libreqos_source() {
        let d = tempfile::tempdir().unwrap();
        let p = Paths {
            state: d.path().join("state"),
            lqos_dir: d.path().join("lq"),
            lqos_state: d.path().join("lqstate"),
            socket: d.path().join("sock"),
            lqos_conf: d.path().join("lqos.conf"),
        };
        std::fs::write(&p.lqos_conf, "[topology]\nsource = \"libreqos_network\"\n").unwrap();
        assert_eq!(files_dir(&p), d.path().join("state/classic"));
        std::fs::write(&p.lqos_conf, "[topology]\nsource = \"shaped_devices\"\n").unwrap();
        assert_eq!(files_dir(&p), d.path().join("lq"));
    }

    #[test]
    fn status_shows_libreqos_source() {
        let mut r = report();
        r.lqos_source = Some(crate::lqnet::Source::Network);
        let out = render_status(Ok(&st_with(r)), &live0(), 100, 120);
        assert!(
            out.contains("Control plane\n  LibreQoS source: libreqos_network\n"),
            "{out}"
        );
    }

    #[test]
    fn check_shows_libreqos_source() {
        let r = CycleReport {
            lqos_source: Some(crate::lqnet::Source::Classic),
            ..Default::default()
        };
        assert!(render_check(&r).contains("\nLibreQoS source: shaped_devices\n"));
    }

    #[test]
    fn status_wans_not_configured() {
        let mut r = report();
        r.wans.writer = "not configured".into();
        let out = render_status(Ok(&st_with(r)), &live0(), 100, 120);
        assert!(out.contains("WANs: not configured\n"), "{out}");
        assert!(!out.contains("Target %"), "{out}");
    }

    #[test]
    fn check_shows_wan_changes() {
        let mut r = report();
        r.wans.writer = "planned (check)".into();
        r.wans.changes = vec!["add 10.0.0.5 via-WAN1".into()];
        let out = render_check(&r);
        assert!(
            out.contains(
                "WAN list changes (1)\n  add 10.0.0.5 via-WAN1\nbalance moves: 0\nwriter: planned (check)\n"
            ),
            "{out}"
        );
        r.wans.writer = "not configured".into();
        assert!(!render_check(&r).contains("WAN list"));
    }

    #[test]
    fn check_shows_changed_nodes_and_changed_columns() {
        let mut r = report();
        r.error = None;
        r.changed = true;
        r.network = serde_json::json!({
            "A": {"id": "lq3-1", "type": "site", "downloadBandwidthMbps": 10.0, "uploadBandwidthMbps": 5.0, "children": {}},
        });
        r.rows = vec![row("c", "d", "A", "1.1.1.1", "m")];
        r.summary.updated = vec!["pc1".into()];
        r.updated_columns = vec!["Download Max Mbps 25 -> 35, Comment".into()];
        let out = render_check(&r);
        assert!(out.contains("changed: yes"), "{out}");
        assert!(out.contains(&nodes_table(&r.network, &r.rows)), "{out}");
        assert!(
            out.contains("Node  ID     Type  Down  Up  Clients\nA     lq3-1  site  10    5   1\n"),
            "{out}"
        );
        assert!(
            out.contains("  pc1: Download Max Mbps 25 -> 35, Comment\n"),
            "{out}"
        );
        r.changed = false;
        assert!(render_check(&r).contains("changed: no"));
    }

    struct Fake(Result<(), crate::routeros::ReadError>);
    struct FakeSession(Result<(), crate::routeros::ReadError>);
    impl crate::routeros::RouterSession for FakeSession {
        async fn print(
            &mut self,
            path: &str,
            _p: &str,
        ) -> Result<Vec<crate::routeros::RosRow>, crate::routeros::ReadError> {
            assert_eq!(path, "/system/identity");
            self.0.clone().map(|_| vec![])
        }
        async fn command(
            &mut self,
            _path: &str,
            _attrs: &[(&str, &str)],
        ) -> Result<Vec<crate::routeros::RosRow>, crate::routeros::ReadError> {
            Ok(vec![])
        }
    }
    impl Connector for Fake {
        type Session = FakeSession;
        async fn connect(
            &self,
            _r: &crate::settings::Router,
        ) -> Result<FakeSession, crate::routeros::ReadError> {
            Ok(FakeSession(self.0.clone()))
        }
    }

    #[tokio::test]
    async fn validate_needs_a_read_after_the_login() {
        let s: Settings = toml::from_str(include_str!("../settings.example.toml")).unwrap();
        assert_eq!(check_login(&Fake(Ok(())), &s.router[0]).await, "ok");
        let denied = crate::routeros::ReadError::Trap("not enough permissions".into());
        assert_eq!(
            check_login(&Fake(Err(denied)), &s.router[0]).await,
            "router error: not enough permissions"
        );
    }

    #[test]
    fn nodes_table_counts_clients() {
        let net = serde_json::json!({
            "B": {"type": "site", "downloadBandwidthMbps": 620.0, "uploadBandwidthMbps": 9.675, "children": {}},
            "A": {"type": "site", "downloadBandwidthMbps": 10.0, "uploadBandwidthMbps": 5.0, "children": {}},
        });
        let rows = vec![
            row("c", "d", "A", "1.1.1.1", "m"),
            row("c2", "d2", "A", "1.1.1.2", "m2"),
        ];
        let t = nodes_table(&net, &rows);
        assert_eq!(
            t,
            "Node  ID  Type  Down  Up     Clients\nA     ?   site  10    5      2\nB     ?   site  620   9.675  0\n"
        );
    }
}
