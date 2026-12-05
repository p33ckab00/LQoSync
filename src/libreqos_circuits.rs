//! LibreQoS circuit rates from the lqosd bus (`GetAllCircuits`), for the Topology Studio
//! Sankey. They are the rates of the LibreQoS Tree page. The web gateway reads the cache.
use crate::lqos_bus::FormatError;
use ciborium::Value;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::Path;
use std::time::Duration;

pub const CACHE: &str = "libreqos-circuits.json";
/// The gateway treats an older read as stale.
pub const MAX_AGE: u64 = 10;
pub const POLL_SECS: u64 = 2;
const SOURCE: &str = "libreqos";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub version: u32,
    /// Unix seconds of the last good read. 0: none.
    pub updated: u64,
    pub stale: bool,
    pub reason: Option<String>,
    pub libreqos_version: Option<String>,
    /// Circuit rows that this reader did not use: an unknown address shape, or an address that
    /// an earlier row already has.
    pub unparsed: u64,
    /// One key, `libreqos`: the circuit address to its rate.
    pub hosts: BTreeMap<String, BTreeMap<IpAddr, Rate>>,
    /// The bridge total in bits/s, down and up (`GetCurrentThroughput`). `None`: not read.
    #[serde(default)]
    pub bridge: Option<[u64; 2]>,
}

