//! Update check on the PC: a line in `dishus doctor`, and a desktop notification once per new
//! version (at most one check a day). Nothing is downloaded or replaced: on Linux packages do
//! that, on Windows the user downloads the new installer (no self-replacing until releases are
//! signed, owner's call 2026-12-04). `[updates] check = false` stops every request.
//!
//! The only request is a GET of [`update::RELEASES_API`] with the User-Agent `DiShus/<version>`;
//! see [`dishus_proto::update`].

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use dishus_proto::update::{self, Offer, Platform};

use crate::paths::write_private;
use crate::state::AppState;

const TIMEOUT: Duration = Duration::from_secs(20);
/// After start, wait before the first check (the session and network come first).
const FIRST_DELAY: Duration = Duration::from_secs(120);
/// How often the daemon looks at the clock; a request happens only when a day has passed.
const WAKE_EVERY: Duration = Duration::from_secs(3600);
/// Remembers the last check and the last version notified about, in the state folder.
const SEEN_FILE: &str = "update-check";

/// The releases list. Debug builds (tests) may point it at a local fake server with
/// `DISHUS_UPDATE_URL`; release builds always use GitHub.
fn api_url() -> String {
    #[cfg(debug_assertions)]
    if let Some(u) = std::env::var("DISHUS_UPDATE_URL")
        .ok()
        .filter(|u| !u.is_empty())
    {
        return u;
    }
    update::RELEASES_API.to_string()
}

fn first_delay() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(ms) = std::env::var("DISHUS_UPDATE_FIRST_DELAY_MS")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        return Duration::from_millis(ms);
    }
    FIRST_DELAY
}

pub fn user_agent() -> String {
    format!("DiShus/{}", dishus_proto::VERSION)
}

/// HTTPS with the Mozilla root list built in (the same on every system), no cookies, no
/// redirects (the API answers directly).
fn client() -> Result<reqwest::Client> {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .user_agent(user_agent())
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}

/// Asks GitHub for the newest release this PC could update to.
pub async fn fetch(beta: bool) -> Result<Option<Offer>> {
    fetch_from(&api_url(), beta).await
}

/// [`fetch`] from another address (tests use a local fake server).
pub async fn fetch_from(url: &str, beta: bool) -> Result<Option<Offer>> {
    let mut resp = client()?
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .context("could not reach GitHub")?;
    let status = resp.status();
    if !status.is_success() {
        bail!("GitHub answered {status}");
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        body.extend_from_slice(&chunk);
        if body.len() > update::MAX_API_BYTES {
            bail!("GitHub's answer is too large");
        }
    }
    let text = String::from_utf8(body).context("GitHub's answer is not text")?;
    Ok(update::pick(
        &text,
        dishus_proto::VERSION,
        Platform::this_pc(),
        beta,
    )?)
}

/// What to do about a newer release, in words for this platform.
pub fn how_to_update() -> &'static str {
    if cfg!(windows) {
        "download the new DiShus-…-windows-x86_64.exe from the release page and run it"
    } else {
        "use your package manager, or the new tarball's ./install.sh"
    }
}

/// The `dishus doctor` section. Always asks GitHub (the user ran doctor on purpose) unless
/// `[updates] check = false`.
pub fn doctor_report(check: bool, beta: bool) -> String {
    let mut out = String::from("\nUpdates\n");
    if !check {
        out.push_str("  · not checked ([updates] check = false)\n");
        return out;
    }
    // doctor runs inside the daemon's async main: use a separate thread with its own runtime.
    let res = std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(anyhow::Error::from)
            .and_then(|rt| rt.block_on(fetch(beta)))
    })
    .join()
    .unwrap_or_else(|_| Err(anyhow::anyhow!("update check crashed")));
    let me = dishus_proto::VERSION;
    match res {
        Ok(None) => out.push_str(&format!(
            "  ✓ up to date ({me}{})\n",
            if beta { ", beta updates on" } else { "" }
        )),
        Ok(Some(o)) => out.push_str(&format!(
            "  ↑ DiShus {}{} is available (you have {me}): {}\n    To update: {}.\n",
            o.version,
            if o.prerelease { " (beta)" } else { "" },
            o.page_url,
            how_to_update()
        )),
        Err(e) => out.push_str(&format!("  · could not check for updates: {e:#}\n")),
    }
    out
}

/// The doctor section with this PC's `[updates]` settings. If config.toml can't be read, no
/// request is made: it may say `check = false`.
pub fn doctor_section() -> String {
    match crate::paths::Paths::from_env().and_then(|p| crate::config::Config::load(&p)) {
        Ok(cfg) => doctor_report(cfg.updates.check, cfg.updates.beta),
        Err(e) => format!("\nUpdates\n  · not checked: config.toml can't be read ({e:#})\n"),
    }
}

