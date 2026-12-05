//! Clients and groups from one router snapshot, with the exclusion rules.
use crate::routeros::{RosRow, Snapshot};
use crate::settings::{Exclude, Router, Settings};
use crate::speed::{Rate, SpeedParser, first_rate, parse_rate};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub enum Kind {
    Ppp,
    Dhcp,
    Hotspot,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Client {
    pub key: String,
    pub kind: Kind,
    pub router: String,
    pub circuit_name: String,
    pub device_name: String,
    pub mac: String,
    pub ipv4: String,
    pub comment: String,
    pub node: String,
    pub node_id: String,
    pub max: Rate,
    pub defaulted: bool,
}

pub struct Collected {
    pub clients: Vec<Client>,
    pub excluded: BTreeMap<String, usize>,
    pub warnings: Vec<String>,
}

pub fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Node ID: `lq3-` and 16 hex characters.
pub fn node_id(kind: &str, router: &str, key: &str) -> String {
    format!(
        "lq3-{:016x}",
        fnv1a64(format!("{kind}|{router}|{key}").as_bytes())
    )
}

/// A field value, trimmed. A missing field is an empty string.
fn f<'a>(row: &'a RosRow, key: &str) -> &'a str {
    row.get(key).map_or("", |v| v.trim())
}

fn flag_on(row: &RosRow, key: &str) -> bool {
    let v = f(row, key);
    v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes")
}

/// `*` matches any text. Case is ignored.
fn glob(pattern: &str, text: &str) -> bool {
    let (p, t) = (pattern.to_lowercase(), text.to_lowercase());
    let parts: Vec<&str> = p.split('*').collect();
    if parts.len() == 1 {
        return p == t;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !t.starts_with(first) || !t[first.len()..].ends_with(last) {
        return false;
    }
    let mut rest = &t[first.len()..t.len() - last.len()];
    for mid in &parts[1..parts.len() - 1] {
        match rest.find(mid) {
            Some(i) => rest = &rest[i + mid.len()..],
            None => return false,
        }
    }
    true
}

/// MAC text in the CSV form (upper case, colons), or None when it is not a MAC.
pub fn norm_mac(s: &str) -> Option<String> {
    let s = s.trim().to_ascii_uppercase().replace('-', ":");
    let ok = s.split(':').count() == 6
        && s.split(':')
            .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()));
    ok.then_some(s)
}

pub fn is_ipv4_net(s: &str) -> bool {
    parse_net(s).is_some()
}

/// IPv4 network and mask from "a.b.c.d" or "a.b.c.d/n". Other text gives None.
fn parse_net(s: &str) -> Option<(u32, u32)> {
    let (ip, bits) = s.trim().split_once('/').unwrap_or((s.trim(), "32"));
    let bits: u32 = bits.parse().ok().filter(|b| *b <= 32)?;
    let mask = if bits == 0 {
        0
    } else {
        u32::MAX << (32 - bits)
    };
    Some((
        u32::from(ip.parse::<std::net::Ipv4Addr>().ok()?) & mask,
        mask,
    ))
}

/// The first exclusion rule that matches a client, in the fixed rule order.
struct Facts<'a> {
    server: Option<&'a str>,
    ppp_profile: Option<&'a str>,
    hotspot_profile: Option<&'a str>,
    names: [&'a str; 2],
    ip: &'a str,
    mac: &'a str,
}

fn excluded_by(x: &Exclude, c: &Facts) -> Option<&'static str> {
    let any = |list: &[String], t: &str| list.iter().any(|p| glob(p, t));
    if c.server.is_some_and(|v| any(&x.dhcp_servers, v)) {
        return Some("dhcp_server");
    }
    if c.ppp_profile.is_some_and(|v| any(&x.ppp_profiles, v)) {
        return Some("ppp_profile");
    }
    if c.hotspot_profile
        .is_some_and(|v| any(&x.hotspot_profiles, v))
    {
        return Some("hotspot_profile");
    }
    if c.names.iter().any(|n| any(&x.names, n)) {
        return Some("name");
    }
    if let Ok(a) = c.ip.parse::<std::net::Ipv4Addr>() {
        let a = u32::from(a);
        if x.ips
            .iter()
            .filter_map(|i| parse_net(i))
            .any(|(n, m)| a & m == n)
        {
            return Some("ip");
        }
    }
    if !c.mac.is_empty() && any(&x.macs, c.mac) {
        return Some("mac");
    }
    None
}

