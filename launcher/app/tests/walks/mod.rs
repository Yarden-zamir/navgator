//! The checks. Each proves what stands above it.

mod actions;
mod list;
mod look;
mod popup;
mod previews;
mod settings;

pub use popup::speed;
pub use previews::{answer, serve};
pub use settings::pictures;

use crate::{
    world::{self, Kind},
    Ui, PAGE,
};
use Check::{Do, Page, Site, Walk};

type Steps = &'static [(&'static str, &'static str)];

#[derive(Clone, Copy)]
pub enum Check {
    /// In the app with the demo projects, which all of these share.
    Walk(&'static str, Steps),
    /// On this section of the settings of the harbor.
    Page(&'static str, &'static str, Steps),
    /// Among all sorts of previews.
    Site(&'static str, Steps),
    Do(&'static str, fn(&mut Ui)),
}

pub const ALL: &[&[Check]] = &[
    list::CHECKS,
    actions::CHECKS,
    look::CHECKS,
    popup::CHECKS,
    settings::CHECKS,
    previews::CHECKS,
    &[Do("whatever somebody presses, the rules of the panel hold", crate::monkey::check)],
];

/// The settings of the harbor.
fn harbor(config: &str, section: &str) -> Ui {
    let mut ui = Ui::open(Kind::Harbor, config, PAGE);
    ui.section(section);
    ui
}

/// The previews of tidepool.
fn looks(config: &str) -> Ui {
    let mut ui = Ui::open(Kind::Looks, &format!("{config}[[sources]]\nplugin = \"demo\"\n"), PAGE);
    ui.keys("'tidepool'");
    ui
}

impl Check {
    pub fn name(self) -> &'static str {
        let (Walk(name, _) | Page(name, ..) | Site(name, _) | Do(name, _)) = self;
        name
    }

    pub fn run(self, ui: &mut Ui) {
        match self {
            Walk(_, steps) => {
                ui.fresh();
                ui.walk(steps);
            }
            Page(_, section, steps) => harbor(world::HARBOR, section).walk(steps),
            Site(_, steps) => looks("").walk(steps),
            Do(_, check) => {
                ui.fresh();
                check(ui);
            }
        }
    }
}
