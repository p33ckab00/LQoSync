//! Probes each WAN node through its router and keeps its health for placement.
//! A probe reads `/interface/print` and runs `/ping`. It changes no router configuration.
use crate::config::Config;
use crate::routeros::{Connector, RouterProbe, RouterSession};
use crate::topology_manager::wan_health::{Sample, WanHealth, WanSnapshot, WanState};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// One WAN node and the router interface that carries it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WanProbe {
    pub node_id: String,
    /// The configured router name.
    pub router: String,
    pub interface: String,
}

/// The WAN nodes of a registry and its automatic-failback switch.
pub fn probes_of(doc: &crate::topology_manager::model::RegistryDocument) -> (Vec<WanProbe>, bool) {
    use crate::topology_manager::catalog::SourceOrigin;
    let Some(c) = doc.catalog.as_ref() else {
        return (Vec::new(), true);
    };
    let wans = c
        .nodes
        .iter()
        .filter_map(|n| {
            let source = c
                .sources
                .iter()
                .find(|s| Some(&s.id) == n.source_id.as_ref())?;
            let SourceOrigin::Wan {
                router_id,
                endpoint_ref,
            } = &source.origin
            else {
                return None;
            };
            let router = c.routers.iter().find(|r| &r.id == router_id)?;
            Some(WanProbe {
                node_id: n.id.clone(),
                router: router.name.clone(),
                interface: endpoint_ref.clone(),
            })
        })
        .collect();
    (wans, c.auto_failback)
}

/// The display values of one WAN for the topology view.
#[derive(Debug, Clone, PartialEq)]
pub struct WanView {
    pub state: WanState,
    pub quality_percent: Option<u64>,
    /// The last probe error, for the operator (for example a missing `test` policy).
    pub error: Option<String>,
    /// Unix seconds when the WAN became not available.
    pub down_since: Option<u64>,
}

/// The saved state of the WANs that are not available, so that a restart does not use them.
pub const STATE_FILE: &str = "wan-state.json";

struct Shared {
    cfg: Config,
    auto_failback: bool,
    wans: Vec<WanProbe>,
    health: HashMap<String, WanHealth>,
    errors: HashMap<String, String>,
    /// The operator range lists of the routers (not `via-`), as address ranges and WAN nodes.
    legacy: Vec<(u32, u32, String)>,
    legacy_at: Option<u64>,
    /// The last interface byte counters of each WAN node: time, rx, tx, interface.
    counters: HashMap<String, (u64, u64, u64, String)>,
    rates: std::collections::BTreeMap<String, WanRate>,
    rates_warned: bool,
    /// Saved states for WANs that `set_wans` has not added yet.
    restored: HashMap<String, crate::topology_manager::wan_health::SavedWan>,
}

/// The WAN interface rates for the web gateway, written after each probe.
pub const RATES_CACHE: &str = "wan-rates.json";

#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct WanRates {
    pub version: u32,
    /// `wan_monitor.interval_secs`: a rate older than three intervals is stale.
    pub interval: u64,
    /// WAN node ID to its last good rate.
    pub wans: std::collections::BTreeMap<String, WanRate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WanRate {
    pub down_bps: u64,
    pub up_bps: u64,
    /// Unix seconds of the second read.
    pub at: u64,
}

/// The rate between two counter reads `(time, rx, tx, interface)`. `rx` is download. No rate
/// when the time did not advance, a counter went down (a reboot or a reset), or the
/// interface changed.
fn rate(prev: (u64, u64, u64, &str), next: (u64, u64, u64, &str)) -> Option<(u64, u64)> {
    let secs = next.0.checked_sub(prev.0).filter(|s| *s > 0)?;
    if prev.3 != next.3 {
        return None;
    }
    let rx = next.1.checked_sub(prev.1)?;
    let tx = next.2.checked_sub(prev.2)?;
    Some((rx.saturating_mul(8) / secs, tx.saturating_mul(8) / secs))
}

