//! The part of FSEvents that navgator uses, in a safe shape.
//!
//! It asks for folders and not for each file, so the system puts thousands of
//! writes of a build into a few events. That is why it is not the `notify`
//! crate, which always asks for files.

use std::{
    ffi::{c_char, c_void, CStr, OsStr},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr,
    sync::mpsc,
    time::{Duration, Instant},
};

/// Something in this folder changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub path: PathBuf,
    /// The system lost count: anything below can be different.
    pub lost: bool,
    /// Grows with each event of this Mac, also over a restart.
    pub id: u64,
}

/// The events, and whether those of the past end with them.
type Call = Box<dyn Fn(Vec<Event>, bool) + Send + Sync>;
type Ref = *mut c_void;

#[repr(C)]
struct Context {
    version: isize,
    info: *mut c_void,
    retain: Option<extern "C" fn(*const c_void) -> *const c_void>,
    release: Option<extern "C" fn(*const c_void)>,
    describe: Option<extern "C" fn(*const c_void) -> Ref>,
}

type Callback = extern "C" fn(Ref, *mut c_void, usize, *mut c_void, *const u32, *const u64);

const SINCE_NOW: u64 = u64::MAX;
const UTF8: u32 = 0x0800_0100;
/// Send the first event at once, and also when a watched folder itself moves.
const NO_DEFER: u32 = 0x2;
const WATCH_ROOT: u32 = 0x4;
/// `MustScanSubDirs`, `UserDropped`, `KernelDropped` and `RootChanged`.
const LOST: u32 = 0x1 | 0x2 | 0x4 | 0x20;
/// Not a change: the old events end here.
const HISTORY_DONE: u32 = 0x10;

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    fn FSEventStreamCreate(
        allocator: Ref,
        callback: Callback,
        context: *const Context,
        paths: Ref,
        since: u64,
        latency: f64,
        flags: u32,
    ) -> Ref;
    fn FSEventsGetCurrentEventId() -> u64;
    fn FSEventStreamSetDispatchQueue(stream: Ref, queue: Ref);
    fn FSEventStreamStart(stream: Ref) -> u8;
    fn FSEventStreamStop(stream: Ref);
    fn FSEventStreamInvalidate(stream: Ref);
    fn FSEventStreamRelease(stream: Ref);
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    fn CFStringCreateWithBytes(
        allocator: Ref,
        bytes: *const u8,
        length: isize,
        encoding: u32,
        external: u8,
    ) -> Ref;
    fn CFArrayCreate(
        allocator: Ref,
        values: *const Ref,
        count: isize,
        callbacks: *const c_void,
    ) -> Ref;
    fn CFRelease(object: Ref);
}

