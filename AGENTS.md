# AGENTS.md

Read [the pillars](docs/pillars.md) first. They decide what a spec does not. Then read [the specs](docs/specs/README.md) of what you change, and [the architecture](docs/architecture.md) for where it goes.

- Each spec is bound to its code and its tests by lines such as `// spec: docs/specs/list.md#7`. `rg 'docs/specs/list.md'` finds them all. Change what they do, and the spec changes in the same commit. If the spec is right, fix the code.
- New behavior comes with its requirement and the test that proves it. `cargo test -p navgator-core --test specs` checks both.

- `engine/` is a list with previews that anything can be built with. `launcher/` is navgator, which is built with it. The engine never needs the launcher and never says a word of it. What would also be right for a list of boats goes into the engine; all else is a plugin.
- `engine/core`, `launcher/product` and everything in `engine/panel` outside `src/platform/macos` build for wasm32: no threads, files, processes or clocks. A plugin knows no other plugin.
- `demo/` holds made-up projects for the tests, `demo/src/page/` the plugins of the demo page (what they offer is in `plugins.toml`), and `demo/page/` that page. `site/` is the website around it. `plugins/` holds an example plugin, `skills/` the skill for agents.
- A control in the app is bound to a `Command` or an `Action` and shows its key from the keymap. Never write a key as text.
- A name or a description in the settings is plain first, with the mechanism behind it in brackets where that tells something: an API, a program, a file, a limit, a permission. It is what the code does, and a path comes from the code.
- Verify with `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`. For `engine/core`, `engine/panel`, `launcher/product` and `demo/`, also `cargo check -p navgator-page --target wasm32-unknown-unknown`.
- `cargo test -p navgator-panel` tries the engine alone, with another product. `cargo test -p navgator-app` drives the real app offscreen and never shows a window. Keep `platform::stay_offscreen()` first. Look at the screenshots that `NAVGATOR_SHOTS=<folder>` writes; `NAVGATOR_GALLERY=<theme>` draws a theme in all sizes and densities (`NAVGATOR_MODE=light|dark` only one half), and `NAVGATOR_SPEED=1` with `--release` measures it.
- Never interrupt the owner, who works at this Mac: a test shows no window, takes no focus, presses no real key, leaves the real clipboard alone and never starts `navgator-app`. `NAVGATOR_CLIPBOARD=<file>` stands in for the clipboard. What can be tried in no other way is asked of the owner first.
- Try it on real folders with `NAVGATOR_HOME=<temp folder>`, which keeps config, tags and caches apart. Without it, a `navgator-app` outside of a bundle does not start. Names in code, tests and docs are made up: acorn, ferry, tidepool, lantern.
- The Mac of the owner checks each pull request of this repo and main, and builds the releases: `scripts/mac-build.sh`, started by `kitshn.recipe.ts`. A build waits for the others up to 2 hours in the line of kitshn and 2 more in the script, and 5 minutes for busy processors. Then it builds with fewer jobs. GitHub does it when that Mac cannot (offline, closed or low on battery), and always for forks. A pull request that changes only `.md` files in `docs/`, `skills/` and the root runs only the tests of the specs. The code runs in a fence without internet, without the home of the owner and with only `TMPDIR` and the checkout to write to. A test must get along with that. A change of the recipe counts after a deploy of the website.
- The website: `scripts/build-site.sh`, then `node scripts/site-check.mjs <folder with playwright-core> [folder for screenshots]`. After a change of the look, make its pictures again with `scripts/site-shots.mjs`. Every claim on it must be true, and it asks no other site for anything.
- A `!` in the subject of any commit of a merge makes a major release. Use it only when a config, a plugin or a call of the command that worked breaks. The crates are not published, so a changed function is internal.
- There is one user and one Mac. So no migration, no import and no cleanup after an older version stays once it has run here, unless Yarden asks for it.
- A new built-in feature shows in the demo when a plugin of `demo/src/page/` has data for it.
- How to write a plugin is in `docs/plugins.md`.
- When asked to build this repo, default to `cargo build --release` unless a debug build is explicitly requested.
