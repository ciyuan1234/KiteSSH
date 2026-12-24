use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit, Payload},
};
use argon2::{Algorithm, Argon2, Params, Version};
use kitessh_domain::DomainError;
use rand::RngCore;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

const DEK_WRAP_AAD: &[u8] = b"kitessh:vault:dek:v1";
const QUICK_MODE_DOMAIN: &[u8] = b"kitessh:vault:quick-mode:v1";
const NONCE_LEN: usize = 12;

/// Argon2id key derivation parameters persisted alongside vault metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    pub mem_cost_kib: u32,
    pub time_cost: u32,
    pub parallelism: u32,
}

impl Default for KdfParams {
    /// OWASP-aligned interactive desktop baseline: 64 MiB RAM, 3 iterations, 1 lane.
    fn default() -> Self {
        Self {
            mem_cost_kib: 65_536,
            time_cost: 3,
            parallelism: 1,
        }
    }
}

impl KdfParams {
    /// Lightweight Argon2id parameters strictly for fast automated tests.
    pub const fn fast_for_tests() -> Self {
        Self {
            mem_cost_kib: 1_024,
            time_cost: 1,
            parallelism: 1,
        }
    }
}

/// Active in-memory Data Encryption Key (DEK) wiped automatically via `Zeroizing` on drop.
pub struct VaultCipher {
    dek: Zeroizing<[u8; 32]>,
}

impl VaultCipher {
    pub fn from_raw_dek(dek: [u8; 32]) -> Self {
        Self {
            dek: Zeroizing::new(dek),
        }
    }

    pub fn generate() -> Self {
        let mut dek = Zeroizing::new([0u8; 32]);
        rand::rng().fill_bytes(dek.as_mut());
        Self { dek }
    }

    pub fn dek_bytes(&self) -> &[u8; 32] {
        &self.dek
    }

