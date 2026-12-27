//! What every control needs: the colors, the sizes, the keys, and a way to
//! tell the app what the user wants. A control is bound to a [`Does`] and gets
//! its icon, its name and its key from there.

use crate::{pictures::Pictures, theme::Palette};
use gpui::{App, Global, SharedString, Window};
use navgator_core::{
    command::{Bound, Chord, Command, Keymap, Mods, Where},
    config::Density,
    item::{Icon, Item},
    plugin::Action,
};
use std::{rc::Rc, sync::Arc};

/// What a control does.
#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    Command(Command),
    /// An action and the item that it is for. The item was known when the
    /// control was drawn; what is selected at the click can be another one.
    Action(Arc<Action>, Option<Arc<Item>>),
}

impl From<Command> for Does {
    fn from(command: Command) -> Self {
        Self::Command(command)
    }
}

impl Does {
    pub fn action(action: Action, item: Option<Arc<Item>>) -> Self {
        Self::Action(Arc::new(action), item)
    }

    pub fn title(&self) -> SharedString {
        match self {
            Self::Command(command) => command.title().into(),
            Self::Action(action, _) => action.label.clone().into(),
        }
    }

    pub fn icon(&self) -> Option<Icon> {
        match self {
            Self::Command(command) => Some(Icon::Glyph(command.icon().to_string())),
            Self::Action(action, _) => action.icon.clone(),
        }
    }

    /// Unique among the controls of the app.
    pub fn id(&self) -> SharedString {
        match self {
            Self::Command(command) => command.id().into(),
            Self::Action(action, _) => format!("{}/{}", action.plugin, action.id).into(),
        }
    }

    fn bound(&self) -> Bound {
        match self {
            Self::Command(command) => Bound::Command(*command),
            Self::Action(action, _) => Bound::Action(action.id.clone()),
        }
    }
}

/// Lengths that depend on the density, in rems.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// The height of a row in lists and menus.
    pub row: f32,
    /// The space at the sides of a row.
    pub side: f32,
    /// The space between the parts of a row.
    pub gap: f32,
    /// One level of the tree.
    pub indent: f32,
    /// The space around the content of a pane.
    pub pane: f32,
    pub header: f32,
    pub footer: f32,
    pub text: f32,
    /// Small text: times, tags, notes.
    pub small: f32,
    pub icon: f32,
}

impl Metrics {
    pub const fn new(density: Density) -> Self {
        match density {
            Density::Compact => Self {
                row: 1.5,
                side: 0.4,
                gap: 0.35,
                indent: 0.85,
                pane: 0.45,
                header: 2.25,
                footer: 1.7,
                text: 0.95,
                small: 0.74,
                icon: 0.9,
            },
            Density::Normal => Self {
                row: 1.75,
                side: 0.55,
                gap: 0.45,
                indent: 1.,
                pane: 0.7,
                header: 2.6,
                footer: 1.95,
                text: 1.,
                small: 0.78,
                icon: 1.,
            },
            Density::Roomy => Self {
                row: 2.15,
                side: 0.75,
                gap: 0.55,
                indent: 1.2,
                pane: 1.,
                header: 3.,
                footer: 2.3,
                text: 1.05,
                small: 0.82,
                icon: 1.1,
            },
        }
    }
}

type Run = Rc<dyn Fn(&Does, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct Ui {
    pub palette: Palette,
    pub size: Metrics,
    /// Points of one rem: the text size of the config times the zoom.
    pub rem: f32,
    pub keymap: Arc<Keymap>,
    /// The modifiers that the user holds to see their keys.
    pub held: Option<Mods>,
    pub pictures: Arc<dyn Pictures>,
    run: Run,
}

impl Global for Ui {}

impl Ui {
    pub fn new(palette: Palette, density: Density, keymap: Keymap) -> Self {
        Self {
            palette,
            size: Metrics::new(density),
            rem: 14.,
            keymap: Arc::new(keymap),
            held: None,
            pictures: Arc::new(crate::pictures::NoPictures),
            run: Rc::new(|_, _, _| {}),
        }
    }

    pub fn get(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// Change it and draw everything again.
    pub fn change(cx: &mut App, change: impl FnOnce(&mut Self)) {
        change(cx.global_mut::<Self>());
        cx.refresh_windows();
    }

    /// The app says how it does things.
    pub fn on_run(cx: &mut App, run: impl Fn(&Does, &mut Window, &mut App) + 'static) {
        cx.global_mut::<Self>().run = Rc::new(run);
    }

    /// Do what a control says, as its key would.
    pub fn run(does: &Does, window: &mut Window, cx: &mut App) {
        let run = Rc::clone(&cx.global::<Self>().run);
        run(does, window, cx);
    }

    /// The key to show for a control. While modifiers are held, the key that
    /// uses them goes first.
    pub fn key(&self, does: &Does) -> Option<Chord> {
        self.first(self.keymap.chords(&does.bound()))
    }

    /// The key that does it where these places count, the inner one first.
    pub fn key_within(&self, does: &Does, places: &[Where]) -> Option<Chord> {
        let bound = does.bound();
        let mut chords = self.keymap.chords(&bound);
        chords.retain(|chord| self.keymap.reaches(places, chord, &bound));
        self.first(chords)
    }

    fn first(&self, chords: Vec<&Chord>) -> Option<Chord> {
        let held = chords
            .iter()
            .find(|chord| self.held.is_some_and(|held| chord.mods == held));
        held.or(chords.first()).map(|chord| (*chord).clone())
    }

    /// The user holds exactly the modifiers of this key.
    pub fn lit(&self, chord: &Chord) -> bool {
        self.held.is_some_and(|held| chord.mods == held)
    }
}
