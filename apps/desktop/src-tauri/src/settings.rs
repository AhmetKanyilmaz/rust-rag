use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use rust_rag_providers::native::{DEFAULT_CONTEXT_WINDOW, NativeModelConfig};
use rust_rag_providers::{GenerationSettings, ProviderKind};
use rust_rag_retrieval::LocalEmbeddingModel;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::hardware::{CustomPerformanceTuning, PerformanceProfile};

const KEYRING_SERVICE: &str = "org.rust-rag.desktop";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
#[serde(rename_all = "camelCase")]
pub struct DesktopSettings {
    pub locale: String,
    pub setup_completed: bool,
    pub provider: String,
    pub model: String,
    pub endpoint: String,
    pub native_model_path: Option<PathBuf>,
    pub native_threads: Option<usize>,
    pub native_thinking: bool,
    pub native_context_window: usize,
    pub embedding_model: String,
    pub top_k: usize,
    pub context_token_budget: usize,
    pub context_window: usize,
    pub max_output_tokens: usize,
    pub temperature: f32,
    pub offline_mode: bool,
    /// Persisted performance profile; keeps runtime tuning across restarts.
    pub performance_profile: String,
    /// Validated custom overrides, only applied for the custom profile.
    pub custom_context_tokens: Option<usize>,
    pub custom_embedding_batch_size: Option<usize>,
    pub custom_gpu_layers: Option<u32>,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            locale: "en".to_owned(),
            setup_completed: false,
            provider: "ollama".to_owned(),
            model: "qwen2.5:3b".to_owned(),
            endpoint: "http://127.0.0.1:11434".to_owned(),
            native_model_path: None,
            native_threads: None,
            native_thinking: false,
            native_context_window: DEFAULT_CONTEXT_WINDOW,
            embedding_model: "multilingual-e5-small".to_owned(),
            top_k: 5,
            context_token_budget: 4_096,
            context_window: 8_192,
            max_output_tokens: 512,
            temperature: 0.2,
            offline_mode: true,
            performance_profile: "balanced".to_owned(),
            custom_context_tokens: None,
            custom_embedding_batch_size: None,
            custom_gpu_layers: None,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsResponse {
    #[serde(flatten)]
    pub settings: DesktopSettings,
    pub api_key_configured: bool,
    pub credential_store_error: Option<String>,
}

impl DesktopSettings {
    pub fn provider_kind(&self) -> Result<ProviderKind, String> {
        ProviderKind::from_str(&self.provider).map_err(|error| error.to_string())
    }

    pub fn embedding_kind(&self) -> Result<LocalEmbeddingModel, String> {
        LocalEmbeddingModel::from_str(&self.embedding_model).map_err(|error| error.to_string())
    }

    /// Parse the persisted performance profile.
    pub fn performance_profile(&self) -> Result<PerformanceProfile, String> {
        PerformanceProfile::parse(&self.performance_profile)
    }

