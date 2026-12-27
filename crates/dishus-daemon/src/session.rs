//! One authenticated remote-control session (ALPN `dishus/session/1`, `/2` or `/3`).
//!
//! The gate has already verified the peer against the allowlist; we check again here (the
//! device could have been revoked between handshake and now) and on a timer while connected.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use iroh::endpoint::{Connection, SendStream};
use tokio::{sync::mpsc, time::timeout};

use dishus_proto::{
    ByeReason, CAPTURE_OPEN_TIMEOUT_MS, ClientMsg, FrameError, HEARTBEAT_INTERVAL_MS,
    MAX_CONTROL_FRAME, MonitorInfo, NoticeKind, PROTO_VERSION, SESSION_IDLE_TIMEOUT_MS, ServerMsg,
    StreamParams, VideoHeader,
    audio::{AUDIO_CHANNELS, AUDIO_SAMPLE_RATE, AudioHeader},
    read_frame, session_version,
    video::FLAG_KEYFRAME,
    write_frame,
};

use crate::{
    abr::{self, Abr, TickStats},
    audio::{self as audio_policy, AudioPolicy, Dropped, Pressure},
    backend::{CaptureSession, EncodedStream, StreamConfig, StreamControl, VideoFrame},
    pacing::{BaseRtt, ResLadder, hard_budget, soft_budget},
    state::AppState,
};

const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
const CAPTURE_OPEN_TIMEOUT: Duration = Duration::from_millis(CAPTURE_OPEN_TIMEOUT_MS);
const EXPIRY_CHECK: Duration = Duration::from_secs(15);
/// Release held input after this long without any message (heartbeats come every second).
const RELEASE_ON_SILENCE: Duration = Duration::from_millis(2 * HEARTBEAT_INTERVAL_MS + 500);
const SILENCE_CHECK: Duration = Duration::from_millis(250);
/// While waiting for an IDR, ask the encoder again this often: one request can get lost (e.g.
/// in the encoder reconfigure a bitrate change causes), and then the picture froze for good.
const KEY_REREQUEST: Duration = Duration::from_millis(250);

/// Gate for "the next frame sent must be an IDR". Drops other frames meanwhile and asks the
/// encoder for one, again every [`KEY_REREQUEST`] while none shows up, but only while the queue
/// has room: a keyframe that can't be sent is only dropped again (keyframe storm).
#[derive(Debug)]
struct KeyGate {
    waiting: bool,
    last_request: Option<Instant>,
}

impl KeyGate {
    /// A fresh stream starts with an IDR (the caller has just asked for one).
    fn new(now: Instant) -> Self {
        Self {
            waiting: true,
            last_request: Some(now),
        }
    }

    /// The reference chain broke: wait for an IDR (asked for by [`KeyGate::on_frame`]).
    fn need(&mut self) {
        self.waiting = true;
    }

    /// For each encoded frame: (may this frame be sent?, request a keyframe now?). `room`: the
    /// queue is under its soft budget.
    fn on_frame(&mut self, keyframe: bool, now: Instant, room: bool) -> (bool, bool) {
        if !self.waiting || keyframe {
            return (true, false);
        }
        let due = room
            && self
                .last_request
                .is_none_or(|t| now.duration_since(t) >= KEY_REREQUEST);
        if due {
            self.last_request = Some(now);
        }
        (false, due)
    }

    /// The keyframe went out.
    fn satisfied(&mut self) {
        self.waiting = false;
    }
}

/// A frame not delivered within this is reset (an outage, not congestion: the queue budgets
/// keep normal queueing far below it); the next frame sent is an IDR unless a later IDR is
/// already on its way.
const FRAME_DEADLINE: Duration = Duration::from_millis(2000);
/// Safety cap on frames queued at once, whatever their size.
const MAX_QUEUED_FRAMES: usize = 120;

/// How often to try again when the video can't start (screen off, PC locked).
const VIDEO_RETRY: Duration = Duration::from_secs(5);

enum VideoCmd {
    Keyframe,
    SetStream(StreamParams),
}

/// Ends the session cleanly whatever path we leave through: release held input (and undo lock
/// keys), unregister.
struct SessionGuard {
    state: Arc<AppState>,
    id: u64,
    name: String,
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        if self.state.end_session(self.id) {
            self.state
                .notifier
                .notify("DiShus: phone disconnected", &self.name);
        }
    }
}

fn selected_rtt(conn: &Connection) -> Duration {
    conn.paths()
        .iter()
        .find(|p| p.is_selected())
        .map(|p| p.rtt())
        .unwrap_or(Duration::from_millis(100))
}

/// Selected path: (RTT, QUIC packets sent, packets lost not counting MTU probes), as totals.
fn path_counters(conn: &Connection) -> Option<(Duration, u64, u64)> {
    conn.paths().iter().find(|p| p.is_selected()).map(|p| {
        let s = p.stats();
        let lost = s.lost_packets.saturating_sub(s.lost_plpmtud_probes);
        (p.rtt(), s.sent_packets, lost)
    })
}

fn path_kind(conn: &Connection) -> &'static str {
    match conn.paths().iter().find(|p| p.is_selected()) {
        Some(p) if p.is_relay() => "relay",
        Some(_) => "direct",
        None => "no path",
    }
}