impl Default for Report {
    fn default() -> Self {
        Self {
            version: 1,
            updated: 0,
            stale: true,
            reason: Some("no LibreQoS sample yet".into()),
            libreqos_version: None,
            unparsed: 0,
            hosts: BTreeMap::new(),
            bridge: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rate {
    pub down_mbps: Option<f64>,
    pub up_mbps: Option<f64>,
    pub rtt_ms: Option<f64>,
}

fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_map()?
        .iter()
        .find(|(k, _)| k.as_text() == Some(key))
        .map(|(_, v)| v)
}

fn number(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Integer(i) => Some(i128::from(*i) as f64),
        Value::Float(f) if f.is_finite() => Some(*f),
        _ => None,
    }
}

fn address(v: &Value) -> Option<IpAddr> {
    let (kind, parts) = v.as_map()?.first()?;
    let parts: Vec<u16> = parts
        .as_array()?
        .iter()
        .map(|p| u16::try_from(i128::from(p.as_integer()?)).ok())
        .collect::<Option<_>>()?;
    match (kind.as_text()?, parts.len()) {
        ("V4", 4) if parts.iter().all(|p| *p <= 255) => Some(IpAddr::from([
            parts[0] as u8,
            parts[1] as u8,
            parts[2] as u8,
            parts[3] as u8,
        ])),
        ("V6", 16) if parts.iter().all(|p| *p <= 255) => {
            let b: Vec<u8> = parts.iter().map(|p| *p as u8).collect();
            Some(IpAddr::from(<[u8; 16]>::try_from(b).ok()?))
        }
        ("V6", 8) => Some(IpAddr::from(<[u16; 8]>::try_from(parts).ok()?)),
        _ => None,
    }
}

/// The bridge total of one `GetCurrentThroughput` reply, in bits/s. `None` when a part is
/// missing: never a zero for an unknown value.
pub fn parse_bridge(v: &Value) -> Option<[u64; 2]> {
    let bits = get(get(v, "CurrentThroughput")?, "bits_per_second")?;
    let n = |dir: &str| {
        get(bits, dir)?
            .as_integer()
            .and_then(|i| u64::try_from(i).ok())
    };
    Some([n("down")?, n("up")?])
}

/// The circuit address rates of one `GetAllCircuits` reply, and the count of rows with an
/// address shape that this reader does not know.
pub fn parse(responses: &[Value]) -> anyhow::Result<(BTreeMap<IpAddr, Rate>, u64)> {
    let rows = responses
        .first()
        .and_then(|r| get(r, "CircuitData"))
        .and_then(Value::as_array)
        .ok_or_else(|| FormatError("the lqosd bus did not send CircuitData".into()))?;
    let mut hosts = BTreeMap::new();
    let mut unparsed = 0;
    for row in rows {
        let Some(ip) = get(row, "ip").and_then(address) else {
            unparsed += 1;
            continue;
        };
        let bytes = get(row, "bytes_per_second");
        let mbps = |dir: &str| number(bytes.and_then(|b| get(b, dir))).map(|b| b * 8.0 / 1e6);
        let rtt = get(row, "rtt_current_p50_nanos");
        let rtt_ms = number(rtt.and_then(|r| get(r, "down")))
            .or_else(|| number(rtt.and_then(|r| get(r, "up"))))
            .map(|n| n / 1e6);
        if hosts.contains_key(&ip) {
            unparsed += 1;
            continue;
        }
        hosts.insert(
            ip,
            Rate {
                down_mbps: mbps("down"),
                up_mbps: mbps("up"),
                rtt_ms,
            },
        );
    }
    Ok((hosts, unparsed))
}

#[derive(Debug, Default)]
pub struct Tracker {
    pub report: Report,
}

impl Tracker {
    /// A failed read keeps the last rates and their time, and marks them stale.
    pub fn record(
        &mut self,
        result: anyhow::Result<(BTreeMap<IpAddr, Rate>, u64)>,
        now: u64,
        libreqos_version: Option<String>,
    ) {
        if libreqos_version.is_some() {
            self.report.libreqos_version = libreqos_version;
        }
        match result {
            Ok((hosts, unparsed)) => {
                self.report.updated = now;
                self.report.stale = false;
                self.report.reason = None;
                self.report.unparsed = unparsed;
                self.report.hosts = BTreeMap::from([(SOURCE.to_string(), hosts)]);
            }
            Err(e) => {
                self.report.stale = true;
                self.report.reason = Some(
                    if e.downcast_ref::<crate::lqos_bus::TooLarge>().is_some() {
                        "LibreQoS bus reply too large"
                    } else if e.downcast_ref::<FormatError>().is_some() {
                        "LibreQoS bus format not recognized"
                    } else {
                        "LibreQoS bus unavailable"
                    }
                    .into(),
                );
            }
        }
    }
}

/// One read and one cache write for each tick.
#[derive(Debug, Default)]
pub(crate) struct Poller {
    tracker: Tracker,
    version: Option<String>,
    /// The dpkg status modification time at the last version read. `None`: not read yet.
    dpkg_seen: Option<Option<std::time::SystemTime>>,
    pub(crate) warned: bool,
    pub(crate) version_reads: u32,
}

impl Poller {
    pub(crate) async fn tick(&mut self, s: &crate::worker_util::Settings, now: u64) {
        if !s.v3 {
            return;
        }
        // An upgrade can change the bus: read the package version (about 1 MB of dpkg status)
        // only when dpkg rewrote its status file. A fast lqosd restart shows no outage.
        let mtime = std::fs::metadata(&s.dpkg_status)
            .and_then(|m| m.modified())
            .ok();
        if self.dpkg_seen != Some(mtime) {
            self.dpkg_seen = Some(mtime);
            self.version_reads += 1;
            self.version = std::fs::read_to_string(&s.dpkg_status)
                .ok()
                .and_then(|t| crate::detect::package_version(&t, "libreqos"));
        }
        let request = vec![
            Value::Text("GetAllCircuits".into()),
            Value::Text("GetCurrentThroughput".into()),
        ];
        let responses =
            crate::lqos_bus::request(Path::new(&s.bus_socket), request, Duration::from_secs(2))
                .await;
        // A missing or bad bridge total does not fail the circuit read.
        let bridge = responses
            .as_ref()
            .ok()
            .and_then(|r| r.get(1))
            .and_then(parse_bridge);
        let result = responses.and_then(|r| parse(&r));
        let error = result.as_ref().err().map(|e| format!("{e:#}"));
        let read = result.is_ok();
        self.tracker.record(result, now, self.version.clone());
        if read {
            self.tracker.report.bridge = bridge;
        }
        let written = serde_json::to_vec(&self.tracker.report)
            .map_err(anyhow::Error::from)
            .and_then(|b| crate::files::write_private(&Path::new(&s.state).join(CACHE), &b));
        match error.or(written.err().map(|e| format!("{e:#}"))) {
            Some(e) if !self.warned => {
                eprintln!("LibreQoS circuit rates: {e}");
                self.warned = true;
            }
            Some(_) => {}
            None => self.warned = false,
        }
    }
}

pub(crate) fn start(
    changes: tokio::sync::watch::Receiver<crate::worker_util::Settings>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut poller = Poller::default();
        let mut tick = tokio::time::interval(Duration::from_secs(POLL_SECS));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let settings = changes.borrow().clone();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            poller.tick(&settings, now).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ciborium::Value;

    fn map(pairs: Vec<(&str, Value)>) -> Value {
        Value::Map(
            pairs
                .into_iter()
                .map(|(k, v)| (Value::Text(k.into()), v))
                .collect(),
        )
    }
    fn int(n: i64) -> Value {
        Value::Integer(n.into())
    }
    fn pair(down: Value, up: Value) -> Value {
        map(vec![("down", down), ("up", up)])
    }
    fn v4(a: [i64; 4]) -> Value {
        map(vec![(
            "V4",
            Value::Array(a.iter().map(|n| int(*n)).collect()),
        )])
    }
    fn row(ip: Value, down: i64, up: i64, rtt: Value) -> Value {
        map(vec![
            ("ip", ip),
            ("bytes_per_second", pair(int(down), int(up))),
            ("rtt_current_p50_nanos", rtt),
            ("circuit_id", Value::Text("TX9XXZ31".into())),
            ("circuit_name", Value::Text("c".into())),
        ])
    }
    fn circuit_data(rows: Vec<Value>) -> Value {
        map(vec![("CircuitData", Value::Array(rows))])
    }
    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }
    fn one_host() -> BTreeMap<IpAddr, Rate> {
        BTreeMap::from([(
            ip("10.0.100.248"),
            Rate {
                down_mbps: Some(1.0),
                up_mbps: Some(1.0),
                rtt_ms: None,
            },
        )])
    }

