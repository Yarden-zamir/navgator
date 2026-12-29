//! Every file name of this Mac, from the list that Tinycast keeps. It serves
//! when Spotlight is off, so that nothing has to read the whole disk again.

use crate::files::paths;
use std::{
    cmp::Reverse,
    collections::HashSet,
    fs,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    slice, thread,
};

const PLACE: &str = "Library/Application Support/com.abueammar.tinycast/FileIndex/index.bin";
const HEADER: usize = 96;
const MAGIC: u64 = 0x3130_5844_4946_4354;
const VERSION: u32 = 2;
/// Of the names that fit, these many are looked at.
const TRIED: usize = 20_000;
const KEPT: usize = 400;
/// New files land here, and the list learns of them only hours later.
const FRESH: &[&str] = &["Desktop", "Documents", "Downloads"];

/// A read-only view of the file. Tinycast replaces it and never writes into
/// it, so the view stays whole.
struct Map {
    at: *mut libc::c_void,
    size: usize,
}

// SAFETY: nobody writes to the memory, so any thread may read it.
unsafe impl Sync for Map {}

impl Map {
    fn of(path: &Path) -> Option<Self> {
        let file = fs::File::open(path).ok()?;
        let size = usize::try_from(file.metadata().ok()?.len()).ok()?;
        if size < HEADER {
            return None;
        }
        // SAFETY: a new private view of an open file. It outlives the file.
        let at = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                file.as_raw_fd(),
                0,
            )
        };
        (at != libc::MAP_FAILED).then_some(Self { at, size })
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: the view has this size and lives as long as `self`.
        unsafe { slice::from_raw_parts(self.at.cast(), self.size) }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: made by `mmap` with this size, and nobody borrows it now.
        unsafe { libc::munmap(self.at, self.size) };
    }
}

fn u32_at(part: &[u8], at: usize) -> Option<u32> {
    let bytes = part.get(at * 4..at * 4 + 4)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

fn u64_at(part: &[u8], at: usize) -> Option<u64> {
    let bytes = part.get(at * 8..at * 8 + 8)?;
    Some(u64::from_le_bytes(bytes.try_into().ok()?))
}

/// The parts of the list that a search needs.
struct Names<'a> {
    roots: usize,
    entries: usize,
    count: usize,
    name_of: &'a [u8],
    changed: &'a [u8],
    prior: &'a [u8],
    block_start: &'a [u8],
    block_owner: &'a [u8],
    blocks: usize,
    name_end: &'a [u8],
    text: &'a [u8],
}

impl<'a> Names<'a> {
    fn of(bytes: &'a [u8]) -> Option<Self> {
        if u64_at(bytes, 0)? != MAGIC || u32_at(bytes, 2)? != VERSION {
            return None;
        }
        let roots = u32_at(bytes, 3)? as usize;
        let number = |at: usize| usize::try_from(u64_at(bytes, at)?).ok();
        let (entries, folders) = (number(2)?, number(3)?);
        let (blocks, count, text) = (number(4)?, number(5)?, number(6)?);
        let words = entries.div_ceil(64);
        let sizes = [
            (4, entries),
            (4, entries),
            (1, entries),
            (8, words),
            (4, words),
            (4, folders),
            (4, folders),
            (4, folders),
            (4, blocks),
            (4, blocks),
            (4, count),
            (8, count),
            (1, text),
        ];
        let mut parts = Vec::new();
        let mut at = HEADER;
        for (size, count) in sizes {
            let end = at.checked_add(count.checked_mul(size)?)?;
            parts.push(bytes.get(at..end)?);
            at = end.checked_next_multiple_of(8)?;
        }
        (at == bytes.len()).then_some(Self {
            roots,
            entries,
            count,
            name_of: parts[0],
            changed: parts[1],
            prior: parts[2],
            block_start: parts[8],
            block_owner: parts[9],
            blocks,
            name_end: parts[10],
            text: parts[12],
        })
    }

