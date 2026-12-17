//! Journal lines as types. A type holds counts, router names and WAN names. Only `Client`
//! holds a subscriber: its name, address and MAC. The page is behind Cloudflare Access.
//! The page shows text that comes from these types, so other subscriber data cannot pass.

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Proof {
    Ok,
    Waiting,
    Failed,
    NotNeeded,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Read {
    Online { ppp: u32, dhcp: u32, hs: u32 },
    Offline,
    NotRead,
}

/// A client that lqosync added or removed.
#[derive(Debug, Clone, PartialEq)]
pub struct Client {
    pub added: bool,
    pub name: String,
    pub ip: String,
    pub mac: String,
    pub wan: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Start,
    Cycle {
        routers: Vec<(String, Read)>,
        devices: u32,
        nodes: u32,
        changed: bool,
    },
    Router(String),
    Changes {
        added: u32,
        updated: u32,
        removed: u32,
    },
    Client(Client),
    /// Clients that lqosync did not put in the journal, after the first 50.
    ClientsMore(u32),
    Write,
    Proof {
        control: Proof,
        data: Proof,
    },
    /// A new entry in the list of this WAN.
    WanTo(String),
    /// A client that goes from its WAN to this one. Its open connections start again.
    WanMove(String),
    WanRemove,
    /// A change of an entry that stays in its list.
    WanEdit,
    Written(u32),
    Held(u32),
    WriterError(&'static str),
    WanDown {
        wan: String,
        moved: u32,
        to: Vec<String>,
    },
    AllDown,
    WanUp {
        wan: String,
        moved: u32,
    },
    HealthUnknown(String),
    SameAddress,
    DefaultSpeed(u32),
    OtherWarning,
    TelegramFail,
    CycleError,
}

fn num(s: &str) -> Option<u32> {
    let d: &str = s.trim_start();
    let end = d.find(|c: char| !c.is_ascii_digit()).unwrap_or(d.len());
    d[..end].parse().ok()
}

fn after(s: &str, key: &str) -> Option<u32> {
    num(s.split_once(key)?.1)
}

/// A short reason without the text of the error, because that text can hold an address.
fn reason(e: &str) -> &'static str {
    let e = e.to_lowercase();
    if e.contains("writes not done") {
        "the core router refused some entries"
    } else if e.contains("unreachable") || e.contains("refused") {
        "the core router is not reachable"
    } else if e.contains("took more than") || e.contains("timeout") || e.contains("timed out") {
        "the core router did not answer in time"
    } else if e.contains("login") {
        "the login to the core router failed"
    } else {
        "the core router gave an error"
    }
}

fn proof(s: &str) -> Proof {
    if s.starts_with("ok") {
        Proof::Ok
    } else if s.starts_with("waiting") {
        Proof::Waiting
    } else if s.starts_with("failed") {
        Proof::Failed
    } else {
        Proof::NotNeeded
    }
}

fn cycle(b: &str) -> Option<Line> {
    // The routers come first. Their names have no comma, but the counts in brackets have.
    let head = &b[..b.find(" devices, ")?];
    let (routers, devices) = head.rsplit_once(", ").unwrap_or(("", head));
    let mut list = Vec::new();
    let mut rest = routers;
    while !rest.is_empty() {
        let end = match (rest.find('('), rest.find(", ")) {
            (Some(p), Some(c)) if p < c => p + rest[p..].find(')')? + 1,
            (_, Some(c)) => c,
            (_, None) => rest.len(),
        };
        let one = &rest[..end];
        if let Some((name, counts)) = one.split_once(" online (") {
            list.push((
                name.to_string(),
                Read::Online {
                    ppp: after(counts, "PPP ")?,
                    dhcp: after(counts, "DHCP ")?,
                    hs: after(counts, "HS ")?,
                },
            ));
        } else if let Some(name) = one.strip_suffix(" offline") {
            list.push((name.to_string(), Read::Offline));
        } else if let Some(name) = one.strip_suffix(" not read") {
            list.push((name.to_string(), Read::NotRead));
        }
        rest = rest[end..].trim_start_matches(", ");
    }
    Some(Line::Cycle {
        routers: list,
        devices: num(devices)?,
        nodes: after(b, " devices, ")?,
        changed: b.contains(", changed, "),
    })
}

fn wan(b: &str) -> Line {
    let list = |s: &str| {
        s.split_whitespace()
            .find_map(|w| w.strip_prefix("via-"))
            .map(str::to_string)
    };
    if b.starts_with("remove ") {
        return Line::WanRemove;
    }
    if b.starts_with("add ") {
        return list(b).map_or(Line::WanEdit, Line::WanTo);
    }
    if b.starts_with("move ") {
        return list(b).map_or(Line::WanEdit, Line::WanMove);
    }
    Line::WanEdit
}

fn event(b: &str) -> Option<Line> {
    if b.starts_with("all WANs down") {
        return Some(Line::AllDown);
    }
    if let Some((wan, r)) = b.split_once(" down: ") {
        let to = r
            .split_once(" moved to ")
            .map(|(_, t)| t.split(", ").map(str::to_string).collect())
            .unwrap_or_default();
        return Some(Line::WanDown {
            wan: wan.into(),
            moved: num(r).unwrap_or(0),
            to,
        });
    }
    let (wan, r) = b.split_once(" up: ")?;
    Some(Line::WanUp {
        wan: wan.into(),
        moved: num(r)?,
    })
}

fn warning(b: &str) -> Line {
    if let Some(w) = b
        .strip_prefix("WAN ")
        .and_then(|x| x.split_once(": health unknown"))
    {
        Line::HealthUnknown(w.0.into())
    } else if b.starts_with("duplicate IPv4") || b.contains("also used by another client") {
        Line::SameAddress
    } else if b.ends_with("clients use the default speed") {
        num(b).map_or(Line::OtherWarning, Line::DefaultSpeed)
    } else {
        Line::OtherWarning
    }
}

/// `None`: the line is not known. It is dropped.
pub fn parse(msg: &str) -> Option<Line> {
    let (key, b) = msg.split_once(": ")?;
    Some(match key {
        "start" => Line::Start,
        "cycle" => cycle(b)?,
        "changes" => Line::Changes {
            added: after(b, "added ")?,
            updated: after(b, "updated ")?,
            removed: after(b, "removed ")?,
        },
        "client added" | "client removed" => {
            // The name can have `, `: split from the end.
            let mut f = b.rsplitn(4, ", ");
            let (wan, mac, ip) = (f.next()?, f.next()?, f.next()?);
            Line::Client(Client {
                added: key == "client added",
                name: f.next()?.into(),
                ip: ip.into(),
                mac: mac.into(),
                wan: wan.into(),
            })
        }
        "client" => Line::ClientsMore(num(b)?),
        "write" => Line::Write,
        "proof" => {
            let (c, d) = b.split_once(", dataplane ")?;
            Line::Proof {
                control: proof(c.strip_prefix("control plane ")?),
                data: proof(d),
            }
        }
        "wan" => wan(b),
        "wan writer" => match b.split_once(' ') {
            Some(("written", n)) => Line::Written(num(n)?),
            Some(("held:", n)) => Line::Held(num(n)?),
            Some(("error:", e)) => Line::WriterError(reason(e)),
            _ => return None,
        },
        "wan event" => event(b)?,
        "warning" => warning(b),
        "lqosync" if b.starts_with("telegram ") => Line::TelegramFail,
        "lqosync" if b.starts_with("cycle error") => Line::CycleError,
        k => Line::Router(k.strip_prefix("router ")?.to_string()),
    })
}

impl std::fmt::Display for Proof {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Proof::Ok => "ok",
            Proof::Waiting => "waiting",
            Proof::Failed => "failed",
            Proof::NotNeeded => "not needed",
        })
    }
}

