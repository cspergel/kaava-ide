//! Where the window goes when Kaava starts (Phase 1 plan, Task 5): its saved placement, fitted to
//! the monitors there are now; and what to save as it moves.
//!
//! - **Kept exactly** when the window's top band (its title bar: the top [`BAND`] px) overlaps a
//!   monitor's work area by at least [`MIN_OVERLAP`] px across, and the window fits in that work
//!   area: the user can still grab it there.
//! - **Otherwise centred** on the monitor it was on (by name), else the one nearest to it, else
//!   the primary one, at its saved size clamped to that work area (a monitor unplugged, a
//!   resolution lowered).
//! - **A changed DPI** (the saved monitor's scale changed, or the window lands on another monitor)
//!   converts the size through logical pixels, so the window keeps its size in points.
//! - **Maximized:** the normal rectangle is what is saved and restored, with the flag: the window
//!   is placed there, then maximized on that monitor, and un-maximizes back to it.
//! - **Minimized** is never saved ([`Tracker`]) nor restored.
//!
//! Every rectangle is in physical pixels: the window's outer position and inner size (what tao's
//! `set_position` and `set_size` take back).

use kaava_ipc::WindowPlacement;

/// The title bar's height that must be reachable, in logical pixels at 96 DPI.
pub const BAND: i32 = 40;
/// How much of the title bar must be on a work area, across.
pub const MIN_OVERLAP: i64 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    fn right(&self) -> i64 {
        i64::from(self.x) + i64::from(self.width)
    }
    fn bottom(&self) -> i64 {
        i64::from(self.y) + i64::from(self.height)
    }
    fn centre(&self) -> (i64, i64) {
        (i64::from(self.x) + i64::from(self.width) / 2, i64::from(self.y) + i64::from(self.height) / 2)
    }
    /// The overlap of `self` and `other`, as (across, down); 0 where they do not meet.
    fn overlap(&self, other: &Rect) -> (i64, i64) {
        let across = self.right().min(other.right()) - i64::from(self.x.max(other.x));
        let down = self.bottom().min(other.bottom()) - i64::from(self.y.max(other.y));
        (across.max(0), down.max(0))
    }
}

/// A monitor as it is now: its name, its work area (without the taskbar), its DPI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Monitor {
    pub name: Option<String>,
    pub work: Rect,
    pub dpi: u32,
    pub primary: bool,
}

/// Where to put the window, and whether to maximize it there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub rect: Rect,
    pub maximized: bool,
}

fn scaled(v: u32, from_dpi: u32, to_dpi: u32) -> u32 {
    if from_dpi == 0 || from_dpi == to_dpi {
        return v;
    }
    ((u64::from(v) * u64::from(to_dpi) + u64::from(from_dpi) / 2) / u64::from(from_dpi)).max(1) as u32
}

/// The saved placement fitted to `monitors` (see the module docs); `None` with no monitor at all.
pub fn fit(saved: &WindowPlacement, monitors: &[Monitor]) -> Option<Placement> {
    let rect = Rect { x: saved.x, y: saved.y, width: saved.width.max(1), height: saved.height.max(1) };
    let maximized = saved.maximized;
    let by_name = saved.monitor.as_ref().and_then(|n| monitors.iter().find(|m| m.name.as_ref() == Some(n)));
    // Kept as it is: its title bar is on a work area it fits in, at the DPI it was saved at.
    for m in monitors {
        let band = Rect { x: rect.x, y: rect.y, width: rect.width, height: scaled(BAND as u32, 96, saved.dpi.max(1)) };
        let (across, down) = band.overlap(&m.work);
        if across >= MIN_OVERLAP && down > 0 && rect.width <= m.work.width && rect.height <= m.work.height && m.dpi == saved.dpi {
            return Some(Placement { rect, maximized });
        }
    }
    // Centred on its own monitor, the nearest, or the primary one.
    let nearest = || {
        let (cx, cy) = rect.centre();
        monitors.iter().min_by_key(|m| {
            let (mx, my) = m.work.centre();
            (mx - cx).pow(2) + (my - cy).pow(2)
        })
    };
    let target = by_name.or_else(nearest).or_else(|| monitors.iter().find(|m| m.primary)).or(monitors.first())?;
    let width = scaled(rect.width, saved.dpi, target.dpi).min(target.work.width);
    let height = scaled(rect.height, saved.dpi, target.dpi).min(target.work.height);
    let x = target.work.x + ((target.work.width - width) / 2) as i32;
    let y = target.work.y + ((target.work.height - height) / 2) as i32;
    Some(Placement { rect: Rect { x, y, width, height }, maximized })
}

