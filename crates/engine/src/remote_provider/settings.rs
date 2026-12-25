// Port of KiCad 10.0.8 common/remote_provider_settings.cpp.

use serde_json::{Value, json};

use crate::io_error::IoError;
use crate::project::backup::sha256_hex;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteProviderEntry {
    pub provider_id: String,
    pub metadata_url: String,
    pub display_name_override: String,
    pub last_account_label: String,
    pub last_auth_status: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteProviderSettings {
    pub providers: Vec<RemoteProviderEntry>,
    pub last_used_provider_id: String,
    pub destination_dir: String,
    pub library_prefix: String,
    pub add_to_global_table: bool,
}

fn normalize_provider_url(url: &str) -> String {
    let trimmed = url.trim();
    trimmed.strip_suffix('/').unwrap_or(trimmed).to_lowercase()
}

fn text(json: &Value, key: &str) -> Result<Option<String>, IoError> {
    match json.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(other) => Err(IoError::new(format!("type must be string, but is {other}"))),
    }
}

impl RemoteProviderEntry {
    pub fn to_json(&self) -> Value {
        json!({
            "provider_id": self.provider_id,
            "metadata_url": self.metadata_url,
            "display_name_override": self.display_name_override,
            "last_account_label": self.last_account_label,
            "last_auth_status": self.last_auth_status,
        })
    }

    pub fn from_json(json: &Value) -> Result<RemoteProviderEntry, IoError> {
        let mut entry = RemoteProviderEntry::default();
        entry.provider_id = text(json, "provider_id")?.unwrap_or_default();
        entry.metadata_url = text(json, "metadata_url")?.unwrap_or_default();
        entry.display_name_override = text(json, "display_name_override")?.unwrap_or_default();
        entry.last_account_label = text(json, "last_account_label")?.unwrap_or_default();
        entry.last_auth_status = text(json, "last_auth_status")?.unwrap_or_default();
        entry.metadata_url = normalize_provider_url(&entry.metadata_url);
        if entry.provider_id.is_empty() && !entry.metadata_url.is_empty() {
            entry.provider_id = RemoteProviderSettings::create_provider_id(&entry.metadata_url);
        }
        Ok(entry)
    }
}

impl Default for RemoteProviderSettings {
    fn default() -> RemoteProviderSettings {
        RemoteProviderSettings {
            providers: Vec::new(),
            last_used_provider_id: String::new(),
            destination_dir: RemoteProviderSettings::default_destination_dir(),
            library_prefix: RemoteProviderSettings::default_library_prefix(),
            add_to_global_table: false,
        }
    }
}

impl RemoteProviderSettings {
    pub fn default_destination_dir() -> String {
        "${KIPRJMOD}/RemoteLibrary".to_owned()
    }

    pub fn default_library_prefix() -> String {
        "remote".to_owned()
    }

    pub fn create_provider_id(metadata_url: &str) -> String {
        format!("provider-{}", &sha256_hex(normalize_provider_url(metadata_url).as_bytes())[..12])
    }

    pub fn find_provider_by_id(&self, provider_id: &str) -> Option<&RemoteProviderEntry> {
        self.providers.iter().find(|entry| entry.provider_id == provider_id)
    }

    pub fn find_provider_by_metadata_url(&self, metadata_url: &str) -> Option<&RemoteProviderEntry> {
        let normalized = normalize_provider_url(metadata_url);
        self.providers.iter().find(|entry| normalize_provider_url(&entry.metadata_url) == normalized)
    }

    pub fn upsert_provider(&mut self, metadata_url: &str) -> &mut RemoteProviderEntry {
        let normalized = normalize_provider_url(metadata_url);
        let at = match self.providers.iter().position(|entry| normalize_provider_url(&entry.metadata_url) == normalized) {
            Some(at) => at,
            None => {
                self.providers.push(RemoteProviderEntry {
                    provider_id: RemoteProviderSettings::create_provider_id(&normalized),
                    metadata_url: normalized,
                    last_auth_status: "signed_out".to_owned(),
                    ..RemoteProviderEntry::default()
                });
                self.providers.len() - 1
            }
        };
        &mut self.providers[at]
    }

    pub fn to_json(&self) -> Value {
        json!({
            "providers": self.providers.iter().map(RemoteProviderEntry::to_json).collect::<Vec<_>>(),
            "last_used_provider_id": self.last_used_provider_id,
            "destination_dir": self.destination_dir,
            "library_prefix": self.library_prefix,
            "add_to_global_table": self.add_to_global_table,
        })
    }

    pub fn from_json(json: &Value) -> Result<RemoteProviderSettings, IoError> {
        let mut settings = RemoteProviderSettings::default();
        if let Some(providers) = json.get("providers") {
            settings.providers = providers.as_array().ok_or("type must be array")?.iter().map(RemoteProviderEntry::from_json).collect::<Result<_, _>>()?;
        }
        if let Some(value) = text(json, "last_used_provider_id")? {
            settings.last_used_provider_id = value;
        }
        if let Some(value) = text(json, "destination_dir")? {
            settings.destination_dir = value;
        }
        if let Some(value) = text(json, "library_prefix")? {
            settings.library_prefix = value;
        }
        if let Some(value) = json.get("add_to_global_table") {
            settings.add_to_global_table = value.as_bool().ok_or_else(|| IoError::new(format!("type must be boolean, but is {value}")))?;
        }
        Ok(settings)
    }
}
