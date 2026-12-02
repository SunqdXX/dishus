//! Desktop test client — a stand-in for the phone, for development and the LAN prototype.
//!
//! ```text
//! cargo run -p dishus-core --example desktop_client -- pair 'dishus://pair?...'
//! cargo run -p dishus-core --example desktop_client -- view --seconds 20 > out.h264
//! cargo run -p dishus-core --example desktop_client -- view | ffplay -fflags nobuffer -flags low_delay -framedrop -f h264 -
//! cargo run -p dishus-core --example desktop_client -- keys 125,2   # tap Super+1
//! cargo run -p dishus-core --example desktop_client -- mouse move:200:0,right   # move, right-click
//! cargo run -p dishus-core --example desktop_client -- audio --seconds 10   # count PC audio packets
//! cargo run -p dishus-core --example desktop_client -- send-file ./photo.jpg [--as NAME] [--cancel-after BYTES]
//! ```
//!
//! State (identity + paired PC) is kept in `$DISHUS_CLIENT_DIR` (default
//! `$XDG_STATE_HOME/dishus-test-client`) encrypted with `$DISHUS_CLIENT_PASSWORD`.

use std::{
    io::Write,
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

/// Windows: files under %LOCALAPPDATA% are private to the user already; `mode` is a no-op.
#[cfg(not(unix))]
trait OpenOptionsExt {
    fn mode(&mut self, _: u32) -> &mut Self;
}
#[cfg(not(unix))]
impl OpenOptionsExt for std::fs::OpenOptions {
    fn mode(&mut self, _: u32) -> &mut Self {
        self
    }
}

use dishus_core::{
    Client, NetConfig,
    proto::{ClientMsg, MouseButton, PairingInfo, Quality, ServerMsg, StreamParams},
    vault::{self, KdfParams},
};

fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("DISHUS_CLIENT_DIR") {
        return d.into();
    }
    let base = std::env::var_os("XDG_STATE_HOME")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(".local/state"));
    base.join("dishus-test-client")
}

fn password() -> String {
    std::env::var("DISHUS_CLIENT_PASSWORD").unwrap_or_else(|_| "insecure-test-password".into())
}

fn load() -> Result<vault::VaultData> {
    let p = dir().join("vault.bin");
    match std::fs::read(&p) {
        Ok(b) => Ok(vault::open(&password(), &b)?),
        Err(_) => Ok(vault::new_identity()?),
    }
}

fn save(v: &vault::VaultData) -> Result<()> {
    let d = dir();
    std::fs::create_dir_all(&d)?;
    let blob = vault::seal(&password(), v, KdfParams::default())?;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(d.join("vault.bin"))?;
    f.write_all(&blob)?;
    Ok(())
}