/// What the window's own events say to save: its last normal rectangle, whether it is maximized,
/// its monitor and DPI. Never a minimized window's, and never the maximized rectangle as the
/// normal one.
#[derive(Debug, Default)]
pub struct Tracker {
    normal: Option<Rect>,
    last: Option<WindowPlacement>,
}

impl Tracker {
    /// The window now: its rectangle, maximized or minimized, its monitor and DPI. Returns the
    /// placement to save if it changed (`None`: nothing new, or minimized, or maximized before any
    /// normal rectangle was seen).
    pub fn update(&mut self, rect: Rect, maximized: bool, minimized: bool, monitor: Option<String>, dpi: u32) -> Option<WindowPlacement> {
        if minimized {
            return None;
        }
        if !maximized {
            self.normal = Some(rect);
        }
        let normal = self.normal?;
        let now = WindowPlacement { monitor, x: normal.x, y: normal.y, width: normal.width, height: normal.height, dpi, maximized };
        if self.last.as_ref() == Some(&now) {
            return None;
        }
        self.last = Some(now.clone());
        Some(now)
    }

    /// Starts from the placement the window was given (so a maximized start un-maximizes back to it).
    pub fn placed(&mut self, rect: Rect) {
        self.normal = Some(rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(name: &str, x: i32, y: i32, w: u32, h: u32, dpi: u32, primary: bool) -> Monitor {
        Monitor { name: Some(name.into()), work: Rect { x, y, width: w, height: h }, dpi, primary }
    }

    /// Two 1920x1080 monitors at 100 %, the second to the right, each with a 40 px taskbar.
    fn two() -> Vec<Monitor> {
        vec![mon("\\\\.\\DISPLAY1", 0, 0, 1920, 1040, 96, true), mon("\\\\.\\DISPLAY2", 1920, 0, 1920, 1040, 96, false)]
    }

    fn saved(monitor: &str, x: i32, y: i32, w: u32, h: u32, dpi: u32, maximized: bool) -> WindowPlacement {
        WindowPlacement { monitor: Some(monitor.into()), x, y, width: w, height: h, dpi, maximized }
    }

    fn r(x: i32, y: i32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    #[test]
    fn on_screen_it_is_kept_exactly() {
        let s = saved("\\\\.\\DISPLAY2", 2100, 77, 1280, 820, 96, false);
        assert_eq!(fit(&s, &two()), Some(Placement { rect: r(2100, 77, 1280, 820), maximized: false }));
    }

    #[test]
    fn off_every_monitor_it_is_centred_on_the_nearest() {
        // DISPLAY2 was unplugged: only DISPLAY1 is left.
        let one = vec![two().remove(0)];
        let s = saved("\\\\.\\DISPLAY2", 2100, 77, 1280, 820, 96, false);
        assert_eq!(fit(&s, &one), Some(Placement { rect: r(320, 110, 1280, 820), maximized: false }));
        // Far below every monitor: the nearest is DISPLAY2 by its centre.
        let s = saved("gone", 3000, 5000, 800, 600, 96, false);
        assert_eq!(fit(&s, &two()).unwrap().rect, r(1920 + 560, 220, 800, 600));
    }

    #[test]
    fn partly_off_screen_with_its_title_bar_reachable_it_is_kept() {
        // Hanging off the left and bottom edges: 100 px of the title bar on screen is enough.
        let s = saved("\\\\.\\DISPLAY1", -1180, 900, 1280, 820, 96, false);
        assert_eq!(fit(&s, &two()).unwrap().rect, r(-1180, 900, 1280, 820));
        // 99 px is not.
        let s = saved("\\\\.\\DISPLAY1", -1181, 900, 1280, 820, 96, false);
        assert_ne!(fit(&s, &two()).unwrap().rect, r(-1181, 900, 1280, 820));
    }

    #[test]
    fn its_title_bar_is_what_counts_not_the_rest_of_it() {
        // The window's body is on screen, its title bar above the top of every work area.
        let s = saved("\\\\.\\DISPLAY1", 100, -40, 1280, 820, 96, false);
        assert_eq!(fit(&s, &two()).unwrap().rect, r(320, 110, 1280, 820), "a title bar off screen");
        let s = saved("\\\\.\\DISPLAY1", 100, -39, 1280, 820, 96, false);
        assert_eq!(fit(&s, &two()).unwrap().rect, r(100, -39, 1280, 820), "one row of the title bar on screen is reachable");
    }

    #[test]
    fn larger_than_the_work_area_it_is_clamped() {
        let s = saved("\\\\.\\DISPLAY1", 0, 0, 2500, 1300, 96, false);
        assert_eq!(fit(&s, &two()).unwrap().rect, r(0, 0, 1920, 1040));
    }

    #[test]
    fn maximized_keeps_its_normal_rectangle_and_the_flag() {
        let s = saved("\\\\.\\DISPLAY2", 2100, 77, 1280, 820, 96, true);
        assert_eq!(fit(&s, &two()), Some(Placement { rect: r(2100, 77, 1280, 820), maximized: true }));
    }

    #[test]
    fn a_changed_scale_converts_the_size_through_logical_pixels() {
        // Saved at 150 % (144 DPI): 1920x1230 physical is 1280x820 logical. Now 100 %.
        let now = vec![mon("\\\\.\\DISPLAY1", 0, 0, 2560, 1400, 96, true)];
        let s = saved("\\\\.\\DISPLAY1", 100, 100, 1920, 1230, 144, false);
        assert_eq!(fit(&s, &now).unwrap().rect, r(640, 290, 1280, 820));
        // And the other way: saved at 100 %, now 150 %.
        let now = vec![mon("\\\\.\\DISPLAY1", 0, 0, 3840, 2100, 144, true)];
        let s = saved("\\\\.\\DISPLAY1", 100, 100, 1280, 820, 96, false);
        assert_eq!(fit(&s, &now).unwrap().rect, r(960, 435, 1920, 1230));
    }

    #[test]
    fn no_monitor_no_placement_and_no_name_still_finds_one() {
        let s = saved("\\\\.\\DISPLAY1", 0, 0, 800, 600, 96, false);
        assert_eq!(fit(&s, &[]), None);
        let unnamed = vec![Monitor { name: None, work: r(0, 0, 1920, 1040), dpi: 96, primary: true }];
        assert_eq!(fit(&s, &unnamed).unwrap().rect, r(0, 0, 800, 600));
    }

    #[test]
    fn the_tracker_saves_the_normal_rectangle_never_a_minimized_or_maximized_one() {
        let mut t = Tracker::default();
        let m = || Some("\\\\.\\DISPLAY1".to_string());
        assert_eq!(t.update(r(10, 20, 800, 600), false, false, m(), 96), Some(saved("\\\\.\\DISPLAY1", 10, 20, 800, 600, 96, false)));
        assert_eq!(t.update(r(10, 20, 800, 600), false, false, m(), 96), None, "nothing new");
        // Maximized: the window's rectangle is the work area's; the normal one is what is saved.
        assert_eq!(t.update(r(0, 0, 1920, 1040), true, false, m(), 96), Some(saved("\\\\.\\DISPLAY1", 10, 20, 800, 600, 96, true)));
        // Minimized: nothing, whatever its rectangle reads.
        assert_eq!(t.update(r(-32000, -32000, 160, 28), false, true, m(), 96), None);
        assert_eq!(t.update(r(30, 40, 900, 700), false, false, m(), 96), Some(saved("\\\\.\\DISPLAY1", 30, 40, 900, 700, 96, false)));
        // A window that starts maximized has no normal rectangle until it is placed.
        let mut t = Tracker::default();
        assert_eq!(t.update(r(0, 0, 1920, 1040), true, false, m(), 96), None);
        t.placed(r(5, 6, 700, 500));
        assert_eq!(t.update(r(0, 0, 1920, 1040), true, false, m(), 96), Some(saved("\\\\.\\DISPLAY1", 5, 6, 700, 500, 96, true)));
    }
}
