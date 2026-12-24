use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformOs {
    Macos,
    Windows,
    Linux,
    Ios,
    Android,
    Harmonyos,
    Web,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformFormFactor {
    Desktop,
    Tablet,
    Mobile,
}

/// Honest runtime capability descriptor for graceful cross-platform degradation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformCapabilities {
    pub os: PlatformOs,
    pub form_factor: PlatformFormFactor,
    pub ssh_core: bool,
    pub sftp_streaming: bool,
    pub local_pty: bool,
    pub rdp_external_launcher: bool,
    pub vnc_embedded_bridge: bool,
    pub os_keychain: bool,
    pub window_vibrancy: bool,
    pub ssh_config_import: bool,
    pub notes: Vec<String>,
}

impl PlatformCapabilities {
    /// Returns compile-time capability facts for the running native target.
    pub fn for_current_target(os_keychain_available: bool) -> Self {
        #[cfg(target_os = "macos")]
        {
            Self {
                os: PlatformOs::Macos,
                form_factor: PlatformFormFactor::Desktop,
                ssh_core: true,
                sftp_streaming: true,
                local_pty: true,
                rdp_external_launcher: true,
                vnc_embedded_bridge: true,
                os_keychain: os_keychain_available,
                window_vibrancy: true,
                ssh_config_import: true,
                notes: vec![],
            }
        }
        #[cfg(target_os = "windows")]
        {
            Self {
                os: PlatformOs::Windows,
                form_factor: PlatformFormFactor::Desktop,
                ssh_core: true,
                sftp_streaming: true,
                local_pty: true,
                rdp_external_launcher: true,
                vnc_embedded_bridge: true,
                os_keychain: os_keychain_available,
                window_vibrancy: true,
                ssh_config_import: true,
                notes: vec![],
            }
        }
        #[cfg(all(target_os = "linux", not(target_env = "ohos")))]
        {
            Self {
                os: PlatformOs::Linux,
                form_factor: PlatformFormFactor::Desktop,
                ssh_core: true,
                sftp_streaming: true,
                local_pty: true,
                rdp_external_launcher: true,
                vnc_embedded_bridge: true,
                os_keychain: os_keychain_available,
                window_vibrancy: false,
                ssh_config_import: true,
                notes: vec![
                    "Linux uses CSS frosted-glass fallback instead of OS window vibrancy.".into(),
                    "External RDP launch requires xfreerdp installed on PATH.".into(),
                ],
            }
        }
        #[cfg(target_os = "ios")]
        {
            let _ = os_keychain_available;
            Self {
                os: PlatformOs::Ios,
                form_factor: PlatformFormFactor::Mobile,
                ssh_core: true,
                sftp_streaming: true,
                local_pty: false,
                rdp_external_launcher: false,
                vnc_embedded_bridge: true,
                os_keychain: false,
                window_vibrancy: false,
                ssh_config_import: false,
                notes: vec![
                    "Local interactive shell is unavailable in the iOS app sandbox.".into(),
                    "External .rdp launch is unavailable on iOS; use SSH tunnel + native RDP app."
                        .into(),
                    "iOS Keychain bridge is not wired yet; set a Master Password for rest encryption."
                        .into(),
                ],
            }
        }
        #[cfg(target_os = "android")]
        {
            let _ = os_keychain_available;
            Self {
                os: PlatformOs::Android,
                form_factor: PlatformFormFactor::Mobile,
                ssh_core: true,
                sftp_streaming: true,
                local_pty: false,
                rdp_external_launcher: false,
                vnc_embedded_bridge: true,
                os_keychain: false,
                window_vibrancy: false,
                ssh_config_import: false,
                notes: vec![
                    "Local interactive shell is unavailable in the Android app sandbox.".into(),
                    "External .rdp launch is unavailable on Android; use SSH tunnel + RDP client."
                        .into(),
                    "Android Keystore bridge is not wired yet; set a Master Password for rest encryption."
                        .into(),
                ],
            }
        }
        #[cfg(target_env = "ohos")]
        {
            let _ = os_keychain_available;
            Self {
                os: PlatformOs::Harmonyos,
                form_factor: PlatformFormFactor::Mobile,
                ssh_core: true,
                sftp_streaming: true,
                local_pty: false,
                rdp_external_launcher: false,
                vnc_embedded_bridge: false,
                os_keychain: false,
                window_vibrancy: false,
                ssh_config_import: false,
                notes: vec![
                    "HarmonyOS NEXT requires an ArkUI shell + Rust N-API bridge over kitessh-ssh/vault."
                        .into(),
                    "HUKS / Asset Store keychain adapter is pending native OHOS SDK integration."
                        .into(),
                ],
            }
        }
    }
}
