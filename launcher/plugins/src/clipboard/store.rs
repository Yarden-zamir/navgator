//! The things that the user copied, on the disk of this Mac and nowhere else.

use super::{swatch, what::What};
use crate::{paths, world::Mac};
use navgator_core::{
    problem::Problem,
    sync::Held,
    world::{Place, World},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

const FILE: &str = "clipboard/clips.json";
const FOLDER: &str = "clipboard";
const DAY: i64 = 86_400;
/// So long, a picture without a clip can still get one.
const NEW: Duration = Duration::from_secs(60);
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

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Store {
    /// The newest first.
    pub clips: Vec<Clip>,
    /// The user does not want it to look for now.
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    next: u64,
    /// When someone looked at the clock last.
    #[serde(default)]
    seen: i64,
    /// The times that nobody saw go by, from and to. The Mac was off, or its
    /// clock jumped.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    gaps: Vec<(i64, i64)>,
}

impl Store {
    fn parse(text: Option<String>) -> Result<Self, Problem> {
        let store = text.map_or_else(|| Ok(Self::default()), |text| serde_json::from_str(&text));
        store.map_err(|error| Problem::new("Cannot read what you copied").because(error))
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

    /// The clock says this now. After more than a day without a look, nobody can
    /// tell a holiday from a wrong clock, so that time makes nothing older.
    fn tick(&mut self, now: i64) {
        let newest = self.clips.first().map_or(now, |clip| clip.at);
        let seen = if self.seen == 0 { newest } else { self.seen };
        // When the clock goes back, it was wrong before.
        self.gaps.retain(|(_, to)| *to <= now);
        if now.saturating_sub(seen) > DAY {
            self.gaps.push((seen, now));
        }
        let oldest = self.clips.iter().map(|clip| clip.at).min().unwrap_or(now);
        self.gaps.retain(|(_, to)| *to > oldest);
        self.seen = now;
    }

    /// Seconds that someone saw go by since then.
    fn age(&self, at: i64, now: i64) -> i64 {
        let away = self.gaps.iter().map(|(from, to)| to.saturating_sub(*from.max(&at)).max(0));
        away.fold(now.saturating_sub(at), i64::saturating_sub)
    }

    /// Whether each clip is within the limits.
    fn stay(&self, now: i64, limits: Limits) -> Vec<bool> {
        let within = |count: usize, limit: usize| limit == 0 || count <= limit;
        let long = i64::from(limits.days) * DAY;
        let (mut all, mut pictures) = (0, 0);
        let stays = self.clips.iter().map(|clip| {
            all += 1;
            let picture = matches!(clip.body, Body::Picture { .. });
            pictures += usize::from(picture);
            clip.kept
                || within(all, limits.most)
                    && (long == 0 || self.age(clip.at, now) < long)
                    && (!picture || within(pictures, limits.pictures))
        });
        stays.collect()
    }

    /// Something is too old or too much by now, or it is time to note the clock.
    fn is_due(&self, now: i64, limits: Limits) -> bool {
        let looked = (0..DAY / 4).contains(&now.saturating_sub(self.seen));
        !self.clips.is_empty() && !looked || self.stay(now, limits).contains(&false)
    }

    /// Let go of what is too old or too much.
    fn trim(&mut self, now: i64, limits: Limits) {
        let mut stay = self.stay(now, limits).into_iter();
        self.clips.retain(|_| stay.next().unwrap_or(true));
    }

    fn pictures(&self) -> HashSet<String> {
        let names = self.clips.iter().filter_map(|clip| match &clip.body {
            Body::Picture { name, .. } => Some(name.clone()),
            _ => None,
        });
        names.collect()
    }

    /// The files of pictures that no clip has any more, and their texts. `had` is
    /// what there was before. Another new one can be of a program that is about to
    /// put it into the store.
    fn sweep(&self, folder: &Path, had: &HashSet<String>) {
        let used = self.pictures();
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let own = [".png", ".txt", ".missed"].iter().find_map(|end| name.strip_suffix(end));
            let Some(own) = own.map(|own| format!("{own}.png")) else { continue };
            let age = || entry.metadata().and_then(|about| about.modified()).ok()?.elapsed().ok();
            if !used.contains(&own) && (had.contains(&own) || age() > Some(NEW)) {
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

/// Which file it was: each write makes another one.
type Stamp = Option<(u64, i64, i64)>;

/// The only way to the store on the disk, for all who have it: the app and each
/// `navgator run`. What is in memory is only to read.
pub struct Shelf {
    world: Weak<Mac>,
    pub folder: PathBuf,
    pub limits: Mutex<Limits>,
    known: Mutex<Option<(Stamp, Arc<Store>)>>,
}

impl Shelf {
    pub fn new(world: &Arc<Mac>) -> Self {
        let folder = world.folder(Place::User).join(FOLDER);
        Self {
            world: Arc::downgrade(world),
            folder,
            limits: Mutex::default(),
            known: Mutex::default(),
        }
    }

    pub fn world(&self) -> Result<Arc<Mac>, Problem> {
        self.world.upgrade().ok_or_else(|| Problem::new("navgator ends"))
    }

    /// What is there now, also when another program changed it.
    pub fn now(&self) -> Result<Arc<Store>, Problem> {
        let world = self.world()?;
        let about = fs::metadata(world.folder(Place::User).join(FILE)).ok();
        // Before the file is read, so a change meanwhile is seen the next time.
        let stamp = about.map(|about| (about.ino(), about.mtime(), about.mtime_nsec()));
        let mut known = self.known.held();
        if let Some((_, store)) = known.as_ref().filter(|(have, _)| *have == stamp) {
            return Ok(Arc::clone(store));
        }
        let store = Arc::new(Store::parse(world.read(Place::User, FILE)?)?);
        *known = Some((stamp, Arc::clone(&store)));
        Ok(store)
    }

    /// Change what is there now, while no other program does. What cannot be
    /// saved did not happen.
    pub fn change<T>(
        &self,
        work: impl FnOnce(&mut Store) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        let failed = || Problem::new("Cannot save what you copied");
        let (world, limits) = (self.world()?, *self.limits.held());
        let (mut work, mut done) = (Some(work), None);
        world.change(Place::User, FILE, &mut |text| {
            let mut store = Store::parse(text)?;
            let (had, now) = (store.pictures(), world.now());
            store.tick(now);
            let result = work.take().ok_or_else(failed)?(&mut store)?;
            store.trim(now, limits);
            let text = serde_json::to_string(&store).map_err(|error| failed().because(error));
            done = Some((store, had, result));
            text
        })?;
        let (store, had, result) = done.ok_or_else(failed)?;
        store.sweep(&self.folder, &had);
        Ok(result)
    }

    /// Let go of what is too old by now, also when nobody copies anything.
    pub fn tidy(&self) -> Result<(), Problem> {
        let limits = *self.limits.held();
        match self.now()?.is_due(self.world()?.now(), limits) {
            true => self.change(|_| Ok(())),
            false => Ok(()),
        }
    }
}

/// Save a picture under a name that is the same for the same picture.
pub fn save_picture(folder: &Path, png: &[u8]) -> std::io::Result<String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    png.hash(&mut hash);
    let name = format!("{:016x}-{:x}.png", hash.finish(), png.len());
    let path = folder.join(&name);
    if !path.exists() {
        paths::replace(&path, png)?;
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

    // spec: docs/specs/clipboard.md#5
    #[test]
    fn a_jump_of_the_clock_takes_nothing() {
        const START: i64 = 1_798_300_000;
        let limits = Limits { days: 90, ..Limits::default() };
        let mut store = Store::default();
        let look = |store: &mut Store, now: i64| {
            store.tick(now);
            store.trim(now, limits);
            store.clips.len()
        };
        store.tick(START);
        store.put(text("tide"), None, START);
        // Years ahead, with looks and a copy there, and back again.
        for jump in [START + 4_000 * DAY, START + 4_000 * DAY + 60, START + 4_001 * DAY, START + 60]
        {
            assert_eq!(look(&mut store, jump), 1, "{jump}");
        }
        // A hundred years back, and then right.
        assert_eq!(look(&mut store, START - 36_500 * DAY), 1);
        assert_eq!(look(&mut store, START + DAY), 1);
        // With a look each day, it goes when its time is over.
        let days = (2..200).find(|day| look(&mut store, START + day * DAY) == 0);
        assert!(days.is_some_and(|days| (90..=92).contains(&days)), "{days:?}");
    }

    // spec: docs/specs/clipboard.md#5
    #[test]
    fn a_store_of_an_older_version_loses_nothing_at_a_jump() {
        let old = r#"{"clips":[{"id":"a","at":1798300000,"body":{"text":"tide"}}]}"#;
        let mut store = Store::parse(Some(old.to_string())).expect("it reads");
        store.tick(1_798_300_000 + 4_000 * DAY);
        store.trim(1_798_300_000 + 4_000 * DAY, Limits { days: 90, ..Limits::default() });
        assert_eq!(store.clips.len(), 1);
    }
}
