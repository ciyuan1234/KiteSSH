#![allow(clippy::expect_used, clippy::unwrap_used)]

use kitessh_domain::{
    AuthKind, BatchHostStatus, BatchRequest, CreateHostInput, DomainError, ProtocolKind, TunnelSpec,
};
use kitessh_ssh::{
    CastRecorder, PtyEvent, PtyManager, SessionManager, TransferManager, TunnelManager,
    collect_telemetry_once, read_cast_file, run_batch, sftp,
};
use kitessh_vault::{KdfParams, MemoryKeychainStore, VaultService};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn docker_tests_enabled() -> bool {
    std::env::var("KITESSH_DOCKER_TESTS").as_deref() == Ok("1")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn new_unlocked_vault() -> Arc<VaultService> {
    let vault = Arc::new(
        VaultService::open_in_memory(
            Arc::new(MemoryKeychainStore::available()),
            KdfParams::fast_for_tests(),
        )
        .expect("in-memory vault"),
    );
    vault
        .initialize("test-master-password", false)
        .expect("init vault");
    vault
}

/// Connects to a host, automatically trusting any TOFU prompts on first use (up to 4 hops).
async fn connect_with_auto_tofu(
    manager: &SessionManager,
    host_id: uuid::Uuid,
) -> Result<Arc<kitessh_ssh::ManagedSession>, DomainError> {
    for _ in 0..5 {
        match manager.connect_fresh(host_id).await {
            Ok(session) => return Ok(session),
            Err(DomainError::HostKeyVerificationRequired {
                host,
                port,
                key_type,
                fingerprint,
            }) => {
                manager
                    .vault()
                    .trust_known_host(&host, port, &key_type, &fingerprint)?;
            }
            Err(other) => return Err(other),
        }
    }
    Err(DomainError::SshConnection(
        "exceeded TOFU retry budget".into(),
    ))
}

#[tokio::test]
async fn test_tofu_password_auth_and_mitm_mismatch() {
    if !docker_tests_enabled() {
        eprintln!("skipping Docker E2E test (set KITESSH_DOCKER_TESTS=1)");
        return;
    }

    let vault = new_unlocked_vault();
    let target_a = vault
        .create_host(CreateHostInput {
            name: "target-a".into(),
            group_name: "Docker".into(),
            tags: vec!["debian".into()],
            protocol: ProtocolKind::Ssh,
            hostname: "127.0.0.1".into(),
            port: 2222,
            username: "ops".into(),
            auth_kind: AuthKind::Password,
            password: Some("kitessh-test-pass".into()),
            private_key_pem: None,
            passphrase: None,
            jump_host_id: None,
            record_audit: true,
        })
        .expect("create target-a");

    let manager = SessionManager::new(Arc::clone(&vault));

    // 1. First connection MUST prompt for TOFU verification.
    let err = manager
        .connect_fresh(target_a.id)
        .await
        .err()
        .expect("first connect must trigger TOFU");
    let (host, port, key_type, fp) = match err {
        DomainError::HostKeyVerificationRequired {
            host,
            port,
            key_type,
            fingerprint,
        } => (host, port, key_type, fingerprint),
        other => panic!("expected HostKeyVerificationRequired, got {other:?}"),
    };
    assert_eq!(host, "127.0.0.1");
    assert_eq!(port, 2222);
    assert!(fp.starts_with("SHA256:"));

    // 2. Trust fingerprint -> connection succeeds and runs command.
    vault
        .trust_known_host(&host, port, &key_type, &fp)
        .expect("trust host key");
    let session = manager
        .get_or_connect(target_a.id)
        .await
        .expect("connect after trust");
    let out = session
        .exec_command("hostname", Duration::from_secs(5))
        .await
        .expect("exec hostname");
    assert_eq!(out.stdout.trim(), "target-a");
    assert_eq!(out.exit_code, Some(0));

    // 3. Simulate MITM by tampering stored fingerprint -> fresh connect MUST block.
    vault
        .trust_known_host(&host, port, &key_type, "SHA256:TAMPERED_EVIL_FINGERPRINT")
        .expect("poison known_hosts");
    let mitm_err = manager
        .connect_fresh(target_a.id)
        .await
        .err()
        .expect("mismatch must fail");
    assert!(
        matches!(mitm_err, DomainError::HostKeyMismatch { .. }),
        "expected HostKeyMismatch, got {mitm_err:?}"
    );

    manager.disconnect_all().await;
}

#[tokio::test]
async fn test_ed25519_proxyjump_to_isolated_target_b() {
    if !docker_tests_enabled() {
        return;
    }

    let key_pem = std::fs::read_to_string(repo_root().join("docker/keys/test_ed25519"))
        .expect("read test ed25519 key");
    let vault = new_unlocked_vault();

    let bastion = vault
        .create_host(CreateHostInput {
            name: "bastion".into(),
            group_name: "Edge".into(),
            tags: vec![],
            protocol: ProtocolKind::Ssh,
            hostname: "127.0.0.1".into(),
            port: 2221,
            username: "ops".into(),
            auth_kind: AuthKind::PrivateKey,
            password: None,
            private_key_pem: Some(key_pem.clone()),
            passphrase: None,
            jump_host_id: None,
            record_audit: false,
        })
        .expect("create bastion");

    let target_b = vault
        .create_host(CreateHostInput {
            name: "target-b".into(),
            group_name: "Internal".into(),
            tags: vec!["isolated".into()],
            protocol: ProtocolKind::Ssh,
            hostname: "target-b".into(),
            port: 22,
            username: "ops".into(),
            auth_kind: AuthKind::PrivateKey,
            password: None,
            private_key_pem: Some(key_pem),
            passphrase: None,
            jump_host_id: Some(bastion.id),
            record_audit: true,
        })
        .expect("create target-b");

    let manager = SessionManager::new(Arc::clone(&vault));
    let session = connect_with_auto_tofu(&manager, target_b.id)
        .await
        .expect("connect via bastion ProxyJump");

    assert_eq!(session.jump_hops, vec!["bastion"]);
    let out = session
        .exec_command("hostname && id -un", Duration::from_secs(5))
        .await
        .expect("exec on isolated target-b");
    let lines: Vec<&str> = out.stdout.lines().collect();
    assert_eq!(lines, vec!["target-b", "ops"]);

    manager.disconnect_all().await;
}

#[tokio::test]
async fn test_pty_interactive_and_100k_line_flood() {
    if !docker_tests_enabled() {
        return;
    }

    let vault = new_unlocked_vault();
    let target_a = vault
        .create_host(CreateHostInput {
            name: "target-a".into(),
            group_name: "Docker".into(),
            tags: vec![],
            protocol: ProtocolKind::Ssh,
            hostname: "127.0.0.1".into(),
            port: 2222,
            username: "ops".into(),
            auth_kind: AuthKind::Password,
            password: Some("kitessh-test-pass".into()),
            private_key_pem: None,
            passphrase: None,
            jump_host_id: None,
            record_audit: false,
        })
        .expect("create target-a");

    let manager = SessionManager::new(Arc::clone(&vault));
    let session = connect_with_auto_tofu(&manager, target_a.id)
        .await
        .expect("connect target-a");

    let pty_mgr = PtyManager::new();
    let (summary, mut rx) = pty_mgr
        .open_pty(&session, 120, 32, None, None)
        .await
        .expect("open pty");

    let started = Instant::now();
    pty_mgr
        .write_input(
            summary.pty_id,
            b"seq 1 100000; echo __KITESSH_FLOOD_\"DONE\"__\n".to_vec(),
        )
        .await
        .expect("write flood cmd");

    let mut total_bytes: usize = 0;
    let mut frame_count: usize = 0;
    let mut tail = String::new();
    let mut done = false;

    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_secs(5), rx.recv()).await {
            Ok(Some(PtyEvent::Data(bytes))) => {
                total_bytes += bytes.len();
                frame_count += 1;
                let s = String::from_utf8_lossy(&bytes);
                tail.push_str(&s);
                if tail.len() > 8192 {
                    let keep_from = tail.len() - 4096;
                    let safe = tail.ceil_char_boundary(keep_from);
                    tail = tail[safe..].to_string();
                }
                if tail.contains("__KITESSH_FLOOD_DONE__") {
                    done = true;
                    break;
                }
            }
            Ok(Some(PtyEvent::Closed { .. })) | Ok(None) => break,
            Err(_) => break,
        }
    }

    let elapsed = started.elapsed();
    assert!(done, "100k line flood did not reach completion marker");
    // seq 1..100000 is ~588KB+ of ASCII digits & CRLF
    assert!(
        total_bytes >= 580_000,
        "expected >= 580KB output, got {total_bytes}"
    );
    eprintln!(
        "[PTY Flood Baseline] {total_bytes} bytes in {:.1}ms across {frame_count} coalesced IPC frames (avg {:.1} KB/frame)",
        elapsed.as_secs_f64() * 1000.0,
        (total_bytes as f64 / frame_count.max(1) as f64) / 1024.0
    );

    pty_mgr.close_pty(summary.pty_id).await;
    manager.disconnect_all().await;
}

