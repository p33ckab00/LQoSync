//! Activity lines for the systemd journal: one line for each event of a cycle.
use crate::cycle::{Check, ClientChange, CycleReport};
use crate::settings::Settings;
use std::collections::BTreeSet;

/// Names shown in one line before `… N more`.
const MAX_NAMES: usize = 5;
/// `client` lines in one cycle. A first run can add all clients.
const MAX_CLIENTS: usize = 50;

/// `client added: <name>, <IPv4>, <MAC>, <WAN>`. The name can have `, `, so readers split from the end.
fn client_line(c: &ClientChange) -> String {
    let dash = |s: &str| {
        if s.is_empty() {
            "-".to_string()
        } else {
            s.to_string()
        }
    };
    format!(
        "client {}: {}, {}, {}, {}",
        if c.added { "added" } else { "removed" },
        dash(&c.name),
        dash(&c.ipv4),
        dash(&c.mac),
        dash(&c.wan)
    )
}

/// The line at the start of `run`.
pub fn start_line(s: &Settings) -> String {
    let on = |b: bool| if b { "on" } else { "off" };
    format!(
        "start: {} routers, {} WANs, writer {}, telegram {}, {}",
        s.router.len(),
        s.wan.len(),
        on(s.writer.enabled),
        on(s.telegram.enabled),
        if s.runtime.log_every_cycle {
            "every cycle logged"
        } else {
            "only events logged"
        }
    )
}

fn names(n: &[String]) -> String {
    if n.is_empty() {
        return "0".into();
    }
    let mut shown: Vec<&str> = n.iter().take(MAX_NAMES).map(String::as_str).collect();
    let more = format!("… {} more", n.len().saturating_sub(MAX_NAMES));
    if n.len() > MAX_NAMES {
        shown.push(&more);
    }
    format!("{} ({})", n.len(), shown.join(", "))
}

fn check(c: &Check) -> Option<String> {
    match c {
        Check::Ok => Some("ok".into()),
        Check::Waiting { .. } => Some("waiting".into()),
        Check::Failed(e) => Some(format!("failed: {e}")),
        Check::NotNeeded => None,
    }
}

/// The activity lines of one cycle. `every`: also a `cycle:` line when nothing happened.
/// `seen`: the warnings of the last cycle; a warning shows again only after it went away.
pub fn cycle_lines(
    r: &CycleReport,
    wait: u64,
    every: bool,
    seen: &mut BTreeSet<String>,
) -> Vec<String> {
    let mut out = Vec::new();
    if every {
        let routers: Vec<String> = r
            .routers
            .iter()
            .map(|x| match (x.read, x.online) {
                (false, _) => format!("{} not read", x.name),
                (true, true) => format!(
                    "{} online (PPP {}, DHCP {}, HS {})",
                    x.name, x.ppp, x.dhcp, x.hotspot
                ),
                (true, false) => format!("{} offline", x.name),
            })
            .collect();
        out.push(format!(
            "cycle: {}, {} devices, {} nodes, {}, next in {wait} s",
            routers.join(", "),
            r.devices,
            r.nodes,
            if r.changed { "changed" } else { "no change" }
        ));
    }
    for x in &r.routers {
        if let Some(e) = &x.error {
            out.push(format!("router {}: {e}", x.name));
        }
    }
    if r.changed {
        out.push(format!(
            "changes: added {}, updated {}, removed {}",
            names(&r.summary.added),
            names(&r.summary.updated),
            names(&r.summary.removed)
        ));
        out.extend(r.clients.iter().take(MAX_CLIENTS).map(client_line));
        if r.clients.len() > MAX_CLIENTS {
            out.push(format!(
                "client: {} more not shown",
                r.clients.len() - MAX_CLIENTS
            ));
        }
        out.push(
            "write: network.json, ShapedDevices.csv and libreqos_network.json, import requested"
                .into(),
        );
    }
    let (cp, dp) = (check(&r.control_plane), check(&r.dataplane));
    if cp.is_some() || dp.is_some() {
        out.push(format!(
            "proof: control plane {}, dataplane {}",
            cp.as_deref().unwrap_or("not needed"),
            dp.as_deref().unwrap_or("not needed")
        ));
    }
    // A writer that is off plans the same changes each cycle: they are not news.
    let w = &r.wans.writer;
    let wrote = w.starts_with("written") || w.starts_with("held");
    if wrote {
        out.extend(r.wans.changes.iter().map(|c| format!("wan: {c}")));
    }
    if (wrote && !r.wans.changes.is_empty()) || w.starts_with("error") || w.starts_with("held") {
        out.push(format!("wan writer: {w}"));
    }
    out.extend(r.wans.events.iter().map(|e| format!("wan event: {e}")));
    let now: BTreeSet<String> = r.warnings.iter().chain(&r.wans.warnings).cloned().collect();
    out.extend(now.difference(seen).map(|w| format!("warning: {w}")));
    *seen = now;
    out
}

