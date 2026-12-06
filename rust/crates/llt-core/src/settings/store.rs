use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;
use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::CoreError;
use crate::folders::AppFolders;

pub fn write_text_atomic(path: &Path, content: &str) -> Result<(), CoreError> {
    AppFolders::ensure_parent_dir(path)?;
    let temp_name = format!(
        "{}.{}.tmp",
        path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("settings.json"),
        Uuid::new_v4().simple()
    );
    let temp_path = path.with_file_name(temp_name);

    let write_res = fs::write(&temp_path, content.as_bytes());
    if let Err(err) = write_res {
        let _ = fs::remove_file(&temp_path);
        return Err(CoreError::Io(err));
    }

    if let Err(err) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(CoreError::Io(err));
    }

    Ok(())
}

/// Generic thread-safe JSON settings container mirroring C# `AbstractSettings<T>`.
/// - Path: `%LOCALAPPDATA%\LenovoLegionToolkit\<file_name>`
/// - Indented 2-space UTF-8 JSON without BOM
/// - Atomic writes (`<file>.<uuid>.tmp` -> rename overwrite)
/// - Corrupt file recovery: copies broken JSON to `<stem>_backup_<yyyyMMddHHmmss><ext>`
pub struct SettingsStore<T> {
    path: PathBuf,
    inner: Mutex<Option<T>>,
}

impl<T> SettingsStore<T>
where
    T: Serialize + DeserializeOwned + Default + Clone,
{
    pub fn new(folders: &AppFolders, file_name: &str) -> Self {
        Self {
            path: folders.file_in_app_data(file_name),
            inner: Mutex::new(None),
        }
    }

    pub fn from_path(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            inner: Mutex::new(None),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn get(&self) -> T {
        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(ref cached) = *guard {
            return cached.clone();
        }
        let loaded = self.load_from_disk_or_backup().unwrap_or_default();
        *guard = Some(loaded.clone());
        loaded
    }

    pub fn set(&self, value: T) {
        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = Some(value);
    }

    pub fn update<F>(&self, f: F) -> Result<T, CoreError>
    where
        F: FnOnce(&mut T),
    {
        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let state =
            guard.get_or_insert_with(|| self.load_from_disk_or_backup().unwrap_or_default());
        f(state);
        let snapshot = state.clone();
        self.save_snapshot(&snapshot)?;
        Ok(snapshot)
    }

    pub fn save(&self) -> Result<(), CoreError> {
        let snapshot = self.get();
        self.save_snapshot(&snapshot)
    }

    pub fn ensure_file_exists(&self) -> Result<(), CoreError> {
        if !self.path.exists() {
            self.save()?;
        }
        Ok(())
    }

    pub fn synchronize(&self) -> Result<(), CoreError> {
        self.save()
    }

    pub fn reset(&self) {
        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = None;
    }

    fn save_snapshot(&self, snapshot: &T) -> Result<(), CoreError> {
        let json = serde_json::to_string_pretty(snapshot)?;
        write_text_atomic(&self.path, &json)
    }

    fn load_from_disk_or_backup(&self) -> Option<T> {
        if !self.path.exists() {
            return None;
        }
        match fs::read_to_string(&self.path) {
            Ok(raw) => match serde_json::from_str::<Option<T>>(&raw) {
                Ok(Some(val)) => Some(val),
                Ok(None) | Err(_) => {
                    self.try_backup();
                    None
                }
            },
            Err(_) => {
                self.try_backup();
                None
            }
        }
    }

    fn try_backup(&self) {
        let Some(stem) = self.path.file_stem().and_then(|s| s.to_str()) else {
            return;
        };
        let ext = self
            .path
            .extension()
            .and_then(|s| s.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let backup_name = format!("{stem}_backup_{}{ext}", Utc::now().format("%Y%m%d%H%M%S"));
        let backup_path = self.path.with_file_name(backup_name);
        if !backup_path.exists() {
            let _ = fs::copy(&self.path, &backup_path);
        }
    }
}
