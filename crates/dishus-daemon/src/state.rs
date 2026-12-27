//! Shared daemon state. Locks are std (never held across `.await`) because the network gate
//! runs in synchronous filter callbacks.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use iroh::{EndpointId, endpoint::Connection};
use tokio::sync::watch;
use zeroize::Zeroizing;

use dishus_proto::{ByeReason, PairRequest, PairResponse, TOKEN_LEN};

use crate::{
    backend::{CaptureProvider, TrackedInput},
    config::Config,
    devices::{Device, DeviceStore, now_unix},
    notify::Notifier,
    pairing::{PairCheck, Pairing},
    paths::{Paths, write_private},
};

pub struct ActiveSession {
    pub id: u64,
    pub peer: EndpointId,
    pub name: String,
    pub since: u64,
    pub path: String,
    cancel: watch::Sender<Option<ByeReason>>,
    /// Files for the phone (`dishus send`); None until set, and for phones too old for files.
    files_out: Option<crate::files_out::Outbox>,
}

/// Snapshot for `dishus status`.
#[derive(Debug, Clone)]
pub struct SessionInfo {
    pub peer: EndpointId,
    pub name: String,
    pub since: u64,
    pub path: String,
}

pub struct AppState {
    pub paths: Paths,
    pub config: Config,
    pub devices: RwLock<DeviceStore>,
    pub pairing: Mutex<Pairing>,
    pub lockdown: AtomicBool,
    session: Mutex<Option<ActiveSession>>,
    next_session_id: AtomicU64,
    /// Open SSH terminals (see `ssh.rs`), closed by whatever ends a phone's session.
    tunnels: Mutex<HashMap<u64, (EndpointId, Connection)>>,
    pub limiter: Mutex<RateLimiter>,
    pub notifier: Notifier,
    pub input: Mutex<TrackedInput>,
    pub capture: Arc<dyn CaptureProvider>,
    /// Persist devices.toml on changes (off in some tests).
    pub persist: bool,
    /// Files received from phones since the daemon started (for `dishus status`).
    pub files_received: AtomicU64,
}

impl AppState {
    pub fn new(
        paths: Paths,
        config: Config,
        devices: DeviceStore,
        input: TrackedInput,
        capture: Arc<dyn CaptureProvider>,
        notifier: Notifier,
    ) -> Self {
        let lockdown = paths.lockdown_file().exists();
        if lockdown {
            tracing::warn!(
                "daemon is in LOCKDOWN (dishus kill); run `dishus unlock` to allow sessions"
            );
        }
        Self {
            paths,
            config,
            devices: RwLock::new(devices),
            pairing: Mutex::new(Pairing::default()),
            lockdown: AtomicBool::new(lockdown),
            session: Mutex::new(None),
            next_session_id: AtomicU64::new(1),
            tunnels: Mutex::default(),
            limiter: Mutex::new(RateLimiter::default()),
            notifier,
            input: Mutex::new(input),
            capture,
            persist: true,
            files_received: AtomicU64::new(0),
        }
    }

    // ---- gate questions (sync, cheap) ----

    pub fn is_session_allowed(&self, id: &EndpointId) -> bool {
        !self.lockdown.load(Ordering::SeqCst)
            && self
                .devices
                .read()
                .expect("devices lock")
                .is_allowed(id, now_unix())
    }

    pub fn is_locked_down(&self) -> bool {
        self.lockdown.load(Ordering::SeqCst)
    }

    /// Close code for a session connection that is not allowed: a known device learns why
    /// (lockdown / expired), an unknown or revoked one learns nothing.
    pub fn refusal_code(&self, id: &EndpointId) -> u32 {
        use dishus_proto::close_code;
        match self.device(id) {
            None => close_code::REFUSED,
            Some(_) if self.is_locked_down() => close_code::LOCKDOWN,
            Some(d) if d.expires_at <= now_unix() => close_code::EXPIRED,
            Some(_) => close_code::REFUSED,
        }
    }

    pub fn is_pairing_open(&self) -> bool {
        !self.lockdown.load(Ordering::SeqCst)
            && self
                .pairing
                .lock()
                .expect("pairing lock")
                .is_open(Instant::now())
    }

    pub fn device(&self, id: &EndpointId) -> Option<Device> {
        self.devices.read().expect("devices lock").get(id).cloned()
    }

