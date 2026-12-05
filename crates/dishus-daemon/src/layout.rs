//! Where the phone's pointer goes when the PC has several monitors.
//!
//! The phone sends relative moves. With one monitor they go to the PC as relative motion, as
//! always. When the positions of *all* the PC's monitors are known, the daemon keeps its own
//! pointer inside the monitor being streamed and sends absolute positions instead, so the pointer
//! can't wander onto a monitor the phone doesn't show. Rectangles are in the desktop's own
//! coordinates (logical pixels on Wayland, after scaling and rotation; virtual-desktop pixels on
//! Windows). Absolute positions are 0..=[`ABS_MAX`] across the bounding box of all monitors,
//! which is how compositors and Windows map an absolute pointer.

use serde::{Deserialize, Serialize};

pub const ABS_MAX: u16 = u16::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    fn right(&self) -> i64 {
        i64::from(self.x) + i64::from(self.w)
    }
    fn bottom(&self) -> i64 {
        i64::from(self.y) + i64::from(self.h)
    }
}

/// The smallest rectangle holding all `rects`; `None` if there are none or one is empty.
pub fn bounds(rects: &[Rect]) -> Option<Rect> {
    if rects.is_empty() || rects.iter().any(|r| r.w == 0 || r.h == 0) {
        return None;
    }
    let x = rects.iter().map(|r| i64::from(r.x)).min()?;
    let y = rects.iter().map(|r| i64::from(r.y)).min()?;
    let r = rects.iter().map(Rect::right).max()?;
    let b = rects.iter().map(Rect::bottom).max()?;
    Some(Rect {
        x: i32::try_from(x).ok()?,
        y: i32::try_from(y).ok()?,
        w: u32::try_from(r - x).ok()?,
        h: u32::try_from(b - y).ok()?,
    })
}

/// What a capture session knows about the PC's monitors.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Geometry {
    /// One per shared monitor, in the same order; empty when positions are unknown.
    pub rects: Vec<Rect>,
    /// How many monitors the PC has, when known.
    pub connected: Option<u32>,
}

impl Geometry {
    /// Absolute pointing needs every monitor's position: the desktop maps absolute positions
    /// across all of them, shared or not.
    pub fn pointer(&self, shared: usize, idx: usize) -> Option<Pointer> {
        if self.rects.len() != shared || self.connected != u32::try_from(shared).ok() {
            return None;
        }
        // Overlapping monitors mean the positions are wrong (or mirrored): don't trust them.
        let overlap = |a: &Rect, b: &Rect| {
            i64::from(a.x) < b.right()
                && i64::from(b.x) < a.right()
                && i64::from(a.y) < b.bottom()
                && i64::from(b.y) < a.bottom()
        };
        for (i, a) in self.rects.iter().enumerate() {
            if self.rects[i + 1..].iter().any(|b| overlap(a, b)) {
                return None;
            }
        }
        Pointer::new(&self.rects, idx)
    }

    /// `(shared, connected)` when the PC has monitors the capture permission doesn't cover.
    pub fn missing(&self, shared: usize) -> Option<(usize, usize)> {
        let c = usize::try_from(self.connected?).ok()?;
        (c > shared).then_some((shared, c))
    }
}

/// Monitors the kernel sees as connected and switched on (`/sys/class/drm/card*-*`), on any
/// desktop. `None` if the folder can't be read.
pub fn drm_connected(root: &std::path::Path) -> Option<u32> {
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let mut n = 0;
    for e in std::fs::read_dir(root).ok()?.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("card") || !name.contains('-') {
            continue;
        }
        let p = e.path();
        if read(p.join("status")).trim() == "connected"
            && read(p.join("enabled")).trim() == "enabled"
        {
            n += 1;
        }
    }
    Some(n)
}

/// The phone's pointer on one monitor.
#[derive(Debug, Clone, PartialEq)]
pub struct Pointer {
    area: Rect,
    all: Rect,
    x: f64,
    y: f64,
}

