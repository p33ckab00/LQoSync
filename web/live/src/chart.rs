//! SVG paths of the day chart. The drawing is 1000 wide and 300 high.
use crate::text::{dur, hm};
use crate::{DAY, Day, Snap};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chart {
    pub grid: String,
    pub devices: String,
    pub joined: String,
    pub left: String,
    pub wan1: String,
    pub wan2: String,
    pub other: String,
    /// CSS `left` and `width` of each band, in percent.
    pub confirmed: Vec<(f64, f64)>,
    pub waits: Vec<(f64, f64)>,
    pub off: Vec<(f64, f64, String)>,
    /// CSS `left` in percent, and the time.
    pub axis: Vec<(f64, String)>,
}

/// Devices at `t`. None before the first check.
pub fn devices_at(d: &Day, t: u64) -> Option<u32> {
    let i = d.devices.partition_point(|x| x.0 <= t);
    i.checked_sub(1).map(|i| d.devices[i].1)
}

/// The words for one point of the chart.
pub fn readout(s: &Snap, t: u64) -> String {
    let at = hm(t, s.tz);
    if s.day.off.iter().any(|o| t > o.0 && t < o.1) {
        return format!("{at}, the box was off.");
    }
    let Some(n) = devices_at(&s.day, t) else {
        return format!("{at}, no data.");
    };
    let silent = s
        .day
        .waits
        .iter()
        .any(|w| t >= w.0 && w.1.is_none_or(|e| t < e));
    let b = if silent { "not confirmed" } else { "confirmed" };
    format!("{at}, {n} devices, bridge {b}.")
}

/// `live`: the right side of the chart is now.
pub fn chart(s: &Snap, a: u64, b: u64, live: bool) -> Chart {
    let d = &s.day;
    let span = (b - a).max(1) as f64;
    let x = |t: u64| (t as f64 - a as f64) / span * 1000.0;
    let pc = |t: u64| (x(t) / 10.0).clamp(0.0, 100.0);
    let inside = |t: u64| t >= a && t <= b;
    let most = d.devices.iter().map(|v| v.1).max().unwrap_or(0).max(10);
    // A round top value, so that the lines of the grid are whole numbers.
    let step = [5, 10, 20, 50, 100, 200, 500, 1000, 2000, 5000]
        .into_iter()
        .find(|v| v * 4 >= most)
        .unwrap_or(most);
    let top = f64::from((most / step + 1) * step);
    let y = |n: u32| 120.0 - f64::from(n) / top * 110.0;
    let mut c = Chart::default();

    let mut n = step;
    while f64::from(n) < top {
        c.grid += &format!("M0 {:.1}H1000", y(n));
        n += step;
    }
    c.grid += "M0 130H1000M0 198H1000M0 254H1000";

    if let Some(v) = devices_at(d, a).or(d.devices.first().map(|v| v.1)) {
        let from = d.devices.first().map_or(a, |v| v.0.max(a));
        c.devices = format!("M{:.2} {:.1}", x(from), y(v));
        for (t, v) in d.devices.iter().filter(|v| v.0 > a && v.0 <= b) {
            c.devices += &format!("H{:.2}V{:.1}", x(*t), y(*v));
        }
        c.devices += "H1000";
    }
    let size = |n: u32| 5.0 + (f64::from(n) * 1.1).min(17.0);
    for (t, p, q) in d.files.iter().filter(|v| inside(v.0)) {
        if *p > 0 {
            c.joined += &format!("M{:.2} 166V{:.1}", x(*t), 166.0 - size(*p));
        }
        if *q > 0 {
            c.left += &format!("M{:.2} 168V{:.1}", x(*t), 168.0 + size(*q));
        }
    }
    for (t, p, q, r) in d.wan.iter().filter(|v| inside(v.0)) {
        let mut base = 246.0;
        for (n, out) in [(*p, &mut c.wan1), (*q, &mut c.wan2), (*r, &mut c.other)] {
            if n > 0 {
                let h = 4.0 + f64::from(n.min(9)) * 1.2;
                *out += &format!("M{:.2} {base:.1}V{:.1}", x(*t), base - h);
                base -= h + 1.0;
            }
        }
    }

    let end = |e: Option<u64>| e.unwrap_or(b.max(s.now));
    let band = |f: u64, t: u64| (f < b && t > a).then(|| (pc(f), pc(t) - pc(f)));
    c.waits = d.waits.iter().filter_map(|w| band(w.0, end(w.1))).collect();
    let mut from = d.devices.first().map_or(b, |v| v.0);
    for w in &d.waits {
        if w.0 > from {
            c.confirmed.extend(band(from, w.0));
        }
        from = from.max(end(w.1));
    }
    if from < b {
        c.confirmed.extend(band(from, b));
    }
    for (f, t) in &d.off {
        if let Some((l, w)) = band(*f, *t) {
            let text = if w > 10.0 {
                format!("Box off, {}", dur(t - f))
            } else {
                String::new()
            };
            c.off.push((l, w, text));
        }
    }

    let every = [60, 120, 300, 600, 900, 1800, 3600, 7200, 14_400]
        .into_iter()
        .find(|v| span / *v as f64 <= 7.0)
        .unwrap_or(14_400);
    c.axis.push((0.0, hm(a, s.tz)));
    // Round local times, also where the zone is not a whole hour.
    let local = a as i64 + s.tz;
    let mut t = local.div_euclid(every) * every + every - s.tz;
    while (t as u64) < b {
        let l = pc(t as u64);
        c.grid += &format!("M{:.2} 0V300", l * 10.0);
        // Room for the first and the last label on a phone.
        if l > 18.0 && l < 88.0 {
            c.axis.push((l, hm(t as u64, s.tz)));
        }
        t += every;
    }
    c.axis
        .push((100.0, if live { "now".into() } else { hm(b, s.tz) }));
    c
}

/// The start of the live chart for a range in seconds.
pub fn from(now: u64, range: u64) -> u64 {
    now.saturating_sub(range.min(DAY))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_cover_the_time_once() {
        let s = Snap {
            now: 2000,
            day: Day {
                devices: vec![(1000, 25), (1500, 4)],
                files: vec![(1500, 0, 21)],
                wan: vec![(1500, 1, 2, 30)],
                waits: vec![(1200, Some(1400)), (1800, None)],
                off: vec![(1450, 1500)],
                ..Default::default()
            },
            ..Default::default()
        };
        let c = chart(&s, 1000, 2000, true);
        assert_eq!(c.confirmed, [(0.0, 20.0), (40.0, 40.0)]);
        assert_eq!(c.waits, [(20.0, 20.0), (80.0, 20.0)]);
        assert!(c.devices.ends_with("H1000") && c.devices.contains("H500.00"));
        assert_eq!(
            readout(&s, 1300),
            "00:21, 25 devices, bridge not confirmed."
        );
        assert_eq!(readout(&s, 1470), "00:24, the box was off.");
        assert_eq!(readout(&s, 1600), "00:26, 4 devices, bridge confirmed.");
        assert_eq!(readout(&s, 900), "00:15, no data.");
        // No data at all gives an empty chart, not a panic.
        chart(&Snap::default(), 0, 0, true);
    }
}
