//! The core router: read WAN health and the owned list entries, write list entries.

use crate::routeros::{PRINT_TIMEOUT, ReadError, RosRow, RouterSession};
use crate::settings::Wan;
use std::collections::BTreeMap;
use std::net::Ipv4Addr;

const ADDRESS_LIST: &str = "/ip/firewall/address-list";
const OWNER: &str = "lqosync: ";

/// One entry that lqosync owns on the core router.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owned {
    pub id: String,
    pub list: String,
    pub address: Ipv4Addr,
    pub circuit: String,
    pub disabled: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CoreSnapshot {
    /// Interface name to running.
    pub running: BTreeMap<String, bool>,
    /// Netwatch comment to status (`up`, `down`, `unknown`).
    pub netwatch: BTreeMap<String, String>,
    /// Range list name to inclusive u32 ranges.
    pub ranges: BTreeMap<String, Vec<(u32, u32)>>,
    pub owned: Vec<Owned>,
    pub warnings: Vec<String>,
}

/// `a.b.c.d`, `a.b.c.d/n` or `a.b.c.d-e.f.g.h` as an inclusive u32 range.
pub fn parse_range(s: &str) -> Option<(u32, u32)> {
    let v4 = |t: &str| t.parse::<Ipv4Addr>().ok().map(u32::from);
    if let Some((lo, hi)) = s.split_once('-') {
        let (lo, hi) = (v4(lo)?, v4(hi)?);
        return (lo <= hi).then_some((lo, hi));
    }
    let (addr, bits) = match s.split_once('/') {
        Some((a, n)) => (a, n.parse::<u32>().ok().filter(|n| *n <= 32)?),
        None => (s, 32),
    };
    let mask = u32::MAX.checked_shl(32 - bits).unwrap_or(0);
    let lo = v4(addr)? & mask;
    Some((lo, lo | !mask))
}

/// A router call that stops after the per-command timeout.
async fn limited<T>(
    path: &str,
    f: impl Future<Output = Result<T, ReadError>>,
) -> Result<T, ReadError> {
    tokio::time::timeout(PRINT_TIMEOUT, f).await.map_err(|_| {
        ReadError::Timeout(format!(
            "{path} took more than {} s",
            PRINT_TIMEOUT.as_secs()
        ))
    })?
}

pub async fn read_core<S: RouterSession>(
    s: &mut S,
    wans: &[Wan],
) -> Result<CoreSnapshot, ReadError> {
    let get = |r: &RosRow, k: &str| r.get(k).cloned().unwrap_or_default();
    let mut snap = CoreSnapshot::default();
    for r in limited("/interface", s.print("/interface", "name,running")).await? {
        let name = get(&r, "name");
        if wans.iter().any(|w| w.interface == name) {
            let up = matches!(get(&r, "running").as_str(), "true" | "yes");
            snap.running.insert(name, up);
        }
    }
    let nw = "/tool/netwatch";
    for r in limited(nw, s.print(nw, "comment,status")).await? {
        let c = get(&r, "comment");
        if wans.iter().any(|w| w.netwatch.contains(&c)) {
            snap.netwatch.insert(c, get(&r, "status"));
        }
    }
    let props = ".id,list,address,comment,disabled,dynamic";
    // Only the WAN lists and the range lists: the router filters, so other large lists
    // (block lists, DNS lists) do not come over the API in each cycle.
    let mut lists: Vec<&str> = (wans.iter())
        .flat_map(|w| [w.list.as_str(), w.ranges.as_str()])
        .collect();
    lists.sort_unstable();
    lists.dedup();
    for r in limited(
        ADDRESS_LIST,
        s.print_where(ADDRESS_LIST, props, "list", &lists),
    )
    .await?
    {
        let list = get(&r, "list");
        let flag = |k: &str| matches!(get(&r, k).as_str(), "true" | "yes");
        let disabled = flag("disabled");
        if flag("dynamic") {
            continue;
        }
        if wans.iter().any(|w| w.ranges == list) {
            if disabled {
                continue;
            }
            match parse_range(&get(&r, "address")) {
                Some(range) => snap.ranges.entry(list).or_default().push(range),
                None => snap.warnings.push(format!(
                    "range list {list}: cannot parse {}",
                    get(&r, "address")
                )),
            }
        } else if wans.iter().any(|w| w.list == list) {
            let comment = get(&r, "comment");
            if let (Some(circuit), Ok(address)) = (
                comment.strip_prefix(OWNER),
                get(&r, "address").parse::<Ipv4Addr>(),
            ) {
                snap.owned.push(Owned {
                    id: get(&r, ".id"),
                    list,
                    address,
                    circuit: circuit.to_string(),
                    disabled,
                });
            }
        }
    }
    Ok(snap)
}