impl Pointer {
    /// In the middle of monitor `idx` of `monitors` (all of the PC's monitors). `None` when the
    /// geometry is unusable; the caller then stays with relative motion.
    pub fn new(monitors: &[Rect], idx: usize) -> Option<Self> {
        let all = bounds(monitors)?;
        let area = *monitors.get(idx)?;
        Some(Self {
            area,
            all,
            x: f64::from(area.x) + f64::from(area.w) / 2.0,
            y: f64::from(area.y) + f64::from(area.h) / 2.0,
        })
    }

    /// Moves by a relative step, kept inside the monitor; returns the new absolute position.
    pub fn step(&mut self, dx: i32, dy: i32) -> (u16, u16) {
        let max_x = f64::from(self.area.x) + f64::from(self.area.w) - 1.0;
        let max_y = f64::from(self.area.y) + f64::from(self.area.h) - 1.0;
        self.x = (self.x + f64::from(dx)).clamp(f64::from(self.area.x), max_x);
        self.y = (self.y + f64::from(dy)).clamp(f64::from(self.area.y), max_y);
        self.abs()
    }

    /// The current position as 0..=ABS_MAX across all monitors.
    pub fn abs(&self) -> (u16, u16) {
        let n = |p: f64, start: i32, len: u32| {
            let v = (p - f64::from(start) + 0.5) / f64::from(len) * f64::from(ABS_MAX);
            v.round().clamp(0.0, f64::from(ABS_MAX)) as u16
        };
        (
            n(self.x, self.all.x, self.all.w),
            n(self.y, self.all.y, self.all.h),
        )
    }

