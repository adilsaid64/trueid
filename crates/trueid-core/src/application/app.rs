//! Application service: resolve a method, then enroll / verify / append.

use std::collections::HashMap;
use std::sync::Arc;

use crate::domain::error::DomainError;
use crate::domain::{EnrollmentRecord, MethodId, UserId};
use crate::ports::{BiometricAuthenticator, EnrollmentStore, HealthStatus, NoopProgress, Progress};

use super::error::AppError;

pub struct TrueIdAppDeps {
    pub methods: Vec<Arc<dyn BiometricAuthenticator>>,
    pub default_method: MethodId,
    pub enrollment_store: Arc<dyn EnrollmentStore>,
}

pub struct TrueIdApp {
    methods: HashMap<MethodId, Arc<dyn BiometricAuthenticator>>,
    default_method: MethodId,
    enrollment_store: Arc<dyn EnrollmentStore>,
}

impl TrueIdApp {
    pub fn new(deps: TrueIdAppDeps) -> Result<Self, AppError> {
        if deps.methods.is_empty() {
            return Err(AppError::InvalidConfig(
                "no authentication methods configured".into(),
            ));
        }
        let mut methods = HashMap::with_capacity(deps.methods.len());
        for method in deps.methods {
            let id = method.id().clone();
            if methods.insert(id.clone(), method).is_some() {
                return Err(AppError::InvalidConfig(format!(
                    "duplicate authentication method `{id}`"
                )));
            }
        }
        if !methods.contains_key(&deps.default_method) {
            return Err(AppError::InvalidConfig(format!(
                "default method `{}` is not configured",
                deps.default_method
            )));
        }
        Ok(Self {
            methods,
            default_method: deps.default_method,
            enrollment_store: deps.enrollment_store,
        })
    }

    fn resolve(
        &self,
        method: Option<&MethodId>,
    ) -> Result<Arc<dyn BiometricAuthenticator>, AppError> {
        let id = method.unwrap_or(&self.default_method);
        self.methods
            .get(id)
            .cloned()
            .ok_or_else(|| DomainError::UnknownMethod(id.to_string()).into())
    }

    fn require_healthy(&self, method: &dyn BiometricAuthenticator) -> Result<(), AppError> {
        match method.health() {
            HealthStatus::Healthy => Ok(()),
            HealthStatus::Degraded { reason } => Err(AppError::Unhealthy(reason)),
        }
    }

    fn ensure_compatible(
        &self,
        method: &dyn BiometricAuthenticator,
        record: &EnrollmentRecord,
    ) -> Result<(), AppError> {
        if record.pipeline_id == method.pipeline_id() {
            Ok(())
        } else {
            Err(DomainError::PipelineMismatch(format!(
                "stored pipeline={}; live pipeline={}",
                record.pipeline_id,
                method.pipeline_id()
            ))
            .into())
        }
    }

    fn load_enrolled(
        &self,
        user: &UserId,
        method: &dyn BiometricAuthenticator,
    ) -> Result<EnrollmentRecord, AppError> {
        let record = self
            .enrollment_store
            .load(user, method.id())?
            .ok_or(DomainError::NoEnrollment)?;
        self.ensure_compatible(method, &record)?;
        Ok(record)
    }

    fn save(
        &self,
        user: &UserId,
        method: &dyn BiometricAuthenticator,
        payload: Vec<u8>,
    ) -> Result<(), AppError> {
        self.enrollment_store.save(
            user,
            &EnrollmentRecord {
                method_id: method.id().clone(),
                pipeline_id: method.pipeline_id().to_string(),
                payload,
            },
        )?;
        Ok(())
    }

    pub fn ping(&self) -> Result<(), AppError> {
        let method = self.resolve(None)?;
        self.require_healthy(method.as_ref())
    }

    pub fn verify(&self, user: &UserId) -> Result<bool, AppError> {
        self.verify_with(user, None, &NoopProgress)
    }

    pub fn verify_with(
        &self,
        user: &UserId,
        method: Option<&MethodId>,
        progress: &dyn Progress,
    ) -> Result<bool, AppError> {
        let method = self.resolve(method)?;
        let span = tracing::info_span!("verify", uid = user.0, method = %method.id());
        let _g = span.enter();
        self.require_healthy(method.as_ref())?;
        let record = self.load_enrolled(user, method.as_ref())?;
        method
            .verify(&record, progress)
            .map_err(AppError::from_method)
    }

    pub fn enroll(&self, user: &UserId) -> Result<(), AppError> {
        self.enroll_with(user, None, &NoopProgress)
    }

    pub fn enroll_with(
        &self,
        user: &UserId,
        method: Option<&MethodId>,
        progress: &dyn Progress,
    ) -> Result<(), AppError> {
        let method = self.resolve(method)?;
        let span = tracing::info_span!("enroll", uid = user.0, method = %method.id());
        let _g = span.enter();
        self.require_healthy(method.as_ref())?;
        if self.enrollment_store.load(user, method.id())?.is_some() {
            return Err(DomainError::AlreadyEnrolled.into());
        }
        let payload = method
            .capture(None, progress)
            .map_err(AppError::from_method)?;
        self.save(user, method.as_ref(), payload)?;
        Ok(())
    }

    pub fn append(&self, user: &UserId) -> Result<(), AppError> {
        self.append_with(user, None, &NoopProgress)
    }

    pub fn append_with(
        &self,
        user: &UserId,
        method: Option<&MethodId>,
        progress: &dyn Progress,
    ) -> Result<(), AppError> {
        let method = self.resolve(method)?;
        let span = tracing::info_span!("append", uid = user.0, method = %method.id());
        let _g = span.enter();
        self.require_healthy(method.as_ref())?;
        let existing = self.load_enrolled(user, method.as_ref())?;
        let payload = method
            .capture(Some(&existing), progress)
            .map_err(AppError::from_method)?;
        self.save(user, method.as_ref(), payload)?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
