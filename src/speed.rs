//! Speed rules and rate values.

use crate::settings::SpeedCfg;
use anyhow::{Context, Result, bail};
use regex::Regex;

/// A download and upload rate in Mbps.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Rate {
    pub down: f64,
    pub up: f64,
}

/// LibreQoS rejects a min below 0.1 and a max below 0.2.
const MIN_FLOOR: f64 = 0.1;
const MAX_FLOOR: f64 = 0.2;

pub fn round3(x: f64) -> f64 {
    format!("{x:.3}").parse().unwrap_or(x)
}

/// Rate text for the CSV: 3 decimals at most, no trailing zeros ("50", "157.5").
pub fn fmt_rate(x: f64) -> String {
    let s = format!("{x:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The four rates of one circuit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CircuitRates {
    pub down_min: f64,
    pub up_min: f64,
    pub down_max: f64,
    pub up_max: f64,
}

/// Circuit rates from the max rate. The floors keep LibreQoS from rejecting them.
pub fn circuit_rates(max: Rate, min_pct: f64) -> CircuitRates {
    let down_max = round3(max.down).max(MAX_FLOOR);
    let up_max = round3(max.up).max(MAX_FLOOR);
    CircuitRates {
        down_min: round3(max.down * min_pct).max(MIN_FLOOR).min(down_max),
        up_min: round3(max.up * min_pct).max(MIN_FLOOR).min(up_max),
        down_max,
        up_max,
    }
}

/// Mbps for a number and a unit letter. An empty unit means Mbps.
fn to_mbps(number: f64, unit: &str) -> f64 {
    match unit.to_ascii_lowercase().as_str() {
        "k" => number / 1000.0,
        "g" => number * 1000.0,
        _ => number,
    }
}

/// Parse "A/B" values with an optional unit. Returns the two values in text order.
/// A number with no unit is divided by `unitless` (units in one Mbps).
fn parse_pair(token: &str, unitless: f64) -> Option<(f64, f64)> {
    let (a, b) = token.split_once('/')?;
    let one = |t: &str| -> Option<f64> {
        let t = t.trim();
        let split = t
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(t.len());
        let (num, unit) = t.split_at(split);
        if num.is_empty() || unit.len() > 1 || !unit.chars().all(|c| "kKmMgG".contains(c)) {
            return None;
        }
        let n: f64 = num.parse().ok()?;
        Some(if unit.is_empty() {
            n / unitless
        } else {
            to_mbps(n, unit)
        })
    };
    Some((one(a)?, one(b)?))
}

/// `A/B` in download/upload order. A number with no unit is Mbps.
pub fn parse_rate(s: &str) -> Option<Rate> {
    let (down, up) = parse_pair(s.trim(), 1.0)?;
    usable(Rate { down, up })
}

/// A very long digit run parses to infinity.
fn finite(r: Rate) -> Option<Rate> {
    (r.down.is_finite() && r.up.is_finite()).then_some(r)
}

/// A usable rate is finite and above zero.
fn usable(r: Rate) -> Option<Rate> {
    finite(r).filter(|r| r.down > 0.0 && r.up > 0.0)
}

/// The first source that gives a rate: the rate and the index of that source.
pub fn first_rate<T: Copy>(
    sources: &[T],
    read: impl Fn(T) -> Option<Rate>,
) -> Option<(Rate, usize)> {
    sources
        .iter()
        .enumerate()
        .find_map(|(i, &s)| read(s).map(|r| (r, i)))
}

/// Speed parser with the regexes compiled one time.
#[derive(Debug, Clone)]
pub struct SpeedParser {
    pipe: Regex,
    pair: Regex,
    single: Regex,
    profile_name: Regex,
    routeros_rx_tx: bool,
}

/// The accepted values of `rate_limit_order`.
fn rx_tx(order: &str) -> Result<bool> {
    match order {
        "routeros_rx_tx" => Ok(true),
        "download_upload" => Ok(false),
        o => bail!("speed.rate_limit_order \"{o}\" is not routeros_rx_tx or download_upload"),
    }
}

impl SpeedParser {
    pub fn new(cfg: &SpeedCfg) -> Result<Self> {
        let num = r"(\d+(?:\.\d+)?)";
        let profile_name = Regex::new(&cfg.profile_name_regex)
            .context("speed.profile_name_regex does not compile")?;
        if profile_name.captures_len() < 2 {
            bail!("speed.profile_name_regex needs a capture group for the number");
        }
        Ok(Self {
            pipe: Regex::new(&format!(r"(?i)\|\s*{num}([kmg])/{num}([kmg])\b"))?,
            pair: Regex::new(&format!(r"(?i){num}([kmg])/{num}([kmg])\b"))?,
            single: Regex::new(&format!(r"(?i){num}m\b"))?,
            profile_name,
            routeros_rx_tx: rx_tx(&cfg.rate_limit_order)?,
        })
    }

    /// The first speed in a comment, as written (a zero value is kept).
    fn comment_raw(&self, s: &str) -> Option<Rate> {
        for re in [&self.pipe, &self.pair] {
            if let Some(c) = re.captures(s) {
                let v = |i: usize, u: usize| to_mbps(c[i].parse().unwrap_or(0.0), &c[u]);
                return finite(Rate {
                    down: v(1, 2),
                    up: v(3, 4),
                });
            }
        }
        let c = self.single.captures(s)?;
        let v: f64 = c[1].parse().ok()?;
        finite(Rate { down: v, up: v })
    }

    /// Speed from a comment, in download/upload order. A zero speed gives no rate.
    pub fn comment(&self, s: &str) -> Option<Rate> {
        self.comment_raw(s).and_then(usable)
    }

    /// The comment has a speed with a zero value, for example `10M/0M`.
    pub fn zero_rate(&self, s: &str) -> bool {
        self.comment_raw(s)
            .is_some_and(|r| r.down <= 0.0 || r.up <= 0.0)
    }

    /// Speed from a RouterOS `rate-limit` value. Only the first rate pair counts.
    /// A number with no unit is bps, as in lqosync3.
    pub fn rate_limit(&self, s: &str) -> Option<Rate> {
        let (a, b) = parse_pair(s.split_whitespace().next()?, 1_000_000.0)?;
        usable(if self.routeros_rx_tx {
            Rate { down: b, up: a }
        } else {
            Rate { down: a, up: b }
        })
    }

    /// Speed from a profile name: the last match of `profile_name_regex`.
    pub fn profile_name(&self, s: &str) -> Option<Rate> {
        let c = self.profile_name.captures_iter(s).last()?;
        let number: f64 = c.get(1)?.as_str().parse().ok()?;
        let v = to_mbps(number, c.get(2).map_or("", |m| m.as_str()));
        usable(Rate { down: v, up: v })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parser() -> SpeedParser {
        SpeedParser::new(&SpeedCfg::default()).unwrap()
    }
    fn legacy() -> SpeedParser {
        let cfg = SpeedCfg {
            rate_limit_order: "download_upload".into(),
            ..SpeedCfg::default()
        };
        SpeedParser::new(&cfg).unwrap()
    }
    fn r(down: f64, up: f64) -> Rate {
        Rate { down, up }
    }

    #[test]
    fn comment_forms() {
        let p = parser();
        assert_eq!(p.comment("Juan |15M/5M"), Some(r(15.0, 5.0)));
        assert_eq!(p.comment("20M/10M"), Some(r(20.0, 10.0)));
        assert_eq!(p.comment("25M"), Some(r(25.0, 25.0)));
        assert_eq!(p.comment("x 10M/2M |25M/5M"), Some(r(25.0, 5.0)));
        assert_eq!(p.comment("1G/500M"), Some(r(1000.0, 500.0)));
        assert_eq!(p.comment("|100k/50k"), Some(r(0.1, 0.05)));
        for no in ["no speed", "512k", "Wifi 5G", "Room 5Main", ""] {
            assert_eq!(p.comment(no), None, "{no}");
        }
    }

    #[test]
    fn zero_comment_falls_through() {
        let p = parser();
        assert_eq!(p.comment("0M/0M"), None);
        assert_eq!(p.comment("Plan 0M"), None);
        let got = first_rate(&[0, 1], |i| {
            if i == 0 {
                p.comment("0M/0M")
            } else {
                parse_rate("10M/10M")
            }
        });
        assert_eq!(got, Some((r(10.0, 10.0), 1)));
    }

    #[test]
    fn routeros_rate_limit_is_rx_tx() {
        let p = parser();
        // rx = upload of the client.
        assert_eq!(p.rate_limit("5M/15M"), Some(r(15.0, 5.0)));
        assert_eq!(
            p.rate_limit("2M/10M 4M/20M 1M/8M 10/10"),
            Some(r(10.0, 2.0))
        );
        // A number with no unit is bps, as RouterOS writes it.
        assert_eq!(p.rate_limit("50000000/25000000"), Some(r(25.0, 50.0)));
        assert_eq!(p.rate_limit("512k/2000000"), Some(r(2.0, 0.512)));
        assert_eq!(p.rate_limit("10M"), None);
        assert_eq!(p.rate_limit("0/0"), None);
        assert_eq!(legacy().rate_limit("10M/2M"), Some(r(10.0, 2.0)));
    }

    #[test]
    fn bad_order_is_an_error() {
        let cfg = SpeedCfg {
            rate_limit_order: "x".into(),
            ..SpeedCfg::default()
        };
        assert!(SpeedParser::new(&cfg).is_err());
    }

    #[test]
    fn profile_name_regex() {
        let p = parser();
        assert_eq!(p.profile_name("Tier-15M-WAN1"), Some(r(15.0, 15.0)));
        assert_eq!(p.profile_name("1G-Max"), None); // default regex needs the M unit
        assert_eq!(p.profile_name("Gold"), None);
    }

    #[test]
    fn circuit_rate_floors() {
        let c = circuit_rates(r(0.1, 50.0), 0.10);
        assert_eq!(
            (c.down_max, c.down_min, c.up_max, c.up_min),
            (0.2, 0.1, 50.0, 5.0)
        );
    }

    #[test]
    fn parse_rate_forms() {
        assert_eq!(parse_rate("512k/1M"), Some(r(0.512, 1.0)));
        assert_eq!(parse_rate("15/15"), Some(r(15.0, 15.0)));
        assert_eq!(parse_rate("10m/5m"), Some(r(10.0, 5.0)));
        for no in ["0/0", "1.2.3/1", "10M/10M junk", ""] {
            assert_eq!(parse_rate(no), None, "{no}");
        }
    }

    #[test]
    fn first_rate_none_cases() {
        assert_eq!(first_rate(&[0, 1], |_| None), None);
        assert_eq!(first_rate(&[] as &[u8], |_| parse_rate("1/1")), None);
    }

    #[test]
    fn regex_without_group_is_an_error() {
        let cfg = SpeedCfg {
            profile_name_regex: "M".into(),
            ..SpeedCfg::default()
        };
        assert!(SpeedParser::new(&cfg).is_err());
    }

    #[test]
    fn zero_rate_finds_a_zero_speed_comment() {
        let p = parser();
        assert!(p.zero_rate("|10M/0M") && p.zero_rate("Plan 0M"));
        assert!(!p.zero_rate("10M/2M") && !p.zero_rate("no speed"));
    }

    #[test]
    fn fmt() {
        assert_eq!(fmt_rate(50.0), "50");
        assert_eq!(fmt_rate(157.5), "157.5");
        assert_eq!(fmt_rate(0.1 + 0.2), "0.3");
        assert_eq!(fmt_rate(0.0), "0");
    }

    #[test]
    fn overlong_number_is_no_rate() {
        let big = format!("{}M", "9".repeat(400));
        let p = parser();
        assert_eq!(p.comment(&big), None);
        assert_eq!(p.rate_limit(&format!("{big}/{big}")), None);
    }
}
