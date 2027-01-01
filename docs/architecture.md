# Architecture

How the code is cut, and the rules that keep it so. What navgator does is in the [specs](specs/README.md), and why is in the [pillars](pillars.md).

## Two parts

**`engine/` is a list with previews, one key away.** Anything can be built with it, and it knows none of it. **`launcher/` is navgator**: the plugins, the words and the defaults that make the engine a launcher for everything on a Mac. The launcher needs the engine. The engine never needs the launcher, also not for a test, so it could move to a repo of its own as it is.

A product is one `Product` (name, folders, defaults, presets) and its plugins:

```rust
navgator_panel::run(Mac::new(&PRODUCT, first_config), |mac| navgator_mac::start(mac, plugins))
```

`engine/panel/examples/bare.rs` is the engine without a plugin of ours, and `engine/panel/tests/alone.rs` a small product of its own.

Where does a change go? What would also be right for a list of boats goes into the engine, in words that fit boats. All else is a plugin or a word of the launcher. What the engine has to know about a kind of item, the plugin says with `Kind`: that it is a copy of its parent (a worktree), that it is here or elsewhere (a repo), that it names the line (a pull request).

## The kernel of the engine knows five things

| | |
| --- | --- |
| **Item** | A repo, a pull request, a copied text. It has facts, a state and a picture. |
| **Link** | What an item hangs on (`on`) and what it is about (`links`), by name. |
| **View** | A search and how it shows. The list, the inside of an item and the rows of a preview are the same thing. |
| **Action** | What can be done. It says whether it needs a folder (`folder`) or gives one (`gives`), and the kernel puts the two together. |
| **Rule** | A search with an effect: hide, raise, nest, tag. |

When a feature needs something that these cannot say, make one of them more general. Do not add a sixth for one plugin.

## Crates

| | Holds | Knows |
| --- | --- | --- |
| `engine/core` | the kernel, the contract of a plugin, the host, the config, commands and themes | nothing outside. Files, processes, threads and clocks come in through `world::World` |
| `engine/mac` | files, programs, pictures and other apps on a Mac, and the plugins in the folder of the user | `core` |
| `engine/panel` | the panel, and the same in a page | `core::host::Host`. `platform/macos` also uses `mac` |
| `launcher/product` | what navgator is: its name, defaults, presets and words | `core` |
| `launcher/plugins` | the plugins, one module each | `core`, `mac`, `product` |
| `launcher/app` | Navgator.app: one call of the engine, and the UI checks | `panel`, `plugins` |
| `launcher/cli` | `navgator` | `core`, `mac`, `plugins`, `product` |
| `demo/` | made-up projects for the tests and the page | `core`, `panel`, `product` |

`engine/core/tests/specs.rs` fails when the engine needs the launcher or says a word of it, when the panel names a plugin, or when a plugin uses another one. What plugins share is in `engine/mac` (`access` for other apps, `run` for programs, `strike` for keys and clicks, `tap` for listening to them, `hear` for what the user presses, `layout` for what a key writes, `board` for the clipboard, `address`, `icons`, `paths`) or a module of its own in `launcher/plugins` (`git` for reading repos, `spotlight`, `picture_text` for OCR).

## Rules for the code

- One question, one place. Every form is `shell::form::Fields`. A setting that is a switch or one of a few values is in `setting.rs`, for the page, the menus and `>`. Every change of the config is one of `config::change`, and in the app it goes through `Host::change` and its neighbours in `host::past`, which can undo it. A program that a plugin starts goes through `run`, which ends it in time; only `mdfind` and the `curl` for icons have their own way to end. Every question to another app goes through `access`. What an action asks and what comes after it is `core::flow`: only a `Flow` can run one, once, and only when nothing is left to ask. Everything that removes or changes a checkout asks `git::only_here` first.
- `Plugin::actions` says what is known, and `Plugin::look` finds out the rest on a worker. Nothing on the main thread waits for the disk, macOS or a program.
- A call of a plugin ends with its `Sink`, once, also when the plugin breaks. Helpers get an `Out`, which can only put. A plugin that watches something does it in `Plugin::follow`, with the `Base` that it gets there.
- Views ask the `Ui` global for colors and sizes and never for the name of a theme. They say how parts stand and look with the words of `theme::Shapes`, and draw with `components/`.
- A failure is a `Problem`: what did not happen, why, and a fix where there is one.
- The settings know no plugin. Forms come from the JSON schemas in `Info`, suggestions from `Plugin::suggest`.
- A front end asks the host and gets an answer from memory at once. The fresh one follows as a `Change`.

## Measuring

- `NAVGATOR_SPEED=1 cargo test --release -p navgator-app --test ui`: keys and frames, with 5,000 items.
- `NAVGATOR_REAL=1 NAVGATOR_WAKE=1 NAVGATOR_HOME=<copy of the real files> cargo test --release -p navgator-app --test ui`: the first letters after the panel opens, while the sources look again.
- `~/.cache/navgator/slow`: each letter that the user had to wait for.
- `cargo test --release -p navgator-plugins speed -- --ignored --nocapture`: the list of file names, made up and on the real home.
- `NAVGATOR_MONKEY=<seed> cargo test --release -p navgator-app --test ui`: more random keys and clicks than the few that run with the other checks.
