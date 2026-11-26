//! Application service: choose a method, then enroll or verify.
//!
//! Driving adapters call these methods. They do not reach a camera, a model,
//! or a method payload.

use std::collections::HashMap;
use std::sync::Arc;

use crate::domain::error::DomainError;
use crate::domain::{EnrollmentRecord, MethodId, UserId};
use crate::ports::{BiometricAuthenticator, CaptureIntent, HealthStatus, TemplateStore};

use super::error::AppError;
use super::progress::{NoopProgress, Progress};

pub struct TrueIdAppDeps {
    pub methods: Vec<Arc<dyn BiometricAuthenticator>>,
    pub default_method: MethodId,
    pub template_store: Arc<dyn TemplateStore>,
}

pub struct TrueIdApp {
    methods: HashMap<MethodId, Arc<dyn BiometricAuthenticator>>,
    default_method: MethodId,
    template_store: Arc<dyn TemplateStore>,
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
            template_store: deps.template_store,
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
        match &record.pipeline_id {
            None => Err(DomainError::LegacyTemplatesRequireReenroll.into()),
            Some(stored) if stored == method.pipeline_id() => Ok(()),
            Some(stored) => Err(DomainError::PipelineMismatch(format!(
                "stored pipeline={stored}; live pipeline={}",
                method.pipeline_id()
            ))
            .into()),
        }
    }

    fn load_enrolled(
        &self,
        user: &UserId,
        method: &dyn BiometricAuthenticator,
    ) -> Result<EnrollmentRecord, AppError> {
        let record = self
            .template_store
            .load(user, method.id())?
            .ok_or(DomainError::NoEnrolledTemplate)?;
        self.ensure_compatible(method, &record)?;
        Ok(record)
    }

    fn store_capture(
        &self,
        user: &UserId,
        method: &dyn BiometricAuthenticator,
        captured: EnrollmentRecord,
    ) -> Result<(), AppError> {
        let record = EnrollmentRecord {
            method_id: method.id().clone(),
            pipeline_id: Some(method.pipeline_id().to_string()),
            payload: captured.payload,
        };
        self.template_store.save(user, &record)?;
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
        if self.template_store.load(user, method.id())?.is_some() {
            return Err(DomainError::AlreadyEnrolled.into());
        }
        let captured = method
            .capture(None, CaptureIntent::Create, progress)
            .map_err(AppError::from_method)?;
        self.store_capture(user, method.as_ref(), captured)?;
        tracing::info!(pipeline = method.pipeline_id(), "enroll: stored ok");
        Ok(())
    }

    pub fn add_template(&self, user: &UserId) -> Result<(), AppError> {
        self.add_template_with(user, None, &NoopProgress)
    }

    pub fn add_template_with(
        &self,
        user: &UserId,
        method: Option<&MethodId>,
        progress: &dyn Progress,
    ) -> Result<(), AppError> {
        let method = self.resolve(method)?;
        let span = tracing::info_span!("add_template", uid = user.0, method = %method.id());
        let _g = span.enter();
        self.require_healthy(method.as_ref())?;
        let existing = self.load_enrolled(user, method.as_ref())?;
        let captured = method
            .capture(Some(&existing), CaptureIntent::Append, progress)
            .map_err(AppError::from_method)?;
        self.store_capture(user, method.as_ref(), captured)?;
        tracing::info!("add_template: stored ok");
        Ok(())
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