    // ---- pairing ----

    pub fn open_pairing(&self) -> Result<(Zeroizing<[u8; TOKEN_LEN]>, Duration)> {
        if self.lockdown.load(Ordering::SeqCst) {
            anyhow::bail!("daemon is in lockdown; run `dishus unlock` first");
        }
        let ttl = Duration::from_secs(self.config.pairing_ttl_secs);
        let tok = self
            .pairing
            .lock()
            .expect("pairing lock")
            .open(ttl, Instant::now())?;
        Ok((tok, ttl))
    }

    pub fn close_pairing(&self) {
        self.pairing.lock().expect("pairing lock").close();
    }

    /// Handle a pairing request from a TLS-authenticated `peer`. The device is stored under the
    /// handshake-proven EndpointId, never anything the message claims.
    pub fn try_pair(&self, peer: &EndpointId, req: &PairRequest) -> PairResponse {
        if self.lockdown.load(Ordering::SeqCst) {
            return PairResponse::Rejected;
        }
        let verdict = self
            .pairing
            .lock()
            .expect("pairing lock")
            .check(&req.token, Instant::now());
        match verdict {
            PairCheck::Accepted => {}
            PairCheck::Rejected | PairCheck::Closed => {
                tracing::warn!(
                    "pairing attempt from {} rejected ({verdict:?})",
                    peer.fmt_short()
                );
                return PairResponse::Rejected;
            }
        }
        let now = now_unix();
        let res =
            self.change_devices(|d| d.add(peer, &req.device_name, self.config.expiry_days, now));
        match res {
            Ok(expires_at) => {
                tracing::info!("paired {} ({})", req.device_name, peer.fmt_short());
                self.notifier.notify(
                    "DiShus: phone paired",
                    &format!("{} can now control this PC", req.device_name),
                );
                PairResponse::Accepted {
                    pc_name: self.config.pc_name.clone(),
                    expires_at,
                }
            }
            Err(e) => {
                tracing::error!("storing paired device failed: {e:#}");
                PairResponse::Rejected
            }
        }
    }

    // ---- device management ----

    /// Change the device list and store it. If it can't be stored the change is undone, so
    /// nobody is let in by a list that is not on disk.
    fn change_devices<T>(&self, change: impl FnOnce(&mut DeviceStore) -> Result<T>) -> Result<T> {
        let mut d = self.devices.write().expect("devices lock");
        let before = d.clone();
        let res = change(&mut d).and_then(|v| {
            if self.persist {
                d.save(&self.paths)?;
            }
            Ok(v)
        });
        if res.is_err() {
            *d = before;
        }
        res
    }

    pub fn renew(&self, id: &EndpointId, days: u16) -> Result<u64> {
        self.change_devices(|d| d.renew(id, days, now_unix()))
    }

    /// Asked for by the phone itself. An expired pairing (its session may last a few seconds
    /// longer) can only be renewed at the PC.
    pub fn renew_from_session(&self, id: &EndpointId, days: u16) -> Result<u64> {
        if !self.is_session_allowed(id) {
            anyhow::bail!("this pairing has expired; renew it at the PC");
        }
        self.renew(id, days)
    }

    pub fn renew_selector(&self, selector: &str, days: u16) -> Result<(Device, u64)> {
        let id = {
            let d = self.devices.read().expect("devices lock");
            let idx = d.resolve(selector)?;
            d.list()[idx].clone()
        };
        let peer = id
            .endpoint_id()
            .ok_or_else(|| anyhow::anyhow!("corrupt id"))?;
        let exp = self.renew(&peer, days)?;
        Ok((id, exp))
    }

    pub fn revoke(&self, selector: &str) -> Result<Device> {
        let (dev, saved) = {
            let mut d = self.devices.write().expect("devices lock");
            let before = d.clone();
            let dev = d.revoke(selector)?;
            let saved = if self.persist {
                d.save(&self.paths)
            } else {
                Ok(())
            };
            if saved.is_err() {
                // Listed, so the revoke can be repeated, but expired: not let in.
                *d = before;
                d.expire(&dev.id);
            }
            (dev, saved)
        };
        // Cut the phone off first: a full disk must not keep it connected.
        if let Some(id) = dev.endpoint_id() {
            self.end_sessions_of(&id, ByeReason::Revoked);
        }
        saved.with_context(|| {
            format!(
                "{} is cut off, but only until DiShus restarts: revoke it again once this is fixed",
                dev.name
            )
        })?;
        self.notifier.notify("DiShus: device revoked", &dev.name);
        Ok(dev)
    }

