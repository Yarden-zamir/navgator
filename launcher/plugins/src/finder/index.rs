//! The names of all files, in one flat file that is searched where it lies.
//!
//! A home folder of a developer has millions of files and few names: each name
//! is there once, with a mask of its letters, and a file is one number. So a
//! search looks at a few hundred thousand masks, and reads only the names that
//! can fit.

use crate::paths;
use memchr::memmem;
use std::{
    cmp::Reverse,
    collections::HashMap,
    fs, io,
    mem::size_of,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    slice, thread,
};

const MAGIC: u64 = u64::from_le_bytes(*b"navfile1");
/// Numbers of 8 bytes at the start.
const HEAD: usize = 8;
/// Of the files that fit, these many are worth a comparison.
const TRIED: usize = 4_000;
/// Of all that fit, the best of these many can still be copies.
const BEST: usize = TRIED * 8;
/// Files with one name are mostly copies of each other in other checkouts.
const SAME: usize = 24;
/// A search has fewer words, and the others are not worth a second pass.
const WORDS: usize = 8;
/// A top folder has none above it.
const NONE: u32 = u32::MAX;

/// The letters that a small text has. Of what is not here, nobody can tell.
pub fn mask(small: &str) -> u64 {
    small.bytes().fold(0, |mask, byte| {
        mask | match byte {
            b'a'..=b'z' => 1 << (byte - b'a'),
            b'0'..=b'9' => 1 << (26 + byte - b'0'),
            b'.' => 1 << 36,
            b'-' => 1 << 37,
            b'_' => 1 << 38,
            b' ' => 1 << 39,
            0x80.. => 1 << 40,
            _ => 0,
        }
    })
}

/// The list while it is made. Each folder comes after the one that it is in,
/// and all that are in one folder stand together.
#[derive(Debug, Default, PartialEq)]
pub struct List {
    pub event: u64,
    /// Unix seconds.
    pub made: u64,
    /// When the dates of all folders were compared the last time.
    pub dated: u64,
    /// Nanoseconds. A folder changes when a name in it comes or goes.
    pub changed: Vec<i64>,
    pub masks: Vec<u64>,
    pub folders: Vec<u32>,
    pub above: Vec<u32>,
    /// Where the files of each folder begin.
    pub first: Vec<u32>,
    pub files: Vec<u32>,
    /// Where each name ends.
    pub ends: Vec<u32>,
    pub text: Vec<u8>,
}

impl List {
    pub fn name(&mut self, name: &str) -> u32 {
        let id = self.ends.len() as u32;
        self.text.extend_from_slice(name.as_bytes());
        self.ends.push(self.text.len() as u32);
        self.masks.push(mask(&name.to_lowercase()));
        id
    }

    pub fn folder(&mut self, name: u32, above: Option<u32>, changed: i64) -> u32 {
        let id = self.folders.len() as u32;
        self.folders.push(name);
        self.above.push(above.unwrap_or(NONE));
        self.changed.push(changed);
        self.first.push(self.files.len() as u32);
        id
    }

    pub fn view(&self) -> View<'_> {
        View {
            event: self.event,
            made: self.made,
            dated: self.dated,
            changed: &self.changed,
            masks: &self.masks,
            folders: &self.folders,
            above: &self.above,
            first: &self.first,
            files: &self.files,
            ends: &self.ends,
            text: &self.text,
        }
    }

    /// Put it beside the old one and then in its place, so that nobody ever
    /// sees a half.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let counts = [self.folders.len(), self.files.len(), self.ends.len(), self.text.len()];
        let mut bytes = Vec::with_capacity(
            64 + counts[0] * 20 + counts[1] * 4 + counts[2] * 12 + counts[3] + 64,
        );
        for number in [MAGIC, self.event, self.made] {
            bytes.extend(number.to_le_bytes());
        }
        for count in counts {
            bytes.extend((count as u64).to_le_bytes());
        }
        bytes.extend(self.dated.to_le_bytes());
        self.changed.iter().for_each(|number| bytes.extend(number.to_le_bytes()));
        self.masks.iter().for_each(|number| bytes.extend(number.to_le_bytes()));
        for part in [&self.folders, &self.above, &self.first, &self.files, &self.ends] {
            part.iter().for_each(|number| bytes.extend(number.to_le_bytes()));
        }
        bytes.extend(&self.text);
        // It says where the files of the user are, so it is for them alone.
        paths::replace(path, &bytes)
    }
}

