# AGENTS.md

- `core/` holds what navgator is about, without the outside world: items in a tree, the query language, ranking, rules, commands with their keys, themes, the plugin contract and the host. It builds for wasm32: no threads, files, processes or clocks.
- `local/` holds the plugins that touch this Mac, one module each. A plugin knows no other plugin.
- `app/` is the app: a macOS panel, and the same app in a browser page. It talks to `core::host::Host` only and knows no plugin. Everything outside `app/src/platform/macos` builds for wasm32.
- `cli/` is `navgator` for the shell and for agents. `demo/` holds made-up projects for the tests and the demo page. `plugins/` holds an example plugin, `skills/` the skill for agents.
- A control in the app is bound to a `Command` or an `Action` and shows its key from the keymap. Never write a key as text.
- Views ask the `Ui` global for colors and sizes and never for the name of a theme.
- A failure is a `Problem`: what did not happen, why, and a fix where there is one.
- Verify with `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`. For `core/`, `demo/` and `app/`, also `cargo check -p navgator-app -p navgator-demo --lib --target wasm32-unknown-unknown`.
- `cargo test -p navgator-app` drives the real app offscreen and never shows a window. Keep `platform::stay_offscreen()` first. Look at the screenshots that `NAVGATOR_SHOTS=<folder>` writes; `NAVGATOR_GALLERY=<theme>` draws a theme in all sizes and densities, and `NAVGATOR_SPEED=1` with `--release` measures it.
- Try it on real folders with `NAVGATOR_HOME=<temp folder>`, which keeps config, tags and caches apart. Names in code, tests and docs are made up: acorn, ferry, tidepool, lantern.
- Follow `docs/app-spec.md` and `docs/plugins.md`.
- When asked to build this repo, default to `cargo build --release` unless a debug build is explicitly requested.
