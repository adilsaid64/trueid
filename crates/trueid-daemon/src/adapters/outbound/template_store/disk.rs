//! JSON template store with process-local mutex + OS flock for multi-instance safety.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use trueid_core::ports::{StoreError, TemplateStore};
use trueid_core::{Embedding, TemplateBundle, UserId};

#[derive(Serialize, Deserialize)]
struct TemplateFile {
    #[serde(default)]
    templates: Vec<Vec<f32>>,
    /// Legacy RGB-only templates; read on load, never written.
    #[serde(default, skip_serializing)]
    rgb: Vec<Vec<f32>>,
    /// Legacy IR-only templates; read on load, never written.
    #[serde(default, skip_serializing)]
    ir: Vec<Vec<f32>>,
}

impl TemplateFile {
    fn into_bundle(self) -> TemplateBundle {
        let raw = if !self.templates.is_empty() {
            self.templates
        } else {
            self.rgb.into_iter().chain(self.ir).collect()
        };
        TemplateBundle {
            templates: raw.into_iter().map(Embedding::new).collect(),
        }
    }

    fn from_bundle(bundle: &TemplateBundle) -> Self {
        Self {
            templates: bundle.templates.iter().map(|e| e.to_vec()).collect(),
            rgb: Vec::new(),
            ir: Vec::new(),
        }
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

    fn path_for(&self, user: &UserId) -> PathBuf {
        self.root.join(format!("{}.json", user.0))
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
}

fn write_atomic(path: &Path, contents: &[u8]) -> Result<(), StoreError> {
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
    fn load_all(&self, user: &UserId) -> Result<Option<TemplateBundle>, StoreError> {
        let _guards = self.acquire()?;
        let path = self.path_for(user);
        if !path.is_file() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&path).map_err(|e| StoreError::Failed(e.to_string()))?;
        let parsed: TemplateFile =
            serde_json::from_str(&raw).map_err(|e| StoreError::Failed(e.to_string()))?;
        let bundle = parsed.into_bundle();
        if bundle.is_empty() {
            return Ok(None);
        }
        Ok(Some(bundle))
    }

    fn save_all(&self, user: &UserId, bundle: &TemplateBundle) -> Result<(), StoreError> {
        let _guards = self.acquire()?;
        let path = self.path_for(user);
        let body = TemplateFile::from_bundle(bundle);
        let json =
            serde_json::to_vec_pretty(&body).map_err(|e| StoreError::Failed(e.to_string()))?;
        write_atomic(&path, &json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn roundtrip_save_load() {
        let uid = UserId(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .subsec_nanos(),
        );
        let dir = std::env::temp_dir().join(format!("trueid-test-{}", uid.0));
        let _ = fs::remove_dir_all(&dir);
        let store = FileTemplateStore::open(&dir).unwrap();
        let emb = Embedding::new(vec![0.25, 0.5, 0.75]);
        let bundle = TemplateBundle {
            templates: vec![emb.clone()],
        };
        store.save_all(&uid, &bundle).unwrap();
        assert_eq!(store.load_all(&uid).unwrap(), Some(bundle));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_template_roundtrip() {
        let uid = UserId(43);
        let dir = std::env::temp_dir().join("trueid-multi-template-test");
        let _ = fs::remove_dir_all(&dir);
        let store = FileTemplateStore::open(&dir).unwrap();
        let a = Embedding::new(vec![1.0, 0.0]);
        let b = Embedding::new(vec![0.0, 1.0]);
        let bundle = TemplateBundle {
            templates: vec![a.clone(), b.clone()],
        };
        store.save_all(&uid, &bundle).unwrap();
        assert_eq!(store.load_all(&uid).unwrap(), Some(bundle));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_legacy_rgb_ir_fields() {
        let uid = UserId(44);
        let dir = std::env::temp_dir().join("trueid-legacy-rgb-ir-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("44.json"),
            r#"{"rgb":[[1.0,0.0]],"ir":[[0.0,1.0]]}"#,
        )
        .unwrap();
        let store = FileTemplateStore::open(&dir).unwrap();
        let loaded = store.load_all(&uid).unwrap().unwrap();
        assert_eq!(loaded.templates.len(), 2);
        assert_eq!(loaded.templates[0].as_slice(), &[1.0, 0.0]);
        assert_eq!(loaded.templates[1].as_slice(), &[0.0, 1.0]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_omits_legacy_rgb_ir_keys() {
        let uid = UserId(45);
        let dir = std::env::temp_dir().join("trueid-no-legacy-keys-test");
        let _ = fs::remove_dir_all(&dir);
        let store = FileTemplateStore::open(&dir).unwrap();
        store
            .save_all(
                &uid,
                &TemplateBundle {
                    templates: vec![Embedding::new(vec![1.0])],
                },
            )
            .unwrap();
        let raw = fs::read_to_string(dir.join("45.json")).unwrap();
        assert!(!raw.contains("\"rgb\""));
        assert!(!raw.contains("\"ir\""));
        let _ = fs::remove_dir_all(&dir);
    }
}
