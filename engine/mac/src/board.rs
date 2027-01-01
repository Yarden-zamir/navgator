//! What we put on the clipboard of macOS. Nobody else writes to it.

// spec: docs/specs/clipboard.md

use crate::paths;
use navgator_core::{plugin::Hand, problem::Problem, secret::Secret};
use objc2::{rc::autoreleasepool, runtime::ProtocolObject};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSData, NSString, NSURL};
use serde_json::json;
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

/// A picture of a large screen has some 30 MB.
const LARGEST: u64 = 256 << 20;
/// Every clipboard history leaves out what has this type, see
/// https://nspasteboard.org.
const CONCEALED: &str = "org.nspasteboard.ConcealedType";

/// The types of a text and what each one says. None for files and pictures.
fn texts(what: &Hand) -> Vec<(String, &str)> {
    // SAFETY: the type is a constant of AppKit.
    let plain = || unsafe { NSPasteboardTypeString }.to_string();
    match what {
        Hand::Text(text) => vec![(plain(), text)],
        // The mark comes first: a history can look at any moment.
        Hand::Secret(text) => vec![(CONCEALED.to_string(), ""), (plain(), text.reveal())],
        Hand::Files(_) | Hand::Picture(_) => Vec::new(),
    }
}

/// A test has a file for it, because nobody may touch the clipboard of the user.
fn file() -> Option<PathBuf> {
    env::var_os("NAVGATOR_CLIPBOARD").map(PathBuf::from)
}

/// Mark this text as a secret where it lies, when it is what the clipboard has
/// now. Gives whether it was.
pub fn conceal(secret: &Secret) -> Result<bool, Problem> {
    // SAFETY: the type is a constant of AppKit.
    let plain = || unsafe { NSPasteboardTypeString };
    let has = match file() {
        Some(file) => fs::read(file).ok().and_then(|text| {
            let all = serde_json::from_slice::<BTreeMap<String, String>>(&text).ok()?;
            all.get(&plain().to_string()).cloned()
        }),
        None => autoreleasepool(|_| {
            NSPasteboard::generalPasteboard().stringForType(plain()).map(|text| text.to_string())
        }),
    };
    if has.as_deref() != Some(secret.reveal()) {
        return Ok(false);
    }
    write(&Hand::Secret(secret.clone())).map(|()| true)
}

/// Put it on the clipboard of the user.
pub fn write(what: &Hand) -> Result<(), Problem> {
    if let Some(file) = file() {
        let texts = json!(texts(what).into_iter().collect::<BTreeMap<_, _>>()).to_string();
        return fs::write(file, texts).map_err(|why| Problem::new("No clipboard").because(why));
    }
    autoreleasepool(|_| {
        let board = NSPasteboard::generalPasteboard();
        let done = match what {
            Hand::Text(_) | Hand::Secret(_) => {
                board.clearContents();
                texts(what).iter().all(|(kind, text)| {
                    board.setString_forType(&NSString::from_str(text), &NSString::from_str(kind))
                })
            }
            Hand::Files(paths) => {
                if let Some(gone) = paths.iter().find(|path| !Path::new(path).exists()) {
                    return Err(Problem::new("The file is gone").because(gone));
                }
                let urls = paths.iter().map(|path| {
                    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
                    ProtocolObject::<dyn NSPasteboardWriting>::from_retained(url)
                });
                let urls = urls.collect::<Vec<_>>();
                board.clearContents();
                board.writeObjects(&NSArray::from_retained_slice(&urls))
            }
            Hand::Picture(path) => {
                let bytes = paths::read(path.as_ref(), LARGEST)
                    .map_err(|error| Problem::new("The picture is gone").because(error))?;
                board.clearContents();
                // SAFETY: the type is a constant of AppKit.
                let png = unsafe { NSPasteboardTypePNG };
                board.setData_forType(Some(&NSData::with_bytes(&bytes)), png)
            }
        };
        done.then_some(())
            .ok_or_else(|| Problem::new("macOS did not take it for the clipboard").try_again())
    })
}
