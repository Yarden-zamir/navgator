//! Paths as people write and read them.

use navgator_core::plugin::Suggestion;
use std::{
    env,
    fs::{self, DirEntry, File, OpenOptions, Permissions},
    io::{self, ErrorKind, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_default())
}

/// `~/code` as a full path. `None` when it does not start at the top.
pub fn full(text: &str) -> Option<PathBuf> {
    let text = text.trim();
    let path = match text.strip_prefix('~') {
        Some("") => home(),
        Some(rest) => home().join(rest.strip_prefix('/')?),
        None => PathBuf::from(text),
    };
    path.is_absolute().then_some(path)
}

/// `~/code` for a folder in the home folder.
pub fn show(path: &Path) -> String {
    show_in(&home(), path)
}

/// The same with another home folder.
pub fn show_in(home: &Path, path: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// What is in a folder. Nothing when there is no such folder.
pub fn entries(folder: &Path) -> io::Result<Vec<DirEntry>> {
    match std::fs::read_dir(folder) {
        Ok(entries) => entries.collect(),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

/// Without links, also for something that does not exist (any more).
pub fn real(path: &Path) -> PathBuf {
    if let Ok(path) = path.canonicalize() {
        return path;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => real(parent).join(name),
        _ => path.to_path_buf(),
    }
}

/// Open a file to read it, and only a normal one: a pipe waits for someone who
/// writes, and a device has no end.
pub fn open(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        // Without it, the system waits at a pipe before we can look at it.
        .custom_flags(libc::O_NONBLOCK)
        .open(path)?;
    let kind = file.metadata()?.file_type();
    match kind.is_dir() {
        _ if kind.is_file() => Ok(file),
        true => Err(ErrorKind::IsADirectory.into()),
        false => Err(io::Error::new(ErrorKind::InvalidInput, "It is not a normal file")),
    }
}

/// All of a normal file with at most this many bytes.
pub fn read(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    // It can grow while we read.
    open(path)?.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(io::Error::new(ErrorKind::FileTooLarge, "It is too large"));
    }
    Ok(bytes)
}

/// The same for a text. Every file that is not ours is read with one of these
/// two, or from the start of what [`open`] gives.
pub fn text(path: &Path, most: u64) -> io::Result<String> {
    String::from_utf8(read(path, most)?)
        .map_err(|error| io::Error::new(ErrorKind::InvalidData, error))
}

/// A folder of ours that no other account of this Mac can look into.
pub fn private(folder: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    let mode = fs::metadata(folder)?.permissions().mode();
    if mode & 0o077 != 0 {
        fs::set_permissions(folder, Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Write a file that only the user can read, in a folder of ours that only they
/// can open. Nobody sees a half of it, and others may write the same file now.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    private(path.parent().ok_or(ErrorKind::InvalidInput)?)?;
    beside(path, bytes, Some(Permissions::from_mode(0o600)))
}

/// Write next to the file, then move it into place. Without `mode`, it is like
/// every new file of the user.
pub(crate) fn beside(path: &Path, bytes: &[u8], mode: Option<Permissions>) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let folder = path.parent().ok_or(ErrorKind::InvalidInput)?;
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let new = folder.join(format!(".new-{}-{number}", process::id()));
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // Closed from its first moment.
    options.mode(if mode.is_some() { 0o600 } else { 0o666 });
    let done = options.open(&new).and_then(|mut file| {
        if let Some(mode) = mode {
            file.set_permissions(mode)?;
        }
        file.write_all(bytes)?;
        fs::rename(&new, path)
    });
    if done.is_err() {
        // The first error counts; this only cleans up.
        let _ = fs::remove_file(&new);
    }
    done
}

/// The real path of something in `folder`, after all links. `None` when it is
/// elsewhere, and then nobody looked for it on the disk.
pub fn inside(folder: &Path, path: &Path) -> Option<PathBuf> {
    let real = folder.canonicalize().ok()?;
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => drop(plain.pop()),
            Component::CurDir => {}
            part => plain.push(part),
        }
    }
    if !plain.starts_with(folder) && !plain.starts_with(&real) {
        return None;
    }
    plain.canonicalize().ok().filter(|path| path.starts_with(&real))
}

/// The top of the checkout around a file, else its folder. A repo of the whole
/// home folder says nothing about what lies in it.
pub fn project(file: &Path) -> Option<PathBuf> {
    let folder = file.parent()?;
    let home = home();
    let mut above = folder.ancestors().take_while(|at| *at != home);
    let top = above.find(|at| at.join(".git").exists());
    Some(top.unwrap_or(folder).to_path_buf())
}

/// "3 repos", "1 repo".
pub fn count(number: usize, one: &str) -> String {
    let end = match (number, one) {
        (1, _) => "",
        (_, "branch") => "es",
        _ => "s",
    };
    format!("{number} {one}{end}")
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64)
}

/// "3 days ago".
pub fn ago(time: i64) -> String {
    let seconds = now().saturating_sub(time);
    let (size, word) = match seconds {
        ..60 => return "now".to_string(),
        60..3_600 => (60, "minute"),
        3_600..86_400 => (3_600, "hour"),
        86_400..604_800 => (86_400, "day"),
        604_800..2_592_000 => (604_800, "week"),
        2_592_000..31_536_000 => (2_592_000, "month"),
        _ => (31_536_000, "year"),
    };
    format!("{} ago", count((seconds / size) as usize, word))
}

