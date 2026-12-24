//! Appearance facts that the graphical front ends share.

use std::{fs, path::Path};

/// The Ghostty `font-size` in points. On macOS, one point is one CSS pixel.
/// Ghostty reads the XDG file first and the macOS file second; the last value wins.
// Limit: `config-file` includes are not followed. Revisit if the font size
// moves to an included file.
pub fn ghostty_font_size(home: &Path) -> Result<Option<f64>, String> {
    let mut size = None;
    for dir in [
        gator::config::config_home(home).join("ghostty"),
        home.join("Library/Application Support/com.mitchellh.ghostty"),
    ] {
        for name in ["config", "config.ghostty"] {
            let path = dir.join(name);
            let contents = match fs::read_to_string(&path) {
                Ok(contents) => contents,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(format!("failed to read {}: {error}", path.display())),
            };
            if let Some(value) = last_font_size(&contents) {
                size = Some(
                    value
                        .parse::<f64>()
                        .ok()
                        .filter(|size| *size > 0.0)
                        .ok_or_else(|| {
                            format!(
                                "unexpected Ghostty font-size {value:?} in {}",
                                path.display()
                            )
                        })?,
                );
            }
        }
    }
    Ok(size)
}

/// The value of the last `font-size = N` line of a Ghostty config.
fn last_font_size(contents: &str) -> Option<&str> {
    contents
        .lines()
        .rev()
        .filter_map(|line| line.trim().split_once('='))
        .find(|(key, _)| key.trim() == "font-size")
        .map(|(_, value)| value.trim().trim_matches('"'))
}

#[cfg(test)]
mod tests {
    use super::last_font_size;

    #[test]
    fn ghostty_font_size_takes_the_last_value() {
        let config =
            "font-size=12\n# font-size=30\nfont-family=\"JetBrains Mono\"\nfont-size = 20\n";
        assert_eq!(last_font_size(config), Some("20"));
        assert_eq!(last_font_size("theme=dark\n"), None);
    }
}