#[tokio::test]
async fn test_agentless_telemetry_on_debian_and_alpine() {
    if !docker_tests_enabled() {
        return;
    }

    let vault = new_unlocked_vault();
    let debian = vault
        .create_host(CreateHostInput {
            name: "target-a".into(),
            group_name: "Docker".into(),
            tags: vec![],
            protocol: ProtocolKind::Ssh,
            hostname: "127.0.0.1".into(),
            port: 2222,
            username: "ops".into(),
            auth_kind: AuthKind::Password,
            password: Some("kitessh-test-pass".into()),
            private_key_pem: None,
            passphrase: None,
            jump_host_id: None,
            record_audit: false,
        })
        .expect("debian host");

    let alpine = vault
        .create_host(CreateHostInput {
            name: "target-c".into(),
            group_name: "Docker".into(),
            tags: vec![],
            protocol: ProtocolKind::Ssh,
            hostname: "127.0.0.1".into(),
            port: 2223,
            username: "ops".into(),
            auth_kind: AuthKind::Password,
            password: Some("kitessh-test-pass".into()),
            private_key_pem: None,
            passphrase: None,
            jump_host_id: None,
            record_audit: false,
        })
        .expect("alpine host");

    let manager = SessionManager::new(Arc::clone(&vault));
    for host_id in [debian.id, alpine.id] {
        let session = connect_with_auto_tofu(&manager, host_id)
            .await
            .expect("connect");
        let t0 = Instant::now();
        let (snap1, state1) = collect_telemetry_once(&session, None)
            .await
            .expect("tick 1");
        let probe_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(snap1.mem_total_kb > 0);
        assert!(!snap1.disks.is_empty());
        assert!(!snap1.top_processes.is_empty());

        tokio::time::sleep(Duration::from_millis(200)).await;
        let (snap2, _) = collect_telemetry_once(&session, Some(&state1))
            .await
            .expect("tick 2");
        assert!(snap2.cpu_percent >= 0.0 && snap2.cpu_percent <= 100.0);
        eprintln!(
            "[Telemetry Baseline] {} probe={:.1}ms mem_total={}MB disks={} procs={}",
            session.host_name,
            probe_ms,
            snap2.mem_total_kb / 1024,
            snap2.disks.len(),
            snap2.top_processes.len()
        );
    }

    manager.disconnect_all().await;
}

