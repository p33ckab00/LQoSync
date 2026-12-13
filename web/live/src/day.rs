//! The last 24 hours: journal entries in, chart data and activity rows out.
use crate::journal::{Line, Proof, Read};
use crate::text::{and, count, dur, hm};
use crate::{DAY, Day, Icon, Kind, Moment, PROOF_LIMIT, Row};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub t: u64,
    pub boot: String,
    pub line: Line,
}

/// After a box restart, the changes of this time belong to the restart row.
const RECOVERY: u64 = 300;
/// A check with this many WAN entries or fewer is still quiet: clients go off and come back all day.
const SMALL: u32 = 3;

struct Recovery {
    row: usize,
    moment: usize,
    start: u64,
    /// The first check after the start.
    first: Option<u64>,
    before: Option<u32>,
    low: u32,
    last: u32,
    back: u64,
    held: u32,
}

#[derive(Default)]
struct Build {
    tz: i64,
    /// The WAN names in chart order.
    wans: Vec<String>,
    day: Day,
    rec: Option<Recovery>,
    /// The bridge did not confirm since, and whether a row says so.
    wait: Option<(u64, bool)>,
    /// That wait is older than the first entry.
    old_wait: bool,
    /// Device rows that the bridge did not confirm yet.
    open: Vec<usize>,
    silent: BTreeMap<String, u64>,
    down: BTreeMap<String, u64>,
    writer_bad: Option<u64>,
    /// The base text of the last quiet row, and its small WAN list updates.
    quiet: (String, u32),
}

/// The entries of one check. A check prints its lines together, with the `cycle` line first.
fn blocks(entries: &[Entry]) -> Vec<&[Entry]> {
    let mut out = Vec::new();
    let mut from = 0;
    for i in 1..entries.len() {
        let (p, e) = (&entries[i - 1], &entries[i]);
        let new = p.boot != e.boot
            || matches!(e.line, Line::Start | Line::Cycle { .. })
            || (e.t > p.t + 2 && e.line != Line::TelegramFail);
        if new {
            out.push(&entries[from..i]);
            from = i;
        }
    }
    if from < entries.len() {
        out.push(&entries[from..]);
    }
    out
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| {
        f.to_uppercase().collect::<String>() + c.as_str()
    })
}

impl Build {
    fn row(&mut self, t: u64, kind: Kind, icon: Icon, title: String, text: String) -> usize {
        let same = self.day.rows.iter().rev().take_while(|r| r.t == t).count();
        self.day.rows.push(Row {
            id: format!("{t}-{same}"),
            t,
            end: t,
            kind,
            icon,
            bad: matches!(icon, Icon::Bad | Icon::Power),
            title,
            text,
            n: 0,
            raw: vec![],
        });
        self.day.rows.len() - 1
    }

    fn moment(&mut self, t: u64, from: u64, to: u64, label: String) -> usize {
        self.day.moments.push(Moment { t, from, to, label });
        self.day.moments.len() - 1
    }

    fn recovery_text(&mut self) {
        let Some(r) = &self.rec else { return };
        let mut text = match r.before {
            Some(b) if r.low < b => format!(
                "{} of {b} devices at the lowest point. {} were online {} after the first check.",
                r.low,
                r.last,
                dur(r.back - r.first.unwrap_or(r.start))
            ),
            _ => "No device was lost.".into(),
        };
        if r.held > 0 {
            text += &format!(" {} waited one check.", count(r.held, "old WAN removal"));
        }
        self.day.rows[r.row].text = text;
        if let Some(b) = r.before.filter(|b| r.low + 5 <= *b && r.last + 2 >= *b) {
            self.day.moments[r.moment].label = format!("Box restart, {} gone and back", b - r.low);
        }
    }

