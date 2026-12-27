//! UniFFI surface for the Android app. Deliberately coarse: Kotlin never sees keys, tokens or
//! raw protocol types — only records, an opaque [`Core`] and opaque [`RemoteSession`]s.
//!
//! Storage split: Rust seals/opens the vault (Argon2id + XChaCha20-Poly1305) and hands Kotlin an
//! opaque blob, which Kotlin wraps again with an Android Keystore key before writing it to disk.

use std::sync::{Arc, Mutex};

use tokio::runtime::Runtime;
use zeroize::Zeroize;

use dishus_proto::{
    ClientMsg, MouseButton, PairingInfo, Quality, ServerMsg, StreamParams, files::FileRefusal,
};

use crate::{
    client::{Client, FileRefused, FileUpload, NetConfig, Session},
    vault::{self, KdfParams, PairedPc, VaultData},
};

/// `flat_error`: Kotlin sees each variant with `message` = the Display text below. (Non-flat
/// errors render as `msg=…`, and unit variants with an empty message, which the app showed raw.)
#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum DishusError {
    #[error("locked")]
    Locked,
    #[error("wrong password or corrupted store")]
    WrongPassword,
    #[error("{msg}")]
    InvalidInput { msg: String },
    #[error("{msg}")]
    Network { msg: String },
    #[error("{msg}")]
    Rejected { msg: String },
    #[error("{msg}")]
    Internal { msg: String },
}

impl From<vault::VaultError> for DishusError {
    fn from(e: vault::VaultError) -> Self {
        match e {
            vault::VaultError::Decrypt => DishusError::WrongPassword,
            vault::VaultError::WeakPassword => DishusError::InvalidInput { msg: e.to_string() },
            other => DishusError::Internal {
                msg: other.to_string(),
            },
        }
    }
}

/// `ControlEvent::Closed` reason / `Rejected` message for a refusal; the app matches on these.
fn refusal_reason(r: crate::Refusal) -> &'static str {
    match r {
        crate::Refusal::Lockdown => "Lockdown",
        crate::Refusal::Expired => "Expired",
        crate::Refusal::SshOff => "SshOff",
        crate::Refusal::SshNoServer => "SshNoServer",
    }
}