/// The WAN node of each operator address-list: an enabled `prerouting` `mark-routing` rule gives
/// list → routing mark; the enabled default route of that table with the lowest distance gives
/// the interface; the WAN probe with that interface gives the node. `via-` lists are skipped.
pub fn discover_lists(
    mangle: &[crate::model::RosRow],
    routes: &[crate::model::RosRow],
    wans: &[WanProbe],
) -> HashMap<String, String> {
    let get = |r: &crate::model::RosRow, k: &str| r.get(k).cloned().unwrap_or_default();
    let on = |r: &crate::model::RosRow| get(r, "disabled") != "true";
    let mut out = HashMap::new();
    for rule in mangle.iter().filter(|r| on(r)) {
        let list = get(rule, "src-address-list");
        if get(rule, "chain") != "prerouting"
            || get(rule, "action") != "mark-routing"
            || list.is_empty()
            || list.starts_with('!')
            || list.starts_with("via-")
        {
            continue;
        }
        let table = get(rule, "new-routing-mark");
        let route = routes
            .iter()
            .filter(|r| {
                on(r) && get(r, "routing-table") == table && get(r, "dst-address") == "0.0.0.0/0"
            })
            .min_by_key(|r| get(r, "distance").parse::<u32>().unwrap_or(u32::MAX));
        let Some(route) = route else { continue };
        let gateway = get(route, "gateway");
        if let Some(wan) = wans.iter().find(|w| w.interface == gateway) {
            out.entry(list).or_insert_with(|| wan.node_id.clone());
        }
    }
    out
}

/// An address-list address: one address, `a.b.c.d/n`, or `first-last`, as inclusive `u32` bounds.
pub fn parse_range(text: &str) -> Option<(u32, u32)> {
    let ip = |t: &str| t.trim().parse::<std::net::Ipv4Addr>().ok().map(u32::from);
    if let Some((a, b)) = text.split_once('-') {
        let (a, b) = (ip(a)?, ip(b)?);
        return (a <= b).then_some((a, b));
    }
    if let Some((a, n)) = text.split_once('/') {
        let n: u32 = n.parse().ok().filter(|n| *n <= 32)?;
        let mask = if n == 0 { 0 } else { u32::MAX << (32 - n) };
        let a = ip(a)? & mask;
        return Some((a, a | !mask));
    }
    ip(text).map(|a| (a, a))
}

/// The shared WAN state. The runner and the probe task hold clones.
#[derive(Clone)]
pub struct Handle(Arc<Mutex<Shared>>);

impl Handle {
    pub fn new(cfg: &Config) -> Self {
        Self(Arc::new(Mutex::new(Shared {
            cfg: cfg.clone(),
            auto_failback: true,
            wans: Vec::new(),
            health: HashMap::new(),
            errors: HashMap::new(),
            legacy: Vec::new(),
            legacy_at: None,
            counters: HashMap::new(),
            rates: std::collections::BTreeMap::new(),
            rates_warned: false,
            restored: HashMap::new(),
        })))
    }

    /// Load the saved WAN states. A missing or damaged file gives none.
    pub fn load_state(&self) {
        self.with(|s| {
            let path = Path::new(&s.cfg.runtime.state_dir).join(STATE_FILE);
            let saved: HashMap<String, crate::topology_manager::wan_health::SavedWan> =
                std::fs::read(path)
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or_default();
            for (id, state) in saved {
                match s.health.get_mut(&id) {
                    Some(h) => h.restore(state),
                    None => {
                        s.restored.insert(id, state);
                    }
                }
            }
        });
    }

    /// Save the states of the WANs that are not available.
    pub fn save_state(&self) {
        self.with(|s| {
            // Saved states of WANs that `set_wans` has not added yet stay in the file.
            let saved: std::collections::BTreeMap<_, _> = s
                .restored
                .iter()
                .map(|(id, state)| (id.clone(), *state))
                .chain(
                    s.health
                        .iter()
                        .filter_map(|(id, h)| Some((id.clone(), h.saved()?))),
                )
                .collect();
            let path = Path::new(&s.cfg.runtime.state_dir).join(STATE_FILE);
            if let Err(e) = serde_json::to_vec(&saved)
                .map_err(anyhow::Error::from)
                .and_then(|b| crate::files::write_private(&path, &b))
            {
                eprintln!("WAN state: {e:#}");
            }
        });
    }

