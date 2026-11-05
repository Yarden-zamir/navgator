//! Follow the active T3 Code theme, so the page looks native in the T3
//! preview and stays consistent in a plain browser.
//!
//! T3 keeps the theme name in `~/.t3/userdata/settings.json` (`defaultTheme`)
//! and user themes in `~/.t3/userdata/themes/<name>.json`. The page uses the
//! same CSS variable names as T3 (`--app-theme-*`, `--radius`, ...).
// Limit: built-in T3 themes have no JSON file, so the page keeps its own
// defaults for them. Revisit if T3 starts to ship built-in themes as files.

use crate::model::WebSettings;
use serde_json::{Map, Value};
use std::{fs, path::Path};

/// The `:root` rule for the active T3 theme, or `None` when no user theme is active.
pub fn t3_theme_css(home: &Path) -> Result<Option<String>, String> {
    let userdata = home.join(".t3").join("userdata");
    let settings_path = userdata.join("settings.json");
    let Some(settings) = read_json(&settings_path)? else {
        return Ok(None);
    };
    let Some(name) = settings.get("defaultTheme").and_then(Value::as_str) else {
        return Ok(None);
    };
    if !name
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(format!(
            "unexpected T3 theme name {name:?} in {}",
            settings_path.display()
        ));
    }
    let Some(theme) = read_json(&userdata.join("themes").join(format!("{name}.json")))? else {
        return Ok(None);
    };
    Ok(Some(theme_css(&theme)))
}

/// The page font size, in CSS pixels, that `styles.css` scales from.
const PAGE_FONT_SIZE: f64 = 14.0;

/// The fallback stack after a sans font, the same as T3 (`apps/web/src/appearanceFonts.ts`).
const SANS_FALLBACK: &str =
    "-apple-system, BlinkMacSystemFont, \"Segoe UI\", system-ui, sans-serif";

/// A `:root` rule for the page font. The `[web]` config comes first, then the
/// Ghostty `font-size`. Empty when nothing sets a font.
pub fn font_css(home: &Path, web: &WebSettings) -> Result<String, String> {
    let size = match web.font_size {
        Some(size) => Some(size),
        None => ghostty_font_size(home)?,
    };
    let mut declarations = Vec::new();
    if let Some(size) = size {
        declarations.push(format!("  --font-scale: {};", size / PAGE_FONT_SIZE));
    }
    if let Some(families) = web.font_family.as_deref().and_then(css_font_families) {
        // The config load rejects these characters; a value must never end the rule.
        assert!(
            !families.contains([';', '{', '}', '<']),
            "web.font_family {families:?} passed the config check"
        );
        declarations.push(format!("  --font-sans: {families}, {SANS_FALLBACK};"));
    }
    Ok(if declarations.is_empty() {
        String::new()
    } else {
        format!(":root {{\n{}\n}}\n", declarations.join("\n"))
    })
}

/// The Ghostty `font-size` in points. On macOS, one point is one CSS pixel.
/// Ghostty reads the XDG file first and the macOS file second; the last value wins.
// Limit: `config-file` includes are not followed. Revisit if the font size
// moves to an included file.
fn ghostty_font_size(home: &Path) -> Result<Option<f64>, String> {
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

fn read_json(path: &Path) -> Result<Option<Value>, String> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("failed to read {}: {error}", path.display())),
    };
    serde_json::from_str(&contents)
        .map(Some)
        .map_err(|error| format!("failed to parse {}: {error}", path.display()))
}

fn theme_css(theme: &Value) -> String {
    let mut declarations = Vec::new();
    let mut push = |name: String, value: &str| {
        // Theme files are local and trusted, but a value must never end the rule.
        if !value.contains([';', '{', '}', '<']) {
            declarations.push(format!("  {name}: {value};"));
        }
    };

    let appearance = match theme.get("appearance").and_then(Value::as_str) {
        Some("dark") => "dark",
        _ => "light",
    };
    push("color-scheme".to_string(), appearance);
    for key in ["canvas", "accent"] {
        if let Some(value) = theme.get(key).and_then(Value::as_str) {
            push(format!("--app-theme-{key}"), value);
        }
    }
    if let Some(colors) = theme.get("colors").and_then(Value::as_object) {
        for (key, value) in colors {
            if let Some(value) = value.as_str() {
                push(format!("--app-theme-{}", kebab_case(key)), value);
            }
        }
    }
    let string = |key: &str| theme.get(key).and_then(Value::as_str);
    if let Some(value) = string("radius") {
        push("--radius".to_string(), value);
    }
    if let Some(value) = string("borderWidth") {
        push("--theme-border-width".to_string(), value);
    }
    if let Some(value) = string("shadow") {
        push("--theme-shadow".to_string(), value);
    }
    if let Some(value) = string("canvasPatternColor") {
        push("--theme-canvas-pattern-color".to_string(), value);
    }
    if let Some(value) = string("canvasPattern") {
        push("--theme-canvas-pattern".to_string(), value);
    }
    // Same fallback stacks as T3 (`apps/web/src/appearanceFonts.ts`): concrete
    // monospace names first, because some engines alias `ui-monospace` to the
    // proportional system font.
    let fonts = theme.get("fonts").and_then(Value::as_object);
    for (key, fallback) in [
        ("sans", SANS_FALLBACK),
        (
            "code",
            "\"SF Mono\", \"SFMono-Regular\", Menlo, Consolas, \"Liberation Mono\", monospace",
        ),
    ] {
        let families = fonts
            .and_then(|fonts: &Map<String, Value>| fonts.get(key))
            .and_then(Value::as_str)
            .and_then(css_font_families);
        if let Some(families) = families {
            push(format!("--font-{key}"), &format!("{families}, {fallback}"));
        }
    }
    format!(":root {{\n{}\n}}\n", declarations.join("\n"))
}