fn arg_val(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("DISHUS_LOG")
                .unwrap_or_else(|_| "warn".into()),
        )
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    let mut v = load()?;
    let net = NetConfig {
        relays: arg_val(&args, "--relay").into_iter().collect(),
        disable_relays: args.iter().any(|a| a == "--no-relay"),
        local_test: false,
    };
    let client = Client::new(&v.secret_key, &net).await?;
    eprintln!("client id {}", client.endpoint_id());

    match cmd {
        "pair" => {
            let uri = args.get(1).context("usage: pair <dishus://pair?...>")?;
            let info = PairingInfo::from_uri(uri)?;
            let pc = client.pair(&info, "desktop-test-client").await?;
            eprintln!("paired with {} (expires unix {})", pc.name, pc.expires_at);
            v.pcs.retain(|p| p.endpoint_id != pc.endpoint_id);
            v.pcs.push(pc);
            save(&v)?;
        }
        "view" | "keys" | "mouse" | "renew" | "audio" | "send-file" => {
            let pc = v
                .pcs
                .last()
                .cloned()
                .context("not paired; run `pair` first")?;
            let params = StreamParams {
                monitor: arg_val(&args, "--monitor")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0),
                fps: arg_val(&args, "--fps")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0),
                quality: Quality::Auto,
                max_height: arg_val(&args, "--max-height")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0),
            };
            let t0 = Instant::now();
            let s = client.connect(&pc, "desktop-test-client", params).await?;
            eprintln!("connected in {} ms", t0.elapsed().as_millis());
            let seconds: u64 = arg_val(&args, "--seconds")
                .and_then(|s| s.parse().ok())
                .unwrap_or(3600);
            if cmd == "keys" {
                // comma separated keycodes, pressed in order then released in reverse ("chord")
                let codes: Vec<u16> = args
                    .get(1)
                    .context("usage: keys 125,2")?
                    .split(',')
                    .map(|c| c.parse())
                    .collect::<Result<_, _>>()?;
                for c in &codes {
                    s.send(ClientMsg::Key {
                        code: *c,
                        down: true,
                    })?;
                }
                tokio::time::sleep(Duration::from_millis(60)).await;
                for c in codes.iter().rev() {
                    s.send(ClientMsg::Key {
                        code: *c,
                        down: false,
                    })?;
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
                s.close().await;
                return Ok(());
            }
            if cmd == "mouse" {
                // comma separated: move:DX:DY, scroll:DY, left, right, middle (a click)
                let script = args.get(1).context("usage: mouse move:200:0,right")?;
                for step in script.split(',') {
                    let p: Vec<&str> = step.split(':').collect();
                    let button = match p[0] {
                        "left" => Some(MouseButton::Left),
                        "right" => Some(MouseButton::Right),
                        "middle" => Some(MouseButton::Middle),
                        _ => None,
                    };
                    if let Some(button) = button {
                        s.send(ClientMsg::MouseButton { button, down: true })?;
                        tokio::time::sleep(Duration::from_millis(60)).await;
                        s.send(ClientMsg::MouseButton {
                            button,
                            down: false,
                        })?;
                    } else {
                        let n = |i: usize| -> Result<i16> {
                            Ok(p.get(i).context("missing number")?.parse()?)
                        };
                        match p[0] {
                            "move" => s.send(ClientMsg::MouseMove {
                                dx: n(1)?,
                                dy: n(2)?,
                            })?,
                            "scroll" => s.send(ClientMsg::Scroll { dx: 0, dy: n(1)? })?,
                            other => bail!("unknown mouse step {other}"),
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
                s.close().await;
                return Ok(());
            }
            if cmd == "send-file" {
                let path = args.get(1).context("usage: send-file <path>")?;
                let r = send_file(&s, path, &args).await;
                s.close().await;
                client.close().await;
                return r;
            }
            if cmd == "audio" {
                let secs = arg_val(&args, "--seconds")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(10);
                return audio_stats(&s, secs).await;
            }
            if cmd == "renew" {
                s.send(ClientMsg::RenewPairing {
                    days: arg_val(&args, "--days")
                        .and_then(|d| d.parse().ok())
                        .unwrap_or(30),
                })?;
            }
            let mut out = std::io::stdout().lock();
            let deadline = Instant::now() + Duration::from_secs(seconds);
            let (mut frames, mut bytes, mut keyframes) = (0u64, 0u64, 0u64);
            let mut last_report = Instant::now();
            // Whole-run numbers for the quality lab: freezes (no frame for >= 500 ms), the
            // longest gap, and capture-to-arrival latency (PC and client on one machine share
            // CLOCK_MONOTONIC; meaningless across machines).
            let mut all = RunStats::default();
            let mut last_frame: Option<Instant> = None;
            let mut gap_max_2s = Duration::ZERO;
            let mut first_frame: Option<Duration> = None;
            loop {
                tokio::select! {
                    c = s.next_control() => match c {
                        Some(ServerMsg::Bye { reason }) => { eprintln!("bye: {reason:?}"); break; }
                        Some(m) => eprintln!("<- {m:?}"),
                        None => { eprintln!("control closed"); break; }
                    },
                    vpk = s.next_video() => {
                        let Some(p) = vpk else { break };
                        if first_frame.is_none() {
                            first_frame = Some(t0.elapsed());
                            eprintln!("first frame after {} ms (keyframe={})", t0.elapsed().as_millis(), p.header.is_keyframe());
                        }
                        frames += 1;
                        bytes += p.data.len() as u64;
                        keyframes += u64::from(p.header.is_keyframe());
                        let now = Instant::now();
                        if let Some(l) = last_frame {
                            let gap = now - l;
                            gap_max_2s = gap_max_2s.max(gap);
                            all.gap(gap);
                        }
                        last_frame = Some(now);
                        all.frame(p.data.len(), p.header.is_keyframe(), p.header.pts_us);
                        if out.write_all(&p.data).is_err() { break; }
                    }
                    _ = tokio::time::sleep_until(deadline.into()) => break,
                }
                if last_report.elapsed() >= Duration::from_secs(2) {
                    let secs = last_report.elapsed().as_secs_f64();
                    eprintln!(
                        "{:.1} fps  {:.0} kbit/s  keyframes {}  longest gap {} ms  rtt {} ms  path {}",
                        frames as f64 / secs,
                        bytes as f64 * 8.0 / 1000.0 / secs,
                        keyframes,
                        gap_max_2s.as_millis(),
                        s.rtt_ms(),
                        s.path()
                    );
                    gap_max_2s = Duration::ZERO;
                    frames = 0;
                    bytes = 0;
                    keyframes = 0;
                    last_report = Instant::now();
                }
            }
            all.print(t0.elapsed() - first_frame.unwrap_or_default());
            s.close().await;
        }
        _ => bail!(
            "usage: desktop_client pair <uri> | view [--seconds N] [--fps N] [--max-height N] [--monitor N] | keys 125,2 | mouse move:200:0,right | renew [--days N] | audio [--seconds N] | send-file <path> [--as NAME] [--cancel-after BYTES]"
        ),
    }
    client.close().await;
    Ok(())
}

/// Send one file like the app does, with progress on stderr. `--cancel-after N` cancels once
/// N bytes are out (to test that the PC cleans up).
async fn send_file(s: &dishus_core::Session, path: &str, args: &[String]) -> Result<()> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).with_context(|| format!("opening {path}"))?;
    let size = f.metadata()?.len();
    let name = match arg_val(args, "--as") {
        Some(n) => n.to_owned(),
        None => std::path::Path::new(path)
            .file_name()
            .context("no file name")?
            .to_string_lossy()
            .into_owned(),
    };
    let cancel_after: Option<u64> = arg_val(args, "--cancel-after").and_then(|v| v.parse().ok());
    // FilesInfo comes right after Welcome
    let t = Instant::now();
    while s.files().is_none() && t.elapsed() < Duration::from_secs(3) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    eprintln!("PC files: {:?}", s.files());
    let t0 = Instant::now();
    let mut up = s.send_file(&name, size).await?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut last = Instant::now();
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        up.write(&buf[..n]).await?;
        if cancel_after.is_some_and(|c| up.sent() >= c) {
            up.cancel();
            eprintln!("cancelled after {} bytes", up.sent());
            tokio::time::sleep(Duration::from_millis(300)).await;
            return Ok(());
        }
        if last.elapsed() >= Duration::from_secs(1) {
            last = Instant::now();
            eprintln!(
                "{:.0} %  {:.1} MB/s",
                up.sent() as f64 * 100.0 / size.max(1) as f64,
                up.sent() as f64 / 1e6 / t0.elapsed().as_secs_f64()
            );
        }
    }
    let saved = up.finish().await?;
    let secs = t0.elapsed().as_secs_f64();
    eprintln!(
        "saved as {saved:?}: {size} bytes in {secs:.1} s ({:.1} MB/s)",
        size as f64 / 1e6 / secs
    );
    Ok(())
}

