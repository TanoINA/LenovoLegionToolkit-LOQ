use std::fs;
use std::path::Path;

use crate::CoreError;
use crate::folders::AppFolders;
use crate::settings::store::write_text_atomic;

pub const ARGS_FILE_NAME: &str = "args.txt";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppFlags {
    pub is_trace_enabled: bool,
    pub minimized: bool,
    pub skip_compatibility_check: bool,
    pub debug: bool,
    pub disable_tray_tooltip: bool,
    pub allow_all_power_modes_on_battery: bool,
    pub force_disable_rgb_keyboard_support: bool,
    pub force_disable_spectrum_keyboard_support: bool,
    pub force_disable_lenovo_lighting: bool,
    pub enable_lamp_array: bool,
    pub experimental_gpu_working_mode: bool,
    pub experimental_its_mode: bool,
    pub proxy_url: Option<String>,
    pub proxy_username: Option<String>,
    pub proxy_password: Option<String>,
    pub proxy_allow_all_certs: bool,
    pub disable_update_checker: bool,
    pub disable_conflicting_software_warning: bool,
}

impl AppFlags {
    pub fn load(startup_args: &[String], folders: &AppFolders) -> Self {
        let mut combined: Vec<String> = startup_args.to_vec();
        let args_path = folders.file_in_app_data(ARGS_FILE_NAME);
        if let Ok(content) = fs::read_to_string(&args_path) {
            for line in content.lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    combined.push(trimmed.to_string());
                }
            }
        }
        Self::parse_tokens(&combined)
    }

    pub fn parse_tokens(tokens: &[String]) -> Self {
        let bool_val = |key: &str| tokens.iter().any(|t| t == key);
        let str_val = |key: &str| -> Option<String> {
            tokens.iter().find_map(|t| {
                t.strip_prefix(key)
                    .and_then(|rest| rest.strip_prefix('='))
                    .map(str::to_string)
                    .filter(|s| !s.is_empty())
            })
        };

        let proxy_url = str_val("--proxy-url").filter(|u| is_valid_absolute_url(u));

        Self {
            is_trace_enabled: bool_val("--trace"),
            minimized: bool_val("--minimized"),
            skip_compatibility_check: bool_val("--skip-compat-check"),
            debug: bool_val("--debug"),
            disable_tray_tooltip: bool_val("--disable-tray-tooltip"),
            allow_all_power_modes_on_battery: bool_val("--allow-all-power-modes-on-battery"),
            force_disable_rgb_keyboard_support: bool_val("--force-disable-rgbkb"),
            force_disable_spectrum_keyboard_support: bool_val("--force-disable-spectrumkb"),
            force_disable_lenovo_lighting: bool_val("--force-disable-lenovolighting"),
            enable_lamp_array: bool_val("--enable-lamp-array"),
            experimental_gpu_working_mode: bool_val("--experimental-gpu-working-mode"),
            experimental_its_mode: bool_val("--experimental-its-mode"),
            proxy_url,
            proxy_username: str_val("--proxy-username"),
            proxy_password: str_val("--proxy-password"),
            proxy_allow_all_certs: bool_val("--proxy-allow-all-certs"),
            disable_update_checker: bool_val("--disable-update-checker"),
            disable_conflicting_software_warning: bool_val(
                "--disable-conflicting-software-warning",
            ),
        }
    }

    pub fn to_tokens(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.is_trace_enabled {
            out.push("--trace".to_string());
        }
        if self.minimized {
            out.push("--minimized".to_string());
        }
        if self.skip_compatibility_check {
            out.push("--skip-compat-check".to_string());
        }
        if self.debug {
            out.push("--debug".to_string());
        }
        if self.disable_tray_tooltip {
            out.push("--disable-tray-tooltip".to_string());
        }
        if self.allow_all_power_modes_on_battery {
            out.push("--allow-all-power-modes-on-battery".to_string());
        }
        if self.force_disable_rgb_keyboard_support {
            out.push("--force-disable-rgbkb".to_string());
        }
        if self.force_disable_spectrum_keyboard_support {
            out.push("--force-disable-spectrumkb".to_string());
        }
        if self.force_disable_lenovo_lighting {
            out.push("--force-disable-lenovolighting".to_string());
        }
        if self.enable_lamp_array {
            out.push("--enable-lamp-array".to_string());
        }
        if self.experimental_gpu_working_mode {
            out.push("--experimental-gpu-working-mode".to_string());
        }
        if self.experimental_its_mode {
            out.push("--experimental-its-mode".to_string());
        }
        if let Some(ref url) = self.proxy_url
            && !url.is_empty()
        {
            out.push(format!("--proxy-url={url}"));
        }
        if let Some(ref user) = self.proxy_username
            && !user.is_empty()
        {
            out.push(format!("--proxy-username={user}"));
        }
        if let Some(ref pass) = self.proxy_password
            && !pass.is_empty()
        {
            out.push(format!("--proxy-password={pass}"));
        }
        if self.proxy_allow_all_certs {
            out.push("--proxy-allow-all-certs".to_string());
        }
        if self.disable_update_checker {
            out.push("--disable-update-checker".to_string());
        }
        if self.disable_conflicting_software_warning {
            out.push("--disable-conflicting-software-warning".to_string());
        }
        out
    }

    pub fn save(&self, folders: &AppFolders) -> Result<(), CoreError> {
        let path = folders.file_in_app_data(ARGS_FILE_NAME);
        self.save_to_path(&path)
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), CoreError> {
        AppFolders::ensure_parent_dir(path)?;
        let lines = self.to_tokens();
        let body = if lines.is_empty() {
            String::new()
        } else {
            format!("{}\r\n", lines.join("\r\n"))
        };
        write_text_atomic(path, &body)
    }
}

fn is_valid_absolute_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("socks5://"))
        && url.len() > 8
}