fn path_summary(conn: &Connection) -> String {
    let paths = conn.paths();
    match paths.iter().find(|p| p.is_selected()) {
        Some(p) if p.is_relay() => format!("relay, rtt {} ms", p.rtt().as_millis()),
        Some(p) => format!("direct, rtt {} ms", p.rtt().as_millis()),
        None => "connecting".into(),
    }
}

pub async fn handle(state: Arc<AppState>, conn: Connection) -> Result<()> {
    let peer = conn.remote_id();
    if !state.is_session_allowed(&peer) {
        conn.close(state.refusal_code(&peer).into(), b"");
        bail!("peer no longer allowed");
    }
    let device = state.device(&peer).context("device vanished")?;
    // session/2 phones may ask for audio, session/3 phones may send files; to an older phone
    // nothing newer is ever sent.
    let version = session_version(conn.alpn()).unwrap_or(1);
    let v2 = version >= 2;
    let v3 = version >= 3;

    let (send, mut recv) = timeout(HELLO_TIMEOUT, conn.accept_bi())
        .await
        .context("no control stream")??;
    let hello: ClientMsg = timeout(HELLO_TIMEOUT, read_frame(&mut recv, MAX_CONTROL_FRAME))
        .await
        .context("no hello")??;
    let ClientMsg::Hello { stream: params, .. } = hello else {
        conn.close(1u32.into(), b"");
        bail!("first message was not Hello");
    };

    // Use the name stored at pairing time, not whatever this connection claims.
    let name = device.name.clone();
    let (sid, mut cancel) = state.register_session(peer, name.clone(), path_summary(&conn));
    // Again, now that `kill` and `revoke` can see this session: one that ran while we waited for
    // the Hello found nothing to cut.
    if !state.is_session_allowed(&peer) {
        state.end_session(sid);
        conn.close(state.refusal_code(&peer).into(), b"");
        bail!("peer no longer allowed");
    }
    let guard = SessionGuard {
        state: state.clone(),
        id: sid,
        name: name.clone(),
    };
    state.touch(&peer);
    state.notifier.notify(
        "DiShus: phone connected",
        &format!("{name} is controlling this PC"),
    );

    // Writer task: everything we send on the control stream goes through here.
    let (out_tx, out_rx) = mpsc::channel::<ServerMsg>(64);
    let writer = tokio::spawn(writer_task(send, out_rx));

    // Capture permission (portal session) for the lifetime of this connection.
    // Opening it can take a while (a dialog at the PC), and must not hold up being cut off.
    let opened = tokio::select! {
        r = timeout(CAPTURE_OPEN_TIMEOUT, state.capture.open()) => r,
        _ = cancel.changed() => {
            drop(guard);
            let reason = cancel.borrow().unwrap_or(ByeReason::Normal);
            goodbye(&conn, out_tx, writer, reason).await;
            return Ok(());
        }
        _ = conn.closed() => return Ok(()),
    };
    let capture = match opened {
        Ok(Ok(c)) => Some(c),
        Ok(Err(e)) => {
            tracing::warn!("capture unavailable: {e:#}");
            let _ = out_tx
                .send(ServerMsg::Notice {
                    kind: NoticeKind::CaptureUnavailable,
                    message: truncate(&format!("{e:#}")),
                })
                .await;
            None
        }
        Err(_) => {
            let _ = out_tx
                .send(ServerMsg::Notice {
                    kind: NoticeKind::CaptureUnavailable,
                    message:
                        "screen capture permission timed out (run `dishus setup-capture` at the PC)"
                            .into(),
                })
                .await;
            None
        }
    };
    let monitors: Vec<MonitorInfo> = capture.as_ref().map(|c| c.monitors()).unwrap_or_default();
    let expires_at = state.device(&peer).map(|d| d.expires_at).unwrap_or(0);
    out_tx
        .send(ServerMsg::Welcome {
            proto_version: PROTO_VERSION,
            pc_name: state.config.pc_name.clone(),
            monitors,
            expires_at,
        })
        .await
        .ok();
    let files = v3.then(|| {
        let f = &state.config.files;
        let _ = out_tx.try_send(ServerMsg::FilesInfo {
            enabled: f.enabled,
            max_bytes: f.max_bytes(),
        });
        let (to_phone, to_phone_rx) = mpsc::channel(crate::files_out::OUTBOX);
        state.set_session_files_out(sid, to_phone);
        (
            tokio::spawn(crate::files::serve(
                conn.clone(),
                state.clone(),
                name.clone(),
            )),
            tokio::spawn(crate::files_out::serve(
                conn.clone(),
                to_phone_rx,
                name.clone(),
            )),
        )
    });

    let (vid_tx, vid_rx) = mpsc::channel::<VideoCmd>(16);
    // The video controller's view of the link, for the audio sender.
    let pressure = Arc::new(AtomicU8::new(Pressure::Clean as u8));
    let video = capture.map(|cap| {
        tokio::spawn(video_task(
            state.clone(),
            conn.clone(),
            cap,
            params,
            vid_rx,
            out_tx.clone(),
            pressure.clone(),
        ))
    });
    let mut audio = AudioSlot {
        conn: conn.clone(),
        state: state.clone(),
        pressure,
        out: out_tx.clone(),
        task: None,
    };

    // Reader task: a frame half-read when some other select! branch fires would be lost (and
    // the stream misparsed), so reading never happens inside the select below.
    let (msg_tx, mut msg_rx) = mpsc::channel::<Result<ClientMsg, FrameError>>(64);
    let reader = tokio::spawn(async move {
        loop {
            let r = read_frame::<_, ClientMsg>(&mut recv, MAX_CONTROL_FRAME).await;
            let last = r.is_err();
            if msg_tx.send(r).await.is_err() || last {
                break;
            }
        }
    });

    let idle = Duration::from_millis(SESSION_IDLE_TIMEOUT_MS);
    let mut last_rx = tokio::time::Instant::now();
    let mut held_released = true;
    let mut silence = tokio::time::interval(SILENCE_CHECK);
    silence.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut expiry = tokio::time::interval(EXPIRY_CHECK);
    expiry.tick().await;
    let reason = loop {
        tokio::select! {
            // Being cut off goes before anything the phone still has queued.
            biased;
            _ = cancel.changed() => {
                break cancel.borrow().unwrap_or(ByeReason::Normal);
            }
            _ = conn.closed() => break ByeReason::Normal,
            _ = expiry.tick() => {
                if !state.is_session_allowed(&peer) {
                    break ByeReason::Revoked;
                }
                state.set_session_path(sid, path_summary(&conn));
            }
            r = msg_rx.recv() => {
                let msg = match r {
                    None | Some(Err(FrameError::Closed)) => break ByeReason::Normal,
                    Some(Err(e)) => {
                        tracing::warn!("{name}: protocol error: {e}");
                        break ByeReason::ProtocolError;
                    }
                    Some(Ok(m)) => m,
                };
                last_rx = tokio::time::Instant::now();
                held_released = false;
                // A full queue (a phone that stopped reading, a stuck capture) can hold this up
                // for good, so ending the session must not depend on it finishing.
                let handled = tokio::select! {
                    r = handle_msg(&state, (sid, &peer), v2, msg, &out_tx, &vid_tx, &mut audio) => r,
                    _ = cancel.changed() => break cancel.borrow().unwrap_or(ByeReason::Normal),
                    _ = conn.closed() => break ByeReason::Normal,
                    _ = tokio::time::sleep(idle) => break ByeReason::Timeout,
                };
                match handled {
                    Ok(true) => {}
                    Ok(false) => break ByeReason::Normal,
                    Err(e) => {
                        tracing::warn!("{name}: {e:#}");
                        break ByeReason::ProtocolError;
                    }
                }
            }
            _ = tokio::time::sleep_until(last_rx + idle) => break ByeReason::Timeout,
            _ = silence.tick() => {
                // Nothing (not even a heartbeat) for a while: the network is probably switching
                // or gone. Let go of held keys/buttons now, so nothing auto-repeats until the
                // session times out; a late "up" from the phone is ignored by TrackedInput.
                if !held_released && last_rx.elapsed() >= RELEASE_ON_SILENCE {
                    held_released = true;
                    let held = state.input.lock().expect("input lock").held();
                    if held != (0, 0) {
                        tracing::info!("{name}: phone silent; released held input {held:?}");
                        state.release_input();
                    }
                }
            }
        }
    };
    reader.abort();
    tracing::info!("{name}: session ended ({reason:?})");
    // Release input (and undo lock keys) *before* anything that can block.
    drop(guard);
    if let Some(v) = video {
        v.abort();
    }
    // A file still coming in is dropped, which deletes its .part.
    if let Some((incoming, outgoing)) = files {
        incoming.abort();
        outgoing.abort();
    }
    drop(audio);
    goodbye(&conn, out_tx, writer, reason).await;
    Ok(())
}

