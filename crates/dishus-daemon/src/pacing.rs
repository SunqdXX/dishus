//! Video sender pacing: how much may be queued on the link, the link's base round trip, and
//! the resolution ladder. Pure logic, driven by the session's 500 ms tick and its frames.
//!
//! Why: on a link slower than the stream, dropping an encoded P-frame breaks the reference
//! chain and costs a keyframe, about 60x the size of a P-frame at 1440p. The sender used to do
//! exactly that, and on a 3 Mbit/s link sent 14 to 17 Mbit/s of keyframes with the picture
//! frozen for most of the time (see docs/PLAN.md, "Stream quality, 2026-12"). Now the queue is
//! measured in bytes against what the link delivers, the controller lowers fps and bitrate
//! first, and the picture size steps down (never below 720p) only after that.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Frames queued on the link (sent, not yet acknowledged) may hold this many bytes before the
/// link counts as congested: what the target bitrate sends in one base round trip plus 150 ms,
/// plus room for one keyframe.
pub fn soft_budget(kbps: u32, base_rtt: Duration, last_key: u64) -> u64 {
    let ms = base_rtt.as_millis() as u64 + 150;
    u64::from(kbps) * ms / 8 + last_key
}

/// Above this, new frames are dropped (and a keyframe follows once there is room again): about
/// one second of video plus two keyframes, and never less than 256 KiB.
pub fn hard_budget(kbps: u32, last_key: u64) -> u64 {
    (u64::from(kbps) * 1000 / 8 + 2 * last_key).max(256 * 1024)
}

/// The link's round trip without our own queue: the lowest RTT of the last 10 s. The measured
/// RTT includes the queue we build, so sizing the queue from it grows both without end (seen:
/// 80 ms link, 3.2 s RTT).
#[derive(Debug, Default)]
pub struct BaseRtt {
    samples: VecDeque<(Instant, Duration)>,
}

const BASE_RTT_WINDOW: Duration = Duration::from_secs(10);

impl BaseRtt {
    pub fn push(&mut self, now: Instant, rtt: Duration) {
        if rtt.is_zero() {
            return;
        }
        while self
            .samples
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) > BASE_RTT_WINDOW)
        {
            self.samples.pop_front();
        }
        self.samples.push_back((now, rtt));
    }

    /// 100 ms until there is a sample.
    pub fn get(&self) -> Duration {
        self.samples
            .iter()
            .map(|(_, r)| *r)
            .min()
            .unwrap_or(Duration::from_millis(100))
    }
}

/// Lowest bitrate (kbit/s) at which a picture this tall still looks decent for a desktop.
/// Below it for a while, the ladder steps down a size.
pub fn min_kbps_for(height: u32) -> u32 {
    if height >= 1440 {
        2500
    } else if height >= 1080 {
        1500
    } else {
        700
    }
}

/// The smallest picture the ladder goes to (a source smaller than this stays as it is).
pub const FLOOR_HEIGHT: u32 = 720;

/// Ticks (500 ms) below the size's minimum bitrate, with fps already lowered, before stepping
/// down: 5 s, longer than the queue takes to drain after a sudden drop (lab: 3 to 4 s).
const DOWN_AFTER: u32 = 10;
/// Clean ticks before trying the next size up: 8 s, doubling each time that size fails again
/// soon (within [`UP_FAILED_WITHIN`]), up to 2 minutes. (20 s made a phone that switched from
/// Wi-Fi to fast mobile data wait ~50 s for full size again.)
const UP_AFTER_MIN: u32 = 16;
const UP_AFTER_MAX: u32 = 240;
const UP_FAILED_WITHIN: Duration = Duration::from_secs(20);
/// No step down this soon after the stream starts: a new path (e.g. the phone just left Wi-Fi)
/// stalls for a few seconds before it carries anything, which looks like a slow link.
const START_GRACE: Duration = Duration::from_secs(8);

#[derive(Debug)]
pub struct ResLadder {
    /// Heights, largest first: the stream's full size, then 1080 and 720 when smaller.
    steps: Vec<u32>,
    idx: usize,
    low_ticks: u32,
    clean_ticks: u32,
    up_after: u32,
    last_up: Option<Instant>,
    started: Option<Instant>,
}

impl ResLadder {
    /// `top`: the height the stream has at the size the phone asked for.
    pub fn new(top: u32) -> Self {
        let mut steps = vec![top];
        steps.extend([1080, FLOOR_HEIGHT].into_iter().filter(|h| *h < top));
        Self {
            steps,
            idx: 0,
            low_ticks: 0,
            clean_ticks: 0,
            up_after: UP_AFTER_MIN,
            last_up: None,
            started: None,
        }
    }

    pub fn height(&self) -> u32 {
        self.steps[self.idx]
    }

    /// The max height to ask the pipeline for, or None at the top (the phone's own setting).
    pub fn cap(&self) -> Option<u16> {
        (self.idx > 0).then(|| u16::try_from(self.height()).unwrap_or(u16::MAX))
    }

