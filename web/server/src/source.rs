//! Reads the two sources: the journal of lqosync and `status.json`.
use live::day::Entry;
use live::{Bridge, Router, Status, Wan, Writer};
use serde::Deserialize;
use serde_json::Value;

/// One line of `journalctl -o json`. `None`: not a known line of lqosync.
pub fn entry(json: &str) -> Option<Entry> {
    let v: Value = serde_json::from_str(json).ok()?;
    if v["SYSLOG_IDENTIFIER"] != "lqosync" {
        return None;
    }
    let us: u64 = v["__REALTIME_TIMESTAMP"].as_str()?.parse().ok()?;
    Some(Entry {
        t: us / 1_000_000,
        boot: v["_BOOT_ID"].as_str()?.into(),
        line: live::journal::parse(v["MESSAGE"].as_str()?)?,
    })
}

// Only the fields that the page uses. Names of subscribers in `summary` and `warnings` stay out.
#[derive(Deserialize)]
struct File {
    last_cycle: u64,
    next_cycle: u64,
    report: Report,
}
#[derive(Deserialize)]
struct Report {
    routers: Vec<RouterIn>,
    nodes: u32,
    devices: u32,
    changed: bool,
    control_plane: Check,
    dataplane: Check,
    error: Option<String>,
    #[serde(default)]
    wans: Wans,
}
#[derive(Deserialize)]
struct RouterIn {
    name: String,
    role: String,
    online: bool,
    ppp: u32,
    dhcp: u32,
    hotspot: u32,
}
#[derive(Deserialize)]
enum Check {
    Ok,
    Waiting { since: u64 },
    Failed(#[allow(dead_code)] String),
    NotNeeded,
}
#[derive(Deserialize, Default)]
struct Wans {
    #[serde(default)]
    lines: Vec<Line>,
    #[serde(default)]
    writer: String,
    #[serde(default)]
    changes: Vec<String>,
}
#[derive(Deserialize)]
struct Line {
    name: String,
    state: String,
    target_pct: f64,
    actual_pct: f64,
    clients: u32,
}

pub fn status(json: &[u8]) -> Result<Status, serde_json::Error> {
    let f: File = serde_json::from_slice(json)?;
    let r = f.report;
    let w = &r.wans.writer;
    let writer = if w.starts_with("written") {
        Writer::Ok
    } else if w.starts_with("held") {
        Writer::Held
    } else if w.starts_with("error") {
        Writer::Error
    } else {
        Writer::Off
    };
    let bridge = match (&r.control_plane, &r.dataplane) {
        (Check::Waiting { since }, _) | (_, Check::Waiting { since }) => Bridge::Waiting(*since),
        (Check::Failed(_), _) | (_, Check::Failed(_)) => Bridge::Failed,
        _ => Bridge::Confirmed,
    };
    Ok(Status {
        last_cycle: f.last_cycle,
        next_cycle: f.next_cycle,
        devices: r.devices,
        nodes: r.nodes,
        changed: r.changed,
        error: r.error.is_some(),
        routers: r
            .routers
            .into_iter()
            .map(|x| {
                let core = x.role == "core";
                Router {
                    // The core is not read for clients. The WAN writer shows if it answers.
                    online: if core {
                        writer != Writer::Error
                    } else {
                        x.online
                    },
                    core,
                    name: x.name,
                    ppp: x.ppp,
                    dhcp: x.dhcp,
                    hotspot: x.hotspot,
                }
            })
            .collect(),
        wan_changes: if matches!(writer, Writer::Ok | Writer::Held) {
            r.wans.changes.len() as u32
        } else {
            0
        },
        wans: r
            .wans
            .lines
            .into_iter()
            .map(|l| Wan {
                up: !l.state.starts_with("down"),
                unknown: l.state.starts_with("unknown"),
                name: l.name,
                target: l.target_pct,
                actual: l.actual_pct,
                clients: l.clients,
            })
            .collect(),
        writer,
        bridge,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lqosync::cycle::{Check, CycleReport, RouterReport};
    use lqosync::settings::Role;

    /// The real types of lqosync, written as its `status.json`.
    #[test]
    fn reads_the_real_status_file_without_names() {
        let mut report = CycleReport {
            routers: [
                ("Distro", Role::Distribution, true),
                ("Core", Role::Core, false),
            ]
            .map(|(n, role, online)| RouterReport {
                name: n.into(),
                role,
                read: online,
                online,
                ppp: 21,
                dhcp: 4,
                hotspot: 0,
                error: None,
            })
            .to_vec(),
            devices: 25,
            nodes: 4,
            warnings: vec!["duplicate IPv4 10.0.0.9: row JuanCruz dropped".into()],
            control_plane: Check::Ok,
            dataplane: Check::Waiting { since: 77 },
            error: Some("read /x/JuanCruz".into()),
            ..Default::default()
        };
        report.summary.added = vec!["JuanCruz".into()];
        report.wans.writer = "written 1".into();
        report.wans.changes = vec!["add 10.0.0.9 via-WAN1 (AB12CD34)".into()];
        let file = lqosync::status::Status {
            pid: 1,
            started: 1,
            last_cycle: 100,
            next_cycle: 220,
            report,
        };
        let s = status(&serde_json::to_vec(&file).unwrap()).unwrap();
        assert_eq!(s.bridge, Bridge::Waiting(77));
        assert_eq!((s.writer, s.wan_changes, s.error), (Writer::Ok, 1, true));
        assert!(s.routers[1].core && s.routers[1].online);
        let out = serde_json::to_string(&s).unwrap();
        for bad in ["Cruz", "10.0.0.9", "AB12CD34"] {
            assert!(!out.contains(bad), "{out}");
        }
    }

    #[test]
    fn reads_a_journal_line() {
        let j = r#"{"SYSLOG_IDENTIFIER":"lqosync","MESSAGE":"proof: control plane ok, dataplane ok","_BOOT_ID":"b","__REALTIME_TIMESTAMP":"1797033072271350"}"#;
        assert_eq!(entry(j).unwrap().t, 1_797_033_072);
        assert!(entry(&j.replace("\"lqosync\"", "\"systemd\"")).is_none());
        assert!(entry("{}").is_none() && entry("no").is_none());
    }
}
