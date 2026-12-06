use std::collections::HashMap;
use std::fs;
use std::path::Path;

use quick_xml::Reader;
use quick_xml::events::Event;

use crate::CoreError;
use crate::folders::AppFolders;
use crate::settings::store::write_text_atomic;

pub const LANG_FILE_NAME: &str = "lang";
pub const DEFAULT_LOCALE: &str = "en";

#[derive(Debug, Clone, Default)]
pub struct LocalizationCatalog {
    /// Map of normalized locale (e.g. "en", "id", "zh-hans") -> (key -> localized string).
    tables: HashMap<String, HashMap<String, String>>,
    active_locale: String,
}

impl LocalizationCatalog {
    pub fn new() -> Self {
        Self {
            tables: HashMap::new(),
            active_locale: DEFAULT_LOCALE.to_string(),
        }
    }

    pub fn active_locale(&self) -> &str {
        &self.active_locale
    }

    pub fn set_active_locale(&mut self, locale: &str) {
        self.active_locale = normalize_locale(locale);
    }

    pub fn available_locales(&self) -> Vec<String> {
        let mut list: Vec<String> = self.tables.keys().cloned().collect();
        list.sort();
        list
    }

    pub fn key_count(&self, locale: &str) -> usize {
        self.tables
            .get(&normalize_locale(locale))
            .map_or(0, HashMap::len)
    }

    pub fn insert_entries(&mut self, locale: &str, entries: HashMap<String, String>) {
        let norm = normalize_locale(locale);
        self.tables.entry(norm).or_default().extend(entries);
    }

    /// Resolves key using C# ResourceManager fallback order:
    /// active locale -> base language (e.g. `zh-hans` -> `zh`) -> neutral `en` -> key itself.
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        if let Some(val) = self
            .tables
            .get(&self.active_locale)
            .and_then(|m| m.get(key))
        {
            return val.as_str();
        }
        if let Some((base, _)) = self.active_locale.split_once('-')
            && let Some(val) = self.tables.get(base).and_then(|m| m.get(key))
        {
            return val.as_str();
        }
        if let Some(val) = self.tables.get(DEFAULT_LOCALE).and_then(|m| m.get(key)) {
            return val.as_str();
        }
        key
    }

    /// Loads all `Resource[.<culture>].resx` files from one or more directories
    /// (e.g. `LenovoLegionToolkit.WPF/Resources`, `Lib/Resources`, `Lib.Automation/Resources`, `Lib.Macro/Resources`).
    pub fn load_resx_directories(&mut self, dirs: &[&Path]) -> Result<usize, CoreError> {
        let mut files_loaded = 0usize;
        for dir in dirs {
            if !dir.is_dir() {
                continue;
            }
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) != Some("resx") {
                    continue;
                }
                let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                let Some(locale) = locale_from_resx_filename(file_name) else {
                    continue;
                };
                let xml = fs::read_to_string(&path)?;
                let parsed = parse_resx_xml(&xml)?;
                self.insert_entries(&locale, parsed);
                files_loaded += 1;
            }
        }
        Ok(files_loaded)
    }

    pub fn export_json(&self) -> Result<String, CoreError> {
        Ok(serde_json::to_string_pretty(&self.tables)?)
    }

    pub fn import_json(&mut self, json: &str) -> Result<(), CoreError> {
        let parsed: HashMap<String, HashMap<String, String>> = serde_json::from_str(json)?;
        for (locale, map) in parsed {
            self.insert_entries(&locale, map);
        }
        Ok(())
    }

    pub fn load_saved_locale(folders: &AppFolders) -> Option<String> {
        let path = folders.file_in_app_data(LANG_FILE_NAME);
        fs::read_to_string(path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    pub fn save_locale(folders: &AppFolders, locale: &str) -> Result<(), CoreError> {
        let path = folders.file_in_app_data(LANG_FILE_NAME);
        write_text_atomic(&path, locale.trim())
    }
}

pub fn normalize_locale(locale: &str) -> String {
    let trimmed = locale.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        DEFAULT_LOCALE.to_string()
    } else {
        trimmed
    }
}

pub fn locale_from_resx_filename(file_name: &str) -> Option<String> {
    if file_name.eq_ignore_ascii_case("Resource.resx") {
        return Some(DEFAULT_LOCALE.to_string());
    }
    let stem = file_name.strip_suffix(".resx")?;
    let culture = stem.strip_prefix("Resource.")?;
    if culture.is_empty() {
        return None;
    }
    Some(normalize_locale(culture))
}

/// Parses a standard Microsoft ResX 2.0 XML document, extracting all string `<data name="..."><value>...</value></data>` pairs.
/// Skips `ResXFileRef` binary/file reference entries.
pub fn parse_resx_xml(xml: &str) -> Result<HashMap<String, String>, CoreError> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut entries = HashMap::new();

    let mut current_key: Option<String> = None;
    let mut in_value = false;
    let mut current_val = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => match e.name().as_ref() {
                b"data" => {
                    let mut name: Option<String> = None;
                    let mut has_type_ref = false;
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"name" {
                            if let Ok(v) = attr.unescape_value() {
                                name = Some(v.into_owned());
                            }
                        } else if attr.key.as_ref() == b"type" {
                            has_type_ref = true;
                        }
                    }
                    if !has_type_ref {
                        current_key = name;
                    } else {
                        current_key = None;
                    }
                }
                b"value" if current_key.is_some() => {
                    in_value = true;
                    current_val.clear();
                }
                _ => {}
            },
            Ok(Event::Text(e)) if in_value => {
                if let Ok(t) = e.unescape() {
                    current_val.push_str(&t);
                }
            }
            Ok(Event::CData(e)) if in_value => {
                if let Ok(t) = std::str::from_utf8(e.as_ref()) {
                    current_val.push_str(t);
                }
            }
            Ok(Event::End(ref e)) => match e.name().as_ref() {
                b"value" if in_value => {
                    in_value = false;
                    if let Some(key) = current_key.take() {
                        entries.insert(key, std::mem::take(&mut current_val));
                    }
                }
                b"data" => {
                    current_key = None;
                    in_value = false;
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(CoreError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }

    Ok(entries)
}
