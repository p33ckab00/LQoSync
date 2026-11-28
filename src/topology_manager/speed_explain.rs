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
