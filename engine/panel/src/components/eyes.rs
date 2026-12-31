//! The eyes of the gator. Left alone, they look where the user works. A click
//! makes them curious: they follow the mouse for a while.

use crate::{
    theme::{Palette, Shadow},
    ui::Ui,
};
use gpui::{
    canvas, div, fill, point, prelude::*, px, rems, size, Bounds, Context, MouseButton,
    MouseMoveEvent, Pixels, Point, Task, Window,
};
use std::time::Duration;
use web_time::Instant;

// In seconds.
const CURIOUS: f64 = 8.;
const DIZZY: f64 = 1.6;
const WINCE: f64 = 0.13;
const BLINK: f64 = 0.12;
const GLANCE: f64 = 0.7;
const SHAKE: f64 = 0.6;
/// The time of one look while they read.
const WORD: f64 = 0.35;
const DROWSY: f64 = 60.;
const ASLEEP: f64 = 120.;
/// So many clicks, each this soon after the one before, are too many.
const TOO_MANY: u8 = 5;
const SOON: f64 = 0.8;
/// How fast they get where they look, and the frame that a move starts with.
const EASE: f64 = 0.045;
const FRAME: f64 = 1. / 60.;

/// To the right and down, each from -1 to 1.
type Look = (f32, f32);

/// What there is to see without the mouse.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sight {
    pub at: Look,
    /// The search text. They glance at it when it changes.
    pub text: String,
    /// The search found nothing.
    pub lost: bool,
    pub busy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Calm,
    /// They look at the mouse.
    Curious,
    Wince,
    Dizzy,
    Reading,
    Lost,
    Drowsy,
    Asleep,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub pupils: [Look; 2],
    /// 0 is closed.
    pub open: f32,
    /// The size of the pupils.
    pub wide: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Self { pupils: [(0., -1.); 2], open: 1., wide: 1. }
    }
}

impl Pose {
    fn at(look: Look) -> Self {
        Self { pupils: [look; 2], ..Self::default() }
    }

    fn numbers(&mut self) -> [&mut f32; 6] {
        let [left, right] = &mut self.pupils;
        [&mut left.0, &mut left.1, &mut right.0, &mut right.1, &mut self.open, &mut self.wide]
    }

    /// Go this part of the way to another one. `true` once it is there.
    fn go(&mut self, mut to: Self, part: f32) -> bool {
        let mut there = true;
        for (now, to) in self.numbers().into_iter().zip(to.numbers()) {
            *now += (*to - *now) * part;
            if (*to - *now).abs() < 0.02 {
                *now = *to;
            } else {
                there = false;
            }
        }
        there
    }
}

/// What they feel, as a function of the time and of what happened when.
struct Mind {
    sight: Sight,
    /// The mouse is on them.
    near: bool,
    pokes: u8,
    poked: f64,
    curious_until: f64,
    dizzy_until: f64,
    glance_until: f64,
    lost_at: f64,
    blink: f64,
    /// The user did something.
    stirred: f64,
}

impl Mind {
    fn new() -> Self {
        Self {
            sight: Sight::default(),
            near: false,
            pokes: 0,
            poked: -SOON,
            curious_until: 0.,
            dizzy_until: 0.,
            glance_until: 0.,
            lost_at: 0.,
            blink: 4.,
            stirred: 0.,
        }
    }

    fn see(&mut self, sight: Sight, now: f64) {
        if sight.text != self.sight.text {
            self.glance_until = now + GLANCE;
        }
        if sight.lost && !self.sight.lost {
            self.lost_at = now;
        }
        // Work in the background wakes nobody.
        if (sight.at, &sight.text) != (self.sight.at, &self.sight.text) {
            self.stirred = now;
        }
        self.sight = sight;
    }

    fn poke(&mut self, now: f64) {
        self.pokes = if now - self.poked < SOON { self.pokes + 1 } else { 1 };
        (self.poked, self.stirred) = (now, now);
        self.curious_until = now + CURIOUS;
        if self.pokes >= TOO_MANY {
            self.pokes = 0;
            self.dizzy_until = now + DIZZY;
        }
    }

