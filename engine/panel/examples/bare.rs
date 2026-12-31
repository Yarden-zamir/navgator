//! The engine as an app of its own, without a plugin of ours. What is in
//! `~/.config/bare/plugins` is all that it can do.
//!
//! `BARE_HOME=/tmp/bare cargo run -p navgator-panel --example bare`

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    use navgator_core::product::Product;
    use navgator_mac::world::Mac;

    const PRODUCT: Product =
        Product { name: "Bare", id: "bare", bundle: "org.example.bare", ..Product::BARE };
    let first = |_: &Mac| Ok("[app]\nhotkey = \"ctrl+alt+b\"\n".to_string());
    navgator_panel::run(Mac::new(&PRODUCT, first), |mac| navgator_mac::start(mac, Vec::new()))
}

#[cfg(not(target_os = "macos"))]
fn main() {}
