# navgator

🐊 Rust TUI project navigator with Git worktree and preview support. The same navigator also runs as a [native macOS app](#macos-app) and as a local web app (`navgator web`).

Nerd Font is required for gator-family CLIs so built-in icons render correctly; the Homebrew formula's caveats suggest one.

## Install

Homebrew tap: https://github.com/Yarden-zamir/homebrew-tap

```sh
brew install yarden-zamir/tap/navgator
```

## Getting Started

Run the interactive walkthrough:

```sh
navgator onboarding
```

It explains the binary/wrapper split, creates a starter config if none exists (asking which folders to index), captures the shortcut keys you actually press, and offers to append the zsh wrapper `source` line plus those bindings to `~/.zshrc`. An existing config is kept unless you explicitly choose to replace it, in which case the old file is saved as a `.bak`; an existing wrapper setup is never touched. `navgator --onboarding` is an alias.

## Binary vs Shell Wrapper

navgator ships as two pieces, and both matter:

- The `navgator` **binary** is the whole TUI: search, previews, actions, create flows. When you pick a target it prints the selected path to stdout (or writes it to the file named by `GATOR_OUTPUT`). No process can change its parent shell's working directory, so the binary alone can never `cd` your shell.
- The **zsh wrapper** (`navgator.zsh`) closes that gap. Sourcing it defines the shell widgets `navigate`, `navgator-create`, and `navgator-create-new-project`. Each widget runs the binary, reads the selection back through a `GATOR_OUTPUT` temp file, then performs the `cd` inside your actual shell — and closes the shell session when a `run-and-close` action asks for it.

So: bind keyboard shortcuts to the wrapper widgets when you want selection to change your directory. Run the binary directly for everything else — actions, create recipes, `config-schema` — or when you only need the selected path printed. Setup for the wrapper is in [Zsh Widget](#zsh-widget) below, or let `navgator onboarding` do it.

## Run

```sh
navgator
```

Open directly to the action picker for the first result or a specific path:

```sh
navgator actions
navgator actions ~/Github/navgator/main
```

Open directly to create flows from the current directory:

```sh
navgator create
navgator create new-project
navgator create new-branch-worktree ~/Github/navgator/main
```

Print the JSON config schema:

```sh
navgator config-schema
```

Override one or more config entries for a single invocation with valid TOML dotted assignments:

```sh
navgator --config-entry 'keybindings.navigator.enter="actions"'
navgator --config-entry 'sort.default="alpha-asc"' \
  --config-entry 'remote.enabled_by_default=true'
```

Config behavior, discovery order, runtime defaults, written defaults, and schema rules are specified in `docs/config-behavior-spec.md`.

## Sorting

Use `accessed-desc` to prioritize targets that navgator successfully navigated to or ran an action on. Use `recents` to sort by the latest of that access time and the target's filesystem modification time:

```toml
[sort]
default = "recents"

[sort.ignore]
recents = ["~/Downloads"]
```

Ignored paths remain visible but always sort below non-ignored paths in that mode. Ignore lists are mode-specific, so the example does not affect alphabetical or modified-time sorting.

Access history is user state stored under `$XDG_STATE_HOME/navgator/usage.json`, or `~/.local/state/navgator/usage.json` when `XDG_STATE_HOME` is unset or empty. Navgator records only the resolved target, so running an action on a worktree bumps that worktree rather than its parent project.

## Zsh Widget

This is the wrapper half described in [Binary vs Shell Wrapper](#binary-vs-shell-wrapper). `navgator onboarding` can append this setup to `~/.zshrc` for you; the manual paths follow. Choose one setup path.

Homebrew manages both the binary and wrapper:

```zsh
brew install yarden-zamir/tap/navgator
source "$(brew --prefix navgator)/share/navgator/navgator.zsh"
bindkey '^T' navigate
bindkey '^N' navgator-create-new-project
```

Alternatively, [gh-source](https://github.com/Yarden-zamir/gh-source) clones the repository, builds a missing local release binary, and sources the local wrapper:

```zsh
gh_source Yarden-zamir/navgator/scripts/navgator.zsh \
  --skip-build-if-present target/release/navgator \
  --build cargo build --release
bindkey '^T' navigate
bindkey '^N' navgator-create-new-project
```

The wrapper prefers `$NAVGATOR_BIN`, then adjacent local release and debug builds, then `navgator` on `PATH`.
The wrapper writes selections through `GATOR_OUTPUT`; otherwise `navgator` prints the selected path to stdout.
When sourced, the wrapper exports `NAVGATOR_ZSH_SOURCED` so tools like `navgator onboarding` can detect it without reading rc files.

## Actions

Press `Ctrl+Enter` or `Ctrl+Space` to open the action picker. A newly generated config writes stable action IDs and the built-in actions explicitly so they can be edited or bound directly:

```toml
[actions]
picker = ["open-vs-code", "navigate-to"]

[[actions.items]]
id = "navigate-to"
label = "Navigate to"
icon = "󰁔"
type = "navigate"

[[actions.items]]
id = "open-vs-code"
label = "Open VS Code"
type = "command"
command = "open"
args = ["-a", "Visual Studio Code", "{path}"]
```

Runtime defaults still exist when no actions are configured. Listing `actions.items` replaces the built-ins; set `include_defaults = true` only when you want built-ins prepended before listed actions. Optional `picker` lists the action IDs shown in the picker and controls their display order; omit it to show every effective action. Hidden actions remain available as direct keybinding targets. Built-in actions navigate to the target, open GitHub Desktop, open VS Code, run `idea .`, open the repo online, start `claude`, and start `opencode`. Custom command and URL actions can use `{path}` and `{github_url}` placeholders. Optional `icon` text supports Nerd Font glyphs or emoji. Optional `file_condition` hides an action unless the given file or directory exists under the selected target. In the action picker, type to filter actions, `Enter` runs the action and keeps the shell session open, and `run-and-close` asks the zsh wrapper to close the shell session after success.

## Key Bindings

Bindings map a single key chord to a core action or configured action ID within one UI context:

```toml
[keybindings.navigator]
enter = "navigate"
"ctrl+enter" = "actions"
"ctrl+space" = "actions"
"ctrl+n" = "create"
"ctrl+v" = "open-vs-code"

[keybindings.action-picker]
enter = "run"
"ctrl+enter" = "run-and-close"
esc = "cancel"
```

Available contexts are `global`, `navigator`, `preview`, `detail`, `tag-editor`, `action-picker`, `create-picker`, `create-form`, `create-completions`, `progress-overlay`, and `error-overlay`. Use `none` to disable a default chord. Modifiers use `ctrl`, `alt`, `shift`, and `super`; named keys include arrows, `enter`, `space`, `tab`, `esc`, paging keys, and function keys. Existing `[actions].bindings` and `[create].bindings` remain supported but are deprecated.

Custom action IDs are optional unless the action is a binding target. IDs must be unique lowercase ASCII words separated by single dashes and cannot reuse core action names such as `navigate`, `actions`, or `create`.

For an ephemeral Ghostty project launcher, bind Enter to the action picker only for that process:

```sh
open -na Ghostty.app --args \
  --config-default-files=false \
  --font-size=25 \
  --maximize=true \
  --background-opacity=0.9 \
  --background-blur=true \
  --window-save-state=never \
  --macos-titlebar-style=hidden \
  --confirm-close-surface=false \
  -e /opt/homebrew/bin/navgator \
  --config-entry 'ui.theme="dark"' \
  --config-entry 'actions.picker=["open-vs-code","open-github-desktop","open-repo-online","open-intellij"]' \
  --config-entry 'keybindings.navigator.enter="actions"'
```

Navgator's `ui.theme = "auto"` follows the operating-system appearance, not the terminal background. Set `ui.theme` to `dark` or `light` for isolated terminal launchers whose colors may differ from the operating system.
An `actions.picker` config entry changes only picker visibility for that invocation and preserves action definitions loaded from config files.

## Branches

Remote branch selection defaults to the worktree workflow:

```toml
[branches]
on_select = "worktree"
```

Set `on_select = "checkout"` to fetch and checkout the selected remote branch in an existing worktree instead. Checkout mode does not create a working tree; it requires one to already exist for the selected bare repo.

## Create

Press `Ctrl+N` to open the create picker. Create recipes collect typed prompts, run arbitrary shell, then navigate to `success_path` after the shell succeeds:

```toml
[create]

[[create.items]]
label = "New project"
icon = "󰉋"
shell = "mkdir -p \"$NAVGATOR_CREATE_PARENT/$NAVGATOR_CREATE_NAME\""
success_path = "{parent}/{name}"

[[create.items.prompts]]
name = "name"
label = "Project name"
type = "text"
required = true

[[create.items.prompts]]
name = "parent"
label = "Parent folder"
type = "path"
default = "~/Github"
required = true
```

Prompt types are `text` and `path`. Path prompts represent filesystem paths; for new projects, use a parent-folder prompt plus the project name for clearer shell and success paths. `Up`/`Down` move between fields. Press `Right` to focus completions, `Left` to return to fields, `j`/`k` or arrows to move focused completions, and `Tab` to accept. Prompt values expand in `current_dir` and `success_path` as `{prompt_name}`; `{path}` expands to the currently selected navgator target. Shell recipes receive prompt values as environment variables like `NAVGATOR_CREATE_PARENT` and the selected target as `NAVGATOR_SELECTED_PATH`.

Terminal launch selectors match recipe labels directly or by slug, so `New project` can be launched with `navgator create new-project`. When no path is provided, create launches use the current directory as the selected path for `{path}` and `NAVGATOR_SELECTED_PATH`.

## macOS App

`navgator-app` is the navigator as a full-screen macOS panel that comes and goes with a hotkey. It reads the same config, caches, tags and usage history as the terminal UI, and draws with [gpui](https://gpui.rs) on the GPU.

```sh
git clone https://github.com/Yarden-zamir/navgator && cd navgator
scripts/install-app.sh          # build, install to /Applications, start
scripts/install-app.sh --login  # also start at login
```

The build needs Rust and the Xcode command line tools, not the full Xcode.

- `Option+Space` shows and hides the panel from every app, also over full-screen windows. The window that had the keyboard gets it back.
- Enter runs the first action of your picker on the selected checkout. `Ctrl+Enter` or `Cmd+K` lists all actions.
- Right moves to the worktree tabs, then to GitHub and Git. Typing there filters the worktrees.
- `Cmd+Up`, `Cmd+Down`, Page Up and Page Down move through a long list. `Cmd+R` reads the projects again.
- "Navigate to" opens a terminal window in the folder.
- `Cmd+,` opens the settings: a form from the config schema, or the TOML text.
- `Cmd+T` switches the theme: Quiet, Neo-brutalism or Console, each light and dark. The page previews it before you choose.
- F1 lists every key. The bindings come from `[keybindings]`.

```toml
[app]
hotkey = "alt+space"  # "none" turns it off
theme = "quiet"       # or "neo-brutalism", "console"; ui.theme sets light or dark
font_size = 18        # default: web.font_size, then the Ghostty font-size, then 14
hide_on_blur = true
terminal = ["open", "-na", "Ghostty", "--args", "-e", "{script}"]
```

Set `terminal = true` on an action that needs a terminal, such as an interactive CLI. The app then runs it in a new terminal window.

Other launchers and scripts can drive the running app: `navgator-app toggle`, `navgator-app actions [PATH]`, `navgator-app create [RECIPE] [PATH]`, `navgator-app settings`. The binary is in `/Applications/Navgator.app/Contents/MacOS`.

The full behavior is in [docs/app-spec.md](docs/app-spec.md). `cargo test -p navgator-app` drives the real panel offscreen against a demo workspace; set `NAVGATOR_SHOTS=<folder>` to keep screenshots.

## Web App

`navgator web` opens the navigator as a page on `http://127.0.0.1:4747`. It reads the same config, caches, tags and usage history as the terminal UI.

```sh
navgator web
```

- If the local server does not run yet, the command starts it in the foreground and opens the page. Ctrl+C stops the server.
- If the server runs already, the command only opens the page and exits. Thus it is safe to bind to a shortcut or a launcher.
- If another program uses the port, the command fails; pick another port.
- When the `navgator` binary changes, for example after `brew upgrade`, the server stops. Start it again to run the new version.

Options: `--port PORT`, `--no-open` (start or find the server, do not open a browser), and `--config-entry TOML` (repeatable, as for the terminal UI).

Differences from the terminal UI:

- A browser has no shell to `cd` into. Thus `navigate` bindings (plain Enter by default) open the action picker, and actions of type `navigate` do not show.
- Actions run without a terminal: stdin is closed and the output is captured. Interactive tools such as `claude` need an action that opens a terminal, for example `herdr-open-path {path} claude`.
- `run-and-close` runs the action like `run`.
- After a create recipe, the action picker opens for the new path.
- Inside a frame, such as the T3 Code app overlay, running an action asks the host to close the frame. Creating a worktree does not.
- The current working directory is not pinned to the top.

The "Settings" button (or `#settings` in the URL) opens a form for the user config file. The form comes from the config schema and has path completion, action id completion and key recording. A save keeps your comments, and the server loads the new config at once. The TOML view edits the file text. A click on a tag filters the results by that tag. Panels resize by drag, a right-click on a row opens its actions, and F1 lists every key binding.

The full behavior is in [docs/web-app-spec.md](docs/web-app-spec.md).

The page uses the CSS variables of T3 Code themes. When `~/.t3/userdata/settings.json` names a theme file in `~/.t3/userdata/themes/`, the page takes its colors, fonts, border width, radius and shadow. Set the page font in the `[web]` section of the config, or on the settings page:

```toml
[web]
font_family = "JetBrains Mono Nerd Font"  # default: the T3 theme font, else the system font
font_size = 18                            # CSS pixels, 6 to 72; default: the Ghostty font-size, else 14
```

The Ghostty font size comes from `~/.config/ghostty/config` or `~/Library/Application Support/com.mitchellh.ghostty/config`.

Security: the server listens on `127.0.0.1` only. It rejects requests whose `Host` is not this server (DNS rebinding) and non-GET requests from another origin. It sends no CORS headers.

### Develop the web UI

```sh
cd web/ui
npm install
npm run dev          # hot reload on :5173, proxies the API to a running `navgator web`
npm run typecheck
```

In T3 Code, the project action "Web preview" (from `t3.json`) runs `scripts/web-dev.sh` and opens the preview panel on the page. The script builds the current checkout, stops a `navgator web` that already holds port 4747, and starts the new build. The panel opens when the action starts, so reload it after the build.

`cargo build` runs `npm run build` in `web/ui` when `web/ui/node_modules` exists and embeds `web/ui/dist` in the binary. Without `node_modules`, the binary serves a "UI not built" page.

The TypeScript API types in `web/ui/src/api/` come from the Rust structs. After an API change, run `cargo test` and commit the regenerated files.

## Build

```sh
cargo build --release
```

A release build embeds the web UI only when `web/ui/node_modules` exists. Run `npm ci` in `web/ui` first. The Homebrew formula does this before `cargo install`.

## Check

```sh
cargo fmt -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
```

## License

MIT