/// Tell the phone why, briefly, then close the connection whether it listened or not.
async fn goodbye(
    conn: &Connection,
    out: mpsc::Sender<ServerMsg>,
    writer: tokio::task::JoinHandle<()>,
    reason: ByeReason,
) {
    let _ = timeout(Duration::from_millis(1500), async {
        let _ = out.send(ServerMsg::Bye { reason }).await;
        drop(out);
        let _ = writer.await;
    })
    .await;
    conn.close(0u32.into(), b"bye");
}

fn truncate(s: &str) -> String {
    let mut out: String = s.chars().filter(|c| !c.is_control()).take(200).collect();
    if out.is_empty() {
        out.push('?');
    }
    out
}

/// Returns Ok(false) when the client said goodbye.
async fn handle_msg(
    state: &AppState,
    (sid, peer): (u64, &iroh::EndpointId),
    v2: bool,
    msg: ClientMsg,
    out: &mpsc::Sender<ServerMsg>,
    vid: &mpsc::Sender<VideoCmd>,
    audio: &mut AudioSlot,
) -> Result<bool> {
    let input_res = state.input_of(sid, |input| match &msg {
        ClientMsg::Key { code, down } => input.key(*code, *down),
        ClientMsg::MouseMove { dx, dy } => input.motion((*dx).into(), (*dy).into()),
        ClientMsg::MouseButton { button, down } => input.button(*button, *down),
        ClientMsg::Scroll { dx, dy } => input.scroll((*dx).into(), (*dy).into()),
        ClientMsg::ReleaseAll => {
            input.release_all();
            Ok(())
        }
        _ => Ok(()),
    });
    if let Some(Err(e)) = input_res {
        tracing::error!("input injection failed: {e}");
    }
    match msg {
        ClientMsg::Hello { .. } => bail!("duplicate Hello"),
        ClientMsg::Ping { t } => {
            let _ = out.try_send(ServerMsg::Pong { t });
        }
        ClientMsg::RequestKeyframe => {
            let _ = vid.try_send(VideoCmd::Keyframe);
        }
        ClientMsg::SetStream(p) => {
            let _ = vid.send(VideoCmd::SetStream(p)).await;
        }
        ClientMsg::RenewPairing { days } => match state.renew_from_session(peer, days) {
            Ok(expires_at) => {
                tracing::info!("pairing renewed from session for {days} days");
                let _ = out.send(ServerMsg::Renewed { expires_at }).await;
            }
            Err(e) => {
                let _ = out
                    .send(ServerMsg::Notice {
                        kind: NoticeKind::Refused,
                        message: truncate(&format!("{e:#}")),
                    })
                    .await;
            }
        },
        ClientMsg::Bye => return Ok(false),
        ClientMsg::SetAudio { .. } if !v2 => bail!("SetAudio on a session/1 connection"),
        ClientMsg::SetAudio { on } => audio.set(on),
        ClientMsg::Key { .. }
        | ClientMsg::MouseMove { .. }
        | ClientMsg::MouseButton { .. }
        | ClientMsg::Scroll { .. }
        | ClientMsg::ReleaseAll => {}
    }
    Ok(true)
}