/// A theme font is one family or a comma-separated list, as in T3. Quoted
/// names and single identifiers (`monospace`) stay; other names get quotes.
fn css_font_families(input: &str) -> Option<String> {
    let families = input
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| {
            let quoted = name.len() >= 2
                && (name.starts_with('"') && name.ends_with('"')
                    || name.starts_with('\'') && name.ends_with('\''));
            let identifier = name.starts_with(|ch: char| ch.is_ascii_alphabetic())
                && name
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-');
            if quoted || identifier {
                name.to_string()
            } else {
                format!("\"{}\"", name.replace('"', ""))
            }
        })
        .collect::<Vec<_>>();
    (!families.is_empty()).then(|| families.join(", "))
}

fn kebab_case(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    for ch in key.chars() {
        if ch.is_ascii_uppercase() {
            out.push('-');
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{font_css, last_font_size, theme_css};
    use crate::model::WebSettings;
    use serde_json::json;

    #[test]
    fn web_config_overrides_the_ghostty_font_size() {
        let home = std::env::temp_dir().join(format!("navgator-font-css-{}", std::process::id()));
        // Ghostty reads the macOS file last, so its value wins over any XDG file.
        let ghostty = home.join("Library/Application Support/com.mitchellh.ghostty");
        std::fs::create_dir_all(&ghostty).expect("create Ghostty config folder");
        std::fs::write(ghostty.join("config"), "font-size = 21\n").expect("write Ghostty config");
        let from_ghostty = font_css(&home, &WebSettings::default());
        let from_config = font_css(
            &home,
            &WebSettings {
                font_family: Some("JetBrains Mono".to_string()),
                font_size: Some(28.0),
            },
        );
        std::fs::remove_dir_all(&home).expect("remove test home");

        assert!(from_ghostty
            .expect("Ghostty font css")
            .contains("--font-scale: 1.5;"));
        let from_config = from_config.expect("config font css");
        assert!(from_config.contains("--font-scale: 2;"));
        assert!(from_config.contains("--font-sans: \"JetBrains Mono\", -apple-system"));
    }

    #[test]
    fn ghostty_font_size_takes_the_last_value() {
        let config =
            "font-size=12\n# font-size=30\nfont-family=\"JetBrains Mono\"\nfont-size = 20\n";
        assert_eq!(last_font_size(config), Some("20"));
        assert_eq!(last_font_size("theme=dark\n"), None);
    }

    #[test]
    fn maps_theme_fields_to_t3_variable_names() {
        let css = theme_css(&json!({
            "appearance": "dark",
            "canvas": "#15122B",
            "colors": { "surfaceRaised": "#1D1938", "text": "#F3F0FF" },
            "radius": "0.25rem",
            "borderWidth": "2px",
            "shadow": "4px 4px 0 0 #B9A8FF",
            "fonts": { "sans": "Bricolage Grotesque" }
        }));
        assert!(css.contains("color-scheme: dark;"));
        assert!(css.contains("--app-theme-canvas: #15122B;"));
        assert!(css.contains("--app-theme-surface-raised: #1D1938;"));
        assert!(css.contains("--theme-border-width: 2px;"));
        assert!(css.contains("--font-sans: \"Bricolage Grotesque\", -apple-system,"));
    }

    #[test]
    fn keeps_a_font_stack_from_the_theme() {
        let css = theme_css(&json!({
            "fonts": { "code": "\"JetBrainsMono Nerd Font Mono\", \"JetBrains Mono\", monospace" }
        }));
        assert!(css.contains(
            "--font-code: \"JetBrainsMono Nerd Font Mono\", \"JetBrains Mono\", monospace, \"SF Mono\","
        ));
        assert!(!css.contains("\"\""));
    }

    #[test]
    fn drops_values_that_could_end_the_rule() {
        let css = theme_css(&json!({ "colors": { "text": "red; } body { display: none" } }));
        assert!(!css.contains("display: none"));
    }
}
