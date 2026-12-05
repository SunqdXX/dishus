//! xdg-desktop-portal ScreenCast → PipeWire. The first (interactive) run stores a restore token
//! (`persist_mode = until revoked`); later runs pass it back so no dialog is shown.
//!
//! Some portals (xdg-desktop-portal-hyprland) share one monitor per request. Then
//! `dishus setup-capture` asks again for each monitor not yet shared and keeps one token per
//! request (`<token file>.2`, `.3`, ...); later runs restore all of them.

use std::os::fd::OwnedFd;

use anyhow::{Context, anyhow};
use ashpd::desktop::{
    PersistMode, Session,
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
};

use dishus_proto::MonitorInfo;

use super::{WorkerOptions, pipeline::Source};
use crate::paths::{read_private, write_private};

pub enum PortalError {
    /// No portal / no ScreenCast interface / no monitor support: try another backend.
    Unavailable(String),
    Other(anyhow::Error),
}

impl From<ashpd::Error> for PortalError {
    fn from(e: ashpd::Error) -> Self {
        PortalError::Other(anyhow!("portal: {e}"))
    }
}

struct PwStream {
    /// Which portal request (`PortalSession::parts`) the stream belongs to.
    part: usize,
    node: u32,
    info: MonitorInfo,
    /// Position and size on the desktop, when the portal says.
    rect: Option<crate::layout::Rect>,
}

/// One granted portal request.
struct Part {
    session: Option<Session<Screencast>>,
    fd: OwnedFd,
}

impl Drop for Part {
    fn drop(&mut self) {
        if let Some(s) = self.session.take()
            && let Ok(rt) = tokio::runtime::Handle::try_current()
        {
            rt.spawn(async move {
                let _ = s.close().await;
            });
        }
    }
}

pub struct PortalSession {
    /// Whether the portal returned a restore token and it was saved (so later sessions can
    /// start capture without anyone at the PC).
    pub token_stored: bool,
    parts: Vec<Part>,
    streams: Vec<PwStream>,
}

/// `XDG_CURRENT_DESKTOP` as the systemd user manager sees it *now*. The daemon starts at login,
/// often before the desktop exports its environment, so its own copy is usually empty.
async fn current_desktop() -> Option<String> {
    async fn from_manager() -> Option<String> {
        let conn = zbus::Connection::session().await.ok()?;
        let reply = conn
            .call_method(
                Some("org.freedesktop.systemd1"),
                "/org/freedesktop/systemd1",
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &("org.freedesktop.systemd1.Manager", "Environment"),
            )
            .await
            .ok()?;
        let v: zbus::OwnedVariant = reply.body().deserialize().ok()?;
        let env: Vec<String> = v.try_into().ok()?;
        env.into_iter()
            .find_map(|e| e.strip_prefix("XDG_CURRENT_DESKTOP=").map(str::to_owned))
    }
    let raw = match tokio::time::timeout(std::time::Duration::from_secs(2), from_manager()).await {
        Ok(Some(d)) => d,
        _ => std::env::var("XDG_CURRENT_DESKTOP").ok()?,
    };
    desktop_key(&raw)
}

/// File-name-safe desktop name: `KDE`, `Hyprland`, `ubuntu_GNOME`…
fn desktop_key(raw: &str) -> Option<String> {
    let k: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(32)
        .collect();
    (!k.trim_matches('_').is_empty()).then_some(k)
}

/// One restore token per desktop: a token is only valid for the portal backend that issued it,
/// so with a single file, using KDE once made the next Hyprland session prompt again.
fn token_file_for(base: &std::path::Path, desktop: Option<&str>) -> std::path::PathBuf {
    match desktop {
        Some(d) => {
            let mut name = base.file_name().unwrap_or_default().to_os_string();
            name.push(format!("-{d}"));
            base.with_file_name(name)
        }
        None => base.to_path_buf(),
    }
}