async fn run<S: RouterSession>(
    s: &mut S,
    op: &str,
    attrs: &[(&str, &str)],
) -> Result<(), ReadError> {
    let path = format!("{ADDRESS_LIST}/{op}");
    limited(&path, s.command(&path, attrs)).await.map(|_| ())
}

pub async fn add<S: RouterSession>(
    s: &mut S,
    list: &str,
    address: Ipv4Addr,
    comment: &str,
) -> Result<(), ReadError> {
    let address = address.to_string();
    run(
        s,
        "add",
        &[("list", list), ("address", &address), ("comment", comment)],
    )
    .await
}

pub async fn remove<S: RouterSession>(s: &mut S, id: &str) -> Result<(), ReadError> {
    run(s, "remove", &[(".id", id)]).await
}

pub async fn set<S: RouterSession>(
    s: &mut S,
    id: &str,
    list: Option<&str>,
    address: Option<Ipv4Addr>,
    enable: bool,
    comment: Option<&str>,
) -> Result<(), ReadError> {
    let address = address.map(|a| a.to_string());
    let mut attrs = vec![(".id", id)];
    if let Some(l) = list {
        attrs.push(("list", l));
    }
    if let Some(a) = &address {
        attrs.push(("address", a));
    }
    if enable {
        attrs.push(("disabled", "no"));
    }
    if let Some(c) = comment {
        attrs.push(("comment", c));
    }
    run(s, "set", &attrs).await
}

#[cfg(test)]
mod tests {
    use super::*;

    type Call = (String, Vec<(String, String)>);

    #[derive(Default)]
    struct Fake {
        tables: BTreeMap<String, Vec<RosRow>>,
        calls: Vec<Call>,
        /// The `print_where` calls: path, key and values.
        wheres: Vec<(String, String, Vec<String>)>,
    }
    impl RouterSession for Fake {
        async fn print(&mut self, path: &str, _p: &str) -> Result<Vec<RosRow>, ReadError> {
            Ok(self.tables.get(path).cloned().unwrap_or_default())
        }
        async fn print_where(
            &mut self,
            path: &str,
            _p: &str,
            key: &str,
            values: &[&str],
        ) -> Result<Vec<RosRow>, ReadError> {
            let v = values.iter().map(|s| s.to_string()).collect();
            self.wheres.push((path.into(), key.into(), v));
            let rows = self.tables.get(path).cloned().unwrap_or_default();
            Ok(rows
                .into_iter()
                .filter(|r| r.get(key).is_some_and(|x| values.contains(&x.as_str())))
                .collect())
        }
        async fn command(
            &mut self,
            path: &str,
            attrs: &[(&str, &str)],
        ) -> Result<Vec<RosRow>, ReadError> {
            let a = attrs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            self.calls.push((path.to_string(), a));
            Ok(vec![])
        }
    }

