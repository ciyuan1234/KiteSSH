# ADR-0002: Pure-Rust SSH & SFTP Engine (`russh` + `russh-sftp`)

- **Status**: Accepted
- **Date**: 2026-12-23

## Context
SSH clients in Rust typically choose between C bindings (`libssh2` via `ssh2-rs`), spawning external `ssh` subprocesses, or pure-Rust async protocol implementations (`russh`).

## Options Considered
1. **`ssh2-rs` (`libssh2` C bindings)**: Blocking API requiring thread-per-session wrappers, painful OpenSSL/libssh2 cross-compilation across macOS/Windows/Linux, and awkward channel multiplexing.
2. **Spawning system `ssh` CLI**: Relies on host OS OpenSSH version inconsistencies (especially Windows), breaks programmatic SFTP progress/resume and structured host-key callbacks.
3. **`russh 0.67.x` + `russh-sftp 4.0.x` on `tokio`**: Native async I/O, first-class channel multiplexing, direct `channel_open_direct_tcpip` -> `connect_stream` for multi-hop `ProxyJump`, modern cryptography (using `ring` backend to avoid requiring `cmake` for cross-platform builds), and zero C `libssh2` dependency.

## Decision
Adopt **Option 3** (`russh` + `russh-sftp`) with `nodelay: true` enabled for interactive PTY and SFTP latency.

## Consequences
- **Positive**: True single-connection multiplexing (PTY + SFTP + Telemetry + Tunnels over one TCP socket), clean programmatic host-key verification, seamless `tokio` cancellation and timeouts.
- **Negative**: `russh` exposes lower-level protocol primitives than high-level wrappers, requiring explicit handling of channel lifecycle, keepalives, and jump-chain handle ownership (encapsulated inside `kitessh-ssh`).