/// Hyprland's monitors as `(x, y, w, h)` in layout (logical) pixels, from `hyprctl monitors -j`.
/// Its portal reports every monitor at 0,0, so positions come from here.
fn hyprland_layout() -> Vec<(i32, i32, u32, u32)> {
    let Ok(out) = std::process::Command::new("hyprctl")
        .args(["monitors", "-j"])
        .output()
    else {
        return Vec::new();
    };
    parse_hyprland(&out.stdout).unwrap_or_default()
}

fn parse_hyprland(json: &[u8]) -> Option<Vec<(i32, i32, u32, u32)>> {
    let v: serde_json::Value = serde_json::from_slice(json).ok()?;
    v.as_array()?
        .iter()
        .map(|m| {
            let n = |k: &str| m.get(k).and_then(serde_json::Value::as_f64);
            let (w, h, scale) = (n("width")?, n("height")?, n("scale").unwrap_or(1.0));
            // Odd transforms are rotations by 90 or 270 degrees.
            let (w, h) = if n("transform").unwrap_or(0.0) as i64 % 2 == 1 {
                (h, w)
            } else {
                (w, h)
            };
            let scale = if scale > 0.0 { scale } else { 1.0 };
            Some((
                n("x")? as i32,
                n("y")? as i32,
                (w / scale).round() as u32,
                (h / scale).round() as u32,
            ))
        })
        .collect()
}

/// The position of the one monitor of `layout` with this size; `None` if none or several.
fn place(layout: &[(i32, i32, u32, u32)], w: u32, h: u32) -> Option<(i32, i32)> {
    let mut hits = layout.iter().filter(|m| m.2 == w && m.3 == h);
    let m = hits.next()?;
    hits.next().is_none().then_some((m.0, m.1))
}

/// Token of the `n`th request (n >= 2) on portals that share one monitor per request.
fn extra_token_file(base: &std::path::Path, n: usize) -> std::path::PathBuf {
    let mut name = base.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{n}"));
    base.with_file_name(name)
}

fn read_token(path: &std::path::Path) -> Result<Option<String>, PortalError> {
    Ok(read_private(path)
        .map_err(PortalError::Other)?
        .and_then(|b| String::from_utf8(b).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && s.len() < 512))
}

/// While it exists, this file tells a cooperating screen-share picker (see
/// `packaging/hyprland/dishus-share-picker`) that the request comes from DiShus for a paired
/// phone, so it may answer "whole monitor" without showing a dialog nobody is there to click.
/// One-shot (the picker deletes it) and removed again on drop.
struct AutoshareSignal(Option<std::path::PathBuf>);

impl AutoshareSignal {
    fn raise() -> Self {
        let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) else {
            return Self(None);
        };
        let path = std::path::Path::new(&rt).join("dishus").join("autoshare");
        match write_private(&path, format!("{}\n", std::process::id()).as_bytes()) {
            Ok(()) => Self(Some(path)),
            Err(e) => {
                tracing::debug!("autoshare signal not written: {e:#}");
                Self(None)
            }
        }
    }
}