async fn writer_task(mut send: SendStream, mut rx: mpsc::Receiver<ServerMsg>) {
    while let Some(m) = rx.recv().await {
        let bye = matches!(m, ServerMsg::Bye { .. });
        if let Err(e) = write_frame(&mut send, &m, MAX_CONTROL_FRAME).await {
            tracing::debug!("control write: {e}");
            return;
        }
        if bye {
            let _ = send.finish();
            // Wait until the peer has the Bye before the connection is closed (closing discards
            // unacknowledged stream data).
            let _ = timeout(Duration::from_secs(1), send.stopped()).await;
            return;
        }
    }
}

/// Sends encoded frames, one QUIC uni-stream each, dropping frames when the link can't keep up.
struct FrameSender {
    conn: Connection,
    seq: u64,
    monitor: u8,
    inflight: Arc<AtomicUsize>,
    /// Bytes sent and not yet acknowledged by the phone.
    queued: Arc<AtomicU64>,
    /// Bytes acknowledged since the last tick.
    delivered: Arc<AtomicU64>,
    /// Set by a stalled frame task; makes the next pushed frame wait for an IDR.
    need_key: Arc<AtomicBool>,
    /// Sequence number of the last keyframe sent: a frame lost before it needs no new one.
    last_key_seq: Arc<AtomicU64>,
    stalled: Arc<AtomicU32>,
    key: KeyGate,
    /// Size of the last keyframe (the budgets keep room for one).
    last_key_bytes: u64,
    /// The controller's target, for the budgets (updated every tick).
    kbps: u32,
    base_rtt: BaseRtt,
    stats: TickStats,
}

impl FrameSender {
    fn new(conn: Connection, monitor: u8, kbps: u32) -> Self {
        Self {
            conn,
            seq: 0,
            monitor,
            inflight: Arc::new(AtomicUsize::new(0)),
            queued: Arc::new(AtomicU64::new(0)),
            delivered: Arc::new(AtomicU64::new(0)),
            need_key: Arc::new(AtomicBool::new(false)),
            last_key_seq: Arc::new(AtomicU64::new(0)),
            stalled: Arc::new(AtomicU32::new(0)),
            key: KeyGate::new(Instant::now()),
            last_key_bytes: 0,
            kbps,
            base_rtt: BaseRtt::default(),
            stats: TickStats::default(),
        }
    }

    fn soft(&self) -> u64 {
        soft_budget(self.kbps, self.base_rtt.get(), self.last_key_bytes)
    }

    fn take_stats(&mut self) -> TickStats {
        let mut s = std::mem::take(&mut self.stats);
        s.stalled = self.stalled.swap(0, Ordering::Relaxed);
        s.delivered_bytes = self.delivered.swap(0, Ordering::Relaxed);
        let q = self.queued.load(Ordering::Relaxed);
        s.queue_peak = s.queue_peak.max(q);
        s.queue_soft = self.soft();
        s.over_budget |= q > s.queue_soft;
        s
    }