/// The list to search in, wherever it lies.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub event: u64,
    pub made: u64,
    pub dated: u64,
    pub changed: &'a [i64],
    pub masks: &'a [u64],
    pub folders: &'a [u32],
    pub above: &'a [u32],
    pub first: &'a [u32],
    pub files: &'a [u32],
    pub ends: &'a [u32],
    pub text: &'a [u8],
}

/// What a search wants, in small letters.
pub struct Ask<'a> {
    pub words: &'a [String],
    pub ends: &'a [String],
    /// How well a name in small letters fits that has this word there. More is
    /// better.
    pub fit: fn(name: &str, word: &str, at: usize) -> u32,
    /// Nobody wants to see it, however well it fits.
    pub dull: fn(&Path) -> bool,
    /// So many are enough.
    pub most: usize,
}

impl Ask<'_> {
    fn ends_well(&self, small: &str) -> bool {
        let end = small.rsplit_once('.').map(|(_, end)| end);
        self.ends.is_empty() || self.ends.iter().any(|one| Some(one.as_str()) == end)
    }

    pub fn all(&self) -> u8 {
        (1_u16 << self.words.len().min(WORDS)).wrapping_sub(1) as u8
    }

    /// The words that a name has, of those that `can` be in it, and how well it
    /// fits. It can only stand in the way of others when it does not fit.
    pub fn look(&self, name: &str, can: impl Fn(usize) -> bool) -> (u8, u8) {
        let small = name.to_lowercase();
        let (mut held, mut fit) = (0, 0);
        for (word, text) in self.words.iter().enumerate().filter(|(word, _)| can(*word)) {
            if let Some(at) = memmem::find(small.as_bytes(), text.as_bytes()) {
                held |= 1_u8.checked_shl(word as u32).unwrap_or_default();
                fit += (self.fit)(&small, text, at);
            }
        }
        if held == 0 || !self.ends_well(&small) {
            return (held, 0);
        }
        (held, (fit / 10).clamp(1, 255) as u8)
    }
}

