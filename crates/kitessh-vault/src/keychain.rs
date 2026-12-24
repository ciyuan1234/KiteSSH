use kitessh_domain::DomainError;
use std::sync::Mutex;
use zeroize::Zeroizing;

#[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos")))]
const KEYCHAIN_SERVICE: &str = "dev.kitessh.workbench";
#[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos")))]
const KEYCHAIN_ACCOUNT: &str = "vault-dek-v1";

/// Abstraction over platform credential stores (macOS Keychain, Windows Credential Manager,
/// Linux Secret Service, and future mobile/HUKS adapters).
pub trait KeychainStore: Send + Sync {
    fn is_available(&self) -> bool;
    fn save_dek(&self, dek: &[u8; 32]) -> Result<(), DomainError>;
    fn load_dek(&self) -> Result<Option<Zeroizing<[u8; 32]>>, DomainError>;
    fn delete_dek(&self) -> Result<(), DomainError>;
}

/// Production OS-native keychain adapter backed by `keyring` on desktop platforms.
/// On mobile / HarmonyOS targets where desktop `keyring` is unsupported, reports unavailable
/// cleanly without weakening vault encryption.
#[derive(Debug, Default)]
pub struct OsKeychainStore;

#[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos")))]
impl OsKeychainStore {
    fn entry() -> Result<keyring::Entry, DomainError> {
        keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT)
            .map_err(|e| DomainError::Keychain(format!("failed to open OS keychain entry: {e}")))
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios", target_env = "ohos")))]
impl KeychainStore for OsKeychainStore {
    fn is_available(&self) -> bool {
        keyring::Entry::store_status().is_ok()
    }

    fn save_dek(&self, dek: &[u8; 32]) -> Result<(), DomainError> {
        let entry = Self::entry()?;
        entry
            .set_secret(dek)
            .map_err(|e| DomainError::Keychain(format!("failed to save DEK to OS keychain: {e}")))
    }

    fn load_dek(&self) -> Result<Option<Zeroizing<[u8; 32]>>, DomainError> {
        let entry = Self::entry()?;
        match entry.get_secret() {
            Ok(bytes) => {
                if bytes.len() != 32 {
                    return Err(DomainError::Keychain(
                        "keychain DEK payload has unexpected length".into(),
                    ));
                }
                let mut dek = Zeroizing::new([0u8; 32]);
                dek.copy_from_slice(&bytes);
                Ok(Some(dek))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(DomainError::Keychain(format!(
                "failed to read DEK from OS keychain: {e}"
            ))),
        }
    }

    fn delete_dek(&self) -> Result<(), DomainError> {
        let entry = Self::entry()?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(DomainError::Keychain(format!(
                "failed to delete DEK from OS keychain: {e}"
            ))),
        }
    }
}

#[cfg(any(target_os = "android", target_os = "ios", target_env = "ohos"))]
impl KeychainStore for OsKeychainStore {
    fn is_available(&self) -> bool {
        false
    }

    fn save_dek(&self, _dek: &[u8; 32]) -> Result<(), DomainError> {
        Err(DomainError::Keychain(
            "OS keychain adapter is not yet integrated on this platform".into(),
        ))
    }

    fn load_dek(&self) -> Result<Option<Zeroizing<[u8; 32]>>, DomainError> {
        Ok(None)
    }

    fn delete_dek(&self) -> Result<(), DomainError> {
        Ok(())
    }
}

/// Deterministic in-memory keychain double for unit and CI integration tests.
#[derive(Default)]
pub struct MemoryKeychainStore {
    slot: Mutex<Option<Zeroizing<[u8; 32]>>>,
    available: bool,
}

impl MemoryKeychainStore {
    pub fn available() -> Self {
        Self {
            slot: Mutex::new(None),
            available: true,
        }
    }

    pub fn unavailable() -> Self {
        Self {
            slot: Mutex::new(None),
            available: false,
        }
    }
}

impl KeychainStore for MemoryKeychainStore {
    fn is_available(&self) -> bool {
        self.available
    }

    fn save_dek(&self, dek: &[u8; 32]) -> Result<(), DomainError> {
        if !self.available {
            return Err(DomainError::Keychain("mock keychain unavailable".into()));
        }
        let mut guard = self
            .slot
            .lock()
            .map_err(|_| DomainError::Keychain("keychain mutex poisoned".into()))?;
        *guard = Some(Zeroizing::new(*dek));
        Ok(())
    }

    fn load_dek(&self) -> Result<Option<Zeroizing<[u8; 32]>>, DomainError> {
        if !self.available {
            return Ok(None);
        }
        let guard = self
            .slot
            .lock()
            .map_err(|_| DomainError::Keychain("keychain mutex poisoned".into()))?;
        Ok(guard.clone())
    }

    fn delete_dek(&self) -> Result<(), DomainError> {
        let mut guard = self
            .slot
            .lock()
            .map_err(|_| DomainError::Keychain("keychain mutex poisoned".into()))?;
        *guard = None;
        Ok(())
    }
}