#[tokio::test]
async fn test_local_port_forwarding_through_proxyjump_to_internal_http() {
    if !docker_tests_enabled() {
        return;
    }

    let key_pem = std::fs::read_to_string(repo_root().join("docker/keys/test_ed25519"))
        .expect("read test ed25519 key");
    let vault = new_unlocked_vault();

    let bastion = vault
        .create_host(CreateHostInput {
            name: "bastion".into(),
            group_name: "Edge".into(),
            tags: vec![],
            protocol: ProtocolKind::Ssh,
            hostname: "127.0.0.1".into(),
            port: 2221,
            username: "ops".into(),
            auth_kind: AuthKind::PrivateKey,
            password: None,
            private_key_pem: Some(key_pem.clone()),
            passphrase: None,
            jump_host_id: None,
            record_audit: false,
        })
        .expect("bastion");

    let target_b = vault
        .create_host(CreateHostInput {
            name: "target-b".into(),
            group_name: "Internal".into(),
            tags: vec![],
            protocol: ProtocolKind::Ssh,
            hostname: "target-b".into(),
            port: 22,
            username: "ops".into(),
            auth_kind: AuthKind::PrivateKey,
            password: None,
            private_key_pem: Some(key_pem),
            passphrase: None,
            jump_host_id: Some(bastion.id),
            record_audit: false,
        })
        .expect("target-b");

    let manager = SessionManager::new(Arc::clone(&vault));
    let session = connect_with_auto_tofu(&manager, target_b.id)
        .await
        .expect("connect target-b");

    let tunnels = TunnelManager::new();
    let spec = TunnelSpec {
        id: uuid::Uuid::new_v4(),
        host_id: target_b.id,
        name: "internal-http".into(),
        local_addr: "127.0.0.1".into(),
        local_port: 0, // ephemeral OS-assigned port
        remote_host: "127.0.0.1".into(),
        remote_port: 8080,
    };

    let status = tunnels
        .start_tunnel(Arc::clone(&session), spec.clone())
        .await
        .expect("start tunnel");
    let local_port = status.bound_port.expect("bound port");

    // Issue raw HTTP/1.0 GET through the local forwarded port -> ProxyJump -> target-b:8080!
    let mut tcp = tokio::net::TcpStream::connect(("127.0.0.1", local_port))
        .await
        .expect("connect local forwarded port");
    tcp.write_all(b"GET / HTTP/1.0\r\nHost: localhost\r\n\r\n")
        .await
        .expect("write http get");
    let mut resp = String::new();
    tcp.read_to_string(&mut resp).await.expect("read http resp");
    assert!(
        resp.contains("KITESSH-INTERNAL-OK"),
        "unexpected tunneled HTTP response: {resp}"
    );

    tunnels.stop_tunnel(spec.id).await;
    manager.disconnect_all().await;
}

