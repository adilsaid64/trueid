use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EmbeddingSummary {
    pub dim: usize,
    pub min: f32,
    pub max: f32,
    pub mean: f32,
    pub l2_norm: f32,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum EmbeddingError {
    #[error("embedding must not be empty")]
    Empty,
    #[error("embedding contains non-finite values")]
    NonFinite,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Embedding(Vec<f32>);

impl Embedding {
    /// Validated constructor. Rejects empty or non-finite values.
    pub fn try_new(values: Vec<f32>) -> Result<Self, EmbeddingError> {
        if values.is_empty() {
            return Err(EmbeddingError::Empty);
        }
        if values.iter().any(|x| !x.is_finite()) {
            return Err(EmbeddingError::NonFinite);
        }
        Ok(Self(values))
    }

    /// Same as [`Self::try_new`], panicking on invalid input.
    /// Prefer `try_new` for untrusted or decoded data.
    pub fn new(values: Vec<f32>) -> Self {
        Self::try_new(values).expect("embedding values must be non-empty and finite")
    }

    pub fn as_slice(&self) -> &[f32] {
        &self.0
    }

    pub fn dim(&self) -> usize {
        self.0.len()
    }

    pub fn to_vec(&self) -> Vec<f32> {
        self.0.clone()
    }

    pub fn summary(&self) -> EmbeddingSummary {
        let s = self.as_slice();
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        let mut sum = 0.0f32;
        for &x in s {
            min = min.min(x);
            max = max.max(x);
            sum += x;
        }
        let l2_norm = s.iter().map(|x| x * x).sum::<f32>().sqrt();
        EmbeddingSummary {
            dim: s.len(),
            min,
            max,
            mean: sum / s.len() as f32,
            l2_norm,
        }
    }

    pub fn try_average(embeddings: &[Self]) -> Option<Self> {
        if embeddings.is_empty() {
            return None;
        }
        let dim = embeddings[0].dim();
        if embeddings.iter().any(|e| e.dim() != dim) {
            return None;
        }
        let mut acc = vec![0.0f32; dim];
        for e in embeddings {
            for (i, x) in e.as_slice().iter().enumerate() {
                acc[i] += x;
            }
        }
        let n = embeddings.len() as f32;
        for x in &mut acc {
            *x /= n;
        }
        Self::try_new(acc).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_stats() {
        let e = Embedding::new(vec![0.0, 3.0, 4.0]);
        let s = e.summary();
        assert_eq!(s.dim, 3);
        assert_eq!(s.min, 0.0);
        assert_eq!(s.max, 4.0);
        assert!((s.mean - 7.0 / 3.0).abs() < 1e-5);
        assert!((s.l2_norm - 5.0).abs() < 1e-5);
    }

    #[test]
    fn try_average_mean() {
        let a = Embedding::new(vec![0.0, 4.0]);
        let b = Embedding::new(vec![4.0, 0.0]);
        let m = Embedding::try_average(&[a, b]).unwrap();
        assert_eq!(m.as_slice(), &[2.0, 2.0]);
    }

    #[test]
    fn try_new_rejects_empty() {
        assert_eq!(Embedding::try_new(vec![]), Err(EmbeddingError::Empty));
    }

    #[test]
    fn try_new_rejects_non_finite() {
        assert_eq!(
            Embedding::try_new(vec![1.0, f32::NAN]),
            Err(EmbeddingError::NonFinite)
        );
        assert_eq!(
            Embedding::try_new(vec![f32::INFINITY]),
            Err(EmbeddingError::NonFinite)
        );
    }
}
