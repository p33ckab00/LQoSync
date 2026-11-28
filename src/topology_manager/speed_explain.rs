//! Why a subscriber has its rate (UX Phase 4B): one step for each source that the speed read
//! tried. The steps explain a rate; they never change one.
use serde::{Deserialize, Serialize};

/// The source of one speed step. The names are the wire values of the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepSource {
    AccountComment,
    ActiveComment,
    ProfileComment,
    ProfileRateLimit,
    ProfileName,
    ServerComment,
    Settings,
    SystemFallback,
    LocalPlan,
    DhcpOverride,
    ProfileBindingRate,
    RouterRateLimit,
    DefaultPlan,
    SpeedRules,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepResult {
    Used,
    /// The source has no text.
    Empty,
    /// The text has no rate in the configured format.
    NoValidRate,
    /// The source has no input: no profile or no active session.
    NotRead,
    /// The speed rules changed the rate of the source.
    Changed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeedStep {
    pub source: StepSource,
    pub text: String,
    pub result: StepResult,
    /// The rate, down and up in Mbps, for `Used` and `Changed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mbps: Option<[f64; 2]>,
}

/// The steps of one account. Equal to every other `SpeedSteps`: two accounts of one subscriber
/// must agree on their rate, not on how each read it.
#[derive(Debug, Clone, Default)]
pub struct SpeedSteps(pub Vec<SpeedStep>);

impl PartialEq for SpeedSteps {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for SpeedSteps {}

/// The speed explanation of one subscriber in the preview: the winning source and its steps.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SpeedView {
    pub source: StepSource,
    pub steps: Vec<SpeedStep>,
}

/// The explanation of one subscriber. A local plan is its only step; a fallback-node subscriber
/// without an account rate uses the default plan; else the steps of the first account. When the
/// speed rules change the rate (`max` differs from `base`), one `SpeedRules` step follows.
/// `None`: no step at all.
pub fn explain(
    steps: &[SpeedStep],
    local: Option<(&str, super::rates::RateBps)>,
    default_plan: bool,
    base: super::rates::RateBps,
    max: super::rates::RateBps,
) -> Option<SpeedView> {
    let mut out = match local {
        Some((name, rate)) => vec![rated(StepSource::LocalPlan, name, StepResult::Used, rate)],
        None if default_plan => vec![rated(StepSource::DefaultPlan, "", StepResult::Used, base)],
        None => steps.to_vec(),
    };
    let source = out
        .iter()
        .rev()
        .find(|s| s.result == StepResult::Used)?
        .source;
    if max != base {
        out.push(rated(StepSource::SpeedRules, "", StepResult::Changed, max));
    }
    Some(SpeedView { source, steps: out })
}

/// The source text for the view: at most 64 characters, "…" when cut.
pub fn cut(text: &str) -> String {
    if text.chars().count() <= 64 {
        return text.to_string();
    }
    let mut out: String = text.chars().take(63).collect();
    out.push('…');
    out
}

/// The one step of a rate authority outside the legacy chain: `Used` with the rate, else
/// `Empty` (no text) or `NoValidRate`.
pub fn authority(
    source: StepSource,
    text: &str,
    rate: Option<super::rates::RateBps>,
) -> SpeedSteps {
    SpeedSteps(vec![match rate {
        Some(rate) => rated(source, text, StepResult::Used, rate),
        None => SpeedStep {
            source,
            text: cut(text),
            result: if text.trim().is_empty() {
                StepResult::Empty
            } else {
                StepResult::NoValidRate
            },
            mbps: None,
        },
    }])
}

/// One `Used` or `Changed` step with its rate in Mbps.
pub fn rated(
    source: StepSource,
    text: &str,
    result: StepResult,
    rate: super::rates::RateBps,
) -> SpeedStep {
    SpeedStep {
        source,
        text: cut(text),
        result,
        mbps: Some([rate.down as f64 / 1e6, rate.up as f64 / 1e6]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_counts_characters() {
        let long = "é".repeat(70);
        let c = cut(&long);
        assert_eq!(c.chars().count(), 64);
        assert!(c.ends_with('…'));
        assert_eq!(cut("short"), "short");
        assert_eq!(cut(&"a".repeat(64)), "a".repeat(64), "64 characters stay");
    }

    fn rate(down: u64, up: u64) -> crate::topology_manager::rates::RateBps {
        crate::topology_manager::rates::RateBps {
            down: down * 1_000_000,
            up: up * 1_000_000,
        }
    }

    fn account_steps() -> Vec<SpeedStep> {
        vec![
            SpeedStep {
                source: StepSource::ProfileComment,
                text: "VIP gold".into(),
                result: StepResult::NoValidRate,
                mbps: None,
            },
            rated(
                StepSource::ProfileName,
                "PPP-50M",
                StepResult::Used,
                rate(50, 25),
            ),
        ]
    }

    #[test]
    fn preview_row_carries_the_steps_of_the_first_account() {
        let v = explain(&account_steps(), None, false, rate(50, 25), rate(50, 25)).unwrap();
        assert_eq!(v.source, StepSource::ProfileName);
        assert_eq!(v.steps, account_steps());
    }

    #[test]
    fn a_local_plan_is_one_step() {
        let v = explain(
            &account_steps(),
            Some(("Access 100", rate(100, 50))),
            false,
            rate(100, 50),
            rate(100, 50),
        )
        .unwrap();
        assert_eq!(v.source, StepSource::LocalPlan);
        assert_eq!(v.steps.len(), 1);
        assert_eq!(v.steps[0].text, "Access 100");
    }

    #[test]
    fn a_fallback_node_without_a_plan_uses_the_default_plan() {
        let v = explain(&[], None, true, rate(10, 2), rate(10, 2)).unwrap();
        assert_eq!(v.source, StepSource::DefaultPlan);
        assert_eq!(v.steps[0].mbps, Some([10.0, 2.0]));
        assert!(
            explain(&[], None, false, rate(10, 2), rate(10, 2)).is_none(),
            "no steps: none"
        );
    }

    #[test]
    fn the_speed_rules_add_a_changed_step() {
        let v = explain(&account_steps(), None, false, rate(50, 25), rate(40, 20)).unwrap();
        let last = v.steps.last().unwrap();
        assert_eq!(
            (last.source, last.result, last.mbps),
            (
                StepSource::SpeedRules,
                StepResult::Changed,
                Some([40.0, 20.0])
            )
        );
        assert_eq!(
            v.source,
            StepSource::ProfileName,
            "the source is the used step"
        );
    }

    #[test]
    fn steps_never_decide_equality() {
        let a = SpeedSteps(vec![SpeedStep {
            source: StepSource::ProfileName,
            text: "x".into(),
            result: StepResult::Used,
            mbps: None,
        }]);
        assert_eq!(a, SpeedSteps::default());
    }
}
