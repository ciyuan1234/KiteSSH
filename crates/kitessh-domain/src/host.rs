use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtocolKind {
    #[default]
    Ssh,
    Sftp,
    Vnc,
    Rdp,
    Telnet,
    Local,
}

impl ProtocolKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ssh => "ssh",
            Self::Sftp => "sftp",
            Self::Vnc => "vnc",
            Self::Rdp => "rdp",
            Self::Telnet => "telnet",
            Self::Local => "local",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "ssh" => Some(Self::Ssh),
            "sftp" => Some(Self::Sftp),
            "vnc" => Some(Self::Vnc),
            "rdp" => Some(Self::Rdp),
            "telnet" => Some(Self::Telnet),
            "local" => Some(Self::Local),
            _ => None,
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::Ssh | Self::Sftp => 22,
            Self::Vnc => 5900,
            Self::Rdp => 3389,
            Self::Telnet => 23,
            Self::Local => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    Password,
    PrivateKey,
}

impl AuthKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::PrivateKey => "private_key",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "password" => Some(Self::Password),
            "private_key" => Some(Self::PrivateKey),
            _ => None,
        }
    }
}

/// Non-secret host inventory metadata safe to display in UI and serialize over IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostProfile {
    pub id: Uuid,
    pub name: String,
    pub group_name: String,
    pub tags: Vec<String>,
    #[serde(default)]
    pub protocol: ProtocolKind,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    pub auth_kind: AuthKind,
    pub jump_host_id: Option<Uuid>,
    pub record_audit: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Payload used when creating a new host entry with its initial credential material.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateHostInput {
    pub name: String,
    #[serde(default = "default_group")]
    pub group_name: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub protocol: ProtocolKind,
    pub hostname: String,
    #[serde(default = "default_port")]
    pub port: u16,
    pub username: String,
    pub auth_kind: AuthKind,
    pub password: Option<String>,
    pub private_key_pem: Option<String>,
    pub passphrase: Option<String>,
    pub jump_host_id: Option<Uuid>,
    #[serde(default = "default_record_audit")]
    pub record_audit: bool,
}

impl fmt::Debug for CreateHostInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateHostInput")
            .field("name", &self.name)
            .field("group_name", &self.group_name)
            .field("hostname", &self.hostname)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("auth_kind", &self.auth_kind)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field(
                "private_key_pem",
                &self.private_key_pem.as_ref().map(|_| "<redacted>"),
            )
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .field("jump_host_id", &self.jump_host_id)
            .field("record_audit", &self.record_audit)
            .finish()
    }
}

/// Payload used when updating a host entry. Secret fields set to `None` keep existing encrypted values.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateHostInput {
    pub id: Uuid,
    pub name: String,
    pub group_name: String,
    pub tags: Vec<String>,
    #[serde(default)]
    pub protocol: ProtocolKind,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    pub auth_kind: AuthKind,
    pub password: Option<String>,
    pub private_key_pem: Option<String>,
    pub passphrase: Option<String>,
    pub jump_host_id: Option<Uuid>,
    pub record_audit: bool,
}

impl fmt::Debug for UpdateHostInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UpdateHostInput")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("hostname", &self.hostname)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("auth_kind", &self.auth_kind)
            .field("has_new_password", &self.password.is_some())
            .field("has_new_private_key", &self.private_key_pem.is_some())
            .field("jump_host_id", &self.jump_host_id)
            .finish()
    }
}

/// Decrypted runtime credential material with automatic memory zeroization on drop.
#[derive(Clone)]
pub enum ResolvedCredential {
    Password(Zeroizing<String>),
    PrivateKey {
        pem: Zeroizing<String>,
        passphrase: Option<Zeroizing<String>>,
    },
}

impl fmt::Debug for ResolvedCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Password(_) => f.write_str("ResolvedCredential::Password(<redacted>)"),
            Self::PrivateKey { passphrase, .. } => f
                .debug_struct("ResolvedCredential::PrivateKey")
                .field("pem", &"<redacted>")
                .field("has_passphrase", &passphrase.is_some())
                .finish(),
        }
    }
}

/// Complete host record ready to establish an SSH session.
#[derive(Debug, Clone)]
pub struct ResolvedHost {
    pub profile: HostProfile,
    pub credential: ResolvedCredential,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownHostRecord {
    pub host: String,
    pub port: u16,
    pub key_type: String,
    pub fingerprint: String,
    pub first_seen_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyCheck {
    Trusted,
    UnknownFirstUse,
    Mismatch { expected_fingerprint: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum VaultStatus {
    Uninitialized,
    Locked {
        #[serde(rename = "keychainAvailable")]
        keychain_available: bool,
    },
    Unlocked {
        #[serde(rename = "keychainEnabled")]
        keychain_enabled: bool,
    },
}

fn default_group() -> String {
    "Default".to_string()
}

fn default_port() -> u16 {
    22
}

fn default_record_audit() -> bool {
    true
}
