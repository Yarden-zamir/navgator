//! What a copied text is, and the other ways to write it. Pure: it looks at
//! nothing but the text.

use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Link(url::Url),
    /// Red, green, blue and how solid it is.
    Color([u8; 4]),
    Json(Value),
    /// A path that starts at the top or in the home folder.
    Path(String),
    Mail,
    Code,
    Text,
}

impl What {
    pub fn of(text: &str) -> Self {
        let text = text.trim();
        let word = !text.is_empty() && !text.contains(char::is_whitespace);
        if word {
            if let Some(url) = link(text) {
                return Self::Link(url);
            }
            if is_mail(text) {
                return Self::Mail;
            }
        }
        if let Some(color) = color(text) {
            return Self::Color(color);
        }
        if is_path(text) {
            return Self::Path(text.to_string());
        }
        if text.starts_with(['{', '[']) {
            if let Ok(value) = serde_json::from_str::<Value>(text) {
                return Self::Json(value);
            }
        }
        if is_code(text) {
            return Self::Code;
        }
        Self::Text
    }

    /// The word for `what:` in a search.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Link(_) => "link",
            Self::Color(_) => "color",
            Self::Json(_) => "json",
            Self::Path(_) => "path",
            Self::Mail => "mail",
            Self::Code => "code",
            Self::Text => "text",
        }
    }

    pub fn sign(&self) -> &'static str {
        match self {
            Self::Link(_) => "\u{f0c1}",
            Self::Color(_) => "\u{f53f}",
            Self::Json(_) => "\u{e60b}",
            Self::Path(_) => "\u{f07b}",
            Self::Mail => "\u{f0e0}",
            Self::Code => "\u{f121}",
            Self::Text => "\u{f0f6}",
        }
    }

    /// Other ways to write it: id, label and text. Never one that is the same.
    pub fn ways(&self, text: &str) -> Vec<(&'static str, &'static str, String)> {
        let mut ways = Vec::new();
        match self {
            Self::Link(url) => {
                ways.push(("clean", "Paste without tracking", clean(url)));
                let name = url.host_str().unwrap_or_default().trim_start_matches("www.");
                ways.push(("markdown", "Paste as a Markdown link", format!("[{name}]({url})")));
            }
            Self::Color([r, g, b, a]) => {
                let solid = *a == 255;
                let share = format!("{:.2}", f32::from(*a) / 255.);
                let share = share.trim_end_matches('0').trim_end_matches('.');
                let hex = match solid {
                    true => format!("#{r:02x}{g:02x}{b:02x}"),
                    false => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
                };
                let (h, s, l) = hsl([*r, *g, *b]);
                let (rgb, hsl) = match solid {
                    true => (format!("rgb({r}, {g}, {b})"), format!("hsl({h}, {s}%, {l}%)")),
                    false => (
                        format!("rgba({r}, {g}, {b}, {share})"),
                        format!("hsla({h}, {s}%, {l}%, {share})"),
                    ),
                };
                ways.push(("hex", "Paste as hex", hex));
                ways.push(("rgb", "Paste as rgb", rgb));
                ways.push(("hsl", "Paste as hsl", hsl));
            }
            Self::Json(value) => {
                let tidy = serde_json::to_string_pretty(value).unwrap_or_default();
                ways.push(("tidy", "Paste tidy JSON", tidy));
                ways.push(("compact", "Paste compact JSON", value.to_string()));
            }
            _ => {}
        }
        if text.trim().contains('\n') && !matches!(self, Self::Json(_)) {
            let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
            ways.push(("line", "Paste as one line", line));
        }
        if text.trim() != text {
            ways.push(("trim", "Paste without the space around it", text.trim().to_string()));
        }
        ways.retain(|(_, _, way)| way != text && !way.is_empty());
        ways
    }
}

fn link(text: &str) -> Option<url::Url> {
    let url = url::Url::parse(text).ok()?;
    let web = matches!(url.scheme(), "http" | "https") && url.host_str().is_some();
    web.then_some(url)
}

/// The address of a repo in a link to anything inside it, for a clone.
pub fn repo(url: &url::Url) -> Option<String> {
    let host = url.host_str()?;
    if !matches!(host, "github.com" | "gitlab.com" | "codeberg.org") {
        return None;
    }
    let mut parts = url.path_segments()?.filter(|part| !part.is_empty());
    let (owner, name) = (parts.next()?, parts.next()?);
    // Pages of the site itself, which look the same.
    let page = matches!(
        owner,
        "settings" | "orgs" | "topics" | "marketplace" | "features" | "search" | "notifications"
    );
    let name = name.trim_end_matches(".git");
    (!page).then(|| format!("https://{host}/{owner}/{name}"))
}