    fn with<T>(&self, f: impl FnOnce(&mut Shared) -> T) -> T {
        // A poisoned lock only means a panic in another holder; the data stays usable.
        let mut shared = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut shared)
    }

    /// The WAN nodes of the current registry. A WAN that stays keeps its history.
    pub fn set_wans(&self, wans: Vec<WanProbe>, auto_failback: bool) {
        self.with(|s| {
            s.auto_failback = auto_failback;
            s.health
                .retain(|id, _| wans.iter().any(|w| &w.node_id == id));
            s.counters
                .retain(|id, _| wans.iter().any(|w| &w.node_id == id));
            s.rates
                .retain(|id, _| wans.iter().any(|w| &w.node_id == id));
            for wan in &wans {
                let restored = s.restored.remove(&wan.node_id);
                let h = s.health.entry(wan.node_id.clone()).or_insert_with(|| {
                    let mut h = WanHealth::new(&s.cfg.wan_monitor, auto_failback);
                    if let Some(saved) = restored {
                        h.restore(saved);
                    }
                    h
                });
                h.set_auto_failback(auto_failback);
            }
            s.wans = wans;
        });
    }

    /// A config reload. Changed probe values start a new history.
    pub fn reconfigure(&self, cfg: &Config) {
        self.with(|s| {
            if s.cfg.wan_monitor != cfg.wan_monitor {
                s.health.clear();
            }
            s.cfg = cfg.clone();
        });
        let (wans, auto) = self.with(|s| (s.wans.clone(), s.auto_failback));
        self.set_wans(wans, auto);
    }

    pub(crate) fn observe(&self, node_id: &str, now: u64, sample: Sample, error: Option<String>) {
        self.with(|s| {
            if let Some(h) = s.health.get_mut(node_id) {
                h.observe(now, sample);
            }
            match error {
                Some(e) => s.errors.insert(node_id.to_string(), e),
                None => s.errors.remove(node_id),
            };
        });
    }

    /// One counter read of a WAN interface. A rate needs the read before it.
    fn count(&self, node_id: &str, interface: &str, now: u64, bytes: (u64, u64)) {
        self.with(|s| {
            let next = (now, bytes.0, bytes.1, interface.to_string());
            if let Some(p) = s.counters.get(node_id)
                && let Some((down_bps, up_bps)) =
                    rate((p.0, p.1, p.2, &p.3), (now, bytes.0, bytes.1, interface))
            {
                s.rates.insert(
                    node_id.to_string(),
                    WanRate {
                        down_bps,
                        up_bps,
                        at: now,
                    },
                );
            }
            s.counters.insert(node_id.to_string(), next);
        });
    }

    /// Write the WAN rates for the web gateway. One warning until the next good write.
    fn write_rates(&self) {
        self.with(|s| {
            let cache = WanRates {
                version: 1,
                interval: s.cfg.wan_monitor.interval_secs,
                wans: s.rates.clone(),
            };
            let path = Path::new(&s.cfg.runtime.state_dir).join(RATES_CACHE);
            let written = serde_json::to_vec(&cache)
                .map_err(anyhow::Error::from)
                .and_then(|b| crate::files::write_private(&path, &b));
            match written {
                Err(e) if !s.rates_warned => {
                    eprintln!("WAN rates: {e:#}");
                    s.rates_warned = true;
                }
                Err(_) => {}
                Ok(()) => s.rates_warned = false,
            }
        });
    }

    /// The placement view. With the monitor off, the snapshot is empty: every WAN is available.
    pub fn snapshot(&self, now: u64) -> WanSnapshot {
        self.with(|s| {
            if !s.cfg.wan_monitor.enabled {
                return WanSnapshot::default();
            }
            WanSnapshot(
                s.health
                    .iter()
                    .map(|(id, h)| (id.clone(), h.status(now)))
                    .collect(),
            )
        })
    }

    pub fn view(&self, now: u64) -> HashMap<String, WanView> {
        let snapshot = self.snapshot(now);
        self.with(|s| {
            snapshot
                .0
                .into_iter()
                .map(|(id, status)| {
                    let view = WanView {
                        state: status.state,
                        quality_percent: status
                            .quality
                            .map(|q| q.numerator * 100 / q.denominator.max(1)),
                        error: s.errors.get(&id).cloned(),
                        down_since: status.down_since,
                    };
                    (id, view)
                })
                .collect()
        })
    }

    /// The WAN node of an address in the operator range lists, from the last read.
    pub fn legacy_wan_of(&self, ip: std::net::Ipv4Addr) -> Option<String> {
        let ip = u32::from(ip);
        self.with(|s| {
            s.legacy
                .iter()
                .find(|(a, b, _)| *a <= ip && ip <= *b)
                .map(|(_, _, node)| node.clone())
        })
    }

    #[cfg(test)]
    pub(crate) fn set_legacy(&self, ranges: Vec<(u32, u32, String)>) {
        self.with(|s| s.legacy = ranges);
    }

    /// A saved Rebalance: each WAN that waits for it is available again.
    pub fn release_waiting(&self) {
        self.with(|s| s.health.values_mut().for_each(WanHealth::release_manual));
    }
}

