//! Times and sentences.
use crate::{Bridge, LATE_LIMIT, PROOF_LIMIT, Snap, Status, Writer};

pub fn hm(t: u64, tz: i64) -> String {
    let m = (t as i64 + tz).rem_euclid(86_400) / 60;
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// `Sat 12 Dec, 07:37:11`
pub fn clock(t: u64, tz: i64) -> String {
    let s = t as i64 + tz;
    let (z, s) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    // Civil date from the day number (Howard Hinnant, days_from_civil).
    let wd = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][z.rem_euclid(7) as usize];
    let doe = (z + 719_468).rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = [
        "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec", "Jan", "Feb",
    ][mp as usize];
    format!(
        "{wd} {d} {mo}, {:02}:{:02}:{:02}",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

pub fn dur(s: u64) -> String {
    match s {
        0..90 => format!("{s} s"),
        90..3570 => format!("{} min", (s + 30) / 60),
        _ => {
            let m = (s + 30) / 60;
            format!("{} h {} min", m / 60, m % 60)
        }
    }
}

pub fn count(n: u32, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// `A`, `A and B`, `A, B and C`
pub fn and(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [a] => a.clone(),
        [a @ .., z] => format!("{} and {z}", a.join(", ")),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Headline {
    pub bad: bool,
    pub title: String,
    pub text: String,
}

/// The state in one sentence. `silent`: seconds since the last news from the server.
pub fn headline(s: &Snap, now: u64, linked: bool) -> Headline {
    let bad = |title: String, text: String| Headline {
        bad: true,
        title,
        text,
    };
    let at = |t| hm(t, s.tz);
    if !linked {
        return bad(
            "No connection to the box".into(),
            format!(
                "The last news came at {}. This page tries again by itself. If your login ended, reload the page.",
                at(s.now)
            ),
        );
    }
    let Some(st) = &s.status else {
        return bad(
            "No status from lqosync".into(),
            "The status file is missing. The bridge keeps the plans that it has.".into(),
        );
    };
    if now > st.next_cycle + LATE_LIMIT {
        return bad(
            "lqosync stopped".into(),
            format!(
                "The last check was at {}. The bridge keeps the plans that it has, but changes do not arrive.",
                at(st.last_cycle)
            ),
        );
    }
    let off: Vec<String> = st
        .routers
        .iter()
        .filter(|r| !r.core && !r.online)
        .map(|r| r.name.clone())
        .collect();
    if !off.is_empty() {
        return bad(
            format!(
                "{} {} silent",
                and(&off),
                if off.len() == 1 { "is" } else { "are" }
            ),
            format!(
                "{} keep their plan from the last good read. New logins get no plan until the router answers.",
                count(st.devices, "device")
            ),
        );
    }
    let down: Vec<String> = st
        .wans
        .iter()
        .filter(|w| !w.up)
        .map(|w| w.name.clone())
        .collect();
    if !down.is_empty() {
        return if down.len() == st.wans.len() {
            bad(
                "All WANs are down".into(),
                "No client moved, because there is no WAN to go to.".into(),
            )
        } else {
            let up: Vec<String> = st
                .wans
                .iter()
                .filter(|w| w.up)
                .map(|w| w.name.clone())
                .collect();
            bad(
                format!(
                    "{} {} down",
                    and(&down),
                    if down.len() == 1 { "is" } else { "are" }
                ),
                format!(
                    "The clients run on {} now. They go home by themselves when the WAN is stable.",
                    and(&up)
                ),
            )
        };
    }
    if st.error {
        return bad(
            "The last check failed".into(),
            "lqosync tries again at the next check. Read the journal on the box.".into(),
        );
    }
    if st.writer == Writer::Error {
        return bad(
            "WAN lists not written".into(),
            "The core router did not take the changes. lqosync tries again at each check.".into(),
        );
    }
    let write = match s.day.last_write {
        Some(t) => format!("Last write at {}.", at(t)),
        None => "No write in the last 24 hours.".into(),
    };
    match st.bridge {
        Bridge::Failed => bad(
            "Written, not confirmed".into(),
            format!("The bridge gave no answer about the last files. {write}"),
        ),
        Bridge::Waiting(since) if now > since + PROOF_LIMIT => bad(
            "Written, not confirmed".into(),
            format!(
                "The bridge did not confirm the files since {}. Later changes may not work yet.",
                at(since)
            ),
        ),
        Bridge::Waiting(_) => Headline {
            bad: false,
            title: "Waiting for proof".into(),
            text: format!("{write} The next check asks the bridge to confirm the files."),
        },
        Bridge::Confirmed => Headline {
            bad: false,
            title: "All in step".into(),
            text: format!(
                "All {} have their plan, and the bridge confirmed the last files. {write}",
                count(st.devices, "device")
            ),
        },
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub name: &'static str,
    pub text: String,
    pub bad: bool,
    /// The result is not complete yet.
    pub open: bool,
}

/// The five steps of the last check.
pub fn steps(st: &Status, now: u64) -> [Step; 5] {
    let step = |name, text: String, bad, open| Step {
        name,
        text,
        bad,
        open,
    };
    let read: Vec<&crate::Router> = st.routers.iter().filter(|r| !r.core).collect();
    let off: Vec<String> = read
        .iter()
        .filter(|r| !r.online)
        .map(|r| r.name.clone())
        .collect();
    let sum = |f: fn(&crate::Router) -> u32| read.iter().map(|r| f(r)).sum::<u32>();
    let (ppp, dhcp, hs) = (sum(|r| r.ppp), sum(|r| r.dhcp), sum(|r| r.hotspot));
    let mut seen = format!("{ppp} PPP, {dhcp} DHCP");
    if hs > 0 {
        seen += &format!(", {hs} hotspot");
    }
    let (wan, wan_bad) = match st.writer {
        Writer::Off => ("Not used".into(), false),
        Writer::Error => ("Not written".into(), true),
        Writer::Held => ("Some removals wait".into(), false),
        Writer::Ok if st.wan_changes == 0 => ("No change".into(), false),
        Writer::Ok => (
            format!("{} written", count(st.wan_changes, "change")),
            false,
        ),
    };
    let (proof, pbad, popen) = match st.bridge {
        Bridge::Confirmed => ("The bridge confirmed", false, false),
        Bridge::Failed => ("No answer", true, false),
        Bridge::Waiting(s) if now > s + PROOF_LIMIT => ("Not confirmed", true, false),
        Bridge::Waiting(_) => ("Asked at the next check", false, true),
    };
    [
        if off.is_empty() {
            step("Read", seen, false, false)
        } else {
            step("Read", format!("{}: no answer", and(&off)), true, false)
        },
        step(
            "Build",
            format!(
                "{} in {}",
                count(st.devices, "device"),
                count(st.nodes, "node")
            ),
            st.error,
            false,
        ),
        step("WAN lists", wan, wan_bad, false),
        step(
            "Write",
            if st.changed {
                "New files"
            } else {
                "Nothing to write"
            }
            .into(),
            false,
            false,
        ),
        step("Prove", proof.into(), pbad, popen),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Router, Wan};

    fn snap() -> Snap {
        Snap {
            now: 1000,
            tz: 28_800,
            status: Some(Status {
                last_cycle: 1000,
                next_cycle: 1120,
                devices: 25,
                nodes: 4,
                routers: vec![Router {
                    name: "Distro".into(),
                    online: true,
                    ppp: 21,
                    dhcp: 4,
                    ..Default::default()
                }],
                wans: ["WAN1", "WAN2"]
                    .map(|n| Wan {
                        name: n.into(),
                        up: true,
                        ..Default::default()
                    })
                    .to_vec(),
                writer: Writer::Ok,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn times() {
        assert_eq!(clock(1_797_032_231, 28_800), "Sat 12 Dec, 07:37:11");
        assert_eq!(clock(951_782_400, 0), "Tue 29 Feb, 00:00:00");
        assert_eq!(hm(1_797_032_231, 28_800), "07:37");
        assert_eq!(
            [dur(20), dur(350), dur(20_550), dur(3_590)],
            ["20 s", "6 min", "5 h 43 min", "1 h 0 min"]
        );
    }

    /// A problem must never show as "All in step".
    #[test]
    fn headline_never_hides_a_problem() {
        let title = |f: &dyn Fn(&mut Status), now, linked| {
            let mut s = snap();
            f(s.status.as_mut().unwrap());
            let h = headline(&s, now, linked);
            (h.bad, h.title)
        };
        let t = |b, s: &str| (b, s.to_string());
        assert_eq!(title(&|_| {}, 1000, true), t(false, "All in step"));
        assert_eq!(
            title(&|_| {}, 1000, false),
            t(true, "No connection to the box")
        );
        assert_eq!(title(&|_| {}, 1240, true), t(false, "All in step"));
        assert_eq!(title(&|_| {}, 1241, true), t(true, "lqosync stopped"));
        assert_eq!(
            title(&|s| s.routers[0].online = false, 1000, true),
            t(true, "Distro is silent")
        );
        assert_eq!(
            title(&|s| s.wans[0].up = false, 1000, true),
            t(true, "WAN1 is down")
        );
        assert_eq!(
            title(
                &|s| s.wans.iter_mut().for_each(|w| w.up = false),
                1000,
                true
            ),
            t(true, "All WANs are down")
        );
        assert_eq!(
            title(&|s| s.writer = Writer::Error, 1000, true),
            t(true, "WAN lists not written")
        );
        assert_eq!(
            title(&|s| s.error = true, 1000, true),
            t(true, "The last check failed")
        );
        assert_eq!(
            title(&|s| s.bridge = Bridge::Waiting(990), 1000, true),
            t(false, "Waiting for proof")
        );
        assert_eq!(
            title(&|s| s.bridge = Bridge::Waiting(819), 1000, true),
            t(true, "Written, not confirmed")
        );
        assert_eq!(
            title(&|s| s.bridge = Bridge::Failed, 1000, true),
            t(true, "Written, not confirmed")
        );
        let none = Snap {
            status: None,
            ..snap()
        };
        assert!(headline(&none, 1000, true).bad);
    }
}
