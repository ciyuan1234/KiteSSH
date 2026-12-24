use crate::session::SessionManager;
use kitessh_domain::{
    BatchHostResult, BatchHostStatus, BatchRequest, CommandAssessment, CommandRiskLevel,
    DomainError, GuardStrictness,
};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

struct GuardRule {
    regex: Regex,
    reason: &'static str,
}

static CRITICAL_RULES: LazyLock<Vec<GuardRule>> = LazyLock::new(|| {
    let patterns: &[(&str, &str)] = &[
        (
            r"(?i)\brm\s+-[a-z]*r[a-z]*f[a-z]*\s+(/\s*$|/\*|/\s+--no-preserve-root|--no-preserve-root)",
            "recursive forced deletion targeting root filesystem",
        ),
        (
            r"(?i)\brm\s+-[a-z]*f[a-z]*r[a-z]*\s+(/\s*$|/\*|/\s+--no-preserve-root|--no-preserve-root)",
            "recursive forced deletion targeting root filesystem",
        ),
        (
            r"(?i)\bmkfs(\.[a-z0-9]+)?\b",
            "filesystem formatting command",
        ),
        (
            r"(?i)\bdd\b.*\bof=/dev/",
            "raw block device overwrite via dd",
        ),
        (r":\(\)\s*\{\s*:\|:\s*&\s*\}\s*;:", "shell fork bomb"),
        (
            r"(?i)\b(shutdown|reboot|poweroff|halt)\b",
            "host power state interruption",
        ),
        (
            r">\s*/dev/(sd|nvme|vd|hd)",
            "direct overwrite of block device",
        ),
    ];
    patterns
        .iter()
        .filter_map(|(pat, reason)| {
            Regex::new(pat)
                .ok()
                .map(|regex| GuardRule { regex, reason })
        })
        .collect()
});

static CAUTION_RULES: LazyLock<Vec<GuardRule>> = LazyLock::new(|| {
    let patterns: &[(&str, &str)] = &[
        (
            r"(?i)\bsystemctl\s+(stop|restart|disable|mask)\b",
            "service state modification",
        ),
        (r"(?i)\bkill\s+-9\b", "forceful process termination"),
        (
            r"(?i)\b(chmod|chown)\s+-R\b",
            "recursive permission/ownership change",
        ),
        (r"(?i)\brm\s+", "file deletion command"),
        (r"(?i)\biptables\s+-F\b", "firewall rule flush"),
    ];
    patterns
        .iter()
        .filter_map(|(pat, reason)| {
            Regex::new(pat)
                .ok()
                .map(|regex| GuardRule { regex, reason })
        })
        .collect()
});

/// Evaluates a shell command's operational risk using Standard strictness.
pub fn assess_command(command: &str) -> CommandAssessment {
    assess_command_with_strictness(command, GuardStrictness::Standard)
}

/// Evaluates a shell command's operational risk under the configured `GuardStrictness`.
/// In `Strict` mode, Caution commands are also gated with a deterministic confirm token.
pub fn assess_command_with_strictness(
    command: &str,
    strictness: GuardStrictness,
) -> CommandAssessment {
    let trimmed = command.trim();
    for rule in CRITICAL_RULES.iter() {
        if rule.regex.is_match(trimmed) {
            return CommandAssessment {
                level: CommandRiskLevel::Critical,
                reason: Some(rule.reason.to_string()),
                confirm_token: Some(compute_confirm_token(trimmed)),
            };
        }
    }
    for rule in CAUTION_RULES.iter() {
        if rule.regex.is_match(trimmed) {
            let confirm_token = if strictness == GuardStrictness::Strict {
                Some(compute_confirm_token(trimmed))
            } else {
                None
            };
            return CommandAssessment {
                level: CommandRiskLevel::Caution,
                reason: Some(rule.reason.to_string()),
                confirm_token,
            };
        }
    }
    CommandAssessment {
        level: CommandRiskLevel::Safe,
        reason: None,
        confirm_token: None,
    }
}

