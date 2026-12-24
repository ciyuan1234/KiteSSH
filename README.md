<p align="center">
  <img src="docs/app-icon.png" width="96" alt="KiteSSH App Icon" />
</p>

<h1 align="center">KiteSSH</h1>

<p align="center">
  <strong>English</strong> · <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <a href="https://github.com/ciyuan1234/KiteSSH/actions/workflows/ci.yml"><img src="https://github.com/ciyuan1234/KiteSSH/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/ciyuan1234/KiteSSH/releases/latest"><img src="https://img.shields.io/github/v/release/ciyuan1234/KiteSSH" alt="Release" /></a>
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-blue" alt="License" /></a>
</p>

> A local-first, security-transparent cross-platform SSH & remote-ops workbench powered by a **GUI-free Rust core (`russh`, `russh-sftp`, `Argon2id`, `AES-256-GCM`, SQLite WAL)** and a **Tauri v2 + React 19 + Radix UI** adaptive Frosted-Glass shell.

> Download pre-built installers for macOS (Apple Silicon / Intel), Windows (x64), and Linux (`.deb` / `.AppImage`) from [**GitHub Releases**](https://github.com/ciyuan1234/KiteSSH/releases/latest).

---

## Core Architecture

```mermaid
flowchart TD
    UI["Tauri v2 + React 19 + Radix UI (Desktop Rail / Mobile Bottom Nav + Touch Keybar)"] --> Tauri["src-tauri (Commands, Local PTY desktop-only, VNC WS-RFB Bridge, RDP Launcher)"]
    Tauri --> SSH["kitessh-ssh (russh + russh-sftp + Telnet RFC 854 + Telemetry + Batch + Cast v2)"]
    Tauri --> Vault["kitessh-vault (Argon2id + AES-256-GCM + SQLite WAL + Known Hosts + Local-First Sync)"]
    CLI["kitessh-cli (Headless Smoke & Telemetry CLI)"] --> SSH
    CLI --> Vault
    SSH --> Domain["kitessh-domain (Entities, Settings, PlatformCapabilities, Sync Contracts · Zero I/O)"]
    Vault --> Domain
```

### Key Features
- **Multi-Protocol Connections**: SSH, SFTP, VNC (embedded noVNC via local Rust WS↔RFB bridge + optional SSH ProxyJump), RDP (reachability probe + auto SSH jump tunnel + native `.rdp` launcher on desktop), RFC 854 Telnet, and desktop Local Shell (`portable-pty`).
- **Transparent Security & Privacy Defaults**:
  - **Session recording is OFF by default** (`default_record_audit = false`); enabling it explicitly discloses that `.cast` files store raw terminal output unencrypted locally (`0600` on Unix) until deleted.
  - **Honest Vault Model**: Supports zero-friction local start (file-permission `0600` protected) and O(1) upgrade to an **Argon2id (`64 MiB`, `t=3`, `p=1`) + AES-256-GCM + AAD** Master Password for cryptographic at-rest protection.
  - **Strict `known_hosts` TOFU + MITM Guard**: First connection requires SHA-256 fingerprint confirmation; key mismatches require explicit acknowledgement before replacing.
  - **Safe `~/.ssh/config` Import**: Reads only explicitly declared `IdentityFile` paths, respects opt-in recording defaults, and never writes fake placeholder passwords.
- **Daily Ops Tooling**: `@xterm/xterm` WebGL terminal with search (`⌘F`), persistent Command Snippets (`⌘J`), SFTP inline text editor (`⌘S`), streaming chunked resume transfers, agentless `/proc` telemetry, `-L` port forwarding, Semaphore batch execution with configurable `CommandGuard` (`Standard` / `Strict`), and `asciinema v2` replay.
- **Local-First Offline Sync (Zero Cloud)**: Export/import auditable `.json` sync bundles with explicit scope toggles, opt-in Argon2id + AES-256-GCM encrypted credentials (`>=12`-char transfer passphrase), dry-run conflict diffs (`keep_local` / `prefer_incoming` / `keep_both`), and anti-MITM protection on `known_hosts`.
- **Signed Auto-Updates & Update Notifications**: Uses Tauri v2's `tauri-plugin-updater` with embedded **Ed25519 public-key verification** against GitHub Releases (`latest.json`), live download progress, one-click restart, "Skip This Version", opt-out startup check toggle in Settings, and graceful manual-download fallback.

---

## Cross-Platform Status (Honest Matrix)

| Platform | Runtime Path | Shared Rust Core | Current Local Verification |
| :--- | :--- | :--- | :--- |
| **macOS (ARM64 / Intel)** | Tauri v2 + `NSVisualEffect` Vibrancy | Full | **Built & published via Release (Ed25519 signed)** |
| **Windows (x64)** | Tauri v2 + Mica/Acrylic + `mstsc` | Full | **Built & published via GitHub Actions (`.msi` / `.exe`, signed)** |
| **Linux (x64)** | Tauri v2 + CSS Glass + `xfreerdp` | Full | **Built, CI-tested & published via GitHub Actions (`.deb` / `.AppImage`, signed)** |
| **iOS** | Tauri v2 Mobile (`#[cfg_attr(mobile, ...)]`) | SSH/SFTP/Vault/Sync (no local PTY / `.rdp`) | Mobile cfgs & touch UX implemented; **unverified** (missing `aarch64-apple-ios` Rust target) |
| **Android** | Tauri v2 Mobile | SSH/SFTP/Vault/Sync (no local PTY / `.rdp`) | Mobile cfgs & touch UX implemented; **unverified** (missing Android SDK/NDK & Rust target) |
| **HarmonyOS NEXT** | Separate ArkUI shell + Rust N-API FFI (not Tauri v2) | Pure Rust core decoupled & ready; HUKS adapter pending | **Unverified / architectural boundary only** (requires OHOS Rust target & ArkUI shell) |

---

## Local Verification Commands

```bash
# Frontend TypeScript tests & production bundle
node --test src/lib/validation.test.ts
pnpm build

# Rust static quality gates & unit tests
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --lib

# Native desktop build with embedded frontend
cargo build -p kitessh-desktop --features tauri/custom-protocol

# Optional 4-node Docker SSH E2E testbed
docker compose -f docker/docker-compose.test.yml up -d --build --wait
KITESSH_DOCKER_TESTS=1 cargo test -p kitessh-ssh --test docker_ssh_e2e -- --nocapture
docker compose -f docker/docker-compose.test.yml down -v
```

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
