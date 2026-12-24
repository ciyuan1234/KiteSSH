use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

/// Strongly typed domain errors across vault, SSH, SFTP, telemetry, tunnel, batch, and audit engines.
#[derive(Debug, Error)]
pub enum DomainError {
    #[error("vault is not initialized")]
    VaultNotInitialized,

    #[error("vault is already initialized")]
    VaultAlreadyInitialized,

    #[error("vault is locked")]
    VaultLocked,

    #[error("invalid master password")]
    InvalidMasterPassword,

    #[error("cryptography error: {0}")]
    Crypto(String),

    #[error("keychain error: {0}")]
    Keychain(String),

    #[error("storage error: {0}")]
    Storage(String),

    #[error("resource not found: {0}")]
    NotFound(String),

    #[error("validation error: {0}")]
    Validation(String),

    #[error("cyclic jump host chain detected: {0:?}")]
    CyclicJumpChain(Vec<Uuid>),

    #[error("host key verification required for {host}:{port} ({key_type} {fingerprint})")]
    HostKeyVerificationRequired {
        host: String,
        port: u16,
        key_type: String,
        fingerprint: String,
    },

    #[error(
        "SECURITY ALERT: host key mismatch for {host}:{port} ({key_type}): expected {expected_fingerprint}, got {actual_fingerprint}"
    )]
    HostKeyMismatch {
        host: String,
        port: u16,
        key_type: String,
        expected_fingerprint: String,
        actual_fingerprint: String,
    },

    #[error("ssh connection error: {0}")]
    SshConnection(String),

    #[error("ssh authentication failed: {0}")]
    SshAuthFailed(String),

    #[error("ssh channel error: {0}")]
    SshChannel(String),

    #[error("sftp error: {0}")]
    Sftp(String),

    #[error("transfer cancelled: {0}")]
    TransferCancelled(Uuid),

    #[error("tunnel error: {0}")]
    Tunnel(String),

    #[error("critical command blocked ({reason}); confirmation required")]
    DangerousCommandBlocked {
        command: String,
        reason: String,
        confirm_token: String,
    },

    #[error("operation timed out: {0}")]
    Timeout(String),

    #[error("audit error: {0}")]
    Audit(String),
}

/// Serializable error envelope returned across the Tauri IPC boundary.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

impl From<DomainError> for ApiError {
    fn from(err: DomainError) -> Self {
        let message = err.to_string();
        match err {
            DomainError::VaultNotInitialized => Self::simple("VAULT_NOT_INITIALIZED", message),
            DomainError::VaultAlreadyInitialized => {
                Self::simple("VAULT_ALREADY_INITIALIZED", message)
            }
            DomainError::VaultLocked => Self::simple("VAULT_LOCKED", message),
            DomainError::InvalidMasterPassword => Self::simple("INVALID_MASTER_PASSWORD", message),
            DomainError::Crypto(_) => Self::simple("CRYPTO_ERROR", message),
            DomainError::Keychain(_) => Self::simple("KEYCHAIN_ERROR", message),
            DomainError::Storage(_) => Self::simple("STORAGE_ERROR", message),
            DomainError::NotFound(_) => Self::simple("NOT_FOUND", message),
            DomainError::Validation(_) => Self::simple("VALIDATION_ERROR", message),
            DomainError::CyclicJumpChain(chain) => Self {
                code: "CYCLIC_JUMP_CHAIN".into(),
                message,
                details: Some(serde_json::json!({ "chain": chain })),
            },
            DomainError::HostKeyVerificationRequired {
                host,
                port,
                key_type,
                fingerprint,
            } => Self {
                code: "HOST_KEY_VERIFICATION_REQUIRED".into(),
                message,
                details: Some(serde_json::json!({
                    "host": host,
                    "port": port,
                    "keyType": key_type,
                    "fingerprint": fingerprint,
                })),
            },
            DomainError::HostKeyMismatch {
                host,
                port,
                key_type,
                expected_fingerprint,
                actual_fingerprint,
            } => Self {
                code: "HOST_KEY_MISMATCH".into(),
                message,
                details: Some(serde_json::json!({
                    "host": host,
                    "port": port,
                    "keyType": key_type,
                    "expectedFingerprint": expected_fingerprint,
                    "actualFingerprint": actual_fingerprint,
                })),
            },
            DomainError::SshConnection(_) => Self::simple("SSH_CONNECTION_ERROR", message),
            DomainError::SshAuthFailed(_) => Self::simple("SSH_AUTH_FAILED", message),
            DomainError::SshChannel(_) => Self::simple("SSH_CHANNEL_ERROR", message),
            DomainError::Sftp(_) => Self::simple("SFTP_ERROR", message),
            DomainError::TransferCancelled(id) => Self {
                code: "TRANSFER_CANCELLED".into(),
                message,
                details: Some(serde_json::json!({ "transferId": id })),
            },
            DomainError::Tunnel(_) => Self::simple("TUNNEL_ERROR", message),
            DomainError::DangerousCommandBlocked {
                command,
                reason,
                confirm_token,
            } => Self {
                code: "DANGEROUS_COMMAND_BLOCKED".into(),
                message,
                details: Some(serde_json::json!({
                    "command": command,
                    "reason": reason,
                    "confirmToken": confirm_token,
                })),
            },
            DomainError::Timeout(_) => Self::simple("TIMEOUT", message),
            DomainError::Audit(_) => Self::simple("AUDIT_ERROR", message),
        }
    }
}

impl ApiError {
    fn simple(code: &str, message: String) -> Self {
        Self {
            code: code.to_string(),
            message,
            details: None,
        }
    }
}