fn compute_confirm_token(normalized_command: &str) -> String {
    let digest = Sha256::digest(format!("kitessh:confirm:{normalized_command}").as_bytes());
    let mut out = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Runs a command concurrently across multiple hosts with Semaphore concurrency limits and per-host timeout isolation.
pub async fn run_batch<F>(
    sessions: Arc<SessionManager>,
    request: BatchRequest,
    on_result: F,
) -> Result<Vec<BatchHostResult>, DomainError>
where
    F: Fn(BatchHostResult) + Send + Sync + 'static,
{
    let command = request.command.trim().to_string();
    if command.is_empty() {
        return Err(DomainError::Validation(
            "batch command cannot be empty".into(),
        ));
    }
    if request.host_ids.is_empty() {
        return Err(DomainError::Validation(
            "select at least one target host".into(),
        ));
    }

    // Backend-enforced dangerous command guard honoring user's GuardStrictness setting
    let strictness = sessions
        .vault()
        .load_settings()
        .map(|s| s.security.guard_strictness)
        .unwrap_or_default();
    let assessment = assess_command_with_strictness(&command, strictness);
    if let Some(expected_token) = assessment.confirm_token
        && request.confirm_token.as_deref() != Some(expected_token.as_str())
    {
        return Err(DomainError::DangerousCommandBlocked {
            command,
            reason: assessment
                .reason
                .unwrap_or_else(|| "destructive command".into()),
            confirm_token: expected_token,
        });
    }

    let concurrency = request.max_concurrency.clamp(1, 32);
    let timeout = Duration::from_secs(request.timeout_secs.clamp(1, 600));
    let semaphore = Arc::new(Semaphore::new(concurrency));
    let callback = Arc::new(on_result);

    let mut handles = Vec::with_capacity(request.host_ids.len());
    for host_id in request.host_ids {
        let mgr = Arc::clone(&sessions);
        let sem = Arc::clone(&semaphore);
        let cb = Arc::clone(&callback);
        let cmd = command.clone();

        handles.push(tokio::spawn(async move {
            let host_name = mgr
                .vault()
                .get_host(host_id)
                .map(|h| h.name)
                .unwrap_or_else(|_| host_id.to_string());

            let _permit = match sem.acquire_owned().await {
                Ok(p) => p,
                Err(_) => {
                    let res = BatchHostResult {
                        host_id,
                        host_name,
                        status: BatchHostStatus::Failed,
                        exit_code: None,
                        stdout: String::new(),
                        stderr: String::new(),
                        duration_ms: 0,
                        error: Some("batch semaphore closed".into()),
                    };
                    cb(res.clone());
                    return res;
                }
            };

            let started = Instant::now();
            let result = match mgr.get_or_connect(host_id).await {
                Ok(session) => match session.exec_command(&cmd, timeout).await {
                    Ok(out) => {
                        let status = if out.exit_code == Some(0) {
                            BatchHostStatus::Success
                        } else {
                            BatchHostStatus::Failed
                        };
                        BatchHostResult {
                            host_id,
                            host_name,
                            status,
                            exit_code: out.exit_code,
                            stdout: out.stdout,
                            stderr: out.stderr,
                            duration_ms: started.elapsed().as_millis() as u64,
                            error: None,
                        }
                    }
                    Err(DomainError::Timeout(msg)) => BatchHostResult {
                        host_id,
                        host_name,
                        status: BatchHostStatus::TimedOut,
                        exit_code: None,
                        stdout: String::new(),
                        stderr: String::new(),
                        duration_ms: started.elapsed().as_millis() as u64,
                        error: Some(msg),
                    },
                    Err(e) => BatchHostResult {
                        host_id,
                        host_name,
                        status: BatchHostStatus::Failed,
                        exit_code: None,
                        stdout: String::new(),
                        stderr: String::new(),
                        duration_ms: started.elapsed().as_millis() as u64,
                        error: Some(e.to_string()),
                    },
                },
                Err(e) => BatchHostResult {
                    host_id,
                    host_name,
                    status: BatchHostStatus::Failed,
                    exit_code: None,
                    stdout: String::new(),
                    stderr: String::new(),
                    duration_ms: started.elapsed().as_millis() as u64,
                    error: Some(e.to_string()),
                },
            };

            cb(result.clone());
            result
        }));
    }

    let mut results = Vec::with_capacity(handles.len());
    for handle in handles {
        match handle.await {
            Ok(res) => results.push(res),
            Err(e) => tracing::error!("batch worker task panicked: {e}"),
        }
    }
    Ok(results)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn command_guard_classifies_safe_caution_and_critical() {
        let safe = assess_command("uname -a && uptime");
        assert_eq!(safe.level, CommandRiskLevel::Safe);
        assert!(safe.confirm_token.is_none());

        let caution = assess_command("systemctl restart nginx");
        assert_eq!(caution.level, CommandRiskLevel::Caution);

        let crit1 = assess_command("rm -rf /");
        assert_eq!(crit1.level, CommandRiskLevel::Critical);
        assert!(crit1.confirm_token.is_some());

        let crit2 = assess_command("dd if=/dev/zero of=/dev/sda bs=1M");
        assert_eq!(crit2.level, CommandRiskLevel::Critical);

        let crit3 = assess_command("reboot");
        assert_eq!(crit3.level, CommandRiskLevel::Critical);

        // Deterministic confirm token for identical command
        assert_eq!(
            crit1.confirm_token,
            assess_command("  rm -rf /  ").confirm_token
        );

        // Strict mode also requires confirmation token for Caution commands
        let strict_caution =
            assess_command_with_strictness("systemctl restart nginx", GuardStrictness::Strict);
        assert_eq!(strict_caution.level, CommandRiskLevel::Caution);
        assert!(strict_caution.confirm_token.is_some());
    }
}
