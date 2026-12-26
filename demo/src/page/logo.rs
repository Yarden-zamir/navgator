//! Logos of the made-up projects. They stand at `<website>/icon.svg`.

macro_rules! logos {
    ($($name:literal),* $(,)?) => {
        const LOGOS: &[(&str, &str)] =
            &[$(($name, include_str!(concat!("logos/", $name, ".svg")))),*];
    };
}

logos!(
    "charts",
    "harbor-map",
    "kelp",
    "lantern",
    "letterpress",
    "moss",
    "paper-planes",
    "postcards",
    "tidepool",
);

/// The width and height of every logo.
pub const SIDE: f32 = 32.;

/// The SVG at an address, if it is one of ours.
pub fn at(url: &str) -> Option<&'static str> {
    let name = url
        .strip_prefix("https://")?
        .strip_suffix(".example/icon.svg")?;
    LOGOS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, svg)| *svg)
}
