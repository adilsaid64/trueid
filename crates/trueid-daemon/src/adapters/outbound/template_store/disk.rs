//! JSON enrollment store with process-local mutex + OS flock for multi-instance safety.
//!
//! New records live at `{root}/{uid}/{method}.json` (schema 2). A legacy
//! `{root}/{uid}.json` face bundle is still readable as the `face` method and
//! is never written back.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use trueid_core::ports::{StoreError, TemplateStore};
use trueid_core::{
    ENROLLMENT_SCHEMA_VERSION, Embedding, EnrollmentRecord, MethodId, PipelineFingerprint,
    StreamModality, TemplateBundle, UserId, enrollment_from_legacy_bundle,
};

#[derive(Serialize, Deserialize)]
struct EnrollmentFile {
    #[serde(default)]
    schema_version: u32,
    method: String,
    #[serde(default)]
    pipeline_id: Option<String>,
    #[serde(default)]
    payload: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct PipelineFile {
    embedder_id: String,
    modality: String,
    embedding_dim: usize,
}

/// Shape of `{uid}.json` files written before named methods.
#[derive(Serialize, Deserialize)]
struct LegacyTemplateFile {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    pipeline: Option<PipelineFile>,
    #[serde(default)]
    templates: Vec<Vec<f32>>,
    /// Legacy RGB-only templates; read on load, never written.
    #[serde(default, skip_serializing)]
    rgb: Vec<Vec<f32>>,
    /// Legacy IR-only templates; read on load, never written.
    #[serde(default, skip_serializing)]
    ir: Vec<Vec<f32>>,
}

impl LegacyTemplateFile {
    fn into_bundle(self) -> Result<TemplateBundle, StoreError> {
        let raw = if !self.templates.is_empty() {
            self.templates
        } else {
            self.rgb.into_iter().chain(self.ir).collect()
        };
        let pipeline = match self.pipeline {
            Some(p) => Some(PipelineFingerprint {
                embedder_id: p.embedder_id,
                modality: StreamModality::parse(&p.modality).ok_or_else(|| {
                    StoreError::Failed(format!("unknown modality `{}`", p.modality))
                })?,
                embedding_dim: p.embedding_dim,
            }),
            None => None,
        };
        Ok(TemplateBundle {
            schema_version: self.schema_version,
            pipeline,
            templates: raw.into_iter().map(Embedding::new).collect(),
        })
    }
}

struct FsLockGuard<'a> {
    file: &'a File,
}

impl Drop for FsLockGuard<'_> {
    fn drop(&mut self) {
        let _ = unsafe { libc::flock(self.file.as_raw_fd(), libc::LOCK_UN) };
    }
}

pub struct FileTemplateStore {
    root: PathBuf,
    lock_file: File,
    /// Intra-process serialization (flock is per-fd; threads share the fd).
    lock: Mutex<()>,
}

impl FileTemplateStore {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, StoreError> {
        let root = root.into();
        fs::create_dir_all(&root).map_err(|e| {
            StoreError::Failed(format!("create template dir {}: {e}", root.display()))
        })?;
        let lock_path = root.join(".store.lock");
        let lock_file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|e| StoreError::Failed(format!("open store lock: {e}")))?;
        Ok(Self {
            root,
            lock_file,
            lock: Mutex::new(()),
        })
    }

    fn legacy_path(&self, user: &UserId) -> PathBuf {
        self.root.join(format!("{}.json", user.0))
    }

    fn record_path(&self, user: &UserId, method: &MethodId) -> PathBuf {
        self.root
            .join(user.0.to_string())
            .join(format!("{method}.json"))
    }

    fn acquire(&self) -> Result<(std::sync::MutexGuard<'_, ()>, FsLockGuard<'_>), StoreError> {
        let thread = self
            .lock
            .lock()
            .map_err(|_| StoreError::Failed("lock poisoned".into()))?;
        let rc = unsafe { libc::flock(self.lock_file.as_raw_fd(), libc::LOCK_EX) };
        if rc != 0 {
            return Err(StoreError::Failed(format!(
                "flock: {}",
                std::io::Error::last_os_error()
            )));
        }
        Ok((
            thread,
            FsLockGuard {
                file: &self.lock_file,
            },
        ))
    }

    fn read_v2(
        &self,
        path: &Path,
        method: &MethodId,
    ) -> Result<Option<EnrollmentRecord>, StoreError> {
        let raw = fs::read_to_string(path).map_err(|e| StoreError::Failed(e.to_string()))?;
        let parsed: EnrollmentFile =
            serde_json::from_str(&raw).map_err(|e| StoreError::Failed(e.to_string()))?;
        if parsed.schema_version != ENROLLMENT_SCHEMA_VERSION {
            return Err(StoreError::Failed(format!(
                "unsupported enrollment schema {} in {}",
                parsed.schema_version,
                path.display()
            )));
        }
        if parsed.method != method.as_str() {
            return Err(StoreError::Failed(format!(
                "enrollment method `{}` does not match path `{}`",
                parsed.method,
                method.as_str()
            )));
        }
        if parsed.payload.is_empty() {
            return Ok(None);
        }
        Ok(Some(EnrollmentRecord {
            method_id: method.clone(),
            pipeline_id: parsed.pipeline_id,
            payload: parsed.payload,
        }))
    }

    fn read_legacy(
        &self,
        path: &Path,
        method: &MethodId,
    ) -> Result<Option<EnrollmentRecord>, StoreError> {
        let raw = fs::read_to_string(path).map_err(|e| StoreError::Failed(e.to_string()))?;
        let parsed: LegacyTemplateFile =
            serde_json::from_str(&raw).map_err(|e| StoreError::Failed(e.to_string()))?;
        let bundle = parsed.into_bundle()?;
        if bundle.is_empty() {
            return Ok(None);
        }
        Ok(Some(enrollment_from_legacy_bundle(method.clone(), &bundle)))
    }
}