fn net_err(e: anyhow::Error) -> DishusError {
    if let Some(r) = crate::Refusal::find(&e) {
        return DishusError::Rejected {
            msg: refusal_reason(r).into(),
        };
    }
    DishusError::Network {
        msg: format!("{e:#}"),
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct PcInfo {
    /// Hex EndpointId of the PC.
    pub id: String,
    pub name: String,
    /// Unix seconds.
    pub expires_at: u64,
}

impl From<&PairedPc> for PcInfo {
    fn from(p: &PairedPc) -> Self {
        PcInfo {
            id: data_encoding_hex(&p.endpoint_id),
            name: p.name.clone(),
            expires_at: p.expires_at,
        }
    }
}

fn data_encoding_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Monitor {
    pub index: u8,
    pub name: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, uniffi::Enum)]
pub enum StreamQuality {
    Auto,
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct StreamSettings {
    pub monitor: u8,
    /// 0 = adaptive (30 → 60)
    pub fps: u8,
    pub quality: StreamQuality,
    /// 0 = native
    pub max_height: u16,
}

impl From<&StreamSettings> for StreamParams {
    fn from(s: &StreamSettings) -> Self {
        StreamParams {
            monitor: s.monitor,
            fps: s.fps,
            quality: match s.quality {
                StreamQuality::Auto => Quality::Auto,
                StreamQuality::Low => Quality::Low,
                StreamQuality::Medium => Quality::Medium,
                StreamQuality::High => Quality::High,
            },
            max_height: s.max_height,
        }
    }
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum ControlEvent {
    Welcome {
        pc_name: String,
        monitors: Vec<Monitor>,
        expires_at: u64,
    },
    StreamInfo {
        monitor: u8,
        width: u32,
        height: u32,
        fps: u8,
        bitrate_kbps: u32,
        encoder: String,
    },
    Renewed {
        expires_at: u64,
    },
    Notice {
        message: String,
    },
    Closed {
        reason: String,
    },
    /// Audio datagrams follow (Opus).
    AudioStarted {
        sample_rate: u32,
        channels: u8,
    },
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct VideoFrame {
    pub seq: u64,
    pub pts_us: u64,
    pub keyframe: bool,
    /// H.264 Annex-B access unit.
    pub data: Vec<u8>,
}

/// One Opus packet: 48 kHz stereo, 20 ms.
#[derive(Debug, Clone, uniffi::Record)]
pub struct AudioPacket {
    /// +1 per packet the PC encoded; gaps are lost or dropped packets.
    pub seq: u32,
    /// Capture time, microseconds, on the same PC clock as `VideoFrame::pts_us`.
    pub pts_us: u64,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct RelaySettings {
    /// Empty = iroh's public default relays.
    pub relays: Vec<String>,
    pub disable_relays: bool,
}

struct Unlocked {
    data: VaultData,
    password: zeroize::Zeroizing<String>,
}

#[derive(uniffi::Object)]
pub struct Core {
    rt: Runtime,
    unlocked: Mutex<Option<Unlocked>>,
    net: Mutex<NetConfig>,
    client: Mutex<Option<Arc<Client>>>,
}

impl Core {
    fn with_vault<T>(
        &self,
        f: impl FnOnce(&mut Unlocked) -> Result<T, DishusError>,
    ) -> Result<T, DishusError> {
        let mut g = self.unlocked.lock().map_err(|_| DishusError::Internal {
            msg: "poisoned".into(),
        })?;
        let u = g.as_mut().ok_or(DishusError::Locked)?;
        f(u)
    }

    async fn client(&self) -> Result<Arc<Client>, DishusError> {
        if let Some(c) = self.client.lock().expect("client lock").clone() {
            return Ok(c);
        }
        let key = self.with_vault(|u| Ok(zeroize::Zeroizing::new(u.data.secret_key)))?;
        let net = self.net.lock().expect("net lock").clone();
        let c = self
            .rt
            .spawn(async move { Client::new(&key, &net).await })
            .await
            .map_err(|e| DishusError::Internal { msg: e.to_string() })?
            .map_err(net_err)?;
        let c = Arc::new(c);
        *self.client.lock().expect("client lock") = Some(c.clone());
        Ok(c)
    }

    fn drop_client(&self) {
        if let Some(c) = self.client.lock().expect("client lock").take() {
            self.rt.spawn(async move { c.close().await });
        }
    }
}

#[uniffi::export]
impl Core {
    #[uniffi::constructor]
    pub fn new() -> Result<Arc<Self>, DishusError> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("dishus-core")
            .enable_all()
            .build()
            .map_err(|e| DishusError::Internal { msg: e.to_string() })?;
        Ok(Arc::new(Self {
            rt,
            unlocked: Mutex::new(None),
            net: Mutex::new(NetConfig::default()),
            client: Mutex::new(None),
        }))
    }

    /// Create a new identity protected by `password`. Returns the sealed blob to persist.
    pub fn create_vault(&self, password: String) -> Result<Vec<u8>, DishusError> {
        let data = vault::new_identity()?;
        let blob = vault::seal(&password, &data, KdfParams::default())?;
        *self.unlocked.lock().expect("vault lock") = Some(Unlocked {
            data,
            password: password.into(),
        });
        Ok(blob)
    }

    /// Decrypt a previously sealed blob. Slow on purpose (Argon2id).
    pub fn unlock(&self, password: String, blob: Vec<u8>) -> Result<(), DishusError> {
        let data = vault::open(&password, &blob)?;
        *self.unlocked.lock().expect("vault lock") = Some(Unlocked {
            data,
            password: password.into(),
        });
        Ok(())
    }

    /// Forget all secrets in memory and close the network endpoint.
    pub fn lock(&self) {
        self.drop_client();
        // VaultData and the password zeroize on drop.
        self.unlocked.lock().expect("vault lock").take();
    }

    pub fn is_unlocked(&self) -> bool {
        self.unlocked.lock().expect("vault lock").is_some()
    }

    /// Re-seal the current state (after pairing / forgetting a PC). Persist the result.
    pub fn export_vault(&self) -> Result<Vec<u8>, DishusError> {
        self.with_vault(|u| Ok(vault::seal(&u.password, &u.data, KdfParams::default())?))
    }

    pub fn paired_pcs(&self) -> Result<Vec<PcInfo>, DishusError> {
        self.with_vault(|u| Ok(u.data.pcs.iter().map(PcInfo::from).collect()))
    }

    pub fn forget_pc(&self, id: String) -> Result<(), DishusError> {
        self.with_vault(|u| {
            u.data
                .pcs
                .retain(|p| data_encoding_hex(&p.endpoint_id) != id);
            Ok(())
        })
    }

    /// Call on every Android connectivity change (default network available / lost / changed).
    /// No-op while locked or before the first connection.
    pub fn network_changed(&self) {
        if let Some(c) = self.client.lock().expect("client lock").clone() {
            self.rt.spawn(async move { c.network_change().await });
        }
    }

    pub fn set_relays(&self, settings: RelaySettings) -> Result<(), DishusError> {
        for r in &settings.relays {
            r.parse::<iroh::RelayUrl>()
                .map_err(|_| DishusError::InvalidInput {
                    msg: format!("bad relay URL: {r}"),
                })?;
        }
        *self.net.lock().expect("net lock") = NetConfig {
            relays: settings.relays,
            disable_relays: settings.disable_relays,
            local_test: false,
        };
        self.drop_client(); // takes effect on the next connection
        Ok(())
    }

    pub fn relays(&self) -> RelaySettings {
        let n = self.net.lock().expect("net lock");
        RelaySettings {
            relays: n.relays.clone(),
            disable_relays: n.disable_relays,
        }
    }

    /// This phone's public id (shown in the UI so the user can match it with `dishus list`).
    pub fn phone_id(&self) -> Result<String, DishusError> {
        self.with_vault(|u| {
            Ok(iroh::SecretKey::from_bytes(&u.data.secret_key)
                .public()
                .to_string())
        })
    }

    /// Redeem a `dishus://pair?...` link (from the QR code). Call `export_vault` afterwards.
    pub async fn pair(&self, link: String, device_name: String) -> Result<PcInfo, DishusError> {
        let info = PairingInfo::from_uri(&link)
            .map_err(|e| DishusError::InvalidInput { msg: e.to_string() })?;
        let client = self.client().await?;
        let pc = self
            .rt
            .spawn(async move { client.pair(&info, &device_name).await })
            .await
            .map_err(|e| DishusError::Internal { msg: e.to_string() })?
            .map_err(|e| DishusError::Rejected {
                msg: format!("{e:#}"),
            })?;
        let out = PcInfo::from(&pc);
        self.with_vault(|u| {
            u.data.pcs.retain(|p| p.endpoint_id != pc.endpoint_id);
            u.data.pcs.push(pc);
            Ok(())
        })?;
        Ok(out)
    }

    pub async fn connect(
        &self,
        pc_id: String,
        device_name: String,
        settings: StreamSettings,
    ) -> Result<Arc<RemoteSession>, DishusError> {
        let pc = self.with_vault(|u| {
            u.data
                .pcs
                .iter()
                .find(|p| data_encoding_hex(&p.endpoint_id) == pc_id)
                .cloned()
                .ok_or(DishusError::InvalidInput {
                    msg: "unknown PC".into(),
                })
        })?;
        let client = self.client().await?;
        let params = StreamParams::from(&settings);
        let session = self
            .rt
            .spawn(async move { client.connect(&pc, &device_name, params).await })
            .await
            .map_err(|e| DishusError::Internal { msg: e.to_string() })?
            .map_err(net_err)?;
        Ok(Arc::new(RemoteSession {
            session: Arc::new(session),
            handle: self.rt.handle().clone(),
        }))
    }

    /// SSH to a paired PC through DiShus (no IP needed, works away from home). Connect an SSH
    /// client to 127.0.0.1:`port()` of the returned tunnel.
    pub async fn ssh_tunnel(&self, pc_id: String) -> Result<Arc<SshTunnel>, DishusError> {
        let pc = self.with_vault(|u| {
            u.data
                .pcs
                .iter()
                .find(|p| data_encoding_hex(&p.endpoint_id) == pc_id)
                .cloned()
                .ok_or(DishusError::InvalidInput {
                    msg: "unknown PC".into(),
                })
        })?;
        let client = self.client().await?;
        let (port, task) = self
            .rt
            .spawn(async move { client.ssh_tunnel(&pc).await })
            .await
            .map_err(|e| DishusError::Internal { msg: e.to_string() })?
            .map_err(net_err)?;
        Ok(Arc::new(SshTunnel { port, task }))
    }

    /// Update the stored expiry after an in-session renewal.
    pub fn record_renewal(&self, pc_id: String, expires_at: u64) -> Result<(), DishusError> {
        self.with_vault(|u| {
            for p in u
                .data
                .pcs
                .iter_mut()
                .filter(|p| data_encoding_hex(&p.endpoint_id) == pc_id)
            {
                p.expires_at = expires_at;
            }
            Ok(())
        })
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        if let Ok(mut g) = self.unlocked.lock()
            && let Some(mut u) = g.take()
        {
            u.data.secret_key.zeroize();
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FilesInfo {
    pub enabled: bool,
    /// Largest file the PC takes.
    pub max_bytes: u64,
}

/// Why the phone says no to a file from the PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DeclineReason {
    /// The user said no, or didn't answer.
    Declined,
    NoSpace,
    TooBig {
        max_bytes: u64,
    },
}

/// Largest file the phone takes from the PC.
pub const PHONE_MAX_FILE: u64 = 4 << 30;
/// Space the phone keeps free after a file from the PC.
pub const PHONE_SPARE: u64 = 1 << 30;

/// The name the phone saves a file from the PC as: the same rules as on the PC
/// ([`dishus_proto::filename::clean_name`]), so never a path, never hidden, never a disguise.
#[uniffi::export]
pub fn clean_file_name(raw: String) -> String {
    dishus_proto::filename::clean_name(&raw)
}

/// Should the phone refuse a file of `size` bytes from the PC, with `free_bytes` free? Done
/// here in whole 64-bit numbers: in Kotlin a size above 2^63 would turn negative and pass.
#[uniffi::export]
pub fn check_incoming_file(size: u64, free_bytes: u64) -> Option<DeclineReason> {
    if size > PHONE_MAX_FILE {
        Some(DeclineReason::TooBig {
            max_bytes: PHONE_MAX_FILE,
        })
    } else if free_bytes < size.saturating_add(PHONE_SPARE) {
        Some(DeclineReason::NoSpace)
    } else {
        None
    }
}

/// A newer DiShus for this phone (see [`dishus_proto::update`]).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UpdateOffer {
    /// e.g. `1.31`
    pub version: String,
    /// Release notes (Markdown), already cut to a sane length.
    pub notes: String,
    pub page_url: String,
    pub prerelease: bool,
    pub apk_name: String,
    pub apk_url: String,
    pub apk_size: u64,
    pub sums_url: String,
}

/// Largest APK the app downloads.
pub const MAX_APK_BYTES: u64 = 100 << 20;

/// The GitHub releases list the app reads (the only update request).
#[uniffi::export]
pub fn update_api_url() -> String {
    dishus_proto::update::RELEASES_API.to_string()
}

/// The newest release for this phone that is newer than `current` (this app's versionName),
/// from the GitHub releases list. Pre-releases only with `beta`. `None`: up to date. A release
/// whose APK is larger than [`MAX_APK_BYTES`] is not offered.
#[uniffi::export]
pub fn pick_update(
    releases_json: String,
    current: String,
    beta: bool,
) -> Result<Option<UpdateOffer>, DishusError> {
    use dishus_proto::update::{Platform, pick};
    let offer = pick(&releases_json, &current, Platform::Android, beta)
        .map_err(|e| DishusError::Network { msg: e.to_string() })?;
    Ok(offer
        .filter(|o| o.file.size <= MAX_APK_BYTES)
        .map(|o| UpdateOffer {
            version: o.version,
            notes: o.notes,
            page_url: o.page_url,
            prerelease: o.prerelease,
            apk_name: o.file.name,
            apk_url: o.file.url,
            apk_size: o.file.size,
            sums_url: o.sums.url,
        }))
}

/// The SHA-256 (lowercase hex) that `sums` (a release's `SHA256SUMS`) lists for `file`; `None`
/// if it isn't listed, is listed twice with different values, or the list is too large.
#[uniffi::export]
pub fn expected_sha256(sums: String, file: String) -> Option<String> {
    dishus_proto::update::Sums::parse(&sums)?
        .sha256_of(&file)
        .map(str::to_owned)
}

/// A file the PC offers. Cancelled (the PC is told) by `cancel` or when destroyed unfinished.
#[derive(uniffi::Object)]
pub struct IncomingFile {
    name: String,
    size: u64,
    down: Arc<tokio::sync::Mutex<Option<crate::client::FileDownload>>>,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
    cancel: Arc<tokio::sync::Notify>,
    received: Arc<std::sync::atomic::AtomicU64>,
    handle: tokio::runtime::Handle,
}

impl IncomingFile {
    async fn run<T: Send + 'static>(
        &self,
        f: impl for<'a> FnOnce(
            &'a mut Option<crate::client::FileDownload>,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<T, DishusError>> + Send + 'a>,
        > + Send
        + 'static,
    ) -> Result<T, DishusError> {
        let (down, cancelled, cancel) = (
            self.down.clone(),
            self.cancelled.clone(),
            self.cancel.clone(),
        );
        self.handle
            .spawn(async move {
                let wake = cancel.notified();
                tokio::pin!(wake);
                wake.as_mut().enable();
                let mut g = down.lock().await;
                if cancelled.load(std::sync::atomic::Ordering::SeqCst) || g.is_none() {
                    return Err(cancelled_err());
                }
                tokio::select! {
                    r = f(&mut g) => r,
                    _ = wake => Err(cancelled_err()),
                }
            })
            .await
            .map_err(|e| DishusError::Internal { msg: e.to_string() })?
    }
}

#[uniffi::export]
impl IncomingFile {
    /// The name the PC offers (not cleaned up: the app's save step does that).
    pub fn name(&self) -> String {
        self.name.clone()
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn received(&self) -> u64 {
        self.received.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub async fn accept(&self) -> Result<(), DishusError> {
        self.run(|d| {
            Box::pin(async move {
                d.as_mut()
                    .ok_or_else(cancelled_err)?
                    .accept()
                    .await
                    .map_err(net_err)
            })
        })
        .await
    }

    pub async fn decline(&self, why: DeclineReason) -> Result<(), DishusError> {
        let r = match why {
            DeclineReason::Declined => FileRefusal::Declined,
            DeclineReason::NoSpace => FileRefusal::NoSpace,
            DeclineReason::TooBig { max_bytes } => FileRefusal::TooBig { max_bytes },
        };
        self.run(move |d| {
            Box::pin(async move {
                d.take()
                    .ok_or_else(cancelled_err)?
                    .decline(r)
                    .await
                    .map_err(net_err)
            })
        })
        .await
    }

    /// The next piece; None once all of it arrived. Errors after `cancel`, or when the PC
    /// cancels, stalls or the connection drops.
    pub async fn read(&self) -> Result<Option<Vec<u8>>, DishusError> {
        let received = self.received.clone();
        self.run(move |d| {
            Box::pin(async move {
                let down = d.as_mut().ok_or_else(cancelled_err)?;
                let c = down.read().await.map_err(net_err)?;
                received.store(down.received(), std::sync::atomic::Ordering::Relaxed);
                Ok(c.map(|b| b.to_vec()))
            })
        })
        .await
    }

    /// The file is in place: tell the PC the name it got.
    pub async fn saved(&self, name: String) -> Result<(), DishusError> {
        self.run(move |d| {
            Box::pin(async move {
                d.take()
                    .ok_or_else(cancelled_err)?
                    .saved(&name)
                    .await
                    .map_err(net_err)
            })
        })
        .await
    }

    /// Everything arrived but the file could not be kept.
    pub async fn failed(&self) -> Result<(), DishusError> {
        self.run(|d| {
            Box::pin(async move {
                d.take()
                    .ok_or_else(cancelled_err)?
                    .failed()
                    .await
                    .map_err(net_err)
            })
        })
        .await
    }

    /// Stop now; a `read` in progress returns an error.
    pub fn cancel(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.cancel.notify_waiters();
        let down = self.down.clone();
        self.handle.spawn(async move {
            if let Some(mut d) = down.lock().await.take() {
                d.cancel();
            }
        });
    }
}

/// A file the PC accepted. Cancelled (the PC deletes the partial file) by `cancel` or when
/// destroyed unfinished.
#[derive(uniffi::Object)]
pub struct FileSend {
    up: Arc<tokio::sync::Mutex<Option<FileUpload>>>,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
    cancel: Arc<tokio::sync::Notify>,
    sent: Arc<std::sync::atomic::AtomicU64>,
    handle: tokio::runtime::Handle,
}

fn cancelled_err() -> DishusError {
    DishusError::Network {
        msg: "cancelled".into(),
    }
}

#[uniffi::export]
impl FileSend {
    /// Send the next piece; returns once it is handed to the connection (waits while the link
    /// is busy). Errors after `cancel`.
    pub async fn write(&self, data: Vec<u8>) -> Result<(), DishusError> {
        let (up, cancelled, cancel, sent) = (
            self.up.clone(),
            self.cancelled.clone(),
            self.cancel.clone(),
            self.sent.clone(),
        );
        self.handle
            .spawn(async move {
                use std::sync::atomic::Ordering;
                // registered before the flag check, so a cancel in between still wakes us
                let wake = cancel.notified();
                tokio::pin!(wake);
                wake.as_mut().enable();
                let mut g = up.lock().await;
                let u = g.as_mut().ok_or_else(cancelled_err)?;
                if cancelled.load(Ordering::SeqCst) {
                    return Err(cancelled_err());
                }
                tokio::select! {
                    r = u.write(&data) => {
                        r.map_err(net_err)?;
                        sent.store(u.sent(), Ordering::Relaxed);
                        Ok(())
                    }
                    _ = wake => Err(cancelled_err()),
                }
            })
            .await
            .map_err(|e| DishusError::Internal { msg: e.to_string() })?
    }

    /// Bytes handed to the connection so far.
    pub fn sent(&self) -> u64 {
        self.sent.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Everything written: wait until the PC saved it; returns the name it used.
    pub async fn finish(&self) -> Result<String, DishusError> {
        let up = self.up.clone();
        self.handle
            .spawn(async move {
                let u = up.lock().await.take().ok_or_else(cancelled_err)?;
                u.finish().await.map_err(net_err)
            })
            .await
            .map_err(|e| DishusError::Internal { msg: e.to_string() })?
    }

    /// Stop now; a `write` in progress returns an error.
    pub fn cancel(&self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::SeqCst);
        self.cancel.notify_waiters();
        let up = self.up.clone();
        self.handle.spawn(async move {
            if let Some(mut u) = up.lock().await.take() {
                u.cancel();
            }
        });
    }
}

#[derive(uniffi::Object)]
pub struct SshTunnel {
    port: u16,
    task: tokio::task::JoinHandle<()>,
}

#[uniffi::export]
impl SshTunnel {
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Ends the tunnel. (Not `close`: UniFFI already generates that, to free the object.)
    pub fn stop(&self) {
        self.task.abort();
    }
}

impl Drop for SshTunnel {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(uniffi::Object)]
pub struct RemoteSession {
    session: Arc<Session>,
    handle: tokio::runtime::Handle,
}

impl RemoteSession {
    fn send(&self, m: ClientMsg) -> Result<(), DishusError> {
        self.session.send(m).map_err(|e| DishusError::InvalidInput {
            msg: format!("{e:#}"),
        })
    }
}

#[uniffi::export]
impl RemoteSession {
    /// Linux evdev keycode.
    pub fn key(&self, code: u16, down: bool) -> Result<(), DishusError> {
        self.send(ClientMsg::Key { code, down })
    }
    pub fn mouse_move(&self, dx: i16, dy: i16) -> Result<(), DishusError> {
        self.send(ClientMsg::MouseMove { dx, dy })
    }
    /// 0 = left, 1 = right, 2 = middle
    pub fn mouse_button(&self, button: u8, down: bool) -> Result<(), DishusError> {
        let button = match button {
            0 => MouseButton::Left,
            1 => MouseButton::Right,
            2 => MouseButton::Middle,
            _ => {
                return Err(DishusError::InvalidInput {
                    msg: "button".into(),
                });
            }
        };
        self.send(ClientMsg::MouseButton { button, down })
    }
    /// 120 = one wheel notch; positive dy scrolls down.
    pub fn scroll(&self, dx: i16, dy: i16) -> Result<(), DishusError> {
        self.send(ClientMsg::Scroll { dx, dy })
    }
    pub fn release_all(&self) -> Result<(), DishusError> {
        self.send(ClientMsg::ReleaseAll)
    }
    pub fn request_keyframe(&self) -> Result<(), DishusError> {
        self.send(ClientMsg::RequestKeyframe)
    }
    pub fn set_stream(&self, settings: StreamSettings) -> Result<(), DishusError> {
        self.send(ClientMsg::SetStream(StreamParams::from(&settings)))
    }
    pub fn renew(&self, days: u16) -> Result<(), DishusError> {
        self.send(ClientMsg::RenewPairing { days })
    }
    /// The PC's DiShus can stream audio (it speaks session/2).
    pub fn audio_supported(&self) -> bool {
        self.session.audio_supported()
    }
    /// Start or stop PC audio. Errors on a PC too old for audio.
    pub fn set_audio(&self, on: bool) -> Result<(), DishusError> {
        self.send(ClientMsg::SetAudio { on })
    }

    /// Whether the PC takes files; None until it said so (shortly after Welcome), and always
    /// None for a PC whose DiShus is too old for files.
    pub fn files(&self) -> Option<FilesInfo> {
        self.session
            .files()
            .map(|(enabled, max_bytes)| FilesInfo { enabled, max_bytes })
    }

    /// Offer a file. A refusal is `Rejected` with a message for the user ("file sending is off
    /// on this PC", "too big: ..."). Then `write` exactly `size` bytes and `finish`.
    pub async fn send_file(&self, name: String, size: u64) -> Result<Arc<FileSend>, DishusError> {
        let s = self.session.clone();
        let up = self
            .handle
            .spawn(async move { s.send_file(&name, size).await })
            .await
            .map_err(|e| DishusError::Internal { msg: e.to_string() })?
            .map_err(|e| match e.downcast_ref::<FileRefused>() {
                Some(r) => DishusError::Rejected { msg: r.to_string() },
                None => net_err(e),
            })?;
        Ok(Arc::new(FileSend {
            up: Arc::new(tokio::sync::Mutex::new(Some(up))),
            cancelled: Arc::default(),
            cancel: Arc::default(),
            sent: Arc::default(),
            handle: self.handle.clone(),
        }))
    }

    /// The next file the PC offers (`dishus send`, beta); None once the session is closed.
    /// Answer it with `accept` or `decline` within 60 s.
    pub async fn next_incoming_file(&self) -> Option<Arc<IncomingFile>> {
        let s = self.session.clone();
        let d = self
            .handle
            .spawn(async move { s.next_incoming_file().await })
            .await
            .ok()
            .flatten()?;
        Some(Arc::new(IncomingFile {
            name: d.name.clone(),
            size: d.size,
            down: Arc::new(tokio::sync::Mutex::new(Some(d))),
            cancelled: Arc::default(),
            cancel: Arc::default(),
            received: Arc::default(),
            handle: self.handle.clone(),
        }))
    }

    pub async fn next_control(&self) -> Option<ControlEvent> {
        let s = self.session.clone();
        let msg = self
            .handle
            .spawn(async move { s.next_control().await })
            .await
            .ok()
            .flatten();
        Some(match msg {
            None => ControlEvent::Closed {
                reason: match self.session.refusal() {
                    Some(r) => refusal_reason(r),
                    None if self.session.timed_out() => "PC not responding",
                    None => "connection closed",
                }
                .into(),
            },
            Some(ServerMsg::Welcome {
                pc_name,
                monitors,
                expires_at,
                ..
            }) => ControlEvent::Welcome {
                pc_name,
                monitors: monitors
                    .into_iter()
                    .map(|m| Monitor {
                        index: m.index,
                        name: m.name,
                        width: m.width,
                        height: m.height,
                    })
                    .collect(),
                expires_at,
            },
            Some(ServerMsg::StreamInfo {
                monitor,
                width,
                height,
                fps,
                bitrate_kbps,
                encoder,
            }) => ControlEvent::StreamInfo {
                monitor,
                width,
                height,
                fps,
                bitrate_kbps,
                encoder,
            },
            Some(ServerMsg::Renewed { expires_at }) => ControlEvent::Renewed { expires_at },
            Some(ServerMsg::Notice { message, .. }) => ControlEvent::Notice { message },
            Some(ServerMsg::Bye { reason }) => ControlEvent::Closed {
                reason: format!("{reason:?}"),
            },
            Some(ServerMsg::AudioStarted {
                sample_rate,
                channels,
            }) => ControlEvent::AudioStarted {
                sample_rate,
                channels,
            },
            // never forwarded by Session (FilesInfo is read with `files()`)
            Some(ServerMsg::Pong { .. } | ServerMsg::FilesInfo { .. }) => return None,
        })
    }

    pub async fn next_video(&self) -> Option<VideoFrame> {
        let s = self.session.clone();
        let p = self
            .handle
            .spawn(async move { s.next_video().await })
            .await
            .ok()
            .flatten()?;
        Some(VideoFrame {
            seq: p.header.seq,
            pts_us: p.header.pts_us,
            keyframe: p.header.is_keyframe(),
            data: p.data.to_vec(),
        })
    }

    /// Next audio packet; None once the session is closed.
    pub async fn next_audio(&self) -> Option<AudioPacket> {
        let s = self.session.clone();
        let p = self
            .handle
            .spawn(async move { s.next_audio().await })
            .await
            .ok()
            .flatten()?;
        Some(AudioPacket {
            seq: p.header.seq,
            pts_us: p.header.pts_us,
            data: p.data.to_vec(),
        })
    }

    pub fn rtt_ms(&self) -> u64 {
        self.session.rtt_ms()
    }

    pub fn path(&self) -> String {
        self.session.path()
    }

    pub fn is_closed(&self) -> bool {
        self.session.is_closed()
    }

    /// Named `disconnect` because UniFFI objects already get `close()` (AutoCloseable = destroy).
    pub async fn disconnect(&self) {
        let s = self.session.clone();
        let _ = self.handle.spawn(async move { s.close().await }).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_gets_its_apk_and_the_sums() {
        let rel = |tag: &str, pre: bool, size: u64| {
            let v = tag.trim_start_matches('v');
            format!(
                r#"{{"tag_name":"{tag}","prerelease":{pre},"draft":false,"body":"n","html_url":"https://github.com/SunqdXX/dishus/releases/tag/{tag}","assets":[{{"name":"DiShus-{v}.apk","size":{size},"browser_download_url":"https://e/{v}.apk"}},{{"name":"SHA256SUMS","size":1,"browser_download_url":"https://e/{v}.sums"}}]}}"#
            )
        };
        let json = format!(
            "[{},{}]",
            rel("v1.69", true, 9),
            rel("v1.31", false, 28_000_000)
        );
        let o = pick_update(json.clone(), "0.69".into(), false)
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                o.version.as_str(),
                o.apk_name.as_str(),
                o.apk_size,
                o.sums_url.as_str()
            ),
            ("1.31", "DiShus-1.31.apk", 28_000_000, "https://e/1.31.sums")
        );
        assert_eq!(
            pick_update(json.clone(), "0.69".into(), true)
                .unwrap()
                .unwrap()
                .version,
            "1.69"
        );
        assert_eq!(pick_update(json, "1.69".into(), true).unwrap(), None);
        // An APK too large to download is not offered.
        let big = format!("[{}]", rel("v1.31", false, MAX_APK_BYTES + 1));
        assert_eq!(pick_update(big, "0.69".into(), false).unwrap(), None);
        assert!(pick_update("{}".into(), "0.69".into(), false).is_err());
        let sums = format!("{}  DiShus-1.31.apk\n", "AB".repeat(32));
        assert_eq!(
            expected_sha256(sums.clone(), "DiShus-1.31.apk".into()),
            Some("ab".repeat(32))
        );
        assert_eq!(expected_sha256(sums, "DiShus-1.69.apk".into()), None);
        assert!(
            update_api_url().starts_with("https://api.github.com/repos/SunqdXX/dishus/releases")
        );
    }

    #[test]
    fn the_phone_refuses_huge_or_unaffordable_files() {
        let plenty = u64::MAX;
        assert_eq!(check_incoming_file(0, plenty), None);
        assert_eq!(check_incoming_file(PHONE_MAX_FILE, plenty), None);
        // sizes a PC could announce, including ones that are negative as a Kotlin Long
        for size in [PHONE_MAX_FILE + 1, 1 << 63, u64::MAX - 1, u64::MAX] {
            assert_eq!(
                check_incoming_file(size, plenty),
                Some(DeclineReason::TooBig {
                    max_bytes: PHONE_MAX_FILE
                }),
                "{size}"
            );
        }
        assert_eq!(
            check_incoming_file(10, PHONE_SPARE + 9),
            Some(DeclineReason::NoSpace)
        );
        assert_eq!(check_incoming_file(10, PHONE_SPARE + 10), None);
        assert_eq!(check_incoming_file(10, 0), Some(DeclineReason::NoSpace));
    }

    #[test]
    fn the_phone_cleans_names_like_the_pc() {
        assert_eq!(clean_file_name("../../sdcard/DCIM/x.jpg".into()), "x.jpg");
        assert_eq!(clean_file_name(".nomedia".into()), "nomedia");
        assert_eq!(
            clean_file_name("report\u{202E}fdp.apk".into()),
            "reportfdp.apk"
        );
        assert_eq!(clean_file_name(String::new()), "file");
    }
}
