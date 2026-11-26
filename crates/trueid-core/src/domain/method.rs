use std::fmt;

use thiserror::Error;

/// Name of one configured authentication strategy (`face`, `face-ir`, `voice`).
///
/// The string is also a single path segment in the template store, so it is
/// restricted to a short ASCII token.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MethodId(String);

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
#[error("invalid authentication method id")]
pub struct MethodIdError;

impl MethodId {
    pub fn new(raw: impl AsRef<str>) -> Result<Self, MethodIdError> {
        let s = raw.as_ref();
        let mut chars = s.chars();
        let Some(first) = chars.next() else {
            return Err(MethodIdError);
        };
        if !first.is_ascii_alphanumeric() {
            return Err(MethodIdError);
        }
        if s.len() > 64 {
            return Err(MethodIdError);
        }
        if !chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(MethodIdError);
        }
        Ok(Self(s.to_string()))
    }

    /// Method id used when reading enrollments written before named methods.
    pub fn face() -> Self {
        Self("face".to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for MethodId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for MethodId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_and_path_tokens() {
        assert!(MethodId::new("").is_err());
        assert!(MethodId::new("face/ir").is_err());
        assert!(MethodId::new("-face").is_err());
        assert!(MethodId::new("a").is_ok());
        assert_eq!(MethodId::new("face-ir").unwrap().as_str(), "face-ir");
    }
}