    /// Collect the stored custom overrides, if any were saved.
    pub fn custom_performance(&self) -> Option<CustomPerformanceTuning> {
        if self.custom_context_tokens.is_none()
            && self.custom_embedding_batch_size.is_none()
            && self.custom_gpu_layers.is_none()
        {
            return None;
        }
        Some(CustomPerformanceTuning {
            context_tokens: self.custom_context_tokens,
            embedding_batch_size: self.custom_embedding_batch_size,
            gpu_layers: self.custom_gpu_layers,
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        if !matches!(self.locale.as_str(), "en" | "tr") {
            return Err("language must be English or Turkish".to_owned());
        }
        let provider = self.provider_kind()?;
        if self.model.trim().is_empty() || self.model.len() > 256 {
            return Err("model name must contain 1 to 256 characters".to_owned());
        }
        if provider == ProviderKind::Native {
            let path = self
                .native_model_path
                .as_deref()
                .ok_or_else(|| "select a local GGUF model".to_owned())?;
            NativeModelConfig::validate_path(path).map_err(|error| error.to_string())?;
            if self.max_output_tokens >= self.native_context_window {
                return Err(
                    "maximum output must be smaller than the native context window".to_owned(),
                );
            }
        } else {
            validate_endpoint(&self.endpoint)?;
        }
        if self
            .native_threads
            .is_some_and(|threads| !(1..=256).contains(&threads))
        {
            return Err("native CPU threads must be between 1 and 256".to_owned());
        }
        self.embedding_kind()?;
        self.performance_profile()?;
        if let Some(custom) = self.custom_performance() {
            custom.validate()?;
        }
        if !(1..=50).contains(&self.top_k) {
            return Err("top-k must be between 1 and 50".to_owned());
        }
        if !(256..=65_536).contains(&self.context_token_budget)
            || !(256..=65_536).contains(&self.context_window)
            || !(256..=65_536).contains(&self.native_context_window)
        {
            return Err("context limits must be between 256 and 65536 tokens".to_owned());
        }
        if !(1..=8_192).contains(&self.max_output_tokens) {
            return Err("maximum output tokens must be between 1 and 8192".to_owned());
        }
        GenerationSettings {
            context_window: self.context_window,
            max_output_tokens: self.max_output_tokens,
            temperature: self.temperature,
        }
        .validate()
        .map_err(|error| error.to_string())?;
        if provider == ProviderKind::Ollama && self.endpoint.trim().is_empty() {
            return Err("Ollama endpoint must not be empty".to_owned());
        }
        Ok(())
    }
}

fn validate_endpoint(value: &str) -> Result<(), String> {
    if value.len() > 2_048 {
        return Err("provider endpoint must be at most 2048 characters".to_owned());
    }
    let url = Url::parse(value).map_err(|_| "provider endpoint must be a valid URL")?;
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err("provider endpoint must not contain credentials or a fragment".to_owned());
    }
    let loopback = url
        .host_str()
        .is_some_and(|host| matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]"));
    if url.scheme() != "https" && !(url.scheme() == "http" && loopback) {
        return Err("provider endpoint must use HTTPS or loopback HTTP".to_owned());
    }
    Ok(())
}

pub fn load(path: &Path) -> Result<DesktopSettings, String> {
    match fs::read(path) {
        Ok(bytes) => {
            let settings: DesktopSettings = serde_json::from_slice(&bytes)
                .map_err(|_| "desktop settings file is invalid JSON".to_owned())?;
            settings.validate()?;
            Ok(settings)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(DesktopSettings::default())
        }
        Err(_) => Err("desktop settings could not be read".to_owned()),
    }
}

pub fn save(path: &Path, settings: &DesktopSettings) -> Result<(), String> {
    settings.validate()?;
    let parent = path
        .parent()
        .ok_or_else(|| "desktop settings path has no parent directory".to_owned())?;
    fs::create_dir_all(parent).map_err(|_| "desktop settings directory could not be created")?;
    let temporary_path = temporary_path(path);
    let bytes =
        serde_json::to_vec_pretty(settings).map_err(|_| "desktop settings could not be encoded")?;
    let write_result = fs::write(&temporary_path, bytes)
        .map_err(|_| "desktop settings could not be written")
        .and_then(|()| {
            fs::rename(&temporary_path, path)
                .map_err(|_| "desktop settings could not be saved atomically")
        });
    if write_result.is_err() {
        let _ = fs::remove_file(temporary_path);
    }
    write_result.map_err(str::to_owned)
}

fn temporary_path(path: &Path) -> PathBuf {
    path.with_extension("json.tmp")
}

pub fn store_api_key(provider: ProviderKind, value: &str) -> Result<(), String> {
    if value.trim().is_empty() || value.len() > 4_096 {
        return Err("API key must contain 1 to 4096 characters".to_owned());
    }
    let entry = keyring::Entry::new(KEYRING_SERVICE, provider.id())
        .map_err(|_| "operating-system credential storage is unavailable".to_owned())?;
    entry
        .set_password(value)
        .map_err(|_| "API key could not be saved in operating-system credential storage".to_owned())
}

pub fn load_api_key(provider: ProviderKind) -> Result<Option<String>, String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, provider.id())
        .map_err(|_| "operating-system credential storage is unavailable".to_owned())?;
    match entry.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => {
            Err("API key could not be read from operating-system credential storage".to_owned())
        }
    }
}

