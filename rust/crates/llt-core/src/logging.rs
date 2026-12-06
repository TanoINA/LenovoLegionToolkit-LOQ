use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{Local, Utc};

use crate::CoreError;
use crate::folders::AppFolders;

pub struct LltLogger {
    folder_path: PathBuf,
    log_path: PathBuf,
    trace_enabled: AtomicBool,
    lock: Mutex<()>,
}

impl LltLogger {
    pub fn new(folders: &AppFolders, trace_enabled: bool) -> Self {
        let folder_path = folders.log_dir();
        let file_name = format!("log_{}.txt", Utc::now().format("%Y_%m_%d_%H_%M_%S"));
        let log_path = folder_path.join(file_name);
        Self {
            folder_path,
            log_path,
            trace_enabled: AtomicBool::new(trace_enabled),
            lock: Mutex::new(()),
        }
    }

    pub fn is_trace_enabled(&self) -> bool {
        self.trace_enabled.load(Ordering::Relaxed)
    }

    pub fn set_trace_enabled(&self, enabled: bool) {
        self.trace_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn log_path(&self) -> &Path {
        &self.log_path
    }

    pub fn trace(&self, file: &str, line: u32, caller: &str, message: &str) {
        if !self.is_trace_enabled() {
            return;
        }
        let file_name = Path::new(file)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(file);
        let formatted = format!(
            "[{}] [Thread Id: {:?}] [{}#{}:{}] {}",
            Local::now().format("%d/%m/%Y %H:%M:%S%.3f"),
            std::thread::current().id(),
            file_name,
            line,
            caller,
            message
        );

        let _guard = match self.lock.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let _ = self.append_line(&formatted);
    }

    pub fn error_report(&self, header: &str, details: &str) -> Result<PathBuf, CoreError> {
        let _guard = match self.lock.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        fs::create_dir_all(&self.folder_path)?;
        let path = self.folder_path.join(format!(
            "error_{}.txt",
            Utc::now().format("%Y_%m_%d_%H_%M_%S")
        ));
        let body = format!("{header}\r\n=== Exception ===\r\n{details}\r\n");
        fs::write(&path, body)?;
        Ok(path)
    }

    fn append_line(&self, line: &str) -> Result<(), CoreError> {
        let write_once = || -> std::io::Result<()> {
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.log_path)?;
            writeln!(file, "{line}")
        };

        if let Err(err) = write_once() {
            if err.kind() == std::io::ErrorKind::NotFound {
                fs::create_dir_all(&self.folder_path)?;
                write_once()?;
            } else {
                return Err(CoreError::Io(err));
            }
        }
        Ok(())
    }
}
