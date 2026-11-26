use std::sync::Arc;

use crate::domain::Embedding;
use crate::ports::EmbeddingMatcher;

pub fn template_quorum_required(template_count: usize) -> usize {
    template_count.div_ceil(2)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BurstVerificationOutcome {
    pub accepted: bool,
    pub best_sim: f32,
    pub has_probe: bool,
}

pub struct VerificationDecider {
    matcher: Arc<dyn EmbeddingMatcher>,
}

impl VerificationDecider {
    pub fn new(matcher: Arc<dyn EmbeddingMatcher>) -> Self {
        Self { matcher }
    }

    pub fn verify_burst(
        &self,
        templates: &[Embedding],
        probes: &[Option<Embedding>],
    ) -> BurstVerificationOutcome {
        if templates.is_empty() || probes.is_empty() {
            return BurstVerificationOutcome {
                accepted: false,
                best_sim: 0.0,
                has_probe: false,
            };
        }

        let has_probe = probes.iter().any(|p| p.is_some());
        let mut accepted = false;
        let mut best_sim = 0.0f32;
        for probe in probes {
            let (sim, quorum) = self.evaluate_probe(probe.as_ref(), templates);
            best_sim = best_sim.max(sim);
            accepted |= quorum;
        }

        BurstVerificationOutcome {
            accepted,
            best_sim,
            has_probe,
        }
    }

    fn evaluate_probe(&self, probe: Option<&Embedding>, templates: &[Embedding]) -> (f32, bool) {
        let Some(probe) = probe else {
            return (0.0, false);
        };
        let required = template_quorum_required(templates.len());
        let mut pass_count = 0usize;
        let mut best_sim = 0.0f32;
        for template in templates {
            if let Some(s) = self.matcher.similarity(probe, template) {
                best_sim = best_sim.max(s);
            }
            if self.matcher.matches(probe, template) {
                pass_count += 1;
            }
        }
        (best_sim, pass_count >= required)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ExactMatcher;
    impl EmbeddingMatcher for ExactMatcher {
        fn matches(&self, probe: &Embedding, enrolled: &Embedding) -> bool {
            probe == enrolled
        }

        fn similarity(&self, probe: &Embedding, enrolled: &Embedding) -> Option<f32> {
            Some(if probe == enrolled { 1.0 } else { 0.0 })
        }
    }

    #[test]
    fn template_quorum_required_is_ceil_half() {
        assert_eq!(template_quorum_required(1), 1);
        assert_eq!(template_quorum_required(2), 1);
        assert_eq!(template_quorum_required(3), 2);
        assert_eq!(template_quorum_required(4), 2);
        assert_eq!(template_quorum_required(5), 3);
    }

    #[test]
    fn verify_burst_accept_on_quorum() {
        let templates = [
            Embedding::new(vec![1.0, 0.0]),
            Embedding::new(vec![0.0, 1.0]),
        ];
        let decider = VerificationDecider::new(Arc::new(ExactMatcher));
        let out = decider.verify_burst(&templates, &[Some(Embedding::new(vec![0.0, 1.0])), None]);
        assert!(out.accepted);
    }

    #[test]
    fn verify_burst_reject_when_quorum_not_met() {
        let templates = [
            Embedding::new(vec![1.0, 0.0]),
            Embedding::new(vec![0.0, 1.0]),
            Embedding::new(vec![0.0, 0.0, 1.0]),
        ];
        let decider = VerificationDecider::new(Arc::new(ExactMatcher));
        let out = decider.verify_burst(&templates, &[Some(Embedding::new(vec![0.0, 0.0, 1.0]))]);
        assert!(!out.accepted);
    }
}