    fn mood(&self, now: f64) -> Mood {
        let idle = now - self.stirred;
        match () {
            () if now < self.dizzy_until => Mood::Dizzy,
            () if now < self.poked + WINCE => Mood::Wince,
            () if self.near || now < self.curious_until => Mood::Curious,
            () if self.sight.busy => Mood::Reading,
            () if idle >= ASLEEP => Mood::Asleep,
            () if idle >= DROWSY => Mood::Drowsy,
            () if self.sight.lost => Mood::Lost,
            () => Mood::Calm,
        }
    }

    /// `mouse` is where each eye would look to see it. Without `motion`, only
    /// what the user does moves them.
    fn pose(&self, now: f64, mouse: [Look; 2], motion: bool) -> Pose {
        let calm = if now < self.glance_until { (1., 0.) } else { self.sight.at };
        let turn = |step: f64, places: &[f32]| places[(now / step) as usize % places.len()];
        let pose = match self.mood(now) {
            Mood::Dizzy if motion => {
                let (y, x) = (now * 14.).sin_cos();
                let (x, y) = (x as f32, y as f32);
                Pose { pupils: [(x, y), (-x, y)], open: 1., wide: 0.8 }
            }
            Mood::Dizzy | Mood::Wince => Pose { open: 0.12, ..Pose::at(calm) },
            Mood::Curious => Pose { pupils: mouse, open: 1., wide: 1.25 },
            Mood::Reading if motion => {
                Pose { open: 0.75, ..Pose::at((turn(WORD, &[-0.9, 0., 0.9]), 0.4)) }
            }
            Mood::Reading => Pose { open: 0., ..Pose::at(calm) },
            Mood::Lost if motion && now < self.lost_at + SHAKE => {
                Pose { wide: 0.7, ..Pose::at((turn(SHAKE / 5., &[-0.9, 0.9]), 0.)) }
            }
            Mood::Lost => Pose { wide: 0.7, ..Pose::at((1., -0.3)) },
            Mood::Drowsy if motion => Pose { open: 0.4, ..Pose::at(calm) },
            Mood::Asleep if motion => Pose { open: 0., ..Pose::at(calm) },
            Mood::Calm | Mood::Drowsy | Mood::Asleep => Pose::at(calm),
        };
        let blinks = motion && (self.blink..self.blink + BLINK).contains(&now);
        if blinks {
            Pose { open: 0., ..pose }
        } else {
            pose
        }
    }

    /// When they next change by themselves.
    fn next(&mut self, now: f64) -> f64 {
        if now >= self.blink + BLINK {
            // Nobody blinks like a clock, and some blinks come twice.
            let chance = (self.blink * 12.9898).sin().abs() * 43758.5453 % 1.;
            self.blink = now + if chance < 0.15 { 0.2 } else { 2.5 + 5. * chance };
        }
        let step = match self.mood(now) {
            Mood::Reading => WORD,
            Mood::Lost if now < self.lost_at + SHAKE => SHAKE / 5.,
            _ => f64::INFINITY,
        };
        let step = if step.is_finite() { ((now / step).floor() + 1.) * step } else { step };
        let times = [
            step,
            self.blink,
            self.blink + BLINK,
            self.poked + WINCE,
            self.curious_until,
            self.dizzy_until,
            self.glance_until,
            self.stirred + DROWSY,
            self.stirred + ASLEEP,
        ];
        times.into_iter().filter(|time| *time > now).fold(f64::INFINITY, f64::min)
    }
}

pub struct Eyes {
    mind: Mind,
    pose: Pose,
    born: Instant,
    /// The time of the last drawing.
    drawn: f64,
    /// They were where they look.
    still: bool,
    place: Bounds<Pixels>,
    _next: Option<Task<()>>,
}