/// The probe sessions. One tick probes every WAN once.
pub struct Prober<C: Connector> {
    connector: Arc<C>,
    sessions: HashMap<String, C::Session>,
}

impl<C> Prober<C>
where
    C: Connector,
    C::Session: RouterProbe,
{
    pub fn new(connector: Arc<C>) -> Self {
        Self {
            connector,
            sessions: HashMap::new(),
        }
    }

    pub async fn probe_once(&mut self, handle: &Handle, now: u64) {
        let (cfg, wans) = handle.with(|s| (s.cfg.clone(), s.wans.clone()));
        if !cfg.wan_monitor.enabled {
            // An old outage must not exclude a WAN after the monitor is on again.
            let _ = std::fs::remove_file(Path::new(&cfg.runtime.state_dir).join(STATE_FILE));
            return;
        }
        let limit = Duration::from_secs(cfg.wan_monitor.interval_secs.max(1));
        let mut routers: Vec<&str> = wans.iter().map(|w| w.router.as_str()).collect();
        routers.sort_unstable();
        routers.dedup();
        for router in routers {
            let mine: Vec<&WanProbe> = wans.iter().filter(|w| w.router == router).collect();
            // The operator range lists change seldom: read them once a minute.
            if handle.with(|s| s.legacy_at.is_none_or(|t| now >= t + 60))
                && let Ok(ranges) = self.read_legacy(&cfg, router, &wans, limit).await
            {
                handle.with(|s| {
                    s.legacy
                        .retain(|(_, _, n)| !mine.iter().any(|w| &w.node_id == n));
                    s.legacy.extend(ranges);
                    s.legacy_at = Some(now);
                });
            }
            match self.probe_router(&cfg, router, &mine, limit).await {
                Ok(samples) => {
                    for (wan, (sample, bytes)) in mine.iter().zip(samples) {
                        handle.observe(&wan.node_id, now, sample, None);
                        if let Some(bytes) = bytes {
                            handle.count(&wan.node_id, &wan.interface, now, bytes);
                        }
                    }
                }
                Err(error) => {
                    // The session may be dead. The next tick connects again.
                    self.sessions.remove(router);
                    for wan in &mine {
                        handle.observe(&wan.node_id, now, Sample::ProbeError, Some(error.clone()));
                    }
                }
            }
        }
        handle.write_rates();
        handle.save_state();
    }

    async fn read_legacy(
        &mut self,
        cfg: &Config,
        router: &str,
        wans: &[WanProbe],
        limit: Duration,
    ) -> Result<Vec<(u32, u32, String)>, String> {
        self.session(cfg, router, limit).await?;
        let session = self.sessions.get_mut(router).expect("connected above");
        let mut rows = Vec::with_capacity(3);
        for (path, fields) in [
            (
                "/ip/firewall/mangle",
                "chain,action,new-routing-mark,src-address-list,disabled",
            ),
            (
                "/ip/route",
                "dst-address,routing-table,gateway,distance,disabled",
            ),
            ("/ip/firewall/address-list", "list,address,disabled,dynamic"),
        ] {
            rows.push(
                tokio::time::timeout(limit, session.print(path, fields))
                    .await
                    .map_err(|_| format!("{path} read timed out"))?
                    .map_err(|e| e.to_string())?,
            );
        }
        let map = discover_lists(&rows[0], &rows[1], wans);
        Ok(rows[2]
            .iter()
            .filter(|r| r.get("disabled").map(String::as_str) != Some("true"))
            .filter_map(|r| {
                let node = map.get(r.get("list")?)?;
                let (a, b) = parse_range(r.get("address")?)?;
                Some((a, b, node.clone()))
            })
            .collect())
    }

    async fn session(&mut self, cfg: &Config, router: &str, limit: Duration) -> Result<(), String> {
        if !self.sessions.contains_key(router) {
            let rc = cfg
                .routers
                .iter()
                .find(|r| r.name == router)
                .ok_or_else(|| format!("router {router} is not in the config"))?;
            let session =
                tokio::time::timeout(limit, self.connector.connect(rc, &cfg.router_access))
                    .await
                    .map_err(|_| "the router did not answer".to_string())?
                    .map_err(|e| e.to_string())?;
            self.sessions.insert(router.to_string(), session);
        }
        Ok(())
    }

    async fn probe_router(
        &mut self,
        cfg: &Config,
        router: &str,
        wans: &[&WanProbe],
        limit: Duration,
    ) -> Result<Vec<(Sample, Option<(u64, u64)>)>, String> {
        self.session(cfg, router, limit).await?;
        let session = self.sessions.get_mut(router).expect("connected above");
        let rows = tokio::time::timeout(
            limit,
            session.print("/interface", "name,disabled,running,rx-byte,tx-byte"),
        )
        .await
        .map_err(|_| "the interface read timed out".to_string())?
        .map_err(|e| e.to_string())?;
        let mut samples = Vec::with_capacity(wans.len());
        for wan in wans {
            let bytes = rows
                .iter()
                .find(|r| r.get("name") == Some(&wan.interface))
                .and_then(|r| {
                    let n = |k: &str| r.get(k)?.parse::<u64>().ok();
                    Some((n("rx-byte")?, n("tx-byte")?))
                });
            let up = rows.iter().any(|r| {
                r.get("name") == Some(&wan.interface)
                    && r.get("disabled").map(String::as_str) != Some("true")
                    && r.get("running").map(String::as_str) == Some("true")
            });
            if !up {
                samples.push((Sample::InterfaceDown, bytes));
                continue;
            }
            let mut best: Option<u64> = None;
            for target in &cfg.wan_monitor.targets {
                let rtt = tokio::time::timeout(limit, session.ping(target, &wan.interface))
                    .await
                    .map_err(|_| "the ping timed out".to_string())?
                    .map_err(|e| e.to_string())?;
                best = match (best, rtt) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
            }
            samples.push((
                best.map_or(Sample::Lost, |rtt_us| Sample::Reply { rtt_us }),
                bytes,
            ));
        }
        Ok(samples)
    }
}