    fn name(&self, id: usize) -> Option<&'a str> {
        let start = match id {
            0 => 0,
            id => u32_at(self.name_end, id - 1)? as usize,
        };
        let end = u32_at(self.name_end, id)? as usize;
        std::str::from_utf8(self.text.get(start..end)?).ok()
    }

    fn name_at(&self, entry: usize) -> Option<&'a str> {
        self.name(u32_at(self.name_of, entry)? as usize)
    }

    /// The folder that an entry is in. Only the first entry of each folder is
    /// in the list.
    fn above(&self, entry: usize) -> Option<usize> {
        let (mut low, mut high) = (0, self.blocks);
        while low < high {
            let middle = (low + high) / 2;
            if u32_at(self.block_start, middle)? as usize <= entry {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        let owner = u32_at(self.block_owner, low.checked_sub(1)?)? as usize;
        // A folder comes before what is in it, so a damaged list ends too.
        (owner < entry).then_some(owner)
    }

    fn path(&self, mut entry: usize) -> Option<PathBuf> {
        let mut names = Vec::new();
        while entry >= self.roots {
            names.push(self.name_at(entry)?);
            entry = self.above(entry)?;
        }
        let mut path = PathBuf::from(self.name_at(entry)?);
        path.extend(names.into_iter().rev());
        Some(path)
    }

    /// How well each name fits, and 0 for those that do not.
    fn fits(&self, fit: &(dyn Fn(&str) -> u32 + Sync)) -> Vec<u32> {
        let mut fits = vec![0; self.count];
        let threads = thread::available_parallelism().map_or(4, |count| count.get().min(6));
        let part = self.count.div_ceil(threads).max(1);
        thread::scope(|scope| {
            for (at, fits) in fits.chunks_mut(part).enumerate() {
                scope.spawn(move || {
                    for (id, slot) in (at * part..).zip(fits) {
                        *slot = self.name(id).map_or(0, fit);
                    }
                });
            }
        });
        fits
    }

    fn best(
        &self,
        fit: &(dyn Fn(&str) -> u32 + Sync),
        dull: &dyn Fn(&Path) -> bool,
    ) -> Vec<PathBuf> {
        let fits = self.fits(fit);
        let mut found = (self.roots..self.entries)
            .filter_map(|entry| {
                let fit = *fits.get(u32_at(self.name_of, entry)? as usize)?;
                let order = || Some((self.prior.get(entry)?, u32_at(self.changed, entry)?));
                (fit > 0).then(|| Some((fit, order()?, entry)))?
            })
            .collect::<Vec<_>>();
        found.sort_unstable_by_key(|order| Reverse(*order));
        found
            .into_iter()
            .take(TRIED)
            .filter_map(|(.., entry)| self.path(entry))
            .filter(|path| !dull(path))
            .take(KEPT)
            .collect()
    }
}

/// What lies in the folders where new files land, as it is now.
fn fresh(home: &Path) -> Vec<PathBuf> {
    let folders = FRESH.iter().map(|name| home.join(name));
    let entries = folders.filter_map(|folder| fs::read_dir(folder).ok());
    entries.flatten().flatten().map(|at| at.path()).collect()
}

/// Whether the user put it there, and not a tool or a checkout.
pub fn is_own(path: &Path) -> bool {
    let place = path.strip_prefix(paths::home());
    place.is_ok_and(|place| FRESH.iter().any(|name| place.starts_with(name)))
}

/// The files whose names fit best. `None` when there is no list to search.
pub fn search(
    fit: &(dyn Fn(&str) -> u32 + Sync),
    dull: &dyn Fn(&Path) -> bool,
) -> Option<Vec<PathBuf>> {
    search_in(&paths::home(), fit, dull)
}

fn search_in(
    home: &Path,
    fit: &(dyn Fn(&str) -> u32 + Sync),
    dull: &dyn Fn(&Path) -> bool,
) -> Option<Vec<PathBuf>> {
    let map = Map::of(&home.join(PLACE))?;
    let mut found = Names::of(map.bytes())?.best(fit, dull);
    let known = found.iter().cloned().collect::<HashSet<_>>();
    let new = fresh(home).into_iter().filter(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        fit(&name) > 0 && !dull(path) && !known.contains(path)
    });
    found.extend(new);
    Some(found)
}

