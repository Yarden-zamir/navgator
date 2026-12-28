//! The parts that every view is made of. They know the [`Ui`](crate::ui::Ui)
//! and nothing of the app: no host, no items that change.

mod button;
mod dialog;
mod field;
mod icon;
mod keycap;
mod menu;
mod pane;
mod problem;
mod row;
mod spinner;
mod tabs;
mod tag;
mod toast;

pub use button::{Button, Kind};
pub use dialog::{scrim, Dialog};
pub use field::{field, input, Field};
pub use icon::{glyph, icon, item_icon, language, tile};
pub use keycap::{keycap, tip};
pub use menu::{menu, MenuRow, ROW};
pub use pane::Pane;
pub use problem::problem_card;
pub use row::row;
pub use spinner::spinner;
pub use tabs::{Drop, TabDrag, TabState, TabStrip, TabView};
pub use tag::tag;
pub use toast::toast;
