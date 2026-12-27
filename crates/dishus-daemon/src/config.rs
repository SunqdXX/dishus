//! `config.toml`. Every field has a default, so the daemon works with no config at all.

use serde::{Deserialize, Serialize};

use anyhow::{Context, Result, bail};
use dishus_proto::{DEFAULT_EXPIRY_DAYS, MAX_EXPIRY_DAYS, valid_name};

use crate::paths::{Paths, read_private, write_private};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Name shown on the phone. Defaults to the hostname.
    pub pc_name: String,
    /// Relay servers. Empty = iroh's public default relays.
    /// Example: `relays = ["https://relay.example.org/"]`.
    pub relays: Vec<String>,
    /// Disable relays entirely (direct / LAN connections only).
    pub disable_relays: bool,
    /// Lifetime of a new pairing, days (1..=180).
    pub expiry_days: u16,
    /// Pairing window length, seconds (10..=60; the spec caps the token TTL at 60 s).
    pub pairing_ttl_secs: u64,
    /// Fixed UDP port for direct connections (0 = random). Not a listening TCP port; QUIC only
    /// answers peers that pass the allowlist gate. Set it only if you forward it on your router.
    pub udp_port: u16,
    pub video: VideoConfig,
    pub files: FilesConfig,
    pub ssh: SshConfig,
    pub updates: UpdatesConfig,
}

/// The phone's SSH terminal (see `ssh.rs`). Off by default: a shell can do far more than a
/// screen and a keyboard. Restart the daemon after a change.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct SshConfig {
    /// Let paired phones reach this PC's own SSH server, which still asks for the PC's login.
    pub enabled: bool,
    /// Where that server listens, on 127.0.0.1.
    pub port: u16,
}

impl Default for SshConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 22,
        }
    }
}

/// Update check (see `updates.rs`): one request a day to GitHub's release list, a notification
/// once per new version, never a download. Restart the daemon after a change.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct UpdatesConfig {
    /// Check for new releases (daily, and in `dishus doctor`). `false`: no request at all.
    pub check: bool,
    /// Also tell about pre-releases (betas).
    pub beta: bool,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        // On by default, once per version, `check = false` turns it off.
        Self {
            check: true,
            beta: false,
        }
    }
}

/// Files sent from the phone. On by default; `enabled = false` turns it off. Restart the daemon
/// after a change.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct FilesConfig {
    /// Accept files from paired phones into Downloads/DiShus. Never opened by DiShus.
    pub enabled: bool,
    /// Largest file accepted, MB (1..=1048576).
    pub max_file_mb: u64,
}

impl Default for FilesConfig {
    fn default() -> Self {
        Self {
            // On by default: only paired phones can send, files only go into
            // Downloads/DiShus, are never opened and never replace anything. `enabled = false`
            // turns it off.
            enabled: true,
            max_file_mb: 2048,
        }
    }
}

impl FilesConfig {
    pub fn max_bytes(&self) -> u64 {
        self.max_file_mb << 20
    }
}

/// Accepted `video.encoder` values.
#[cfg(not(windows))]
pub const ENCODERS: &[&str] = &["auto", "nvenc", "vaapi", "vaapi-lp", "x264", "openh264"];
/// Accepted `video.encoder` values: Media Foundation encoders by GPU maker, any GPU, or the CPU.
#[cfg(windows)]
pub const ENCODERS: &[&str] = &["auto", "nvenc", "qsv", "amf", "hardware", "software"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct VideoConfig {
    /// "auto", "nvenc", "vaapi" (either VA-API entry point), "vaapi-lp", "x264", "openh264".
    /// Windows: "auto", "nvenc", "qsv", "amf", "hardware", "software".
    pub encoder: String,
    /// Absolute ceiling for the adaptive bitrate controller (kbit/s).
    pub max_bitrate_kbps: u32,
    /// Show the cursor in the captured image.
    pub show_cursor: bool,
}

impl Default for VideoConfig {
    fn default() -> Self {
        Self {
            encoder: "auto".into(),
            max_bitrate_kbps: 20_000,
            show_cursor: true,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            pc_name: hostname(),
            relays: Vec::new(),
            disable_relays: false,
            expiry_days: DEFAULT_EXPIRY_DAYS,
            pairing_ttl_secs: 60,
            udp_port: 0,
            video: VideoConfig::default(),
            files: FilesConfig::default(),
            ssh: SshConfig::default(),
            updates: UpdatesConfig::default(),
        }
    }
}

/// The computer name (what Windows shows in Settings → System → About).
#[cfg(windows)]
pub fn hostname() -> String {
    let raw = std::env::var("COMPUTERNAME").unwrap_or_default();
    let mut s: String = raw.chars().filter(|c| !c.is_control()).take(64).collect();
    if s.is_empty() || !valid_name(&s) {
        s = "Windows PC".into();
    }
    s
}

#[cfg(not(windows))]
pub fn hostname() -> String {
    let raw = std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| valid_name(s))
        .unwrap_or_else(|| {
            rustix::system::uname()
                .nodename()
                .to_string_lossy()
                .into_owned()
        });
    let mut s: String = raw.chars().filter(|c| !c.is_control()).take(64).collect();
    if s.is_empty() {
        s = "Linux PC".into();
    }
    s
}

