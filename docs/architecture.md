# Architecture

How the code is cut, and the rules that keep it so. What navgator does is in the [specs](specs/README.md), and why is in the [pillars](pillars.md).

## The kernel knows five things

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
| `core/` | the kernel, the contract of a plugin, the host, the config, commands and themes | nothing outside. Files, processes, threads and clocks come in through `world::World` |
| `local/` | the plugins of this Mac, one module each, and what they share | `core` |
| `app/` | the panel, and the same app in a page | `core::host::Host`. `platform/macos` also uses the helpers of `local`, and no plugin |
| `cli/` | `navgator` | `core`, `local` |
| `demo/` | made-up projects for the tests and the page | `core`, `app` |

`core/tests/specs.rs` fails when the kernel names a product, when the app names a plugin, or when a plugin uses another one. What plugins share is a module of its own in `local/`: `access` for other apps, `run` for programs, `git` for reading repos, `spotlight`, `strike` for keys and clicks, `address`, `icons`.

## Rules for the code

- One question, one place. Every form is `shell::form::Fields`. In the app, every change of the config goes through `shell::config::Edits`. A program that a plugin starts goes through `run`, which ends it in time; only `mdfind` and the `curl` for icons have their own way to end. Every question to another app goes through `access`. Everything that removes or changes a checkout asks `git::only_here` first.
- `Plugin::actions` says what is known, and `Plugin::look` finds out the rest on a worker. Nothing on the main thread waits for the disk, macOS or a program.
- Views ask the `Ui` global for colors and sizes and never for the name of a theme. They draw with `components/`.
- A failure is a `Problem`: what did not happen, why, and a fix where there is one.
- The settings know no plugin. Forms come from the JSON schemas in `Info`, suggestions from `Plugin::suggest`.
- A front end asks the host and gets an answer from memory at once. The fresh one follows as a `Change`.

## Measuring

- `NAVGATOR_SPEED=1 cargo test --release -p navgator-app --test ui`: keys and frames, with 5,000 items.
- `cargo test --release -p navgator-local speed -- --ignored --nocapture`: the list of file names, made up and on the real home.
- `NAVGATOR_MONKEY=<seed> cargo test --release -p navgator-app --test ui`: thousands of random keys and clicks.