    pub fn touch(&self, id: &EndpointId) {
        let mut d = self.devices.write().expect("devices lock");
        d.touch(id, now_unix());
        if self.persist
            && let Err(e) = d.save(&self.paths)
        {
            tracing::warn!("saving last_seen: {e:#}");
        }
    }

    // ---- panic button ----

    pub fn kill(&self) -> Result<usize> {
        self.lockdown.store(true, Ordering::SeqCst);
        self.close_pairing();
        let n = self.end_all_sessions(ByeReason::Killed);
        self.end_session_input();
        write_private(&self.paths.lockdown_file(), b"locked by `dishus kill`\n")?;
        self.notifier.notify(
            "DiShus: KILLED",
            "All sessions cut. Locked until `dishus unlock`.",
        );
        Ok(n)
    }

    pub fn unlock(&self) -> Result<()> {
        match std::fs::remove_file(self.paths.lockdown_file()) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        self.lockdown.store(false, Ordering::SeqCst);
        Ok(())
    }

    // ---- sessions ----

    /// Register a new active session, replacing (and ending) any existing one.
    pub fn register_session(
        &self,
        peer: EndpointId,
        name: String,
        path: String,
    ) -> (u64, watch::Receiver<Option<ByeReason>>) {
        let id = self.next_session_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = watch::channel(None);
        let mut s = self.session.lock().expect("session lock");
        let old = s.replace(ActiveSession {
            id,
            peer,
            name,
            since: now_unix(),
            path,
            cancel: tx,
            files_out: None,
        });
        if let Some(old) = old {
            tracing::info!("session from {} replaced", old.name);
            let _ = old.cancel.send(Some(ByeReason::Replaced));
        }
        // Start with nothing held: a replaced session no longer touches the input.
        self.end_session_input();
        (id, rx)
    }

    /// Session `id` is over: release its input and unregister it, unless a newer session has
    /// taken its place. True if it was still the active one (not killed, revoked or replaced).
    pub fn end_session(&self, id: u64) -> bool {
        let mut s = self.session.lock().expect("session lock");
        let active = s.as_ref().map(|a| a.id);
        if active.is_some_and(|a| a != id) {
            return false;
        }
        self.end_session_input();
        *s = None;
        active.is_some()
    }

    pub fn set_session_path(&self, id: u64, path: String) {
        let mut s = self.session.lock().expect("session lock");
        if let Some(a) = s.as_mut().filter(|a| a.id == id) {
            a.path = path;
        }
    }

    pub fn set_session_files_out(&self, id: u64, outbox: crate::files_out::Outbox) {
        let mut s = self.session.lock().expect("session lock");
        if let Some(a) = s.as_mut().filter(|a| a.id == id) {
            a.files_out = Some(outbox);
        }
    }

    /// The connected phone's name and its file outbox, if it takes files.
    pub fn files_outbox(&self) -> Option<(String, crate::files_out::Outbox)> {
        let s = self.session.lock().expect("session lock");
        let a = s.as_ref()?;
        Some((a.name.clone(), a.files_out.clone()?))
    }

    /// List an SSH terminal so that `kill` and `revoke` can cut it. None if the phone isn't
    /// allowed any more.
    pub fn add_tunnel(&self, conn: &Connection) -> Option<u64> {
        let id = self.next_session_id.fetch_add(1, Ordering::SeqCst);
        let peer = conn.remote_id();
        self.tunnels
            .lock()
            .expect("tunnels lock")
            .insert(id, (peer, conn.clone()));
        // Checked after listing it: a `kill` or `revoke` just before this found nothing to cut.
        if !self.is_session_allowed(&peer) {
            self.remove_tunnel(id);
            return None;
        }
        Some(id)
    }

    pub fn remove_tunnel(&self, id: u64) {
        self.tunnels.lock().expect("tunnels lock").remove(&id);
    }

    pub fn tunnel_count(&self) -> usize {
        self.tunnels.lock().expect("tunnels lock").len()
    }

