//! The things that the user copied, on the disk of this Mac and nowhere else.

use super::{swatch, what::What};
use navgator_core::{
    problem::Problem,
    world::{Place, World},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

const FILE: &str = "clipboard/clips.json";
const FOLDER: &str = "clipboard";
/// The pictures of copied colors.
pub const SWATCHES: &str = "swatches";
/// The oldest ones go first, but never one that the user keeps.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// How many to keep. 0 keeps all of them
    pub most: usize,
    /// How many of them can be pictures. 0 is no limit
    pub pictures: usize,
    /// For how many days. 0 is for ever
    pub days: u32,
    #[schemars(title = "Find copied pictures by the text in them (OCR)")]
    pub text: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self { most: 500, pictures: 100, days: 90, text: false }
    }
}

/// Longer texts are files that someone copied by accident.
pub const LONGEST: usize = 512 * 1024;
pub const LARGEST: usize = 24 << 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Body {
    Text(String),
    Files(Vec<String>),
    /// The name of a PNG file in our folder, and its size.
    Picture {
        name: String,
        width: u32,
        height: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// It says nothing about what is in it, because other files name it.
    pub id: String,
    /// Unix seconds.
    pub at: i64,
    /// The app where it was copied: a bundle id or a path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default)]
    pub kept: bool,
    pub body: Body,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Store {
    /// The newest first.
    pub clips: Vec<Clip>,
    /// The user does not want it to look for now.
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    next: u64,
}

impl Store {
    pub fn read(world: &dyn World) -> Result<Self, Problem> {
        let Some(text) = world.read(Place::User, FILE)? else {
            return Ok(Self::default());
        };
        serde_json::from_str(&text)
            .map_err(|error| Problem::new("Cannot read what you copied").because(error))
    }

    pub fn write(&self, world: &dyn World) -> Result<(), Problem> {
        let text = serde_json::to_string(self)
            .map_err(|error| Problem::new("Cannot save what you copied").because(error))?;
        world.write(Place::User, FILE, &text)
    }

    pub fn get(&self, id: &str) -> Option<&Clip> {
        self.clips.iter().find(|clip| clip.id == id)
    }

    fn id(&mut self, now: i64) -> String {
        self.next += 1;
        format!("{now:x}-{:x}", self.next)
    }

    /// What was copied before comes to the front and stays the same clip.
    pub fn put(&mut self, body: Body, from: Option<String>, at: i64) {
        let old = self.clips.iter().position(|clip| clip.body == body);
        let clip = match old {
            Some(old) => {
                let clip = self.clips.remove(old);
                Clip { at, from, ..clip }
            }
            None => Clip { id: self.id(at), at, from, kept: false, body },
        };
        self.clips.insert(0, clip);
    }

    /// Add old ones of another app, where nothing newer is the same.
    pub fn take_in(&mut self, clips: impl IntoIterator<Item = Clip>) -> usize {
        let before = self.clips.len();
        for mut clip in clips {
            if self.clips.iter().any(|have| have.body == clip.body) {
                continue;
            }
            clip.id = self.id(clip.at);
            self.clips.push(clip);
        }
        self.clips.sort_by_key(|clip| std::cmp::Reverse(clip.at));
        self.clips.len() - before
    }

    /// Whether each clip is within the limits.
    fn stay(&self, now: i64, limits: Limits) -> Vec<bool> {
        let within = |count: usize, limit: usize| limit == 0 || count <= limit;
        let long = i64::from(limits.days) * 86_400;
        let (mut all, mut pictures) = (0, 0);
        let stays = self.clips.iter().map(|clip| {
            all += 1;
            let picture = matches!(clip.body, Body::Picture { .. });
            pictures += usize::from(picture);
            clip.kept
                || within(all, limits.most)
                    && (long == 0 || now - clip.at < long)
                    && (!picture || within(pictures, limits.pictures))
        });
        stays.collect()
    }

    /// Something is too old or too much by now.
    pub fn is_due(&self, now: i64, limits: Limits) -> bool {
        self.stay(now, limits).contains(&false)
    }

    /// Let go of what is too old or too much.
    pub fn trim(&mut self, now: i64, limits: Limits) {
        let mut stay = self.stay(now, limits).into_iter();
        self.clips.retain(|_| stay.next().unwrap_or(true));
    }

    /// The files of pictures that no clip has any more, and their texts.
    pub fn sweep(&self, folder: &Path) {
        let used = |name: &str| {
            self.clips
                .iter()
                .any(|clip| matches!(&clip.body, Body::Picture { name: own, .. } if own == name))
        };
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let own = [".png", ".txt", ".missed"].iter().find_map(|end| name.strip_suffix(end));
            if own.is_some_and(|own| !used(&format!("{own}.png"))) {
                // It tries again after the next copy.
                let _ = fs::remove_file(entry.path());
            }
        }
        let swatches = fs::read_dir(folder.join(SWATCHES)).into_iter().flatten().flatten();
        let swatches = swatches.collect::<Vec<_>>();
        if swatches.is_empty() {
            return;
        }
        let colors = self.clips.iter().filter_map(|clip| match &clip.body {
            // No color is longer, and there are many texts.
            Body::Text(text) if text.len() < 64 => match What::of(text) {
                What::Color(color) => Some(swatch::name(color)),
                _ => None,
            },
            _ => None,
        });
        let colors = colors.collect::<HashSet<_>>();
        for entry in swatches {
            if !colors.contains(&*entry.file_name().to_string_lossy()) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

pub fn folder(user: &Path) -> PathBuf {
    user.join(FOLDER)
}

/// Make the folder, for the user alone.
pub fn prepare(folder: &Path) -> std::io::Result<()> {
    let mut options = fs::DirBuilder::new();
    options.recursive(true).mode(0o700).create(folder)
}

/// Save a picture under a name that is the same for the same picture.
pub fn save_picture(folder: &Path, png: &[u8]) -> std::io::Result<String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    png.hash(&mut hash);
    let name = format!("{:016x}-{:x}.png", hash.finish(), png.len());
    let path = folder.join(&name);
    if !path.exists() {
        prepare(folder)?;
        let part = path.with_extension("part");
        let mut options = OpenOptions::new();
        let mut file = options.write(true).create(true).truncate(true).mode(0o600).open(&part)?;
        file.write_all(png)?;
        fs::rename(part, path)?;
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Body {
        Body::Text(text.to_string())
    }

    // spec: docs/specs/clipboard.md#4
    #[test]
    fn a_second_copy_moves_to_the_front() {
        let mut store = Store::default();
        for (at, word) in ["tide", "moon", "tide"].into_iter().enumerate() {
            store.put(text(word), None, at as i64);
        }
        let bodies = store.clips.iter().map(|clip| &clip.body).collect::<Vec<_>>();
        assert_eq!(bodies, [&text("tide"), &text("moon")]);
        assert_eq!(store.clips[0].at, 2);
        assert_ne!(store.clips[0].id, store.clips[1].id);
    }

    // spec: docs/specs/clipboard.md#5
    #[test]
    fn what_the_user_keeps_never_goes() {
        let mut store = Store::default();
        store.put(text("old and kept"), None, 0);
        store.clips[0].kept = true;
        store.put(text("old"), None, 1);
        let limits = Limits { most: 20, pictures: 5, days: 90, text: false };
        let now = 91 * 86_400;
        for at in 0..=20 {
            store.put(text(&at.to_string()), None, now + at);
        }
        let none = Limits { most: 0, pictures: 0, days: 0, text: false };
        store.trim(now + 20, none);
        assert_eq!(store.clips.len(), 23, "without limits, nothing goes");
        store.trim(now + 20, limits);
        assert_eq!(store.clips.len(), 21);
        assert_eq!(store.clips.last().map(|clip| &clip.body), Some(&text("old and kept")));
    }

    // spec: docs/specs/clipboard.md#9
    #[test]
    fn old_ones_come_in_once() {
        let mut store = Store::default();
        store.put(text("tide"), None, 50);
        let old =
            |at, word| Clip { id: String::new(), at, from: None, kept: false, body: text(word) };
        assert_eq!(store.take_in([old(9, "tide"), old(60, "moon"), old(3, "moon")]), 1);
        assert_eq!(store.clips[0].body, text("moon"));
        assert!(!store.clips[0].id.is_empty());
    }
}
