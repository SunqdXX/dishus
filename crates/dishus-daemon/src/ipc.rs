//! Local control socket for the `dishus` CLI (a named pipe on Windows).

#[cfg(not(windows))]
use std::os::unix::fs::PermissionsExt;
use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result};
use iroh::Endpoint;
#[cfg(not(windows))]
use tokio::net::UnixListener;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    time::timeout,
};

use dishus_proto::{
    PairingInfo,
    ipc::{IpcDevice, IpcRequest, IpcResponse, IpcSession, IpcStatus, MAX_IPC_FRAME},
    read_frame, write_frame,
};

use crate::{net::pairing_info, state::AppState};

pub struct IpcContext {
    pub state: Arc<AppState>,
    pub endpoint: Endpoint,
    pub capture_backend: std::sync::RwLock<String>,
    /// Live: the input sink may become available after startup (see `RetryingInput`).
    pub input_backend: std::sync::Arc<std::sync::Mutex<String>>,
}

fn files_summary(st: &AppState) -> String {
    let f = &st.config.files;
    if !f.enabled {
        return "off (files.enabled in config.toml)".into();
    }
    format!(
        "on, up to {} MB, into {} ({} received since start)",
        f.max_file_mb,
        st.paths.files_dir.display(),
        st.files_received.load(std::sync::atomic::Ordering::Relaxed)
    )
}

/// Pause after a failed accept, so a lasting error doesn't spin.
const ACCEPT_RETRY: Duration = Duration::from_millis(200);

#[cfg(not(windows))]
pub async fn serve(ctx: Arc<IpcContext>) -> Result<()> {
    let path = ctx.state.paths.socket();
    // We hold the single-instance lock (main.rs), so any socket file here is stale.
    if path.exists() {
        std::fs::remove_file(&path).ok();
    }
    let listener =
        UnixListener::bind(&path).with_context(|| format!("binding {}", path.display()))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    let my_uid = rustix::process::getuid().as_raw();
    loop {
        // One failed accept (out of file handles, say) must not take the whole daemon down.
        let stream = match listener.accept().await {
            Ok((s, _)) => s,
            Err(e) => {
                tracing::warn!("control socket: {e}");
                tokio::time::sleep(ACCEPT_RETRY).await;
                continue;
            }
        };
        match stream.peer_cred() {
            Ok(c) if c.uid() == my_uid => {}
            other => {
                tracing::warn!("rejected control-socket client: {other:?}");
                continue;
            }
        }
        spawn_client(ctx.clone(), stream);
    }
}

/// Windows: a named pipe whose DACL only admits the current user, and whose clients' process
/// SID is checked again on connect (the counterpart of the uid check above).
#[cfg(windows)]
pub async fn serve(ctx: Arc<IpcContext>) -> Result<()> {
    let name = dishus_win::pipe_name()?;
    let my_sid = dishus_win::current_user_sid()?;
    // First instance: fails if anyone else already holds this name.
    let mut server = dishus_win::create_pipe_server(&name, true)
        .with_context(|| format!("creating control pipe {name}"))?;
    loop {
        // Fails when a client left before we got to it; that instance is used up then.
        let connected = server.connect().await;
        let stream = server;
        server = dishus_win::create_pipe_server(&name, false)
            .with_context(|| format!("creating control pipe {name}"))?;
        if let Err(e) = connected {
            tracing::warn!("control pipe: {e}");
            tokio::time::sleep(ACCEPT_RETRY).await;
            continue;
        }
        match dishus_win::pipe_client_sid(&stream) {
            Ok(sid) if sid == my_sid => {}
            other => {
                tracing::warn!("rejected control-pipe client: {other:?}");
                continue;
            }
        }
        spawn_client(ctx.clone(), stream);
    }
}

fn spawn_client<S>(ctx: Arc<IpcContext>, mut stream: S)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let res: Result<()> = async {
            let req: IpcRequest = timeout(
                Duration::from_secs(5),
                read_frame(&mut stream, MAX_IPC_FRAME),
            )
            .await??;
            if let IpcRequest::SendFile { path } = req {
                return send_file(&ctx.state, path, &mut stream).await;
            }
            let resp = handle(&ctx, req).await;
            write_frame(&mut stream, &resp, MAX_IPC_FRAME).await?;
            Ok(())
        }
        .await;
        if let Err(e) = res {
            tracing::debug!("ipc: {e:#}");
        }
    });
}