/// The files that changed last where the user keeps new ones.
pub fn latest(dull: &dyn Fn(&Path) -> bool) -> Vec<(PathBuf, i64)> {
    let found = fresh(&paths::home()).into_iter().filter_map(|path| {
        let about = fs::metadata(&path).ok()?;
        (about.is_file() && !dull(&path)).then(|| (path, about.mtime()))
    });
    let mut found = found.collect::<Vec<_>>();
    found.sort_by_key(|(_, changed)| Reverse(*changed));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `/h` holds the folder `docs` and `tide.txt`; `docs` holds `tide.pdf`.
    fn list() -> Vec<u8> {
        let names = ["/h", "docs", "tide.txt", "tide.pdf"];
        let mut bytes = Vec::new();
        bytes.extend(MAGIC.to_le_bytes());
        bytes.extend(VERSION.to_le_bytes());
        bytes.extend(1_u32.to_le_bytes());
        for number in [4_u64, 2, 2, 4, 22, 0, 0, 0] {
            bytes.extend(number.to_le_bytes());
        }
        bytes.resize(HEADER, 0);
        let mut part = |data: Vec<u8>| {
            bytes.extend(data);
            bytes.resize(bytes.len().next_multiple_of(8), 0);
        };
        let small = |all: &[u32]| all.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>();
        part(small(&[0, 1, 2, 3]));
        part(small(&[0, 0, 5, 9]));
        part(vec![2; 4]);
        part(3_u64.to_le_bytes().to_vec());
        part(small(&[0]));
        part(small(&[1, 3]));
        part(small(&[2, 1]));
        part(small(&[4, 4]));
        part(small(&[1, 3]));
        part(small(&[0, 1]));
        part(small(&[2, 6, 14, 22]));
        part(vec![0; 32]);
        part(names.concat().into_bytes());
        bytes
    }

    fn tide(name: &str) -> u32 {
        u32::from(name.contains("tide"))
    }

    #[test]
    fn a_name_in_the_list_becomes_a_path() {
        let bytes = list();
        let names = Names::of(&bytes).unwrap();
        let found = names.best(&tide, &|_| false);
        let wanted = ["/h/docs/tide.pdf", "/h/tide.txt"].map(PathBuf::from);
        assert_eq!(found, wanted);
        let found = names.best(&tide, &|path| path.starts_with("/h/docs"));
        assert_eq!(found, [PathBuf::from("/h/tide.txt")]);
    }

    #[test]
    fn a_damaged_or_newer_list_is_no_list() {
        let bytes = list();
        assert!(Names::of(&bytes[..bytes.len() - 8]).is_none());
        let mut newer = bytes.clone();
        newer[8] = 3;
        assert!(Names::of(&newer).is_none());
        let mut huge = bytes;
        huge[16..24].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(Names::of(&huge).is_none());
    }

    #[test]
    fn a_file_that_is_newer_than_the_list_is_found() {
        let home = tempfile::tempdir().unwrap();
        let at = home.path().join(PLACE);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::create_dir(home.path().join("Desktop")).unwrap();
        let new = home.path().join("Desktop/new tide.png");
        fs::write(&new, "").unwrap();
        assert_eq!(search_in(home.path(), &tide, &|_| false), None);
        fs::write(at, list()).unwrap();
        let found = search_in(home.path(), &tide, &|_| false).unwrap();
        assert_eq!(found.len(), 3);
        assert!(found.contains(&new));
    }
}
