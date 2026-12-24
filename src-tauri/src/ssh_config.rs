use kitessh_domain::{AuthKind, CreateHostInput, DomainError, HostProfile, ProtocolKind};
use kitessh_vault::VaultService;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSshHost {
    pub alias: String,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    pub identity_file: Option<String>,
    pub proxy_jump: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConfigImportResult {
    pub source_path: String,
    pub imported: Vec<HostProfile>,
    pub skipped: usize,
    pub needs_credentials: Vec<String>,
}

/// Parses OpenSSH `~/.ssh/config` content into concrete (non-wildcard) host blocks.
pub fn parse_ssh_config_text(content: &str, default_user: &str) -> Vec<ParsedSshHost> {
    let mut blocks: Vec<(Vec<String>, HashMap<String, String>)> = Vec::new();
    let mut current_aliases: Vec<String> = Vec::new();
    let mut current_opts: HashMap<String, String> = HashMap::new();

    for raw_line in content.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = split_directive(line) else {
            continue;
        };
        let key_lower = key.to_ascii_lowercase();
        if key_lower == "host" {
            if !current_aliases.is_empty() {
                blocks.push((
                    std::mem::take(&mut current_aliases),
                    std::mem::take(&mut current_opts),
                ));
            }
            current_aliases = value
                .split_whitespace()
                .map(|s| s.trim_matches('"').to_string())
                .filter(|s| !s.is_empty())
                .collect();
        } else if key_lower == "match" {
            if !current_aliases.is_empty() {
                blocks.push((
                    std::mem::take(&mut current_aliases),
                    std::mem::take(&mut current_opts),
                ));
            }
        } else if !current_aliases.is_empty() {
            // OpenSSH uses the first obtained value for each option
            current_opts
                .entry(key_lower)
                .or_insert_with(|| value.trim_matches('"').to_string());
        }
    }

    if !current_aliases.is_empty() {
        blocks.push((current_aliases, current_opts));
    }

    let mut parsed = Vec::new();
    let mut seen_aliases = HashSet::new();
    for (aliases, opts) in blocks {
        for alias in aliases {
            // Skip wildcard / negation patterns (`*`, `?`, `!foo`)
            if alias.contains('*') || alias.contains('?') || alias.starts_with('!') {
                continue;
            }
            if !seen_aliases.insert(alias.clone()) {
                continue;
            }
            let hostname = opts
                .get("hostname")
                .cloned()
                .unwrap_or_else(|| alias.clone());
            let port = opts
                .get("port")
                .and_then(|p| p.parse::<u16>().ok())
                .filter(|&p| p > 0)
                .unwrap_or(22);
            let username = opts
                .get("user")
                .cloned()
                .filter(|u| !u.trim().is_empty())
                .unwrap_or_else(|| default_user.to_string());
            let identity_file = opts.get("identityfile").cloned();
            let proxy_jump = opts
                .get("proxyjump")
                .and_then(|v| v.split(',').next())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"));

            parsed.push(ParsedSshHost {
                alias,
                hostname,
                port,
                username,
                identity_file,
                proxy_jump,
            });
        }
    }
    parsed
}

/// Imports hosts from `~/.ssh/config` into the vault, skipping already-present names and linking `ProxyJump`.
pub fn import_default_ssh_config(
    vault: &VaultService,
) -> Result<SshConfigImportResult, DomainError> {
    let home = home_dir().ok_or_else(|| {
        DomainError::NotFound("cannot resolve home directory for ~/.ssh/config".into())
    })?;
    let config_path = home.join(".ssh").join("config");
    if !config_path.exists() {
        return Err(DomainError::NotFound(format!(
            "SSH config not found at {}",
            config_path.display()
        )));
    }
    import_ssh_config_from_path(vault, &config_path, &home)
}

