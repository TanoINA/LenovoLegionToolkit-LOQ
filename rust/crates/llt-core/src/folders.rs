use std::fs;
use std::path::{Path, PathBuf};

use crate::CoreError;

const APP_FOLDER_NAME: &str = "LenovoLegionToolkit";
const APP_DATA_ENV_OVERRIDE: &str = "LLT_APPDATA";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppFolders {
    program: PathBuf,
    app_data: PathBuf,
    temp: PathBuf,
}

impl AppFolders {
    pub fn resolve() -> Result<Self, CoreError> {
        let program = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_default();

        let app_data = if let Ok(custom) = std::env::var(APP_DATA_ENV_OVERRIDE) {
            if !custom.trim().is_empty() {
                PathBuf::from(custom)
            } else {
                default_app_data_dir()?
            }
        } else {
            default_app_data_dir()?
        };

        let temp = std::env::temp_dir().join(APP_FOLDER_NAME);

        fs::create_dir_all(&app_data)?;
        fs::create_dir_all(&temp)?;

        Ok(Self {
            program,
            app_data,
            temp,
        })
    }

    pub fn with_app_data(app_data: impl Into<PathBuf>) -> Result<Self, CoreError> {
        let app_data = app_data.into();
        let temp = app_data.join("_temp");
        fs::create_dir_all(&app_data)?;
        fs::create_dir_all(&temp)?;
        Ok(Self {
            program: std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .unwrap_or_default(),
            app_data,
            temp,
        })
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    pub fn app_data(&self) -> &Path {
        let _ = fs::create_dir_all(&self.app_data);
        &self.app_data
    }

    pub fn temp(&self) -> &Path {
        let _ = fs::create_dir_all(&self.temp);
        &self.temp
    }

    pub fn log_dir(&self) -> PathBuf {
        let dir = self.app_data.join("log");
        let _ = fs::create_dir_all(&dir);
        dir
    }

    pub fn plugins_dir(&self) -> PathBuf {
        let dir = self.app_data.join("Plugins");
        let _ = fs::create_dir_all(&dir);
        dir
    }

    pub fn file_in_app_data(&self, file_name: &str) -> PathBuf {
        self.app_data.join(file_name)
    }

    pub fn ensure_parent_dir(file_path: &Path) -> Result<(), CoreError> {
        if let Some(parent) = file_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        Ok(())
    }
}

fn default_app_data_dir() -> Result<PathBuf, CoreError> {
    if let Ok(local) = std::env::var("LOCALAPPDATA")
        && !local.trim().is_empty()
    {
        return Ok(PathBuf::from(local).join(APP_FOLDER_NAME));
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME"))
        && !home.trim().is_empty()
    {
        return Ok(PathBuf::from(home)
            .join("AppData")
            .join("Local")
            .join(APP_FOLDER_NAME));
    }
    Err(CoreError::PathResolution(
        "could not resolve LOCALAPPDATA directory".to_string(),
    ))
}
