# ADR-0001: Tauri v2 + Pure-Rust Cargo Workspace Architecture

- **Status**: Accepted
- **Date**: 2026-12-23

## Context
KiteSSH targets macOS, Windows, and Linux desktops while requiring low idle memory (`< 80 MB`), native OS keychain access, high-throughput async networking, and strong software engineering testability.

## Options Considered
1. **Electron + Node.js (`ssh2`)**: Fast UI prototyping, but bundles Chromium + Node (~250–400 MB idle RAM, ~100+ MB installer) and lacks native systems-level memory safety.
2. **Pure Rust GUI (`egui` / `iced` / `GPUI`)**: Ultra-small footprint, but building a complete VT100/xterm terminal emulator, Unicode/CJK wide-glyph shaping, and accessibility layer from scratch carries massive scope risk.
3. **Tauri v2 + Pure-Rust Workspace + `xterm.js` (WebGL)**: Uses OS-native WebView (WKWebView / WebView2 / WebKitGTK) with mature `xterm.js` terminal emulation, while isolating 100% of SSH/crypto/concurrency logic in pure Rust workspace crates.

## Decision
Adopt **Option 3**: Tauri v2 (`tauri 2.13.x`) as a thin desktop shell wrapping a Tauri-free Cargo Workspace (`kitessh-domain`, `kitessh-vault`, `kitessh-ssh`, `kitessh-cli`).

## Consequences
- **Positive**: Small binary, low idle RAM, full `cargo test` / `criterion` / Docker integration testing without spawning a GUI window, clean separation of concerns.
- **Negative**: Requires maintaining TypeScript/Rust IPC contract types across the Tauri boundary; mitigated via thin command wrappers and shared serde DTOs.
