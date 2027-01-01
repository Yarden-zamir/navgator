//! The parts that every view is made of. They know the [`Ui`](crate::ui::Ui)
//! and nothing of the app: no host, no items that change. How a part of a view
//! looks is said with the words of [`Shapes`](crate::theme::Shapes).

mod button;
mod controls;
mod dialog;
mod eyes;
mod face;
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
mod theme_tile;
mod toast;

pub use button::{Button, Kind};
pub use controls::{click, held, held_key, ring, segments, stepper, switch};
pub use dialog::{close, scrim, Dialog};
pub use eyes::{Eyes, Mood, Sight};
pub use face::{calls, face};
pub use field::{field, field_beside, input, wrong_text, Field};
pub use icon::{file_language, glyph, icon, item_icon};
pub use keycap::{keycap, tip};
pub use menu::{menu, MenuRow, ROW};
pub use pane::pane;
pub use problem::problem_card;
pub use row::{into_sight, mark, row, still_row};
pub use spinner::spinner;
pub use tabs::{Drop, TabDrag, TabMoves, TabState, TabStrip, TabView};
pub use tag::tag;
pub use theme_tile::theme_tile;
pub use toast::toast;
