# ADR-0005: Migration from Tauri WebView to Pure-Rust Native GPUI + `alacritty_terminal`

- **Status**: Accepted (Supersedes ADR-0001 and ADR-0004 for presentation layer)
- **Date**: 2026-12-23

## Context
After completing the initial Tauri v2 + React/xterm.js prototype, hands-on desktop testing revealed visual roughness, WebView process overhead, and dual-language toolchain friction (Node.js/pnpm/Vite alongside Rust).

Because KiteSSH strictly followed Hexagonal Architecture from Phase 0 (`kitessh-domain`, `kitessh-vault`, `kitessh-ssh` have **zero dependency on Tauri**), replacing the presentation layer requires zero changes to the verified SSH, SFTP, ProxyJump, telemetry, tunnel, batch, and audit engines.

## Decision
1. Replace the Tauri/React WebView shell with **`crates/kitessh-gpui`** built on **`gpui-kit 1.1.0`** (`gpui 0.3.0` + `gpui-component 1.1.0` + `gpui-kit-assets`) using hardware GPU rendering (macOS Metal / Windows DirectX / Linux Vulkan).
2. Embed **`alacritty_terminal 0.26.0`** as the VT100/xterm state machine paired with a custom GPU `GpuTerminalElement` supporting ANSI 16/256/TrueColor, CJK wide glyphs, selection/clipboard, scrollback, and live resize—reused identically for both live SSH PTY tabs and `asciinema v2` audit replay.
3. Bridge `tokio`-based `russh` async I/O into GPUI's event loop through a lightweight `TokioRuntime` global + `async-channel`.
4. Add compile-time type-safe bilingual localization (`zh-CN` / `en-US`) synced with `gpui-component`'s internal locale and a 6-section persistent `Settings` workbench stored in SQLite (Schema Migration v2).

## Consequences
- **Positive**: 100% Pure Rust single-language repository (zero Node.js / Vite / WebView dependency); native GPU charts (`AreaChart`) and 120fps terminal rendering; seamless Dark/Light themes and live language switching; all 21 core unit + Docker E2E tests remain untouched and green.
- **Negative**: Requires Rust `>= 1.100.1` (pinned reproducibly via `rust-toolchain.toml`) and a native GPU shader toolchain (Xcode Metal on macOS).
