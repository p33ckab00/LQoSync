//! Settings file: model, load, checks.
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub const SETTINGS_PATH: &str = "/opt/lqosync/settings.toml";
pub const STATE_DIR: &str = "/var/lib/lqosync";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default)]
    pub runtime: Runtime,
    #[serde(default)]
    pub libreqos: Libreqos,
    #[serde(default)]
    pub speed: SpeedCfg,
    #[serde(default)]
    pub capacity: Capacity,
    #[serde(default)]
    pub exclude: Exclude,
    #[serde(default)]
    pub telegram: Telegram,
    #[serde(default)]
    pub router: Vec<Router>,
    #[serde(default)]
    pub wan: Vec<Wan>,
    #[serde(default)]
    pub balance: Balance,
    #[serde(default)]
    pub failover: Failover,
    #[serde(default)]
    pub writer: Writer,
}

impl Settings {
    /// The router with the role `core`.
    pub fn core(&self) -> Option<&Router> {
        self.router.iter().find(|r| r.role == Role::Core)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wan {
    pub name: String,
    /// The address list that lqosync writes.
    pub list: String,
    /// Owner range list: first home WAN.
    pub ranges: String,
    pub interface: String,
    /// Netwatch comments of the probes.
    pub netwatch: Vec<String>,
    pub capacity: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Balance {
    pub tolerance_pct: f64,
    pub max_moves_per_cycle: usize,
}
impl Default for Balance {
    fn default() -> Self {
        Self {
            tolerance_pct: 10.0,
            max_moves_per_cycle: 5,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Failover {
    pub up_after_seconds: u64,
}
impl Default for Failover {
    fn default() -> Self {
        Self {
            up_after_seconds: 120,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Writer {
    pub enabled: bool,
    pub max_removed: usize,
    pub max_removed_percent: f64,
}
impl Default for Writer {
    fn default() -> Self {
        Self {
            enabled: false,
            max_removed: 50,
            max_removed_percent: 20.0,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Runtime {
    pub scan_interval_active: u64,
    pub scan_interval_idle: u64,
    pub grace_seconds: u64,
    pub keep_backups: usize,
    /// `true`: a `cycle:` line in the journal for each cycle. `false`: only cycles with an event.
    pub log_every_cycle: bool,
}
impl Default for Runtime {
    fn default() -> Self {
        Self {
            scan_interval_active: 20,
            scan_interval_idle: 120,
            grace_seconds: 600,
            keep_backups: 20,
            log_every_cycle: true,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Libreqos {
    pub directory: String,
    pub state_directory: String,
    pub analytics_socket: String,
    pub bridge_env: String,
    /// LibreQoS config. lqosync reads `[topology] source` from it each cycle.
    pub lqos_conf: String,
}
impl Default for Libreqos {
    fn default() -> Self {
        Self {
            directory: "/opt/libreqos/src".into(),
            state_directory: "/opt/libreqos/state".into(),
            analytics_socket: "/dev/shm/libreqos-analytics.sock".into(),
            bridge_env: "/etc/libreqos/bridge.env".into(),
            lqos_conf: "/etc/libreqos/lqos.conf".into(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SpeedCfg {
    // Task 2 owns the meaning of the source names.
    pub pppoe_sources: Vec<String>,
    pub dhcp_sources: Vec<String>,
    pub hotspot_sources: Vec<String>,
    pub pppoe_default: String,
    pub dhcp_default: String,
    pub hotspot_default: String,
    pub min_pct: f64,
    pub rate_limit_order: String,
    pub profile_name_regex: String,
}
/// The speed source names, in the default order. Each list ends with `default`.
const PPPOE_SOURCES: &[&str] = &[
    "secret_comment",
    "active_comment",
    "profile_comment",
    "profile_rate_limit",
    "profile_name",
    "default",
];
const DHCP_SOURCES: &[&str] = &["lease_comment", "server_comment", "default"];
const HOTSPOT_SOURCES: &[&str] = &["user_comment", "user_profile_rate_limit", "default"];

impl Default for SpeedCfg {
    fn default() -> Self {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
        Self {
            pppoe_sources: v(PPPOE_SOURCES),
            dhcp_sources: v(DHCP_SOURCES),
            hotspot_sources: v(HOTSPOT_SOURCES),
            pppoe_default: "10M/10M".into(),
            dhcp_default: "50M/50M".into(),
            hotspot_default: "10M/10M".into(),
            min_pct: 0.10,
            rate_limit_order: "routeros_rx_tx".into(),
            profile_name_regex: r"(\d+(?:\.\d+)?)M".into(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Capacity {
    pub pppoe_factor: f64,
    pub dhcp_factor: f64,
    pub hotspot_factor: f64,
    pub pppoe_cap: String,
    pub dhcp_cap: String,
    pub hotspot_cap: String,
}
impl Default for Capacity {
    fn default() -> Self {
        Self {
            pppoe_factor: 0.215,
            dhcp_factor: 1.0,
            hotspot_factor: 1.0,
            pppoe_cap: "620M/620M".into(),
            dhcp_cap: "250M/250M".into(),
            hotspot_cap: String::new(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Exclude {
    pub dhcp_servers: Vec<String>,
    pub ppp_profiles: Vec<String>,
    pub hotspot_profiles: Vec<String>,
    pub names: Vec<String>,
    pub ips: Vec<String>,
    pub macs: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Telegram {
    pub enabled: bool,
    pub bot_token: String,
    pub chat_id: String,
    pub notify: Vec<String>,
}
impl Default for Telegram {
    fn default() -> Self {
        Self {
            enabled: false,
            bot_token: String::new(),
            chat_id: String::new(),
            notify: ["start", "changes", "errors", "apply_failed", "wan"]
                .map(String::from)
                .to_vec(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Distribution,
    AccessConcentrator,
    Core,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Router {
    pub name: String,
    pub role: Role,
    pub address: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub tls: bool,
    pub tls_ca_file: Option<String>,
    pub username: String,
    pub password: String,
    pub pppoe: Option<bool>,
    pub dhcp: Option<bool>,
    pub hotspot: Option<bool>,
    /// Site map position of the nodes of this router (LibreQoS map).
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

fn default_port() -> u16 {
    8728
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sources {
    pub pppoe: bool,
    pub dhcp: bool,
    pub hotspot: bool,
}

impl Router {
    /// Role default, then the router switches override it.
    pub fn sources(&self) -> Sources {
        let (p, d, h) = match self.role {
            Role::Distribution => (true, true, true),
            Role::AccessConcentrator => (true, false, true),
            Role::Core => (false, false, false),
        };
        Sources {
            pppoe: self.pppoe.unwrap_or(p),
            dhcp: self.dhcp.unwrap_or(d),
            hotspot: self.hotspot.unwrap_or(h),
        }
    }
}

/// Settings checks: routers, then rates.
pub fn validate(s: &Settings) -> Result<()> {
    if s.router.is_empty() {
        bail!("settings: at least one [[router]] is needed");
    }
    let mut names = HashSet::new();
    for r in &s.router {
        if r.name.is_empty() {
            bail!("settings: a router has an empty name");
        }
        if !names.insert(r.name.as_str()) {
            bail!("settings: router name \"{}\" is used twice", r.name);
        }
        match (r.latitude, r.longitude) {
            (None, None) => {}
            (Some(lat), Some(lon))
                if (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) => {}
            _ => bail!(
                "settings: router \"{}\" needs latitude (-90 to 90) and longitude (-180 to 180) together",
                r.name
            ),
        }
    }
    if s.router.iter().filter(|r| r.role == Role::Core).count() > 1 {
        bail!("settings: only one router can have the role core");
    }
    validate_wan(s)?;
    for (name, v, can_be_empty) in [
        ("speed.pppoe_default", &s.speed.pppoe_default, false),
        ("speed.dhcp_default", &s.speed.dhcp_default, false),
        ("speed.hotspot_default", &s.speed.hotspot_default, false),
        ("capacity.pppoe_cap", &s.capacity.pppoe_cap, true),
        ("capacity.dhcp_cap", &s.capacity.dhcp_cap, true),
        ("capacity.hotspot_cap", &s.capacity.hotspot_cap, true),
    ] {
        if !(can_be_empty && v.is_empty()) && crate::speed::parse_rate(v).is_none() {
            bail!("settings: {name} \"{v}\" is not a rate like 10M/10M");
        }
    }
    for ip in &s.exclude.ips {
        if !crate::collect::is_ipv4_net(ip) {
            bail!("settings: exclude.ips \"{ip}\" is not an IPv4 address or network");
        }
    }
    let c = &s.speed;
    for (name, list, allowed) in [
        ("pppoe_sources", &c.pppoe_sources, PPPOE_SOURCES),
        ("dhcp_sources", &c.dhcp_sources, DHCP_SOURCES),
        ("hotspot_sources", &c.hotspot_sources, HOTSPOT_SOURCES),
    ] {
        if let Some(bad) = list.iter().find(|n| !allowed.contains(&n.as_str())) {
            bail!("settings: speed.{name} has the unknown source \"{bad}\"");
        }
        if list.last().map(String::as_str) != Some("default") {
            bail!("settings: the last entry of speed.{name} must be \"default\"");
        }
    }
    if let Some(bad) = s
        .telegram
        .notify
        .iter()
        .find(|n| !["start", "changes", "errors", "apply_failed", "wan"].contains(&n.as_str()))
    {
        bail!("settings: telegram.notify has the unknown event \"{bad}\"");
    }
    // Builds the parser: this checks rate_limit_order and the regex.
    crate::speed::SpeedParser::new(&s.speed)?;
    Ok(())
}

/// WAN checks. They run only when `[[wan]]` is present.
fn validate_wan(s: &Settings) -> Result<()> {
    if s.wan.is_empty() {
        return Ok(());
    }
    if s.core().is_none() {
        bail!("settings: [[wan]] needs a router with the role core");
    }
    if s.wan.len() < 2 {
        bail!("settings: at least two [[wan]] are needed");
    }
    let (mut names, mut lists) = (HashSet::new(), HashSet::new());
    for w in &s.wan {
        let n = &w.name;
        if n.is_empty() || !names.insert(n.as_str()) {
            bail!("settings: wan name \"{n}\" is empty or used twice");
        }
        if !w.list.starts_with("via-") || !lists.insert(w.list.as_str()) {
            bail!(
                "settings: wan \"{n}\" list \"{}\" must start with via- and be unique",
                w.list
            );
        }
        if w.ranges.is_empty() || w.interface.is_empty() || w.netwatch.is_empty() {
            bail!("settings: wan \"{n}\" needs ranges, interface and netwatch");
        }
        if crate::speed::parse_rate(&w.capacity).is_none() {
            bail!(
                "settings: wan \"{n}\" capacity \"{}\" is not a rate above zero like 320M/320M",
                w.capacity
            );
        }
    }
    for (name, v) in [
        ("balance.tolerance_pct", s.balance.tolerance_pct),
        ("writer.max_removed_percent", s.writer.max_removed_percent),
    ] {
        if !(0.0..=100.0).contains(&v) {
            bail!("settings: {name} must be from 0 to 100");
        }
    }
    Ok(())
}

/// Stop when the file is not owned by root or its mode is wider than 0600.
pub fn check_mode(meta_uid: u32, mode: u32, path: &Path) -> Result<()> {
    let perm = mode & 0o777;
    if meta_uid != 0 {
        bail!("{}: owner must be root (uid is {meta_uid})", path.display());
    }
    if perm & 0o177 != 0 {
        bail!(
            "{}: mode is {perm:04o}, it must be 0600 or narrower",
            path.display()
        );
    }
    Ok(())
}

pub fn load(path: &Path) -> Result<Settings> {
    let meta =
        std::fs::metadata(path).with_context(|| format!("cannot read {}", path.display()))?;
    check_mode(meta.uid(), meta.mode(), path)?;
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let s = parse(&text, path)?;
    validate(&s)?;
    Ok(s)
}

/// Parse the settings text. The error shows only the kind of error, the line and the column:
/// the toml crate shows the source line, and that line can be the password line.
fn parse(text: &str, path: &Path) -> Result<Settings> {
    toml::from_str(text).map_err(|e| {
        let at = e.span().map_or(String::new(), |r| {
            let before = &text[..r.start.min(text.len())];
            let line = before.matches('\n').count() + 1;
            let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
            format!(" at line {line}, column {column}")
        });
        // A serde message can hold the value after the first colon ("invalid type: integer `1`").
        let kind = e
            .message()
            .lines()
            .next()
            .unwrap_or("")
            .split(':')
            .next()
            .unwrap_or("");
        anyhow::anyhow!("cannot parse {}{at}: {}", path.display(), kind.trim())
    })
}

pub fn require_root() -> Result<()> {
    // SAFETY: geteuid has no arguments and cannot fail.
    if unsafe { libc::geteuid() } != 0 {
        bail!("lqosync: run with sudo");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EX: &str = include_str!("../settings.example.toml");

    fn router(role: Role, hotspot: Option<bool>) -> Router {
        Router {
            name: "R".into(),
            role,
            address: "10.0.0.1".into(),
            port: 8728,
            tls: false,
            tls_ca_file: None,
            username: "u".into(),
            password: "p".into(),
            pppoe: None,
            dhcp: None,
            hotspot,
            latitude: None,
            longitude: None,
        }
    }

    #[test]
    fn example_parses() {
        let s: Settings = toml::from_str(EX).unwrap();
        validate(&s).unwrap();
    }

    #[test]
    fn lqos_conf_defaults_to_etc_libreqos() {
        let s: Libreqos = toml::from_str("directory = \"/x\"").unwrap();
        assert_eq!(s.lqos_conf, "/etc/libreqos/lqos.conf");
    }

    #[test]
    fn unknown_notify_event_is_an_error() {
        let mut s: Settings = toml::from_str(EX).unwrap();
        s.telegram.notify.push("bogus".into());
        assert!(validate(&s).unwrap_err().to_string().contains("bogus"));
    }

    #[test]
    fn unknown_key_is_an_error() {
        let bad = EX.replace("keep_backups         = 20", "keep_backups = 20\nbogus = 1");
        assert!(toml::from_str::<Settings>(&bad).is_err());
    }

    #[test]
    fn minimal_file_works() {
        let s: Settings = toml::from_str(
            "[[router]]\nname='A'\nrole='core'\naddress='1.1.1.1'\nusername='u'\npassword='p'\n",
        )
        .unwrap();
        validate(&s).unwrap();
        assert_eq!(s.runtime.grace_seconds, 600);
    }

    #[test]
    fn role_defaults_and_switch() {
        let r = router(Role::Distribution, Some(false));
        assert_eq!(
            (r.sources().pppoe, r.sources().dhcp, r.sources().hotspot),
            (true, true, false)
        );
        let c = router(Role::Core, None);
        assert_eq!(
            (c.sources().pppoe, c.sources().dhcp, c.sources().hotspot),
            (false, false, false)
        );
    }

    #[test]
    fn two_core_routers_are_an_error() {
        let mut s: Settings = toml::from_str(EX).unwrap();
        let mut r = router(Role::Core, None);
        r.name = "Other".into();
        s.router.push(r);
        let e = validate(&s).unwrap_err().to_string();
        assert!(e.contains("only one router can have the role core"), "{e}");
    }

    #[test]
    fn duplicate_or_no_router_is_an_error() {
        let mut s: Settings = toml::from_str(EX).unwrap();
        s.router.push(router(Role::Distribution, None));
        s.router.push(router(Role::Distribution, None));
        assert!(validate(&s).unwrap_err().to_string().contains("twice"));
        s.router.clear();
        assert!(validate(&s).is_err());
    }

    #[test]
    fn bad_default_rate_is_an_error() {
        let mut s: Settings = toml::from_str(EX).unwrap();
        s.speed.pppoe_default = "fast".into();
        assert!(
            validate(&s)
                .unwrap_err()
                .to_string()
                .contains("pppoe_default")
        );
        let mut s: Settings = toml::from_str(EX).unwrap();
        s.capacity.dhcp_cap = "x".into();
        assert!(validate(&s).is_err());
        let mut s: Settings = toml::from_str(EX).unwrap();
        s.speed.rate_limit_order = "x".into();
        assert!(validate(&s).is_err());
        let mut s: Settings = toml::from_str(EX).unwrap();
        s.speed.profile_name_regex = "(".into();
        assert!(validate(&s).is_err());
    }

    #[test]
    fn unknown_speed_source_is_an_error() {
        let mut s: Settings = toml::from_str(EX).unwrap();
        s.speed.dhcp_sources = vec!["profile_name".into(), "default".into()];
        assert!(
            validate(&s)
                .unwrap_err()
                .to_string()
                .contains("unknown source")
        );
        let mut s: Settings = toml::from_str(EX).unwrap();
        s.speed.pppoe_sources.pop();
        assert!(validate(&s).unwrap_err().to_string().contains("must be"));
    }

    #[test]
    fn bad_coordinates_are_an_error() {
        for (lat, lon) in [
            (Some(91.0), Some(0.0)),
            (Some(0.0), Some(181.0)),
            (Some(1.0), None),
        ] {
            let mut s: Settings = toml::from_str(EX).unwrap();
            s.router[0].latitude = lat;
            s.router[0].longitude = lon;
            assert!(
                validate(&s).unwrap_err().to_string().contains("latitude"),
                "{lat:?} {lon:?}"
            );
        }
        let mut s: Settings = toml::from_str(EX).unwrap();
        s.router[0].latitude = None;
        s.router[0].longitude = None;
        validate(&s).unwrap();
    }

    #[test]
    fn bad_exclude_ip_is_an_error() {
        for bad in ["fe80::1", "10.0.0.0/33", "x"] {
            let mut s: Settings = toml::from_str(EX).unwrap();
            s.exclude.ips = vec![bad.into()];
            assert!(validate(&s).is_err(), "{bad}");
        }
        let mut s: Settings = toml::from_str(EX).unwrap();
        s.exclude.ips = vec!["10.0.0.1".into(), "10.0.5.0/24".into()];
        validate(&s).unwrap();
    }

    fn with_wan(f: impl FnOnce(&mut Settings)) -> Result<()> {
        let mut s: Settings = toml::from_str(EX).unwrap();
        f(&mut s);
        validate(&s)
    }

    #[test]
    fn example_wans_parse() {
        let s: Settings = toml::from_str(EX).unwrap();
        validate(&s).unwrap();
        assert_eq!(s.wan.len(), 2);
        assert_eq!(s.wan[1].netwatch, ["lqosync wan2 a", "lqosync wan2 b"]);
        assert_eq!(s.core().unwrap().name, "FSE-CORE");
        assert_eq!(s.failover.up_after_seconds, 120);
        assert!(!s.writer.enabled);
    }

    #[test]
    fn wan_needs_core_router() {
        let e = with_wan(|s| s.router.retain(|r| r.role != Role::Core)).unwrap_err();
        assert!(e.to_string().contains("core"), "{e}");
    }

    #[test]
    fn wan_list_must_start_with_via() {
        let e = with_wan(|s| s.wan[0].list = "WAN1".into()).unwrap_err();
        assert!(e.to_string().contains("via-"), "{e}");
    }

    #[test]
    fn wan_names_and_lists_unique() {
        assert!(with_wan(|s| s.wan[1].name = "WAN1".into()).is_err());
        assert!(with_wan(|s| s.wan[1].list = "via-WAN1".into()).is_err());
        assert!(with_wan(|s| s.wan.truncate(1)).is_err());
    }

    #[test]
    fn wan_fields_are_checked() {
        assert!(with_wan(|s| s.wan[0].capacity = "fast".into()).is_err());
        assert!(with_wan(|s| s.wan[0].capacity = "0M/0M".into()).is_err());
        assert!(with_wan(|s| s.wan[0].ranges.clear()).is_err());
        assert!(with_wan(|s| s.wan[0].interface.clear()).is_err());
        assert!(with_wan(|s| s.wan[0].netwatch.clear()).is_err());
        assert!(with_wan(|s| s.balance.tolerance_pct = 101.0).is_err());
        assert!(with_wan(|s| s.writer.max_removed_percent = -1.0).is_err());
    }

    #[test]
    fn old_wan_keys_are_an_error() {
        let old = "[[wan]]\nname='W'\nlist='via-W'\ncheck_target='1.1.1.1'\n";
        assert!(toml::from_str::<Settings>(old).is_err());
        assert!(toml::from_str::<Settings>("[failover]\ndown_after = 3\n").is_err());
    }

    #[test]
    fn wide_mode_is_refused() {
        assert!(check_mode(0, 0o100600, Path::new("/x")).is_ok());
        assert!(
            check_mode(0, 0o100644, Path::new("/x"))
                .unwrap_err()
                .to_string()
                .contains("0644")
        );
        assert!(check_mode(1000, 0o100600, Path::new("/x")).is_err());
    }

    #[test]
    fn load_refuses_a_user_owned_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.toml");
        std::fs::write(&p, EX).unwrap();
        // The test user is normally not root, so the owner check fires.
        if unsafe { libc::geteuid() } != 0 {
            assert!(load(&p).is_err());
        }
    }

    #[test]
    fn parse_error_does_not_show_the_password() {
        let path = Path::new("/x/settings.toml");
        let n = 1 + EX
            .lines()
            .position(|l| l.starts_with("password = \"CHANGE-ME\""))
            .unwrap();
        let at = format!("line {n}");
        for bad in ["password = \"s3cret-a", "password = 12345678"] {
            let text = EX.replacen("password = \"CHANGE-ME\"", bad, 1);
            let e = parse(&text, path).unwrap_err().to_string();
            assert!(!e.contains("s3cret") && !e.contains("12345678"), "{e}");
            assert!(e.contains(&at) && e.contains("column"), "{e}");
            assert!(e.starts_with("cannot parse /x/settings.toml"), "{e}");
        }
    }
}