    /// Close the SSH terminals of this phone, or of all. How many there were.
    fn cut_tunnels(&self, of: Option<&EndpointId>) -> usize {
        let mut t = self.tunnels.lock().expect("tunnels lock");
        let before = t.len();
        t.retain(|_, (peer, conn)| {
            let keep = of.is_some_and(|p| p != peer);
            if !keep {
                conn.close(self.refusal_code(peer).into(), b"");
            }
            keep
        });
        before - t.len()
    }

    /// Ends the screen session and every SSH terminal. How many there were.
    pub fn end_all_sessions(&self, reason: ByeReason) -> usize {
        let tunnels = self.cut_tunnels(None);
        tunnels
            + match self.session.lock().expect("session lock").take() {
                Some(a) => {
                    let _ = a.cancel.send(Some(reason));
                    1
                }
                None => 0,
            }
    }

    pub fn end_sessions_of(&self, peer: &EndpointId, reason: ByeReason) {
        self.cut_tunnels(Some(peer));
        let mut s = self.session.lock().expect("session lock");
        if s.as_ref().is_some_and(|a| a.peer == *peer)
            && let Some(a) = s.take()
        {
            let _ = a.cancel.send(Some(reason));
        }
    }

    pub fn sessions(&self) -> Vec<SessionInfo> {
        self.session
            .lock()
            .expect("session lock")
            .iter()
            .map(|a| SessionInfo {
                peer: a.peer,
                name: a.name.clone(),
                since: a.since,
                path: a.path.clone(),
            })
            .collect()
    }

    /// Use the input for session `id`. None once it was killed, revoked or replaced: whatever it
    /// still had on the way is dropped. (Lock order everywhere: session, then input.)
    pub fn input_of<R>(&self, id: u64, f: impl FnOnce(&mut TrackedInput) -> R) -> Option<R> {
        let s = self.session.lock().expect("session lock");
        s.as_ref().filter(|a| a.id == id)?;
        Some(f(&mut self.input.lock().expect("input lock")))
    }

    /// Mid-session: let go of held keys and buttons (lock keys stay as the phone set them).
    pub fn release_input(&self) {
        self.input.lock().expect("input lock").release_all();
    }

    /// A session is over: release everything and undo Caps/Num/Scroll Lock left toggled.
    pub fn end_session_input(&self) {
        self.input.lock().expect("input lock").end_session();
    }
}

/// Fixed-window per-IP limiter for incoming connection attempts (direct UDP only; relayed
/// connections are filtered by EndpointId instead).
#[derive(Default)]
pub struct RateLimiter {
    by_ip: HashMap<IpAddr, (Instant, u32)>,
}

impl RateLimiter {
    pub const WINDOW: Duration = Duration::from_secs(60);
    pub const MAX_PER_WINDOW: u32 = 30;
    const MAX_ENTRIES: usize = 4096;

    /// Record an attempt; returns false if the IP is over its budget.
    pub fn allow(&mut self, ip: IpAddr, now: Instant) -> bool {
        if self.by_ip.len() >= Self::MAX_ENTRIES {
            self.by_ip
                .retain(|_, (start, _)| now.duration_since(*start) < Self::WINDOW);
            if self.by_ip.len() >= Self::MAX_ENTRIES {
                // under a flood from many IPs: refuse new ones rather than grow unbounded
                return self.by_ip.contains_key(&ip) && self.bump(ip, now);
            }
        }
        self.bump(ip, now)
    }

    fn bump(&mut self, ip: IpAddr, now: Instant) -> bool {
        let e = self.by_ip.entry(ip).or_insert((now, 0));
        if now.duration_since(e.0) >= Self::WINDOW {
            *e = (now, 0);
        }
        e.1 += 1;
        e.1 <= Self::MAX_PER_WINDOW
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limiter() {
        let mut l = RateLimiter::default();
        let ip: IpAddr = "203.0.113.5".parse().unwrap();
        let other: IpAddr = "203.0.113.6".parse().unwrap();
        let now = Instant::now();
        for _ in 0..RateLimiter::MAX_PER_WINDOW {
            assert!(l.allow(ip, now));
        }
        assert!(!l.allow(ip, now));
        assert!(l.allow(other, now), "independent per IP");
        assert!(l.allow(ip, now + RateLimiter::WINDOW), "window resets");
    }
}