impl Eyes {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            mind: Mind::new(),
            pose: Pose::default(),
            born: cx.background_executor().now(),
            drawn: 0.,
            still: true,
            place: Bounds::default(),
            _next: None,
        }
    }

    fn now(&self, cx: &Context<Self>) -> f64 {
        cx.background_executor().now().duration_since(self.born).as_secs_f64()
    }

    /// Whoever draws them tells what there is to see.
    pub fn see(&mut self, sight: Sight, cx: &Context<Self>) {
        self.mind.see(sight, self.now(cx));
    }

    /// The user is here again.
    pub fn wake(&mut self, cx: &mut Context<Self>) {
        self.mind.stirred = self.now(cx);
        cx.notify();
    }

    pub fn mood(&self, cx: &Context<Self>) -> Mood {
        self.mind.mood(self.now(cx))
    }

    pub fn pose(&self) -> Pose {
        self.pose
    }

    /// Where they are in the window.
    pub fn place(&self) -> Bounds<Pixels> {
        self.place
    }

    fn moved(&mut self, mouse: Point<Pixels>, cx: &mut Context<Self>) {
        let now = self.now(cx);
        let was = self.mind.mood(now);
        self.mind.near = self.place.contains(&mouse);
        self.mind.stirred = now;
        // Every other move of the mouse costs nothing.
        if was != self.mind.mood(now) || was == Mood::Curious {
            cx.notify();
        }
    }

    /// Where each eye looks to see the mouse. Between them, they squint.
    fn to_mouse(&self, mouse: Point<Pixels>) -> [Look; 2] {
        let radius = self.place.size.height / 2.;
        centers(self.place).map(|center| {
            let (x, y) = ((mouse.x - center.x) / radius, (mouse.y - center.y) / radius);
            let far = x.hypot(y).max(3.);
            (x / far, y / far)
        })
    }
}

impl Render for Eyes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (now, motion) = (self.now(cx), !cx.reduce_motion());
        let want = self.mind.pose(now, self.to_mouse(window.mouse_position()), motion);
        // A look at a word is a jump. It also saves the frames of a long wait.
        let jumps = !motion || self.mind.mood(now) == Mood::Reading;
        let since = if self.still { FRAME } else { now - self.drawn };
        let part = if jumps { 1. } else { 1. - (-since / EASE).exp() };
        self.still = self.pose.go(want, part as f32);
        self.drawn = now;
        let mut next = self.mind.next(now) - now;
        if !self.still {
            window.request_animation_frame();
            // A window that shows no frames still gets there.
            next = next.min(0.1);
        }
        self._next = next.is_finite().then(|| {
            // A little later, so that the time has come.
            let timer = cx.background_executor().timer(Duration::from_secs_f64(next + 0.001));
            cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
        });

        let (palette, pose, eyes) = (Ui::get(cx).palette, self.pose, cx.entity());
        let picture = canvas(
            |_, _, _| {},
            move |place, _, window, cx| {
                paint(palette, pose, place, window);
                eyes.update(cx, |eyes, _| eyes.place = place);
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.bubble() {
                        eyes.update(cx, |eyes, cx| eyes.moved(event.position, cx));
                    }
                });
            },
        );
        div()
            .id("eyes")
            .flex_none()
            .h(rems(0.85))
            .w(rems(1.95))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let now = this.now(cx);
                    this.mind.poke(now);
                    cx.notify();
                }),
            )
            .child(picture.size_full())
    }
}

fn centers(place: Bounds<Pixels>) -> [Point<Pixels>; 2] {
    let radius = place.size.height / 2.;
    [0., 2.4].map(|along| point(place.left() + radius * (1. + along), place.top() + radius))
}