    fn push(&mut self, f: VideoFrame, ctl: &dyn StreamControl) {
        let now = Instant::now();
        if self.need_key.swap(false, Ordering::AcqRel) {
            self.key.need();
        }
        let queued = self.queued.load(Ordering::Acquire);
        self.stats.queue_peak = self.stats.queue_peak.max(queued);
        let soft = self.soft();
        if queued > soft {
            self.stats.over_budget = true;
        }
        let (send, ask) = self.key.on_frame(f.keyframe, now, queued <= soft);
        if ask {
            self.stats.key_requests += 1;
            ctl.force_keyframe();
        }
        if !send {
            self.stats.skipped += 1;
            return;
        }
        let len = f.data.len() as u64;
        // A keyframe always fits an empty queue, whatever its size.
        let too_much = queued > 0 && queued + len > hard_budget(self.kbps, self.last_key_bytes);
        if too_much || self.inflight.load(Ordering::Acquire) >= MAX_QUEUED_FRAMES {
            self.stats.dropped += 1;
            self.key.need();
            return;
        }
        self.key.satisfied();
        if let Some(age) = frame_age_us(f.pts_us) {
            self.stats.age_sum_us += age;
            self.stats.age_max_us = self.stats.age_max_us.max(age);
        }
        self.stats.sent += 1;
        self.stats.bytes += len;
        self.stats.keys_sent += u32::from(f.keyframe);
        self.seq += 1;
        let seq = self.seq;
        if f.keyframe {
            self.last_key_bytes = len;
            self.last_key_seq.store(seq, Ordering::Release);
        }
        let header = VideoHeader {
            seq,
            pts_us: f.pts_us,
            flags: if f.keyframe { FLAG_KEYFRAME } else { 0 },
            monitor: self.monitor,
        };
        self.inflight.fetch_add(1, Ordering::AcqRel);
        self.queued.fetch_add(len, Ordering::AcqRel);
        let conn = self.conn.clone();
        let inflight = self.inflight.clone();
        let queued = self.queued.clone();
        let delivered = self.delivered.clone();
        let need_key = self.need_key.clone();
        let last_key_seq = self.last_key_seq.clone();
        let stalled = self.stalled.clone();
        // Newer frames first when the link is congested? No: P-frames depend on their
        // predecessors, so older frames keep priority (higher number = higher priority).
        let prio = -((seq % (i32::MAX as u64)) as i32);
        tokio::spawn(async move {
            // The chain breaks here unless an IDR sent after this frame repairs it.
            let broken = || {
                if last_key_seq.load(Ordering::Acquire) <= seq {
                    need_key.store(true, Ordering::Release);
                }
            };
            let res: Result<()> = async {
                let mut s = conn.open_uni().await?;
                let _ = s.set_priority(prio);
                let sent = timeout(FRAME_DEADLINE, async {
                    s.write_all(&header.encode()).await?;
                    s.write_chunk(f.data).await?;
                    s.finish()?;
                    let _ = s.stopped().await;
                    anyhow::Ok(())
                })
                .await;
                match sent {
                    Ok(r) => {
                        if r.is_ok() {
                            delivered.fetch_add(len, Ordering::Relaxed);
                        }
                        r
                    }
                    Err(_) => {
                        let _ = s.reset(1u32.into());
                        stalled.fetch_add(1, Ordering::Relaxed);
                        broken();
                        Ok(())
                    }
                }
            }
            .await;
            if let Err(e) = res {
                tracing::trace!("frame send: {e:#}");
                broken();
            }
            inflight.fetch_sub(1, Ordering::AcqRel);
            queued.fetch_sub(len, Ordering::AcqRel);
        });
    }
}

