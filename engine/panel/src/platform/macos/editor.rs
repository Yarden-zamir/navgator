//! Open a text in the editor of the user, at a line where it can take one.

// spec: docs/specs/settings.md

use super::process::product;
use navgator_mac::bundles;
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};
use std::path::{Path, PathBuf};

/// The program and its arguments. First the app that macOS opens the file with,
/// then an editor that is here, then what macOS has for texts.
pub fn command(path: &str, line: Option<usize>) -> (PathBuf, Vec<String>) {
    let usual = autoreleasepool(|_| {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        let app = NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&url)?;
        Some(PathBuf::from(app.path()?.to_string()))
    });
    let known = product().map_or(&[][..], |product| product.editors);
    let here = known
        .iter()
        .filter_map(|(id, program, before)| Some((bundles::find(id)?, *program, *before)));
    choose(path, line, usual.as_deref(), &here.collect::<Vec<_>>())
}

type Editor = (PathBuf, &'static str, &'static [&'static str]);

fn choose(
    path: &str,
    line: Option<usize>,
    usual: Option<&Path>,
    here: &[Editor],
) -> (PathBuf, Vec<String>) {
    let open =
        |args: &[&str]| ("/usr/bin/open".into(), args.iter().map(ToString::to_string).collect());
    // Every Mac has these, so they say nothing about the user.
    let chosen = usual.filter(|app| !app.ends_with("TextEdit.app") && !app.ends_with("Xcode.app"));
    let editor = match chosen {
        Some(app) => here.iter().find(|(have, ..)| have == app),
        None => here.first(),
    };
    match (editor, chosen) {
        (Some((app, program, before)), _) => {
            let at = line.map_or(path.to_string(), |line| format!("{path}:{line}"));
            let args = before.iter().map(ToString::to_string).chain([at]);
            (app.join(program), args.collect())
        }
        (None, Some(app)) => open(&["-a", &app.to_string_lossy(), path]),
        (None, None) => open(&["-t", path]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/settings.md#22
    #[test]
    fn an_editor_opens_at_the_line() {
        let boat = || (PathBuf::from("/Apps/Boat.app"), "bin/boat", &["-g"][..]);
        let reef = || (PathBuf::from("/Apps/Reef.app"), "bin/reef", &[][..]);
        for (usual, here, says) in [
            (Some("/Apps/Boat.app"), vec![reef(), boat()], "/Apps/Boat.app/bin/boat -g /a.toml:7"),
            (Some("/Apps/TextEdit.app"), vec![reef()], "/Apps/Reef.app/bin/reef /a.toml:7"),
            (Some("/Apps/Tide.app"), vec![reef()], "/usr/bin/open -a /Apps/Tide.app /a.toml"),
            (None, vec![], "/usr/bin/open -t /a.toml"),
        ] {
            let (program, args) = choose("/a.toml", Some(7), usual.map(Path::new), &here);
            assert_eq!(format!("{} {}", program.display(), args.join(" ")), says);
        }
    }
}