    /// Desktop pixel position (for tests and logs).
    pub fn pos(&self) -> (i32, i32) {
        (self.x.floor() as i32, self.y.floor() as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: u32, h: u32) -> Rect {
        Rect { x, y, w, h }
    }

    /// Where the compositor puts an absolute position: the inverse of `abs`.
    fn back(v: (u16, u16), all: Rect) -> (i32, i32) {
        let f = |v: u16, s: i32, l: u32| {
            (f64::from(s) + f64::from(v) / f64::from(ABS_MAX) * f64::from(l)).floor() as i32
        };
        (f(v.0, all.x, all.w), f(v.1, all.y, all.h))
    }

    fn inside(p: (i32, i32), a: Rect) -> bool {
        p.0 >= a.x && i64::from(p.0) < a.right() && p.1 >= a.y && i64::from(p.1) < a.bottom()
    }

    /// The owner's desk: 2560x1440 at 0,0 and a 1920x1080 monitor turned upright on its right.
    fn desk() -> Vec<Rect> {
        vec![r(0, 0, 2560, 1440), r(2560, 0, 1080, 1920)]
    }

    #[test]
    fn starts_in_the_middle_of_the_chosen_monitor() {
        let m = desk();
        let p = Pointer::new(&m, 0).unwrap();
        assert_eq!(p.pos(), (1280, 720));
        let p = Pointer::new(&m, 1).unwrap();
        assert_eq!(p.pos(), (3100, 960));
        assert_eq!(back(p.abs(), bounds(&m).unwrap()), (3100, 960));
    }

    #[test]
    fn never_leaves_the_monitor_being_watched() {
        let layouts = [
            desk(),
            // second monitor left of the first (negative x)
            vec![r(0, 0, 1920, 1080), r(-2560, 0, 2560, 1440)],
            // second monitor above (negative y), offset
            vec![r(0, 0, 3840, 2160), r(640, -1080, 1920, 1080)],
            // three monitors, different sizes, not aligned
            vec![
                r(0, 200, 1920, 1080),
                r(1920, 0, 2560, 1440),
                r(4480, 360, 1280, 1024),
            ],
            // scaled monitors report logical sizes (a 4K at 1.5 is 2560x1440)
            vec![r(0, 0, 2560, 1440), r(2560, 0, 1707, 960)],
        ];
        for m in &layouts {
            let all = bounds(m).unwrap();
            for (i, area) in m.iter().enumerate() {
                let mut p = Pointer::new(m, i).unwrap();
                for (dx, dy) in [
                    (100_000, 0),
                    (-200_000, 0),
                    (0, 100_000),
                    (0, -200_000),
                    (5000, 5000),
                    (-5000, -5000),
                    (3, -7),
                ] {
                    let v = p.step(dx, dy);
                    assert!(inside(p.pos(), *area), "{:?} left {area:?}", p.pos());
                    let landed = back(v, all);
                    assert!(
                        inside(landed, *area),
                        "{landed:?} lands outside {area:?} in {m:?}"
                    );
                    assert!(
                        (landed.0 - p.pos().0).abs() <= 1 && (landed.1 - p.pos().1).abs() <= 1,
                        "{landed:?} vs {:?}",
                        p.pos()
                    );
                }
            }
        }
    }

    #[test]
    fn corners_map_to_the_corners() {
        let m = desk();
        let all = bounds(&m).unwrap();
        let mut p = Pointer::new(&m, 0).unwrap();
        p.step(-100_000, -100_000);
        assert_eq!(p.pos(), (0, 0));
        assert_eq!(back(p.abs(), all), (0, 0));
        p.step(100_000, 100_000);
        assert_eq!(p.pos(), (2559, 1439));
        assert_eq!(back(p.abs(), all), (2559, 1439));
        let mut p = Pointer::new(&m, 1).unwrap();
        p.step(100_000, 100_000);
        assert_eq!(back(p.abs(), all), (3639, 1919));
        assert_eq!(p.abs(), (ABS_MAX - 9, ABS_MAX - 17));
    }

    #[test]
    fn small_steps_add_up() {
        let m = desk();
        let mut p = Pointer::new(&m, 0).unwrap();
        for _ in 0..100 {
            p.step(1, 0);
        }
        assert_eq!(p.pos(), (1380, 720));
    }

    #[test]
    fn absolute_only_when_every_monitor_is_known() {
        let g = Geometry {
            rects: desk(),
            connected: Some(2),
        };
        assert!(g.pointer(2, 1).is_some());
        assert_eq!(g.missing(2), None);
        // only one of two monitors shared: its position alone says nothing about the desktop
        let one = Geometry {
            rects: vec![r(0, 0, 2560, 1440)],
            connected: Some(2),
        };
        assert!(one.pointer(1, 0).is_none());
        assert_eq!(one.missing(1), Some((1, 2)));
        // count unknown, or positions unknown
        let unknown = Geometry {
            rects: desk(),
            connected: None,
        };
        assert!(unknown.pointer(2, 0).is_none());
        assert_eq!(unknown.missing(2), None);
        assert!(Geometry::default().pointer(1, 0).is_none());
        // what Hyprland's portal reports: both monitors at 0,0
        let stacked = Geometry {
            rects: vec![r(0, 0, 2560, 1440), r(0, 0, 1080, 1920)],
            connected: Some(2),
        };
        assert!(stacked.pointer(2, 0).is_none());
    }

    #[test]
    fn counts_connected_monitors_like_sysfs_shows_them() {
        let t = tempfile::tempdir().unwrap();
        for (name, status, enabled) in [
            ("card1-DP-1", "disconnected", "disabled"),
            ("card1-DP-3", "connected", "enabled"),
            ("card1-HDMI-A-1", "connected\n", "enabled\n"),
            ("card1-DP-2", "connected", "disabled"), // plugged in but switched off
            ("card0-Writeback-1", "unknown", "disabled"),
        ] {
            let d = t.path().join(name);
            std::fs::create_dir(&d).unwrap();
            std::fs::write(d.join("status"), status).unwrap();
            std::fs::write(d.join("enabled"), enabled).unwrap();
        }
        std::fs::create_dir(t.path().join("card1")).unwrap();
        std::fs::write(t.path().join("version"), "x").unwrap();
        assert_eq!(drm_connected(t.path()), Some(2));
        assert_eq!(drm_connected(&t.path().join("missing")), None);
    }

    #[test]
    fn unusable_geometry_means_relative_motion() {
        assert!(Pointer::new(&[], 0).is_none());
        assert!(Pointer::new(&desk(), 2).is_none());
        assert!(Pointer::new(&[r(0, 0, 0, 1080)], 0).is_none());
        assert_eq!(
            bounds(&desk()),
            Some(Rect {
                x: 0,
                y: 0,
                w: 3640,
                h: 1920
            })
        );
    }
}
