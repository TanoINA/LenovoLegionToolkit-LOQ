use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{ExecutionOutput, PlutoError, PlutoVm, SandboxConfig, ScriptHost};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginPermission {
    ReadFeatures,
    WriteFeatures,
    RunActions,
    Notify,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_entry")]
    pub entry: String,
    #[serde(default)]
    pub permissions: Vec<PluginPermission>,
    #[serde(default)]
    pub min_llt_version: Option<String>,
}

fn default_entry() -> String {
    "main.pluto".to_string()
}

impl PluginManifest {
    pub fn validate(&self) -> Result<(), PlutoError> {
        if self.id.is_empty()
            || !self
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(PlutoError::InvalidPlugin(format!(
                "invalid plugin id '{}': must be non-empty ASCII alphanumeric, '-' or '_'",
                self.id
            )));
        }
        if self.name.trim().is_empty() {
            return Err(PlutoError::InvalidPlugin(
                "plugin manifest 'name' cannot be empty".to_string(),
            ));
        }
        if self.entry.contains("..")
            || self.entry.contains('/')
            || self.entry.contains('\\')
            || !self.entry.ends_with(".pluto")
        {
            return Err(PlutoError::InvalidPlugin(format!(
                "invalid plugin entry '{}': must be a relative .pluto filename in the plugin directory",
                self.entry
            )));
        }
        Ok(())
    }
}

pub struct PermissionGuardHost<H: ScriptHost> {
    inner: H,
    allowed: HashSet<PluginPermission>,
}

impl<H: ScriptHost> PermissionGuardHost<H> {
    pub fn new(inner: H, permissions: &[PluginPermission]) -> Self {
        Self {
            inner,
            allowed: permissions.iter().copied().collect(),
        }
    }

    pub fn into_inner(self) -> H {
        self.inner
    }

    pub fn inner(&self) -> &H {
        &self.inner
    }
}

impl<H: ScriptHost> ScriptHost for PermissionGuardHost<H> {
    fn version(&self) -> String {
        self.inner.version()
    }

    fn log(&mut self, message: &str) {
        self.inner.log(message);
    }

    fn get_feature(&mut self, name: &str) -> Result<String, String> {
        if !self.allowed.contains(&PluginPermission::ReadFeatures) {
            return Err("plugin lacks 'read_features' permission".to_string());
        }
        self.inner.get_feature(name)
    }

    fn set_feature(&mut self, name: &str, value: &str) -> Result<(), String> {
        if !self.allowed.contains(&PluginPermission::WriteFeatures) {
            return Err("plugin lacks 'write_features' permission".to_string());
        }
        self.inner.set_feature(name, value)
    }

    fn run_action(&mut self, name: &str) -> Result<(), String> {
        if !self.allowed.contains(&PluginPermission::RunActions) {
            return Err("plugin lacks 'run_actions' permission".to_string());
        }
        self.inner.run_action(name)
    }

    fn notify(&mut self, title: &str, body: &str) -> Result<(), String> {
        if !self.allowed.contains(&PluginPermission::Notify) {
            return Err("plugin lacks 'notify' permission".to_string());
        }
        self.inner.notify(title, body)
    }
}

pub struct LoadedPlugin<H: ScriptHost> {
    manifest: PluginManifest,
    dir: PathBuf,
    vm: PlutoVm<PermissionGuardHost<H>>,
}

impl<H: ScriptHost> LoadedPlugin<H> {
    pub fn load_from_dir(
        plugin_dir: &Path,
        host: H,
        config: SandboxConfig,
    ) -> Result<(Self, ExecutionOutput), PlutoError> {
        let manifest_path = plugin_dir.join("plugin.json");
        let manifest_raw = fs::read_to_string(&manifest_path).map_err(|e| {
            PlutoError::InvalidPlugin(format!("failed to read {}: {e}", manifest_path.display()))
        })?;
        let manifest: PluginManifest = serde_json::from_str(&manifest_raw).map_err(|e| {
            PlutoError::InvalidPlugin(format!("failed to parse {}: {e}", manifest_path.display()))
        })?;
        manifest.validate()?;

        let entry_path = plugin_dir.join(&manifest.entry);
        let source = fs::read_to_string(&entry_path).map_err(|e| {
            PlutoError::InvalidPlugin(format!("failed to read {}: {e}", entry_path.display()))
        })?;

        let guarded = PermissionGuardHost::new(host, &manifest.permissions);
        let mut vm = PlutoVm::new(guarded, config)?;
        let chunk_name = format!("={}/{}", manifest.id, manifest.entry);
        let load_out = vm.eval(&chunk_name, &source)?;
        let on_load_out = vm.call_optional_hook("on_load", None, None)?;

        let mut combined = load_out;
        combined.stdout.extend(on_load_out.stdout);
        combined.logs.extend(on_load_out.logs);
        if on_load_out.return_value.is_some() {
            combined.return_value = on_load_out.return_value;
        }

        Ok((
            Self {
                manifest,
                dir: plugin_dir.to_path_buf(),
                vm,
            },
            combined,
        ))
    }

    pub fn manifest(&self) -> &PluginManifest {
        &self.manifest
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn host(&self) -> &H {
        self.vm.host().inner()
    }

    pub fn on_event(
        &mut self,
        event_name: &str,
        payload_json: &str,
    ) -> Result<ExecutionOutput, PlutoError> {
        self.vm
            .call_optional_hook("on_event", Some(event_name), Some(payload_json))
    }

    pub fn unload(mut self) -> Result<ExecutionOutput, PlutoError> {
        self.vm.call_optional_hook("on_unload", None, None)
    }
}

pub fn discover_plugin_dirs(plugins_root: &Path) -> Result<Vec<PathBuf>, PlutoError> {
    if !plugins_root.exists() {
        return Ok(Vec::new());
    }
    let mut dirs = Vec::new();
    let entries = fs::read_dir(plugins_root).map_err(|e| {
        PlutoError::InvalidPlugin(format!(
            "failed to list plugins directory {}: {e}",
            plugins_root.display()
        ))
    })?;
    for entry in entries {
        let entry = entry
            .map_err(|e| PlutoError::InvalidPlugin(format!("failed to read plugin entry: {e}")))?;
        let path = entry.path();
        if path.is_dir() && path.join("plugin.json").is_file() {
            dirs.push(path);
        }
    }
    dirs.sort();
    Ok(dirs)
}
