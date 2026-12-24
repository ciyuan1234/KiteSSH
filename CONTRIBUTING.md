# Contributing to KiteSSH

Thank you for your interest in contributing to KiteSSH!

## Engineering Standards

1. **Hexagonal Boundary**: Never import Tauri, UI, or desktop-only crates inside `crates/kitessh-domain`, `crates/kitessh-vault`, or `crates/kitessh-ssh`. All core engines must remain headlessly testable and mobile/OHOS-ready.
2. **Zero Unsafe & Zero Warnings**: The workspace enforces `#![forbid(unsafe_code)]`, `cargo fmt --check`, and `cargo clippy --workspace --all-targets -- -D warnings`.
3. **Security & Privacy Hygiene**:
   - Terminal recording must remain opt-in by default (`default_record_audit = false`).
   - Wrap runtime secret buffers in `zeroize::Zeroizing`; never log credentials or passphrases.
   - Never bypass `known_hosts` verification or silently overwrite mismatched fingerprints during sync.
   - Do not invent custom cryptography; use standard Argon2id + AES-256-GCM primitives.

## Local Verification Commands

```bash
node --test src/lib/validation.test.ts
pnpm build
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --lib

# 4-node Docker SSH E2E testbed
docker compose -f docker/docker-compose.test.yml up -d --build --wait
KITESSH_DOCKER_TESTS=1 cargo test -p kitessh-ssh --test docker_ssh_e2e -- --nocapture
docker compose -f docker/docker-compose.test.yml down -v
```
