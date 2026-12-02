//! Log noise from the internet, summarised instead of printed line by line.
//!
//! iroh warns "Ignoring connection: accepting failed: ... authentication failed" for every first
//! QUIC packet that fails its integrity check: before TLS and before the pairing gate, nothing is
//! kept. With a fixed UDP port and port mapping that is ~30 lines an hour of scanner traffic
//! (docs/PLAN.md, "Unexplained log noise"). They are counted here and logged as one line per hour,
//! so a spike still shows.

use std::{
    fmt::Write as _,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use tracing::{Event, Level, Subscriber, field::Visit};
use tracing_subscriber::layer::{Context, Layer};

static DROPPED: AtomicU64 = AtomicU64::new(0);

/// How often the count is logged (when it isn't zero). `DISHUS_NOISE_SUMMARY_SECS` overrides it
/// (tests only).
pub const SUMMARY_EVERY: Duration = Duration::from_secs(3600);

/// Layer that swallows the unauthenticated-packet warning and counts it.
pub struct AuthNoise;

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.0, "{value:?}");
        }
    }
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "message" {
            self.0.push_str(value);
        }
    }
}

fn is_noise(event: &Event<'_>) -> bool {
    let m = event.metadata();
    if *m.level() != Level::WARN
        || !(m.target().starts_with("iroh") || m.target().starts_with("noq"))
    {
        return false;
    }
    let mut msg = Message(String::new());
    event.record(&mut msg);
    msg.0.contains("accepting failed") && msg.0.contains("authentication failed")
}

impl<S: Subscriber> Layer<S> for AuthNoise {
    fn event_enabled(&self, event: &Event<'_>, _: Context<'_, S>) -> bool {
        if is_noise(event) {
            DROPPED.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        true
    }
}

/// Takes the count so far (and resets it).
pub fn take() -> u64 {
    DROPPED.swap(0, Ordering::Relaxed)
}

/// Logs the count once per [`SUMMARY_EVERY`] while the daemon runs.
pub fn spawn_summary() {
    let period = std::env::var("DISHUS_NOISE_SUMMARY_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .map_or(SUMMARY_EVERY, Duration::from_secs);
    tokio::spawn(async move {
        let mut every = tokio::time::interval(period);
        every.tick().await;
        loop {
            every.tick().await;
            let n = take();
            if n > 0 {
                tracing::info!(
                    "{n} unauthenticated packets dropped in the last {} min (connection attempts \
                     that failed QUIC's first-packet check; nothing was accepted)",
                    period.as_secs() / 60
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tracing_subscriber::prelude::*;

    /// Collects what reaches the output.
    #[derive(Clone, Default)]
    struct Seen(Arc<Mutex<Vec<String>>>);
    impl<S: Subscriber> Layer<S> for Seen {
        fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
            let mut m = Message(String::new());
            event.record(&mut m);
            self.0.lock().unwrap().push(m.0);
        }
    }

    #[test]
    fn counts_the_noise_and_lets_everything_else_through() {
        let seen = Seen::default();
        let sub = tracing_subscriber::registry()
            .with(AuthNoise)
            .with(seen.clone());
        take();
        tracing::subscriber::with_default(sub, || {
            for _ in 0..3 {
                tracing::warn!(target: "iroh::protocol", "Ignoring connection: accepting failed: detected an error with protocol compliance that was not covered by more specific error codes: authentication failed");
            }
            // Same words, other level or target, or another failure: kept.
            tracing::info!(target: "iroh::protocol", "accepting failed: authentication failed");
            tracing::warn!(target: "dishus", "accepting failed: authentication failed");
            tracing::warn!(target: "iroh::protocol", "Ignoring connection: accepting failed: timed out");
        });
        assert_eq!(take(), 3);
        assert_eq!(take(), 0, "take resets");
        let lines = seen.0.lock().unwrap();
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines.iter().all(|l| !l.contains("compliance")));
    }
}
