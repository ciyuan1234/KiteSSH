//! Envelope-encrypted credential vault, SQLite repository, OS keychain, and `known_hosts` store.

pub mod crypto;
pub mod db;
pub mod keychain;
pub mod service;
pub mod sync;

pub use crypto::{KdfParams, VaultCipher};
pub use keychain::{KeychainStore, MemoryKeychainStore, OsKeychainStore};
pub use service::VaultService;