pub fn api_key_is_configured(provider: ProviderKind) -> Result<bool, String> {
    Ok(load_api_key(provider)?.is_some())
}

pub fn remove_api_key(provider: ProviderKind) -> Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, provider.id())
        .map_err(|_| "operating-system credential storage is unavailable".to_owned())?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => {
            Err("API key could not be removed from operating-system credential storage".to_owned())
        }
    }
}

pub fn provider_timeout() -> Duration {
    Duration::from_secs(120)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_settings_are_offline_and_require_an_absolute_model_path() {
        let mut settings = DesktopSettings {
            provider: "native".to_owned(),
            endpoint: String::new(),
            ..DesktopSettings::default()
        };
        assert!(settings.validate().is_err());
        settings.native_model_path = Some(PathBuf::from("https://example.invalid/model.gguf"));
        assert!(settings.validate().is_err());
        settings.native_model_path = Some(std::env::temp_dir().join("local.gguf"));
        assert!(settings.validate().is_ok());
        assert!(settings.provider_kind().unwrap().is_local());
        assert_eq!(settings.native_context_window, 4_096);
        settings.native_threads = Some(0);
        assert!(settings.validate().is_err());
    }

    #[test]
    fn defaults_are_local_and_validate() {
        let settings = DesktopSettings::default();
        assert!(settings.offline_mode);
        assert_eq!(settings.provider, "ollama");
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn remote_http_and_endpoint_credentials_are_rejected() {
        let settings = DesktopSettings {
            endpoint: "http://example.com/v1".to_owned(),
            ..DesktopSettings::default()
        };
        assert!(settings.validate().is_err());
        let settings = DesktopSettings {
            endpoint: "https://user:password@example.com/v1".to_owned(),
            ..DesktopSettings::default()
        };
        assert!(settings.validate().is_err());
    }

    #[test]
    fn generation_limits_and_locale_are_validated() {
        let settings = DesktopSettings {
            temperature: f32::NAN,
            ..DesktopSettings::default()
        };
        assert!(settings.validate().is_err());
        let settings = DesktopSettings {
            locale: "fr".to_owned(),
            ..DesktopSettings::default()
        };
        assert!(settings.validate().is_err());
    }

    #[test]
    fn performance_profile_and_custom_overrides_persist_across_reload() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock should be after the epoch")
            .as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "rust-rag-settings-profile-{}-{unique}",
            std::process::id()
        ));
        let path = directory.join("settings.json");
        let saved = DesktopSettings {
            performance_profile: "custom".to_owned(),
            custom_context_tokens: Some(2_048),
            custom_embedding_batch_size: Some(4),
            custom_gpu_layers: Some(12),
            ..DesktopSettings::default()
        };
        assert!(saved.validate().is_ok());
        save(&path, &saved).expect("settings should save");

        // Reloading simulates an application restart.
        let reloaded = load(&path).expect("settings should load");
        assert_eq!(
            reloaded.performance_profile(),
            Ok(PerformanceProfile::Custom)
        );
        assert_eq!(
            reloaded.custom_performance(),
            Some(CustomPerformanceTuning {
                context_tokens: Some(2_048),
                embedding_batch_size: Some(4),
                gpu_layers: Some(12),
            })
        );

        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn invalid_performance_profile_and_overrides_are_rejected() {
        let unknown_profile = DesktopSettings {
            performance_profile: "turbo".to_owned(),
            ..DesktopSettings::default()
        };
        assert!(unknown_profile.validate().is_err());

        let bad_context = DesktopSettings {
            performance_profile: "custom".to_owned(),
            custom_context_tokens: Some(1),
            ..DesktopSettings::default()
        };
        assert!(bad_context.validate().is_err());

        let bad_batch = DesktopSettings {
            performance_profile: "custom".to_owned(),
            custom_embedding_batch_size: Some(0),
            ..DesktopSettings::default()
        };
        assert!(bad_batch.validate().is_err());
    }
}
