//! Unified reviewable-proposal contract.
//!
//! Audit note (2026-12-28, base 4158b77): the workspace had several local
//! `Proposal`/`Advice`/`Suggestion` types (audio editorial, color, rhythm),
//! each with its own shape and none with abstention as a first-class state.
//! This module is the shared contract new deterministic analysis should
//! return: payload + reasons with measured values + heuristic confidence,
//! or an abstention that says why no decision is offered.
//!
//! `confidence` is a heuristic score in `0.0..=1.0`, **not** a calibrated
//! probability. Producers must state how it is computed in their reasons.
//! Nothing is applied by this type; applying, undoing and journaling stay
//! with the caller, so a proposal is reversible by construction.

use serde::{Deserialize, Serialize};

/// One measured justification attached to a proposal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reason {
    /// Stable machine-readable code, e.g. `"ncc_peak"`, `"histogram_distance"`.
    pub code: String,
    /// Human-readable explanation with the numbers that matter.
    pub detail: String,
    /// The measured value behind the reason, when there is one.
    pub value: Option<f64>,
}

impl Reason {
    pub fn new(code: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail: detail.into(),
            value: None,
        }
    }

    pub fn measured(code: impl Into<String>, detail: impl Into<String>, value: f64) -> Self {
        Self {
            code: code.into(),
            detail: detail.into(),
            value: Some(value),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalStatus {
    /// A payload is offered for review.
    Proposed,
    /// The analysis declines to decide; `abstention` says why.
    Abstained,
}

/// A reviewable proposal: either a payload with reasons and confidence,
/// or an explicit abstention. Never both, never neither.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Proposal<T> {
    pub status: ProposalStatus,
    pub payload: Option<T>,
    /// Heuristic confidence in `0.0..=1.0` (not a calibrated probability).
    /// Always `0.0` when abstained.
    pub confidence: f64,
    pub reasons: Vec<Reason>,
    /// Why the analysis abstained, when it did.
    pub abstention: Option<Reason>,
}

fn clamp_confidence(confidence: f64) -> f64 {
    if confidence.is_finite() {
        confidence.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl<T> Proposal<T> {
    pub fn propose(payload: T, confidence: f64, reasons: Vec<Reason>) -> Self {
        Self {
            status: ProposalStatus::Proposed,
            payload: Some(payload),
            confidence: clamp_confidence(confidence),
            reasons,
            abstention: None,
        }
    }

    pub fn abstain(abstention: Reason, reasons: Vec<Reason>) -> Self {
        Self {
            status: ProposalStatus::Abstained,
            payload: None,
            confidence: 0.0,
            reasons,
            abstention: Some(abstention),
        }
    }

    pub fn is_proposed(&self) -> bool {
        self.status == ProposalStatus::Proposed && self.payload.is_some()
    }

    /// True when a human could approve this in a batch without individual
    /// inspection under the caller's confidence floor.
    pub fn is_actionable(&self, min_confidence: f64) -> bool {
        self.is_proposed() && self.confidence >= clamp_confidence(min_confidence)
    }

    /// Transform the payload, preserving status, confidence and reasons.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Proposal<U> {
        Proposal {
            status: self.status,
            payload: self.payload.map(f),
            confidence: self.confidence,
            reasons: self.reasons,
            abstention: self.abstention,
        }
    }
}

/// Review burden of a batch: what a person must actually look at.
/// This is the DPM-facing number — approving a batch should cost about
/// the same whether it holds 20 or 200 proposals, so the exceptions
/// (abstentions + low confidence) are counted explicitly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchSummary {
    pub total: usize,
    pub proposed: usize,
    pub abstained: usize,
    /// Proposed but below the confidence floor: needs individual review.
    pub low_confidence: usize,
    /// Items needing a human decision: abstained + low_confidence.
    pub review_items: usize,
}

pub fn summarize<'a, T: 'a>(
    proposals: impl IntoIterator<Item = &'a Proposal<T>>,
    min_confidence: f64,
) -> BatchSummary {
    let mut summary = BatchSummary::default();
    for proposal in proposals {
        summary.total += 1;
        if proposal.is_proposed() {
            summary.proposed += 1;
            if !proposal.is_actionable(min_confidence) {
                summary.low_confidence += 1;
            }
        } else {
            summary.abstained += 1;
        }
    }
    summary.review_items = summary.abstained + summary.low_confidence;
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proposed_carries_payload_confidence_and_reasons() {
        let p = Proposal::propose(
            42_i64,
            0.9,
            vec![Reason::measured("ncc_peak", "peak 0.90", 0.9)],
        );
        assert!(p.is_proposed());
        assert!(p.is_actionable(0.5));
        assert_eq!(p.payload, Some(42));
        assert!(p.abstention.is_none());
    }

    #[test]
    fn abstention_has_no_payload_and_zero_confidence() {
        let p: Proposal<i64> = Proposal::abstain(
            Reason::new("silence", "reference has no measurable energy"),
            vec![],
        );
        assert!(!p.is_proposed());
        assert!(!p.is_actionable(0.0));
        assert_eq!(p.confidence, 0.0);
        assert_eq!(p.abstention.as_ref().unwrap().code, "silence");
    }

    #[test]
    fn confidence_is_clamped_and_non_finite_becomes_zero() {
        assert_eq!(Proposal::propose(1, 1.7, vec![]).confidence, 1.0);
        assert_eq!(Proposal::propose(1, -0.2, vec![]).confidence, 0.0);
        assert_eq!(Proposal::propose(1, f64::NAN, vec![]).confidence, 0.0);
        assert_eq!(Proposal::propose(1, f64::INFINITY, vec![]).confidence, 0.0);
    }

    #[test]
    fn map_preserves_abstention() {
        let p: Proposal<i64> =
            Proposal::abstain(Reason::new("ambiguous", "two equal peaks"), vec![]);
        let q = p.map(|v| v.to_string());
        assert_eq!(q.status, ProposalStatus::Abstained);
        assert_eq!(q.payload, None);
    }

    #[test]
    fn batch_summary_counts_review_burden() {
        let batch = [
            Proposal::propose(1, 0.95, vec![]),
            Proposal::propose(2, 0.60, vec![]),
            Proposal::propose(3, 0.40, vec![]),
            Proposal::abstain(Reason::new("silence", "no energy"), vec![]),
        ];
        let s = summarize(batch.iter(), 0.5);
        assert_eq!(
            s,
            BatchSummary {
                total: 4,
                proposed: 3,
                abstained: 1,
                low_confidence: 1,
                review_items: 2
            }
        );
    }

    #[test]
    fn serializes_with_stable_status_names() {
        let p = Proposal::propose(7_i64, 0.5, vec![]);
        let json = serde_json::to_string(&p).unwrap();
        assert!(json.contains("\"status\":\"proposed\""), "{json}");
    }
}
