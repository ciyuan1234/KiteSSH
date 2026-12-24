# KiteSSH System Architecture

## 1. Architectural Principles

1. **Hexagonal Engine Isolation**: All domain logic, cryptography, persistence, and SSH protocol state machines live in pure Rust crates (`kitessh-domain`, `kitessh-vault`, `kitessh-ssh`) with **zero dependency on Tauri or GUI frameworks**. This allows headless testing, Criterion micro-benchmarking, Docker E2E validation, and CLI execution (`kitessh-cli`).
2. **Thin Adapter Shell**: `src-tauri` holds `AppState` (`Arc`-shared services), translates Tauri IPC commands to core calls, and bridges raw binary streams via Tauri v2 `Channel`.
3. **Explicit State & Error Taxonomy**: All failure modes (locked vault, MITM host key mismatch, cyclic jump chain, cancelled SFTP transfer, blocked critical command) are first-class typed variants in `DomainError`.
4. **Memory & Cryptography Hygiene**: Plaintext credentials and keys are wrapped in `zeroize::Zeroizing`, never logged via `tracing`, and persisted only as authenticated ciphertext (`AES-256-GCM` with row/column AAD).

## 2. Crate Dependency Graph

```mermaid
flowchart BT
    Domain["kitessh-domain (Pure Types & Errors)"]
    Vault["kitessh-vault (Crypto, SQLite, Keychain, KnownHosts)"]
    SSH["kitessh-ssh (russh, SFTP, ProxyJump, Telemetry, Tunnel, Batch, Audit)"]
    CLI["kitessh-cli (Headless Smoke & Stress CLI)"]
    Tauri["src-tauri (Tauri v2 Commands & Binary Channels)"]

    Vault --> Domain
    SSH --> Domain
    SSH --> Vault
    CLI --> Domain
    CLI --> Vault
    CLI --> SSH
    Tauri --> Domain
    Tauri --> Vault
    Tauri --> SSH
```

## 3. Concurrency & Connection Multiplexing Model

- **Session Registry**: `SessionManager` maps `HostId -> Arc<ManagedSession>` inside an async `RwLock`. Opening an SFTP tab, starting telemetry, or creating a port-forwarding tunnel reuses the live `russh::client::Handle` without a second TCP/SSH handshake.
- **Jump Chain Ownership**: When connecting via `Bastion_1 -> Bastion_2 -> Target`, `ManagedSession` retains `_jump_guards: Vec<Arc<client::Handle<...>>>` in hop order so parent SSH handles remain alive for the duration of the child tunneled stream and drop cleanly in reverse order.
- **PTY Backpressure & Frame Coalescing**: Each PTY channel spawns a reader task that batches incoming bytes up to `32 KiB` or `4 ms` before flushing a single `InvokeResponseBody::Raw` frame over Tauri's `Channel`, capping WebView IPC frequency to at most ~250 frames/sec even under megabytes/sec of remote stdout.
- **Audit Recording Isolation**: The PTY reader uses non-blocking `try_send` to a bounded channel (`capacity = 256`) feeding a background `CastRecorder` task. Slow filesystem writes never stall interactive typing; dropped-frame counters are tracked if overflow ever occurs.
- **Bounded Batch Concurrency**: `BatchRunner` limits simultaneous target executions via `Arc<tokio::sync::Semaphore>`, wrapping each host task with `tokio::time::timeout` so hung nodes cannot exhaust file descriptors or block healthy nodes.

## 4. Security Threat Model Summary

| Threat | Mitigation |
| :--- | :--- |
| Local SQLite database theft | Secrets encrypted with `AES-256-GCM`; DEK wrapped by `Argon2id`-derived KEK (64 MiB, t=3, p=1) |
| Ciphertext swapping across DB rows/fields | Per-record AAD binds `host_id:field_name` into GCM authentication tag |
| Credential leakage in memory dumps / logs | `Zeroizing<T>` wrappers on secrets & keys; custom `Debug` redaction |
| Man-in-the-Middle (MITM) SSH interception | Strict `known_hosts` SHA-256 verification; first connect requires user TOFU confirmation; key changes hard-blocked |
| Accidental destructive batch execution | Backend `CommandGuard` blocks `Critical` patterns unless explicit user confirmation token is supplied |
| Cycle DoS in ProxyJump configuration | Explicit visited-set DAG validation before opening sockets |
