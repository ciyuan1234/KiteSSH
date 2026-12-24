use kitessh_domain::{DomainError, HostKeyCheck};
use kitessh_vault::VaultService;
use russh::client;
use russh::keys::{HashAlg, PublicKeyOrCertificate};
use std::sync::{Arc, Mutex};

/// `russh` client handler enforcing strict `known_hosts` TOFU and MITM mismatch detection.
pub struct KiteClientHandler {
    host: String,
    port: u16,
    vault: Arc<VaultService>,
    rejection: Arc<Mutex<Option<DomainError>>>,
}

impl KiteClientHandler {
    pub fn new(
        host: String,
        port: u16,
        vault: Arc<VaultService>,
    ) -> (Self, Arc<Mutex<Option<DomainError>>>) {
        let rejection = Arc::new(Mutex::new(None));
        (
            Self {
                host,
                port,
                vault,
                rejection: Arc::clone(&rejection),
            },
            rejection,
        )
    }

    fn record_rejection(&self, err: DomainError) {
        if let Ok(mut guard) = self.rejection.lock() {
            *guard = Some(err);
        }
    }
}

impl client::Handler for KiteClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let pubkey = server_public_key.public_key();
        let key_type = pubkey.algorithm().as_str().to_string();
        let fingerprint = pubkey.fingerprint(HashAlg::Sha256).to_string();

        match self
            .vault
            .check_known_host(&self.host, self.port, &key_type, &fingerprint)
        {
            Ok(HostKeyCheck::Trusted) => Ok(true),
            Ok(HostKeyCheck::UnknownFirstUse) => {
                self.record_rejection(DomainError::HostKeyVerificationRequired {
                    host: self.host.clone(),
                    port: self.port,
                    key_type,
                    fingerprint,
                });
                Ok(false)
            }
            Ok(HostKeyCheck::Mismatch {
                expected_fingerprint,
            }) => {
                self.record_rejection(DomainError::HostKeyMismatch {
                    host: self.host.clone(),
                    port: self.port,
                    key_type,
                    expected_fingerprint,
                    actual_fingerprint: fingerprint,
                });
                Ok(false)
            }
            Err(err) => {
                self.record_rejection(err);
                Ok(false)
            }
        }
    }
}
