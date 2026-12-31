//! The text in pictures, read by macOS on this Mac and without a network.
//!
//! What macOS needs for it takes 200 MB, and most of that stays until the
//! program ends. So a program of its own reads each picture: this one, started
//! again. It can be stopped, and what a broken picture does to it ends with it.

// spec: docs/specs/picture-text.md

use crate::run::{End, Task};
use navgator_core::{
    item::Inside,
    plugin::{Action, Cancel, Effect, Hand, News, Outcome},
    problem::Problem,
    sync::Held,
};
use navgator_mac::watch::start;
use objc2::{msg_send, rc::autoreleasepool, rc::Retained, runtime::AnyClass, runtime::AnyObject};
use objc2_foundation::{NSArray, NSDictionary, NSError, NSProcessInfo, NSString, NSURL};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    env, fs,
    io::{self, Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Sender},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

/// The action of each plugin with pictures.
pub const COPY: &str = "copy-text";
/// The word that makes this program read one picture and end.
const HELPER: &str = "--text-in-picture";
/// Of one picture. More would make each letter of a search slower.
const MOST: usize = 4_000;
/// For one picture, with other programs in the way.
const PATIENCE: Duration = Duration::from_secs(30);
/// How often a picture is tried, over all starts of the app.
const TRIES: usize = 3;
/// While it reads many, the list hears of them so often.
const TELL: Duration = Duration::from_secs(10);
const TEXT: &str = "txt";
const MISSED: &str = "missed";

/// The program started with [`helper`], so it can be started again to read.
static CAN_READ: AtomicBool = AtomicBool::new(false);
/// Whoever reads in the background has it, so it is one picture at a time.
static ONE: Mutex<()> = Mutex::new(());

/// Call it first in `main`. As the helper, it reads one picture, whose path
/// comes in, and gives the code to end with.
pub fn helper() -> Option<ExitCode> {
    CAN_READ.store(true, Ordering::SeqCst);
    if env::args_os().nth(1)? != HELPER {
        return None;
    }
    let mut path = String::new();
    let text = io::stdin()
        .read_to_string(&mut path)
        .map_err(|error| error.to_string())
        .and_then(|_| read_here(Path::new(&path)));
    let said = text.and_then(|text| {
        io::stdout().write_all(text.as_bytes()).map_err(|error| error.to_string())
    });
    Some(match said {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    })
}

/// What the setting of a plugin says, with the real place of its texts.
pub fn explain(schema: &mut serde_json::Value, folder: &Path, which: &str) {
    schema["properties"]["text"]["description"] = format!(
        "Apple's Vision (VNRecognizeTextRequest) reads {which} once on this Mac, in the background \
         and at low priority (nice). The text is in {}, one .txt file for each picture, mode 0600, \
         at most {MOST} letters. Vision has no Hebrew. Off deletes the text.",
        crate::paths::show(folder)
    )
    .into();
}

/// Whether macOS can look for text in such a file.
pub fn is_picture(path: &Path) -> bool {
    let end = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    ["png", "jpg", "jpeg", "heic", "tiff", "tif", "gif", "bmp", "webp"].contains(&end.as_str())
}

/// Its lines, from the top. It takes its memory with it only when the program
/// ends.
fn read_here(path: &Path) -> Result<String, String> {
    // Linked, it would be loaded with each start of the app.
    // SAFETY: a framework of macOS that stays loaded.
    let found = unsafe {
        let name = c"/System/Library/Frameworks/Vision.framework/Vision";
        !libc::dlopen(name.as_ptr(), libc::RTLD_LAZY).is_null()
    };
    let class = |name| AnyClass::get(name).filter(|_| found).ok_or("macOS cannot read pictures");
    let (request, handler) = (class(c"VNRecognizeTextRequest")?, class(c"VNImageRequestHandler")?);
    autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        // SAFETY: the calls have the types that Vision documents. `new` and
        // `init` give objects that are ours, and the rest of them is checked.
        unsafe {
            let request: Retained<AnyObject> = msg_send![request, new];
            // 0 is the accurate way. The fast one knows six languages.
            let _: () = msg_send![&request, setRecognitionLevel: 0_isize];
            let _: () = msg_send![&request, setAutomaticallyDetectsLanguage: true];
            // Code and names are no words of a language.
            let _: () = msg_send![&request, setUsesLanguageCorrection: false];
            let options = NSDictionary::<NSString, AnyObject>::new();
            let handler: objc2::rc::Allocated<AnyObject> = msg_send![handler, alloc];
            let handler: Retained<AnyObject> =
                msg_send![handler, initWithURL: &*url, options: &*options];
            let requests = NSArray::from_retained_slice(std::slice::from_ref(&request));
            let done: Result<(), Retained<NSError>> =
                msg_send![&handler, performRequests: &*requests, error: _];
            done.map_err(|error| error.localizedDescription().to_string())?;
            let results: Option<Retained<NSArray<AnyObject>>> = msg_send![&request, results];
            let lines = results.iter().flat_map(|all| all.iter()).filter_map(|line| {
                let best: Retained<NSArray<AnyObject>> = msg_send![&line, topCandidates: 1_usize];
                let text: Retained<NSString> = msg_send![&best.firstObject()?, string];
                Some(text.to_string())
            });
            Ok(lines.collect::<Vec<_>>().join("\n"))
        }
    })
}