impl Config {
    pub fn validate(&self) -> Result<()> {
        if !valid_name(&self.pc_name) {
            bail!("pc_name must be 1..=64 printable characters");
        }
        if !(1..=MAX_EXPIRY_DAYS).contains(&self.expiry_days) {
            bail!("expiry_days must be within 1..={MAX_EXPIRY_DAYS}");
        }
        if !(10..=60).contains(&self.pairing_ttl_secs) {
            bail!("pairing_ttl_secs must be within 10..=60");
        }
        for r in &self.relays {
            let u: iroh::RelayUrl = r.parse().with_context(|| format!("bad relay url {r}"))?;
            if u.scheme() != "https" && u.scheme() != "http" {
                bail!("relay url must be http(s): {r}");
            }
        }
        if !ENCODERS.contains(&self.video.encoder.as_str()) {
            bail!("video.encoder must be one of {}", ENCODERS.join(", "));
        }
        if !(300..=200_000).contains(&self.video.max_bitrate_kbps) {
            bail!("video.max_bitrate_kbps must be within 300..=200000");
        }
        if !(1..=1_048_576).contains(&self.files.max_file_mb) {
            bail!("files.max_file_mb must be within 1..=1048576");
        }
        Ok(())
    }

    pub fn load(paths: &Paths) -> Result<Self> {
        let cfg = match read_private(&paths.config_file())? {
            Some(raw) => {
                let s = String::from_utf8(raw).context("config.toml is not UTF-8")?;
                toml::from_str(&s).context("parsing config.toml")?
            }
            None => Config::default(),
        };
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        self.validate()?;
        write_private(
            &paths.config_file(),
            toml::to_string_pretty(self)?.as_bytes(),
        )
    }

    pub fn relay_mode(&self) -> Result<iroh::RelayMode> {
        if self.disable_relays {
            return Ok(iroh::RelayMode::Disabled);
        }
        if self.relays.is_empty() {
            return Ok(iroh::RelayMode::Default);
        }
        let urls = self
            .relays
            .iter()
            .map(|r| {
                r.parse::<iroh::RelayUrl>()
                    .with_context(|| format!("bad relay url {r}"))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(iroh::RelayMode::custom(urls))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_valid() {
        Config::default().validate().unwrap();
    }

    #[test]
    fn file_send_is_on_unless_turned_off() {
        assert!(Config::default().files.enabled, "on by default");
        assert_eq!(Config::default().files.max_bytes(), 2048 << 20);
        let c: Config = toml::from_str("[files]\nenabled = false\n").unwrap();
        assert!(!c.files.enabled);
        let c: Config = toml::from_str("[files]\nmax_file_mb = 10\n").unwrap();
        assert!(
            c.files.enabled,
            "a [files] section without `enabled` keeps the default"
        );
        assert_eq!(c.files.max_bytes(), 10 << 20);
        let c: Config = toml::from_str("[files]\nmax_file_mb = 0\n").unwrap();
        assert!(c.validate().is_err());
    }

    #[test]
    fn ssh_is_off_unless_turned_on() {
        assert!(!Config::default().ssh.enabled);
        let c: Config = toml::from_str("[ssh]\nport = 2222\n").unwrap();
        assert!(!c.ssh.enabled, "a port alone does not turn it on");
        let c: Config = toml::from_str("[ssh]\nenabled = true\n").unwrap();
        assert!(c.ssh.enabled && c.ssh.port == 22);
    }

    #[test]
    fn update_check_is_on_unless_turned_off() {
        let d = Config::default().updates;
        assert!(d.check && !d.beta);
        let c: Config = toml::from_str("[updates]\ncheck = false\n").unwrap();
        assert!(!c.updates.check && !c.updates.beta);
        let c: Config = toml::from_str("[updates]\nbeta = true\n").unwrap();
        assert!(c.updates.check && c.updates.beta);
        assert!(toml::from_str::<Config>("[updates]\nnotify = true\n").is_err());
    }

    #[test]
    fn load_save() {
        let t = tempfile::tempdir().unwrap();
        let p = Paths::under(t.path());
        assert_eq!(Config::load(&p).unwrap(), Config::default());
        let c = Config {
            relays: vec!["https://relay.example.org/".into()],
            expiry_days: 60,
            ..Default::default()
        };
        c.save(&p).unwrap();
        assert_eq!(Config::load(&p).unwrap(), c);
        assert!(matches!(
            c.relay_mode().unwrap(),
            iroh::RelayMode::Custom(_)
        ));
    }

    #[test]
    fn rejects_bad() {
        let c = Config {
            expiry_days: MAX_EXPIRY_DAYS + 1,
            ..Default::default()
        };
        assert!(c.validate().is_err());
        let c = Config {
            relays: vec!["ftp://x".into()],
            ..Default::default()
        };
        assert!(c.validate().is_err());
        assert!(toml::from_str::<Config>("bogus_key = 1").is_err());
        let c = Config {
            pairing_ttl_secs: 61,
            ..Default::default()
        };
        assert!(
            c.validate().is_err(),
            "pairing token TTL must not exceed 60 s"
        );
    }
}