/// The update-check file: when the last request was made, and the last version notified.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Seen {
    pub checked: u64,
    pub notified: String,
}

impl Seen {
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            match line.split_once(' ') {
                Some(("checked", v)) => s.checked = v.trim().parse().unwrap_or(0),
                Some(("notified", v)) => s.notified = v.trim().chars().take(64).collect(),
                _ => {}
            }
        }
        s
    }

    pub fn render(&self) -> String {
        format!("checked {}\nnotified {}\n", self.checked, self.notified)
    }

    /// A day since the last request (or the clock went backwards).
    pub fn due(&self, now: u64) -> bool {
        now < self.checked || now - self.checked >= update::CHECK_EVERY_SECS
    }

    /// Once per version: a newer release than the one notified about notifies again.
    pub fn should_notify(&self, offer: &Offer) -> bool {
        self.notified != offer.version
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// One background round: check if due, notify once per new version. Returns the offer found.
pub async fn round(state: &AppState) -> Option<Offer> {
    round_from(state, &api_url()).await
}

/// [`round`] against another address (tests).
pub async fn round_from(state: &AppState, url: &str) -> Option<Offer> {
    let file = state.paths.state_dir.join(SEEN_FILE);
    let mut seen = Seen::parse(&std::fs::read_to_string(&file).unwrap_or_default());
    let now = now_secs();
    if !seen.due(now) {
        return None;
    }
    seen.checked = now;
    // Record the attempt first: a failing request is still a request, and still once a day.
    if let Err(e) = write_private(&file, seen.render().as_bytes()) {
        tracing::warn!("updates: could not save {}: {e:#}", file.display());
        return None; // never ask GitHub more than once a day, even if the file can't be written
    }
    match fetch_from(url, state.config.updates.beta).await {
        Ok(Some(o)) => {
            tracing::info!(
                "updates: DiShus {} is available (this is {}): {}",
                o.version,
                dishus_proto::VERSION,
                o.page_url
            );
            if seen.should_notify(&o) {
                state.notifier.notify(
                    &format!("DiShus {} is available", o.version),
                    &format!(
                        "You have {}. To update: {}. {}",
                        dishus_proto::VERSION,
                        how_to_update(),
                        o.page_url
                    ),
                );
                seen.notified = o.version.clone();
                if let Err(e) = write_private(&file, seen.render().as_bytes()) {
                    tracing::warn!("updates: could not save {}: {e:#}", file.display());
                }
            }
            Some(o)
        }
        Ok(None) => {
            tracing::info!("updates: up to date ({})", dishus_proto::VERSION);
            None
        }
        Err(e) => {
            tracing::info!("updates: could not check: {e:#}");
            None
        }
    }
}

/// The daily check, unless `[updates] check = false`.
pub fn spawn(state: Arc<AppState>) {
    if !state.config.updates.check {
        tracing::info!("updates: not checked ([updates] check = false)");
        return;
    }
    tokio::spawn(async move {
        tokio::time::sleep(first_delay()).await;
        loop {
            round(&state).await;
            tokio::time::sleep(WAKE_EVERY).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(v: &str) -> Offer {
        let a = update::Asset {
            name: "x".into(),
            url: "u".into(),
            size: 1,
        };
        Offer {
            version: v.into(),
            notes: String::new(),
            page_url: String::new(),
            prerelease: false,
            file: a.clone(),
            sums: a,
        }
    }

    #[test]
    fn at_most_one_check_a_day() {
        let day = update::CHECK_EVERY_SECS;
        let s = Seen {
            checked: 1_000_000,
            notified: String::new(),
        };
        assert!(!s.due(1_000_000));
        assert!(!s.due(1_000_000 + day - 1));
        assert!(s.due(1_000_000 + day));
        assert!(s.due(999_999), "clock went back");
        assert!(Seen::default().due(now_secs()), "never checked");
    }

    #[test]
    fn once_per_version() {
        let mut s = Seen::default();
        assert!(s.should_notify(&offer("1.31")));
        s.notified = "1.31".into();
        assert!(!s.should_notify(&offer("1.31")));
        assert!(s.should_notify(&offer("1.69")));
    }

    #[test]
    fn seen_file_round_trip_and_garbage() {
        let s = Seen {
            checked: 42,
            notified: "1.31".into(),
        };
        assert_eq!(Seen::parse(&s.render()), s);
        assert_eq!(Seen::parse("junk\nchecked x\n"), Seen::default());
        assert_eq!(Seen::parse(""), Seen::default());
    }

    #[test]
    fn user_agent_is_only_the_version() {
        assert_eq!(user_agent(), format!("DiShus/{}", dishus_proto::VERSION));
    }

    #[test]
    fn doctor_says_when_checking_is_off() {
        let r = doctor_report(false, false);
        assert!(r.contains("not checked ([updates] check = false)"), "{r}");
    }
}