fn write_atomic(path: &Path, contents: &[u8]) -> Result<(), StoreError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| StoreError::Failed(e.to_string()))?;
    }
    let tmp = path.with_extension("tmp");
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| StoreError::Failed(e.to_string()))?;
        file.write_all(contents)
            .map_err(|e| StoreError::Failed(e.to_string()))?;
        file.sync_all().ok();
    }
    fs::rename(&tmp, path).map_err(|e| StoreError::Failed(e.to_string()))?;
    Ok(())
}

impl TemplateStore for FileTemplateStore {
    fn load(
        &self,
        user: &UserId,
        method: &MethodId,
    ) -> Result<Option<EnrollmentRecord>, StoreError> {
        let _guards = self.acquire()?;
        let path = self.record_path(user, method);
        if path.is_file() {
            return self.read_v2(&path, method);
        }
        if method == &MethodId::face() {
            let legacy = self.legacy_path(user);
            if legacy.is_file() {
                return self.read_legacy(&legacy, method);
            }
        }
        Ok(None)
    }

    fn save(&self, user: &UserId, record: &EnrollmentRecord) -> Result<(), StoreError> {
        let _guards = self.acquire()?;
        let path = self.record_path(user, &record.method_id);
        let body = EnrollmentFile {
            schema_version: ENROLLMENT_SCHEMA_VERSION,
            method: record.method_id.as_str().to_string(),
            pipeline_id: record.pipeline_id.clone(),
            payload: record.payload.clone(),
        };
        let json =
            serde_json::to_vec_pretty(&body).map_err(|e| StoreError::Failed(e.to_string()))?;
        write_atomic(&path, &json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("trueid-{label}-{nanos}"))
    }

    #[test]
    fn roundtrip_save_load_writes_schema_v2_per_method() {
        let uid = UserId(91);
        let dir = temp_dir("v2");
        let _ = fs::remove_dir_all(&dir);
        let store = FileTemplateStore::open(&dir).unwrap();
        let method = MethodId::new("face-rgb").unwrap();
        let record = EnrollmentRecord {
            method_id: method.clone(),
            pipeline_id: Some("onnx:face\u{1e}rgb\u{1e}3".into()),
            payload: vec![1, 2, 3, 4],
        };
        store.save(&uid, &record).unwrap();
        assert_eq!(store.load(&uid, &method).unwrap(), Some(record));
        let path = dir.join("91").join("face-rgb.json");
        assert!(path.is_file());
        assert!(!dir.join("91.json").exists());
        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"schema_version\": 2"));
        assert!(!raw.contains("\"rgb\""));
        assert!(!raw.contains("\"ir\""));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_legacy_uid_file_as_face_method() {
        let uid = UserId(44);
        let dir = temp_dir("legacy");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("44.json"),
            r#"{"templates":[[1.0,0.0]],"pipeline":{"embedder_id":"onnx:a","modality":"rgb","embedding_dim":2}}"#,
        )
        .unwrap();
        let store = FileTemplateStore::open(&dir).unwrap();
        let loaded = store.load(&uid, &MethodId::face()).unwrap().unwrap();
        let expected = enrollment_from_legacy_bundle(
            MethodId::face(),
            &TemplateBundle {
                schema_version: 0,
                pipeline: Some(PipelineFingerprint::new("onnx:a", StreamModality::Rgb, 2)),
                templates: vec![Embedding::new(vec![1.0, 0.0])],
            },
        );
        assert_eq!(loaded.pipeline_id, expected.pipeline_id);
        assert_eq!(loaded.payload, expected.payload);
        assert!(
            store
                .load(&uid, &MethodId::new("voice").unwrap())
                .unwrap()
                .is_none()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_legacy_without_pipeline_and_merged_rgb_ir() {
        let uid = UserId(45);
        let dir = temp_dir("legacy-rgb-ir");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("45.json"),
            r#"{"rgb":[[1.0,0.0]],"ir":[[0.0,1.0]]}"#,
        )
        .unwrap();
        let store = FileTemplateStore::open(&dir).unwrap();
        let loaded = store.load(&uid, &MethodId::face()).unwrap().unwrap();
        assert!(loaded.pipeline_id.is_none());
        let expected = enrollment_from_legacy_bundle(
            MethodId::face(),
            &TemplateBundle::legacy(vec![
                Embedding::new(vec![1.0, 0.0]),
                Embedding::new(vec![0.0, 1.0]),
            ]),
        );
        assert_eq!(loaded.payload, expected.payload);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v2_record_wins_over_legacy_file() {
        let uid = UserId(46);
        let dir = temp_dir("prefer-v2");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("46.json"), r#"{"templates":[[9.0]]}"#).unwrap();
        let store = FileTemplateStore::open(&dir).unwrap();
        let record = EnrollmentRecord {
            method_id: MethodId::face(),
            pipeline_id: Some("live".into()),
            payload: vec![7],
        };
        store.save(&uid, &record).unwrap();
        assert_eq!(
            store
                .load(&uid, &MethodId::face())
                .unwrap()
                .unwrap()
                .payload,
            vec![7]
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