fn paint(palette: Palette, pose: Pose, place: Bounds<Pixels>, window: &mut Window) {
    let radius = place.size.height / 2.;
    let sticker = palette.shadow == Shadow::Hard;
    let round = if palette.mono { px(0.) } else { radius };
    for (center, (x, y)) in centers(place).into_iter().zip(pose.pupils) {
        let height = radius * 2. * pose.open;
        if height < px(4.) {
            let lid = Bounds::centered_at(center, size(radius * 1.6, px(2.)));
            window.paint_quad(fill(lid, palette.accent).corner_radii(px(1.)));
            continue;
        }
        let ball = Bounds::centered_at(center, size(radius * 2., height));
        let (color, ink) = if sticker {
            // Yellow eyes with a thick ink ring.
            window.paint_quad(fill(ball, palette.line).corner_radii(height / 2.));
            (palette.wait, gpui::black())
        } else {
            (palette.accent, palette.accent_ink)
        };
        let ring = if sticker { px(2.) } else { px(0.) };
        let inner = Bounds::centered_at(center, ball.size - size(ring * 2., ring * 2.));
        let corner = round.min(inner.size.height / 2.);
        window.paint_quad(fill(inner, color).corner_radii(corner));
        let tall = (radius * 0.95 * pose.wide).min(inner.size.height);
        let room = (inner.size.height - tall) / 2.;
        // Large pupils need more of the room.
        let reach = radius / pose.wide;
        let at =
            point(center.x + reach * 0.4 * x, center.y + (reach * 0.35 * y).clamp(-room, room));
        let pupil = Bounds::centered_at(at, size(radius * 0.42 * pose.wide, tall));
        window.paint_quad(fill(pupil, ink).corner_radii(round * 0.21));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUSE: [Look; 2] = [(0.3, 0.6); 2];

    fn sight(at: Look, text: &str) -> Sight {
        Sight { at, text: text.to_string(), ..Sight::default() }
    }

    fn eyes(at: Look) -> Mind {
        let mut mind = Mind::new();
        mind.see(sight(at, ""), 0.);
        mind.blink = 1000.;
        mind
    }

    #[test]
    fn a_click_makes_them_curious_for_a_while() {
        let mut mind = eyes((0., 1.));
        assert_eq!(mind.pose(1., MOUSE, true).pupils, [(0., 1.); 2], "the selection");
        mind.poke(1.);
        assert_eq!(mind.mood(1.), Mood::Wince);
        assert_eq!(mind.pose(1.5, MOUSE, true).pupils, MOUSE);
        assert_eq!(mind.pose(1.5, MOUSE, false).pupils, MOUSE, "also without motion");
        assert_eq!(mind.mood(1. + CURIOUS), Mood::Calm);
    }

    #[test]
    fn too_many_clicks_make_them_dizzy() {
        let mut mind = eyes((0., 0.));
        for click in 0..TOO_MANY {
            assert_ne!(mind.mood(f64::from(click) * 0.2), Mood::Dizzy);
            mind.poke(f64::from(click) * 0.2);
        }
        assert_eq!(mind.mood(1.), Mood::Dizzy);
        assert_eq!(mind.mood(1. + DIZZY), Mood::Curious);
        // Slow ones are welcome.
        let mut mind = eyes((0., 0.));
        for click in 0..20 {
            mind.poke(f64::from(click));
            assert_ne!(mind.mood(f64::from(click)), Mood::Dizzy);
        }
    }

    #[test]
    fn they_glance_at_the_search_and_wonder_when_it_finds_nothing() {
        let mut mind = eyes((0., -1.));
        mind.see(sight((0., -1.), "ti"), 1.);
        assert_eq!(mind.pose(1.1, MOUSE, true).pupils[0], (1., 0.));
        assert_eq!(mind.pose(1. + GLANCE, MOUSE, true).pupils[0], (0., -1.));
        mind.see(Sight { lost: true, ..sight((0., -1.), "tix") }, 3.);
        assert_eq!(mind.mood(3.), Mood::Lost);
    }

    #[test]
    fn they_doze_off_and_only_the_user_wakes_them() {
        let mut mind = eyes((0., 0.));
        assert_eq!(mind.mood(DROWSY), Mood::Drowsy);
        assert_eq!(mind.pose(ASLEEP, MOUSE, true).open, 0.);
        assert_eq!(mind.pose(ASLEEP, MOUSE, false).open, 1., "without motion they stay up");
        mind.see(Sight { busy: true, ..sight((0., 0.), "") }, ASLEEP);
        assert_eq!(mind.mood(ASLEEP), Mood::Reading);
        mind.see(sight((0., 0.), ""), ASLEEP + 1.);
        assert_eq!(mind.mood(ASLEEP + 1.), Mood::Asleep);
        mind.see(sight((0., 1.), ""), ASLEEP + 2.);
        assert_eq!(mind.mood(ASLEEP + 2.), Mood::Calm);
    }

    #[test]
    fn they_blink_now_and_then_and_rest_in_between() {
        let mut mind = Mind::new();
        let (mut now, mut blinks, mut wakes) = (0., 0, 0);
        while now < 50. {
            let next = mind.next(now);
            assert!(next > now);
            now = next;
            wakes += 1;
            blinks += u32::from(mind.pose(now, MOUSE, true).open == 0.);
            assert_eq!(mind.pose(now, MOUSE, false).open, 1.);
        }
        assert!((6..20).contains(&blinks), "{blinks} blinks");
        assert!(wakes <= 2 * blinks + 2, "{wakes} drawings for {blinks} blinks");
    }
}
