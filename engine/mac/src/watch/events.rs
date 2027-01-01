//! The part of FSEvents that the engine uses, in a safe shape.
//!
//! It asks for folders and not for each file, so the system puts thousands of
//! writes of a build into a few events. That is why it is not the `notify`
//! crate, which always asks for files.

use dispatch2::{DispatchQueue, DispatchRetained};
use objc2_core_foundation::{CFArray, CFString};
use objc2_core_services::*;
use std::{
    ffi::{c_char, c_void, CStr, OsStr},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::NonNull,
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

const SINCE_NOW: u64 = u64::MAX;
/// Send the first event at once, and also when a watched folder itself moves.
const HOW: u32 = kFSEventStreamCreateFlagNoDefer | kFSEventStreamCreateFlagWatchRoot;
const LOST: u32 = kFSEventStreamEventFlagMustScanSubDirs
    | kFSEventStreamEventFlagUserDropped
    | kFSEventStreamEventFlagKernelDropped
    | kFSEventStreamEventFlagRootChanged;

pub struct Stream {
    stream: FSEventStreamRef,
    queue: DispatchRetained<DispatchQueue>,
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
    /// while nobody watched, and says where that ends.
    ///
    /// `call` runs on a queue of the system and must not drop the stream.
    pub(super) fn new(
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
            std::thread::current().name() != Some("main"),
            "watch on a thread of its own"
        );
        // The disk of another Mac can have a number from the future.
        let since = since.filter(|since| *since <= last()).unwrap_or(SINCE_NOW);
        let paths = folders.iter().filter_map(|folder| folder.to_str());
        let paths =
            CFArray::from_retained_objects(&paths.map(CFString::from_str).collect::<Vec<_>>());
        let queue = DispatchQueue::new("engine.watch", None);
        let call: *mut Call = Box::into_raw(Box::new(Box::new(call)));
        let mut context = FSEventStreamContext {
            version: 0,
            info: call.cast(),
            retain: None,
            release: None,
            copyDescription: None,
        };
        // SAFETY: the stream keeps the paths, which are texts. `call` stays until
        // `drop`, which first ends the stream.
        unsafe {
            let (context, paths) = (&raw mut context, paths.as_opaque());
            let stream =
                FSEventStreamCreate(None, Some(heard), context, paths, since, latency, HOW);
            if stream.is_null() {
                drop(Box::from_raw(call));
                return None;
            }
            FSEventStreamSetDispatchQueue(stream, Some(&queue));
            let this = Self { stream, queue, call };
            // Without a start, `drop` cleans up.
            FSEventStreamStart(stream).then_some(this)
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
    let _stream = Stream::new(&folders, 0.0, Some(since), move |events, end| {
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
        // SAFETY: after `Invalidate` no new call starts, and the empty job
        // waits for one that runs. Then nothing has the pointers any more.
        unsafe {
            FSEventStreamStop(self.stream);
            FSEventStreamInvalidate(self.stream);
            self.queue.exec_sync(|| {});
            FSEventStreamRelease(self.stream);
            drop(Box::from_raw(self.call));
        }
    }
}

unsafe extern "C-unwind" fn heard(
    _: ConstFSEventStreamRef,
    info: *mut c_void,
    count: usize,
    paths: NonNull<c_void>,
    flags: NonNull<u32>,
    ids: NonNull<u64>,
) {
    // SAFETY: `info` is the `call` of a stream that still exists. Without
    // `UseCFTypes`, `paths` is an array of `count` C strings, and `flags` and
    // `ids` have as many numbers.
    let (call, events, end) = unsafe {
        // Not a change: the old events end here.
        let is_end = |at: usize| *flags.add(at).as_ref() & kFSEventStreamEventFlagHistoryDone != 0;
        let paths = paths.cast::<*const c_char>();
        let events = (0..count).filter(|at| !is_end(*at)).map(|at| {
            let path = CStr::from_ptr(*paths.add(at).as_ref()).to_bytes();
            Event {
                path: PathBuf::from(OsStr::from_bytes(path)),
                lost: *flags.add(at).as_ref() & LOST != 0,
                id: *ids.add(at).as_ref(),
            }
        });
        (&*info.cast::<Call>(), events.collect(), (0..count).any(is_end))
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
        let _stream =
            Stream::new(std::slice::from_ref(&root), 0.1, Some(before), move |events, _| {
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
