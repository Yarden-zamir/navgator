//! What we put on the clipboard of macOS. Nobody else writes to it.

// spec: docs/specs/clipboard.md

use crate::paths;
use navgator_core::{plugin::Hand, problem::Problem};
use objc2::{rc::autoreleasepool, runtime::ProtocolObject};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSData, NSString, NSURL};
use std::path::Path;

/// Every clipboard history leaves out what has this type, see
/// https://nspasteboard.org.
/// A picture of a large screen has some 30 MB.
const LARGEST: u64 = 256 << 20;
const CONCEALED: &str = "org.nspasteboard.ConcealedType";

/// The types of a text and what each one says. None for files and pictures.
pub fn texts(what: &Hand) -> Vec<(String, &str)> {
    // SAFETY: the type is a constant of AppKit.
    let plain = || unsafe { NSPasteboardTypeString }.to_string();
    match what {
        Hand::Text(text) => vec![(plain(), text)],
        // The mark comes first: a history can look at any moment.
        Hand::Secret(text) => vec![(CONCEALED.to_string(), ""), (plain(), text.reveal())],
        Hand::Files(_) | Hand::Picture(_) => Vec::new(),
    }
}

/// Put it on the clipboard of the user.
pub fn write(what: &Hand) -> Result<(), Problem> {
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