impl Drop for AutoshareSignal {
    fn drop(&mut self) {
        if let Some(p) = &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

pub async fn open(opts: &WorkerOptions, interactive: bool) -> Result<PortalSession, PortalError> {
    let desktop = current_desktop().await;
    let token_file = token_file_for(&opts.token_file, desktop.as_deref());
    // Fall back to the pre-0.1.1 single token file (it may still be this desktop's).
    let token = match read_token(&token_file)? {
        Some(t) => Some(t),
        None if token_file != opts.token_file => read_token(&opts.token_file)?,
        None => None,
    };
    tracing::debug!(
        "portal: desktop {:?}, token file {} ({})",
        desktop,
        token_file.display(),
        if token.is_some() {
            "token found"
        } else {
            "no token"
        }
    );

    let proxy = Screencast::new()
        .await
        .map_err(|e| PortalError::Unavailable(e.to_string()))?;
    let types = proxy
        .available_source_types()
        .await
        .map_err(|e| PortalError::Unavailable(e.to_string()))?;
    if !types.contains(SourceType::MONITOR) {
        return Err(PortalError::Unavailable(
            "portal cannot capture monitors".into(),
        ));
    }
    if !interactive && token.is_none() {
        return Err(PortalError::Other(anyhow!(
            "no stored screen-capture permission; at the PC run `dishus setup-capture` (or `dishus pair`)"
        )));
    }
    let cursor = match proxy.available_cursor_modes().await {
        Ok(m) if opts.show_cursor && m.contains(CursorMode::EMBEDDED) => CursorMode::EMBEDDED,
        Ok(m) if m.contains(CursorMode::HIDDEN) => CursorMode::HIDDEN,
        _ => CursorMode::EMBEDDED,
    };

    let mut all = PortalSession {
        token_stored: false,
        parts: Vec::new(),
        streams: Vec::new(),
    };
    // Only for unattended (phone-initiated) opens; `dishus setup-capture` shows the real picker.
    let hypr = (desktop.as_deref() == Some("Hyprland")).then(hyprland_layout);
    let fix = |mut g: Granted| {
        if let Some(layout) = &hypr {
            for f in &mut g.streams {
                f.pos = place(layout, f.w, f.h);
            }
        }
        g
    };
    let first = fix(request(&proxy, cursor, token.as_deref(), &token_file, !interactive).await?);
    all.token_stored = first.stored;
    all.add(first);
    if all.streams.is_empty() {
        return Err(PortalError::Other(anyhow!("portal granted no monitors")));
    }
    // More requests: the ones granted before, then (setup only) one per monitor still missing.
    let connected = crate::layout::drm_connected(std::path::Path::new("/sys/class/drm"))
        .and_then(|c| usize::try_from(c).ok())
        .unwrap_or(0)
        .min(dishus_proto::MAX_MONITORS);
    for n in 2..=dishus_proto::MAX_MONITORS {
        let file = extra_token_file(&token_file, n);
        let saved = read_token(&file)?;
        let missing = all.streams.len() < connected;
        if saved.is_none() && !(interactive && missing) {
            continue;
        }
        // A restore the portal refuses may show its picker: the signal answers it (a duplicate,
        // dropped) instead of leaving a dialog on a PC nobody is at.
        match request(&proxy, cursor, saved.as_deref(), &file, !interactive).await {
            Ok(g) => {
                let stored = g.stored;
                if all.add(fix(g)) {
                    all.token_stored &= stored;
                } else {
                    tracing::info!("portal: request {n} shares no new monitor; token dropped");
                    let _ = std::fs::remove_file(&file);
                }
            }
            // The user closed the picker, or the portal forgot the token: keep what we have.
            Err(PortalError::Other(e)) => {
                tracing::info!("portal: request {n} not granted: {e:#}");
                if saved.is_none() {
                    break;
                }
            }
            Err(e) => return Err(e),
        }
    }
    all.order();
    Ok(all)
}

/// What one portal request granted.
struct Granted {
    part: Part,
    streams: Vec<Found>,
    stored: bool,
}

/// A stream as the portal describes it.
struct Found {
    node: u32,
    w: u32,
    h: u32,
    pos: Option<(i32, i32)>,
}

async fn request(
    proxy: &Screencast,
    cursor: CursorMode,
    token: Option<&str>,
    token_file: &std::path::Path,
    autoshare: bool,
) -> Result<Granted, PortalError> {
    let session = proxy.create_session(Default::default()).await?;
    let _autoshare = autoshare.then(AutoshareSignal::raise);
    proxy
        .select_sources(
            &session,
            SelectSourcesOptions::default()
                .set_cursor_mode(cursor)
                .set_sources(SourceType::MONITOR)
                .set_multiple(true)
                .set_persist_mode(PersistMode::ExplicitlyRevoked)
                .set_restore_token(token),
        )
        .await?
        .response()?;
    let resp = proxy
        .start(&session, None, Default::default())
        .await?
        .response()?;
    let stored = match resp.restore_token() {
        Some(t) => match write_private(token_file, t.as_bytes()) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("could not store portal restore token: {e:#}");
                false
            }
        },
        None => {
            tracing::warn!(
                "portal returned no restore token; remote sessions will need someone at the PC to \
                 approve capture (enable the picker's remember / allow-restore-token option)"
            );
            false
        }
    };
    let streams = resp
        .streams()
        .iter()
        .take(dishus_proto::MAX_MONITORS)
        .map(|s| {
            let (w, h) = s
                .size()
                .map(|(w, h)| (w.max(0) as u32, h.max(0) as u32))
                .unwrap_or((0, 0));
            Found {
                node: s.pipe_wire_node_id(),
                w,
                h,
                pos: s.position(),
            }
        })
        .collect();
    let fd = proxy
        .open_pipe_wire_remote(&session, Default::default())
        .await
        .context("opening PipeWire remote")
        .map_err(PortalError::Other)?;
    Ok(Granted {
        part: Part {
            session: Some(session),
            fd,
        },
        streams,
        stored,
    })
}