extern "C" {
    fn dispatch_queue_create(label: *const c_char, attributes: Ref) -> Ref;
    fn dispatch_sync_f(queue: Ref, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_release(object: Ref);
}

pub struct Stream {
    stream: Ref,
    queue: Ref,
    /// The stream has a pointer to it.
    call: *mut Call,
}

// SAFETY: FSEvents and dispatch objects work from every thread, and `Call` is
// `Send` and `Sync`.
unsafe impl Send for Stream {}

/// The last event of this Mac.
pub fn last() -> u64 {
    // SAFETY: a plain question without arguments.
    unsafe { FSEventsGetCurrentEventId() }
}

impl Stream {
    /// Call `call` after changes in or below the folders, at most once in
    /// `latency` seconds. `None` when the system cannot watch them.
    ///
    /// With `since`, it starts with what happened after that event, also
    /// while nobody watched.
    ///
    /// `call` runs on a queue of the system and must not drop the stream.
    pub fn new(
        folders: &[PathBuf],
        latency: f64,
        since: Option<u64>,
        call: impl Fn(Vec<Event>) + Send + Sync + 'static,
    ) -> Option<Self> {
        Self::with_end(folders, latency, since, move |events, _| call(events))
    }

    /// The same, for one who wants to know where the past ends.
    fn with_end(
        folders: &[PathBuf],
        latency: f64,
        since: Option<u64>,
        call: impl Fn(Vec<Event>, bool) + Send + Sync + 'static,
    ) -> Option<Self> {
        if folders.is_empty() {
            return None;
        }
        // macOS may ask the user about a folder first, and this waits for the
        // answer. So it needs a thread that nobody else waits for.
        debug_assert!(
            std::thread::current().name().is_some_and(|name| {
                let test = ["watch::events", "finder::"].iter().any(|one| name.starts_with(one));
                name.starts_with("navgator-") || cfg!(test) && test
            }),
            "watch on a thread of its own"
        );
        // The disk of another Mac can have a number from the future.
        let since = since.filter(|since| *since <= last()).unwrap_or(SINCE_NOW);
        let call: *mut Call = Box::into_raw(Box::new(Box::new(call)));
        // SAFETY: each object that a `Create` gives is released once. The
        // array keeps its strings and the stream keeps the array. `call`
        // stays until `drop`, which first ends the stream.
        unsafe {
            let texts = folders.iter().filter_map(|folder| {
                let bytes = folder.as_os_str().as_bytes();
                let length = isize::try_from(bytes.len()).ok()?;
                let text =
                    CFStringCreateWithBytes(ptr::null_mut(), bytes.as_ptr(), length, UTF8, 0);
                (!text.is_null()).then_some(text)
            });
            let texts = texts.collect::<Vec<_>>();
            let paths = CFArrayCreate(
                ptr::null_mut(),
                texts.as_ptr(),
                texts.len() as isize,
                ptr::addr_of!(kCFTypeArrayCallBacks),
            );
            for text in texts {
                CFRelease(text);
            }
            let context = Context {
                version: 0,
                info: call.cast(),
                retain: None,
                release: None,
                describe: None,
            };
            let stream = FSEventStreamCreate(
                ptr::null_mut(),
                heard,
                &context,
                paths,
                since,
                latency,
                NO_DEFER | WATCH_ROOT,
            );
            CFRelease(paths);
            if stream.is_null() {
                drop(Box::from_raw(call));
                return None;
            }
            let queue = dispatch_queue_create(c"navgator.watch".as_ptr(), ptr::null_mut());
            FSEventStreamSetDispatchQueue(stream, queue);
            let this = Self { stream, queue, call };
            // Without a start, `drop` cleans up.
            (FSEventStreamStart(stream) != 0).then_some(this)
        }
    }
}

/// What changed after an event, without watching: the system wrote it down.
/// `None` when it does not come to an end within `patience`.
pub fn past(folder: &Path, since: u64, patience: Duration) -> Option<Vec<Event>> {
    if since > last() {
        return None;
    }
    let (send, news) = mpsc::channel();
    let folders = [folder.to_path_buf()];
    let _stream = Stream::with_end(&folders, 0.0, Some(since), move |events, end| {
        // After the end, nobody listens.
        let _ = send.send((events, end));
    })?;
    let until = Instant::now() + patience;
    let mut all = Vec::new();
    loop {
        let (events, end) =
            news.recv_timeout(until.checked_duration_since(Instant::now())?).ok()?;
        all.extend(events);
        if end {
            return Some(all);
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        extern "C" fn nothing(_: *mut c_void) {}
        // SAFETY: after `Invalidate` no new call starts, and the empty job
        // waits for one that runs. Then nothing has the pointers any more.
        unsafe {
            FSEventStreamStop(self.stream);
            FSEventStreamInvalidate(self.stream);
            dispatch_sync_f(self.queue, ptr::null_mut(), nothing);
            FSEventStreamRelease(self.stream);
            dispatch_release(self.queue);
            drop(Box::from_raw(self.call));
        }
    }
}

extern "C" fn heard(
    _stream: Ref,
    info: *mut c_void,
    count: usize,
    paths: *mut c_void,
    flags: *const u32,
    ids: *const u64,
) {
    // SAFETY: `info` is the `call` of a stream that still exists. Without
    // `UseCFTypes`, `paths` is an array of `count` C strings, and `flags` and
    // `ids` have as many numbers.
    let (call, events, end) = unsafe {
        let paths = paths.cast::<*const c_char>();
        let events = (0..count).filter(|at| *flags.add(*at) & HISTORY_DONE == 0);
        let events = events.map(|at| {
            let path = CStr::from_ptr(*paths.add(at)).to_bytes();
            Event {
                path: PathBuf::from(OsStr::from_bytes(path)),
                lost: *flags.add(at) & LOST != 0,
                id: *ids.add(at),
            }
        });
        let end = (0..count).any(|at| *flags.add(at) & HISTORY_DONE != 0);
        (&*info.cast::<Call>(), events.collect(), end)
    };
    call(events, end);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    // spec: docs/specs/files.md#8
    #[test]
    fn the_past_has_an_end() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path().canonicalize().expect("a path");
        fs::create_dir_all(root.join("a/b")).expect("a folder");
        let before = last();
        fs::write(root.join("a/b/x"), "").expect("written");
        let long = Duration::from_secs(60);
        // The system writes it down a moment later.
        let mut tries = 0..100;
        while !past(&root, before, long).expect("an end").iter().any(|at| at.path.ends_with("a/b"))
        {
            tries.next().expect("it never came");
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(past(&root, u64::MAX - 1, long).is_none(), "from the future");
    }

    #[test]
    fn a_stream_can_start_in_the_past() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path().canonicalize().expect("a path");
        fs::create_dir_all(root.join("a/b")).expect("a folder");
        let before = last();
        fs::write(root.join("a/b/x"), "").expect("written");
        // Nobody watched until here.
        let (send, news) = mpsc::channel();
        let _stream = Stream::new(std::slice::from_ref(&root), 0.1, Some(before), move |events| {
            // The test ends before the stream does.
            let _ = send.send(events);
        });
        loop {
            let events = news.recv_timeout(Duration::from_secs(60)).expect("news");
            if events.iter().any(|event| event.path == root.join("a/b")) {
                assert!(events.iter().all(|event| event.id >= before));
                return;
            }
        }
    }
}