/// Start the probe task. It probes each interval until the service stops.
pub fn start<C>(connector: Arc<C>, handle: Handle) -> tokio::task::JoinHandle<()>
where
    C: Connector + 'static,
    C::Session: RouterProbe + 'static,
{
    tokio::spawn(async move {
        let mut prober = Prober::new(connector);
        // shortcut: a changed interval_secs applies after a service restart; other values apply
        // at the next tick. Rebuild the timer on reconfigure if operators tune it often.
        let interval = handle.with(|s| s.cfg.wan_monitor.interval_secs.max(1));
        let mut tick = tokio::time::interval(Duration::from_secs(interval));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            prober.probe_once(&handle, now).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{RouterAccess, RouterCfg};
    use crate::model::RosRow;
    use crate::routeros::ReadError;

    #[derive(Default)]
    struct Fake {
        pings: Mutex<Vec<(String, String)>>,
        down: bool,
        unreachable: bool,
        /// `rx-byte` and `tx-byte` of every interface; `None` leaves the fields out.
        bytes: Mutex<Option<(u64, u64)>>,
    }
    struct FakeConnector(Arc<Fake>);
    struct FakeSession(Arc<Fake>);
    impl Connector for FakeConnector {
        type Session = FakeSession;
        fn connect(
            &self,
            _: &RouterCfg,
            _: &RouterAccess,
        ) -> impl Future<Output = Result<FakeSession, ReadError>> + Send {
            let (fake, fail) = (self.0.clone(), self.0.unreachable);
            async move {
                if fail {
                    Err(ReadError::Trap("no route to host".into()))
                } else {
                    Ok(FakeSession(fake))
                }
            }
        }
    }
    impl RouterSession for FakeSession {
        fn print(
            &mut self,
            _: &str,
            _: &str,
        ) -> impl Future<Output = Result<Vec<RosRow>, ReadError>> + Send {
            let running = if self.0.down { "false" } else { "true" };
            let bytes = *self.0.bytes.lock().unwrap();
            let rows = ["pppoe-out1", "pppoe-out2"]
                .iter()
                .map(|n| {
                    let mut row: RosRow =
                        [("name", *n), ("disabled", "false"), ("running", running)]
                            .iter()
                            .map(|(k, v)| (k.to_string(), v.to_string()))
                            .collect();
                    if let Some((rx, tx)) = bytes {
                        row.insert("rx-byte".into(), rx.to_string());
                        row.insert("tx-byte".into(), tx.to_string());
                    }
                    row
                })
                .collect();
            async move { Ok(rows) }
        }
    }
    impl RouterProbe for FakeSession {
        fn ping(
            &mut self,
            address: &str,
            interface: &str,
        ) -> impl Future<Output = Result<Option<u64>, ReadError>> + Send {
            self.0
                .pings
                .lock()
                .unwrap()
                .push((interface.to_string(), address.to_string()));
            async move { Ok(Some(10_000)) }
        }
    }

    fn cfg() -> Config {
        // Never the real state folder: a probe now writes the WAN rate cache there.
        cfg_in(&std::env::temp_dir().join("lqosync3-wan-monitor-tests-absent"))
    }

    fn wans() -> Vec<WanProbe> {
        ["pppoe-out1", "pppoe-out2"]
            .iter()
            .enumerate()
            .map(|(i, iface)| WanProbe {
                node_id: format!("wan{}", i + 1),
                router: "Core".into(),
                interface: iface.to_string(),
            })
            .collect()
    }

    async fn run(fake: Fake, ticks: u64) -> (Arc<Fake>, Handle) {
        let fake = Arc::new(fake);
        let handle = Handle::new(&cfg());
        handle.set_wans(wans(), true);
        let mut prober = Prober::new(Arc::new(FakeConnector(fake.clone())));
        for t in 0..ticks {
            prober.probe_once(&handle, t * 10).await;
        }
        (fake, handle)
    }

    fn ros(fields: &[(&str, &str)]) -> RosRow {
        fields
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// The FSE-CORE mangle rules and routes of 2026-11-22.
    fn core() -> (Vec<RosRow>, Vec<RosRow>) {
        let mark = |list: &str, table: &str, disabled: &str| {
            ros(&[
                ("chain", "prerouting"),
                ("action", "mark-routing"),
                ("new-routing-mark", table),
                ("src-address-list", list),
                ("disabled", disabled),
            ])
        };
        let route = |table: &str, gw: &str, distance: &str| {
            ros(&[
                ("dst-address", "0.0.0.0/0"),
                ("routing-table", table),
                ("gateway", gw),
                ("distance", distance),
                ("disabled", "false"),
            ])
        };
        (
            vec![
                mark("WAN2-CUSTOMERS", "wan2-rt", "false"),
                mark("WAN1-CUSTOMERS", "wan1-rt", "false"),
                mark("OLD-LIST", "wan1-rt", "true"),
                mark("via-WAN1", "wan1-rt", "false"),
            ],
            vec![
                route("wan1-rt", "pppoe-out1", "1"),
                route("wan1-rt", "pppoe-out2", "2"),
                route("wan2-rt", "pppoe-out2", "1"),
                route("wan2-rt", "pppoe-out1", "2"),
            ],
        )
    }

    #[test]
    fn the_core_router_lists_map_to_their_wans() {
        let (mangle, routes) = core();
        let map = discover_lists(&mangle, &routes, &wans());
        assert_eq!(map.len(), 2, "{map:?}");
        assert_eq!(map["WAN1-CUSTOMERS"], "wan1");
        assert_eq!(map["WAN2-CUSTOMERS"], "wan2");
    }

    #[test]
    fn disabled_rules_via_lists_and_fallback_routes_do_not_map() {
        let (mangle, mut routes) = core();
        // Without the distance-1 route, the fallback route gives the other WAN.
        routes.retain(|r| !(r["routing-table"] == "wan1-rt" && r["distance"] == "1"));
        let map = discover_lists(&mangle, &routes, &wans());
        assert_eq!(map["WAN1-CUSTOMERS"], "wan2");
        assert!(!map.contains_key("OLD-LIST") && !map.contains_key("via-WAN1"));
    }

    #[test]
    fn ranges_and_subnets_match_client_addresses() {
        let ip = |t: &str| u32::from(t.parse::<std::net::Ipv4Addr>().unwrap());
        assert_eq!(
            parse_range("10.0.100.211-10.0.100.221"),
            Some((ip("10.0.100.211"), ip("10.0.100.221")))
        );
        assert_eq!(
            parse_range("10.15.0.0/24"),
            Some((ip("10.15.0.0"), ip("10.15.0.255")))
        );
        assert_eq!(
            parse_range("10.0.0.7"),
            Some((ip("10.0.0.7"), ip("10.0.0.7")))
        );
        assert_eq!(parse_range("10.0.0.9-10.0.0.1"), None);
        assert_eq!(parse_range("example.com"), None);
        let h = Handle::new(&cfg());
        h.set_legacy(vec![(ip("10.15.0.0"), ip("10.15.0.255"), "wan1".into())]);
        assert_eq!(
            h.legacy_wan_of("10.15.0.9".parse().unwrap()).as_deref(),
            Some("wan1")
        );
        assert_eq!(h.legacy_wan_of("10.16.0.9".parse().unwrap()), None);
    }

    #[tokio::test]
    async fn each_wan_is_probed_through_its_own_interface() {
        let (fake, handle) = run(Fake::default(), 7).await;
        let pings = fake.pings.lock().unwrap();
        assert_eq!(
            pings[..4],
            [
                ("pppoe-out1".to_string(), "1.1.1.1".to_string()),
                ("pppoe-out1".into(), "8.8.8.8".into()),
                ("pppoe-out2".into(), "1.1.1.1".into()),
                ("pppoe-out2".into(), "8.8.8.8".into()),
            ]
        );
        let snapshot = handle.snapshot(60);
        assert_eq!(snapshot.0["wan1"].state, WanState::Up);
        assert_eq!(snapshot.0["wan2"].state, WanState::Up);
    }

    #[tokio::test]
    async fn a_router_that_does_not_answer_gives_unknown() {
        let fake = Fake {
            unreachable: true,
            ..Fake::default()
        };
        let (_, handle) = run(fake, 30).await;
        let view = handle.view(290);
        assert_eq!(view["wan1"].state, WanState::Unknown);
        assert!(view["wan1"].error.as_deref().unwrap().contains("no route"));
        assert!(!handle.snapshot(290).0["wan1"].excluded());
    }

    #[tokio::test]
    async fn a_not_running_interface_is_degraded_without_a_ping() {
        let fake = Fake {
            down: true,
            ..Fake::default()
        };
        let (fake, handle) = run(fake, 1).await;
        assert!(fake.pings.lock().unwrap().is_empty());
        assert_eq!(handle.snapshot(0).0["wan1"].state, WanState::Degraded);
    }

    #[tokio::test]
    async fn the_monitor_off_gives_an_empty_snapshot() {
        let mut c = cfg();
        c.wan_monitor.enabled = false;
        let (_, handle) = run(Fake::default(), 7).await;
        handle.reconfigure(&c);
        assert!(handle.snapshot(60).0.is_empty());
    }

    #[test]
    fn a_counter_delta_gives_bits_per_second() {
        assert_eq!(
            rate(
                (100, 0, 0, "ether1"),
                (110, 12_500_000, 1_250_000, "ether1")
            ),
            Some((10_000_000, 1_000_000))
        );
    }

    #[test]
    fn a_counter_reset_or_rename_gives_no_rate() {
        assert_eq!(
            rate((100, 9_000, 9_000, "ether1"), (110, 10, 10, "ether1")),
            None
        );
        assert_eq!(rate((100, 0, 0, "ether1"), (110, 10, 10, "ether2")), None);
        assert_eq!(rate((110, 0, 0, "ether1"), (110, 10, 10, "ether1")), None);
    }

    fn cfg_in(dir: &std::path::Path) -> Config {
        Config::from_toml_str(&format!(
            "[runtime]\nstate_dir='{}'\n[[routers]]\nname='Core'\naddress='192.0.2.1'\nusername='u'\npassword_file='/x'\n",
            dir.display()
        ))
        .unwrap()
    }

    fn rates(dir: &std::path::Path) -> WanRates {
        serde_json::from_slice(&std::fs::read(dir.join(RATES_CACHE)).unwrap()).unwrap()
    }

    #[tokio::test]
    async fn a_disabled_monitor_drops_an_old_outage() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(STATE_FILE),
            br#"{"wan1":{"down_since":5,"waiting":false}}"#,
        )
        .unwrap();
        let mut cfg = cfg_in(dir.path());
        cfg.wan_monitor.enabled = false;
        let handle = Handle::new(&cfg);
        let mut prober = Prober::new(Arc::new(FakeConnector(Arc::new(Fake::default()))));
        prober.probe_once(&handle, 100).await;
        assert!(!dir.path().join(STATE_FILE).exists());
    }

    #[test]
    fn a_save_before_set_wans_keeps_the_restored_state() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Handle::new(&cfg_in(dir.path()));
        handle.set_wans(wans(), true);
        for t in (0..140).step_by(10) {
            handle.observe("wan1", t, Sample::InterfaceDown, None);
        }
        handle.save_state();
        let next = Handle::new(&cfg_in(dir.path()));
        next.load_state();
        next.save_state();
        let last = Handle::new(&cfg_in(dir.path()));
        last.load_state();
        last.set_wans(wans(), true);
        assert_eq!(
            last.snapshot(150).0["wan1"].state,
            crate::topology_manager::wan_health::WanState::Unavailable
        );
    }

    #[test]
    fn the_state_file_survives_a_new_handle() {
        let dir = tempfile::tempdir().unwrap();
        let handle = Handle::new(&cfg_in(dir.path()));
        handle.set_wans(wans(), true);
        for t in (0..140).step_by(10) {
            handle.observe("wan1", t, Sample::InterfaceDown, None);
        }
        handle.save_state();
        let next = Handle::new(&cfg_in(dir.path()));
        next.load_state();
        next.set_wans(wans(), true);
        let st = next.snapshot(150).0["wan1"];
        assert_eq!(
            (st.state, st.down_since),
            (
                crate::topology_manager::wan_health::WanState::Unavailable,
                Some(130)
            )
        );
        assert_eq!(next.view(150)["wan1"].down_since, Some(130));
        assert_eq!(next.snapshot(150).0["wan2"].state, Default::default());
    }

    #[tokio::test]
    async fn two_probes_write_the_wan_rate_cache() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let handle = Handle::new(&cfg_in(dir.path()));
        handle.set_wans(wans(), true);
        let mut prober = Prober::new(Arc::new(FakeConnector(fake.clone())));
        *fake.bytes.lock().unwrap() = Some((0, 0));
        prober.probe_once(&handle, 100).await;
        assert!(rates(dir.path()).wans.is_empty());
        *fake.bytes.lock().unwrap() = Some((12_500_000, 1_250_000));
        prober.probe_once(&handle, 110).await;
        let r = rates(dir.path());
        assert_eq!(r.version, 1);
        assert_eq!(r.interval, cfg().wan_monitor.interval_secs);
        assert_eq!(
            r.wans["wan1"],
            WanRate {
                down_bps: 10_000_000,
                up_bps: 1_000_000,
                at: 110
            }
        );
    }

    #[tokio::test]
    async fn a_probe_error_keeps_the_old_rate_and_its_time() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let handle = Handle::new(&cfg_in(dir.path()));
        handle.set_wans(wans(), true);
        let mut prober = Prober::new(Arc::new(FakeConnector(fake.clone())));
        *fake.bytes.lock().unwrap() = Some((0, 0));
        prober.probe_once(&handle, 100).await;
        *fake.bytes.lock().unwrap() = Some((1_000, 1_000));
        prober.probe_once(&handle, 110).await;
        let dead = Arc::new(Fake {
            unreachable: true,
            ..Fake::default()
        });
        Prober::new(Arc::new(FakeConnector(dead)))
            .probe_once(&handle, 120)
            .await;
        assert_eq!(rates(dir.path()).wans["wan1"].at, 110);
    }

    #[tokio::test]
    async fn a_missing_counter_field_still_probes_health() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Arc::new(Fake::default());
        let handle = Handle::new(&cfg_in(dir.path()));
        handle.set_wans(wans(), true);
        let mut prober = Prober::new(Arc::new(FakeConnector(fake.clone())));
        for now in [100, 110, 120] {
            prober.probe_once(&handle, now).await;
        }
        assert!(rates(dir.path()).wans.is_empty());
        // Both WANs were pinged on each probe: the health probe does not need the counters.
        assert_eq!(
            fake.pings.lock().unwrap().len(),
            3 * 2 * cfg().wan_monitor.targets.len()
        );
    }
}