/// PC audio for one session: off until the phone asks, stopped (worker killed) when it says
/// off or the session ends.
struct AudioSlot {
    conn: Connection,
    state: Arc<AppState>,
    pressure: Arc<AtomicU8>,
    out: mpsc::Sender<ServerMsg>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl AudioSlot {
    fn set(&mut self, on: bool) {
        if !on {
            if let Some(t) = self.task.take() {
                t.abort();
                tracing::info!("audio off");
            }
        } else if self.task.as_ref().is_none_or(|t| t.is_finished()) {
            self.task = Some(tokio::spawn(audio_task(
                self.conn.clone(),
                self.state.clone(),
                self.pressure.clone(),
                self.out.clone(),
            )));
        }
    }
}

impl Drop for AudioSlot {
    fn drop(&mut self) {
        if let Some(t) = self.task.take() {
            t.abort();
        }
    }
}

async fn audio_unavailable(out: &mpsc::Sender<ServerMsg>, why: String) {
    let _ = out
        .send(ServerMsg::Notice {
            kind: NoticeKind::AudioUnavailable,
            message: truncate(&why),
        })
        .await;
}

/// Capture, then one datagram per Opus packet, under the rules in [`crate::audio`].
async fn audio_task(
    conn: Connection,
    state: Arc<AppState>,
    pressure: Arc<AtomicU8>,
    out: mpsc::Sender<ServerMsg>,
) {
    if conn.max_datagram_size().is_none() {
        return audio_unavailable(&out, "the phone does not accept audio datagrams".into()).await;
    }
    let mut stream = match state.capture.open_audio().await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("audio unavailable: {e:#}");
            return audio_unavailable(&out, format!("{e:#}")).await;
        }
    };
    tracing::info!("audio on (opus, {} kbps)", audio_policy::HIGH_KBPS);
    let _ = out
        .send(ServerMsg::AudioStarted {
            sample_rate: AUDIO_SAMPLE_RATE,
            channels: AUDIO_CHANNELS,
        })
        .await;
    let mut policy = AudioPolicy::default();
    let mut watch = audio_policy::RateWatch::default();
    // This second: packets from the capture, and jumps in their timestamps (> 30 ms: the
    // capture skipped audio) to tell a slow source from one that drops.
    let (mut got, mut pts_jumps, mut last_pts) = (0u32, 0u32, None::<u64>);
    let mut second = tokio::time::interval(Duration::from_secs(1));
    second.tick().await;
    let mut seq = 0u32;
    // Over ~10 s: sent, dropped under congestion, dropped for queueing, too big for a datagram.
    let (mut sent, mut congested, mut queued_out, mut too_big) = (0u32, 0u32, 0u32, 0u32);
    let mut ticks = 0u32;
    let mut tick = tokio::time::interval(Duration::from_millis(abr::TICK_MS));
    loop {
        tokio::select! {
            p = stream.packets.recv() => {
                let Some(p) = p else {
                    return audio_unavailable(&out, "audio capture stopped".into()).await;
                };
                got += 1;
                if last_pts.is_some_and(|l| p.pts_us.saturating_sub(l) > 30_000) {
                    pts_jumps += 1;
                }
                last_pts = Some(p.pts_us);
                seq = seq.wrapping_add(1);
                let queued = audio_policy::DATAGRAM_SEND_BUFFER
                    .saturating_sub(conn.datagram_send_buffer_space());
                match audio_policy::admit(Pressure::load(&pressure), queued) {
                    Err(Dropped::Congestion) => congested += 1,
                    Err(Dropped::Queue) => queued_out += 1,
                    Ok(()) => {
                        let mut buf = Vec::with_capacity(16 + p.data.len());
                        buf.extend_from_slice(&AudioHeader { seq, pts_us: p.pts_us }.encode());
                        buf.extend_from_slice(&p.data);
                        if buf.len() > conn.max_datagram_size().unwrap_or(0) {
                            too_big += 1;
                        } else {
                            match conn.send_datagram(buf.into()) {
                                Ok(()) => sent += 1,
                                Err(iroh::endpoint::SendDatagramError::ConnectionLost(_)) => return,
                                Err(e) => {
                                    tracing::warn!("audio datagram: {e}");
                                    return audio_unavailable(&out, format!("audio: {e}")).await;
                                }
                            }
                        }
                    }
                }
            }
            _ = second.tick() => {
                if watch.second(got) {
                    tracing::warn!(
                        "audio: the capture gave only {got} packets in the last second for {} s \
                         ({pts_jumps} timestamp jumps), restarting it",
                        audio_policy::SLOW_SECS
                    );
                    drop(stream);
                    stream = match state.capture.open_audio().await {
                        Ok(s) => s,
                        Err(e) => {
                            tracing::warn!("audio unavailable after restart: {e:#}");
                            return audio_unavailable(&out, format!("{e:#}")).await;
                        }
                    };
                    stream.control.set_bitrate(policy.kbps);
                    last_pts = None;
                }
                (got, pts_jumps) = (0, 0);
            }
            _ = tick.tick() => {
                if let Some(k) = policy.tick(Pressure::load(&pressure)) {
                    tracing::debug!("audio bitrate -> {k} kbps");
                    stream.control.set_bitrate(k);
                }
                ticks += 1;
                if ticks * abr::TICK_MS as u32 >= 10_000 {
                    let msg = format!(
                        "audio: {sent} packets sent, dropped {congested} (congestion) \
                         {queued_out} (queue) {too_big} (too big), {} kbps",
                        policy.kbps
                    );
                    if congested + queued_out + too_big > 0 {
                        tracing::info!("{msg}");
                    } else {
                        tracing::debug!("{msg}");
                    }
                    (sent, congested, queued_out, too_big, ticks) = (0, 0, 0, 0, 0);
                }
            }
        }
    }
}

/// Back to relative motion when the stream ends, however it ends.
struct PointerGuard(Arc<AppState>);

impl Drop for PointerGuard {
    fn drop(&mut self) {
        if let Ok(mut i) = self.0.input.lock() {
            i.set_pointer(None, false);
        }
    }
}

