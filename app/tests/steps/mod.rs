//! The checks, one for each thing that the user does.

use crate::Ui;

/// A name and the check itself.
type Step = (&'static str, fn(&mut Ui));

pub const STEPS: &[Step] = &[("the list shows repos, folded", first_look)];

fn first_look(ui: &mut Ui) {
    let rows = ui.rows();
    assert!(rows.iter().any(|row| row == "tidepool"), "{rows:?}");
    assert!(!rows.iter().any(|row| row.starts_with(' ')), "{rows:?}");
    assert_eq!(rows.last().map(String::as_str), Some("+ Add a source"));
    ui.shot("start");
}
