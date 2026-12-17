//! `lqosync-web`: the read-only Live page of lqosync. It writes nothing and needs no root.
mod access;
mod source;
mod web;

use anyhow::{Context, Result};
use live::day::{Entry, build};
use live::{DAY, Snap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{mpsc, watch};

/// The address that Traefik uses for `lqosync.fsehub.qzz.io`.
const LISTEN: &str = "172.18.0.1:9581";
const STATUS: &str = "/var/lib/lqosync/status.json";

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Seconds east of UTC on this box.
fn zone(t: u64) -> i64 {
    let t = t as libc::time_t;
    // SAFETY: `localtime_r` writes only to `tm`, and zero is a valid `tm`.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm.tm_gmtoff
    }
}

/// Get the signing keys of Cloudflare Access now, and again each 5 minutes.
/// Cloudflare changes the keys each 6 weeks.
async fn refresh_keys(access: access::Access, team: String) {
    let url = format!("https://{team}/cdn-cgi/access/certs");
    loop {
        let wait = match fetch_keys(&url).await {
            Ok(set) if access.set_keys(&set) > 0 => 300,
            Ok(_) => {
                eprintln!("lqosync-web: {url}: no usable key");
                30
            }
            Err(e) => {
                eprintln!("lqosync-web: {url}: {e:#}");
                30
            }
        };
        tokio::time::sleep(Duration::from_secs(wait)).await;
    }
}

async fn fetch_keys(url: &str) -> Result<jsonwebtoken::jwk::JwkSet> {
    // `-4`: the service has no IPv6 sockets.
    let out = tokio::process::Command::new("curl")
        .args(["-4fsS", "--max-time", "10", url])
        .kill_on_drop(true)
        .output()
        .await
        .context("start curl")?;
    anyhow::ensure!(
        out.status.success(),
        "curl: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(serde_json::from_slice(&out.stdout)?)
}

fn env(name: &str) -> Result<String> {
    std::env::var(name)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .with_context(|| format!("{name} is not set (see docs/wiki/Live-Page.md)"))
}

/// `None`: journalctl started again and sends the last day again.
type News = Option<Entry>;

/// Follow the journal. journalctl ends when the journal fails, so this starts it again.
async fn follow(tx: mpsc::Sender<News>) {
    loop {
        if let Err(e) = follow_once(&tx).await {
            eprintln!("lqosync-web: journal: {e:#}");
        }
        if tx.is_closed() {
            return;
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

async fn follow_once(tx: &mpsc::Sender<News>) -> Result<()> {
    let mut child = tokio::process::Command::new("journalctl")
        .args(["-u", "lqosync.service", "-o", "json", "-f", "--no-pager"])
        // systemd 255: `-f` without `--merge` reads only the current boot, also with `--boot=all`.
        .args(["--since", "-24h", "-n", "all", "--merge"])
        .arg("--output-fields=MESSAGE,_BOOT_ID,SYSLOG_IDENTIFIER")
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("start journalctl")?;
    let out = child.stdout.take().context("journalctl has no output")?;
    let mut lines = BufReader::new(out).lines();
    tx.send(None).await?;
    while let Some(l) = lines.next_line().await? {
        if let Some(e) = source::entry(&l) {
            tx.send(Some(e)).await?;
        }
    }
    anyhow::bail!("journalctl ended: {}", child.wait().await?)
}

/// Make a new state when the journal or the status file changes.
async fn watch_sources(path: PathBuf, out: watch::Sender<Arc<str>>) {
    let (tx, mut rx) = mpsc::channel(1024);
    tokio::spawn(follow(tx));
    let mut entries: Vec<Entry> = Vec::new();
    let (mut seen, mut dirty) = (None, true);
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tick.tick().await;
        while let Ok(n) = rx.try_recv() {
            match n {
                Some(e) => entries.push(e),
                None => entries.clear(),
            }
            dirty = true;
        }
        let time = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if time == seen && !dirty {
            continue;
        }
        (seen, dirty) = (time, false);
        let now = now();
        let keep = entries.partition_point(|e| e.t + DAY < now);
        entries.drain(..keep);
        let status = match std::fs::read(&path).map_err(anyhow::Error::from) {
            Ok(b) => source::status(&b).map_err(anyhow::Error::from),
            Err(e) => Err(e),
        }
        .inspect_err(|e| eprintln!("lqosync-web: {}: {e:#}", path.display()))
        .ok();
        let wans: Vec<String> = status
            .iter()
            .flat_map(|s| s.wans.iter().map(|w| w.name.clone()))
            .collect();
        let tz = zone(now);
        let day = build(&entries, &wans, now, tz);
        let snap = Snap {
            now,
            tz,
            status,
            day,
        };
        match serde_json::to_string(&snap) {
            Ok(j) => drop(out.send_replace(j.into())),
            Err(e) => eprintln!("lqosync-web: {e}"),
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let listen = args.next().unwrap_or_else(|| LISTEN.into());
    let status = args.next().unwrap_or_else(|| STATUS.into());
    // No Access settings: the program does not start, so the page is never open.
    let team = access::team(&env("LQOSYNC_WEB_ACCESS_TEAM")?).to_string();
    let access = access::Access::new(&team, &env("LQOSYNC_WEB_ACCESS_AUD")?);
    tokio::spawn(refresh_keys(access.clone(), team));
    let (tx, rx) = watch::channel(Arc::from(""));
    tokio::spawn(watch_sources(status.into(), tx));
    let socket = tokio::net::TcpListener::bind(&listen)
        .await
        .with_context(|| format!("listen on {listen}"))?;
    println!("lqosync-web: listening on {listen}");
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    // The streams do not end by themselves, so a stop does not wait for them.
    tokio::select! {
        r = axum::serve(socket, web::app(rx, access)) => r?,
        _ = term.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    Ok(())
}