/// Without the parts that only tell the site where the user comes from.
fn clean(url: &url::Url) -> String {
    let follows = |name: &str| {
        name.starts_with("utm_")
            || matches!(
                name,
                "fbclid"
                    | "gclid"
                    | "dclid"
                    | "msclkid"
                    | "igshid"
                    | "mc_cid"
                    | "mc_eid"
                    | "si"
                    | "ref_src"
                    | "_hsenc"
                    | "_hsmi"
                    | "yclid"
            )
    };
    let pairs = url.query_pairs().into_owned().collect::<Vec<_>>();
    if !pairs.iter().any(|(name, _)| follows(name)) {
        return url.to_string();
    }
    let kept = pairs.iter().filter(|(name, _)| !follows(name)).collect::<Vec<_>>();
    let mut url = url.clone();
    url.set_query(None);
    if !kept.is_empty() {
        let mut query = url.query_pairs_mut();
        for (name, value) in kept {
            query.append_pair(name, value);
        }
    }
    url.to_string()
}

fn is_mail(text: &str) -> bool {
    let text = text.strip_prefix("mailto:").unwrap_or(text);
    text.split_once('@').is_some_and(|(name, host)| {
        !name.is_empty()
            && !name.contains(['/', ':'])
            && host.contains('.')
            && !host.starts_with('.')
            && !host.ends_with('.')
            && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
    })
}

fn is_path(text: &str) -> bool {
    let starts = text.starts_with("~/") || text.starts_with('/') && !text.starts_with("//");
    starts && text.len() > 2 && text.len() < 1024 && !text.contains('\n')
}

pub fn color(text: &str) -> Option<[u8; 4]> {
    if let Some(hex) = text.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let digit = |at: usize| u8::from_str_radix(&hex[at..=at], 16).ok().map(|one| one * 17);
        let pair = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok();
        return match hex.len() {
            3 => Some([digit(0)?, digit(1)?, digit(2)?, 255]),
            6 => Some([pair(0)?, pair(2)?, pair(4)?, 255]),
            8 => Some([pair(0)?, pair(2)?, pair(4)?, pair(6)?]),
            _ => None,
        };
    }
    let lower = text.to_ascii_lowercase();
    let (name, rest) = lower.split_once('(')?;
    let inside = rest.strip_suffix(')')?;
    let parts = inside.split([',', '/', ' ']).filter(|part| !part.is_empty()).collect::<Vec<_>>();
    let number = |at: usize, whole: f32| -> Option<f32> {
        let part = parts.get(at)?;
        let value = match part.strip_suffix('%') {
            Some(share) => share.parse::<f32>().ok()? / 100. * whole,
            None => part.trim_end_matches("deg").parse::<f32>().ok()?,
        };
        value.is_finite().then_some(value)
    };
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    let solid = match parts.len() {
        4 => (number(3, 1.)?.clamp(0., 1.) * 255.).round() as u8,
        _ => 255,
    };
    match name {
        "rgb" | "rgba" => {
            let part = |at| number(at, 255.).map(|one| one.clamp(0., 255.).round() as u8);
            Some([part(0)?, part(1)?, part(2)?, solid])
        }
        "hsl" | "hsla" => {
            let share = |at| number(at, 100.).map(|one| one.clamp(0., 100.) / 100.);
            let [r, g, b] = from_hsl(number(0, 360.)?.rem_euclid(360.), share(1)?, share(2)?);
            Some([r, g, b, solid])
        }
        _ => None,
    }
}

fn from_hsl(hue: f32, s: f32, l: f32) -> [u8; 3] {
    let part = |n: f32| {
        let k = (n + hue / 30.) % 12.;
        let value = l - s * l.min(1. - l) * (k - 3.).min(9. - k).clamp(-1., 1.);
        (value * 255.).round() as u8
    };
    [part(0.), part(8.), part(4.)]
}

fn hsl(color: [u8; 3]) -> (u32, u32, u32) {
    let [r, g, b] = color.map(|part| f32::from(part) / 255.);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let (l, width) = ((most + least) / 2., most - least);
    if width == 0. {
        return (0, 0, (l * 100.).round() as u32);
    }
    let s = width / (1. - (2. * l - 1.).abs());
    let hue = if most == r {
        ((g - b) / width).rem_euclid(6.)
    } else if most == g {
        (b - r) / width + 2.
    } else {
        (r - g) / width + 4.
    };
    let round = |value: f32| value.round() as u32;
    (round(hue * 60.) % 360, round(s * 100.), round(l * 100.))
}