    fn block(&mut self, b: &[Entry], prev: Option<&Entry>) {
        let t = b[0].t;
        let lines = || b.iter().map(|e| &e.line);
        let mut raw: Vec<String> = Vec::new();
        for same in lines().collect::<Vec<_>>().chunk_by(|a, b| a == b) {
            let n = same.len();
            let times = if n > 1 {
                format!(" ({n} times)")
            } else {
                String::new()
            };
            raw.push(format!("{}{times}", same[0]));
        }
        let rows_before = self.day.rows.len();
        let cycle = lines().find_map(|l| match l {
            Line::Cycle {
                routers,
                devices,
                changed,
                ..
            } => Some((routers, *devices, *changed)),
            _ => None,
        });
        if lines().any(|l| *l == Line::TelegramFail) {
            let last = b.iter().rev().find(|e| e.line == Line::TelegramFail);
            self.day.telegram_fail = last.map(|e| e.t);
        }
        if lines().any(|l| *l == Line::Write) {
            self.day.last_write = Some(t);
        }

        // A new boot: the box was off.
        let boot = prev.is_some_and(|p| p.boot != b[0].boot);
        if let Some(p) = prev.filter(|_| boot) {
            self.day.off.push((p.t, t));
            let title = format!("The box restarted, off for {}", dur(t.saturating_sub(p.t)));
            let row = self.row(t, Kind::Box, Icon::Power, title, String::new());
            let m = self.moment(t, p.t.saturating_sub(300), t + 900, "Box restart".into());
            let before = self.day.devices.last().map(|d| d.1);
            self.rec = Some(Recovery {
                row,
                moment: m,
                start: t,
                first: None,
                before,
                low: before.unwrap_or(u32::MAX),
                last: before.unwrap_or(0),
                back: t,
                held: 0,
            });
            self.silent.clear();
            self.writer_bad = None;
            self.recovery_text();
        } else if lines().any(|l| *l == Line::Start) && prev.is_some() {
            let i = self.row(
                t,
                Kind::Box,
                Icon::Note,
                "lqosync restarted".into(),
                "The box stayed on.".into(),
            );
            self.day.rows[i].raw = raw.clone();
        }

        if let Some((_, devices, changed)) = cycle {
            self.day.checks += 1;
            self.day.quiet += u32::from(!changed);
            if self.day.devices.last().map(|d| d.1) != Some(devices) {
                self.day.devices.push((t, devices));
            }
        }
        self.proof(t, b, &raw, cycle.is_some());

        // WAN entries, for the chart and for a row.
        let mut to = BTreeMap::<String, u32>::new();
        let mut moved = BTreeMap::<String, u32>::new();
        let mut rest = 0;
        for l in lines() {
            match l {
                Line::WanTo(w) => *to.entry(w.clone()).or_default() += 1,
                Line::WanMove(w) => {
                    *to.entry(w.clone()).or_default() += 1;
                    *moved.entry(w.clone()).or_default() += 1;
                }
                Line::WanRemove | Line::WanEdit => rest += 1,
                _ => {}
            }
        }
        let ops = to.values().sum::<u32>() + rest;
        if ops > 0 {
            let n = |i: usize| {
                self.wans
                    .get(i)
                    .and_then(|w| to.get(w))
                    .copied()
                    .unwrap_or(0)
            };
            let (a, c) = (n(0), n(1));
            self.day.wan.push((t, a, c, ops - a - c));
        }
        let changes = lines().find_map(|l| match l {
            Line::Changes {
                added,
                updated,
                removed,
            } => Some((*added, *updated, *removed)),
            _ => None,
        });
        if let Some((a, _, r)) = changes.filter(|c| c.0 + c.2 > 0) {
            self.day.files.push((t, a, r));
        }
        let held = lines().find_map(|l| match l {
            Line::Held(n) => Some(*n),
            _ => None,
        });

        // The box still recovers: this check belongs to the restart row.
        let calm = changes.is_none() && ops == 0;
        let mut absorbed = false;
        if let Some(r) = &mut self.rec {
            if t > r.start + RECOVERY || (cycle.is_some() && calm && r.first.is_some()) {
                self.rec = None;
            } else {
                absorbed = true;
                if let Some((_, d, _)) = cycle {
                    r.first.get_or_insert(t);
                    r.low = r.low.min(d);
                    if d != r.last || changes.is_some() {
                        r.back = t;
                    }
                    r.last = d;
                }
                r.held += held.unwrap_or(0);
                let row = r.row;
                self.day.rows[row].raw.extend(raw.iter().cloned());
                self.recovery_text();
            }
        }

        self.events(t, b);
        if let Some((routers, _, _)) = cycle {
            for (name, read) in routers {
                match read {
                    Read::Offline if !self.silent.contains_key(name) => {
                        self.silent.insert(name.clone(), t);
                        self.row(
                            t,
                            Kind::Box,
                            Icon::Bad,
                            format!("{name} did not answer"),
                            "Its devices keep their plan from the last good read.".into(),
                        );
                        self.moment(t, t.saturating_sub(900), t + 1800, format!("{name} silent"));
                    }
                    Read::Online { .. } => {
                        if let Some(s) = self.silent.remove(name) {
                            self.row(
                                t,
                                Kind::Box,
                                Icon::Ok,
                                format!("{name} answers again"),
                                format!("It was silent for {}.", dur(t - s)),
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
        if !absorbed {
            self.normal(t, b, cycle.map(|c| c.1), changes, &moved, ops);
        }
        for r in &mut self.day.rows[rows_before..] {
            if r.raw.is_empty() && r.kind != Kind::Quiet {
                r.raw = raw.clone();
            }
        }

        if cycle.is_some_and(|c| !c.2) && !absorbed && self.day.rows.len() == rows_before {
            let text = if self.wait.is_some_and(|w| w.1) {
                "Nothing to write, but the bridge did not confirm the last files.".into()
            } else if let Some(n) = self.silent.keys().next() {
                format!("{n} did not answer.")
            } else if let Some(n) = self.down.keys().next() {
                format!("{n} was down.")
            } else {
                String::new()
            };
            let go_on =
                self.quiet.0 == text && self.day.rows.last().is_some_and(|r| r.kind == Kind::Quiet);
            if !go_on {
                self.row(t, Kind::Quiet, Icon::Quiet, String::new(), String::new());
                self.quiet = (text, 0);
            }
            self.quiet.1 += ops;
            let (base, n) = &self.quiet;
            let small = match n {
                0 => String::new(),
                n => format!("{} in the WAN lists.", count(*n, "small update")),
            };
            if let Some(r) = self.day.rows.last_mut() {
                r.n += 1;
                r.end = t;
                r.text = format!("{base} {small}").trim().to_string();
                let at = hm(t, self.tz);
                let wan = raw.iter().filter(|l| l.starts_with("wan: "));
                r.raw.extend(wan.map(|l| format!("{at} {l}")));
            }
        }
    }

    fn proof(&mut self, t: u64, b: &[Entry], raw: &[String], cycle: bool) {
        let line = b.iter().find_map(|e| match &e.line {
            Line::Proof { control, data } => Some((*control, *data)),
            _ => None,
        });
        // A check without a proof line has no open proof.
        if !cycle && line.is_none() {
            return;
        }
        let no = |p| matches!(p, Proof::Waiting | Proof::Failed);
        let waits = line.is_some_and(|(c, d)| no(c) || no(d));
        match (waits, self.wait) {
            (true, None) => {
                // The first check of the day waits without a write: the start is not known.
                let wrote = b.iter().any(|e| matches!(e.line, Line::Changes { .. }));
                self.old_wait = self.day.checks == 1 && self.day.off.is_empty() && !wrote;
                self.wait = Some((t, self.old_wait));
            }
            (true, Some((s, false))) if t > s + PROOF_LIMIT => {
                self.wait = Some((s, true));
                let at = hm(s, self.tz);
                let i = self.row(
                    t,
                    Kind::Bridge,
                    Icon::Bad,
                    "The bridge did not confirm the files".into(),
                    format!("It waits since {at}. Later changes may not work yet."),
                );
                self.day.rows[i].raw = raw.to_vec();
            }
            (false, Some((s, long))) => {
                self.wait = None;
                for i in std::mem::take(&mut self.open) {
                    let r = &mut self.day.rows[i];
                    r.text = r.text.replace(
                        "Not confirmed yet.",
                        &format!("The bridge confirmed it {} later.", dur(t - r.t)),
                    );
                }
                if long || t > s + PROOF_LIMIT {
                    self.day.waits.push((s, Some(t)));
                    let (text, label) = if self.old_wait {
                        (
                            "It already waited when these 24 hours began.".into(),
                            "Bridge confirms again".into(),
                        )
                    } else {
                        let d = dur(t - s);
                        (format!("It took {d}."), format!("Bridge silent for {d}"))
                    };
                    let title = "The bridge confirmed the files".into();
                    self.row(t, Kind::Bridge, Icon::Ok, title, text);
                    self.moment(t, s.saturating_sub(900), t + 900, label);
                }
            }
            _ => {}
        }
    }

    fn events(&mut self, t: u64, b: &[Entry]) {
        let all = b.iter().any(|e| e.line == Line::AllDown);
        let (mut ups, mut back, mut since) = (Vec::new(), 0, None);
        for e in b {
            match &e.line {
                Line::WanDown { wan, moved, to } => {
                    self.down.insert(wan.clone(), t);
                    if all {
                        continue;
                    }
                    let title = if to.is_empty() {
                        format!("{wan} is down")
                    } else {
                        format!(
                            "{wan} is down, {} moved to {}",
                            count(*moved, "client"),
                            and(to)
                        )
                    };
                    let text = "The clients go home when the WAN is stable again.".into();
                    self.row(t, Kind::Wan, Icon::Bad, title, text);
                    self.moment(t, t.saturating_sub(900), t + 1800, format!("{wan} down"));
                }
                Line::AllDown => {
                    let names: Vec<String> = self.down.keys().cloned().collect();
                    self.row(
                        t,
                        Kind::Wan,
                        Icon::Bad,
                        format!("{} read as down", and(&names)),
                        "With no WAN to go to, no client moved.".into(),
                    );
                }
                Line::WanUp { wan, moved } => {
                    since = self.down.remove(wan);
                    ups.push(wan.clone());
                    back += moved;
                }
                _ => {}
            }
        }
        if !ups.is_empty() {
            let home = match back {
                0 => "No client had to move back.".into(),
                n => format!("{} went home.", count(n, "client")),
            };
            let long = since.map_or(String::new(), |s| format!(" It took {}.", dur(t - s)));
            let are = if ups.len() == 1 { "is" } else { "are" };
            let title = format!("{} {are} up again", and(&ups));
            self.row(t, Kind::Wan, Icon::Ok, title, home + &long);
        }
    }

    /// The rows of a check that does not belong to a restart.
    fn normal(
        &mut self,
        t: u64,
        b: &[Entry],
        online: Option<u32>,
        changes: Option<(u32, u32, u32)>,
        moved: &BTreeMap<String, u32>,
        ops: u32,
    ) {
        let lines = || b.iter().map(|e| &e.line);
        if let Some((a, u, r)) = changes {
            let n = online.unwrap_or(0);
            let (icon, title) = match (a, r) {
                (0, 0) => (Icon::Note, format!("{} changed", count(u, "device"))),
                (a, 0) => (
                    Icon::In,
                    format!("{} joined, {n} online", count(a, "device")),
                ),
                (0, r) => (
                    Icon::Out,
                    format!("{} left, {n} remain", count(r, "device")),
                ),
                (a, r) => (
                    Icon::Note,
                    format!("{} joined, {r} left, {n} online", count(a, "device")),
                ),
            };
            let more = if u > 0 && a + r > 0 {
                format!("{} changed address or plan. ", count(u, "other device"))
            } else if u > 0 {
                "A new address, plan or name. ".into()
            } else {
                String::new()
            };
            let i = self.row(t, Kind::Device, icon, title, more + "Not confirmed yet.");
            self.open.push(i);
        } else if !lines().any(|l| matches!(l, Line::WanDown { .. } | Line::WanUp { .. })) {
            if !moved.is_empty() {
                let part: Vec<String> = moved
                    .iter()
                    .map(|(w, n)| format!("{} moved to {w}", count(*n, "client")))
                    .collect();
                let text = "lqosync keeps the WANs in balance.".into();
                self.row(t, Kind::Wan, Icon::Move, part.join(", "), text);
            } else if ops > SMALL {
                let title = format!("{} in the WAN lists", count(ops, "change"));
                self.row(t, Kind::Wan, Icon::Move, title, String::new());
            }
        }
        let held = lines().find_map(|l| match l {
            Line::Held(n) => Some(*n),
            _ => None,
        });
        if let Some(n) = held {
            self.row(
                t,
                Kind::Wan,
                Icon::Note,
                format!("{} wait", count(n, "WAN removal")),
                "A large removal waits one check, in case a router gave a short list.".into(),
            );
        }
        let bad = lines().find_map(|l| match l {
            Line::WriterError(e) => Some(*e),
            _ => None,
        });
        match (bad, self.writer_bad) {
            (Some(e), None) => {
                self.writer_bad = Some(t);
                let title = "The WAN lists were not written".into();
                let text = format!("{}. lqosync tries again at each check.", cap(e));
                self.row(t, Kind::Wan, Icon::Bad, title, text);
            }
            (None, Some(s)) if online.is_some() => {
                self.writer_bad = None;
                let title = "The WAN lists are in step again".into();
                self.row(
                    t,
                    Kind::Wan,
                    Icon::Ok,
                    title,
                    format!("It took {}.", dur(t - s)),
                );
            }
            _ => {}
        }
        let same = lines().filter(|l| **l == Line::SameAddress).count() as u32;
        if same > 0 {
            self.row(
                t,
                Kind::Device,
                Icon::Note,
                format!("{} skipped", count(same, "device")),
                "Another device has the same address.".into(),
            );
        }
        let blind: Vec<String> = lines()
            .filter_map(|l| match l {
                Line::HealthUnknown(w) => Some(w.clone()),
                _ => None,
            })
            .collect();
        if !blind.is_empty() {
            let title = format!("The health of {} is not known", and(&blind));
            let text = "The probes give no answer. The clients stay where they are.".into();
            self.row(t, Kind::Wan, Icon::Note, title, text);
        }
        for l in lines() {
            match l {
                Line::DefaultSpeed(n) => {
                    let title = format!("{} got the default speed", count(*n, "device"));
                    let text = "lqosync found no plan for them.".into();
                    self.row(t, Kind::Device, Icon::Note, title, text);
                }
                Line::OtherWarning => {
                    let text = "Read the journal on the box.".into();
                    self.row(
                        t,
                        Kind::Box,
                        Icon::Note,
                        "lqosync gave a warning".into(),
                        text,
                    );
                }
                Line::CycleError => {
                    let text = "lqosync tries again at the next check.".into();
                    self.row(t, Kind::Box, Icon::Bad, "A check failed".into(), text);
                }
                _ => {}
            }
        }
    }
}

/// `entries`: oldest first. `wans`: the WAN names in chart order.
pub fn build(entries: &[Entry], wans: &[String], now: u64, tz: i64) -> Day {
    let from = entries.partition_point(|e| e.t + DAY < now);
    let mut b = Build {
        tz,
        wans: wans.to_vec(),
        ..Default::default()
    };
    let mut prev = None;
    for block in blocks(&entries[from..]) {
        b.block(block, prev);
        prev = block.last();
    }
    if let Some((s, true)) = b.wait {
        b.day.waits.push((s, None));
    }
    let mut d = b.day;
    let newest = d.rows.len().saturating_sub(1);
    for (i, r) in d.rows.iter_mut().enumerate() {
        if r.kind == Kind::Quiet {
            let n = count(r.n, "quiet check");
            r.title = match (r.n, i == newest) {
                (1, _) => n,
                (_, true) => format!("{n} since {}", hm(r.t, tz)),
                _ => format!("{n}, {} to {}", hm(r.t, tz), hm(r.end, tz)),
            };
        }
    }
    d.rows.reverse();
    for m in &mut d.moments {
        m.to = m.to.min(now);
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::parse;

    /// `time|boot|message` lines. Times are seconds after a round hour.
    fn day(text: &str, now: u64) -> Day {
        let e: Vec<Entry> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|l| {
                let mut p = l.splitn(3, '|');
                Entry {
                    t: 3600 + p.next().unwrap().parse::<u64>().unwrap(),
                    boot: p.next().unwrap().into(),
                    line: parse(p.next().unwrap()).unwrap_or_else(|| panic!("{l}")),
                }
            })
            .collect();
        build(&e, &["WAN1".into(), "WAN2".into()], 3600 + now, 0)
    }

    fn titles(d: &Day) -> Vec<&str> {
        d.rows.iter().map(|r| r.title.as_str()).collect()
    }

    const Q25: &str = "cycle: D online (PPP 21, DHCP 4, HS 0), C not read, 25 devices, 4 nodes, no change, next in 120 s";
    const C26: &str = "cycle: D online (PPP 21, DHCP 5, HS 0), C not read, 26 devices, 4 nodes, changed, next in 20 s";
    const Q26: &str = "cycle: D online (PPP 21, DHCP 5, HS 0), C not read, 26 devices, 4 nodes, no change, next in 120 s";
    const WAIT: &str = "proof: control plane ok, dataplane waiting";
    const OK: &str = "proof: control plane ok, dataplane ok";

    #[test]
    fn quiet_checks_fold_and_a_join_gets_its_proof() {
        let d = day(
            &format!(
                "0|a|{Q25}
                120|a|{Q25}
                240|a|{C26}
                240|a|changes: added 1 (Juan), updated 0, removed 0
                240|a|write: network.json, import requested
                240|a|{WAIT}
                240|a|wan: add 10.0.0.1 via-WAN2 (X)
                240|a|wan writer: written 1
                260|a|{Q26}
                260|a|{OK}
                380|a|{Q26}"
            ),
            400,
        );
        assert_eq!(
            titles(&d),
            [
                "2 quiet checks since 01:04",
                "1 device joined, 26 online",
                "2 quiet checks, 01:00 to 01:02"
            ]
        );
        assert_eq!(d.rows[1].text, "The bridge confirmed it 20 s later.");
        assert_eq!((d.checks, d.quiet), (5, 4));
        assert_eq!(d.devices, [(3600, 25), (3840, 26)]);
        assert_eq!(d.files, [(3840, 1, 0)]);
        assert_eq!(d.wan, [(3840, 0, 1, 0)]);
        assert_eq!(d.last_write, Some(3840));
        assert!(d.waits.is_empty());
    }

    #[test]
    fn a_box_restart_is_one_row() {
        let d = day(
            &format!(
                "0|a|{Q26}
                1260|b|start: 2 routers, 2 WANs, writer on, telegram on, every cycle logged
                1261|b|cycle: D online (PPP 0, DHCP 4, HS 0), C not read, 4 devices, 3 nodes, changed, next in 20 s
                1261|b|changes: added 0, updated 0, removed 22 (Juan, … 21 more)
                1261|b|{WAIT}
                1261|b|wan writer: error: unreachable: 10.2.0.1:8729: no route
                1271|b|lqosync: telegram start: Telegram send timed out
                1281|b|cycle: D online (PPP 11, DHCP 5, HS 0), C not read, 16 devices, 4 nodes, changed, next in 20 s
                1281|b|changes: added 12 (Juan), updated 0, removed 0
                1281|b|{WAIT}
                1281|b|wan writer: held: 10 removals (other changes written)
                1301|b|{C26}
                1301|b|changes: added 10 (Juan), updated 0, removed 0
                1301|b|{WAIT}
                1321|b|{Q26}
                1321|b|{WAIT}
                1441|b|{Q26}
                1441|b|{WAIT}
                1561|b|{Q26}
                1561|b|{OK}"
            ),
            1600,
        );
        assert_eq!(
            titles(&d),
            [
                "The bridge confirmed the files",
                "2 quiet checks, 01:22 to 01:24",
                "The box restarted, off for 21 min",
                "1 quiet check"
            ]
        );
        let r = &d.rows[2];
        assert_eq!(
            r.text,
            "4 of 26 devices at the lowest point. 26 were online 40 s after the first check. 10 old WAN removals waited one check."
        );
        assert!(r.bad && r.raw.len() > 8);
        assert_eq!(d.off, [(3600, 4860)]);
        assert_eq!(d.waits, [(4861, Some(5161))]);
        assert_eq!(d.telegram_fail, Some(4871));
        let m: Vec<&str> = d.moments.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(
            m,
            ["Box restart, 22 gone and back", "Bridge silent for 5 min"]
        );
    }

    #[test]
    fn a_bridge_that_stays_silent_is_a_problem_row_and_an_open_wait() {
        let d = day(
            &format!(
                "0|a|{C26}
                0|a|changes: added 1, updated 0, removed 0
                0|a|{WAIT}
                120|a|{Q26}
                120|a|{WAIT}
                240|a|{Q26}
                240|a|{WAIT}
                360|a|{Q26}
                360|a|{WAIT}"
            ),
            400,
        );
        assert_eq!(
            titles(&d),
            [
                "1 quiet check",
                "The bridge did not confirm the files",
                "1 quiet check",
                "1 device joined, 26 online"
            ]
        );
        assert!(d.rows[0].text.contains("did not confirm"));
        assert!(d.rows[1].bad);
        assert_eq!(d.rows[3].text, "Not confirmed yet.");
        assert_eq!(d.waits, [(3600, None)]);
    }

    #[test]
    fn wan_failover_and_a_silent_router() {
        let d = day(
            &format!(
                "0|a|{Q25}
                0|a|wan: move 10.0.0.1 to via-WAN2 (X)
                0|a|wan writer: written 1
                0|a|wan event: WAN1 down: 15 clients moved to WAN2
                600|a|{Q25}
                600|a|wan event: WAN1 up: 15 clients moved back
                720|a|cycle: D offline, C not read, 25 devices, 4 nodes, no change, next in 120 s
                720|a|router D: timeout: no answer
                840|a|cycle: D offline, C not read, 25 devices, 4 nodes, no change, next in 120 s
                840|a|router D: timeout: no answer
                960|a|{Q25}
                1080|a|{Q25}
                1080|a|wan event: WAN1 down: no client moved
                1080|a|wan event: WAN2 down: no client moved
                1080|a|wan event: all WANs down: no client moved"
            ),
            1100,
        );
        assert_eq!(
            titles(&d),
            [
                "WAN1 and WAN2 read as down",
                "D answers again",
                "1 quiet check",
                "D did not answer",
                "WAN1 is up again",
                "WAN1 is down, 15 clients moved to WAN2"
            ]
        );
        assert_eq!(d.rows[1].text, "It was silent for 4 min.");
        assert_eq!(d.rows[4].text, "15 clients went home. It took 10 min.");
    }

    #[test]
    fn small_list_updates_stay_quiet_but_a_move_is_a_row() {
        let d = day(
            &format!(
                "0|a|{Q25}
                120|a|{Q25}
                120|a|wan: remove 10.0.0.1
                120|a|wan writer: written 1
                240|a|{Q25}
                240|a|wan: add 10.0.0.1 via-WAN1 (X)
                240|a|wan writer: written 1
                360|a|{Q25}
                360|a|wan: move 10.0.0.2 to via-WAN2 (X)
                360|a|wan writer: written 1"
            ),
            400,
        );
        assert_eq!(
            titles(&d),
            ["1 client moved to WAN2", "3 quiet checks, 01:00 to 01:04"]
        );
        assert_eq!(d.rows[1].text, "2 small updates in the WAN lists.");
        assert_eq!(
            d.rows[1].raw,
            [
                "01:02 wan: 1 entry removed",
                "01:04 wan: 1 entry to via-WAN1"
            ]
        );
        assert_eq!(d.wan.len(), 3);
    }

    #[test]
    fn a_wait_from_before_the_day_has_no_false_start() {
        let d = day(
            &format!("0|a|{Q25}\n0|a|{WAIT}\n120|a|{Q25}\n120|a|{WAIT}\n240|a|{Q25}\n240|a|{OK}"),
            300,
        );
        assert_eq!(
            titles(&d),
            [
                "The bridge confirmed the files",
                "2 quiet checks, 01:00 to 01:02"
            ]
        );
        assert!(d.rows[0].text.contains("already waited"));
        assert_eq!(d.waits, [(3600, Some(3840))]);
    }

    #[test]
    fn old_entries_do_not_count() {
        let d = day(&format!("0|a|{Q25}\n100000|a|{Q25}"), 100_010);
        assert_eq!(d.checks, 1);
        assert_eq!(build(&[], &[], 0, 0), Day::default());
    }
}
