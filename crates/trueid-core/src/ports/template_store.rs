use thiserror::Error;

use crate::domain::{EnrollmentRecord, MethodId, UserId};

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("{0}")]
    Failed(String),
}

pub trait TemplateStore: Send + Sync {
    fn load(
        &self,
        user: &UserId,
        method: &MethodId,
    ) -> Result<Option<EnrollmentRecord>, StoreError>;

    fn save(&self, user: &UserId, record: &EnrollmentRecord) -> Result<(), StoreError>;
}
