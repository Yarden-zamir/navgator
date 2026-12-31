//! The themes of the app as style rules for the website. The page around the
//! demo changes with it, and no color exists twice.

use navgator_core::theme::{builtin, Chrome, Palette, Shadow, Theme};

fn colors(palette: &Palette) -> String {
    let names = [
        ("canvas", palette.canvas),
        ("surface", palette.surface),
        ("raised", palette.raised),
        ("ink", palette.ink),
        ("muted", palette.muted),
        ("hairline", palette.hairline),
        ("line", palette.line),
        ("select", palette.select),
        ("select-ink", palette.select_ink),
        ("hit", palette.hit),
        ("accent", palette.accent),
        ("accent-ink", palette.accent_ink),
        ("wait", palette.wait),
        ("shade", palette.shadow),
    ];
    names.map(|(name, color)| format!("--{name}:{color};")).concat()
}

fn shape(theme: &Theme) -> String {
    let shape = &theme.shape;
    let offset = shape.shadow_offset + 1.;
    let shadow = match shape.shadow {
        Shadow::Hard => format!("{offset}px {offset}px 0 var(--shade)"),
        Shadow::Soft => "0 6px 24px rgb(0 0 0 / .14)".to_string(),
        Shadow::None => "0 0 0 transparent".to_string(),
    };
    let dots = if shape.chrome == Chrome::Dots { "1.2px" } else { "0px" };
    let sans = if shape.sans == shape.mono { "var(--mono)" } else { "var(--text)" };
    format!(
        "--radius:{}px;--edge:{}px;--shadow:{shadow};--dot:{dots};--sans:{sans};--strong:{};",
        shape.card_radius,
        shape.edge.max(1.),
        shape.strong_weight,
    )
}

fn main() {
    let first = "neo-brutalism";
    for theme in builtin() {
        let id = &theme.id;
        let side = |name: &str, palette| {
            let shots = format!("--shot:url(shots/{id}-{name}.webp);--shot-phone:url(shots/{id}-{name}-phone.webp);--shot-held:url(shots/held-{name}.webp);--shot-servers:url(shots/servers-{name}.webp);--shot-previews:url(shots/previews-{name}.webp);");
            colors(palette) + &shots
        };
        let (light, dark) = (side("light", &theme.light), side("dark", &theme.dark));
        let shape = shape(&theme);
        // The first one also holds when nothing is chosen.
        let root = if id == first {
            ":root".to_string()
        } else {
            format!(":root:has(#theme-{id}:checked)")
        };
        println!("{root}{{color-scheme:light;{light}{shape}}}");
        println!("@media(prefers-color-scheme:dark){{{root}:not(:has(#mode-light:checked)){{color-scheme:dark;{dark}}}}}");
        println!("{root}:has(#mode-dark:checked){{color-scheme:dark;{dark}}}");
        // A card that shows this theme, whatever the page has on.
        let card = format!("[data-theme={id}]");
        println!("{card}{{{light}{shape}}}");
        println!("@media(prefers-color-scheme:dark){{:root:not(:has(#mode-light:checked)) {card}{{{dark}}}}}");
        println!(":root:has(#mode-dark:checked) {card}{{{dark}}}");
        // The one that is on has a mark.
        println!(":root:has(#theme-{id}:checked) .cards {card}{{outline:3px solid var(--accent);outline-offset:3px}}");
    }
}
