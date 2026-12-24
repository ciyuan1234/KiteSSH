# ADR-0003: Envelope Encryption Vault with Argon2id, AES-256-GCM, AAD & OS Keychain

- **Status**: Accepted
- **Date**: 2026-12-23

## Context
An SSH operations tool handles highly sensitive assets (root passwords, private keys, passphrases). Storing credentials in plaintext config files or reversible fixed-key obfuscation is unacceptable.

## Decision
Implement **Envelope Encryption** in `kitessh-vault`:
1. Generate a cryptographically random 256-bit **Data Encryption Key (DEK)** upon vault initialization.
2. Derive a 256-bit **Key Encryption Key (KEK)** from the user's Master Password via **Argon2id** (`m = 64 MiB`, `t = 3`, `p = 1`, unique 16-byte salt).
3. Wrap the DEK with the KEK using `AES-256-GCM` (stored in `vault_meta`).
4. Encrypt every sensitive credential field with the DEK using `AES-256-GCM`, a fresh 96-bit CSPRNG nonce, and **Additional Authenticated Data (AAD)** set to `<host_id>:<field_name>`.
5. Optionally store the DEK in the platform's native keychain (`keyring 4.2.x`: macOS Keychain / Windows Credential Manager / Linux Secret Service) for seamless reopen, while preserving instant manual lock (`zeroize` memory wipe).

## Consequences
- **Positive**: Rotating the Master Password only re-wraps the DEK (O(1) operation); AAD prevents ciphertext transplantation across hosts or columns; vault file alone is useless without either Master Password or unlocked OS keychain.
- **Negative**: Master Password recovery is intentionally impossible if forgotten and not stored in OS keychain; clearly communicated in UI.
