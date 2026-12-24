use crate::{pty::PtyEvent, session::ManagedSession};
use kitessh_domain::DomainError;
use std::{collections::HashMap, sync::Arc};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    sync::{RwLock, mpsc},
};
use uuid::Uuid;

// RFC 854 Telnet command bytes
const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const SE: u8 = 240;

const OPT_ECHO: u8 = 1;
const OPT_SGA: u8 = 3;

struct TelnetHandle {
    input_tx: mpsc::Sender<Vec<u8>>,
    abort_handle: tokio::task::AbortHandle,
}

/// Asynchronous pure-Rust RFC 854 Telnet session manager (supports direct TCP and SSH jump tunneling).
#[derive(Default)]
pub struct TelnetManager {
    sessions: RwLock<HashMap<Uuid, TelnetHandle>>,
}

impl TelnetManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn open_direct(
        &self,
        hostname: &str,
        port: u16,
    ) -> Result<(Uuid, mpsc::Receiver<PtyEvent>), DomainError> {
        let addr = format!("{hostname}:{port}");
        let stream = TcpStream::connect(&addr).await.map_err(|e| {
            DomainError::SshConnection(format!("telnet connect {addr} failed: {e}"))
        })?;
        let _ = stream.set_nodelay(true);
        Ok(self.spawn_stream(stream).await)
    }

    pub async fn open_via_ssh(
        &self,
        jump_session: &Arc<ManagedSession>,
        hostname: &str,
        port: u16,
    ) -> Result<(Uuid, mpsc::Receiver<PtyEvent>), DomainError> {
        let channel = jump_session
            .open_direct_tcpip(hostname, port, "127.0.0.1", 0)
            .await?;
        let stream = channel.into_stream();
        Ok(self.spawn_stream(stream).await)
    }

    async fn spawn_stream<S>(&self, stream: S) -> (Uuid, mpsc::Receiver<PtyEvent>)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let pty_id = Uuid::new_v4();
        let (event_tx, event_rx) = mpsc::channel::<PtyEvent>(256);
        let (input_tx, mut input_rx) = mpsc::channel::<Vec<u8>>(128);

        let task = tokio::spawn(async move {
            let (mut reader, mut writer) = tokio::io::split(stream);
            let mut buf = [0u8; 4096];
            let mut parser = TelnetIacFilter::default();

            loop {
                tokio::select! {
                    read_res = reader.read(&mut buf) => {
                        match read_res {
                            Ok(0) => break,
                            Ok(n) => {
                                let (clean, replies) = parser.process(&buf[..n]);
                                if !replies.is_empty() && writer.write_all(&replies).await.is_err() {
                                    break;
                                }
                                if !clean.is_empty() && event_tx.send(PtyEvent::Data(clean)).await.is_err() {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    maybe_in = input_rx.recv() => {
                        match maybe_in {
                            Some(data) => {
                                // Escape literal 0xFF bytes per RFC 854
                                let mut escaped = Vec::with_capacity(data.len());
                                for b in data {
                                    escaped.push(b);
                                    if b == IAC {
                                        escaped.push(IAC);
                                    }
                                }
                                if writer.write_all(&escaped).await.is_err() {
                                    break;
                                }
                            }
                            None => break,
                        }
                    }
                }
            }
            let _ = event_tx.send(PtyEvent::Closed { exit_code: None }).await;
        });

        self.sessions.write().await.insert(
            pty_id,
            TelnetHandle {
                input_tx,
                abort_handle: task.abort_handle(),
            },
        );
        (pty_id, event_rx)
    }

    pub async fn write_input(&self, pty_id: Uuid, bytes: Vec<u8>) -> Result<(), DomainError> {
        let tx = self
            .sessions
            .read()
            .await
            .get(&pty_id)
            .map(|h| h.input_tx.clone())
            .ok_or_else(|| DomainError::NotFound(format!("telnet session {pty_id}")))?;
        tx.send(bytes)
            .await
            .map_err(|_| DomainError::SshChannel("telnet session closed".into()))
    }

    pub async fn close(&self, pty_id: Uuid) {
        if let Some(handle) = self.sessions.write().await.remove(&pty_id) {
            handle.abort_handle.abort();
        }
    }
}

#[derive(Default)]
struct TelnetIacFilter {
    state: IacState,
}

#[derive(Default, Clone, Copy)]
enum IacState {
    #[default]
    Normal,
    Iac,
    Negotiate(u8),
    Subneg,
    SubnegIac,
}

impl TelnetIacFilter {
    fn process(&mut self, input: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let mut clean = Vec::with_capacity(input.len());
        let mut reply = Vec::new();

        for &b in input {
            match self.state {
                IacState::Normal => {
                    if b == IAC {
                        self.state = IacState::Iac;
                    } else {
                        clean.push(b);
                    }
                }
                IacState::Iac => match b {
                    IAC => {
                        clean.push(IAC);
                        self.state = IacState::Normal;
                    }
                    WILL | WONT | DO | DONT => {
                        self.state = IacState::Negotiate(b);
                    }
                    SB => {
                        self.state = IacState::Subneg;
                    }
                    _ => {
                        self.state = IacState::Normal;
                    }
                },
                IacState::Negotiate(cmd) => {
                    match cmd {
                        WILL => {
                            if b == OPT_ECHO || b == OPT_SGA {
                                reply.extend_from_slice(&[IAC, DO, b]);
                            } else {
                                reply.extend_from_slice(&[IAC, DONT, b]);
                            }
                        }
                        DO => {
                            if b == OPT_SGA {
                                reply.extend_from_slice(&[IAC, WILL, b]);
                            } else {
                                reply.extend_from_slice(&[IAC, WONT, b]);
                            }
                        }
                        _ => {}
                    }
                    self.state = IacState::Normal;
                }
                IacState::Subneg => {
                    if b == IAC {
                        self.state = IacState::SubnegIac;
                    }
                }
                IacState::SubnegIac => {
                    if b == SE {
                        self.state = IacState::Normal;
                    } else if b != IAC {
                        self.state = IacState::Subneg;
                    }
                }
            }
        }
        (clean, reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telnet_iac_filter_negotiates_sga_and_strips_commands() {
        let mut filter = TelnetIacFilter::default();
        let raw = [IAC, WILL, OPT_SGA, IAC, DO, 31, b'O', b'K', IAC, IAC];
        let (clean, reply) = filter.process(&raw);
        assert_eq!(clean, vec![b'O', b'K', IAC]);
        assert_eq!(reply, vec![IAC, DO, OPT_SGA, IAC, WONT, 31]);
    }
}
