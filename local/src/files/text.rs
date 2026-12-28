//! One file as a preview.

use super::paths;
use navgator_core::{
    doc::{Block, Doc, Span},
    item::Icon,
    problem::Problem,
};
use std::{io::Read, path::Path};

/// More than anyone reads in a preview.
const BYTES: u64 = 256 * 1024;
const LINES: usize = 2_000;

pub fn of(path: &Path) -> Result<Doc, Problem> {
    let shown = paths::show(path);
    let no = |error: std::io::Error| Problem::new(format!("Cannot read {shown}")).because(error);
    let end = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    if matches!(
        end.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" | "bmp"
    ) {
        std::fs::metadata(path).map_err(no)?;
        let icon = Icon::File(path.to_string_lossy().into_owned());
        return Ok(Doc::of([Block::Image { icon }]));
    }
    let file = paths::open(path).map_err(no)?;
    let size = file.metadata().map_err(no)?.len();
    let mut bytes = Vec::new();
    file.take(BYTES).read_to_end(&mut bytes).map_err(no)?;
    if bytes.contains(&0) {
        let text = format!("Not a text file, {}", big(size));
        return Ok(Doc::of([Block::Note { text }]));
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
        let shown = lines.by_ref().take(LINES).map(|line| {
            vec![Span {
                text: line.to_string(),
                ..Span::default()
            }]
        });
        blocks.push(Block::Lines {
            lines: shown.collect(),
        });
        cut |= lines.next().is_some();
    }
    if cut {
        let text = format!("This is only the start of {}", big(size));
        blocks.push(Block::Note { text });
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_file_shows_as_what_it_is() {
        let folder = tempfile::tempdir().expect("a folder");
        let show = |name: &str, content: &[u8]| {
            let path = folder.path().join(name);
            fs::write(&path, content).expect("written");
            of(&path).expect("a preview").blocks
        };
        let Block::Markdown {
            text,
            base,
            pictures,
        } = &show("a.md", b"# Tide")[0]
        else {
            panic!("Markdown");
        };
        assert_eq!(text, "# Tide");
        assert_eq!(
            base.as_deref(),
            Some(format!("{}/", folder.path().display()).as_str())
        );
        let here = folder.path().to_str().map(str::to_string);
        assert_eq!(pictures, &here, "no pictures from elsewhere");
        assert!(matches!(&show("a.rs", b"a\nb")[..], [Block::Lines { lines }] if lines.len() == 2));
        assert!(matches!(show("a.bin", b"a\0b")[0], Block::Note { .. }));
        assert!(matches!(show("a.png", b"\0")[0], Block::Image { .. }));
        let long = show("long", "x\n".repeat(LINES + 1).as_bytes());
        assert_eq!(long.len(), 2, "it says that there is more");
        let huge = show("huge.md", "é".repeat(BYTES as usize).as_bytes());
        assert_eq!(huge.len(), 2);
        assert!(of(&folder.path().join("missing")).is_err());
    }

    #[test]
    fn a_pipe_with_the_name_of_a_readme_holds_up_nobody() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("README.md");
        paths::pipe(&path);
        let (send, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || send.send(of(&path)));
        let answer = answer.recv_timeout(std::time::Duration::from_secs(20));
        let problem = answer.expect("an answer").expect_err("it is no text");
        assert!(problem.to_string().contains("not a normal file"));
    }
}
