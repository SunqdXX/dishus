//! Phone-side transport: pairing and remote-control sessions over iroh.

use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use bytes::Bytes;
use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayMode, RelayUrl, SecretKey, TransportAddr,
    endpoint::{ConnectOptions, Connection, presets},
};
use tokio::{sync::mpsc, task::JoinHandle, time::timeout};

use dishus_proto::{
    ALPN_PAIR, ALPN_SSH, CAPTURE_OPEN_TIMEOUT_MS, ClientMsg, FrameError, HEARTBEAT_INTERVAL_MS,
    MAX_CONTROL_FRAME, MAX_VIDEO_FRAME, PROTO_VERSION, PairRequest, PairResponse, PairingInfo,
    SESSION_ALPNS, SESSION_IDLE_TIMEOUT_MS, ServerMsg, StreamParams, VideoHeader,
    files::{CANCELLED, FileAnswer, FileOffer, FileRefusal, FileResult, MAX_FILE_FRAME},
    frame::Validate,
    read_frame, session_version, write_frame,
};

use crate::vault::PairedPc;

/// The PC refused this (paired) phone and said why. See [`dishus_proto::close_code`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// `dishus kill` is in effect on the PC.
    Lockdown,
    /// The pairing expired.
    Expired,
    /// SSH is turned off in the PC's config (the default).
    SshOff,
    /// SSH is allowed, but no SSH server answers on the PC.
    SshNoServer,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Refusal::Lockdown => {
                "the PC is locked down (dishus kill); run `dishus unlock` on the PC"
            }
            Refusal::Expired => {
                "the pairing has expired; run `dishus renew` on the PC or pair again"
            }
            Refusal::SshOff => "SSH is turned off in the PC's DiShus settings",
            Refusal::SshNoServer => "no SSH server is running on the PC",
        })
    }
}
impl std::error::Error for Refusal {}

