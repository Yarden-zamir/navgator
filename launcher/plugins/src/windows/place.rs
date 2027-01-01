//! Where a window goes. Only numbers: nothing here knows a real window.

/// From the upper left corner of the first screen, downwards.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Frame {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    fn shared(&self, other: &Self) -> f64 {
        let side = |a: f64, b: f64, c: f64, d: f64| ((a + b).min(c + d) - a.max(c)).max(0.);
        side(self.x, self.w, other.x, other.w) * side(self.y, self.h, other.y, other.h)
    }

    /// How far apart they are.
    fn away(&self, other: &Self) -> f64 {
        let side = |a: f64, b: f64, c: f64, d: f64| (c - (a + b)).max(a - (c + d)).max(0.);
        side(self.x, self.w, other.x, other.w).hypot(side(self.y, self.h, other.y, other.h))
    }

    /// Almost the same: an app can round to whole letters.
    pub fn is_near(&self, other: &Self) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() <= 2.;
        near(self.x, other.x)
            && near(self.y, other.y)
            && near(self.w, other.w)
            && near(self.h, other.h)
    }

    /// The part between these shares of the width and of the height.
    fn part(&self, across: (f64, f64), down: (f64, f64)) -> Self {
        let (left, right) = ((self.w * across.0).round(), (self.w * across.1).round());
        let (top, bottom) = ((self.h * down.0).round(), (self.h * down.1).round());
        Self::new(self.x + left, self.y + top, right - left, bottom - top)
    }

    fn middle(&self, w: f64, h: f64) -> Self {
        let (w, h) = (w.min(self.w).round(), h.min(self.h).round());
        let (x, y) = (self.x + ((self.w - w) / 2.).round(), self.y + ((self.h - h) / 2.).round());
        Self::new(x, y, w, h)
    }

    /// Without this much on each side.
    fn inside(&self, by: f64) -> Self {
        let by = by.min(self.w / 4.).min(self.h / 4.);
        Self::new(self.x + by, self.y + by, self.w - 2. * by, self.h - 2. * by)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Shares of the screen in parts of 12: from and to, across and down.
    Part([u8; 4]),
    /// A half that gets smaller and larger when the key comes again.
    Half(Side),
    Reasonable,
    Center,
    Larger,
    Smaller,
    /// To another screen, this many further.
    Screen(i8),
    Back,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// A half, a third and two thirds, one after the other.
const SHARES: [f64; 3] = [1. / 2., 1. / 3., 2. / 3.];
/// A window to read in, also on a huge screen.
const REASONABLE: (f64, f64) = (1025., 900.);
const STEP: f64 = 0.1;

/// The screen that has most of the window, or else the nearest one.
pub fn screen_of(window: &Frame, screens: &[Frame]) -> usize {
    let fit = |at: &usize| match screens[*at].shared(window) {
        0. => -screens[*at].away(window),
        shared => shared,
    };
    (0..screens.len()).max_by(|a, b| fit(a).total_cmp(&fit(b))).unwrap_or_default()
}

/// The new place. `step` counts how often the same key came, and `screens` have
/// no menu bar and no Dock. `None` when there is nothing to do.
pub fn place(what: Move, window: Frame, screens: &[Frame], gap: f64, step: usize) -> Option<Frame> {
    let at = screen_of(&window, screens);
    let full = screens.get(at)?;
    let space = full.inside(gap / 2.);
    let placed = match what {
        Move::Part(parts) => {
            let [left, right, top, bottom] = parts.map(|part| f64::from(part) / 12.);
            space.part((left, right), (top, bottom)).inside(gap / 2.)
        }
        Move::Half(side) => {
            let share = SHARES[step % SHARES.len()];
            let (across, down) = match side {
                Side::Left => ((0., share), (0., 1.)),
                Side::Right => ((1. - share, 1.), (0., 1.)),
                Side::Top => ((0., 1.), (0., share)),
                Side::Bottom => ((0., 1.), (1. - share, 1.)),
            };
            space.part(across, down).inside(gap / 2.)
        }
        Move::Reasonable => {
            full.middle((full.w * 0.6).min(REASONABLE.0), (full.h * 0.6).min(REASONABLE.1))
        }
        Move::Center => full.middle(window.w, window.h),
        Move::Larger | Move::Smaller => {
            let by = if what == Move::Larger { 1. + STEP } else { 1. - STEP };
            let size = |now: f64, most: f64| (now * by).round().clamp(1., most.floor());
            let (w, h) = (size(window.w, full.w), size(window.h, full.h));
            let (x, y) = (window.x + (window.w - w) / 2., window.y + (window.h - h) / 2.);
            let fit = |at: f64, size: f64, from: f64, all: f64| at.clamp(from, from + all - size);
            let (x, y) = (fit(x, w, full.x, full.w), fit(y, h, full.y, full.h));
            Frame::new(x, y, w, h)
        }
        Move::Screen(by) => {
            let count = screens.len() as isize;
            let next = (at as isize + isize::from(by)).rem_euclid(count) as usize;
            let is_lost = full.shared(&window) == 0.;
            if next == at && !is_lost {
                return None;
            }
            // One that is on no screen comes to the nearest first.
            let next = if is_lost { at } else { next };
            let share = |at: f64, size: f64, from: f64, all: f64| {
                let size = (size / all).min(1.);
                let start = ((at - from) / all).clamp(0., 1. - size);
                (start, start + size)
            };
            let across = share(window.x, window.w, full.x, full.w);
            screens[next].part(across, share(window.y, window.h, full.y, full.h))
        }
        Move::Back => return None,
    };
    (placed.w >= 1. && placed.h >= 1.).then_some(placed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dice::cases, tests::table};

    const SCREENS: [Frame; 2] =
        [Frame::new(0., 25., 1200., 900.), Frame::new(1200., 0., 2400., 1200.)];

    const COMMANDS: &[Move] = &[
        Move::Half(Side::Left),
        Move::Half(Side::Right),
        Move::Half(Side::Top),
        Move::Half(Side::Bottom),
        Move::Part([4, 8, 6, 12]),
        Move::Part([0, 12, 0, 12]),
        Move::Reasonable,
        Move::Center,
        Move::Larger,
        Move::Smaller,
        Move::Screen(1),
        Move::Screen(-1),
    ];

    // spec: docs/specs/other-apps.md#3,4,5
    #[test]
    fn each_command_has_its_place() {
        // The window, the gap, how often, the command, and where it is then.
        for [window, gap, step, what, to] in table(
            "
            100 100 600 450 | 0 | 0 | Half(Left) | 0 25 600 900
            100 100 600 450 | 0 | 1 | Half(Left) | 0 25 400 900
            100 100 600 450 | 0 | 2 | Half(Left) | 0 25 800 900
            100 100 600 450 | 0 | 3 | Half(Left) | 0 25 600 900
            100 100 600 450 | 0 | 1 | Half(Right) | 800 25 400 900
            100 100 600 450 | 0 | 0 | Half(Top) | 0 25 1200 450
            100 100 600 450 | 0 | 0 | Half(Bottom) | 0 475 1200 450
            100 100 600 450 | 10 | 0 | Half(Left) | 10 35 585 880
            100 100 600 450 | 10 | 0 | Half(Right) | 605 35 585 880
            100 100 600 450 | 0 | 0 | Part([4, 8, 6, 12]) | 400 475 400 450
            100 100 600 450 | 0 | 0 | Part([0, 12, 0, 12]) | 0 25 1200 900
            1100 100 600 450 | 0 | 0 | Part([0, 12, 0, 12]) | 1200 0 2400 1200
            100 100 600 450 | 0 | 0 | Reasonable | 240 205 720 540
            1100 100 600 450 | 0 | 0 | Reasonable | 1888 240 1025 720
            100 100 600 450 | 0 | 0 | Center | 300 250 600 450
            100 100 600 450 | 0 | 0 | Larger | 70 78 660 495
            100 100 600 450 | 0 | 0 | Smaller | 130 123 540 405
            600 25 600 900 | 0 | 0 | Screen(1) | 2400 0 1200 1200
            2400 0 1200 1200 | 0 | 0 | Screen(-1) | 600 25 600 900
            800 25 600 900 | 0 | 0 | Screen(1) | 2400 0 1200 1200
            -900 100 600 450 | 0 | 0 | Screen(1) | 0 100 600 450
            5000 1500 600 450 | 0 | 0 | Screen(1) | 3000 750 600 450
            5000 1500 600 450 | 0 | 0 | Center | 2100 375 600 450
            ",
        ) {
            let frame = |text: &str| {
                let mut numbers = text.split(' ').map(|one| one.parse().unwrap());
                let mut next = || numbers.next().unwrap();
                Frame::new(next(), next(), next(), next())
            };
            let all = COMMANDS.iter().find(|one| format!("{one:?}") == what);
            let gap = gap.parse().unwrap();
            let put = place(*all.expect(what), frame(window), &SCREENS, gap, step.parse().unwrap());
            assert!(put.unwrap().is_near(&frame(to)), "{what}, {step}: {put:?}");
        }
        let window = Frame::new(100., 100., 600., 450.);
        assert_eq!(place(Move::Screen(1), window, &SCREENS[..1], 0., 0), None);
        let lost = Frame::new(-900., 100., 600., 450.);
        let back = Frame::new(0., 100., 600., 450.);
        assert_eq!(place(Move::Screen(1), lost, &SCREENS[..1], 0., 0), Some(back));
    }

    // spec: docs/specs/other-apps.md#4
    #[test]
    fn a_window_never_leaves_its_screen_or_gets_lost() {
        cases(2_000, |dice| {
            let mut number = |from: f64, to: usize| from + dice.roll(to) as f64;
            let window = Frame::new(
                number(-4_000., 9_000),
                number(-3_000., 5_000),
                number(5., 3_000),
                number(5., 2_000),
            );
            let gap = number(0., 30);
            let what = *dice.pick(COMMANDS);
            let at = screen_of(&window, &SCREENS);
            let goes = matches!(what, Move::Screen(_)) && SCREENS[at].shared(&window) > 0.;
            let screen = SCREENS[if goes { 1 - at } else { at }];
            let new = place(what, window, &SCREENS, gap, dice.roll(5)).unwrap();
            assert!(new.w >= 1. && new.h >= 1. && new.x >= screen.x && new.y >= screen.y);
            assert!(new.x + new.w <= screen.x + screen.w + 0.5, "{what:?} {new:?}");
            assert!(new.y + new.h <= screen.y + screen.h + 0.5, "{what:?} {new:?}");
        });
    }
}