/// Why there is no text.
#[derive(Debug, PartialEq)]
enum Miss {
    /// Nobody waits any more, or nobody can read here. It counts as no try.
    Stopped,
    Failed(String),
}

type Reader = Box<dyn Fn(&Path, &Cancel, bool) -> Result<String, Miss> + Send + Sync>;

/// Read it in the helper. `behind` lets all others go first.
fn read(path: &Path, cancel: &Cancel, behind: bool) -> Result<String, Miss> {
    let own = env::current_exe().ok().filter(|_| CAN_READ.load(Ordering::SeqCst));
    let mut command = Command::new(own.ok_or(Miss::Stopped)?);
    command.arg(HELPER);
    let task = Task {
        cancel: Some(cancel),
        behind,
        // Others see the arguments of a program.
        input: path.to_string_lossy().into_owned().into_bytes(),
        ..Task::new(command, PATIENCE)
    };
    match task.run() {
        Ok(text) => Ok(String::from_utf8_lossy(&text).into_owned()),
        Err(End::Cancelled) => Err(Miss::Stopped),
        Err(End::Slow) => Err(Miss::Failed("It took too long".to_string())),
        Err(End::Bad { said, .. }) => Err(Miss::Failed(said.join("\n"))),
        Err(_) => Err(Miss::Failed("The program that reads did not start".to_string())),
    }
}

/// For a person who waits. It keeps nothing.
fn copied(text: Result<String, Miss>) -> Result<Outcome, Problem> {
    let no = || Problem::new("Cannot read the text in this picture");
    let text = text.map_err(|miss| match miss {
        Miss::Stopped => no(),
        Miss::Failed(why) => no().because(why).try_again(),
    })?;
    if text.trim().is_empty() {
        return Err(Problem::new("There is no text in this picture"));
    }
    Ok(Outcome::default().then(Effect::Hand { what: Hand::Text(text), paste: false }))
}

pub fn copy_action(rank: i32) -> Action {
    Action::new(COPY, "Copy the text (OCR)", "\u{f031}").rank(rank)
}

/// The text of a picture that nobody keeps the text of.
pub fn copy(path: &Path, cancel: &Cancel) -> Result<Outcome, Problem> {
    copied(read(path, cancel, false))
}

/// A picture to read: a name that changes with what is in it, and its place.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub key: String,
    pub path: PathBuf,
}

/// What is known of a picture.
enum Known {
    Text(Inside),
    /// It is not tried again before the next start.
    Missed,
}

#[derive(Default)]
struct State {
    /// The files are in memory.
    loaded: bool,
    known: HashMap<String, Known>,
    /// The keys of all pictures that there are.
    live: HashSet<String>,
    /// The newest first.
    wanted: VecDeque<Wanted>,
    /// The one that is read now.
    reads: Option<String>,
    /// Stops the one that is read now.
    cancel: Cancel,
}

/// The texts of the pictures of one plugin, in a folder that only the user can
/// look into: a file for each picture.
pub struct Texts {
    folder: PathBuf,
    reader: Reader,
    state: Mutex<State>,
    bell: OnceLock<Sender<()>>,
}

/// It says no more than needed: no words, only how many.
impl std::fmt::Debug for Texts {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{} texts", self.state.held().known.len())
    }
}

impl Texts {
    pub fn new(folder: PathBuf) -> Arc<Self> {
        Self::with(folder, Box::new(read))
    }