/// The journal line again, without names of subscribers and without addresses.
impl std::fmt::Display for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Line::Start => write!(f, "start"),
            Line::Cycle {
                routers,
                devices,
                nodes,
                changed,
            } => {
                write!(f, "cycle: ")?;
                for (n, r) in routers {
                    match r {
                        Read::Online { ppp, dhcp, hs } => {
                            write!(f, "{n} online (PPP {ppp}, DHCP {dhcp}, HS {hs}), ")?
                        }
                        Read::Offline => write!(f, "{n} offline, ")?,
                        Read::NotRead => write!(f, "{n} not read, ")?,
                    }
                }
                let c = if *changed { "changed" } else { "no change" };
                write!(f, "{devices} devices, {nodes} nodes, {c}")
            }
            Line::Router(n) => write!(f, "router {n}: no good answer"),
            Line::Changes {
                added,
                updated,
                removed,
            } => write!(
                f,
                "changes: added {added}, updated {updated}, removed {removed}"
            ),
            Line::Client(c) => write!(
                f,
                "client {}: {}, {}, {}, {}",
                if c.added { "added" } else { "removed" },
                c.name,
                c.ip,
                c.mac,
                c.wan
            ),
            Line::ClientsMore(n) => write!(f, "client: {n} more not shown"),
            Line::Write => write!(f, "write: new files, import requested"),
            Line::Proof { control, data } => {
                write!(f, "proof: control plane {control}, dataplane {data}")
            }
            Line::WanTo(l) => write!(f, "wan: 1 entry to via-{l}"),
            Line::WanMove(l) => write!(f, "wan: 1 client moved to via-{l}"),
            Line::WanRemove => write!(f, "wan: 1 entry removed"),
            Line::WanEdit => write!(f, "wan: 1 entry changed"),
            Line::Written(n) => write!(f, "wan writer: written {n}"),
            Line::Held(n) => write!(f, "wan writer: held: {n} removals (other changes written)"),
            Line::WriterError(e) => write!(f, "wan writer: error: {e}"),
            Line::WanDown { wan, moved, to } if to.is_empty() => {
                write!(f, "wan event: {wan} down: {moved} clients moved")
            }
            Line::WanDown { wan, moved, to } => write!(
                f,
                "wan event: {wan} down: {moved} clients moved to {}",
                to.join(", ")
            ),
            Line::AllDown => write!(f, "wan event: all WANs down: no client moved"),
            Line::WanUp { wan, moved } => {
                write!(f, "wan event: {wan} up: {moved} clients moved back")
            }
            Line::HealthUnknown(w) => write!(f, "warning: {w}: health unknown"),
            Line::SameAddress => write!(f, "warning: 2 devices have the same address"),
            Line::DefaultSpeed(n) => write!(f, "warning: {n} clients use the default speed"),
            Line::OtherWarning => write!(f, "warning: read the journal on the box"),
            Line::TelegramFail => write!(f, "telegram: send failed"),
            Line::CycleError => write!(f, "cycle error: read the journal on the box"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lqosync::cycle::{Check, CycleReport, RouterReport};
    use lqosync::settings::Role;

    fn router(name: &str, read: bool, online: bool) -> RouterReport {
        RouterReport {
            name: name.into(),
            role: Role::Distribution,
            read,
            online,
            ppp: 21,
            dhcp: 4,
            hotspot: 0,
            error: (read && !online).then(|| "timeout: 10.1.2.3 took more than 5 s".into()),
        }
    }

    /// Every kind of line from the real writer, with names and addresses in it.
    fn report() -> CycleReport {
        let mut r = CycleReport {
            routers: vec![
                router("Distro", true, true),
                router("Tower2", true, false),
                router("Core", false, false),
            ],
            devices: 25,
            nodes: 4,
            changed: true,
            control_plane: Check::Ok,
            dataplane: Check::Waiting { since: 1 },
            warnings: vec![
                "duplicate IPv4 10.0.0.9: row JuanCruz dropped, ppp:MariaCruz owns it".into(),
                "2 clients use the default speed".into(),
                "router Distro: DHCP lease AA:BB:CC:00:00:01: comment \"JuanCruz\" has a zero speed"
                    .into(),
            ],
            ..Default::default()
        };
        r.summary.added = vec!["JuanCruz".into(), "MariaCruz".into()];
        r.summary.removed = vec!["PedroCruz".into()];
        let client = |added, name: &str, wan: &str| lqosync::cycle::ClientChange {
            added,
            name: name.into(),
            circuit: "TEST0005".into(),
            ipv4: "10.0.0.1".into(),
            mac: "AA:BB:CC:00:00:01".into(),
            wan: wan.into(),
        };
        r.clients = vec![
            client(true, "Cruz, Juan", "WAN2"),
            client(false, "PedroCruz", ""),
        ];
        r.wans.writer = "held: 8 removals (other changes written)".into();
        r.wans.changes = vec![
            "add 10.0.0.1 via-WAN2 (TEST0005)".into(),
            "move 10.0.0.2 to via-WAN1 (TEST0003)".into(),
            "remove 10.0.0.3".into(),
            "circuit 10.0.0.4 TEST0004 -> TEST0002".into(),
            "address 10.0.0.5 -> 10.0.0.6 (TEST0001)".into(),
            "replace 10.0.0.7 -> 10.0.0.8 in via-WAN1 (TEST0003)".into(),
        ];
        r.wans.events = vec![
            "WAN1 down: 13 clients moved to WAN2".into(),
            "WAN2 down: no client moved".into(),
            "all WANs down: no client moved".into(),
            "WAN1 up: 13 clients moved back".into(),
        ];
        r.wans.warnings = vec!["WAN WAN1: health unknown: no netwatch entry up or down".into()];
        r
    }

    #[test]
    fn every_line_of_the_real_writer_is_known() {
        let lines = lqosync::journal::cycle_lines(&report(), 20, true, &mut Default::default());
        for l in &lines {
            assert!(parse(l).is_some(), "not known: {l}");
        }
        let got: Vec<Line> = lines.iter().filter_map(|l| parse(l)).collect();
        assert_eq!(
            got[0],
            Line::Cycle {
                routers: vec![
                    (
                        "Distro".into(),
                        Read::Online {
                            ppp: 21,
                            dhcp: 4,
                            hs: 0
                        }
                    ),
                    ("Tower2".into(), Read::Offline),
                    ("Core".into(), Read::NotRead)
                ],
                devices: 25,
                nodes: 4,
                changed: true
            }
        );
        assert_eq!(
            parse("client: 3 more not shown"),
            Some(Line::ClientsMore(3))
        );
        // A client line comes back as the same text.
        let clients: Vec<&String> = lines.iter().filter(|l| l.starts_with("client ")).collect();
        assert_eq!(clients.len(), 2);
        for l in clients {
            assert_eq!(&parse(l).unwrap().to_string(), l);
        }
        let client = |added, name: &str, wan: &str| {
            Line::Client(Client {
                added,
                name: name.into(),
                ip: "10.0.0.1".into(),
                mac: "AA:BB:CC:00:00:01".into(),
                wan: wan.into(),
            })
        };
        for want in [
            client(true, "Cruz, Juan", "WAN2"),
            client(false, "PedroCruz", "-"),
            Line::Router("Tower2".into()),
            Line::Changes {
                added: 2,
                updated: 0,
                removed: 1,
            },
            Line::Write,
            Line::Proof {
                control: Proof::Ok,
                data: Proof::Waiting,
            },
            Line::WanTo("WAN2".into()),
            Line::WanMove("WAN1".into()),
            Line::WanRemove,
            Line::WanEdit,
            Line::Held(8),
            Line::WanDown {
                wan: "WAN1".into(),
                moved: 13,
                to: vec!["WAN2".into()],
            },
            Line::WanDown {
                wan: "WAN2".into(),
                moved: 0,
                to: vec![],
            },
            Line::AllDown,
            Line::WanUp {
                wan: "WAN1".into(),
                moved: 13,
            },
            Line::HealthUnknown("WAN1".into()),
            Line::SameAddress,
            Line::DefaultSpeed(2),
            Line::OtherWarning,
        ] {
            assert!(got.contains(&want), "missing {want:?}");
        }
    }

    #[test]
    fn no_name_and_no_address_passes() {
        let mut lines = lqosync::journal::cycle_lines(&report(), 20, true, &mut Default::default());
        lines.extend(
            [
                "wan writer: error: unreachable: 10.1.2.3:8729: Network is unreachable",
                "wan writer: error: 2 of 22 writes not done; first error: entry 10.0.0.9 JuanCruz",
                "lqosync: telegram start: Telegram send timed out",
                "lqosync: cycle error: read /home/JuanCruz: 10.0.0.9",
                "something new: JuanCruz 10.0.0.9",
            ]
            .map(String::from),
        );
        for l in lines {
            let Some(p) = parse(&l) else { continue };
            // The only line that shows a subscriber, on purpose.
            if matches!(p, Line::Client(_)) {
                continue;
            }
            let text = format!("{p} {p:?}");
            for bad in [
                "Cruz", "10.", "AA:BB", "TEST0003", "TEST0005", "TEST0004", "8729",
            ] {
                assert!(!text.contains(bad), "{bad} passes in {text}");
            }
        }
    }
}