impl PortalSession {
    /// Adds the monitors of `g` not shared yet (same position = same monitor). False if none.
    fn add(&mut self, g: Granted) -> bool {
        let part = self.parts.len();
        let mut added = false;
        for Found { node, w, h, pos } in g.streams {
            let rect = pos.map(|(x, y)| crate::layout::Rect { x, y, w, h });
            let dup = rect.is_some() && self.streams.iter().any(|s| s.rect == rect);
            if dup || self.streams.len() >= dishus_proto::MAX_MONITORS {
                continue;
            }
            tracing::info!("portal: monitor {w}x{h} at {pos:?}");
            self.streams.push(PwStream {
                part,
                node,
                info: MonitorInfo {
                    index: 0,
                    name: String::new(),
                    width: w,
                    height: h,
                },
                rect,
            });
            added = true;
        }
        if added {
            self.parts.push(g.part);
        }
        added
    }

    /// Left to right (then top to bottom), so "Monitor 1" stays the same monitor whichever
    /// request granted it.
    fn order(&mut self) {
        if self.streams.iter().all(|s| s.rect.is_some()) {
            self.streams
                .sort_by_key(|s| s.rect.map(|r| (r.x, r.y)).unwrap_or_default());
        }
        for (i, s) in self.streams.iter_mut().enumerate() {
            s.info.index = i as u8;
            s.info.name = format!("Monitor {}", i + 1);
        }
    }

    pub fn monitors(&self) -> Vec<MonitorInfo> {
        self.streams.iter().map(|s| s.info.clone()).collect()
    }

    /// Positions (only if the portal gave all of them) and the number of connected monitors.
    pub fn geometry(&self) -> crate::layout::Geometry {
        crate::layout::Geometry {
            rects: self
                .streams
                .iter()
                .map(|s| s.rect)
                .collect::<Option<Vec<_>>>()
                .unwrap_or_default(),
            connected: crate::layout::drm_connected(std::path::Path::new("/sys/class/drm")),
        }
    }

