use thiserror::Error;

use crate::domain::{EnrollmentRecord, MethodId, UserId};

#[derive(Debug, Error)]
#[error("{0}")]
pub enum StoreError {
    Failed(String),
}

pub trait EnrollmentStore: Send + Sync {
    fn load(
        &self,
        user: &UserId,
        method: &MethodId,
    ) -> Result<Option<EnrollmentRecord>, StoreError>;

    fn save(&self, user: &UserId, record: &EnrollmentRecord) -> Result<(), StoreError>;
}