impl Refusal {
    fn from_conn_error(e: &iroh::endpoint::ConnectionError) -> Option<Self> {
        match e {
            iroh::endpoint::ConnectionError::ApplicationClosed(c) => {
                match u32::try_from(c.error_code.into_inner()).ok()? {
                    dishus_proto::close_code::LOCKDOWN => Some(Refusal::Lockdown),
                    dishus_proto::close_code::EXPIRED => Some(Refusal::Expired),
                    dishus_proto::close_code::SSH_OFF => Some(Refusal::SshOff),
                    dishus_proto::close_code::SSH_NO_SERVER => Some(Refusal::SshNoServer),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Look through an error chain (connect error, stream error, ...) for a refusal code.
    pub fn find(e: &anyhow::Error) -> Option<Self> {
        e.chain().find_map(|c| {
            if let Some(r) = c.downcast_ref::<Refusal>() {
                return Some(*r);
            }
            c.downcast_ref::<iroh::endpoint::ConnectionError>()
                .and_then(Self::from_conn_error)
        })
    }
}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Default)]
pub struct NetConfig {
    /// Relay URLs; empty = iroh's public default relays.
    pub relays: Vec<String>,
    pub disable_relays: bool,
    /// Loopback only, no relays, no DNS lookup (tests).
    pub local_test: bool,
}

impl NetConfig {
    fn relay_mode(&self) -> Result<RelayMode> {
        if self.disable_relays || self.local_test {
            return Ok(RelayMode::Disabled);
        }
        if self.relays.is_empty() {
            return Ok(RelayMode::Default);
        }
        let urls = self
            .relays
            .iter()
            .map(|r| {
                r.parse::<RelayUrl>()
                    .with_context(|| format!("bad relay url {r}"))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(RelayMode::custom(urls))
    }
}

pub struct Client {
    endpoint: Endpoint,
    /// When the app last reported a network change (see [`Client::network_change`]).
    net_changed: NetChanged,
}

type NetChanged = Arc<std::sync::Mutex<Option<Instant>>>;

fn pc_addr(endpoint_id: &[u8; 32], relays: &[String], addrs: &[String]) -> Result<EndpointAddr> {
    let id = EndpointId::from_bytes(endpoint_id).context("bad PC id")?;
    let mut parts: Vec<TransportAddr> = Vec::new();
    for a in addrs {
        if let Ok(sa) = a.parse::<SocketAddr>() {
            parts.push(TransportAddr::Ip(sa));
        }
    }
    for r in relays {
        if let Ok(u) = r.parse::<RelayUrl>() {
            parts.push(TransportAddr::Relay(u));
        }
    }
    Ok(EndpointAddr::from_parts(id, parts))
}

impl Client {
    pub async fn new(secret_key: &[u8; 32], net: &NetConfig) -> Result<Self> {
        let sk = SecretKey::from_bytes(secret_key);
        let mut b = if net.local_test {
            Endpoint::builder(presets::Minimal)
                .clear_ip_transports()
                .bind_addr(SocketAddr::from(([127, 0, 0, 1], 0)))?
        } else {
            Endpoint::builder(presets::N0)
        };
        b = b.secret_key(sk).relay_mode(net.relay_mode()?);
        Ok(Self {
            endpoint: b.bind().await?,
            net_changed: Arc::default(),
        })
    }

    pub fn endpoint_id(&self) -> EndpointId {
        self.endpoint.id()
    }

    pub async fn close(&self) {
        self.endpoint.close().await;
    }

    /// Redeem a pairing link. On success the PC has stored this phone's public key.
    pub async fn pair(&self, info: &PairingInfo, device_name: &str) -> Result<PairedPc> {
        let addr = pc_addr(&info.endpoint_id, &info.relays, &info.addrs)?;
        let conn = timeout(CONNECT_TIMEOUT, self.endpoint.connect(addr, ALPN_PAIR))
            .await
            .context("timed out reaching the PC (is pairing still open?)")?
            .context("could not reach the PC (pairing window closed or offline)")?;
        let (mut send, mut recv) = conn.open_bi().await?;
        let req = PairRequest {
            proto_version: PROTO_VERSION,
            token: info.token,
            device_name: device_name.to_owned(),
        };
        req.validate().map_err(|e| anyhow::anyhow!(e))?;
        write_frame(&mut send, &req, 512).await?;
        drop(req);
        send.finish()?;
        let resp: PairResponse = timeout(Duration::from_secs(15), read_frame(&mut recv, 512))
            .await
            .context("PC did not answer")?
            .context("pairing refused")?;
        conn.close(0u32.into(), b"");
        match resp {
            PairResponse::Accepted {
                pc_name,
                expires_at,
            } => Ok(PairedPc {
                endpoint_id: info.endpoint_id,
                name: pc_name,
                relays: info.relays.clone(),
                addrs: info.addrs.clone(),
                expires_at,
            }),
            PairResponse::Rejected => bail!("pairing rejected (wrong or expired code)"),
        }
    }

    /// Tell iroh the network may have changed (Android: iroh can't see it from native code).
    /// Re-probes paths at once so live connections migrate instead of stalling.
    /// Also lets live sessions give up quickly on a PC that went silent with the old network.
    pub async fn network_change(&self) {
        *self.net_changed.lock().expect("net_changed") = Some(Instant::now());
        self.endpoint.network_change().await;
    }

    pub async fn connect(
        &self,
        pc: &PairedPc,
        device_name: &str,
        params: StreamParams,
    ) -> Result<Session> {
        let addr = pc_addr(&pc.endpoint_id, &pc.relays, &pc.addrs)?;
        let res = async {
            // The newest session version the PC knows (3: files, 2: audio, 1): the PC picks.
            let older = SESSION_ALPNS[1..].iter().map(|a| a.to_vec()).collect();
            let opts = ConnectOptions::new().with_additional_alpns(older);
            let conn = timeout(CONNECT_TIMEOUT, async {
                anyhow::Ok(
                    self.endpoint
                        .connect_with_opts(addr, SESSION_ALPNS[0], opts)
                        .await?
                        .await?,
                )
            })
            .await
            .context("timed out reaching the PC")?
            .context("could not connect (offline, revoked or expired)")?;
            // The PC may refuse right after the handshake: depending on timing that surfaces
            // here or as an error while opening the control stream.
            let closed = conn.clone();
            Session::start(conn, device_name, params, self.net_changed.clone())
                .await
                .map_err(|e| {
                    match closed
                        .close_reason()
                        .as_ref()
                        .and_then(Refusal::from_conn_error)
                    {
                        Some(r) => anyhow::Error::new(r),
                        None => e,
                    }
                })
        }
        .await;
        res.map_err(|e| match Refusal::find(&e) {
            Some(r) => anyhow::Error::new(r),
            None => e,
        })
    }
}

impl Client {
    /// Opens an SSH tunnel to a paired PC: returns a loopback port that takes one TCP connection
    /// and carries it over iroh (direct or relayed, so it also works away from home) to the PC's
    /// own SSH server. Only one, so no other app on the phone can use the port later. The tunnel
    /// lives until that connection ends, the returned task is aborted or the PC closes it.
    pub async fn ssh_tunnel(&self, pc: &PairedPc) -> Result<(u16, JoinHandle<()>)> {
        let addr = pc_addr(&pc.endpoint_id, &pc.relays, &pc.addrs)?;
        let conn = timeout(CONNECT_TIMEOUT, async {
            let conn = self.endpoint.connect(addr, ALPN_SSH).await?;
            // The PC's go-ahead: without it, the close code says why.
            conn.accept_uni().await?;
            anyhow::Ok(conn)
        })
        .await
        .context("timed out reaching the PC")?
        .map_err(|e| match Refusal::find(&e) {
            Some(r) => anyhow::Error::new(r),
            None => e.context("could not reach the PC (offline, or its DiShus is too old for SSH)"),
        })?;
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let task = tokio::spawn(async move {
            tokio::select! {
                _ = async {
                    let (mut tcp, _) = listener.accept().await?;
                    drop(listener);
                    let (send, recv) = conn.open_bi().await?;
                    let mut stream = tokio::io::join(recv, send);
                    tokio::io::copy_bidirectional(&mut tcp, &mut stream).await
                } => {}
                _ = conn.closed() => {}
            }
            conn.close(0u32.into(), b"");
        });
        Ok((port, task))
    }
}

/// One Opus packet from the PC (session/2). `seq` gaps are lost or dropped packets.
#[derive(Debug, Clone)]
pub struct AudioPacket {
    pub header: dishus_proto::AudioHeader,
    pub data: Bytes,
}

/// The PC refused a file; the text is meant for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileRefused(pub FileRefusal);

impl std::fmt::Display for FileRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}
impl std::error::Error for FileRefused {}

/// A file the PC accepted. Dropped without [`FileUpload::finish`] it is cancelled, and the PC
/// deletes what it got.
pub struct FileUpload {
    send: iroh::endpoint::SendStream,
    recv: iroh::endpoint::RecvStream,
    size: u64,
    sent: u64,
    /// Finished and confirmed: nothing to cancel on drop.
    done: bool,
}

impl FileUpload {
    /// Bytes handed to the connection so far (for a progress bar).
    pub fn sent(&self) -> u64 {
        self.sent
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// Send the next piece. Waits while the link is busy, so `sent` follows the real speed.
    pub async fn write(&mut self, data: &[u8]) -> Result<()> {
        if self.sent + data.len() as u64 > self.size {
            bail!("more data than the size given");
        }
        self.send.write_all(data).await?;
        self.sent += data.len() as u64;
        Ok(())
    }

    /// Everything sent: wait until the PC saved it. Returns the name it used there.
    pub async fn finish(mut self) -> Result<String> {
        if self.sent != self.size {
            bail!("only {} of {} bytes sent", self.sent, self.size);
        }
        self.send.finish()?;
        // the PC answers after the last byte is on its disk (sync included)
        let r: FileResult = timeout(
            Duration::from_secs(120),
            read_frame(&mut self.recv, MAX_FILE_FRAME),
        )
        .await
        .context("the PC did not confirm the file")??;
        self.done = true;
        match r {
            FileResult::Saved { name } => Ok(name),
            FileResult::Failed => bail!("the PC could not save the file"),
        }
    }

    /// Stop now; the PC deletes the partial file.
    pub fn cancel(&mut self) {
        let _ = self.send.reset(CANCELLED.into());
    }
}

impl Drop for FileUpload {
    fn drop(&mut self) {
        if !self.done {
            let _ = self.send.reset(CANCELLED.into());
        }
    }
}

/// A file the PC offers (`dishus send`, beta); from [`Session::next_incoming_file`]. Answer
/// with [`FileDownload::accept`] or [`FileDownload::decline`], read it with
/// [`FileDownload::read`], then report [`FileDownload::saved`] or [`FileDownload::failed`].
/// Dropped before that, it is cancelled and the PC is told.
pub struct FileDownload {
    pub name: String,
    pub size: u64,
    send: iroh::endpoint::SendStream,
    recv: iroh::endpoint::RecvStream,
    got: u64,
    /// The PC has its answer: nothing to cancel on drop.
    done: bool,
}

/// The PC sends nothing for this long: give up (same as the PC's own stall limit).
const DOWNLOAD_STALL: Duration = Duration::from_secs(30);

impl FileDownload {
    pub fn received(&self) -> u64 {
        self.got
    }

    pub async fn accept(&mut self) -> Result<()> {
        write_frame(&mut self.send, &FileAnswer::Accept, MAX_FILE_FRAME).await?;
        Ok(())
    }

    pub async fn decline(mut self, why: FileRefusal) -> Result<()> {
        self.done = true;
        write_frame(&mut self.send, &FileAnswer::Refuse(why), MAX_FILE_FRAME).await?;
        self.send.finish()?;
        let _ = timeout(Duration::from_secs(2), self.send.stopped()).await;
        Ok(())
    }

    /// The next piece; `None` once exactly `size` bytes arrived and the PC ended the stream.
    pub async fn read(&mut self) -> Result<Option<Bytes>> {
        let chunk = match timeout(DOWNLOAD_STALL, self.recv.read_chunk(64 * 1024)).await {
            Err(_) => bail!("the PC stopped sending"),
            Ok(Err(iroh::endpoint::ReadError::Reset(code)))
                if code.into_inner() == u64::from(CANCELLED) =>
            {
                bail!("cancelled on the PC")
            }
            Ok(Err(e)) => bail!("connection lost: {e}"),
            Ok(Ok(c)) => c,
        };
        match chunk {
            None if self.got == self.size => Ok(None),
            None => bail!("the PC stopped after {} of {} bytes", self.got, self.size),
            Some(c) => {
                self.got += c.len() as u64;
                if self.got > self.size {
                    bail!("the PC sent more than the {} bytes it announced", self.size);
                }
                Ok(Some(c))
            }
        }
    }

    /// The file is in place under `name`: tell the PC.
    pub async fn saved(mut self, name: &str) -> Result<()> {
        self.done = true;
        let r = FileResult::Saved { name: name.into() };
        r.validate().map_err(|e| anyhow::anyhow!(e))?;
        write_frame(&mut self.send, &r, MAX_FILE_FRAME).await?;
        self.send.finish()?;
        let _ = timeout(Duration::from_secs(2), self.send.stopped()).await;
        Ok(())
    }

    /// Everything arrived but the file could not be kept.
    pub async fn failed(mut self) -> Result<()> {
        self.done = true;
        write_frame(&mut self.send, &FileResult::Failed, MAX_FILE_FRAME).await?;
        self.send.finish()?;
        Ok(())
    }

    /// Stop now; the PC hears "cancelled on the phone".
    pub fn cancel(&mut self) {
        self.done = true;
        let _ = self.recv.stop(CANCELLED.into());
        let _ = self.send.reset(CANCELLED.into());
    }
}

impl Drop for FileDownload {
    fn drop(&mut self) {
        if !self.done {
            self.cancel();
        }
    }
}

/// Video frame delivered in order, ready for the decoder.
#[derive(Debug, Clone)]
pub struct VideoPacket {
    pub header: VideoHeader,
    pub data: Bytes,
}

pub struct Session {
    conn: Connection,
    tx: mpsc::Sender<ClientMsg>,
    control_rx: tokio::sync::Mutex<mpsc::Receiver<ServerMsg>>,
    video_rx: tokio::sync::Mutex<mpsc::Receiver<VideoPacket>>,
    audio_rx: tokio::sync::Mutex<mpsc::Receiver<AudioPacket>>,
    incoming_rx: tokio::sync::Mutex<mpsc::Receiver<FileDownload>>,
    rtt_ms: Arc<AtomicU64>,
    closed: Arc<AtomicBool>,
    /// session/2 or newer: the PC can send audio.
    audio_supported: bool,
    /// session/3: the PC may take files.
    files_supported: bool,
    /// The PC's FilesInfo: (enabled, max bytes).
    files: Arc<std::sync::Mutex<Option<(bool, u64)>>>,
    /// Set when the watchdog gave up on a silent PC.
    timed_out: Arc<AtomicBool>,
    tasks: Vec<JoinHandle<()>>,
}

/// The PC answers every heartbeat; this long without any message from it means the session is
/// gone (the PC itself gives up on a silent phone after `SESSION_IDLE_TIMEOUT_MS`). Without this
/// the phone only noticed after QUIC's ~30 s idle timeout, e.g. after switching Wi-Fi off.
const PC_SILENT_MS: u64 = SESSION_IDLE_TIMEOUT_MS + 1000;
/// The PC's first message (Welcome) can take until screen capture is open.
const WELCOME_TIMEOUT_MS: u64 = CAPTURE_OPEN_TIMEOUT_MS + 5000;
/// Shortly after a network change, this much silence means the connection went down with the
/// old network: reconnecting at once beats waiting for the PC's idle timeout (measured on a
/// phone: Wi-Fi off cost ~6.4 s with the long wait).
const NET_CHANGE_SILENT_MS: u64 = 2 * HEARTBEAT_INTERVAL_MS + 500;
/// How long after a network change the short limit applies.
const NET_CHANGE_WINDOW: Duration = Duration::from_secs(20);

/// With video running, this long without a frame means it got stuck; the PC sends at least ~2 fps
/// even for a still screen (the capture re-sends the last image every 500 ms).
const VIDEO_STALL_MS: u64 = 1500;
/// How often to repeat the keyframe request while stuck.
const VIDEO_REREQUEST_MS: u64 = 1000;

/// Should the watchdog ask for a keyframe? `last_video_ms`: last frame delivered (None = video
/// never started, e.g. no capture: nothing to recover).
fn video_stalled(now_ms: u64, last_video_ms: Option<u64>, last_request_ms: u64) -> bool {
    last_video_ms.is_some_and(|t| {
        now_ms.saturating_sub(t) > VIDEO_STALL_MS
            && now_ms.saturating_sub(last_request_ms) >= VIDEO_REREQUEST_MS
    })
}

/// Watchdog decision. `last_rx_ms`: when the PC last sent anything (None = nothing yet).
fn pc_gone(now_ms: u64, last_rx_ms: Option<u64>, net_changed_recently: bool) -> bool {
    match last_rx_ms {
        None => now_ms > WELCOME_TIMEOUT_MS,
        Some(t) => {
            let silent = now_ms.saturating_sub(t);
            silent > PC_SILENT_MS || (net_changed_recently && silent > NET_CHANGE_SILENT_MS)
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
        self.conn.close(0u32.into(), b"");
    }
}

fn mono_ms(start: Instant) -> u64 {
    start.elapsed().as_millis() as u64
}

impl Session {
    async fn start(
        conn: Connection,
        device_name: &str,
        params: StreamParams,
        net_changed: NetChanged,
    ) -> Result<Self> {
        let (mut send, mut recv) = conn.open_bi().await?;
        let hello = ClientMsg::Hello {
            proto_version: PROTO_VERSION,
            device_name: device_name.to_owned(),
            stream: params,
        };
        hello.validate().map_err(|e| anyhow::anyhow!(e))?;
        write_frame(&mut send, &hello, MAX_CONTROL_FRAME).await?;

        let (tx, mut rx) = mpsc::channel::<ClientMsg>(256);
        let (ctl_tx, ctl_rx) = mpsc::channel::<ServerMsg>(64);
        let (vid_tx, vid_rx) = mpsc::channel::<VideoPacket>(8);
        let rtt_ms = Arc::new(AtomicU64::new(0));
        let closed = Arc::new(AtomicBool::new(false));
        let timed_out = Arc::new(AtomicBool::new(false));
        let last_rx = Arc::new(AtomicU64::new(0));
        // When the last video frame was delivered (ms since start + 1; 0 = none yet).
        let last_video = Arc::new(AtomicU64::new(0));
        let files: Arc<std::sync::Mutex<Option<(bool, u64)>>> = Arc::default();
        let start = Instant::now();

        // Writer + heartbeat.
        let w_closed = closed.clone();
        let writer = tokio::spawn(async move {
            let mut hb = tokio::time::interval(Duration::from_millis(HEARTBEAT_INTERVAL_MS));
            loop {
                let msg = tokio::select! {
                    m = rx.recv() => match m { Some(m) => m, None => break },
                    _ = hb.tick() => ClientMsg::Ping { t: mono_ms(start) },
                };
                let bye = matches!(msg, ClientMsg::Bye);
                if write_frame(&mut send, &msg, MAX_CONTROL_FRAME)
                    .await
                    .is_err()
                {
                    break;
                }
                if bye {
                    let _ = send.finish();
                    break;
                }
            }
            w_closed.store(true, Ordering::SeqCst);
        });

        // Control reader.
        let r_rtt = rtt_ms.clone();
        let r_closed = closed.clone();
        let r_last = last_rx.clone();
        let r_files = files.clone();
        let reader = tokio::spawn(async move {
            loop {
                let frame = read_frame::<_, ServerMsg>(&mut recv, MAX_CONTROL_FRAME).await;
                r_last.store(mono_ms(start) + 1, Ordering::Relaxed); // 0 = nothing yet
                match frame {
                    Ok(ServerMsg::Pong { t }) => {
                        r_rtt.store(mono_ms(start).saturating_sub(t), Ordering::Relaxed);
                    }
                    Ok(ServerMsg::FilesInfo { enabled, max_bytes }) => {
                        *r_files.lock().expect("files") = Some((enabled, max_bytes));
                    }
                    Ok(m) => {
                        let bye = matches!(m, ServerMsg::Bye { .. });
                        if ctl_tx.send(m).await.is_err() || bye {
                            break;
                        }
                    }
                    Err(FrameError::Closed) => break,
                    Err(e) => {
                        tracing::warn!("control stream: {e}");
                        break;
                    }
                }
            }
            r_closed.store(true, Ordering::SeqCst);
        });

        // Watchdog: close a session whose PC went silent, so the app reconnects promptly.
        let wd_conn = conn.clone();
        let wd_closed = closed.clone();
        let wd_timed_out = timed_out.clone();
        let wd_tx = tx.clone();
        let wd_last_video = last_video.clone();
        let watchdog = tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(250));
            let mut last_kf_req = 0u64;
            loop {
                tick.tick().await;
                let now = mono_ms(start);
                // Video stopped while the session lives (a lost keyframe request on the PC used to
                // freeze the picture for good): keep asking for a fresh IDR.
                if video_stalled(
                    now,
                    wd_last_video.load(Ordering::Relaxed).checked_sub(1),
                    last_kf_req,
                ) {
                    last_kf_req = now;
                    tracing::debug!("no video for {VIDEO_STALL_MS} ms; requesting a keyframe");
                    let _ = wd_tx.try_send(ClientMsg::RequestKeyframe);
                }
                let last = last_rx.load(Ordering::Relaxed);
                let recent = net_changed
                    .lock()
                    .expect("net_changed")
                    .is_some_and(|t| t.elapsed() < NET_CHANGE_WINDOW);
                if pc_gone(mono_ms(start), last.checked_sub(1), recent) {
                    tracing::warn!(
                        "PC not answering (network change: {recent}); closing the session"
                    );
                    wd_timed_out.store(true, Ordering::SeqCst);
                    wd_closed.store(true, Ordering::SeqCst);
                    wd_conn.close(0u32.into(), b"pc silent");
                    break;
                }
            }
        });

        // Video receiver: streams are accepted in stream-id order, which is frame order.
        let v_conn = conn.clone();
        let v_tx = tx.clone();
        let v_last = last_video.clone();
        let video = tokio::spawn(async move {
            let mut last_seq = 0u64;
            let mut need_key = true;
            let mut last_kf_req = Instant::now() - Duration::from_secs(10);
            let mut request_key = |need: &mut bool| {
                *need = true;
                if last_kf_req.elapsed() > Duration::from_millis(250) {
                    last_kf_req = Instant::now();
                    let _ = v_tx.try_send(ClientMsg::RequestKeyframe);
                }
            };
            while let Ok(mut s) = v_conn.accept_uni().await {
                let buf = match s.read_to_end(MAX_VIDEO_FRAME).await {
                    Ok(b) => b,
                    Err(_) => {
                        // reset by the PC (stalled) or oversize: next usable frame is an IDR
                        request_key(&mut need_key);
                        continue;
                    }
                };
                let Ok((h, payload)) = VideoHeader::decode(&buf) else {
                    request_key(&mut need_key);
                    continue;
                };
                let in_order = h.seq == last_seq + 1;
                if h.seq <= last_seq && last_seq != 0 && !h.is_keyframe() {
                    continue; // stale (new stream after restart starts at 1 with a keyframe)
                }
                last_seq = h.seq;
                if h.is_keyframe() {
                    need_key = false;
                } else if !in_order {
                    request_key(&mut need_key);
                }
                if need_key {
                    continue;
                }
                v_last.store(mono_ms(start) + 1, Ordering::Relaxed);
                let pkt = VideoPacket {
                    header: h,
                    data: Bytes::copy_from_slice(payload),
                };
                match vid_tx.try_send(pkt) {
                    Ok(()) => {}
                    Err(mpsc::error::TrySendError::Full(_)) => {
                        // decoder can't keep up: skip to the next keyframe
                        request_key(&mut need_key);
                    }
                    Err(mpsc::error::TrySendError::Closed(_)) => break,
                }
            }
        });

        // Audio receiver: datagrams, checked and handed on; never waits for the player (a full
        // queue drops the packet, the player conceals it).
        let (aud_tx, aud_rx) = mpsc::channel::<AudioPacket>(32);
        let a_conn = conn.clone();
        let audio = tokio::spawn(async move {
            while let Ok(d) = a_conn.read_datagram().await {
                let Ok((header, opus)) = dishus_proto::AudioHeader::decode(&d) else {
                    continue;
                };
                let p = AudioPacket {
                    header,
                    data: d.slice_ref(opus),
                };
                if let Err(mpsc::error::TrySendError::Closed(_)) = aud_tx.try_send(p) {
                    break;
                }
            }
        });

        let version = session_version(conn.alpn()).unwrap_or(1);
        // Files from the PC (session/3): each comes on a stream the PC opens, with its offer
        // first. One at a time is enough, the PC sends them one after another.
        let (inc_tx, inc_rx) = mpsc::channel::<FileDownload>(1);
        let f_conn = conn.clone();
        let files_in = tokio::spawn(async move {
            if version < 3 {
                return;
            }
            while let Ok((send, mut recv)) = f_conn.accept_bi().await {
                let offer: Result<Result<FileOffer, _>, _> = timeout(
                    Duration::from_secs(10),
                    read_frame(&mut recv, MAX_FILE_FRAME),
                )
                .await;
                let Ok(Ok(offer)) = offer else {
                    let _ = recv.stop(0u32.into());
                    continue;
                };
                let d = FileDownload {
                    name: offer.name,
                    size: offer.size,
                    send,
                    recv,
                    got: 0,
                    done: false,
                };
                if inc_tx.send(d).await.is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            audio_supported: version >= 2,
            files_supported: version >= 3,
            files,
            conn,
            tx,
            control_rx: tokio::sync::Mutex::new(ctl_rx),
            video_rx: tokio::sync::Mutex::new(vid_rx),
            audio_rx: tokio::sync::Mutex::new(aud_rx),
            incoming_rx: tokio::sync::Mutex::new(inc_rx),
            rtt_ms,
            closed,
            timed_out,
            tasks: vec![writer, reader, video, audio, watchdog, files_in],
        })
    }

    /// The PC speaks session/2 and can stream its audio.
    pub fn audio_supported(&self) -> bool {
        self.audio_supported
    }

    /// None until the PC said whether it takes files (and always None for a PC too old for
    /// them); else (enabled, largest file in bytes).
    pub fn files(&self) -> Option<(bool, u64)> {
        *self.files.lock().expect("files")
    }

    /// Offer a file to the PC. Ok once the PC accepted it: then [`FileUpload::write`] exactly
    /// `size` bytes and [`FileUpload::finish`]. A refusal is a [`FileRefusal`] error.
    pub async fn send_file(&self, name: &str, size: u64) -> Result<FileUpload> {
        if !self.files_supported {
            bail!("this PC's DiShus is too old for files");
        }
        let offer = FileOffer {
            name: name.to_owned(),
            size,
        };
        offer.validate().map_err(|e| anyhow::anyhow!(e))?;
        let (mut send, mut recv) = self.conn.open_bi().await?;
        // typing and pings go first; a file only uses what is left
        let _ = send.set_priority(-1);
        write_frame(&mut send, &offer, MAX_FILE_FRAME).await?;
        let answer: FileAnswer = timeout(
            Duration::from_secs(15),
            read_frame(&mut recv, MAX_FILE_FRAME),
        )
        .await
        .context("the PC did not answer")??;
        match answer {
            FileAnswer::Accept => Ok(FileUpload {
                send,
                recv,
                size,
                sent: 0,
                done: false,
            }),
            FileAnswer::Refuse(r) => Err(anyhow::Error::new(FileRefused(r))),
        }
    }

    /// Queue a message. Validated locally first so the PC never has to drop us for garbage.
    pub fn send(&self, msg: ClientMsg) -> Result<()> {
        msg.validate().map_err(|e| anyhow::anyhow!(e))?;
        if matches!(msg, ClientMsg::SetAudio { .. }) && !self.audio_supported {
            bail!("this PC's DiShus is too old for audio");
        }
        self.tx
            .try_send(msg)
            .map_err(|_| anyhow::anyhow!("session closed or congested"))
    }

    /// Test hook: queue a message WITHOUT local validation, to check that the PC rejects it on
    /// its own. Never used by the app.
    #[doc(hidden)]
    pub fn send_unchecked(&self, msg: ClientMsg) -> Result<()> {
        self.tx
            .try_send(msg)
            .map_err(|_| anyhow::anyhow!("session closed or congested"))
    }

    pub async fn next_control(&self) -> Option<ServerMsg> {
        self.control_rx.lock().await.recv().await
    }

    pub async fn next_video(&self) -> Option<VideoPacket> {
        self.video_rx.lock().await.recv().await
    }

    /// The next file the PC offers; None once the session is closed (or for a PC too old to
    /// send files).
    pub async fn next_incoming_file(&self) -> Option<FileDownload> {
        self.incoming_rx.lock().await.recv().await
    }

    /// Next Opus packet, in arrival order (datagrams can arrive out of order: check `seq`).
    pub async fn next_audio(&self) -> Option<AudioPacket> {
        self.audio_rx.lock().await.recv().await
    }

    /// Application-level round trip (includes PC processing), ms. 0 until the first Pong.
    pub fn rtt_ms(&self) -> u64 {
        self.rtt_ms.load(Ordering::Relaxed)
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst) || self.conn.close_reason().is_some()
    }

    /// True if the session was closed because the PC stopped answering.
    pub fn timed_out(&self) -> bool {
        self.timed_out.load(Ordering::SeqCst)
    }

    /// Set if the PC closed this connection with a refusal (e.g. lockdown right after connect).
    pub fn refusal(&self) -> Option<Refusal> {
        self.conn
            .close_reason()
            .as_ref()
            .and_then(Refusal::from_conn_error)
    }

    /// "direct" or "relay" plus QUIC path RTT.
    pub fn path(&self) -> String {
        let paths = self.conn.paths();
        match paths.iter().find(|p| p.is_selected()) {
            Some(p) if p.is_relay() => format!("relay · {} ms", p.rtt().as_millis()),
            Some(p) => format!("direct · {} ms", p.rtt().as_millis()),
            None => "connecting".into(),
        }
    }

    pub async fn close(&self) {
        let _ = self.tx.try_send(ClientMsg::Bye);
        let _ = timeout(Duration::from_millis(300), self.conn.closed()).await;
        self.conn.close(0u32.into(), b"");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_rules() {
        // Before the PC's first message it may still be opening screen capture.
        assert!(!pc_gone(WELCOME_TIMEOUT_MS - 1, None, false));
        assert!(!pc_gone(WELCOME_TIMEOUT_MS - 1, None, true));
        assert!(pc_gone(WELCOME_TIMEOUT_MS + 1, None, false));
        // Normal: give up only after PC_SILENT_MS of silence.
        assert!(!pc_gone(10_000 + PC_SILENT_MS, Some(10_000), false));
        assert!(pc_gone(10_001 + PC_SILENT_MS, Some(10_000), false));
        // Right after a network change, a short silence is enough: the old path is gone.
        assert!(!pc_gone(10_000 + NET_CHANGE_SILENT_MS, Some(10_000), true));
        assert!(pc_gone(10_001 + NET_CHANGE_SILENT_MS, Some(10_000), true));
        // ...but never shorter than a heartbeat round (a healthy session is never cut).
        const { assert!(NET_CHANGE_SILENT_MS > 2 * HEARTBEAT_INTERVAL_MS) };
    }

    #[test]
    fn video_stall_rules() {
        // no video yet (e.g. capture unavailable): never
        assert!(!video_stalled(60_000, None, 0));
        // flowing
        assert!(!video_stalled(10_000, Some(10_000 - VIDEO_STALL_MS), 0));
        // stuck: ask, then at most once per VIDEO_REREQUEST_MS
        assert!(video_stalled(10_000, Some(8_000), 0));
        assert!(!video_stalled(10_500, Some(8_000), 10_000));
        assert!(video_stalled(11_000, Some(8_000), 10_000));
    }
}