    fn with(folder: PathBuf, reader: Reader) -> Arc<Self> {
        Arc::new(Self { folder, reader, state: Mutex::default(), bell: OnceLock::new() })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    fn file(&self, key: &str, end: &str) -> PathBuf {
        self.folder.join(format!("{key}.{end}"))
    }

    fn load(&self, state: &mut State) {
        if std::mem::replace(&mut state.loaded, true) {
            return;
        }
        for (key, end, path) in files(&self.folder) {
            let known = match end {
                TEXT => fs::read_to_string(&path).ok().map(|text| Known::Text(inside(&text))),
                _ => (tries(&path) >= TRIES).then_some(Known::Missed),
            };
            if let Some(known) = known {
                state.known.insert(key, known);
            }
        }
    }

    /// The words in a picture, if they are read already.
    pub fn get(&self, key: &str) -> Option<Inside> {
        let mut state = self.state.held();
        self.load(&mut state);
        match state.known.get(key)? {
            Known::Text(text) if !text.is_empty() => Some(text.clone()),
            _ => None,
        }
    }

    /// These are all pictures that there are, the newest first. The text of any
    /// other one goes, and what nobody read yet is read soon.
    pub fn want(&self, all: Vec<Wanted>) {
        let keys = all.iter().map(|one| one.key.as_str()).collect::<HashSet<_>>();
        let mut state = self.state.held();
        self.load(&mut state);
        state.known.retain(|key, _| keys.contains(key.as_str()));
        for (key, _, path) in files(&self.folder) {
            if !keys.contains(key.as_str()) {
                // It tries again the next time.
                let _ = fs::remove_file(path);
            }
        }
        state.live = keys.into_iter().map(str::to_string).collect();
        let State { known, reads, .. } = &*state;
        let is_new =
            |one: &Wanted| !known.contains_key(&one.key) && reads.as_ref() != Some(&one.key);
        let new = all.into_iter().filter(is_new).collect();
        state.wanted = new;
        drop(state);
        self.ring();
    }

    /// The user does not want it: what was kept goes.
    pub fn forget(&self) {
        let mut state = self.state.held();
        state.cancel.cancel();
        // The next look at the folder finds nothing, or what another app reads.
        *state = State::default();
        for (_, _, path) in files(&self.folder) {
            let _ = fs::remove_file(path);
        }
    }

    /// Go on with what is left, for example after the Mac rested.
    pub fn ring(&self) {
        if let Some(bell) = self.bell.get().filter(|_| !self.state.held().wanted.is_empty()) {
            // Without the thread the app ends.
            let _ = bell.send(());
        }
    }

    /// Read what is wanted, in a thread of its own.
    pub fn follow(self: &Arc<Self>, name: &str, news: News) {
        let (send, bell) = channel();
        // Only the app calls this, and once.
        let _ = self.bell.set(send);
        let texts = Arc::downgrade(self);
        start(name, move || {
            while bell.recv().is_ok() {
                let (mut new, mut told) = (false, Instant::now());
                while news.wanted() == Some(true) && !rests() {
                    let Some(texts) = texts.upgrade() else { return };
                    let one = ONE.held();
                    let Some(read) = texts.next() else { break };
                    drop(one);
                    new |= read;
                    if new && told.elapsed() > TELL {
                        news.refresh();
                        (new, told) = (false, Instant::now());
                    }
                }
                if new {
                    news.refresh();
                }
            }
        });
        self.ring();
    }

    /// Read the first one. `None` when nothing is left, else whether there is a
    /// new text.
    fn next(&self) -> Option<bool> {
        let (one, cancel) = {
            let mut state = self.state.held();
            let one = state.wanted.pop_front()?;
            state.reads = Some(one.key.clone());
            (one, state.cancel.clone())
        };
        let missed = self.file(&one.key, MISSED);
        let tried = tries(&missed) + 1;
        // Before it starts: what ends the whole app must not do it again.
        let text = match save(&missed, &tried.to_string()) {
            Ok(()) => (self.reader)(&one.path, &cancel, true),
            Err(_) => Err(Miss::Stopped),
        };
        let mut state = self.state.held();
        state.reads = None;
        if cancel.is_cancelled() || !state.live.contains(&one.key) {
            // The setting is off or the picture is gone, and `missed` came
            // after that was cleaned up.
            let _ = fs::remove_file(missed);
            return Some(false);
        }
        let known = match text {
            Ok(text) => {
                let text = text.chars().take(MOST).collect::<String>();
                let kept = save(&self.file(&one.key, TEXT), &text);
                let _ = fs::remove_file(missed);
                kept.map_or(Known::Missed, |()| Known::Text(inside(&text)))
            }
            Err(Miss::Stopped) => {
                let _ = fs::remove_file(missed);
                Known::Missed
            }
            Err(Miss::Failed(_)) => Known::Missed,
        };
        let new = matches!(&known, Known::Text(text) if !text.is_empty());
        state.known.insert(one.key, known);
        Some(new)
    }
}

/// The words as a search has them.
fn inside(text: &str) -> Inside {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    Inside::new(&words, "Text in the picture")
}

/// Our files in a folder that can have others: their key and their ending.
fn files(folder: &Path) -> Vec<(String, &'static str, PathBuf)> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let ours = entries.filter_map(|entry| {
        let path = entry.path();
        let end = path.extension()?.to_str()?;
        let end = [TEXT, MISSED].into_iter().find(|one| *one == end)?;
        Some((path.file_stem()?.to_str()?.to_string(), end, path))
    });
    ours.collect()
}

fn tries(path: &Path) -> usize {
    fs::read_to_string(path).ok().and_then(|text| text.parse().ok()).unwrap_or(0)
}

/// For the user alone, and all of it or nothing.
fn save(path: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    }
    let new = path.with_extension("part");
    let mut options = fs::OpenOptions::new();
    let mut file = options.write(true).create(true).truncate(true).mode(0o600).open(&new)?;
    file.write_all(text.as_bytes())?;
    fs::rename(new, path)
}

/// The Mac saves power or is hot. The next picture or the next look at the list
/// goes on.
fn rests() -> bool {
    let mac = NSProcessInfo::processInfo();
    // 2 is "serious".
    mac.isLowPowerModeEnabled() || mac.thermalState().0 >= 2
}

#[cfg(test)]
pub mod tests;
