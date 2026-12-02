//! Adaptive bitrate / fps controller. Pure logic, driven by a 500 ms tick.
//!
//! Signals of congestion: the sender's queue went over its byte budget, it had to drop frames,
//! a frame stalled past its deadline, or QUIC saw loss or a rising RTT. Then fps comes down
//! first (adaptive mode: 60 -> 30), and the bitrate goes to what the link really delivered
//! (when our queue shows the link was the limit) or down by a fixed step. Clean ticks probe up
//! again: quickly when far below the rate where trouble last started, slowly near it. The
//! picture size is the last resort, see `crate::pacing::ResLadder`.

use std::collections::VecDeque;

use dishus_proto::Quality;

pub const TICK_MS: u64 = 500;
/// Clean ticks before adaptive fps goes back from 30 to 60: starts at 5 s and doubles every
/// time 60 fps fails, up to 30 s, so a weak link holds 30 instead of flipping every few seconds.
const UP_AFTER_MIN: u32 = 10;
const UP_AFTER_MAX: u32 = 60;
/// Clean ticks at 60 fps (30 s) after which a hiccup counts as isolated: back to the short wait.
const STABLE_AT_60: u32 = 60;
/// RTT samples (5 s) whose minimum is the link's normal RTT. A higher RTT that lasts this long
/// (moved to a relay, to mobile data) becomes the new normal.
const RTT_WINDOW: usize = 10;
/// The RTT has risen (queues are building) above twice the normal RTT plus this.
const RTT_RISE_MS: u32 = 40;
/// Packet loss counts as congestion from this many packets in a tick and over 2 % of those sent.
const LOSS_MIN_PACKETS: u64 = 3;
/// Ticks of delivered bytes used to estimate the link's rate (2 s).
const DELIVERED_WINDOW: usize = 4;
/// Clean ticks after which the rate where trouble started is forgotten (10 s).
const TROUBLE_MEMORY_TICKS: u32 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub min: u32,
    pub start: u32,
    pub max: u32,
}