impl<'a> View<'a> {
    pub fn name(&self, id: u32) -> Option<&'a str> {
        let id = id as usize;
        let start = if id == 0 { 0 } else { *self.ends.get(id - 1)? as usize };
        std::str::from_utf8(self.text.get(start..*self.ends.get(id)? as usize)?).ok()
    }

    pub fn files_of(&self, folder: usize) -> &'a [u32] {
        let start = self.first.get(folder).map_or(0, |at| *at as usize);
        let end = self.first.get(folder + 1).map_or(self.files.len(), |at| *at as usize);
        self.files.get(start..end).unwrap_or_default()
    }

    /// The folders in a folder. They stand together, in the order of theirs.
    pub fn folders_of(&self, folder: usize) -> std::ops::Range<usize> {
        let below = self.above.get(1..).unwrap_or_default();
        let place = |id: usize| 1 + below.partition_point(|above| (*above as usize) < id);
        place(folder)..place(folder + 1)
    }

    pub fn path(&self, folder: usize) -> Option<PathBuf> {
        let (mut names, mut at) = (Vec::with_capacity(16), folder);
        loop {
            names.push(self.name(*self.folders.get(at)?)?);
            let above = *self.above.get(at)?;
            if above == NONE {
                return Some(names.into_iter().rev().collect());
            }
            // One comes after what it is in, so a damaged list ends too.
            at = Some(above as usize).filter(|above| *above < at)?;
        }
    }

    pub fn find(&self, path: &Path) -> Option<usize> {
        let top = self.name(*self.folders.first()?)?;
        let mut at = 0;
        for part in path.strip_prefix(top).ok()? {
            let part = part.to_str()?;
            at = self.folders_of(at).find(|id| self.name(self.folders[*id]) == Some(part))?;
        }
        Some(at)
    }

    /// Look at each name once, on some processors.
    fn looks(&self, ask: &Ask) -> Vec<(u8, u8)> {
        let masks = ask.words.iter().map(|word| mask(word)).collect::<Vec<_>>();
        let mut looks = vec![(0, 0); self.masks.len()];
        let part = self.masks.len().div_ceil(threads()).max(4_096);
        thread::scope(|scope| {
            for (at, looks) in looks.chunks_mut(part).enumerate() {
                let masks = &masks;
                scope.spawn(move || {
                    for (id, look) in (at * part..).zip(looks) {
                        let own = self.masks[id];
                        let can = |word: usize| own & masks[word] == masks[word];
                        if (0..masks.len()).any(can) {
                            *look = self.name(id as u32).map_or((0, 0), |name| ask.look(name, can));
                        }
                    }
                });
            }
        });
        looks
    }

    /// The files and folders that fit best, the best first. With several words,
    /// some can be in the folders above: a name that has every word is tried first.
    pub fn search(&self, ask: &Ask) -> Vec<(PathBuf, u8)> {
        if ask.words.is_empty() || self.first.len() != self.folders.len() {
            return Vec::new();
        }
        let looks = self.looks(ask);
        let all = ask.all();
        let look = |name: u32| looks.get(name as usize).copied().unwrap_or_default();
        // What the names of a folder and of all above it have.
        let mut over = Vec::new();
        if ask.words.len() > 1 {
            over.reserve(self.folders.len());
            for (name, above) in self.folders.iter().zip(self.above) {
                let above = over.get(*above as usize).copied().unwrap_or_default();
                over.push(above | look(*name).0);
            }
        }
        let over = |folder: u32| over.get(folder as usize).copied().unwrap_or_default();
        let part = self.folders.len().div_ceil(threads()).max(4_096);
        let mut found = thread::scope(|scope| {
            let parts = (0..self.folders.len()).step_by(part).map(|start| {
                scope.spawn(move || {
                    let mut found = Vec::<Hit>::new();
                    for folder in start..(start + part).min(self.folders.len()) {
                        let mut add = |name: u32, around: u8, file: Option<u32>| {
                            let (held, fit) = look(name);
                            if fit > 0 && held | around == all {
                                let new = self.changed.get(folder).copied().unwrap_or_default();
                                found.push((held == all, fit, new, name, folder as u32, file));
                            }
                        };
                        add(self.folders[folder], over(self.above[folder]), None);
                        let around = over(folder as u32);
                        for name in self.files_of(folder) {
                            add(*name, around, Some(*name));
                        }
                        // A common word is in millions of files.
                        if found.len() > BEST * 4 {
                            best(&mut found);
                        }
                    }
                    best(&mut found);
                    found
                })
            });
            let parts = parts.collect::<Vec<_>>().into_iter();
            parts.flat_map(|part| part.join().unwrap_or_default()).collect::<Vec<_>>()
        });
        best(&mut found);
        let (mut same, mut tried) = (HashMap::<u32, usize>::new(), Vec::new());
        let mut rest = &mut found[..];
        // The first ones are mostly enough, and to put all in order takes long.
        // With many copies of one file they are not.
        for count in [TRIED, BEST] {
            let count = count.min(rest.len());
            if count == 0 || tried.len() >= TRIED {
                break;
            }
            rest.select_nth_unstable_by_key(count - 1, order);
            let (first, others) = rest.split_at_mut(count);
            first.sort_unstable_by_key(order);
            tried.extend(first.iter().copied().filter(|(.., name, _, _)| {
                let count = same.entry(*name).or_default();
                *count += 1;
                *count <= SAME
            }));
            rest = others;
        }
        tried.truncate(TRIED);
        tried.sort_by_key(|hit| Reverse(hit.1));
        let paths = tried.into_iter().filter_map(|(_, fit, _, _, folder, file)| {
            let mut path = self.path(folder as usize)?;
            if let Some(file) = file {
                path.push(self.name(file)?);
            }
            Some((path, fit))
        });
        paths.filter(|(path, _)| !(ask.dull)(path)).take(ask.most).collect()
    }
}

/// Every word is in the name, how well it fits, the date of the folder, the
/// name, the folder, and the file when it is one.
type Hit = (bool, u8, i64, u32, u32, Option<u32>);