    /// Encrypts plaintext with AES-256-GCM using a fresh 96-bit CSPRNG nonce and bound AAD.
    ///
    /// Wire format: `[12-byte nonce][ciphertext || 16-byte GCM tag]`.
    pub fn encrypt_with_aad(&self, plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>, DomainError> {
        encrypt_raw(&self.dek, plaintext, aad)
    }

    /// Decrypts wire-formatted ciphertext and verifies integrity against the expected AAD.
    pub fn decrypt_with_aad(
        &self,
        blob: &[u8],
        aad: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, DomainError> {
        decrypt_raw(&self.dek, blob, aad)
    }
}

/// Generates a random 16-byte Argon2id salt.
pub fn generate_salt() -> [u8; 16] {
    let mut salt = [0u8; 16];
    rand::rng().fill_bytes(&mut salt);
    salt
}

/// Derives a 256-bit Key Encryption Key (KEK) from a master password using Argon2id.
pub fn derive_kek(
    master_password: &str,
    salt: &[u8; 16],
    params: KdfParams,
) -> Result<Zeroizing<[u8; 32]>, DomainError> {
    let argon_params = Params::new(
        params.mem_cost_kib,
        params.time_cost,
        params.parallelism,
        Some(32),
    )
    .map_err(|e| DomainError::Crypto(format!("invalid argon2 params: {e}")))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);

    let mut kek = Zeroizing::new([0u8; 32]);
    argon2
        .hash_password_into(master_password.as_bytes(), salt, kek.as_mut())
        .map_err(|e| DomainError::Crypto(format!("argon2 derivation failed: {e}")))?;
    Ok(kek)
}

/// Derives a fast local KEK for passwordless quick-start mode (`mem_cost_kib == 0`).
/// Keeps AES-256-GCM + row-AAD encryption active and enables O(1) upgrade to a Master Password later.
pub fn derive_passwordless_kek(salt: &[u8; 16]) -> Zeroizing<[u8; 32]> {
    let mut hasher = Sha256::new();
    hasher.update(QUICK_MODE_DOMAIN);
    hasher.update(salt);
    let digest = hasher.finalize();
    let mut kek = Zeroizing::new([0u8; 32]);
    kek.copy_from_slice(&digest);
    kek
}

/// Wraps the random 256-bit DEK using the derived KEK (Envelope Encryption).
pub fn wrap_dek(kek: &[u8; 32], dek: &[u8; 32]) -> Result<Vec<u8>, DomainError> {
    encrypt_raw(kek, dek, DEK_WRAP_AAD)
}

/// Unwraps the stored DEK using the derived KEK; fails with `InvalidMasterPassword` on GCM auth failure.
pub fn unwrap_dek(kek: &[u8; 32], wrapped: &[u8]) -> Result<Zeroizing<[u8; 32]>, DomainError> {
    let plain =
        decrypt_raw(kek, wrapped, DEK_WRAP_AAD).map_err(|_| DomainError::InvalidMasterPassword)?;
    if plain.len() != 32 {
        return Err(DomainError::Crypto(
            "unwrapped DEK has invalid length".into(),
        ));
    }
    let mut dek = Zeroizing::new([0u8; 32]);
    dek.copy_from_slice(&plain);
    Ok(dek)
}

/// Standard AES-256-GCM encryption with a caller-supplied 256-bit key and AAD.
pub(crate) fn encrypt_raw(
    key: &[u8; 32],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, DomainError> {
    let cipher = Aes256Gcm::new(key.into());
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rand::rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from(nonce_bytes);

    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|e| DomainError::Crypto(format!("aes-gcm encryption failed: {e}")))?;

    let mut out = Vec::with_capacity(NONCE_LEN + ciphertext.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

/// Standard AES-256-GCM decryption with a caller-supplied 256-bit key and AAD.
pub(crate) fn decrypt_raw(
    key: &[u8; 32],
    blob: &[u8],
    aad: &[u8],
) -> Result<Zeroizing<Vec<u8>>, DomainError> {
    if blob.len() < NONCE_LEN + 16 {
        return Err(DomainError::Crypto("ciphertext blob too short".into()));
    }
    let (nonce_slice, ciphertext) = blob.split_at(NONCE_LEN);
    let mut nonce_arr = [0u8; NONCE_LEN];
    nonce_arr.copy_from_slice(nonce_slice);
    let nonce = Nonce::from(nonce_arr);

    let cipher = Aes256Gcm::new(key.into());
    let plaintext = cipher
        .decrypt(
            &nonce,
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| DomainError::Crypto("aes-gcm authentication failed".into()))?;
    Ok(Zeroizing::new(plaintext))
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_encrypt_decrypt_with_aad() {
        let cipher = VaultCipher::generate();
        let aad = b"host-123:password";
        let secret = b"super-secret-ops-password";

        let ct1 = cipher.encrypt_with_aad(secret, aad).expect("encrypt 1");
        let ct2 = cipher.encrypt_with_aad(secret, aad).expect("encrypt 2");
        // Unique CSPRNG nonce guarantees IND-CPA randomized ciphertexts
        assert_ne!(ct1, ct2);

        let pt = cipher.decrypt_with_aad(&ct1, aad).expect("decrypt");
        assert_eq!(pt.as_slice(), secret);
    }

    #[test]
    fn aad_prevents_ciphertext_transplantation() {
        let cipher = VaultCipher::generate();
        let ct = cipher
            .encrypt_with_aad(b"root-pass", b"host-a:password")
            .expect("encrypt");

        let err = cipher
            .decrypt_with_aad(&ct, b"host-b:password")
            .expect_err("wrong host AAD must fail");
        assert!(matches!(err, DomainError::Crypto(_)));
    }

    #[test]
    fn tampered_ciphertext_is_rejected() {
        let cipher = VaultCipher::generate();
        let mut ct = cipher
            .encrypt_with_aad(b"private-key-pem", b"host-a:private_key")
            .expect("encrypt");
        let last = ct.len() - 1;
        ct[last] ^= 0x01;

        let err = cipher
            .decrypt_with_aad(&ct, b"host-a:private_key")
            .expect_err("bit flip must fail GCM tag check");
        assert!(matches!(err, DomainError::Crypto(_)));
    }

    #[test]
    fn envelope_wrap_unwrap_and_password_rotation() {
        let kdf = KdfParams::fast_for_tests();
        let salt1 = generate_salt();
        let kek1 = derive_kek("old-pass", &salt1, kdf).expect("kek1");
        let cipher = VaultCipher::generate();
        let wrapped1 = wrap_dek(&kek1, cipher.dek_bytes()).expect("wrap1");

        // Wrong password rejected
        let wrong_kek = derive_kek("wrong-pass", &salt1, kdf).expect("wrong kek");
        assert!(matches!(
            unwrap_dek(&wrong_kek, &wrapped1),
            Err(DomainError::InvalidMasterPassword)
        ));

        // Encrypt a credential before rotation
        let cred_ct = cipher
            .encrypt_with_aad(b"my-secret", b"h1:password")
            .expect("encrypt cred");

        // Rotate master password: only re-wrap DEK!
        let recovered_dek = unwrap_dek(&kek1, &wrapped1).expect("unwrap1");
        let salt2 = generate_salt();
        let kek2 = derive_kek("new-strong-pass", &salt2, kdf).expect("kek2");
        let wrapped2 = wrap_dek(&kek2, &recovered_dek).expect("wrap2");

        let dek_after_rotation = unwrap_dek(&kek2, &wrapped2).expect("unwrap2");
        let cipher2 = VaultCipher::from_raw_dek(*dek_after_rotation);
        let recovered_cred = cipher2
            .decrypt_with_aad(&cred_ct, b"h1:password")
            .expect("old credential decrypts after rotation");
        assert_eq!(recovered_cred.as_slice(), b"my-secret");
    }
}