    #[test]
    fn circuit_rates_convert_to_mbps_and_ms() {
        let rtt = pair(int(12_000_000), Value::Null);
        let (hosts, unparsed) = parse(&[circuit_data(vec![row(
            v4([10, 0, 100, 248]),
            833_003,
            75_313,
            rtt,
        )])])
        .unwrap();
        let r = &hosts[&ip("10.0.100.248")];
        assert_eq!(r.down_mbps, Some(6.664024));
        assert_eq!(r.up_mbps, Some(0.602504));
        assert_eq!(r.rtt_ms, Some(12.0));
        assert_eq!(unparsed, 0);
        let none = pair(Value::Null, Value::Null);
        let (hosts, _) = parse(&[circuit_data(vec![row(v4([10, 0, 0, 1]), 0, 0, none)])]).unwrap();
        assert_eq!(hosts[&ip("10.0.0.1")].rtt_ms, None);
        assert_eq!(hosts[&ip("10.0.0.1")].down_mbps, Some(0.0));
    }

    #[test]
    fn an_unknown_address_shape_is_counted_not_fatal() {
        let odd = map(vec![("V9", Value::Array(vec![int(1)]))]);
        let rows = vec![
            row(odd, 1, 1, Value::Null),
            row(v4([10, 0, 0, 2]), 1, 1, Value::Null),
        ];
        let (hosts, unparsed) = parse(&[circuit_data(rows)]).unwrap();
        assert_eq!((hosts.len(), unparsed), (1, 1));
    }

