//! Any page can ask `http://localhost:…`, where the servers of the user
//! listen. These rules stop such requests of public pages inside WebKit.

use block2::RcBlock;
use navgator_local::address;
use objc2::{rc::Retained, MainThreadMarker};
use objc2_foundation::{NSError, NSString, NSURL};
use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore};
use serde_json::json;
use std::{cell::Cell, fs, path::Path};

/// `ready` gets the rules, or why there are none. WebKit calls it on the main
/// thread, later. `folder` keeps the compiled rules.
pub fn compile(
    folder: &Path,
    main: MainThreadMarker,
    ready: impl FnOnce(Result<Retained<WKContentRuleList>, String>) + 'static,
) {
    let rules = address::private_patterns()
        .into_iter()
        .map(|pattern| {
            json!({
                "trigger": { "url-filter": pattern },
                "action": { "type": "block" },
            })
        })
        .collect::<Vec<_>>();
    if let Err(error) = fs::create_dir_all(folder) {
        return ready(Err(error.to_string()));
    }
    let folder = NSURL::fileURLWithPath(&NSString::from_str(&folder.to_string_lossy()));
    // SAFETY: a file address of a folder that exists.
    let store = unsafe { WKContentRuleListStore::storeWithURL(Some(&folder), main) };
    let Some(store) = store else {
        return ready(Err("WebKit has no place for its rules".to_string()));
    };
    let ready = Cell::new(Some(ready));
    let done = RcBlock::new(move |rules: *mut WKContentRuleList, error: *mut NSError| {
        // SAFETY: WebKit passes a live object or null.
        let (rules, error) = unsafe { (Retained::retain(rules), error.as_ref()) };
        if let Some(ready) = ready.take() {
            ready(rules.ok_or_else(|| {
                error.map_or_else(
                    || "WebKit gave no reason".to_string(),
                    |error| error.localizedDescription().to_string(),
                )
            }));
        }
    });
    let text = serde_json::Value::from(rules).to_string();
    // SAFETY: no argument is missing.
    unsafe {
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(&NSString::from_str("private-network")),
            Some(&NSString::from_str(&text)),
            Some(&done),
        );
    }
}