/// The line with its systemd priority prefix: `<3>` error, `<4>` warning, `<6>` info.
/// systemd reads the prefix (`SyslogLevelPrefix=yes` is the default) and removes it.
pub fn with_priority(line: &str) -> String {
    let p = if line.starts_with("wan writer: error")
        || (line.starts_with("proof:") && line.contains(" failed: "))
    {
        3
    } else if line.starts_with("warning:")
        || line.starts_with("router ")
        || line.starts_with("wan event:")
        || line.starts_with("wan writer: held")
    {
        4
    } else {
        6
    };
    format!("<{p}>{line}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cycle::RouterReport;
    use crate::settings::Role;
    use crate::wanstep::WanReport;

    fn router(name: &str, online: bool) -> RouterReport {
        RouterReport {
            name: name.into(),
            role: Role::Distribution,
            read: true,
            online,
            ppp: 23,
            dhcp: 6,
            hotspot: 0,
            error: (!online).then(|| "timeout: no answer".into()),
        }
    }

    fn quiet() -> CycleReport {
        CycleReport {
            routers: vec![router("FSEHub-Distro", true)],
            devices: 29,
            nodes: 4,
            wans: WanReport {
                writer: "written 0".into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn quiet_cycle_gives_one_line_or_none() {
        let mut seen = BTreeSet::new();
        let l = cycle_lines(&quiet(), 120, true, &mut seen);
        assert_eq!(
            l,
            [
                "cycle: FSEHub-Distro online (PPP 23, DHCP 6, HS 0), 29 devices, 4 nodes, no change, next in 120 s"
            ]
        );
        assert!(cycle_lines(&quiet(), 120, false, &mut seen).is_empty());
    }

    #[test]
    fn change_write_and_proof_lines() {
        let mut r = quiet();
        r.changed = true;
        r.summary.added = vec!["DHCP-phone2".into()];
        r.summary.removed = vec!["DHCP-old".into()];
        r.control_plane = Check::Waiting { since: 1 };
        r.dataplane = Check::Ok;
        let l = cycle_lines(&r, 20, false, &mut BTreeSet::new());
        assert_eq!(
            l,
            [
                "changes: added 1 (DHCP-phone2), updated 0, removed 1 (DHCP-old)",
                "write: network.json, ShapedDevices.csv and libreqos_network.json, import requested",
                "proof: control plane waiting, dataplane ok",
            ]
        );
    }

    #[test]
    fn a_line_for_each_added_or_removed_client() {
        let mut r = quiet();
        r.changed = true;
        r.summary.added = vec!["DHCP-pc1".into()];
        r.summary.removed = vec!["PPP, Old".into()];
        let client = |added, name: &str, wan: &str| ClientChange {
            added,
            name: name.into(),
            circuit: "C1".into(),
            ipv4: "10.0.0.2".into(),
            mac: "AA:BB:CC:DD:EE:01".into(),
            wan: wan.into(),
        };
        r.clients = vec![
            client(true, "DHCP-pc1", "WAN1"),
            client(false, "PPP, Old", ""),
        ];
        let l = cycle_lines(&r, 20, false, &mut BTreeSet::new());
        assert_eq!(
            &l[1..3],
            [
                "client added: DHCP-pc1, 10.0.0.2, AA:BB:CC:DD:EE:01, WAN1",
                "client removed: PPP, Old, 10.0.0.2, AA:BB:CC:DD:EE:01, -",
            ]
        );
        r.clients = (0..MAX_CLIENTS + 3)
            .map(|_| client(true, "C", "WAN1"))
            .collect();
        let l = cycle_lines(&r, 20, false, &mut BTreeSet::new());
        assert_eq!(
            l.iter().filter(|x| x.starts_with("client added: ")).count(),
            MAX_CLIENTS
        );
        assert!(l.contains(&"client: 3 more not shown".to_string()), "{l:?}");
    }

    #[test]
    fn wan_lines_and_events() {
        let mut r = quiet();
        r.wans.changes = vec!["add 10.17.0.20 via-WAN2 (C1)".into()];
        r.wans.writer = "written 1".into();
        r.wans.events = vec!["WAN1 down: 13 clients moved to WAN2".into()];
        let l = cycle_lines(&r, 20, false, &mut BTreeSet::new());
        assert_eq!(
            l,
            [
                "wan: add 10.17.0.20 via-WAN2 (C1)",
                "wan writer: written 1",
                "wan event: WAN1 down: 13 clients moved to WAN2",
            ]
        );
    }

    #[test]
    fn held_or_error_writer_shows_without_changes() {
        let mut r = quiet();
        r.wans.writer = "error: unreachable: refused".into();
        let l = cycle_lines(&r, 20, false, &mut BTreeSet::new());
        assert_eq!(l, ["wan writer: error: unreachable: refused"]);
    }

    #[test]
    fn warnings_show_once_until_they_go_away() {
        let mut seen = BTreeSet::new();
        let mut r = quiet();
        r.warnings = vec!["2 clients use the default speed".into()];
        assert_eq!(
            cycle_lines(&r, 120, false, &mut seen),
            ["warning: 2 clients use the default speed"]
        );
        assert!(cycle_lines(&r, 120, false, &mut seen).is_empty());
        assert!(cycle_lines(&quiet(), 120, false, &mut seen).is_empty());
        assert_eq!(cycle_lines(&r, 120, false, &mut seen).len(), 1);
    }

    #[test]
    fn offline_router_and_not_read_core() {
        let mut r = quiet();
        r.routers.push(router("Tower2", false));
        r.routers.push(RouterReport {
            read: false,
            role: Role::Core,
            ..router("FSE-CORE", false)
        });
        let l = cycle_lines(&r, 120, true, &mut BTreeSet::new());
        assert_eq!(
            l[0],
            "cycle: FSEHub-Distro online (PPP 23, DHCP 6, HS 0), Tower2 offline, FSE-CORE not read, 29 devices, 4 nodes, no change, next in 120 s"
        );
        assert_eq!(l[1], "router Tower2: timeout: no answer");
    }

    #[test]
    fn long_name_lists_are_cut() {
        let mut r = quiet();
        r.changed = true;
        r.summary.added = (0..8).map(|i| format!("C{i}")).collect();
        let l = cycle_lines(&r, 20, false, &mut BTreeSet::new());
        assert_eq!(
            l[0],
            "changes: added 8 (C0, C1, C2, C3, C4, … 3 more), updated 0, removed 0"
        );
    }

    #[test]
    fn priorities() {
        assert_eq!(with_priority("cycle: x"), "<6>cycle: x");
        assert_eq!(with_priority("warning: y"), "<4>warning: y");
        assert_eq!(with_priority("events of R: on"), "<6>events of R: on");
        assert_eq!(with_priority("router R: timeout"), "<4>router R: timeout");
        assert_eq!(
            with_priority("wan event: WAN1 down"),
            "<4>wan event: WAN1 down"
        );
        assert_eq!(
            with_priority("wan writer: held: 3 removals"),
            "<4>wan writer: held: 3 removals"
        );
        assert_eq!(
            with_priority("wan writer: error: x"),
            "<3>wan writer: error: x"
        );
        assert_eq!(
            with_priority("proof: control plane ok, dataplane failed: z"),
            "<3>proof: control plane ok, dataplane failed: z"
        );
    }

    #[test]
    fn start_line_names_the_setup() {
        let s: Settings = toml::from_str(include_str!("../settings.example.toml")).unwrap();
        assert_eq!(
            start_line(&s),
            "start: 2 routers, 2 WANs, writer off, telegram off, every cycle logged"
        );
    }
}
