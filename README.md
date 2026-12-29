# navgator

🐊 Everything you can open, one key away: folders, repos, worktrees, GitHub repos you never cloned, servers, and whatever a plugin brings. For macOS.

![The app with a list of repos and the live website of one of them](site/shots/neo-brutalism-light.webp)

Press Option+Space, type a few letters, press Enter. The list is a tree that you walk with the arrow keys. The right side shows the most useful view of the selected thing, often its running website.

The [website](https://navgator.yarden-zamir.com) runs the real app in the browser, on made-up projects.

## Install

The app. Your Mac builds and signs it, which needs Rust:

```sh
git clone https://github.com/Yarden-zamir/navgator
cd navgator
scripts/install-app.sh --login
```

The command line:

```sh
brew install yarden-zamir/tap/navgator
```

## Search

| Type | Finds |
| --- | --- |
| `tide` | names, owners, tags and descriptions like it |
| `@acorn` | what is below a folder or an owner |
| `#work` | a tag |
| `is:dirty` `kind:worktree` `lang:rust` | a state, a kind, any fact |
| `changed:<7d` `stars:>100` | comparisons |
| `!is:fork` | the opposite of any of these |
| `>theme` | commands and settings |

## Keys

Hold Cmd, Option or Control to see the keys that use it. F1 lists all of them. The usual ones: Right unfolds, then goes into the preview and on through its tabs, Left comes back and folds, Cmd+C copies the path or the row of the preview, Option+Down goes to the next item of the same level, Shift+F10 or the right button shows a menu, Shift with an arrow selects several, Option+1 to 9 goes to a preview, Cmd+D keeps one in sight, Cmd+K shows the actions, Cmd+N makes something new.

## Config

`~/.config/navgator/config.toml`. Everything has a default.

```toml
[look]
theme = "tokyo-night"
density = "compact"

[[sources]]
plugin = "folders"
path = "~/code"

[[sources]]
plugin = "github"
show = ["mine", "organizations"]

# A rule is a search with an effect.
[[rules]]
when = "in:github is:archived"
hide = true

[[actions]]
id = "tests"
label = "Run the tests"
when = "lang:rust"
run = ["cargo", "test"]
terminal = true

[keys]
"cmd+j" = "tests"
```

## Apps, clipboard and files

Add these to open apps, find what you copied and find every file with the same search:

```toml
[app.jumps]
"ctrl+alt+v" = "in:clipboard"
"ctrl+alt+f" = "in:finder"

[[sources]]
plugin = "launcher"

[[sources]]
plugin = "clipboard"

[[sources]]
plugin = "finder"

[plugins.finder]
enter = "paste"
```

| Type | Finds |
| --- | --- |
| `slack` | the app, and what else has the name |
| `is:running` | the apps that run, with their memory |
| `what:link` | copied links; also `color`, `json`, `code`, `path`, `picture`, `files` |
| `from:slack` | what was copied in Slack |
| `invoice ext:pdf` | files by name and kind |
| `"paid in full"` | also what is in the files |

## Plugins

A plugin is a folder with a manifest and a program in any language. The program reads one line of JSON and writes some back. This one adds an action that copies a `cd` command:

```toml
# plugin.toml
id = "copy-cd"
name = "Copy cd"
protocol = 1
run = ["ruby", "main.rb"]

[[actions]]
id = "copy-cd"
label = "Copy cd command"
when = "is:local kind:repo|worktree"
```

```ruby
# main.rb
require "json"
require "shellwords"
path = JSON.parse(STDIN.readline)["item"]["path"]
puts JSON.generate(finished: { then: { copy: "cd -- " + Shellwords.escape(path) } })
```

Read [how plugins work](docs/plugins.md), or look at the example [ssh-fleet](plugins/ssh-fleet).

## Command line

```sh
navgator list 'is:local lang:rust' --json   # the same search as in the app
navgator actions ID                         # what can be done with an item
navgator run ID git:fetch
navgator tag ID +focus
navgator source add folders path="$HOME/code"
navgator rule add 'is:archived' hide=true
```

`navgator --help` has the rest. Agents can use the [skill](skills/navgator/SKILL.md).

## Shell

With the app running, `navgator pick` shows the panel and prints the path that you choose. `navgator create` opens the dialog for something new and prints the path of what you made. To go there with a key:

```sh
source "$(brew --prefix)/share/navgator/navgator.zsh"
bindkey '^T' navigate
bindkey '^N' navgator-create
```

## Development

```sh
cargo test --workspace
cargo build --release
scripts/build-site.sh   # the website with the demo
```

[AGENTS.md](AGENTS.md) has the layout and the checks, [design](docs/design.md) the ideas behind it. MIT license.
