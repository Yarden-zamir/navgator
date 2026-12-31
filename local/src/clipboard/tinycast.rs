//! The clipboard history of Tinycast, read once when the user asks for it.

use super::store::{self, Body, Clip};
use crate::{files::paths, run};
use navgator_core::{plugin::Cancel, problem::Problem};
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

/// Years of texts.
const LARGEST: usize = 256 << 20;

const FOLDER: &str = "Library/Application Support/com.abueammar.tinycast";
const ASK: &str = "SELECT kind, text, image_path, created_at, source_app, \
                   pinned_at IS NOT NULL AS pinned FROM items ORDER BY created_at DESC";

pub fn file() -> PathBuf {
    paths::home().join(FOLDER).join("clipboard.sqlite3")
}

#[derive(Deserialize)]
struct Line {
    kind: String,
    text: Option<String>,
    image_path: Option<String>,
    created_at: f64,
    source_app: Option<String>,
    pinned: u8,
}

/// `folder` gets the pictures.
pub fn read(folder: &Path, most: usize) -> Result<Vec<Clip>, Problem> {
    let no = |error: String| Problem::new("Cannot read the history of Tinycast").because(error);
    let path = file();
    // It never writes there, also while Tinycast runs.
    let limit = if most == 0 { String::new() } else { format!(" LIMIT {most}") };
    let ask = format!("{ASK}{limit}");
    let mut command = Command::new("/usr/bin/sqlite3");
    command.args(["-readonly", "-json"]).arg(&path).arg(&ask);
    let said = run::whole(command, LARGEST, &Cancel::default())?;
    if said.trim_ascii().is_empty() {
        return Ok(Vec::new());
    }
    let lines =
        serde_json::from_slice::<Vec<Line>>(&said).map_err(|error| no(error.to_string()))?;
    let images = paths::home().join(FOLDER).join("images");
    let clips = lines.into_iter().filter_map(|line| clip(line, &images, folder));
    Ok(clips.collect())
}

fn clip(line: Line, images: &Path, folder: &Path) -> Option<Clip> {
    let body = match line.kind.as_str() {
        "text" => Body::Text(line.text.filter(|text| !text.trim().is_empty())?),
        "file" => Body::Files(line.text?.lines().map(str::to_string).collect()),
        "image" => {
            // Only a plain name: nothing outside its folder.
            let name = line.image_path?;
            let name = Path::new(&name).file_name()?;
            let png = paths::read(&images.join(name), store::LARGEST as u64).ok()?;
            let (width, height) = size(&png)?;
            Body::Picture { name: store::save_picture(folder, &png).ok()?, width, height }
        }
        _ => return None,
    };
    Some(Clip {
        id: String::new(),
        at: line.created_at as i64,
        from: line.source_app,
        kept: line.pinned != 0,
        body,
    })
}

/// From the head of a PNG. `None` for anything else.
fn size(png: &[u8]) -> Option<(u32, u32)> {
    let side = |at: usize| Some(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?));
    png.starts_with(b"\x89PNG").then_some(())?;
    Some((side(16)?, side(20)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/clipboard.md#9
    #[test]
    fn lines_become_clips() {
        let folder = tempfile::tempdir().expect("a folder");
        let line = |kind: &str, text: Option<&str>| Line {
            kind: kind.to_string(),
            text: text.map(str::to_string),
            image_path: Some("../secret.png".to_string()),
            created_at: 7.9,
            source_app: None,
            pinned: 1,
        };
        let read = |line| clip(line, folder.path(), folder.path());
        let one = read(line("text", Some("tide"))).expect("a clip");
        assert_eq!((one.at, one.kept, one.body), (7, true, Body::Text("tide".to_string())));
        assert_eq!(read(line("text", Some(" "))), None);
        assert_eq!(read(line("image", None)), None, "no picture there");
        assert_eq!(read(line("sound", Some("x"))), None);
    }
}