    /// PipeWire source for monitor `idx`, plus its height (for "don't upscale").
    pub fn source(&self, idx: u8) -> anyhow::Result<(Source, Option<(u32, u32)>)> {
        let s = self
            .streams
            .get(usize::from(idx))
            .context("no such monitor")?;
        Ok((
            Source::PipeWire {
                fd: self.parts[s.part].fd.try_clone()?,
                node: s.node,
            },
            (s.info.width > 0 && s.info.height > 0).then_some((s.info.width, s.info.height)),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Stream = (u32, u32, u32, Option<(i32, i32)>);

    fn granted(streams: &[Stream]) -> Granted {
        Granted {
            part: Part {
                session: None,
                fd: std::fs::File::open("/dev/null").unwrap().into(),
            },
            streams: streams
                .iter()
                .map(|&(node, w, h, pos)| Found { node, w, h, pos })
                .collect(),
            stored: true,
        }
    }

    /// Hyprland's portal: one monitor per request, the right one granted first.
    #[test]
    fn monitors_from_several_requests_are_merged_left_to_right() {
        let mut s = PortalSession {
            token_stored: true,
            parts: Vec::new(),
            streams: Vec::new(),
        };
        assert!(s.add(granted(&[(40, 1080, 1920, Some((2560, 0)))])));
        // the same monitor again (picked twice): nothing new, its request isn't kept
        assert!(!s.add(granted(&[(41, 1080, 1920, Some((2560, 0)))])));
        assert!(s.add(granted(&[(42, 2560, 1440, Some((0, 0)))])));
        s.order();
        let m = s.monitors();
        assert_eq!(m.len(), 2);
        assert_eq!(
            (m[0].index, m[0].name.as_str(), m[0].width),
            (0, "Monitor 1", 2560)
        );
        assert_eq!(
            (m[1].index, m[1].name.as_str(), m[1].width),
            (1, "Monitor 2", 1080)
        );
        assert_eq!(s.parts.len(), 2);
        // each monitor reads from its own request's PipeWire connection
        assert_eq!((s.streams[0].part, s.streams[0].node), (1, 42));
        assert_eq!((s.streams[1].part, s.streams[1].node), (0, 40));
        assert_eq!(s.geometry().rects.len(), 2);
        assert_eq!(
            extra_token_file(std::path::Path::new("/s/portal-restore-token-Hyprland"), 2),
            std::path::Path::new("/s/portal-restore-token-Hyprland.2")
        );
    }

    /// Without positions nothing can be matched or ordered: kept as the portal gave them.
    #[test]
    fn monitors_without_positions_are_kept_in_portal_order() {
        let mut s = PortalSession {
            token_stored: true,
            parts: Vec::new(),
            streams: Vec::new(),
        };
        assert!(s.add(granted(&[(7, 1920, 1080, None), (8, 1280, 1024, None)])));
        s.order();
        let m = s.monitors();
        assert_eq!((m[0].width, m[1].width), (1920, 1280));
        assert!(s.geometry().rects.is_empty());
    }

    /// `hyprctl monitors -j` on the owner's desk (trimmed): a 2560x1440 and a 1920x1080 turned
    /// upright on its right. The portal said 0,0 for both.
    #[test]
    fn hyprland_positions_come_from_hyprctl() {
        let json = br#"[
            {"name":"HDMI-A-1","width":1920,"height":1080,"x":2560,"y":0,"scale":1.0,"transform":3},
            {"name":"DP-3","width":2560,"height":1440,"x":0,"y":0,"scale":1.0,"transform":0}
        ]"#;
        let l = parse_hyprland(json).unwrap();
        assert_eq!(l, [(2560, 0, 1080, 1920), (0, 0, 2560, 1440)]);
        assert_eq!(place(&l, 1080, 1920), Some((2560, 0)));
        assert_eq!(place(&l, 2560, 1440), Some((0, 0)));
        assert_eq!(place(&l, 1920, 1080), None);
        // a 4K at scale 1.5 is 2560x1440 in the layout
        let scaled = br#"[{"width":3840,"height":2160,"x":-2560,"y":0,"scale":1.5,"transform":0}]"#;
        assert_eq!(parse_hyprland(scaled).unwrap(), [(-2560, 0, 2560, 1440)]);
        // two identical monitors can't be told apart by size: no position
        let twins = [(0, 0, 1920, 1080), (1920, 0, 1920, 1080)];
        assert_eq!(place(&twins, 1920, 1080), None);
        assert!(parse_hyprland(b"not json").is_none());
    }

    #[test]
    fn token_file_is_per_desktop() {
        let base = std::path::Path::new("/s/dishus/portal-restore-token");
        assert_eq!(
            token_file_for(base, Some("Hyprland")),
            std::path::Path::new("/s/dishus/portal-restore-token-Hyprland")
        );
        assert_eq!(token_file_for(base, None), base);
        assert_eq!(desktop_key("ubuntu:GNOME").as_deref(), Some("ubuntu_GNOME"));
        assert_eq!(desktop_key("KDE").as_deref(), Some("KDE"));
        assert_eq!(desktop_key("../../x").as_deref(), Some("______x"));
        assert_eq!(desktop_key(":::"), None);
        assert_eq!(desktop_key(""), None);
    }
}
