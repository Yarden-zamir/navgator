//! The things that the user copied, on the disk of this Mac and nowhere else.

use super::{swatch, what::What};
use crate::{paths, tools::generator::bytes as random, world::Mac};
use navgator_core::{
    problem::Problem,
    sync::Held,
    world::{Place, World},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use siphasher::sip::SipHasher24;
use std::{
    collections::{BTreeSet, HashSet},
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
    /// How many to keep (0 keeps all of them). What is too much goes a day after the change
    #[schemars(title = "Keep at most")]
    pub most: usize,
    /// How many of them can be pictures (0 is no limit). What is too much goes a day after the change
    #[schemars(title = "Pictures at most")]
    pub pictures: usize,
    /// How long a copied thing stays (days, 0 is for ever). What is too old goes a day after the change
    #[schemars(title = "Keep for")]
    pub days: u32,
    #[schemars(title = "Find copied pictures by the text in them (OCR)")]
    pub text: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self { most: 500, pictures: 100, days: 90, text: false }
    }
}

impl Limits {
    /// Nobody said yet what can go, so nothing does.
    const UNKNOWN: Self = Self { most: 0, pictures: 0, days: 0, text: false };
}

/// How much has room. 0 is no limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Room {
    most: usize,
    pictures: usize,
    days: u32,
}

impl From<Limits> for Room {
    fn from(Limits { most, pictures, days, .. }: Limits) -> Self {
        Self { most, pictures, days }
    }
}

impl Room {
    /// Room for what fits into either.
    fn or(self, other: Self) -> Self {
        fn wide<T: Ord + Default>(one: T, two: T) -> T {
            if one == T::default() || two == T::default() {
                T::default()
            } else {
                one.max(two)
            }
        }
        Self {
            most: wide(self.most, other.most),
            pictures: wide(self.pictures, other.pictures),
            days: wide(self.days, other.days),
        }
    }
}

/// A form writes each value that the user passes, and nothing brings a clip back.
/// So less room counts only once it stayed the same for a day.
#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Rule {
    asked: Room,
    since: i64,
    /// What counts now: all that was asked for since the last day without a change.
    counts: Room,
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

/// What the user marked as secret, to know it again and not to have it: a few bits
/// of a hash (SipHash-2-4) with a key that only this file has. About one text in a
/// million has the same bits, so they prove nothing about a guess.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Secrets {
    pub(super) key: [u8; 16],
    prints: BTreeSet<u32>,
}

impl Secrets {
    pub fn is_empty(&self) -> bool {
        self.prints.is_empty()
    }

    pub fn len(&self) -> usize {
        self.prints.len()
    }

    /// Space around it is no part of a secret.
    fn print(&self, text: &str) -> u32 {
        (SipHasher24::new_with_key(&self.key).hash(text.trim().as_bytes()) >> 44) as u32
    }

    fn has(&self, text: &str) -> bool {
        self.prints.contains(&self.print(text))
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Store {
    /// The newest first.
    pub clips: Vec<Clip>,
    #[serde(default, skip_serializing_if = "Secrets::is_empty")]
    pub secrets: Secrets,
    /// The user does not want it to look for now.
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    next: u64,
    /// When someone looked at the clock last.
    #[serde(default)]
    seen: i64,
    /// When the clock jumped last. Nothing is too old until a day later.
    #[serde(default)]
    pub(super) jumped: i64,
    #[serde(default)]
    rule: Rule,
}

impl Store {
    pub fn parse(text: Option<String>) -> Result<Self, Problem> {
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

    /// Forget the text, and do not keep it again.
    pub fn hide(&mut self, text: &str) -> Result<(), Problem> {
        if self.secrets.key == [0; 16] {
            self.secrets.key = random()?;
        }
        self.secrets.prints.insert(self.secrets.print(text));
        let is = |body: &Body| matches!(body, Body::Text(one) if one.trim() == text.trim());
        self.clips.retain(|clip| !is(&clip.body));
        Ok(())
    }

    /// What was copied before comes to the front and stays the same clip. A secret
    /// stays out, and so does everything while the history is paused.
    pub fn put(&mut self, body: Body, from: Option<String>, at: i64) {
        if self.paused || matches!(&body, Body::Text(text) if self.secrets.has(text)) {
            return;
        }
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

    /// The clock says this now. More than a day since the last look is a jump: the
    /// Mac was off, or its clock is wrong.
    fn tick(&mut self, now: i64) {
        // Two looks that agree, on a Mac that is on for an hour now and then.
        let agrees = self.seen < self.jumped + DAY
            && (self.jumped + DAY..self.jumped + 30 * DAY).contains(&now);
        if now.abs_diff(self.seen) > DAY as u64 && !agrees {
            self.jumped = now;
        }
        self.seen = now;
    }

    /// The rule now that this is asked for. A day that the clock jumped over was
    /// none.
    fn rule(&self, now: i64, asked: Room) -> Rule {
        let Rule { asked: last, since, counts } = self.rule;
        let since = since.min(now);
        if asked != last {
            return Rule { asked, since: now, counts: asked.or(counts) };
        }
        let counts = if now >= since.max(self.jumped) + DAY { asked } else { counts };
        Rule { asked, since, counts }
    }

    /// Whether each clip has room.
    fn stay(&self, now: i64, limits: Room) -> Vec<bool> {
        let within = |count: usize, limit: usize| limit == 0 || count <= limit;
        let long = i64::from(limits.days) * DAY;
        let ages = long > 0 && now >= self.jumped + DAY;
        let (mut all, mut pictures) = (0, 0);
        let stays = self.clips.iter().map(|clip| {
            all += 1;
            let picture = matches!(clip.body, Body::Picture { .. });
            pictures += usize::from(picture);
            clip.kept
                || within(all, limits.most)
                    && (!ages || now - clip.at < long)
                    && (!picture || within(pictures, limits.pictures))
        });
        stays.collect()
    }

    /// Something is too old or too much by now, or it is time to note the clock.
    pub fn is_due(&self, now: i64, limits: Limits) -> bool {
        let looked = (0..DAY / 4).contains(&now.saturating_sub(self.seen));
        let rule = self.rule(now, limits.into());
        let news = (rule.asked, rule.counts) != (self.rule.asked, self.rule.counts);
        !self.clips.is_empty() && (!looked || news) || self.stay(now, rule.counts).contains(&false)
    }

    /// Let go of what is too old or too much.
    fn trim(&mut self, now: i64) {
        let mut stay = self.stay(now, self.rule.counts).into_iter();
        self.clips.retain(|_| stay.next().unwrap_or(true));
    }

    /// Everything that changes it goes through here.
    pub fn turn<T>(
        &mut self,
        now: i64,
        limits: Limits,
        work: impl FnOnce(&mut Self) -> Result<T, Problem>,
    ) -> Result<T, Problem> {
        self.tick(now);
        let result = work(self)?;
        self.rule = self.rule(now, limits.into());
        self.trim(now);
        Ok(result)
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
            limits: Mutex::new(Limits::UNKNOWN),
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
            let had = store.pictures();
            let result = store.turn(world.now(), limits, work.take().ok_or_else(failed)?)?;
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
