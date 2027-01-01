//! Something half done beside the real thing.

use std::{
    fs,
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
};

/// A file or a folder that goes with this value, unless it got another name.
pub struct Scratch(pub PathBuf);

impl Scratch {
    /// Beside `path`, with a name that nobody else uses. Nothing is there yet.
    pub fn beside(path: &Path, start: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        Self(path.with_file_name(format!("{start}{}-{number}", process::id())))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // What stays is ours alone, and only a copy or a beginning.
        let _ = fs::remove_dir_all(&self.0).or_else(|_| fs::remove_file(&self.0));
    }
}