/// Good enough to pick a font: a wrong guess only looks different.
fn is_code(text: &str) -> bool {
    let lines = text.lines().filter(|line| !line.trim().is_empty());
    let (mut all, mut code) = (0_usize, 0_usize);
    for line in lines.take(60) {
        all += 1;
        let line = line.trim();
        let ends = line.ends_with('{')
            || line.ends_with(['}', ';', ')', ',']) && line.contains(['(', '=', ';', '"']);
        let starts = [
            "fn ", "let ", "const ", "import ", "from ", "def ", "class ", "func ", "var ", "#!/",
            "// ", "#include", "use ", "pub ", "return ", "if (", "git ", "cd ", "curl ", "brew ",
            "npm ", "cargo ", "$ ", "SELECT ", "export ",
        ]
        .iter()
        .any(|word| line.starts_with(word));
        code += usize::from(ends || starts);
    }
    code > 0 && code * 5 >= all * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str) -> &'static str {
        What::of(text).word()
    }

    // spec: docs/specs/clipboard.md#6
    #[test]
    fn a_text_says_what_it_is() {
        for (text, what) in [
            ("https://tides.example.com/a?b=1", "link"),
            ("see https://tides.example.com", "text"),
            ("#ff8800", "color"),
            ("#fix", "text"),
            ("#1234", "text"),
            ("rgb(255, 136, 0)", "color"),
            ("hsl(32deg 100% 50% / 50%)", "color"),
            ("{\"tide\": [1, 2]}", "json"),
            ("{tide}", "text"),
            ("~/code/tidepool", "path"),
            ("/usr/bin/env", "path"),
            ("// a remark", "code"),
            ("ada@tides.example.com", "mail"),
            ("git@github.com:ferry/tide.git", "text"),
            ("let tide = 1;\nlet moon = 2;", "code"),
            ("High tide is at noon.\nBring boots.", "text"),
            ("", "text"),
        ] {
            assert_eq!(word(text), what, "{text}");
        }
    }

    #[test]
    fn a_color_goes_around() {
        assert_eq!(color("hsl(32, 100%, 50%)"), Some([255, 136, 0, 255]));
        assert_eq!(hsl([255, 136, 0]), (32, 100, 50));
        assert_eq!(color("rgba(0, 0, 0, 0.5)"), Some([0, 0, 0, 128]));
        assert_eq!(color("rgb(1, 2)"), None);
        assert_eq!(color("#ééé"), None);
        let ways = What::of("#f80").ways("#f80");
        let ways = ways.iter().map(|(_, _, way)| way.as_str()).collect::<Vec<_>>();
        assert_eq!(ways, ["#ff8800", "rgb(255, 136, 0)", "hsl(32, 100%, 50%)"]);
    }

    #[test]
    fn a_link_loses_only_what_follows_the_user() {
        let url = |text: &str| url::Url::parse(text).expect("an address");
        let clean = |text: &str| super::clean(&url(text));
        assert_eq!(
            clean("https://a.example.com/x?utm_source=mail&page=2&fbclid=9#top"),
            "https://a.example.com/x?page=2#top"
        );
        assert_eq!(clean("https://a.example.com/x?si=1"), "https://a.example.com/x");
        let same = "https://a.example.com/x?q=a%20b";
        assert_eq!(clean(same), same, "nothing to take out, nothing to change");
        assert_eq!(
            repo(&url("https://github.com/ferry/tide.git")).as_deref(),
            Some("https://github.com/ferry/tide")
        );
        assert_eq!(
            repo(&url("https://github.com/ferry/tide/pull/7")).as_deref(),
            Some("https://github.com/ferry/tide")
        );
        assert_eq!(repo(&url("https://github.com/ferry")), None);
        assert_eq!(repo(&url("https://github.com/settings/keys")), None);
        assert_eq!(repo(&url("https://example.com/a/b")), None);
    }

    #[test]
    fn no_way_is_the_text_itself() {
        let ways = |text: &str| {
            let ways = What::of(text).ways(text).into_iter();
            ways.map(|(id, _, _)| id).collect::<Vec<_>>()
        };
        assert_eq!(ways("{\"a\":1}"), ["tidy"]);
        assert_eq!(ways("high\ntide"), ["line"]);
        assert_eq!(ways(" tide "), ["trim"]);
        assert!(ways("tide").is_empty());
    }
}