#[tokio::test]
async fn test_sftp_crud_large_transfer_cancel_and_resume_sha256() {
    if !docker_tests_enabled() {
        return;
    }

    let vault = new_unlocked_vault();
    let target_a = vault
        .create_host(CreateHostInput {
            name: "target-a".into(),
            group_name: "Docker".into(),
            tags: vec![],
            protocol: ProtocolKind::Ssh,
            hostname: "127.0.0.1".into(),
            port: 2222,
            username: "ops".into(),
            auth_kind: AuthKind::Password,
            password: Some("kitessh-test-pass".into()),
            private_key_pem: None,
            passphrase: None,
            jump_host_id: None,
            record_audit: false,
        })
        .expect("target-a");

    let manager = SessionManager::new(Arc::clone(&vault));
    let session = connect_with_auto_tofu(&manager, target_a.id)
        .await
        .expect("connect target-a");

    // 1. Directory CRUD & chmod
    let work_dir = format!("/tmp/kitessh-sftp-{}", uuid::Uuid::new_v4());
    sftp::create_dir(&session, &work_dir)
        .await
        .expect("mkdir work_dir");
    sftp::chmod_entry(&session, &work_dir, 0o750)
        .await
        .expect("chmod work_dir");

    // 2. Generate deterministic 16 MiB file & upload
    let tmp = tempfile::tempdir().expect("tempdir");
    let src_path = tmp.path().join("payload.bin");
    let dst_path = tmp.path().join("downloaded.bin");

    let payload_size = 16 * 1024 * 1024;
    let mut payload = vec![0u8; payload_size];
    for (i, b) in payload.iter_mut().enumerate() {
        *b = ((i * 31 + 17) & 0xff) as u8;
    }
    let expected_hash = hex::encode(Sha256::digest(&payload));
    std::fs::write(&src_path, &payload).expect("write src payload");

    let transfers = Arc::new(TransferManager::new());
    let remote_file = format!("{work_dir}/payload.bin");
    let t_up = Instant::now();
    let up_prog = transfers
        .upload_file(&session, &src_path, &remote_file, false, None, |_| {})
        .await
        .expect("upload 16MB");
    assert_eq!(up_prog.bytes_done, payload_size as u64);
    let up_mbps = (payload_size as f64 / (1024.0 * 1024.0)) / t_up.elapsed().as_secs_f64();

    // Rename & verify listing
    let renamed_remote = format!("{work_dir}/payload-renamed.bin");
    sftp::rename_entry(&session, &remote_file, &renamed_remote)
        .await
        .expect("rename remote");
    let (_, entries) = sftp::list_dir(&session, &work_dir).await.expect("list_dir");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "payload-renamed.bin");
    assert_eq!(entries[0].size, payload_size as u64);

    // 3. Start download and cancel mid-flight once >= 2 MiB arrived
    let cancel_id = uuid::Uuid::new_v4();
    let cancelled_once = Arc::new(AtomicBool::new(false));
    let transfers_for_cb = Arc::clone(&transfers);
    let flag_for_cb = Arc::clone(&cancelled_once);
    let cancel_res = transfers
        .download_file(
            &session,
            &renamed_remote,
            &dst_path,
            false,
            Some(cancel_id),
            move |p| {
                if p.bytes_done >= 2 * 1024 * 1024 && !flag_for_cb.swap(true, Ordering::SeqCst) {
                    let mgr = Arc::clone(&transfers_for_cb);
                    let id = p.transfer_id;
                    tokio::spawn(async move {
                        let _ = mgr.cancel(id).await;
                    });
                }
            },
        )
        .await;

    // Even if local loopback finishes before cancel fires, handle both deterministically:
    if matches!(cancel_res, Err(DomainError::TransferCancelled(_))) {
        let part_path = sftp::part_file_path(&dst_path);
        assert!(part_path.exists(), "part file should remain for resume");
        let part_len = std::fs::metadata(&part_path).expect("part meta").len();
        assert!(part_len > 0 && part_len < payload_size as u64);

        // Resume from partial offset!
        let t_dl = Instant::now();
        let resumed_prog = transfers
            .download_file(&session, &renamed_remote, &dst_path, true, None, |_| {})
            .await
            .expect("resumed download");
        assert_eq!(resumed_prog.resumed_from, part_len);
        assert_eq!(resumed_prog.bytes_done, payload_size as u64);
        assert!(
            !part_path.exists(),
            "part file should be atomically renamed"
        );
        eprintln!(
            "[SFTP Baseline] 16 MiB upload={up_mbps:.1} MB/s | cancel+resume from {:.1} MiB completed in {:.0}ms",
            part_len as f64 / (1024.0 * 1024.0),
            t_dl.elapsed().as_secs_f64() * 1000.0
        );
    } else {
        // Fallback: manually seed a 4 MiB `.part` file to still rigorously test offset resume!
        let seed_len = 4 * 1024 * 1024;
        std::fs::remove_file(&dst_path).ok();
        let part_path = sftp::part_file_path(&dst_path);
        std::fs::write(&part_path, &payload[..seed_len]).expect("seed partial file");
        let t_dl = Instant::now();
        let resumed_prog = transfers
            .download_file(&session, &renamed_remote, &dst_path, true, None, |_| {})
            .await
            .expect("resumed download from seeded part");
        assert_eq!(resumed_prog.resumed_from, seed_len as u64);
        assert_eq!(resumed_prog.bytes_done, payload_size as u64);
        let dl_mbps =
            ((payload_size - seed_len) as f64 / (1024.0 * 1024.0)) / t_dl.elapsed().as_secs_f64();
        eprintln!(
            "[SFTP Baseline] 16 MiB upload={up_mbps:.1} MB/s | resumed download={dl_mbps:.1} MB/s (from 4.0 MiB)"
        );
    }

    let downloaded = std::fs::read(&dst_path).expect("read downloaded file");
    assert_eq!(hex::encode(Sha256::digest(&downloaded)), expected_hash);

    // Cleanup remote directory
    sftp::remove_file(&session, &renamed_remote)
        .await
        .expect("remove remote file");
    sftp::remove_dir(&session, &work_dir)
        .await
        .expect("rmdir work_dir");
    manager.disconnect_all().await;
}