    /// One controller tick. `fps_lowered`: fps is already as low as the controller takes it
    /// (or fixed by the phone). Returns the new height when the picture should change size.
    pub fn tick(
        &mut self,
        now: Instant,
        bitrate: u32,
        congested: bool,
        fps_lowered: bool,
    ) -> Option<u32> {
        let h = self.height();
        let started = *self.started.get_or_insert(now);
        if bitrate < min_kbps_for(h) && fps_lowered && now.duration_since(started) >= START_GRACE {
            self.low_ticks += 1;
        } else {
            self.low_ticks = 0;
        }
        if congested {
            self.clean_ticks = 0;
        } else {
            self.clean_ticks = self.clean_ticks.saturating_add(1);
        }
        if self.low_ticks >= DOWN_AFTER && self.idx + 1 < self.steps.len() {
            if self
                .last_up
                .is_some_and(|t| now.duration_since(t) < UP_FAILED_WITHIN)
            {
                self.up_after = (self.up_after * 2).min(UP_AFTER_MAX);
            }
            self.idx += 1;
            self.low_ticks = 0;
            self.clean_ticks = 0;
            return Some(self.height());
        }
        if self.idx > 0
            && self.clean_ticks >= self.up_after
            && u64::from(bitrate) * 10 >= u64::from(min_kbps_for(self.steps[self.idx - 1])) * 13
        {
            self.idx -= 1;
            self.low_ticks = 0;
            self.clean_ticks = 0;
            self.last_up = Some(now);
            return Some(self.height());
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budgets() {
        let ms = Duration::from_millis;
        // 3 Mbit/s target, 80 ms base RTT, 130 KB keyframes.
        assert_eq!(soft_budget(3000, ms(80), 130_000), 3000 * 230 / 8 + 130_000);
        assert_eq!(hard_budget(3000, 130_000), 375_000 + 260_000);
        assert_eq!(hard_budget(500, 10_000), 256 * 1024, "floor");
    }

    #[test]
    fn base_rtt_ignores_our_own_queue_and_forgets_old_links() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut b = BaseRtt::default();
        assert_eq!(b.get(), ms(100));
        b.push(t0, ms(80));
        b.push(t0 + ms(500), ms(3000)); // our queue
        assert_eq!(b.get(), ms(80));
        // the link changed (now 200 ms); after the window the old minimum is gone
        b.push(t0 + Duration::from_secs(11), ms(200));
        assert_eq!(b.get(), ms(200));
    }

    #[test]
    fn ladder_steps_down_after_fps_and_bitrate_and_never_below_720() {
        let t0 = Instant::now();
        let at = |i: u32| t0 + Duration::from_millis(500 * u64::from(i));
        let mut l = ResLadder::new(1440);
        assert_eq!(l.cap(), None);
        // low bitrate, but fps not lowered yet: stay
        for i in 0..10 {
            assert_eq!(l.tick(at(i), 1000, true, false), None);
        }
        // fps lowered too: down after 3 s
        let mut changed = None;
        for i in 10..30 {
            if let Some(h) = l.tick(at(i), 1000, true, true) {
                changed = Some((i, h));
                break;
            }
        }
        // ticks only count after START_GRACE (8 s = tick 16), then DOWN_AFTER (10) of them
        assert_eq!(changed, Some((25, 1080)));
        assert_eq!(l.cap(), Some(1080));
        for i in 16..40 {
            l.tick(at(i), 600, true, true);
        }
        assert_eq!(l.height(), 720);
        for i in 40..80 {
            assert_eq!(l.tick(at(i), 300, true, true), None, "floor is 720");
        }
    }

    #[test]
    fn ladder_steps_up_with_hysteresis_and_backs_off_after_a_failed_try() {
        let t0 = Instant::now();
        let at = |i: u32| t0 + Duration::from_millis(500 * u64::from(i));
        let mut l = ResLadder::new(1080);
        let mut i = 0;
        while l.tick(at(i), 800, true, true).is_none() {
            i += 1;
        }
        assert_eq!(l.height(), 720);
        // clean, enough bitrate for 1080 (1.3 x 1500): up after 20 s, not before
        let start = i + 1;
        let mut up = None;
        for j in start..start + 100 {
            if let Some(h) = l.tick(at(j), 2000, false, true) {
                up = Some((j - start + 1, h));
                break;
            }
        }
        assert_eq!(up, Some((UP_AFTER_MIN, 1080)));
        // 1080 fails right away: down again, and the next try waits twice as long
        let mut j = start + UP_AFTER_MIN;
        while l.tick(at(j), 800, true, true).is_none() {
            j += 1;
        }
        assert_eq!(l.height(), 720);
        let s2 = j + 1;
        let mut k = s2;
        while l.tick(at(k), 2000, false, true).is_none() {
            k += 1;
        }
        assert_eq!(k - s2 + 1, 2 * UP_AFTER_MIN);
    }

    #[test]
    fn small_sources_have_no_ladder() {
        let mut l = ResLadder::new(600);
        for i in 0..20 {
            assert_eq!(l.tick(Instant::now(), 100, true, true), None, "{i}");
        }
        assert_eq!(ResLadder::new(1080).steps, vec![1080, 720]);
        assert_eq!(ResLadder::new(2160).steps, vec![2160, 1080, 720]);
    }
}
