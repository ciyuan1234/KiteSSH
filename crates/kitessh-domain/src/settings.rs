use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Locale {
    #[default]
    ZhCn,
    EnUs,
}

impl Locale {
    pub fn as_code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::ZhCn => Self::EnUs,
            Self::EnUs => Self::ZhCn,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeModeSetting {
    #[default]
    Light,
    Dark,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentPreset {
    #[default]
    IndigoSlate,
    CyberCyan,
    EmeraldOps,
    AmberTerm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiDensity {
    #[default]
    Comfortable,
    Compact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CursorStyleSetting {
    #[default]
    Block,
    Beam,
    Underline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalColorScheme {
    #[default]
    KiteDark,
    TokyoNight,
    CatppuccinMocha,
    SolarizedLight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardStrictness {
    #[default]
    Standard,
    Strict,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GeneralSettings {
    pub locale: Locale,
    pub theme_mode: ThemeModeSetting,
    pub accent: AccentPreset,
    pub density: UiDensity,
    pub auto_check_updates: bool,
    pub skipped_update_version: Option<String>,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            locale: Locale::ZhCn,
            theme_mode: ThemeModeSetting::Light,
            accent: AccentPreset::IndigoSlate,
            density: UiDensity::Comfortable,
            auto_check_updates: true,
            skipped_update_version: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TerminalSettings {
    pub font_family: String,
    pub font_size: f32,
    pub line_height: f32,
    pub cursor_style: CursorStyleSetting,
    pub cursor_blink: bool,
    pub color_scheme: TerminalColorScheme,
    pub scrollback_lines: u32,
    pub copy_on_select: bool,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            font_family: "JetBrains Mono".to_string(),
            font_size: 13.5,
            line_height: 1.35,
            cursor_style: CursorStyleSetting::Block,
            cursor_blink: true,
            color_scheme: TerminalColorScheme::KiteDark,
            scrollback_lines: 10_000,
            copy_on_select: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SecuritySettings {
    pub auto_lock_minutes: u32, // 0 = never
    pub default_record_audit: bool,
    pub guard_strictness: GuardStrictness,
}

impl Default for SecuritySettings {
    /// Terminal recording is opt-in: `.cast` files capture raw terminal output (which may include
    /// secrets printed by commands) and are stored unencrypted on disk. Previously persisted user
    /// choices are preserved because serialized settings always carry this field.
    fn default() -> Self {
        Self {
            auto_lock_minutes: 0,
            default_record_audit: false,
            guard_strictness: GuardStrictness::Standard,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SshOpsSettings {
    pub connect_timeout_secs: u64,
    pub keepalive_interval_secs: u64,
    pub telemetry_interval_secs: u64,
    pub show_telemetry_on_connect: bool,
    pub default_batch_concurrency: usize,
    pub default_batch_timeout_secs: u64,
}

impl Default for SshOpsSettings {
    fn default() -> Self {
        Self {
            connect_timeout_secs: 15,
            keepalive_interval_secs: 20,
            telemetry_interval_secs: 2,
            show_telemetry_on_connect: true,
            default_batch_concurrency: 5,
            default_batch_timeout_secs: 15,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SftpSettings {
    pub default_download_dir: String,
    pub resume_by_default: bool,
    pub show_hidden_files: bool,
    pub chunk_size_kib: usize,
}

impl Default for SftpSettings {
    fn default() -> Self {
        Self {
            default_download_dir: "/tmp/kitessh-downloads".to_string(),
            resume_by_default: true,
            show_hidden_files: false,
            chunk_size_kib: 128,
        }
    }
}

/// Complete persisted application configuration across all 6 settings categories.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub general: GeneralSettings,
    pub terminal: TerminalSettings,
    pub security: SecuritySettings,
    pub ssh: SshOpsSettings,
    pub sftp: SftpSettings,
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn recording_is_opt_in_for_fresh_installs() {
        assert!(!AppSettings::default().security.default_record_audit);
        // Settings JSON written before this field existed falls back to the safe default.
        let legacy: AppSettings =
            serde_json::from_str(r#"{"security":{"autoLockMinutes":5}}"#).expect("legacy json");
        assert!(!legacy.security.default_record_audit);
        assert_eq!(legacy.security.auto_lock_minutes, 5);
    }

    #[test]
    fn previously_saved_recording_choice_is_preserved() {
        let saved: AppSettings = serde_json::from_str(
            r#"{"security":{"autoLockMinutes":0,"defaultRecordAudit":true,"guardStrictness":"strict"}}"#,
        )
        .expect("saved json");
        assert!(saved.security.default_record_audit);
        assert_eq!(saved.security.guard_strictness, GuardStrictness::Strict);
        // Legacy settings JSON without updater fields defaults cleanly to auto-check enabled
        assert!(saved.general.auto_check_updates);
        assert!(saved.general.skipped_update_version.is_none());
    }
}
