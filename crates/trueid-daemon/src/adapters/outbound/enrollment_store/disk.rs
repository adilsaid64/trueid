//! Records at `{root}/{uid}/{method}.json`. Payload bytes are opaque to the store.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use trueid_core::ports::{EnrollmentStore, StoreError};
use trueid_core::{ENROLLMENT_SCHEMA_VERSION, EnrollmentRecord, MethodId, UserId};

#[derive(Serialize, Deserialize)]
struct EnrollmentFile {
    schema_version: u32,
    method: String,
    pipeline_id: String,
    payload: Vec<u8>,
}

struct FsLockGuard<'a> {
    file: &'a File,
}

impl Drop for FsLockGuard<'_> {
    fn drop(&mut self) {
        let _ = unsafe { libc::flock(self.file.as_raw_fd(), libc::LOCK_UN) };
    }
}

pub struct FileEnrollmentStore {
    root: PathBuf,
    lock_file: File,
    lock: Mutex<()>,
}

impl FileEnrollmentStore {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, StoreError> {
        let root = root.into();
        fs::create_dir_all(&root).map_err(|e| {
            StoreError::Failed(format!("create enrollment dir {}: {e}", root.display()))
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

    fn read_record(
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
}

fn write_atomic(path: &Path, contents: &[u8]) -> Result<(), StoreError> {
    let parent = path.parent().ok_or_else(|| {
        StoreError::Failed(format!("enrollment path has no parent: {}", path.display()))
    })?;
    fs::create_dir_all(parent).map_err(|e| StoreError::Failed(e.to_string()))?;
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
        file.sync_all()
            .map_err(|e| StoreError::Failed(format!("sync enrollment tmp: {e}")))?;
    }
    fs::rename(&tmp, path).map_err(|e| StoreError::Failed(e.to_string()))?;
    // Ensure the rename itself is durable.
    let dir = File::open(parent).map_err(|e| {
        StoreError::Failed(format!("open enrollment dir {}: {e}", parent.display()))
    })?;
    dir.sync_all()
        .map_err(|e| StoreError::Failed(format!("sync enrollment dir: {e}")))?;
    Ok(())
}

impl EnrollmentStore for FileEnrollmentStore {
    fn load(
        &self,
        user: &UserId,
        method: &MethodId,
    ) -> Result<Option<EnrollmentRecord>, StoreError> {
        let _guards = self.acquire()?;
        let path = self.record_path(user, method);
        if path.is_file() {
            return self.read_record(&path, method);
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
    fn roundtrip_save_load_per_method() {
        let uid = UserId(91);
        let dir = temp_dir("v2");
        let _ = fs::remove_dir_all(&dir);
        let store = FileEnrollmentStore::open(&dir).unwrap();
        let method = MethodId::new("face-rgb").unwrap();
        let record = EnrollmentRecord {
            method_id: method.clone(),
            pipeline_id: "onnx:face\u{1e}rgb\u{1e}3".into(),
            payload: vec![1, 2, 3, 4],
        };
        store.save(&uid, &record).unwrap();
        assert_eq!(store.load(&uid, &method).unwrap(), Some(record));
        assert!(dir.join("91").join("face-rgb.json").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_different_method_does_not_see_the_record() {
        let uid = UserId(46);
        let dir = temp_dir("isolated");
        let _ = fs::remove_dir_all(&dir);
        let store = FileEnrollmentStore::open(&dir).unwrap();
        store
            .save(
                &uid,
                &EnrollmentRecord {
                    method_id: MethodId::new("face").unwrap(),
                    pipeline_id: "live".into(),
                    payload: vec![7],
                },
            )
            .unwrap();
        assert!(
            store
                .load(&uid, &MethodId::new("voice").unwrap())
                .unwrap()
                .is_none()
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