/// The best first. Equal ones keep their places, whatever is searched.
fn order(hit: &Hit) -> (Reverse<(bool, u8, i64)>, u32, Option<u32>) {
    (Reverse((hit.0, hit.1, hit.2)), hit.4, hit.5)
}

/// Let go of all but the best.
fn best(found: &mut Vec<Hit>) {
    if found.len() > BEST {
        found.select_nth_unstable_by_key(BEST, order);
        found.truncate(BEST);
    }
}

fn threads() -> usize {
    thread::available_parallelism().map_or(4, |count| count.get().min(6))
}

/// A saved list, read by the system only where someone looks.
pub struct Saved {
    at: *mut libc::c_void,
    size: usize,
}

// SAFETY: nobody writes to the memory: a new list is a new file.
unsafe impl Send for Saved {}
// SAFETY: the same.
unsafe impl Sync for Saved {}

impl Saved {
    /// `None` when there is none, or one of another version.
    pub fn open(path: &Path) -> Option<Self> {
        let file = fs::File::open(path).ok()?;
        let size = usize::try_from(file.metadata().ok()?.len()).ok()?;
        if size < HEAD * 8 {
            return None;
        }
        // SAFETY: a new private view of an open file. It outlives the file.
        let at = unsafe {
            let (read, private) = (libc::PROT_READ, libc::MAP_PRIVATE);
            libc::mmap(std::ptr::null_mut(), size, read, private, file.as_raw_fd(), 0)
        };
        let saved = (at != libc::MAP_FAILED).then(|| Self { at, size })?;
        saved.parts().is_some().then_some(saved)
    }

    fn parts(&self) -> Option<View<'_>> {
        // SAFETY: the view has this size and lives as long as `self`.
        let bytes = unsafe { slice::from_raw_parts(self.at.cast::<u8>(), self.size) };
        let mut at = 0;
        let head = part::<u64>(bytes, &mut at, HEAD)?;
        if head[0] != MAGIC {
            return None;
        }
        let count = |at: usize| usize::try_from(head[at]).ok();
        let (folders, files, names, text) = (count(3)?, count(4)?, count(5)?, count(6)?);
        let view = View {
            event: head[1],
            made: head[2],
            dated: head[7],
            changed: part(bytes, &mut at, folders)?,
            masks: part(bytes, &mut at, names)?,
            folders: part(bytes, &mut at, folders)?,
            above: part(bytes, &mut at, folders)?,
            first: part(bytes, &mut at, folders)?,
            files: part(bytes, &mut at, files)?,
            ends: part(bytes, &mut at, names)?,
            text: part(bytes, &mut at, text)?,
        };
        (at == bytes.len()).then_some(view)
    }

    pub fn view(&self) -> View<'_> {
        self.parts().expect("it was whole when it was opened")
    }
}

impl Drop for Saved {
    fn drop(&mut self) {
        // SAFETY: made by `mmap` with this size, and nobody borrows it now.
        unsafe { libc::munmap(self.at, self.size) };
    }
}

trait Number: Copy {}
impl Number for u8 {}
impl Number for u32 {}
impl Number for u64 {}
impl Number for i64 {}

