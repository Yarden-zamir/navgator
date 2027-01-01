//! One file as a preview.

use crate::paths;
use navgator_core::{
    doc::{Block, Doc, Span, Tone},
    item::Icon,
    problem::Problem,
};
use std::{io::Read, path::Path};

/// Whether it shows as a picture.
pub fn is_picture(path: &Path) -> bool {
    let end = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    matches!(end.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" | "bmp")
}

/// More than anyone reads in a preview.
const BYTES: u64 = 256 * 1024;
const LINES: usize = 2_000;

pub fn of(path: &Path) -> Result<Doc, Problem> {
    let shown = paths::show(path);
    let no = |error: std::io::Error| Problem::new(format!("Cannot read {shown}")).because(error);
    let end = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if is_picture(path) {
        std::fs::metadata(path).map_err(no)?;
        let icon = Icon::File(path.to_string_lossy().into_owned());
        return Ok(Doc::of([Block::Image { icon }]));
    }
    let file = paths::open(path).map_err(no)?;
    let size = file.metadata().map_err(no)?.len();
    let mut bytes = Vec::new();
    file.take(BYTES).read_to_end(&mut bytes).map_err(no)?;
    if bytes.contains(&0) {
        return Ok(Doc::of([Block::note(format!("Not a text file, {}", big(size)))]));
    }
    // The limit can cut a letter in half.
    let text = String::from_utf8_lossy(&bytes);
    let mut cut = size > BYTES;
    let mut blocks = Vec::new();
    if matches!(end.as_str(), "md" | "markdown" | "mdx") {
        let base = path.parent().map(|folder| format!("{}/", folder.display()));
        blocks.push(Block::Markdown {
            text: text.into_owned(),
            base,
            pictures: paths::project(path).map(|top| top.to_string_lossy().into_owned()),
        });
    } else {
        let mut lines = text.lines();
        let shown = lines.by_ref().take(LINES).map(|line| vec![Span::new(line, Tone::Plain)]);
        blocks.push(Block::Lines { lines: shown.collect() });
        cut |= lines.next().is_some();
    }
    if cut {
        blocks.push(Block::note(format!("This is only the start of {}", big(size))));
    }
    Ok(Doc::of(blocks))
}

fn big(bytes: u64) -> String {
    match bytes {
        ..1_000 => format!("{bytes} bytes"),
        1_000..1_000_000 => format!("{} KB", bytes / 1_000),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}