    #[test]
    fn an_ipv6_row_and_several_addresses_each_give_a_row() {
        let bytes: Vec<Value> = [0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]
            .iter()
            .map(|n| int(*n))
            .collect();
        let segments: Vec<Value> = [0x2001, 0xdb8, 0, 0, 0, 0, 0, 2]
            .iter()
            .map(|n| int(*n))
            .collect();
        let rows = vec![
            row(map(vec![("V6", Value::Array(bytes))]), 1, 1, Value::Null),
            row(map(vec![("V6", Value::Array(segments))]), 1, 1, Value::Null),
            row(v4([10, 0, 0, 3]), 1, 1, Value::Null),
            row(v4([10, 0, 0, 4]), 1, 1, Value::Null),
        ];
        let (hosts, unparsed) = parse(&[circuit_data(rows)]).unwrap();
        assert_eq!(unparsed, 0);
        for a in ["2001:db8::1", "2001:db8::2", "10.0.0.3", "10.0.0.4"] {
            assert!(hosts.contains_key(&ip(a)), "{a}");
        }
    }

    #[test]
    fn a_duplicate_address_keeps_the_first_row_and_is_counted() {
        let rows = vec![
            row(v4([10, 0, 0, 5]), 1_000_000, 0, Value::Null),
            row(v4([10, 0, 0, 5]), 2_000_000, 0, Value::Null),
        ];
        let (hosts, unparsed) = parse(&[circuit_data(rows)]).unwrap();
        assert_eq!(hosts[&ip("10.0.0.5")].down_mbps, Some(8.0));
        assert_eq!(unparsed, 1);
    }

    #[test]
    fn the_bridge_total_reads_bits_per_second() {
        let v = map(vec![(
            "CurrentThroughput",
            map(vec![
                ("bits_per_second", pair(int(11_588_072), int(2_449_288))),
                ("packets_per_second", pair(int(1453), int(762))),
            ]),
        )]);
        assert_eq!(parse_bridge(&v), Some([11_588_072, 2_449_288]));
    }

    #[test]
    fn a_missing_bridge_total_is_none_not_zero() {
        assert_eq!(parse_bridge(&Value::Text("Fail".into())), None);
        let partial = map(vec![(
            "CurrentThroughput",
            map(vec![("bits_per_second", pair(int(5), Value::Null))]),
        )]);
        assert_eq!(parse_bridge(&partial), None);
    }

    #[test]
    fn a_reply_that_is_not_circuit_data_is_an_error() {
        let e = parse(&[Value::Text("Fail".into())]).unwrap_err();
        assert!(e.downcast_ref::<crate::lqos_bus::FormatError>().is_some());
        assert!(parse(&[]).is_err());
    }

    #[test]
    fn a_failed_read_keeps_the_last_rates_and_marks_stale() {
        let mut t = Tracker::default();
        t.record(Ok((one_host(), 0)), 100, Some("3.0.7.202611272107".into()));
        assert!(!t.report.stale);
        assert_eq!(t.report.reason, None);
        t.record(Err(anyhow::anyhow!("connection refused")), 102, None);
        assert!(t.report.stale);
        assert_eq!(t.report.updated, 100);
        assert_eq!(t.report.hosts["libreqos"].len(), 1);
        assert_eq!(t.report.reason.as_deref(), Some("LibreQoS bus unavailable"));
        assert_eq!(
            t.report.libreqos_version.as_deref(),
            Some("3.0.7.202611272107")
        );
    }

    #[test]
    fn a_decode_failure_names_the_format() {
        let mut t = Tracker::default();
        t.record(
            Err(crate::lqos_bus::FormatError("x".into()).into()),
            102,
            None,
        );
        assert_eq!(
            t.report.reason.as_deref(),
            Some("LibreQoS bus format not recognized")
        );
    }

    #[test]
    fn a_reply_over_the_limit_names_the_size() {
        let mut t = Tracker::default();
        t.record(Err(crate::lqos_bus::TooLarge(40_000_000).into()), 102, None);
        assert_eq!(
            t.report.reason.as_deref(),
            Some("LibreQoS bus reply too large")
        );
    }

