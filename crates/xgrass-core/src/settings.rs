//! User-editable settings persisted in `xgrass.db`.
//!
//! Stored values override the process environment on the next start. The API
//! key is kept in the database but never returned by the read endpoint:
//! callers only learn whether one is present.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::{normalize_or_create_dir, parse_thinking, Config};
use crate::db::Db;

/// The provider row every database starts with. It cannot be removed and is
/// also the migration target for the old single-provider settings.
pub const BUILTIN_PROVIDER_ID: &str = "deepseek";
pub const BUILTIN_PROVIDER_NAME: &str = "DeepSeek";
pub const BUILTIN_BASE_URL: &str = "https://api.deepseek.com";
pub const BUILTIN_MODEL: &str = "deepseek-chat";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderModel {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Provider {
    pub id: String,
    pub display_name: String,
    pub base_url: String,
    /// Stored in SQLite only. Views reduce this to `hasApiKey`.
    pub api_key: Option<String>,
    pub models: Vec<ProviderModel>,
    /// The built-in DeepSeek row; it cannot be deleted.
    pub builtin: bool,
    /// `builtin`, `catalog` or `custom`.
    pub source: String,
    /// Environment variables that can supply the API key, in lookup order.
    pub env: Vec<String>,
    /// Environment variables the provider uses to build its endpoint.
    pub base_url_env: Vec<String>,
    /// `normal` / `always`; absent keeps the default (transient errors only).
    pub retry_mode: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderInput {
    pub id: String,
    pub display_name: String,
    pub base_url: String,
    /// Absent or blank keeps the stored key.
    pub api_key: Option<String>,
    pub models: Vec<ProviderModel>,
    pub source: Option<String>,
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub base_url_env: Vec<String>,
    #[serde(default)]
    pub retry_mode: Option<String>,
}

/// The provider shape returned to the two shells: never includes the key.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderView {
    pub id: String,
    pub display_name: String,
    pub base_url: String,
    pub models: Vec<ProviderModel>,
    pub builtin: bool,
    pub source: String,
    pub has_api_key: bool,
    pub env: Vec<String>,
    pub base_url_env: Vec<String>,
    pub retry_mode: Option<String>,
}

impl Provider {
    pub fn has_api_key(&self) -> bool {
        nonempty(&self.api_key).is_some()
    }

    pub fn view(&self) -> ProviderView {
        ProviderView {
            id: self.id.clone(),
            display_name: if self.display_name.trim().is_empty() {
                self.id.clone()
            } else {
                self.display_name.clone()
            },
            base_url: self.base_url.clone(),
            models: self.models.clone(),
            builtin: self.builtin,
            source: self.source.clone(),
            has_api_key: self.has_api_key(),
            env: self.env.clone(),
            base_url_env: self.base_url_env.clone(),
            retry_mode: self.retry_mode.clone(),
        }
    }
}

/// The first non-empty environment value among `names`.
pub fn env_value(names: &[String]) -> Option<String> {
    names.iter().find_map(|name| {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        std::env::var(name)
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Legacy single-provider fields. Read once during migration; new builds
    /// store everything in `providers` + `activeProvider` / `activeModel`.
    pub provider: Option<String>,
    pub model: Option<String>,
    pub api_key: Option<String>,
    pub base_url: Option<String>,
    pub providers: Vec<Provider>,
    pub active_provider: Option<String>,
    pub active_model: Option<String>,
    pub workdir: Option<String>,
    pub thinking: Option<String>,
    /// Appearance preference: `light`, `dark` or `system`.
    pub theme: Option<String>,
    /// Palette id (`neutral`, `warm`, `forest`, `ocean`, `dusk`, `graphite`).
    pub palette: Option<String>,
}

impl Settings {
    pub fn load(db: &Db) -> Result<Self, String> {
        db.load_settings()
    }

    pub fn save(db: &Db, settings: &Settings) -> Result<(), String> {
        db.save_settings(settings)
    }

    /// Overlay a patch on the stored values. Blank fields leave the current
    /// value untouched, which is how the composer keeps a saved API key when
    /// the password box is left empty.
    pub fn merge(&mut self, patch: Settings) {
        merge_field(&mut self.provider, patch.provider);
        merge_field(&mut self.model, patch.model);
        merge_field(&mut self.api_key, patch.api_key);
        merge_field(&mut self.base_url, patch.base_url);
        merge_field(&mut self.workdir, patch.workdir);
        merge_field(&mut self.thinking, patch.thinking);
        merge_field(&mut self.theme, patch.theme);
        merge_field(&mut self.palette, patch.palette);
    }

    pub fn provider_views(&self) -> Vec<ProviderView> {
        self.providers.iter().map(Provider::view).collect()
    }

    pub fn provider(&self, id: &str) -> Option<&Provider> {
        self.providers.iter().find(|provider| provider.id == id)
    }

    /// The provider row and model the next request should use.
    ///
    /// A model id outside the provider's list is kept: the catalog only drives
    /// the picker, while a directly typed id is still sendable.
    pub fn active_model(&self) -> Option<(&Provider, &str)> {
        let id = self.active_provider.as_deref()?;
        let provider = self.provider(id)?;
        let model = self
            .active_model
            .as_deref()
            .filter(|model| !model.trim().is_empty())
            .or_else(|| provider.models.first().map(|entry| entry.id.as_str()))?;
        Some((provider, model))
    }

    /// Turn legacy `model` / `api_key` / `base_url` rows into the built-in
    /// DeepSeek provider and repair a missing active selection. Returns whether
    /// anything changed so the caller can persist the migration.
    pub fn migrate_providers(&mut self, config: &Config) -> bool {
        let mut changed = false;

        if self.providers.is_empty() {
            let model = nonempty(&self.model)
                .or_else(|| Some(config.model.trim().to_string()).filter(|value| !value.is_empty()))
                .unwrap_or_else(|| BUILTIN_MODEL.to_string());
            let base_url = nonempty(&self.base_url)
                .or_else(|| {
                    Some(config.base_url.trim().to_string()).filter(|value| !value.is_empty())
                })
                .unwrap_or_else(|| BUILTIN_BASE_URL.to_string());
            let api_key = nonempty(&self.api_key).or_else(|| config.api_key.clone());
            self.providers.push(Provider {
                id: BUILTIN_PROVIDER_ID.to_string(),
                display_name: BUILTIN_PROVIDER_NAME.to_string(),
                base_url,
                api_key,
                models: vec![ProviderModel {
                    id: model.clone(),
                    name: model,
                }],
                builtin: true,
                source: "builtin".to_string(),
                env: vec![
                    "DEEPSEEK_API_KEY".to_string(),
                    "XGRASS_API_KEY".to_string(),
                    "API_KEY".to_string(),
                ],
                base_url_env: vec!["BASE_URL".to_string(), "XGRASS_BASE_URL".to_string()],
                retry_mode: None,
            });
            self.active_provider = Some(BUILTIN_PROVIDER_ID.to_string());
            self.active_model = self.providers[0]
                .models
                .first()
                .map(|entry| entry.id.clone());
            changed = true;
        }

        // Older built-in rows predate the environment fallback fields.
        if let Some(provider) = self
            .providers
            .iter_mut()
            .find(|provider| provider.id == BUILTIN_PROVIDER_ID)
        {
            if provider.env.is_empty() {
                provider.env = vec![
                    "DEEPSEEK_API_KEY".to_string(),
                    "XGRASS_API_KEY".to_string(),
                    "API_KEY".to_string(),
                ];
                changed = true;
            }
            if provider.base_url_env.is_empty() {
                provider.base_url_env = vec!["BASE_URL".to_string(), "XGRASS_BASE_URL".to_string()];
                changed = true;
            }
        }

        let active_exists = self
            .active_provider
            .as_deref()
            .is_some_and(|id| self.provider(id).is_some());
        if !active_exists {
            if let Some(first) = self.providers.first() {
                self.active_provider = Some(first.id.clone());
                changed = true;
            }
        }

        // A model id outside the provider's list is intentional (the picker
        // lists the catalog, but a typed id is sendable), so only a missing
        // selection is repaired.
        let model_exists = self
            .active_model
            .as_deref()
            .is_some_and(|model| !model.trim().is_empty());
        if !model_exists {
            if let Some(model) = self
                .active_provider
                .as_deref()
                .and_then(|id| self.provider(id))
                .and_then(|provider| provider.models.first())
                .map(|entry| entry.id.clone())
            {
                self.active_model = Some(model);
                changed = true;
            }
        }

        // The old fields are now duplicated inside the built-in provider.
        for slot in [
            &mut self.provider,
            &mut self.model,
            &mut self.api_key,
            &mut self.base_url,
        ] {
            if slot.is_some() {
                *slot = None;
                changed = true;
            }
        }

        changed
    }

    /// Apply the stored values (after the environment has been read).
    pub fn apply_to(&self, config: &mut Config) -> Result<(), String> {
        let active = self
            .active_provider
            .as_deref()
            .and_then(|id| self.provider(id));
        if let Some(provider) = active {
            config.provider = provider.id.clone();
            config.base_url = if provider.base_url.trim().is_empty() {
                config.base_url.clone()
            } else {
                provider.base_url.trim().to_string()
            };
            // A saved key wins; otherwise the provider's own environment
            // variables supply it. A provider must not inherit another
            // provider's credential.
            config.api_key = nonempty(&provider.api_key).or_else(|| env_value(&provider.env));
            if let Some(model) = self
                .active_model
                .as_deref()
                .map(str::trim)
                .filter(|model| !model.is_empty())
                .or_else(|| provider.models.first().map(|entry| entry.id.as_str()))
            {
                config.model = model.to_string();
            }
        } else {
            if let Some(value) = nonempty(&self.provider) {
                config.provider = value;
            }
            if let Some(value) = nonempty(&self.model) {
                config.model = value;
            }
            if let Some(value) = nonempty(&self.api_key) {
                config.api_key = Some(value);
            }
            if let Some(value) = nonempty(&self.base_url) {
                config.base_url = value;
            }
        }
        if let Some(value) = nonempty(&self.workdir) {
            config.workdir = normalize_or_create_dir(Path::new(&value))?;
        }
        if let Some(value) = nonempty(&self.thinking) {
            config.thinking = parse_thinking(&value);
        }
        Ok(())
    }
}

fn merge_field(target: &mut Option<String>, value: Option<String>) {
    if let Some(value) = nonempty(&value) {
        *target = Some(value);
    }
}

fn nonempty(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpi_ai::types::ThinkingLevel;
    use std::path::PathBuf;
    use uuid::Uuid;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("xgrass-settings-{}", Uuid::new_v4()))
    }

    fn base_config(dir: &Path) -> Config {
        Config {
            provider: "env-provider".into(),
            api_key: Some("env-key".into()),
            base_url: "https://env.example".into(),
            model: "env-model".into(),
            thinking: ThinkingLevel::Off,
            workdir: dir.to_path_buf(),
            data_dir: dir.join("data"),
            port: 0,
        }
    }

    #[test]
    fn saved_provider_overrides_the_environment() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("xgrass.db")).unwrap();
        let settings = Settings {
            providers: vec![Provider {
                id: BUILTIN_PROVIDER_ID.into(),
                display_name: BUILTIN_PROVIDER_NAME.into(),
                base_url: "https://saved.example".into(),
                api_key: Some("saved-key".into()),
                models: vec![ProviderModel {
                    id: "saved-model".into(),
                    name: "Saved Model".into(),
                }],
                builtin: true,
                source: "builtin".into(),
                ..Provider::default()
            }],
            active_provider: Some(BUILTIN_PROVIDER_ID.into()),
            active_model: Some("saved-model".into()),
            thinking: Some("high".into()),
            theme: Some("dark".into()),
            palette: Some("forest".into()),
            ..Settings::default()
        };
        Settings::save(&db, &settings).unwrap();

        let mut config = base_config(&dir);
        Settings::load(&db).unwrap().apply_to(&mut config).unwrap();
        assert_eq!(config.provider, "deepseek");
        assert_eq!(config.model, "saved-model");
        assert_eq!(config.base_url, "https://saved.example");
        assert_eq!(config.api_key.as_deref(), Some("saved-key"));
        assert_eq!(config.thinking, ThinkingLevel::High);

        let reloaded = Settings::load(&db).unwrap();
        assert_eq!(reloaded.providers.len(), 1);
        assert!(reloaded.providers[0].has_api_key());
        assert_eq!(reloaded.theme.as_deref(), Some("dark"));
        assert_eq!(reloaded.palette.as_deref(), Some("forest"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_settings_become_the_builtin_provider() {
        let dir = temp_dir();
        let config = base_config(&dir);
        let mut settings = Settings {
            model: Some("legacy-model".into()),
            api_key: Some("legacy-key".into()),
            base_url: Some("https://legacy.example".into()),
            ..Settings::default()
        };
        assert!(settings.migrate_providers(&config));
        assert_eq!(settings.providers.len(), 1);
        let provider = &settings.providers[0];
        assert_eq!(provider.id, BUILTIN_PROVIDER_ID);
        assert!(provider.builtin);
        assert_eq!(provider.base_url, "https://legacy.example");
        assert_eq!(provider.models[0].id, "legacy-model");
        assert_eq!(settings.active_model.as_deref(), Some("legacy-model"));
        assert!(settings.model.is_none());
        assert!(settings.api_key.is_none());

        // A second run is stable.
        assert!(!settings.migrate_providers(&config));
    }

    #[test]
    fn legacy_defaults_fall_back_to_the_builtin_values() {
        let dir = temp_dir();
        let config = base_config(&dir);
        let mut settings = Settings::default();
        assert!(settings.migrate_providers(&config));
        let provider = &settings.providers[0];
        assert_eq!(provider.base_url, "https://env.example");
        assert_eq!(provider.models[0].id, "env-model");
        assert_eq!(settings.active_model.as_deref(), Some("env-model"));
    }

    #[test]
    fn unlisted_active_model_is_kept_and_an_empty_catalog_still_applies() {
        let dir = temp_dir();
        let mut config = base_config(&dir);
        let settings = Settings {
            providers: vec![Provider {
                id: "gateway".into(),
                display_name: "Gateway".into(),
                base_url: "https://gateway.example/v1".into(),
                api_key: Some("saved-key".into()),
                models: vec![],
                builtin: false,
                source: "custom".into(),
                ..Provider::default()
            }],
            active_provider: Some("gateway".into()),
            active_model: Some("typed-outside-catalog".into()),
            ..Settings::default()
        };
        settings.apply_to(&mut config).unwrap();
        assert_eq!(config.provider, "gateway");
        assert_eq!(config.base_url, "https://gateway.example/v1");
        assert_eq!(config.model, "typed-outside-catalog");
        assert_eq!(config.api_key.as_deref(), Some("saved-key"));
    }

    #[test]
    fn env_value_skips_blank_and_missing_names() {
        std::env::set_var("XGRASS_TEST_ENV_PRESENT", "  token  ");
        std::env::set_var("XGRASS_TEST_ENV_BLANK", "   ");
        std::env::remove_var("XGRASS_TEST_ENV_ABSENT");
        assert_eq!(
            env_value(&[
                "XGRASS_TEST_ENV_BLANK".into(),
                "XGRASS_TEST_ENV_PRESENT".into(),
            ]),
            Some("token".into())
        );
        assert!(env_value(&["XGRASS_TEST_ENV_ABSENT".into()]).is_none());
        std::env::remove_var("XGRASS_TEST_ENV_PRESENT");
        std::env::remove_var("XGRASS_TEST_ENV_BLANK");
    }

    #[test]
    fn blank_patch_keeps_the_existing_api_key() {
        let mut settings = Settings {
            api_key: Some("old-key".into()),
            ..Settings::default()
        };
        settings.merge(Settings {
            api_key: Some("  ".into()),
            ..Settings::default()
        });
        assert_eq!(settings.api_key.as_deref(), Some("old-key"));
        settings.merge(Settings {
            api_key: Some("new-key".into()),
            ..Settings::default()
        });
        assert_eq!(settings.api_key.as_deref(), Some("new-key"));
    }
}