#[tokio::test]
async fn test_batch_runner_concurrency_fault_isolation_and_guard() {
    if !docker_tests_enabled() {
        return;
    }

    let key_pem = std::fs::read_to_string(repo_root().join("docker/keys/test_ed25519"))
        .expect("read test ed25519 key");
    let vault = new_unlocked_vault();

    let bastion = vault
        .create_host(CreateHostInput {
            name: "bastion".into(),
            group_name: "Edge".into(),
            tags: vec![],
            protocol: ProtocolKind::Ssh,
            hostname: "127.0.0.1".into(),
            port: 2221,
            username: "ops".into(),
            auth_kind: AuthKind::PrivateKey,
            password: None,
            private_key_pem: Some(key_pem.clone()),
            passphrase: None,
            jump_host_id: None,
            record_audit: false,
        })
        .expect("bastion");
    let target_a = vault
        .create_host(CreateHostInput {
            name: "target-a".into(),
            group_name: "Cluster".into(),
            tags: vec![],
            protocol: ProtocolKind::Ssh,
            hostname: "127.0.0.1".into(),
            port: 2222,
            username: "ops".into(),
            auth_kind: AuthKind::Password,
            password: Some("kitessh-test-pass".into()),
            private_key_pem: None,
            passphrase: None,
            jump_host_id: None,
            record_audit: false,
        })
        .expect("target-a");
    let target_b = vault
        .create_host(CreateHostInput {
            name: "target-b".into(),
            group_name: "Cluster".into(),
            tags: vec![],
            protocol: ProtocolKind::Ssh,
            hostname: "target-b".into(),
            port: 22,
            username: "ops".into(),
            auth_kind: AuthKind::PrivateKey,
            password: None,
            private_key_pem: Some(key_pem),
            passphrase: None,
            jump_host_id: Some(bastion.id),
            record_audit: false,
        })
        .expect("target-b");
    let target_c = vault
        .create_host(CreateHostInput {
            name: "target-c".into(),
            group_name: "Cluster".into(),
            tags: vec![],
            protocol: ProtocolKind::Ssh,
            hostname: "127.0.0.1".into(),
            port: 2223,
            username: "ops".into(),
            auth_kind: AuthKind::Password,
            password: Some("kitessh-test-pass".into()),
            private_key_pem: None,
            passphrase: None,
            jump_host_id: None,
            record_audit: false,
        })
        .expect("target-c");

    let manager = Arc::new(SessionManager::new(Arc::clone(&vault)));
    // Pre-trust TOFU keys across all 3 cluster nodes
    for id in [target_a.id, target_b.id, target_c.id] {
        connect_with_auto_tofu(&manager, id)
            .await
            .expect("pre-trust host");
    }

    // 1. Destructive command MUST be blocked by backend guard without confirm token
    let blocked = run_batch(
        Arc::clone(&manager),
        BatchRequest {
            host_ids: vec![target_a.id, target_b.id, target_c.id],
            command: "rm -rf /".into(),
            max_concurrency: 3,
            timeout_secs: 5,
            confirm_token: None,
        },
        |_| {},
    )
    .await
    .expect_err("critical command must be blocked");
    assert!(matches!(
        blocked,
        DomainError::DangerousCommandBlocked { .. }
    ));

    // 2. Concurrent execution across Debian + ProxyJump internal target-b + Alpine
    let results = run_batch(
        Arc::clone(&manager),
        BatchRequest {
            host_ids: vec![target_a.id, target_b.id, target_c.id],
            command: "hostname".into(),
            max_concurrency: 3,
            timeout_secs: 10,
            confirm_token: None,
        },
        |_| {},
    )
    .await
    .expect("batch hostname");
    assert_eq!(results.len(), 3);
    for r in &results {
        assert_eq!(
            r.status,
            BatchHostStatus::Success,
            "host {} failed",
            r.host_name
        );
        assert_eq!(r.stdout.trim(), r.host_name);
    }

    // 3. Fault isolation: target-a intentionally sleeps past timeout_secs=2, while target-b & target-c still succeed!
    let iso = run_batch(
        Arc::clone(&manager),
        BatchRequest {
            host_ids: vec![target_a.id, target_b.id, target_c.id],
            command: r#"if [ "$(hostname)" = "target-a" ]; then sleep 5; fi; hostname"#.into(),
            max_concurrency: 3,
            timeout_secs: 2,
            confirm_token: None,
        },
        |_| {},
    )
    .await
    .expect("batch fault isolation");

    let by_name = |name: &str| iso.iter().find(|r| r.host_name == name).expect("result");
    assert_eq!(by_name("target-a").status, BatchHostStatus::TimedOut);
    assert_eq!(by_name("target-b").status, BatchHostStatus::Success);
    assert_eq!(by_name("target-c").status, BatchHostStatus::Success);

    manager.disconnect_all().await;
}

