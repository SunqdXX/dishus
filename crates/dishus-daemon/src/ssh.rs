//! The phone's SSH terminal: a tunnel to this PC's own SSH server, for a phone that passed the
//! gate (paired, not expired, no lockdown, `[ssh] enabled`). DiShus never sees the login.

use std::{sync::Arc, time::Duration};

use iroh::{
    EndpointId,
    endpoint::Connection,
    protocol::{AcceptError, ProtocolHandler},
};
use tokio::{net::TcpStream, time::timeout};

use dishus_proto::close_code;

use crate::{devices::now_unix, state::AppState};

/// The phone opens its stream right after the go-ahead.
const OPEN_DEADLINE: Duration = Duration::from_secs(20);
/// Look again at least this often: the pairing can be renewed, and the clock can jump.
const EXPIRY_CHECK: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub struct SshHandler(pub Arc<AppState>);

impl std::fmt::Debug for SshHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SshHandler")
    }
}

impl ProtocolHandler for SshHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let state = &self.0;
        let peer = conn.remote_id();
        let Some(id) = state.add_tunnel(&conn) else {
            conn.close(state.refusal_code(&peer).into(), b"");
            return Ok(());
        };
        let code = tokio::select! {
            code = tunnel(state, &conn) => code,
            () = until_refused(state, &peer) => state.refusal_code(&peer),
            _ = conn.closed() => close_code::REFUSED,
        };
        state.remove_tunnel(id);
        tracing::info!("ssh: tunnel for {} closed", peer.fmt_short());
        conn.close(code.into(), b"");
        Ok(())
    }
}

/// Carries one terminal to the SSH server and back. Returns the close code to end with.
async fn tunnel(state: &AppState, conn: &Connection) -> u32 {
    let port = state.config.ssh.port;
    let Ok(mut tcp) = TcpStream::connect(("127.0.0.1", port)).await else {
        tracing::info!("ssh: no SSH server answers on 127.0.0.1:{port}");
        return close_code::SSH_NO_SERVER;
    };
    let peer = conn.remote_id();
    let name = state.device(&peer).map_or_else(String::new, |d| d.name);
    tracing::info!("ssh: tunnel for {name} ({}) open", peer.fmt_short());
    state.notifier.notify("DiShus: SSH terminal opened", &name);
    let res: anyhow::Result<()> = async {
        conn.open_uni().await?.finish()?;
        let (send, recv) = timeout(OPEN_DEADLINE, conn.accept_bi()).await??;
        tokio::io::copy_bidirectional(&mut tcp, &mut tokio::io::join(recv, send)).await?;
        Ok(())
    }
    .await;
    if let Err(e) = res {
        tracing::debug!("ssh: {e:#}");
    }
    close_code::REFUSED
}

/// Returns once this phone is no longer allowed. `kill` and `revoke` close the connection
/// themselves; this is for a pairing that runs out.
async fn until_refused(state: &AppState, peer: &EndpointId) {
    while state.is_session_allowed(peer) {
        let left = state
            .device(peer)
            .map_or(0, |d| d.expires_at.saturating_sub(now_unix()));
        tokio::time::sleep(Duration::from_secs(left).min(EXPIRY_CHECK)).await;
    }
}