/// Folders that continue what the user typed.
pub fn suggest(text: &str) -> Vec<Suggestion> {
    const MOST: usize = 20;
    let Some(typed) = full(if text.is_empty() { "~/" } else { text }) else {
        return Vec::new();
    };
    let (folder, start) = if text.is_empty() || text.ends_with('/') || text == "~" {
        (typed.as_path(), String::new())
    } else {
        let start = typed.file_name().unwrap_or_default().to_string_lossy();
        (typed.parent().unwrap_or(&typed), start.to_lowercase())
    };
    // No such folder means nothing to suggest; the outlook says what is wrong.
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut found = entries
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let fits = name.to_lowercase().starts_with(&start)
                && (!name.starts_with('.') || start.starts_with('.'));
            let path = entry.path();
            (fits && path.is_dir()).then(|| Suggestion::new(show(&path)).label(name))
        })
        .collect::<Vec<_>>();
    found.sort_by_key(|one| one.label.to_lowercase());
    found.truncate(MOST);
    found
}

/// For tests: a file that nobody ever writes to.
#[cfg(test)]
pub fn pipe(path: &Path) {
    let made = std::process::Command::new("/usr/bin/mkfifo").arg(path).status();
    assert!(made.expect("it runs").success());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    // spec: docs/specs/strangers.md#5
    #[test]
    fn only_a_normal_file_of_a_sensible_size_is_read() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = folder.path().join("a");
        fs::write(&file, "tide").expect("writable");
        assert_eq!(read(&file, 4).expect("it is small"), b"tide");
        assert!(read(&file, 3).is_err());
        assert_eq!(text(&file, 4).expect("it is a text"), "tide");
        fs::write(&file, [0xff]).expect("writable");
        let wrong = |path: &Path| text(path, 4).expect_err("no text").kind();
        assert_eq!(wrong(&file), ErrorKind::InvalidData);
        assert_eq!(wrong(folder.path()), ErrorKind::IsADirectory);
        assert_eq!(wrong(&folder.path().join("gone")), ErrorKind::NotFound);
        let fifo = folder.path().join("pipe");
        pipe(&fifo);
        for odd in [&fifo, folder.path(), Path::new("/dev/zero")] {
            assert!(read(odd, 10).is_err(), "{}", odd.display());
        }
    }

    // spec: docs/specs/user-data.md#6
    #[test]
    fn a_file_of_ours_is_for_the_user_alone() {
        let all = tempfile::tempdir().expect("a folder");
        let mode = |path: &Path| fs::metadata(path).expect("there").permissions().mode() & 0o777;
        let (folder, file) = (all.path().join("a"), all.path().join("a/b.png"));
        // One of an older version is open.
        fs::create_dir(&folder).expect("a folder");
        fs::write(&file, "old").expect("writable");
        for (path, mode) in [(&folder, 0o755), (&file, 0o644)] {
            fs::set_permissions(path, Permissions::from_mode(mode)).expect("changed");
        }
        replace(&file, b"tide").expect("it works");
        replace(&folder.join("new/c.png"), b"tide").expect("it works");
        for path in ["a", "a/new"] {
            assert_eq!(mode(&all.path().join(path)), 0o700, "{path}");
        }
        for path in ["a/b.png", "a/new/c.png"] {
            assert_eq!(mode(&all.path().join(path)), 0o600, "{path}");
        }
        assert_eq!(fs::read(&file).expect("there"), b"tide");
        // A folder stands in the way, and nothing is left over.
        assert!(replace(&folder.join("new"), b"tide").is_err());
        assert_eq!(fs::read_dir(&folder).expect("a folder").count(), 2);
    }

    #[test]
    fn a_path_cannot_leave_its_folder() {
        let all = tempfile::tempdir().expect("a folder");
        let (mine, other) = (all.path().join("acorn"), all.path().join("acorn-two"));
        for folder in [&mine, &other] {
            fs::create_dir_all(folder.join("docs")).expect("a folder");
            fs::write(folder.join("a.png"), "x").expect("writable");
        }
        symlink(other.join("a.png"), mine.join("link.png")).expect("a link");
        symlink(&other, mine.join("there")).expect("a link");
        let real = mine.canonicalize().expect("it is there");
        let found = |path: &str| inside(&mine, &mine.join(path));
        assert_eq!(found("docs/../a.png"), Some(real.join("a.png")));
        assert_eq!(inside(&mine, &real.join("a.png")), Some(real.join("a.png")));
        for out in ["../acorn-two/a.png", "link.png", "there/a.png", "/etc/hosts", "no.png"] {
            assert_eq!(found(out), None, "{out}");
        }
        assert_eq!(project(&mine.join("docs/a.md")), Some(mine.join("docs")));
        fs::create_dir(mine.join(".git")).expect("a folder");
        assert_eq!(project(&mine.join("docs/a.md")), Some(mine.clone()));
    }
}