/// Turn PC audio on for `secs` and print packet statistics (no audio is played or stored).
async fn audio_stats(s: &dishus_core::Session, secs: u64) -> Result<()> {
    if !s.audio_supported() {
        bail!("this PC's DiShus is too old for audio (session/1)");
    }
    s.send(ClientMsg::SetAudio { on: true })?;
    let t0 = Instant::now();
    let deadline = t0 + Duration::from_secs(secs);
    let (mut n, mut bytes, mut gaps, mut reordered) = (0u64, 0u64, 0u64, 0u64);
    let mut last: Option<u32> = None;
    let mut started = None;
    let mut pts = Vec::new();
    loop {
        tokio::select! {
            c = s.next_control() => match c {
                Some(dishus_proto::ServerMsg::AudioStarted { sample_rate, channels }) => {
                    started = Some(t0.elapsed());
                    eprintln!("audio started: {sample_rate} Hz, {channels} ch, after {} ms",
                        t0.elapsed().as_millis());
                }
                Some(dishus_proto::ServerMsg::Notice { message, .. }) => eprintln!("notice: {message}"),
                Some(_) => {}
                None => bail!("session closed"),
            },
            p = s.next_audio() => {
                let Some(p) = p else { bail!("session closed") };
                n += 1;
                bytes += p.data.len() as u64;
                match last {
                    Some(l) if p.header.seq <= l => reordered += 1,
                    Some(l) => gaps += u64::from(p.header.seq - l - 1),
                    None => {}
                }
                last = Some(last.map_or(p.header.seq, |l| l.max(p.header.seq)));
                pts.push(p.header.pts_us);
            }
            _ = tokio::time::sleep_until(deadline.into()) => break,
        }
    }
    s.send(ClientMsg::SetAudio { on: false })?;
    let span = started.map_or(0.0, |t| (deadline - t0 - t).as_secs_f64());
    let steps: Vec<u64> = pts.windows(2).map(|w| w[1].saturating_sub(w[0])).collect();
    let median = {
        let mut v = steps.clone();
        v.sort_unstable();
        v.get(v.len() / 2).copied().unwrap_or(0)
    };
    println!(
        "audio: {n} packets in {span:.1} s ({:.1}/s), {:.0} kbit/s payload, {gaps} missing, \
         {reordered} out of order, median pts step {} us",
        n as f64 / span.max(0.001),
        bytes as f64 * 8.0 / 1000.0 / span.max(0.001),
        median
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    s.close().await;
    Ok(())
}

/// Whole-run receiver numbers for `view` (see the quality lab in docs/PLAN.md).
#[derive(Default)]
struct RunStats {
    frames: u64,
    keyframes: u64,
    bytes: u64,
    freezes: u32,
    frozen: Duration,
    longest_gap: Duration,
    latency_ms: Vec<u32>,
}

impl RunStats {
    fn frame(&mut self, len: usize, key: bool, pts_us: u64) {
        self.frames += 1;
        self.keyframes += u64::from(key);
        self.bytes += len as u64;
        if let Some(us) = monotonic_us().and_then(|n| n.checked_sub(pts_us)) {
            self.latency_ms
                .push(u32::try_from(us / 1000).unwrap_or(u32::MAX));
        }
    }

    fn gap(&mut self, g: Duration) {
        self.longest_gap = self.longest_gap.max(g);
        if g >= Duration::from_millis(500) {
            self.freezes += 1;
            self.frozen += g;
        }
    }

    fn print(&mut self, span: Duration) {
        let secs = span.as_secs_f64().max(0.001);
        self.latency_ms.sort_unstable();
        let pct = |p: usize| {
            self.latency_ms
                .get(self.latency_ms.len().saturating_sub(1) * p / 100)
                .copied()
                .unwrap_or(0)
        };
        eprintln!(
            "SUMMARY secs={:.0} frames={} fps={:.1} keyframes={} kbps={:.0} freezes={} frozen_ms={} \
             longest_gap_ms={} latency_ms_p50={} p95={} max={}",
            secs,
            self.frames,
            self.frames as f64 / secs,
            self.keyframes,
            self.bytes as f64 * 8.0 / 1000.0 / secs,
            self.freezes,
            self.frozen.as_millis(),
            self.longest_gap.as_millis(),
            pct(50),
            pct(95),
            self.latency_ms.last().copied().unwrap_or(0)
        );
    }
}

#[cfg(target_os = "linux")]
fn monotonic_us() -> Option<u64> {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    Some(u64::try_from(t.tv_sec).ok()? * 1_000_000 + u64::try_from(t.tv_nsec).ok()? / 1000)
}

#[cfg(not(target_os = "linux"))]
fn monotonic_us() -> Option<u64> {
    None
}