    #[tokio::test]
    async fn the_poller_writes_the_cache_and_warns_once_when_the_socket_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let settings = crate::worker_util::Settings {
            v3: true,
            socket: String::new(),
            nic_socket: String::new(),
            nic_config: String::new(),
            state: dir.path().display().to_string(),
            bus_socket: dir.path().join("missing").display().to_string(),
            dpkg_status: dir.path().join("dpkg").display().to_string(),
        };
        let mut p = Poller::default();
        for now in [100, 102, 104] {
            p.tick(&settings, now).await;
        }
        assert!(p.warned);
        let report: Report =
            serde_json::from_slice(&std::fs::read(dir.path().join(CACHE)).unwrap()).unwrap();
        assert!(report.stale);
        assert_eq!(report.reason.as_deref(), Some("LibreQoS bus unavailable"));
        assert_eq!(report.version, 1);
    }

    /// Read only. Run by hand on a LibreQoS host: `cargo test --lib live_bus -- --ignored`.
    #[tokio::test]
    #[ignore = "reads the live lqosd bus"]
    async fn reads_the_live_bus() {
        let r = crate::lqos_bus::request(
            Path::new("/run/lqos/bus"),
            vec![Value::Text("GetAllCircuits".into())],
            std::time::Duration::from_secs(2),
        )
        .await
        .unwrap();
        let (hosts, unparsed) = parse(&r).unwrap();
        eprintln!(
            "live: {} circuit addresses, {unparsed} unparsed",
            hosts.len()
        );
        assert!(!hosts.is_empty());
        assert_eq!(unparsed, 0);
    }

    /// 2026-12-05: an upgrade with a 9 s lqosd restart between two polls left the old version.
    #[tokio::test]
    async fn the_package_version_is_read_again_only_when_the_dpkg_status_changes() {
        let dir = tempfile::tempdir().unwrap();
        let dpkg = dir.path().join("dpkg");
        let settings = crate::worker_util::Settings {
            v3: true,
            socket: String::new(),
            nic_socket: String::new(),
            nic_config: String::new(),
            state: dir.path().display().to_string(),
            bus_socket: dir.path().join("missing").display().to_string(),
            dpkg_status: dpkg.display().to_string(),
        };
        let install = |version: &str, at: u64| {
            std::fs::write(
                &dpkg,
                format!("Package: libreqos\nStatus: install ok installed\nVersion: {version}\n"),
            )
            .unwrap();
            std::fs::File::options()
                .write(true)
                .open(&dpkg)
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(at))
                .unwrap();
        };
        let version = |dir: &tempfile::TempDir| {
            serde_json::from_slice::<Report>(&std::fs::read(dir.path().join(CACHE)).unwrap())
                .unwrap()
                .libreqos_version
        };
        install("3.0.10.202612040427", 1000);
        let mut p = Poller::default();
        for now in [100, 102, 104] {
            p.tick(&settings, now).await;
        }
        assert_eq!(
            p.version_reads, 1,
            "an outage alone does not read dpkg again"
        );
        assert_eq!(version(&dir).as_deref(), Some("3.0.10.202612040427"));
        install("3.0.10.202612042016", 2000);
        p.tick(&settings, 106).await;
        assert_eq!(p.version_reads, 2);
        assert_eq!(version(&dir).as_deref(), Some("3.0.10.202612042016"));
    }

    #[tokio::test]
    async fn the_poller_does_nothing_without_v3() {
        let dir = tempfile::tempdir().unwrap();
        let settings = crate::worker_util::Settings {
            v3: false,
            socket: String::new(),
            nic_socket: String::new(),
            nic_config: String::new(),
            state: dir.path().display().to_string(),
            bus_socket: dir.path().join("missing").display().to_string(),
            dpkg_status: String::new(),
        };
        Poller::default().tick(&settings, 100).await;
        assert!(!dir.path().join(CACHE).exists());
    }
}
