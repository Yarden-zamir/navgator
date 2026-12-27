//! What the app remembers by itself: the zoom and the sizes of the panes.

use navgator_core::{host::Host, problem::Problem, world::Place};
use serde::{Deserialize, Serialize};

const FILE: &str = "app.json";
const ZOOMS: [f32; 9] = [0.7, 0.8, 0.9, 1., 1.1, 1.25, 1.5, 1.75, 2.];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub zoom: f32,
    /// The share of the list in the width. `None` until the user drags it.
    pub list: Option<f32>,
    /// The share of the upper row of previews in the height.
    pub rows: Option<f32>,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            zoom: 1.,
            list: None,
            rows: None,
        }
    }
}

impl Saved {
    /// A file that cannot be read gives the defaults and says so.
    pub fn load(host: &Host) -> (Self, Option<Problem>) {
        let read = host.world().read(Place::User, FILE).and_then(|text| {
            text.map_or(Ok(Self::default()), |text| {
                serde_json::from_str::<Self>(&text)
                    .map_err(|error| Problem::new("Cannot read the panel sizes").because(error))
            })
        });
        match read {
            Ok(saved) => (saved.checked(), None),
            Err(problem) => (Self::default(), Some(problem)),
        }
    }

    pub fn save(self, host: &Host) -> Result<(), Problem> {
        let text = serde_json::to_string(&self)
            .map_err(|error| Problem::new("Cannot save the panel sizes").because(error))?;
        host.world().write(Place::User, FILE, &text)
    }

    fn checked(self) -> Self {
        let zoom = if self.zoom.is_finite() { self.zoom } else { 1. };
        Self {
            zoom: zoom.clamp(ZOOMS[0], ZOOMS[ZOOMS.len() - 1]),
            list: self.list.filter(|share| (0.1..=0.8).contains(share)),
            rows: self.rows.filter(|share| (0.1..=0.9).contains(share)),
        }
    }

    pub fn bigger(&mut self) {
        let next = ZOOMS.iter().find(|zoom| **zoom > self.zoom + 0.01);
        self.zoom = next.copied().unwrap_or(self.zoom);
    }

    pub fn smaller(&mut self) {
        let next = ZOOMS.iter().rev().find(|zoom| **zoom < self.zoom - 0.01);
        self.zoom = next.copied().unwrap_or(self.zoom);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_goes_in_steps_and_ends() {
        let mut saved = Saved::default();
        saved.bigger();
        assert_eq!(saved.zoom, 1.1);
        for _ in 0..20 {
            saved.bigger();
        }
        assert_eq!(saved.zoom, 2.);
        for _ in 0..20 {
            saved.smaller();
        }
        assert_eq!(saved.zoom, 0.7);
    }

    #[test]
    fn odd_sizes_do_not_break_the_panel() {
        let odd = Saved {
            zoom: 90.,
            list: Some(4.),
            rows: Some(f32::NAN),
        };
        assert_eq!(
            odd.checked(),
            Saved {
                zoom: 2.,
                list: None,
                rows: None
            }
        );
    }
}