/// The next numbers in the file. Every Mac that runs this has their order.
fn part<'a, T: Number>(bytes: &'a [u8], at: &mut usize, count: usize) -> Option<&'a [T]> {
    let end = at.checked_add(count.checked_mul(size_of::<T>())?)?;
    let part = bytes.get(*at..end)?;
    *at = end;
    // SAFETY: plain numbers have no wrong bits, and the length is right.
    let (before, numbers, after) = unsafe { part.align_to::<T>() };
    (before.is_empty() && after.is_empty()).then_some(numbers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dice::cases;

    // spec: docs/specs/files.md#11
    #[test]
    fn a_saved_list_is_the_same_and_a_damaged_one_is_none() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("list");
        let mut list = List { event: 7, made: 9, dated: 5, ..List::default() };
        let (top, name) = (list.name("/h"), list.name("tide.md"));
        list.folder(top, None, 1);
        list.files.push(name);
        list.save(&path).unwrap();
        let saved = Saved::open(&path).unwrap();
        let view = saved.view();
        assert_eq!((view.event, view.made, view.dated, view.changed), (7, 9, 5, &[1][..]));
        assert_eq!((view.name(view.files_of(0)[0]), view.masks.len()), (Some("tide.md"), 2));
        let bytes = fs::read(&path).unwrap();
        let too_many = [&bytes[..24], &[0xff; 8], &bytes[32..]].concat();
        for broken in [&bytes[..bytes.len() - 1], &[&[0], &bytes[1..]].concat(), &too_many, &[]] {
            fs::write(&path, broken).unwrap();
            assert!(Saved::open(&path).is_none());
        }
    }

    /// Beside the plain way: look at every path, put all in order, leave out the
    /// copies. The last cases have more of them than one look takes.
    // spec: docs/specs/files.md#2,4,6
    #[test]
    fn a_search_finds_what_the_plain_way_finds() {
        cases(300, |dice| {
            let big = dice.roll(20) == 0;
            let mut list = List::default();
            let parts = ["tide", "Tide", "ebbtide", "reef", "moon", "a", "ä"];
            let names = (0..if big { 260 } else { 12 }).map(|at| {
                let own = if at < 4 { String::new() } else { at.to_string() };
                format!("{}{own}{}", dice.pick(&parts), dice.pick(&["", ".md", ".pdf"]))
            });
            let names = names.collect::<std::collections::BTreeSet<_>>();
            let names = names.into_iter().collect::<Vec<_>>();
            let ids = names.iter().map(|name| list.name(name)).collect::<Vec<_>>();
            // A folder comes after the one that it is in.
            let top = list.name("/h");
            list.folder(top, None, 0);
            let (mut above, mut paths) = (0, vec![(PathBuf::from("/h"), 0, None)]);
            for folder in 1..if big { 40 } else { 2 + dice.roll(7) } {
                // No folder has two with one name.
                let name = folder % names.len();
                above += dice.roll(folder - above);
                let path = list.view().path(above).unwrap().join(&names[name]);
                list.folder(ids[name], Some(above as u32), dice.roll(4) as i64);
                paths.push((path.clone(), folder as u32, None));
                for (name, id) in names.iter().zip(&ids).filter(|_| big || dice.coin()) {
                    list.files.push(*id);
                    paths.push((path.join(name), folder as u32, Some(*id)));
                }
            }
            let words =
                dice.some(3, |dice| dice.pick(&["tide", "reef", "a", "ä", "7"]).to_string());
            let ends = dice.some(1, |_| "md".to_string());
            let fit = |_: &str, _: &str, at: usize| if at == 0 { 20 } else { 10 };
            let dull = |path: &Path| path.ends_with("tide.md");
            let ask = Ask { words: &words, ends: &ends, fit, dull, most: 3_000 };

            let path_name = |path: &PathBuf| path.file_name().unwrap().to_owned();
            let small = |path: &Path| path.to_string_lossy().to_lowercase();
            let mut all = Vec::new();
            for (path, folder, file) in &paths {
                let name = small(path.file_name().unwrap().as_ref());
                let fits =
                    words.iter().filter_map(|word| name.find(word)).map(|at| fit("", "", at));
                let (count, fits) = (fits.clone().count(), fits.sum::<u32>());
                let has = words.iter().all(|word| small(path).contains(word));
                if count > 0 && has && (ends.is_empty() || name.ends_with(".md")) {
                    let new = list.changed[*folder as usize];
                    let best = Reverse((count == words.len(), fits, new));
                    all.push((best, *folder, *file, path, name));
                }
            }
            all.sort();
            let mut same = HashMap::new();
            all.retain(|hit| {
                let count = same.entry(path_name(hit.3)).or_insert(0);
                *count += 1;
                *count <= SAME
            });
            all.truncate(TRIED);
            all.sort_by_key(|hit| Reverse(hit.0 .0 .1));
            let all = all.iter().map(|hit| hit.3).filter(|path| !dull(path)).take(3_000);
            let found = list.view().search(&ask).into_iter().map(|(path, _)| path);
            assert_eq!(found.collect::<Vec<_>>(), all.cloned().collect::<Vec<_>>(), "{words:?}");
            for (path, ..) in paths.iter().filter(|(_, _, file)| file.is_none()) {
                let found = list.view().find(path).and_then(|at| list.view().path(at));
                assert_eq!(found.as_ref(), Some(path));
            }
        });
    }
}