#[tokio::test]
async fn test_pty_asciinema_v2_audit_recording_e2e() {
    if !docker_tests_enabled() {
        return;
    }

    let vault = new_unlocked_vault();
    let target_a = vault
        .create_host(CreateHostInput {
            name: "target-a".into(),
            group_name: "Docker".into(),
            tags: vec![],
            protocol: ProtocolKind::Ssh,
            hostname: "127.0.0.1".into(),
            port: 2222,
            username: "ops".into(),
            auth_kind: AuthKind::Password,
            password: Some("kitessh-test-pass".into()),
            private_key_pem: None,
            passphrase: None,
            jump_host_id: None,
            record_audit: true,
        })
        .expect("target-a");

    let manager = SessionManager::new(Arc::clone(&vault));
    let session = connect_with_auto_tofu(&manager, target_a.id)
        .await
        .expect("connect target-a");

    let audit_dir = tempfile::tempdir().expect("audit dir");
    let recorder = CastRecorder::start(
        audit_dir.path(),
        Arc::clone(&vault),
        target_a.id,
        target_a.name.clone(),
        100,
        30,
    )
    .expect("start cast recorder");

    let pty_mgr = PtyManager::new();
    let (summary, mut rx) = pty_mgr
        .open_pty(
            &session,
            100,
            30,
            Some(recorder.session_id),
            Some(Arc::clone(&recorder) as Arc<dyn kitessh_ssh::AuditFrameTap>),
        )
        .await
        .expect("open pty with audit");

    pty_mgr
        .write_input(summary.pty_id, b"echo KITESSH_AUDIT_\"OK\"\n".to_vec())
        .await
        .expect("write echo");

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut seen = String::new();
    while Instant::now() < deadline {
        if let Ok(Some(PtyEvent::Data(bytes))) =
            tokio::time::timeout(Duration::from_secs(2), rx.recv()).await
        {
            seen.push_str(&String::from_utf8_lossy(&bytes));
            if seen.contains("KITESSH_AUDIT_OK") {
                break;
            }
        }
    }
    assert!(seen.contains("KITESSH_AUDIT_OK"));

    pty_mgr.close_pty(summary.pty_id).await;
    tokio::time::sleep(Duration::from_millis(120)).await;

    let (header, events) = read_cast_file(&recorder.file_path).expect("read .cast");
    assert_eq!(header.version, 2);
    assert_eq!(header.width, 100);
    assert_eq!(header.height, 30);
    assert!(
        events.iter().any(|e| e.data.contains("KITESSH_AUDIT_OK")),
        "recorded .cast should contain PTY output marker"
    );
    assert_eq!(recorder.dropped_frames(), 0);

    let indexed = vault.list_audit_sessions().expect("list audit");
    assert_eq!(indexed.len(), 1);
    assert!(indexed[0].ended_at.is_some());

    manager.disconnect_all().await;
}
