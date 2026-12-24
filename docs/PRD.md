# KiteSSH Product Requirements Document (PRD)

> **Version**: 1.0.0-draft  
> **Scope Philosophy**: Focused, high-craft, local-first cross-platform SSH operations workbench.

## 1. Problem Statement & Target Users

Operations engineers, backend developers, and homelab maintainers routinely interact with multiple Linux servers over SSH. Existing solutions exhibit common trade-offs:
- Electron-based GUI tools consume 250–450 MB of RAM at idle and lag under high-volume terminal output.
- Legacy tools frequently store credentials with weak obfuscation or skip strict host-key verification.
- Setting up bastion (`ProxyJump`) chains, local port forwarding, SFTP transfers, ad-hoc health checks, and batch commands often forces switching across 3–5 separate tools.

**KiteSSH** solves this with a single, small-footprint desktop binary powered by a pure-Rust asynchronous SSH core (`tokio` + `russh`) and a thin Tauri v2 interface.

## 2. Core Functional Requirements

### FR-1: Local Encrypted Vault & Host Inventory
- **FR-1.1**: Protect all stored secrets (passwords, private keys, key passphrases) using Envelope Encryption (`Argon2id` KDF -> KEK -> `AES-256-GCM` wrapped DEK -> per-field `AES-256-GCM` with AAD).
- **FR-1.2**: Support optional OS keychain integration (macOS Keychain, Windows Credential Manager, Linux Secret Service) for ergonomic unlock without writing plaintext secrets to disk.
- **FR-1.3**: Support locking the vault at any time, explicitly zeroing in-memory key material (`zeroize`).
- **FR-1.4**: CRUD operations for hosts organized by groups and tags, supporting password and public-key authentication and optional jump-host reference (`jump_host_id`).
- **FR-1.5**: Strict SSH host key verification (`known_hosts`) with TOFU (Trust On First Use) prompt on first connect and hard blocking on key fingerprint mismatch (MITM protection).

### FR-2: Multiplexed SSH Terminal & Network Penetration
- **FR-2.1**: Maintain a single multiplexed SSH connection (`ManagedSession`) per host reused by PTY shells, SFTP, telemetry probes, and port-forwarding channels.
- **FR-2.2**: Support multi-hop `ProxyJump` chains with cycle detection (DAG validation) and automatic reverse-order teardown of upstream bastion handles.
- **FR-2.3**: Deliver raw PTY output over Tauri v2 binary `Channel` streams with adaptive frame coalescing (4 ms / 32 KB) rendered by WebGL-accelerated `xterm.js`.
- **FR-2.4**: Support Local Port Forwarding (`-L local_addr:local_port:remote_host:remote_port`) with live byte counters, active connection counts, and clean cancellation.

### FR-3: Agentless Host Telemetry
- **FR-3.1**: Collect real-time Linux host metrics over the existing SSH session without installing any remote agent, Python runtime, or third-party binaries.
- **FR-3.2**: Deterministically parse `/proc/stat`, `/proc/meminfo`, `/proc/loadavg`, `/proc/uptime`, `/proc/net/dev`, `df -Pk`, and `ps` across mainstream distributions (Ubuntu/Debian, RHEL/CentOS, Alpine/BusyBox).
- **FR-3.3**: Compute accurate time-delta CPU utilization and network RX/TX rates across ticks, with user-controlled pause/resume.

### FR-4: Reliable SFTP File Management
- **FR-4.1**: Browse remote directories, create folders, rename, chmod, and delete files/directories over a multiplexed `sftp` subsystem channel.
- **FR-4.2**: Stream uploads and downloads in fixed 128 KB chunks (constant memory footprint) with throttled progress reporting (bytes, speed, ETA) and immediate mid-transfer cancellation.
- **FR-4.3**: Atomic downloads via `.kitessh.part` temporary files with offset-based resume capability.

### FR-5: Multi-Host Batch Runner & Session Audit Replay
- **FR-5.1**: Execute a command concurrently across selected hosts with bounded concurrency (`Semaphore`), per-host timeout isolation, and separate stdout/stderr/exit-code reporting.
- **FR-5.2**: Backend-enforced `CommandGuard` classifying commands into `Safe`, `Caution`, and `Critical` (requiring explicit confirmation token for destructive commands like `rm -rf /`, `mkfs`, `dd of=/dev/`, `shutdown`).
- **FR-5.3**: Non-blocking PTY audit recording to standard `asciinema v2` (`.cast` NDJSON) files with SQLite session indexing and built-in timeline/speed (`0.5x`–`4x`) playback.

## 3. Explicit Non-Goals (Scope Guardrails)
- No cloud backend or multi-device sync server (local-first by design).
- No embedded IDE / syntax-highlighting code editor.
- No non-SSH protocols (Telnet, RDP, VNC, Serial).
- No plugin marketplace or theme store.

## 4. Non-Functional Requirements & Measurable Baselines

| Metric | Target Baseline | Verification Method |
| :--- | :--- | :--- |
| Cold Start to First Render (Release) | `< 800 ms` | Local macOS release binary measurement |
| Idle RSS Memory | `< 80 MB` | macOS `ps -o rss=` measurement |
| Terminal Flood Throughput (`seq 1 100000`) | Zero packet loss, no OOM, input echo `< 30 ms` | Docker SSH target stress test |
| `/proc` Parser Determinism | Unit test coverage `>= 90%` across Ubuntu + Alpine fixtures | `cargo test` + Golden Fixtures |
| SFTP 50 MB Integrity & Resume | 100% SHA-256 match, clean cancel without leaked handles | Docker SSH integration test |
| Batch Fault Isolation | Timed-out / unreachable node never stalls healthy nodes | 3-node Docker integration test |
| CI Quality Gate | Zero warnings (`clippy -D warnings`, `fmt`, `tsc`) | GitHub Actions & local script |