async fn video_task(
    state: Arc<AppState>,
    conn: Connection,
    mut capture: Box<dyn CaptureSession>,
    mut params: StreamParams,
    mut cmds: mpsc::Receiver<VideoCmd>,
    out: mpsc::Sender<ServerMsg>,
    pressure: Arc<AtomicU8>,
) {
    // The resolution ladder and the controller survive a restart the ladder itself asks for;
    // the phone asking for another stream starts both fresh.
    let mut ladder: Option<ResLadder> = None;
    let mut carry: Option<(Abr, FrameSender)> = None;
    let ceiling_kbps = state.config.video.max_bitrate_kbps;
    let _pointer = PointerGuard(state.clone());
    let mut pointer_on: Option<u8> = None;
    let mut told_missing = false;
    let mut told_down = false;
    'restart: loop {
        let monitors = capture.monitors();
        if monitors.is_empty() {
            return;
        }
        if usize::from(params.monitor) >= monitors.len() {
            params.monitor = 0;
        }
        let (mut abr, kept) = match carry.take() {
            Some((a, s)) => (a, Some(s)),
            None => (
                Abr::new(abr::bounds(params.quality, ceiling_kbps), params.fps),
                None,
            ),
        };
        let max_height = match ladder.as_ref().and_then(ResLadder::cap) {
            Some(cap) if params.max_height == 0 || cap < params.max_height => cap,
            _ => params.max_height,
        };
        let cfg = StreamConfig {
            monitor: params.monitor,
            fps: abr.fps,
            bitrate_kbps: abr.bitrate,
            max_height,
        };
        let mut stream: EncodedStream = match capture.start_stream(cfg).await {
            Ok(s) => s,
            Err(e) => {
                if !told_down {
                    told_down = true;
                    tracing::error!("starting video stream: {e:#}");
                    let _ = out
                        .send(ServerMsg::Notice {
                            kind: NoticeKind::CaptureUnavailable,
                            message: truncate(&format!("{e:#}")),
                        })
                        .await;
                }
                // The screen may only be off or locked: try again soon, or at once if the phone
                // asks for something else.
                let retry = tokio::time::Instant::now() + VIDEO_RETRY;
                loop {
                    match tokio::time::timeout_at(retry, cmds.recv()).await {
                        Err(_) => continue 'restart,
                        Ok(None) => return,
                        Ok(Some(VideoCmd::SetStream(p))) => {
                            params = p;
                            ladder = None;
                            told_down = false;
                            continue 'restart;
                        }
                        Ok(Some(VideoCmd::Keyframe)) => {}
                    }
                }
            }
        };
        told_down = false;
        let geometry = capture.geometry();
        let pointer = geometry.pointer(monitors.len(), usize::from(params.monitor));
        if pointer.is_some() && pointer_on != Some(params.monitor) {
            tracing::info!("input: pointer kept on monitor {}", params.monitor);
        }
        // Jump to the monitor only when it changes, not when the stream restarts for size.
        let warp = pointer.is_some() && pointer_on != Some(params.monitor);
        pointer_on = pointer.is_some().then_some(params.monitor);
        state
            .input
            .lock()
            .expect("input lock")
            .set_pointer(pointer, warp);
        if let Some((shared, connected)) = geometry.missing(monitors.len())
            && !told_missing
        {
            told_missing = true;
            let _ = out
                .send(ServerMsg::Notice {
                    kind: NoticeKind::Info,
                    message: format!(
                        "This PC shares {shared} of its {connected} monitors. To share all of \
                         them, run `dishus setup-capture` at the PC and pick each monitor."
                    ),
                })
                .await;
        }
        tracing::info!(
            "streaming monitor {} at {}x{} via {} ({} kbps, {} fps)",
            params.monitor,
            stream.width,
            stream.height,
            stream.encoder,
            abr.bitrate,
            abr.fps
        );
        let _ = out
            .send(ServerMsg::StreamInfo {
                monitor: params.monitor,
                width: stream.width,
                height: stream.height,
                fps: abr.fps,
                bitrate_kbps: abr.bitrate,
                encoder: stream.encoder.clone(),
            })
            .await;
        let lad = ladder.get_or_insert_with(|| ResLadder::new(stream.height));
        // A size change keeps the sender: its queue still holds the old size's frames, and
        // the base RTT measured now would include that queue.
        let mut sender = match kept {
            Some(mut s) => {
                s.key = KeyGate::new(Instant::now());
                s
            }
            None => FrameSender::new(conn.clone(), params.monitor, abr.bitrate),
        };
        let mut tick = tokio::time::interval(Duration::from_millis(abr::TICK_MS));
        // Video health over ~5 s: INFO when frames were dropped or stalled, else DEBUG.
        let mut window = TickStats::default();
        let mut window_ticks = 0u32;
        // Per-second stats at DEBUG (DISHUS_LOG=dishus_daemon::session=debug): the controller's
        // target next to what the encoder really produced tells rate control from content.
        let mut second = TickStats::default();
        let mut second_ticks = 0u32;
        // Packet totals at the last tick (per path: a path change restarts them, hence saturating).
        let mut counted = (0u64, 0u64);
        stream.control.force_keyframe();
        loop {
            tokio::select! {
                f = stream.frames.recv() => match f {
                    Some(f) => sender.push(f, stream.control.as_ref()),
                    None => {
                        tracing::error!("video pipeline ended");
                        let _ = out.send(ServerMsg::Notice {
                            kind: NoticeKind::CaptureUnavailable,
                            message: "video pipeline stopped".into(),
                        }).await;
                        // try a restart after a pause (e.g. monitor unplugged / mode change)
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        continue 'restart;
                    }
                },
                c = cmds.recv() => match c {
                    None => return,
                    Some(VideoCmd::Keyframe) => stream.control.force_keyframe(),
                    Some(VideoCmd::SetStream(p)) => {
                        let restart = p.monitor != params.monitor || p.max_height != params.max_height;
                        let retune = p.quality != params.quality || p.fps != params.fps;
                        params = p;
                        if restart {
                            ladder = None;
                            continue 'restart;
                        }
                        if retune {
                            abr = Abr::new(abr::bounds(params.quality, ceiling_kbps), params.fps);
                            stream.control.set_bitrate(abr.bitrate);
                            stream.control.set_fps(abr.fps);
                        }
                    }
                },
                _ = tick.tick() => {
                    let now = Instant::now();
                    sender.kbps = abr.bitrate;
                    let mut st = sender.take_stats();
                    if let Some((rtt, sent, lost)) = path_counters(&conn) {
                        sender.base_rtt.push(now, rtt);
                        st.rtt_ms = u32::try_from(rtt.as_millis()).unwrap_or(u32::MAX);
                        st.sent_packets = sent.saturating_sub(counted.0);
                        st.lost_packets = lost.saturating_sub(counted.1);
                        counted = (sent, lost);
                    }
                    window.sent += st.sent;
                    window.keys_sent += st.keys_sent;
                    window.dropped += st.dropped;
                    window.stalled += st.stalled;
                    window.skipped += st.skipped;
                    window.queue_peak = window.queue_peak.max(st.queue_peak);
                    window.key_requests += st.key_requests;
                    window_ticks += 1;
                    second.sent += st.sent;
                    second.bytes += st.bytes;
                    second.keys_sent += st.keys_sent;
                    second.dropped += st.dropped;
                    second.stalled += st.stalled;
                    second.skipped += st.skipped;
                    second.queue_peak = second.queue_peak.max(st.queue_peak);
                    second.delivered_bytes += st.delivered_bytes;
                    second.sent_packets += st.sent_packets;
                    second.lost_packets += st.lost_packets;
                    second.age_sum_us += st.age_sum_us;
                    second.age_max_us = second.age_max_us.max(st.age_max_us);
                    second_ticks += 1;
                    if second_ticks * abr::TICK_MS as u32 >= 1000 {
                        let s = std::mem::take(&mut second);
                        tracing::debug!(
                            "video 1s: target {} kbps {} fps {}p, sent {} kbps {} frames ({} key), \
                             delivered {} kbps, {} dropped, {} skipped, {} stalled, \
                             queue {}/{} KB, rtt {} ms (base {}), {}, \
                             lost {}/{} packets, capture to send avg {} max {} ms",
                            abr.bitrate,
                            abr.fps,
                            lad.height(),
                            s.bytes * 8 / (u64::from(second_ticks) * abr::TICK_MS), // bits per ms = kbit/s
                            s.sent,
                            s.keys_sent,
                            s.delivered_bytes * 8 / (u64::from(second_ticks) * abr::TICK_MS),
                            s.dropped,
                            s.skipped,
                            s.stalled,
                            s.queue_peak / 1000,
                            st.queue_soft / 1000,
                            selected_rtt(&conn).as_millis(),
                            sender.base_rtt.get().as_millis(),
                            path_kind(&conn),
                            s.lost_packets,
                            s.sent_packets,
                            s.age_sum_us / u64::from(s.sent.max(1)) / 1000,
                            s.age_max_us / 1000
                        );
                        second_ticks = 0;
                    }
                    if window_ticks * abr::TICK_MS as u32 >= 5000 {
                        let w = std::mem::take(&mut window);
                        window_ticks = 0;
                        let msg = format!(
                            "video: {} frames sent ({} key), {} dropped, {} skipped, {} stalled, \
                             {} key requests, peak queue {} KB, {} kbps, {} fps, {}p, {}",
                            w.sent,
                            w.keys_sent,
                            w.dropped,
                            w.skipped,
                            w.stalled,
                            w.key_requests,
                            w.queue_peak / 1000,
                            abr.bitrate,
                            abr.fps,
                            lad.height(),
                            path_kind(&conn)
                        );
                        if w.dropped > 0 || w.stalled > 0 {
                            tracing::info!("{msg}");
                        } else {
                            tracing::debug!("{msg}");
                        }
                    }
                    let ch = abr.tick(st);
                    abr.pressure().store(&pressure);
                    if let Some(b) = ch.bitrate {
                        stream.control.set_bitrate(b);
                    }
                    if let Some(fps) = ch.fps {
                        tracing::debug!("adaptive fps -> {fps}");
                        stream.control.set_fps(fps);
                    }
                    if let Some(h) = lad.tick(now, abr.bitrate, abr.congested(), abr.fps_lowered()) {
                        tracing::info!(
                            "picture size -> {h}p ({} kbps, {} fps, {})",
                            abr.bitrate,
                            abr.fps,
                            path_kind(&conn)
                        );
                        carry = Some((abr, sender));
                        continue 'restart;
                    }
                }
            }
        }
    }
}

