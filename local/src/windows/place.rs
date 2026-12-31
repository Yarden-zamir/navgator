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

/// The screen that has most of the window.
pub fn screen_of(window: &Frame, screens: &[Frame]) -> usize {
    let shared = |at: &usize| screens[*at].shared(window);
    let best = (0..screens.len()).max_by(|a, b| shared(a).total_cmp(&shared(b)));
    best.unwrap_or_default()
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
            if next == at {
                return None;
            }
            let share = |at: f64, from: f64, all: f64| (at - from) / all;
            let left = share(window.x, full.x, full.w).clamp(0., 1.);
            let top = share(window.y, full.y, full.h).clamp(0., 1.);
            let right = (left + window.w / full.w).min(1.);
            let bottom = (top + window.h / full.h).min(1.);
            screens[next].part((left, right), (top, bottom))
        }
        Move::Back => return None,
    };
    (placed.w >= 1. && placed.h >= 1.).then_some(placed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREENS: [Frame; 2] =
        [Frame::new(0., 25., 1200., 900.), Frame::new(1200., 0., 2400., 1200.)];
    const WINDOW: Frame = Frame::new(100., 100., 600., 450.);

    fn put(what: Move, window: Frame, step: usize) -> Frame {
        place(what, window, &SCREENS, 0., step).unwrap()
    }

    // spec: docs/specs/other-apps.md#4
    #[test]
    fn halves_change_their_size_with_each_press() {
        let left = |step| put(Move::Half(Side::Left), WINDOW, step);
        assert_eq!(left(0), Frame::new(0., 25., 600., 900.));
        assert_eq!((left(1).w, left(2).w, left(3).w), (400., 800., 600.));
        let right = put(Move::Half(Side::Right), WINDOW, 1);
        assert_eq!(right, Frame::new(800., 25., 400., 900.));
        let bottom = put(Move::Half(Side::Bottom), WINDOW, 0);
        assert_eq!(bottom, Frame::new(0., 475., 1200., 450.));
    }

    // spec: docs/specs/other-apps.md#3
    #[test]
    fn a_window_stays_on_the_screen_that_has_most_of_it() {
        let between = Frame::new(1100., 100., 600., 450.);
        assert_eq!(screen_of(&between, &SCREENS), 1);
        assert_eq!(put(Move::Part([0, 12, 0, 12]), between, 0), SCREENS[1]);
        assert_eq!(put(Move::Part([0, 12, 0, 12]), WINDOW, 0), SCREENS[0]);
        // One that is nowhere goes to the first or any other one.
        let lost = Frame::new(-9_000., 0., 10., 10.);
        assert!(place(Move::Center, lost, &SCREENS, 0., 0).is_some());
    }

    #[test]
    fn a_reasonable_window_is_not_huge_on_a_huge_screen() {
        let small = put(Move::Reasonable, WINDOW, 0);
        assert_eq!(small, Frame::new(240., 205., 720., 540.));
        let huge = put(Move::Reasonable, Frame::new(1300., 0., 600., 400.), 0);
        assert_eq!((huge.w, huge.h), (1025., 720.));
        assert_eq!(put(Move::Reasonable, small, 0), small, "again changes nothing");
    }

    // spec: docs/specs/other-apps.md#5
    #[test]
    fn the_next_screen_keeps_the_shares() {
        let half = Frame::new(600., 25., 600., 900.);
        let next = put(Move::Screen(1), half, 0);
        assert_eq!(next, Frame::new(2400., 0., 1200., 1200.));
        assert_eq!(put(Move::Screen(-1), next, 0), half);
        assert_eq!(place(Move::Screen(1), WINDOW, &SCREENS[..1], 0., 0), None);
    }

    // spec: docs/specs/other-apps.md#4
    #[test]
    fn a_window_never_leaves_its_screen_or_gets_lost() {
        let all = [
            Move::Larger,
            Move::Smaller,
            Move::Center,
            Move::Reasonable,
            Move::Part([0, 4, 0, 12]),
            Move::Half(Side::Top),
        ];
        let windows = [WINDOW, Frame::new(0., 25., 1200., 900.), Frame::new(1190., 920., 5., 5.)];
        for (what, window, gap) in
            all.iter().flat_map(|what| windows.iter().map(move |window| (*what, *window, 10.)))
        {
            let new = place(what, window, &SCREENS[..1], gap, 0).unwrap();
            let screen = SCREENS[0];
            assert!(new.w >= 1. && new.h >= 1., "{what:?} {new:?}");
            assert!(new.x >= screen.x && new.y >= screen.y, "{what:?} {new:?}");
            assert!(new.x + new.w <= screen.x + screen.w + 0.5, "{what:?} {new:?}");
            assert!(new.y + new.h <= screen.y + screen.h + 0.5, "{what:?} {new:?}");
        }
    }

    #[test]
    fn a_gap_is_the_same_everywhere() {
        let put = |side| place(Move::Half(side), WINDOW, &SCREENS[..1], 10., 0).unwrap();
        let (left, right) = (put(Side::Left), put(Side::Right));
        assert_eq!((left.x, right.x - (left.x + left.w)), (10., 10.));
        assert_eq!(right.x + right.w, 1190.);
    }
}