pub fn bounds(q: Quality, ceiling: u32) -> Bounds {
    let (min, start, max) = match q {
        Quality::Low => (300, 1_500, 3_000),
        Quality::Medium => (500, 4_000, 8_000),
        Quality::High => (1_000, 8_000, u32::MAX),
        Quality::Auto => (500, 6_000, u32::MAX),
    };
    let max = max.min(ceiling).max(min);
    Bounds {
        min,
        start: start.min(max),
        max,
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct TickStats {
    /// Frames dropped because the queue was over its hard budget (each one costs a keyframe).
    pub dropped: u32,
    pub stalled: u32,
    /// Frames not sent while waiting for a keyframe (stats log only).
    pub skipped: u32,
    /// The queue went over its soft budget during the tick.
    pub over_budget: bool,
    /// Largest queue (bytes sent, not yet acknowledged) seen during the tick, and the budgets.
    pub queue_peak: u64,
    pub queue_soft: u64,
    /// Bytes of frames the phone acknowledged during the tick.
    pub delivered_bytes: u64,
    /// Frames handed to the network (for the stats log; not a congestion signal).
    pub sent: u32,
    /// Bytes of those frames (stats log only).
    pub bytes: u64,
    pub keys_sent: u32,
    pub key_requests: u32,
    /// Selected path's RTT (0 = unknown), QUIC packets sent and lost (MTU probes excluded).
    pub rtt_ms: u32,
    pub sent_packets: u64,
    pub lost_packets: u64,
    /// Capture to hand-off to the network of the sent frames, summed and worst (µs; Linux
    /// only, stats log only).
    pub age_sum_us: u64,
    pub age_max_us: u64,
}

#[derive(Debug)]
pub struct Abr {
    b: Bounds,
    pub bitrate: u32,
    /// None = fixed fps chosen by the phone
    adaptive_fps: bool,
    pub fps: u8,
    good_ticks: u32,
    /// Clean ticks needed before 30 -> 60 (see [`UP_AFTER_MIN`]).
    up_after: u32,
    rtts: VecDeque<u32>,
    /// The last tick saw congestion (for [`Abr::pressure`]).
    congested: bool,
    /// Delivered bytes of the last few ticks, with whether the queue was backed up then.
    delivered: VecDeque<(u64, bool)>,
    /// Bitrate at which the last congestion started; probing slows down near it.
    trouble_at: Option<u32>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub bitrate: Option<u32>,
    pub fps: Option<u8>,
}

impl Abr {
    /// `fps == 0` means adaptive.
    pub fn new(b: Bounds, fps: u8) -> Self {
        let adaptive_fps = fps == 0;
        Self {
            b,
            bitrate: b.start,
            adaptive_fps,
            fps: if adaptive_fps { 30 } else { fps },
            good_ticks: 0,
            up_after: UP_AFTER_MIN,
            rtts: VecDeque::with_capacity(RTT_WINDOW),
            congested: false,
            delivered: VecDeque::with_capacity(DELIVERED_WINDOW),
            trouble_at: None,
        }
    }

    /// The last tick saw congestion.
    pub fn congested(&self) -> bool {
        self.congested
    }

    /// fps is as low as this controller takes it (or the phone fixed it).
    pub fn fps_lowered(&self) -> bool {
        !self.adaptive_fps || self.fps <= 30
    }

    /// What the link delivered (kbit/s) over the last ticks, if the queue was backed up during
    /// all of them (otherwise it only shows what we had to send).
    fn link_rate(&self) -> Option<u32> {
        if self.delivered.len() < 2 || !self.delivered.iter().all(|(_, backed)| *backed) {
            return None;
        }
        let bytes: u64 = self.delivered.iter().map(|(b, _)| b).sum();
        let ms = self.delivered.len() as u64 * TICK_MS;
        u32::try_from(bytes * 8 / ms).ok()
    }

    /// How the link looked at the last tick, for the audio sender.
    pub fn pressure(&self) -> crate::audio::Pressure {
        use crate::audio::Pressure;
        match (self.congested, self.bitrate <= self.b.min) {
            (false, _) => Pressure::Clean,
            (true, false) => Pressure::Congested,
            (true, true) => Pressure::Starved,
        }
    }

    pub fn tick(&mut self, s: TickStats) -> Change {
        let (old_br, old_fps) = (self.bitrate, self.fps);
        let backed_up = s.over_budget || s.dropped > 0 || s.stalled > 0;
        let congested = backed_up || self.link_congested(&s);
        self.congested = congested;
        if self.delivered.len() == DELIVERED_WINDOW {
            self.delivered.pop_front();
        }
        self.delivered.push_back((s.delivered_bytes, backed_up));
        if congested {
            let mut fps_cut = false;
            if self.adaptive_fps && self.fps == 60 {
                fps_cut = true;
                self.fps = 30;
                // A long clean stretch at 60 first: an isolated hiccup, keep the short wait.
                self.up_after = if self.good_ticks >= self.up_after + STABLE_AT_60 {
                    UP_AFTER_MIN
                } else {
                    (self.up_after * 2).min(UP_AFTER_MAX)
                };
            }
            // Remember where trouble started, not every step down from there.
            if self.good_ticks > 0 || self.trouble_at.is_none() {
                self.trouble_at = Some(self.bitrate);
            }
            self.good_ticks = 0;
            let br = u64::from(self.bitrate);
            let next = match self.link_rate() {
                // Already below what the link delivers: the queue is draining, hold.
                Some(link) if br * 10 <= u64::from(link) * 9 => br,
                // The link was the limit: aim a bit below what it delivered, at most halving.
                Some(link) => (u64::from(link) * 85 / 100).clamp(br / 2, br * 9 / 10),
                // Fewer frames already lower the rate: a gentle step.
                None if fps_cut => br * 9 / 10,
                None => br * 7 / 10,
            };
            self.bitrate = (next as u32).max(self.b.min);
        } else {
            self.good_ticks = self.good_ticks.saturating_add(1);
            // Probe up once a second: +15 % while well below the rate where trouble last
            // started, +4 % from 90 % of it on (hysteresis: the rate that just failed is
            // approached slowly). After 10 s clean the link may have changed: forget it.
            if self.good_ticks >= TROUBLE_MEMORY_TICKS {
                self.trouble_at = None;
            }
            if self.good_ticks >= 2 && self.good_ticks.is_multiple_of(2) {
                let careful = self
                    .trouble_at
                    .is_some_and(|t| u64::from(self.bitrate) * 10 >= u64::from(t) * 9);
                let step = if careful { 104 } else { 115 };
                self.bitrate = ((self.bitrate as u64 * step / 100) as u32).min(self.b.max);
            }
            if self.adaptive_fps
                && self.fps < 60
                && self.good_ticks >= self.up_after
                && self.bitrate as u64 * 2 >= self.b.max.min(20_000) as u64
            {
                self.fps = 60;
            }
        }
        Change {
            bitrate: (self.bitrate != old_br).then_some(self.bitrate),
            fps: (self.fps != old_fps).then_some(self.fps),
        }
    }

    /// QUIC sees trouble before frames back up: lost packets, or an RTT well above normal.
    fn link_congested(&mut self, s: &TickStats) -> bool {
        let lossy = s.lost_packets >= LOSS_MIN_PACKETS && s.lost_packets * 50 > s.sent_packets;
        let normal = self.rtts.iter().min().copied();
        let risen = s.rtt_ms > 0 && normal.is_some_and(|n| s.rtt_ms > n * 2 + RTT_RISE_MS);
        if s.rtt_ms > 0 {
            if self.rtts.len() == RTT_WINDOW {
                self.rtts.pop_front();
            }
            self.rtts.push_back(s.rtt_ms);
        }
        lossy || risen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backs_off_and_recovers() {
        let mut a = Abr::new(bounds(Quality::Auto, 20_000), 0);
        assert_eq!((a.bitrate, a.fps), (6_000, 30));
        let c = a.tick(TickStats {
            dropped: 2,
            ..Default::default()
        });
        assert_eq!(c.bitrate, Some(4_200));
        for _ in 0..20 {
            a.tick(TickStats {
                dropped: 5,
                ..Default::default()
            });
        }
        assert_eq!(a.bitrate, 500, "floors at min");
        for _ in 0..200 {
            a.tick(TickStats::default());
        }
        assert_eq!(a.bitrate, 20_000, "caps at max");
        assert_eq!(a.fps, 60, "adaptive fps climbs to 60 when clean");
        let c = a.tick(TickStats {
            stalled: 1,
            ..Default::default()
        });
        assert_eq!(c.fps, Some(30), "drops to 30 on trouble");
    }

    /// Mobile data: ~6 s clean, then a congested tick, over and over. 60 fps must not come
    /// back every cycle (it flipped 30 <-> 60 every few seconds on a real phone).
    #[test]
    fn adaptive_fps_does_not_flap() {
        let mut a = Abr::new(bounds(Quality::Medium, 20_000), 0);
        let mut changes = 0;
        for _ in 0..10 {
            for _ in 0..12 {
                changes += usize::from(a.tick(TickStats::default()).fps.is_some());
            }
            changes += usize::from(
                a.tick(TickStats {
                    dropped: 1,
                    ..Default::default()
                })
                .fps
                .is_some(),
            );
        }
        assert!(changes <= 2, "{changes} fps changes in 10 cycles");
        assert_eq!(a.fps, 30);
        // A link that stays clean long enough still gets 60 back...
        for _ in 0..UP_AFTER_MAX {
            a.tick(TickStats::default());
        }
        assert_eq!(a.fps, 60);
        // ...and after a long clean stretch at 60, one hiccup only costs the short wait again.
        for _ in 0..STABLE_AT_60 {
            a.tick(TickStats::default());
        }
        a.tick(TickStats {
            dropped: 1,
            ..Default::default()
        });
        for _ in 0..UP_AFTER_MIN {
            a.tick(TickStats::default());
        }
        assert_eq!(a.fps, 60);
    }

    fn net(rtt_ms: u32, sent_packets: u64, lost_packets: u64) -> TickStats {
        TickStats {
            rtt_ms,
            sent_packets,
            lost_packets,
            ..Default::default()
        }
    }

    #[test]
    fn backs_off_on_packet_loss() {
        let fresh = || Abr::new(bounds(Quality::Medium, 20_000), 0);
        let mut a = fresh();
        a.tick(net(40, 1000, 2));
        assert!(!a.congested(), "2 lost packets: noise");
        let mut a = fresh();
        a.tick(net(40, 1000, 15));
        assert!(!a.congested(), "1.5 %: below threshold");
        let mut a = fresh();
        assert_eq!(
            a.tick(net(40, 1000, 30)).bitrate,
            Some(2_800),
            "3 % lost: back off"
        );
    }

    #[test]
    fn backs_off_on_rtt_rise_and_adapts_to_a_new_normal() {
        let mut a = Abr::new(bounds(Quality::Medium, 20_000), 0);
        for _ in 0..RTT_WINDOW {
            a.tick(net(40, 100, 0));
        }
        let br = a.bitrate;
        a.tick(net(100, 100, 0));
        assert!(a.bitrate >= br, "100 ms is under 2 x 40 + 40: no back-off");
        let br = a.bitrate;
        a.tick(net(150, 100, 0));
        assert!(a.bitrate < br, "150 ms: back off");
        // Moved to a slower path for good: after one window 150 ms is the normal RTT.
        for _ in 0..RTT_WINDOW {
            a.tick(net(150, 100, 0));
        }
        let br = a.bitrate;
        for _ in 0..4 {
            a.tick(net(150, 100, 0));
        }
        assert!(a.bitrate >= br, "no more back-offs at a steady 150 ms");
    }

    #[test]
    fn pressure_for_audio() {
        use crate::audio::Pressure;
        let mut a = Abr::new(bounds(Quality::Medium, 20_000), 0);
        a.tick(TickStats::default());
        assert_eq!(a.pressure(), Pressure::Clean);
        let drop1 = TickStats {
            dropped: 1,
            ..Default::default()
        };
        a.tick(drop1);
        assert_eq!(a.pressure(), Pressure::Congested);
        for _ in 0..20 {
            a.tick(drop1);
        }
        assert_eq!(a.pressure(), Pressure::Starved, "video at its floor");
        a.tick(TickStats::default());
        assert_eq!(a.pressure(), Pressure::Clean);
    }

    #[test]
    fn fixed_fps_never_changes() {
        let mut a = Abr::new(bounds(Quality::High, 20_000), 45);
        for _ in 0..100 {
            assert_eq!(a.tick(TickStats::default()).fps, None);
        }
        assert_eq!(
            a.tick(TickStats {
                dropped: 1,
                ..Default::default()
            })
            .fps,
            None
        );
        assert_eq!(a.fps, 45);
    }

    #[test]
    fn bounds_respect_ceiling() {
        let b = bounds(Quality::High, 2_000);
        assert_eq!(
            b,
            Bounds {
                min: 1_000,
                start: 2_000,
                max: 2_000
            }
        );
        let b = bounds(Quality::Low, 100);
        assert!(b.max >= b.min);
    }

    /// A 3 Mbit/s link under a 6 Mbit/s stream: the queue backs up and the controller goes to
    /// what the link delivered, in one or two steps (not 30 % at a time down to the floor).
    #[test]
    fn backs_off_to_what_the_link_delivered() {
        let mut a = Abr::new(bounds(Quality::Auto, 20_000), 0);
        let backed = TickStats {
            over_budget: true,
            delivered_bytes: 3_000 * TICK_MS / 8, // 3000 kbit/s for one tick
            ..Default::default()
        };
        for _ in 0..3 {
            a.tick(backed);
        }
        assert!(
            (2_300..=2_700).contains(&a.bitrate),
            "{} kbps after 1.5 s at a 3 Mbit/s link",
            a.bitrate
        );
        // Clean again: up quickly at first, slowly near where trouble started.
        let at = a.bitrate;
        for _ in 0..TROUBLE_MEMORY_TICKS - 1 {
            a.tick(TickStats::default());
        }
        assert!(a.bitrate > at, "probes up");
        assert!(
            a.bitrate < 7_000,
            "{} kbps: near where trouble started (6000), not past it",
            a.bitrate
        );
    }
}