/// How long ago a frame with this `pts_us` was captured (both CLOCK_MONOTONIC on Linux).
#[cfg(not(windows))]
fn frame_age_us(pts_us: u64) -> Option<u64> {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    let now = u64::try_from(t.tv_sec).ok()? * 1_000_000 + u64::try_from(t.tv_nsec).ok()? / 1000;
    now.checked_sub(pts_us)
}

/// Windows frame times use another clock: no age.
#[cfg(windows)]
fn frame_age_us(_: u64) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_gate_rerequests_until_a_keyframe_arrives() {
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let mut g = KeyGate::new(t0);
        // fresh stream: drops non-key frames, re-asks every KEY_REREQUEST
        assert_eq!(g.on_frame(false, at(10), true), (false, false));
        assert_eq!(
            g.on_frame(false, at(260), true),
            (false, true),
            "first request was lost"
        );
        assert_eq!(g.on_frame(false, at(300), true), (false, false));
        assert_eq!(g.on_frame(false, at(520), true), (false, true), "and again");
        // the keyframe arrives and is sent
        assert_eq!(g.on_frame(true, at(530), true), (true, false));
        g.satisfied();
        assert_eq!(g.on_frame(false, at(560), true), (true, false));
        // a frame was lost: wait for a key, but don't ask while the queue is full (the
        // keyframe would only be dropped too)
        g.need();
        assert_eq!(g.on_frame(false, at(900), false), (false, false));
        assert_eq!(g.on_frame(false, at(1000), false), (false, false));
        assert_eq!(
            g.on_frame(false, at(1010), true),
            (false, true),
            "room: ask now"
        );
        assert_eq!(g.on_frame(false, at(1050), true), (false, false));
    }
}