/// Rate from the first source in the list that gives one. `defaulted` is true when `default` gave it.
fn pick(sources: &[String], default: &str, read: impl Fn(&str) -> Option<Rate>) -> (Rate, bool) {
    let list: Vec<&str> = sources.iter().map(String::as_str).collect();
    let got = first_rate(&list, |n| {
        if n == "default" {
            parse_rate(default)
        } else {
            read(n)
        }
    });
    match got {
        Some((r, i)) => (r, list[i] == "default"),
        // Validation makes the default parse; this keeps a list without `default` safe.
        None => (parse_rate(default).expect("default rate parses"), true),
    }
}

/// Rows by name. The first row with a name wins.
fn by_name(rows: &[RosRow]) -> BTreeMap<&str, &RosRow> {
    let mut m = BTreeMap::new();
    for r in rows {
        m.entry(f(r, "name")).or_insert(r);
    }
    m
}

pub fn collect(s: &Settings, r: &Router, snap: &Snapshot, p: &SpeedParser) -> Collected {
    let router = r.name.as_str();
    let src = r.sources();
    let sp = &s.speed;
    let mut out = Collected {
        clients: Vec::new(),
        excluded: BTreeMap::new(),
        warnings: Vec::new(),
    };
    let mut seen = HashSet::new();
    let warns = std::cell::RefCell::new(Vec::<String>::new());
    // A comment with a zero speed gives a warning; then the next source applies.
    let cmt = |text: &str, at: String| {
        let r = p.comment(text);
        if r.is_none() && p.zero_rate(text) {
            warns.borrow_mut().push(format!(
                "router {router}: {at}: comment \"{text}\" has a zero speed; the next speed source is used"
            ));
        }
        r
    };
    let mut push = |out: &mut Collected, c: Client, facts: Facts| {
        if !seen.insert(c.key.clone()) {
            return;
        }
        match excluded_by(&s.exclude, &facts) {
            Some(rule) => *out.excluded.entry(rule.to_string()).or_default() += 1,
            None => out.clients.push(c),
        }
    };

    if src.pppoe {
        let secrets = by_name(&snap.ppp_secret);
        let profiles = by_name(&snap.ppp_profile);
        for act in &snap.ppp_active {
            let user = f(act, "name");
            if user.is_empty() {
                continue;
            }
            let sec = secrets.get(user).copied();
            if sec.is_some_and(|x| flag_on(x, "disabled") || flag_on(x, "inactive")) {
                continue;
            }
            let profile = sec.map_or("default", |x| match f(x, "profile") {
                "" => "default",
                p => p,
            });
            let prof = profiles.get(profile).copied();
            let (max, defaulted) = pick(&sp.pppoe_sources, &sp.pppoe_default, |n| match n {
                "secret_comment" => {
                    sec.and_then(|x| cmt(f(x, "comment"), format!("PPP user {user} secret")))
                }
                "active_comment" => cmt(f(act, "comment"), format!("PPP user {user} active")),
                "profile_comment" => {
                    prof.and_then(|x| cmt(f(x, "comment"), format!("PPP profile {profile}")))
                }
                "profile_rate_limit" => prof.and_then(|x| p.rate_limit(f(x, "rate-limit"))),
                "profile_name" => prof.and_then(|_| p.profile_name(profile)),
                _ => None,
            });
            // An empty active caller-id falls back to the secret caller-id, as in lqosync3.
            let caller = match f(act, "caller-id") {
                "" => sec.map_or("", |x| f(x, "caller-id")),
                m => m,
            };
            let mac = norm_mac(caller).unwrap_or_default();
            let c = Client {
                key: format!("ppp:{user}"),
                kind: Kind::Ppp,
                router: router.into(),
                circuit_name: user.into(),
                device_name: user.into(),
                mac: mac.clone(),
                ipv4: f(act, "address").into(),
                comment: "PPP".into(),
                node: format!("{profile}-{router}"),
                node_id: node_id("ppp_plan", router, profile),
                max,
                defaulted,
            };
            let facts = Facts {
                server: None,
                ppp_profile: Some(profile),
                hotspot_profile: None,
                names: [user, user],
                ip: f(act, "address"),
                mac: &mac,
            };
            push(&mut out, c, facts);
        }
    }

    if src.dhcp {
        let servers = by_name(&snap.dhcp_server);
        for l in &snap.dhcp_lease {
            let ip = match f(l, "active-address") {
                "" => f(l, "address"),
                a => a,
            };
            let Some(mac) = norm_mac(f(l, "mac-address")) else {
                continue;
            };
            if f(l, "status") != "bound" || ip.is_empty() {
                continue;
            }
            let (server, host) = (f(l, "server"), f(l, "host-name"));
            if servers.get(server).is_some_and(|x| flag_on(x, "disabled")) {
                continue;
            }
            let key = mac.replace(':', "");
            let (max, defaulted) = pick(&sp.dhcp_sources, &sp.dhcp_default, |n| match n {
                "lease_comment" => cmt(f(l, "comment"), format!("DHCP lease {}", mac.as_str())),
                "server_comment" => servers
                    .get(server)
                    .and_then(|x| cmt(f(x, "comment"), format!("DHCP server {server}"))),
                _ => None,
            });
            let dev = if host.is_empty() { key.as_str() } else { host };
            let circuit = format!("DHCP-{dev}");
            let c = Client {
                key: format!("dhcp:{key}"),
                kind: Kind::Dhcp,
                router: router.into(),
                circuit_name: circuit.clone(),
                device_name: dev.into(),
                mac: mac.clone(),
                ipv4: ip.into(),
                comment: if host.is_empty() {
                    "DHCP".into()
                } else {
                    host.into()
                },
                node: format!("DHCP-{server}-{router}"),
                node_id: node_id("dhcp_site", router, server),
                max,
                defaulted,
            };
            let facts = Facts {
                server: Some(server),
                ppp_profile: None,
                hotspot_profile: None,
                names: [&circuit, dev],
                ip,
                mac: &mac,
            };
            push(&mut out, c, facts);
        }
    }

    if src.hotspot {
        let users = by_name(&snap.hotspot_user);
        let profiles = by_name(&snap.hotspot_profile);
        for a in &snap.hotspot_active {
            let user = f(a, "user");
            let mac = norm_mac(f(a, "mac-address")).unwrap_or_default();
            let mac_key = mac.replace(':', "");
            let who = if user.is_empty() {
                mac_key.as_str()
            } else {
                user
            };
            if who.is_empty() {
                continue;
            }
            let u = users.get(user).copied();
            let profile = u.map_or("", |x| f(x, "profile"));
            let (max, defaulted) = pick(&sp.hotspot_sources, &sp.hotspot_default, |n| match n {
                "user_comment" => {
                    u.and_then(|x| cmt(f(x, "comment"), format!("Hotspot user {user}")))
                }
                "user_profile_rate_limit" => profiles
                    .get(profile)
                    .filter(|_| !profile.is_empty())
                    .and_then(|x| p.rate_limit(f(x, "rate-limit"))),
                _ => None,
            });
            let circuit = format!("HS-{who}");
            let c = Client {
                key: format!("hs:{who}"),
                kind: Kind::Hotspot,
                router: router.into(),
                circuit_name: circuit.clone(),
                device_name: who.into(),
                mac: mac.clone(),
                ipv4: f(a, "address").into(),
                comment: "HS".into(),
                node: format!("HS-{router}"),
                node_id: node_id("hotspot", router, ""),
                max,
                defaulted,
            };
            let facts = Facts {
                server: None,
                ppp_profile: None,
                hotspot_profile: (!profile.is_empty()).then_some(profile),
                names: [&circuit, who],
                ip: f(a, "address"),
                mac: &mac,
            };
            push(&mut out, c, facts);
        }
    }
    let mut w = warns.into_inner();
    w.sort();
    w.dedup();
    out.warnings = w;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const EX: &str = include_str!("../settings.example.toml");

    fn row(kv: &[(&str, &str)]) -> RosRow {
        kv.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }
    fn run(s: &Settings, snap: &Snapshot) -> Collected {
        let p = SpeedParser::new(&s.speed).unwrap();
        collect(s, &s.router[0], snap, &p)
    }
    fn settings() -> Settings {
        let mut s: Settings = toml::from_str(EX).unwrap();
        s.router[0].name = "FSEHub-Distro".into();
        s.router[0].hotspot = Some(true);
        s
    }
    fn rate(down: f64, up: f64) -> Rate {
        Rate { down, up }
    }

    #[test]
    fn node_id_matches_lqosync3() {
        assert_eq!(
            node_id("dhcp_site", "FSEHub-Distro", "LAN"),
            "lq3-ad596f3fef4a18ec"
        );
    }

    #[test]
    fn ppp_client_uses_profile_node_and_chain() {
        let snap = Snapshot {
            ppp_secret: vec![row(&[
                ("name", "juan"),
                ("profile", "Tier-15M-WAN1"),
                ("comment", ""),
            ])],
            ppp_active: vec![row(&[
                ("name", "juan"),
                ("address", "10.0.0.9"),
                ("caller-id", "ca:97:06:c7:88:5c"),
            ])],
            ppp_profile: vec![row(&[("name", "Tier-15M-WAN1"), ("rate-limit", "5M/15M")])],
            ..Snapshot::default()
        };
        let c = run(&settings(), &snap).clients;
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].key, "ppp:juan");
        assert_eq!(c[0].max, rate(15.0, 5.0));
        assert!(!c[0].defaulted);
        assert_eq!(c[0].node, "Tier-15M-WAN1-FSEHub-Distro");
        assert_eq!(
            c[0].node_id,
            node_id("ppp_plan", "FSEHub-Distro", "Tier-15M-WAN1")
        );
        assert_eq!(c[0].mac, "CA:97:06:C7:88:5C");
        assert_eq!(c[0].ipv4, "10.0.0.9");
    }

    #[test]
    fn ppp_active_without_secret_uses_default_profile() {
        let snap = Snapshot {
            ppp_active: vec![row(&[("name", "x"), ("caller-id", "not a mac")])],
            ..Snapshot::default()
        };
        let c = run(&settings(), &snap).clients;
        assert_eq!(c[0].node, "default-FSEHub-Distro");
        assert!(c[0].defaulted);
        assert_eq!(c[0].mac, "");
    }

    #[test]
    fn dhcp_server_comment_gives_the_rate() {
        let snap = Snapshot {
            dhcp_server: vec![row(&[("name", "LAN"), ("comment", "50M/50M")])],
            dhcp_lease: vec![row(&[
                ("server", "LAN"),
                ("status", "bound"),
                ("mac-address", "aa:bb:cc:00:00:01"),
                ("address", "192.168.1.5"),
                ("comment", ""),
                ("host-name", "pc1"),
            ])],
            ..Snapshot::default()
        };
        let c = run(&settings(), &snap).clients;
        assert_eq!(c[0].max, rate(50.0, 50.0));
        assert!(!c[0].defaulted);
        assert_eq!(c[0].key, "dhcp:AABBCC000001");
        assert_eq!(c[0].circuit_name, "DHCP-pc1");
        assert_eq!(c[0].device_name, "pc1");
        assert_eq!(c[0].comment, "pc1");
        assert_eq!(c[0].node, "DHCP-LAN-FSEHub-Distro");
        assert_eq!(c[0].node_id, node_id("dhcp_site", "FSEHub-Distro", "LAN"));
        assert_eq!(c[0].mac, "AA:BB:CC:00:00:01");
    }

    #[test]
    fn unbound_and_addressless_leases_are_skipped() {
        let snap = Snapshot {
            dhcp_lease: vec![
                row(&[
                    ("server", "LAN"),
                    ("status", "waiting"),
                    ("mac-address", "aa:bb:cc:00:00:01"),
                    ("address", "1.1.1.1"),
                ]),
                row(&[
                    ("server", "LAN"),
                    ("status", "bound"),
                    ("mac-address", "aa:bb:cc:00:00:02"),
                ]),
            ],
            ..Snapshot::default()
        };
        assert!(run(&settings(), &snap).clients.is_empty());
    }

    #[test]
    fn hotspot_client_uses_user_profile_rate() {
        let snap = Snapshot {
            hotspot_active: vec![row(&[
                ("user", "ana"),
                ("address", "10.5.0.2"),
                ("mac-address", "aa:bb:cc:00:00:03"),
            ])],
            hotspot_user: vec![row(&[("name", "ana"), ("profile", "gold")])],
            hotspot_profile: vec![row(&[("name", "gold"), ("rate-limit", "2M/8M")])],
            ..Snapshot::default()
        };
        let c = run(&settings(), &snap).clients;
        assert_eq!(c[0].key, "hs:ana");
        assert_eq!(c[0].circuit_name, "HS-ana");
        assert_eq!(c[0].max, rate(8.0, 2.0));
        assert_eq!(c[0].node, "HS-FSEHub-Distro");
        assert_eq!(c[0].node_id, node_id("hotspot", "FSEHub-Distro", ""));
    }

    #[test]
    fn ppp_mac_falls_back_to_the_secret_caller_id() {
        let snap = Snapshot {
            ppp_secret: vec![row(&[("name", "m"), ("caller-id", "aa:bb:cc:00:00:01")])],
            ppp_active: vec![row(&[("name", "m"), ("caller-id", "")])],
            ..Snapshot::default()
        };
        assert_eq!(run(&settings(), &snap).clients[0].mac, "AA:BB:CC:00:00:01");
    }

    #[test]
    fn leases_of_a_disabled_server_are_skipped() {
        let lease = |server: &str, mac: &str| {
            row(&[
                ("server", server),
                ("status", "bound"),
                ("mac-address", mac),
                ("address", "192.168.1.5"),
            ])
        };
        let snap = Snapshot {
            dhcp_server: vec![
                row(&[("name", "OFF"), ("disabled", "true")]),
                row(&[("name", "LAN"), ("disabled", "false")]),
            ],
            dhcp_lease: vec![
                lease("OFF", "aa:bb:cc:00:00:01"),
                lease("LAN", "aa:bb:cc:00:00:02"),
            ],
            ..Snapshot::default()
        };
        let c = run(&settings(), &snap).clients;
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].key, "dhcp:AABBCC000002");
    }

    #[test]
    fn hotspot_without_user_uses_the_mac_key() {
        let snap = Snapshot {
            hotspot_active: vec![row(&[
                ("address", "10.5.0.3"),
                ("mac-address", "aa:bb:cc:dd:ee:ff"),
            ])],
            ..Snapshot::default()
        };
        let c = run(&settings(), &snap).clients;
        assert_eq!(c[0].key, "hs:AABBCCDDEEFF");
        assert_eq!(c[0].circuit_name, "HS-AABBCCDDEEFF");
        assert_eq!(c[0].device_name, "AABBCCDDEEFF");
        assert_eq!(c[0].mac, "AA:BB:CC:DD:EE:FF");
    }

    #[test]
    fn exclusions_count_by_rule() {
        let mut s = settings();
        s.exclude.ips = vec!["10.0.5.0/24".into()];
        s.exclude.macs = vec!["AA:BB:*".into()];
        let snap = Snapshot {
            ppp_secret: vec![
                row(&[("name", "a")]),
                row(&[("name", "b")]),
                row(&[("name", "c")]),
            ],
            ppp_active: vec![
                row(&[("name", "a"), ("address", "10.0.5.7")]),
                row(&[("name", "b"), ("caller-id", "AA:BB:CC:DD:EE:FF")]),
                row(&[("name", "c"), ("address", "10.0.6.7")]),
            ],
            ..Snapshot::default()
        };
        let out = run(&s, &snap);
        assert_eq!(out.clients.len(), 1);
        assert_eq!(
            out.excluded,
            BTreeMap::from([("ip".to_string(), 1), ("mac".to_string(), 1)])
        );
    }

    #[test]
    fn disabled_secret_is_skipped() {
        let snap = Snapshot {
            ppp_secret: vec![row(&[("name", "a"), ("disabled", "true")])],
            ppp_active: vec![row(&[("name", "a")])],
            ..Snapshot::default()
        };
        assert!(run(&settings(), &snap).clients.is_empty());
    }

    fn one_ppp(sec: &[(&str, &str)], prof: Vec<RosRow>) -> Snapshot {
        Snapshot {
            ppp_secret: vec![row(sec)],
            ppp_active: vec![row(&[("name", "u")])],
            ppp_profile: prof,
            ..Snapshot::default()
        }
    }
    fn dhcp_one(host: &str) -> Snapshot {
        Snapshot {
            dhcp_lease: vec![row(&[
                ("server", "LAN"),
                ("status", "bound"),
                ("mac-address", "aa:bb:cc:00:00:01"),
                ("address", "1.1.1.1"),
                ("host-name", host),
            ])],
            ..Snapshot::default()
        }
    }

    #[test]
    fn comments_follow_lqosync3() {
        let s = settings();
        assert_eq!(
            run(&s, &one_ppp(&[("name", "u")], vec![])).clients[0].comment,
            "PPP"
        );
        assert_eq!(run(&s, &dhcp_one("pc1")).clients[0].comment, "pc1");
        assert_eq!(run(&s, &dhcp_one("")).clients[0].comment, "DHCP");
        let hs = Snapshot {
            hotspot_active: vec![row(&[("user", "a")])],
            ..Snapshot::default()
        };
        assert_eq!(run(&s, &hs).clients[0].comment, "HS");
    }

    #[test]
    fn profile_name_needs_a_profile_row() {
        let s = settings();
        let sec = [("name", "u"), ("profile", "Tier-15M")];
        let c = run(&s, &one_ppp(&sec, vec![])).clients;
        assert!(c[0].defaulted);
        let c = run(&s, &one_ppp(&sec, vec![row(&[("name", "Tier-15M")])])).clients;
        assert_eq!(c[0].max, rate(15.0, 15.0));
    }

    #[test]
    fn inactive_secret_is_skipped() {
        let snap = one_ppp(&[("name", "u"), ("inactive", "true")], vec![]);
        assert!(run(&settings(), &snap).clients.is_empty());
    }

    #[test]
    fn zero_speed_comment_gives_a_warning() {
        let snap = one_ppp(&[("name", "u"), ("comment", "10M/0M")], vec![]);
        let out = run(&settings(), &snap);
        assert_eq!(out.clients.len(), 1);
        assert_eq!(out.warnings.len(), 1);
        assert!(out.warnings[0].contains("zero speed"), "{:?}", out.warnings);
    }

    fn ex(f: impl Fn(&mut Exclude)) -> Settings {
        let mut s = settings();
        f(&mut s.exclude);
        s
    }

    #[test]
    fn name_hotspot_profile_and_order() {
        let hs = Snapshot {
            hotspot_active: vec![row(&[("user", "ana")]), row(&[("user", "bob")])],
            hotspot_user: vec![
                row(&[("name", "ana"), ("profile", "Gold")]),
                row(&[("name", "bob")]),
            ],
            // A blank-name row must not match a user without a profile.
            hotspot_profile: vec![row(&[("name", ""), ("rate-limit", "2M/8M")])],
            ..Snapshot::default()
        };
        let s = ex(|x| x.hotspot_profiles = vec!["gold".into()]);
        let out = run(&s, &hs);
        assert_eq!(out.excluded["hotspot_profile"], 1);
        assert!(out.clients[0].defaulted && out.clients.len() == 1);
        let s = ex(|x| x.names = vec!["HS-b*".into()]);
        assert_eq!(run(&s, &hs).excluded["name"], 1);
        // Two rules match: only the first in order counts.
        let s = ex(|x| {
            x.hotspot_profiles = vec!["Gold".into()];
            x.names = vec!["ana".into()];
        });
        let out = run(&s, &hs);
        assert_eq!(out.excluded.get("name"), None);
        assert_eq!(out.excluded["hotspot_profile"], 1);
    }

    #[test]
    fn glob_and_nets() {
        assert!(
            glob("a*c*e", "ABcXXE") && !glob("a*c*e", "abde") && glob("*", "") && glob("Ab", "aB")
        );
        let ip = |n: &str, a: &str| {
            parse_net(n).is_some_and(|(net, m)| {
                u32::from(a.parse::<std::net::Ipv4Addr>().unwrap()) & m == net
            })
        };
        assert!(
            ip("0.0.0.0/0", "9.9.9.9")
                && ip("1.2.3.4/32", "1.2.3.4")
                && !ip("1.2.3.4/32", "1.2.3.5")
                && ip("1.2.3.4", "1.2.3.4")
        );
        assert!(parse_net("::1").is_none() && parse_net("1.2.3.4/33").is_none());
    }
}