    fn row(kv: &[(&str, &str)]) -> RosRow {
        kv.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn wan() -> Wan {
        Wan {
            name: "WAN2".into(),
            list: "via-WAN2".into(),
            ranges: "WAN2-CUSTOMERS".into(),
            interface: "pppoe-out2".into(),
            netwatch: vec!["lqosync wan2 a".into()],
            capacity: "320M/320M".into(),
        }
    }

    fn ip(s: &str) -> u32 {
        s.parse::<Ipv4Addr>().unwrap().into()
    }

    #[test]
    fn parse_range_forms() {
        assert_eq!(
            parse_range("10.17.0.0/24"),
            Some((ip("10.17.0.0"), ip("10.17.0.255")))
        );
        assert_eq!(
            parse_range("10.0.100.222-10.0.100.232"),
            Some((ip("10.0.100.222"), ip("10.0.100.232")))
        );
        assert_eq!(
            parse_range("10.1.2.3"),
            Some((ip("10.1.2.3"), ip("10.1.2.3")))
        );
        assert_eq!(parse_range("0.0.0.0/0"), Some((0, u32::MAX)));
        assert_eq!(
            parse_range("10.1.2.3/32"),
            Some((ip("10.1.2.3"), ip("10.1.2.3")))
        );
        assert_eq!(parse_range("10.1.2.3/33"), None);
        assert_eq!(parse_range("nope"), None);
        assert_eq!(parse_range("10.0.0.5-10.0.0.1"), None);
    }

    #[tokio::test]
    async fn read_core_asks_the_router_only_for_the_wan_lists() {
        let mut f = Fake::default();
        let mut w1 = wan();
        w1.list = "via-WAN1".into();
        w1.ranges = "WAN1-CUSTOMERS".into();
        read_core(&mut f, &[w1, wan()]).await.unwrap();
        assert_eq!(
            f.wheres,
            [(
                ADDRESS_LIST.to_string(),
                "list".to_string(),
                ["WAN1-CUSTOMERS", "WAN2-CUSTOMERS", "via-WAN1", "via-WAN2"]
                    .map(String::from)
                    .to_vec()
            )]
        );
    }

    #[tokio::test]
    async fn read_core_keeps_only_relevant_rows() {
        let mut f = Fake::default();
        f.tables.insert(
            "/interface".into(),
            vec![
                row(&[("name", "pppoe-out2"), ("running", "true")]),
                row(&[("name", "ether1"), ("running", "true")]),
            ],
        );
        f.tables.insert(
            "/tool/netwatch".into(),
            vec![
                row(&[("comment", "lqosync wan2 a"), ("status", "down")]),
                row(&[("comment", "other"), ("status", "up")]),
            ],
        );
        f.tables.insert(
            "/ip/firewall/address-list".into(),
            vec![
                row(&[
                    (".id", "*1"),
                    ("list", "WAN2-CUSTOMERS"),
                    ("address", "10.17.0.0/24"),
                    ("disabled", "false"),
                ]),
                row(&[
                    (".id", "*2"),
                    ("list", "WAN2-CUSTOMERS"),
                    ("address", "10.18.0.0/24"),
                    ("disabled", "true"),
                ]),
                row(&[
                    (".id", "*3"),
                    ("list", "via-WAN2"),
                    ("address", "10.17.0.9"),
                    ("comment", "lqosync: C-1"),
                    ("disabled", "false"),
                ]),
                row(&[
                    (".id", "*6"),
                    ("list", "via-WAN2"),
                    ("address", "10.17.0.12"),
                    ("comment", "lqosync: C-3"),
                    ("dynamic", "true"),
                ]),
                row(&[
                    (".id", "*7"),
                    ("list", "WAN2-CUSTOMERS"),
                    ("address", "bad"),
                ]),
                row(&[
                    (".id", "*4"),
                    ("list", "via-WAN2"),
                    ("address", "10.17.0.10"),
                    ("comment", "manual"),
                ]),
                row(&[
                    (".id", "*5"),
                    ("list", "other"),
                    ("address", "10.17.0.11"),
                    ("comment", "lqosync: C-2"),
                ]),
            ],
        );
        let s = read_core(&mut f, &[wan()]).await.unwrap();
        assert_eq!(
            s.running,
            BTreeMap::from([("pppoe-out2".to_string(), true)])
        );
        assert_eq!(
            s.netwatch,
            BTreeMap::from([("lqosync wan2 a".to_string(), "down".to_string())])
        );
        assert_eq!(
            s.ranges,
            BTreeMap::from([(
                "WAN2-CUSTOMERS".to_string(),
                vec![(ip("10.17.0.0"), ip("10.17.0.255"))]
            )])
        );
        assert_eq!(
            s.warnings,
            vec!["range list WAN2-CUSTOMERS: cannot parse bad"]
        );
        assert_eq!(
            s.owned,
            vec![Owned {
                id: "*3".into(),
                list: "via-WAN2".into(),
                address: "10.17.0.9".parse().unwrap(),
                circuit: "C-1".into(),
                disabled: false
            }]
        );
    }

    #[tokio::test]
    async fn list_commands_send_exact_words() {
        let mut f = Fake::default();
        add(
            &mut f,
            "via-WAN2",
            "10.17.0.9".parse().unwrap(),
            "lqosync: C-1",
        )
        .await
        .unwrap();
        remove(&mut f, "*1").await.unwrap();
        set(&mut f, "*1", Some("via-WAN2"), None, false, None)
            .await
            .unwrap();
        set(
            &mut f,
            "*1",
            None,
            Some("10.0.0.2".parse().unwrap()),
            true,
            None,
        )
        .await
        .unwrap();
        set(&mut f, "*1", None, None, false, Some("lqosync: C-9"))
            .await
            .unwrap();
        let w = |p: &str, a: &[(&str, &str)]| -> Call {
            (
                p.to_string(),
                a.iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            )
        };
        assert_eq!(
            f.calls,
            vec![
                w(
                    "/ip/firewall/address-list/add",
                    &[
                        ("list", "via-WAN2"),
                        ("address", "10.17.0.9"),
                        ("comment", "lqosync: C-1")
                    ]
                ),
                w("/ip/firewall/address-list/remove", &[(".id", "*1")]),
                w(
                    "/ip/firewall/address-list/set",
                    &[(".id", "*1"), ("list", "via-WAN2")]
                ),
                w(
                    "/ip/firewall/address-list/set",
                    &[(".id", "*1"), ("address", "10.0.0.2"), ("disabled", "no")]
                ),
                w(
                    "/ip/firewall/address-list/set",
                    &[(".id", "*1"), ("comment", "lqosync: C-9")]
                ),
            ]
        );
    }
}