pub fn import_ssh_config_from_path(
    vault: &VaultService,
    config_path: &Path,
    home: &Path,
) -> Result<SshConfigImportResult, DomainError> {
    let content = std::fs::read_to_string(config_path).map_err(|e| {
        DomainError::Storage(format!("failed to read {}: {e}", config_path.display()))
    })?;
    let default_user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "root".into());
    let entries = parse_ssh_config_text(&content, &default_user);

    let existing = vault.list_hosts()?;
    let mut name_to_id: HashMap<String, uuid::Uuid> = existing
        .iter()
        .map(|h| (h.name.to_lowercase(), h.id))
        .collect();

    let default_record_audit = vault
        .load_settings()
        .map(|s| s.security.default_record_audit)
        .unwrap_or(false);
    let mut imported = Vec::new();
    let mut skipped = 0usize;
    let mut needs_credentials = Vec::new();
    let mut pending_jumps: Vec<(HostProfile, String)> = Vec::new();

    for entry in entries {
        if name_to_id.contains_key(&entry.alias.to_lowercase()) {
            skipped += 1;
            continue;
        }

        // Only read an IdentityFile explicitly referenced by this Host block; never silently
        // scoop up unrelated ~/.ssh/id_* keys, and never plant a fake placeholder password.
        let key_pem = entry
            .identity_file
            .as_deref()
            .and_then(|p| read_key_if_plain(&expand_tilde(p, home)));

        let jump_id = entry
            .proxy_jump
            .as_deref()
            .and_then(|j| name_to_id.get(&j.to_lowercase()).copied());

        let created = if let Some(pem) = key_pem {
            vault.create_host(CreateHostInput {
                name: entry.alias.clone(),
                group_name: "SSH Config".into(),
                tags: vec!["imported".into()],
                protocol: ProtocolKind::Ssh,
                hostname: entry.hostname,
                port: entry.port,
                username: entry.username,
                auth_kind: AuthKind::PrivateKey,
                password: None,
                private_key_pem: Some(pem),
                passphrase: None,
                jump_host_id: jump_id,
                record_audit: default_record_audit,
            })?
        } else {
            needs_credentials.push(entry.alias.clone());
            vault.create_host_metadata_only(
                CreateHostInput {
                    name: entry.alias.clone(),
                    group_name: "SSH Config".into(),
                    tags: vec!["imported".into()],
                    protocol: ProtocolKind::Ssh,
                    hostname: entry.hostname,
                    port: entry.port,
                    username: entry.username,
                    auth_kind: if entry.identity_file.is_some() {
                        AuthKind::PrivateKey
                    } else {
                        AuthKind::Password
                    },
                    password: None,
                    private_key_pem: None,
                    passphrase: None,
                    jump_host_id: jump_id,
                    record_audit: default_record_audit,
                },
                None,
            )?
        };

        name_to_id.insert(created.name.to_lowercase(), created.id);
        if jump_id.is_none()
            && let Some(jump_alias) = entry.proxy_jump
        {
            pending_jumps.push((created.clone(), jump_alias));
        }
        imported.push(created);
    }

    // Second pass: wire ProxyJump targets that appeared later in ~/.ssh/config
    for (host, jump_alias) in pending_jumps {
        if let Some(&jid) = name_to_id.get(&jump_alias.to_lowercase())
            && jid != host.id
        {
            let _ = vault.update_host(kitessh_domain::UpdateHostInput {
                id: host.id,
                name: host.name,
                group_name: host.group_name,
                tags: host.tags,
                protocol: host.protocol,
                hostname: host.hostname,
                port: host.port,
                username: host.username,
                auth_kind: host.auth_kind,
                password: None,
                private_key_pem: None,
                passphrase: None,
                jump_host_id: Some(jid),
                record_audit: host.record_audit,
            });
        }
    }

    Ok(SshConfigImportResult {
        source_path: config_path.display().to_string(),
        imported,
        skipped,
        needs_credentials,
    })
}

fn home_dir() -> Option<PathBuf> {
    directories::UserDirs::new().map(|u| u.home_dir().to_path_buf())
}

fn expand_tilde(raw: &str, home: &Path) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        home.join(rest)
    } else if raw == "~" {
        home.to_path_buf()
    } else {
        PathBuf::from(raw)
    }
}

fn read_key_if_plain(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 256 * 1024 {
        return None;
    }
    let content = std::fs::read_to_string(path).ok()?;
    if content.contains("PRIVATE KEY") {
        Some(content)
    } else {
        None
    }
}

fn strip_comment(line: &str) -> &str {
    line.split('#').next().unwrap_or("")
}

fn split_directive(line: &str) -> Option<(&str, &str)> {
    let mut parts = line.splitn(2, |c: char| c.is_whitespace() || c == '=');
    let key = parts.next()?.trim();
    let val = parts.next()?.trim().trim_start_matches('=').trim();
    if key.is_empty() || val.is_empty() {
        None
    } else {
        Some((key, val))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn parses_openssh_config_skipping_wildcards() {
        let sample = r#"
# Global defaults
Host *
    ServerAliveInterval 60

Host prod-bastion
    HostName 203.0.113.10
    User ops
    Port 2222
    IdentityFile ~/.ssh/id_ed25519

Host prod-db-01
    HostName 10.0.2.15
    User postgres
    ProxyJump prod-bastion
"#;
        let hosts = parse_ssh_config_text(sample, "ubuntu");
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].alias, "prod-bastion");
        assert_eq!(hosts[0].hostname, "203.0.113.10");
        assert_eq!(hosts[0].port, 2222);
        assert_eq!(hosts[0].username, "ops");
        assert_eq!(hosts[0].identity_file.as_deref(), Some("~/.ssh/id_ed25519"));
        assert_eq!(hosts[1].alias, "prod-db-01");
        assert_eq!(hosts[1].port, 22);
        assert_eq!(hosts[1].proxy_jump.as_deref(), Some("prod-bastion"));
    }

    #[test]
    fn import_never_plants_fake_password_and_respects_recording_default() {
        let dir = std::env::temp_dir().join(format!("kitessh-sshcfg-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let cfg = dir.join("config");
        std::fs::write(
            &cfg,
            "Host app-01\n  HostName 10.10.0.5\n  User deploy\n  Port 2200\n",
        )
        .expect("write cfg");

        let vault = VaultService::open_in_memory(
            std::sync::Arc::new(kitessh_vault::MemoryKeychainStore::unavailable()),
            kitessh_vault::KdfParams::fast_for_tests(),
        )
        .expect("vault");
        vault.initialize_or_unlock_passwordless().expect("unlock");

        let res = import_ssh_config_from_path(&vault, &cfg, &dir).expect("import");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(res.imported.len(), 1);
        assert_eq!(res.needs_credentials, vec!["app-01"]);
        assert!(!res.imported[0].record_audit);
        // Must fail cleanly with missing password rather than returning any fake placeholder
        assert!(vault.resolve_host(res.imported[0].id).is_err());
    }
}