/// `dishus send`: hand the file to the session's outbox, report progress every 250 ms until it's
/// done. `dishus send` writes nothing after its request, so the connection closing (Ctrl-C) or a
/// failed progress write means it's gone: returning drops `result`, which cancels the transfer.
pub async fn send_file<S>(st: &AppState, path: String, stream: &mut S) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let path = std::path::PathBuf::from(path);
    let size = match std::fs::metadata(&path) {
        _ if !path.is_absolute() => Err("need an absolute path".to_string()),
        Ok(m) if m.is_file() => Ok(m.len()),
        Ok(_) => Err(format!("{} is not a file", path.display())),
        Err(e) => Err(format!("{}: {e}", path.display())),
    };
    let outbox = st.files_outbox().ok_or_else(|| {
        "no phone connected (or its DiShus is too old to receive files)".to_string()
    });
    let (size, (phone, outbox)) = match (size, outbox) {
        (Ok(s), Ok(o)) => (s, o),
        (Err(e), _) | (_, Err(e)) => {
            write_frame(stream, &IpcResponse::Error(e), MAX_IPC_FRAME).await?;
            return Ok(());
        }
    };
    let (progress, seen) = tokio::sync::watch::channel(0u64);
    let (done, mut result) = tokio::sync::oneshot::channel();
    let job = crate::files_out::Outgoing {
        path,
        progress,
        done,
    };
    if outbox.send(job).await.is_err() {
        write_frame(stream, &err("the session just ended"), MAX_IPC_FRAME).await?;
        return Ok(());
    }
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    let mut byte = [0u8; 1];
    loop {
        tokio::select! {
            _ = tokio::io::AsyncReadExt::read(stream, &mut byte) => return Ok(()),
            r = &mut result => {
                let resp = match r {
                    Ok(Ok(name)) => IpcResponse::Ok(format!("saved on {phone} as {name}")),
                    Ok(Err(e)) => err(format!("{e:#}")),
                    Err(_) => err("the session ended"),
                };
                write_frame(stream, &resp, MAX_IPC_FRAME).await?;
                return Ok(());
            }
            _ = tick.tick() => {
                let sent = *seen.borrow();
                write_frame(stream, &IpcResponse::Progress { sent, size }, MAX_IPC_FRAME).await?;
            }
        }
    }
}

fn err(e: impl std::fmt::Display) -> IpcResponse {
    IpcResponse::Error(e.to_string())
}

async fn handle(ctx: &IpcContext, req: IpcRequest) -> IpcResponse {
    let st = &ctx.state;
    match req {
        IpcRequest::Status => {
            let addr = ctx.endpoint.addr();
            let sessions = st
                .sessions()
                .into_iter()
                .map(|s| IpcSession {
                    id: s.peer.to_string(),
                    name: s.name,
                    since: s.since,
                    path: s.path,
                })
                .collect();
            IpcResponse::Status(Box::new(IpcStatus {
                version: dishus_proto::VERSION.into(),
                pc_name: st.config.pc_name.clone(),
                endpoint_id: ctx.endpoint.id().to_string(),
                relays: addr.relay_urls().map(|u| u.to_string()).collect(),
                direct_addrs: addr.ip_addrs().map(|a| a.to_string()).collect(),
                lockdown: st.lockdown.load(std::sync::atomic::Ordering::SeqCst),
                pairing_open: st.is_pairing_open(),
                sessions,
                devices: st.devices.read().expect("devices").list().len(),
                capture_backend: ctx.capture_backend.read().expect("capture desc").clone(),
                input_backend: ctx.input_backend.lock().expect("input status").clone(),
                files: files_summary(st),
                ssh: if st.config.ssh.enabled {
                    format!(
                        "on, to 127.0.0.1:{} ({} open)",
                        st.config.ssh.port,
                        st.tunnel_count()
                    )
                } else {
                    "off".into()
                },
            }))
        }
        IpcRequest::List => {
            let connected: Vec<String> = st.sessions().iter().map(|s| s.peer.to_string()).collect();
            let devs = st
                .devices
                .read()
                .expect("devices")
                .list()
                .iter()
                .map(|d| IpcDevice {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    paired_at: d.paired_at,
                    expires_at: d.expires_at,
                    last_seen: d.last_seen,
                    connected: connected.contains(&d.id),
                })
                .collect();
            IpcResponse::Devices(devs)
        }
        IpcRequest::Pair => match st.open_pairing() {
            Ok((token, ttl)) => {
                // Make sure we have a relay/addresses to put in the link.
                let _ = timeout(Duration::from_secs(5), ctx.endpoint.online()).await;
                let info: PairingInfo = pairing_info(&ctx.endpoint, st, *token);
                st.notifier.notify(
                    "DiShus: pairing open",
                    &format!("for {} seconds", ttl.as_secs()),
                );
                IpcResponse::Pairing {
                    uri: info.to_uri(),
                    ttl_secs: ttl.as_secs(),
                }
            }
            Err(e) => err(e),
        },
        IpcRequest::ClosePairing => {
            st.close_pairing();
            IpcResponse::Ok("pairing closed".into())
        }
        IpcRequest::Revoke { selector } => match st.revoke(&selector) {
            Ok(d) => IpcResponse::Ok(format!("revoked {} ({})", d.name, &d.id[..12])),
            Err(e) => err(e),
        },
        IpcRequest::Renew { selector, days } => match st.renew_selector(&selector, days) {
            Ok((d, exp)) => IpcResponse::Ok(format!("renewed {} until unix {exp}", d.name)),
            Err(e) => err(e),
        },
        IpcRequest::Kill => match st.kill() {
            Ok(n) => IpcResponse::Ok(format!(
                "killed {n} session(s); locked down until `dishus unlock`"
            )),
            Err(e) => err(format!(
                "sessions cut, but persisting lockdown failed: {e:#}"
            )),
        },
        IpcRequest::Unlock => match st.unlock() {
            Ok(()) => IpcResponse::Ok("unlocked".into()),
            Err(e) => err(e),
        },
        // handled in spawn_client: it answers with a stream of frames
        IpcRequest::SendFile { .. } => err("internal: SendFile"),
        IpcRequest::SetupCapture => match st.capture.setup_interactive().await {
            Ok(s) => IpcResponse::Ok(s),
            Err(e) => err(format!("{e:#}")),
        },
    }
}
