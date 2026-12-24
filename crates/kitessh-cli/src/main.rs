//! Headless CLI demonstrating that KiteSSH's pure-Rust core engines run completely independently of Tauri/GUI.

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use kitessh_domain::{AuthKind, CreateHostInput, DomainError};
use kitessh_ssh::{SessionManager, assess_command, collect_telemetry_once};
use kitessh_vault::{KdfParams, MemoryKeychainStore, VaultService};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Parser)]
#[command(
    name = "kitessh-cli",
    about = "Headless CLI for KiteSSH core engine smoke tests and benchmarks"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Assess a shell command using KiteSSH's CommandGuard risk classifier.
    Assess { command: String },

    /// Run a one-shot SSH command or telemetry probe against a target host (auto-TOFU for CLI smoke use).
    Probe {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 2222)]
        port: u16,
        #[arg(long, default_value = "ops")]
        user: String,
        #[arg(long)]
        password: Option<String>,
        #[arg(long)]
        key_file: Option<PathBuf>,
        #[arg(long)]
        telemetry: bool,
        #[arg(long)]
        exec: Option<String>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Assess { command } => {
            let assessment = assess_command(&command);
            println!("{}", serde_json::to_string_pretty(&assessment)?);
        }
        Commands::Probe {
            host,
            port,
            user,
            password,
            key_file,
            telemetry,
            exec,
        } => {
            let vault = Arc::new(VaultService::open_in_memory(
                Arc::new(MemoryKeychainStore::unavailable()),
                KdfParams::fast_for_tests(),
            )?);
            vault.initialize("ephemeral-cli-pass", false)?;

            let (auth_kind, pw, pem) = if let Some(path) = key_file {
                let content = std::fs::read_to_string(&path)
                    .with_context(|| format!("failed to read key file {}", path.display()))?;
                (AuthKind::PrivateKey, None, Some(content))
            } else {
                (
                    AuthKind::Password,
                    Some(password.unwrap_or_else(|| "kitessh-test-pass".to_string())),
                    None,
                )
            };

            let profile = vault.create_host(CreateHostInput {
                name: format!("{host}:{port}"),
                group_name: "CLI".into(),
                tags: vec![],
                protocol: kitessh_domain::ProtocolKind::Ssh,
                hostname: host,
                port,
                username: user,
                auth_kind,
                password: pw,
                private_key_pem: pem,
                passphrase: None,
                jump_host_id: None,
                record_audit: false,
            })?;

            let mgr = SessionManager::new(Arc::clone(&vault));
            let t0 = Instant::now();
            let session = loop {
                match mgr.connect_fresh(profile.id).await {
                    Ok(s) => break s,
                    Err(DomainError::HostKeyVerificationRequired {
                        host,
                        port,
                        key_type,
                        fingerprint,
                    }) => {
                        eprintln!("[TOFU] trusting {host}:{port} {key_type} {fingerprint}");
                        vault.trust_known_host(&host, port, &key_type, &fingerprint)?;
                    }
                    Err(e) => return Err(e.into()),
                }
            };
            eprintln!(
                "[Connected] {} in {:.1}ms",
                session.host_name,
                t0.elapsed().as_secs_f64() * 1000.0
            );

            if telemetry {
                let (snap1, st1) = collect_telemetry_once(&session, None).await?;
                tokio::time::sleep(Duration::from_millis(400)).await;
                let (snap2, _) = collect_telemetry_once(&session, Some(&st1)).await?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "tick1_mem_used_kb": snap1.mem_used_kb,
                        "tick2": snap2,
                    }))?
                );
            } else if let Some(cmd) = exec {
                let out = session.exec_command(&cmd, Duration::from_secs(15)).await?;
                print!("{}", out.stdout);
                eprint!("{}", out.stderr);
                if let Some(code) = out.exit_code
                    && code != 0
                {
                    std::process::exit(code);
                }
            } else {
                let out = session
                    .exec_command("uname -a", Duration::from_secs(10))
                    .await?;
                println!("{}", out.stdout.trim());
            }

            mgr.disconnect_all().await;
        }
    }

    Ok(())
}
