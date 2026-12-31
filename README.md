# navgator

🐊 One key to find anything that you work with on your Mac, see how it goes and do the next thing: repos and worktrees, pull requests, apps, files, what you copied, open windows, and whatever a plugin brings.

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

## What it is for

At the first start, navgator asks what you want it for: projects, a launcher in place of Spotlight, clipboard and notes, or all of it. Each choice turns plugins on and off. Change it any time with `>preset`; nothing of yours gets lost. A file `presets/mine.toml` beside the config adds one of your own.

| Type | Finds |
| --- | --- |
| `slack` `is:running` | apps, and those that run |
| `invoice ext:pdf` | files, also with Spotlight off: navgator then keeps a small list of all names |
| `what:link` `from:slack` | what you copied |
| `kind:pull checks:fail` | your pull requests, each with its worktree |
| `kind:agent` `is:active` | threads of coding agents, from [Atuin](https://atuin.sh) |
| `kind:window` `left half` | open windows, and places for the front one |
| `in:screenshots` | the last screenshots and recordings, the newest first |
| `in:pointer` | context menu, back, forward, Mission Control, music |
| `in:menus export` | everything in the menus of the app in front |
| `12 ft to cm` `lock` `rocket` | sums, commands of macOS, emoji |

Option+Right steps inside of anything: a worktree with its pull request, its agents and its commands. Option+Left goes back.

```toml
off = ["web"]                       # this plugin does nothing

[shortcuts]                         # these work in every app
"ctrl+alt+v" = "in:clipboard"
"ctrl+alt+s" = "in:screenshots"
"ctrl+alt+l" = { run = "system:run", on = "system:lock" }
"ctrl+alt+left" = { run = "windows:run", on = "windows:left-half" }
force-click = { run = "pointer:run", on = "pointer:menu" }  # in place of Look Up
mouse-4 = { press = "cmd+[" }       # another key for the app in front

[app]
hotkey = "left-cmd"                 # one modifier, pressed and let go alone
input = "com.apple.keylayout.ABC"   # the keyboard layout while it is open

[plugins.keyboard]                  # macOS does it, so it works everywhere
all = ["caps-lock > escape"]
built_in = ["left-ctrl > left-cmd", "left-cmd > left-ctrl"]

[[views]]                           # view:needs-me
name = "Needs me"
show = ["kind:pull checks:fail", "kind:pull review:changes"]

[plugins.keys]                      # show the keys that you press, over all apps
on = true                           # or "Keys on screen" in the list
theme = "neo-brutalist"             # or glass-pill; without it, like the panel
place = "bottom"                    # or top-left, top, right, center and so on
size = 100                          # in percent, 50 to 400
offset = 84                         # from the edge, in points
most = 4                            # so many at once; stack = true puts them below each other
duration = 1500                     # in milliseconds
rules = ["show", "hide is:letter is:alone", "hide is:digit|punctuation is:plain", "off hide is:letter is:plain"]

[plugins.clipboard]                 # 0 is no limit
most = 0
days = 0
pictures = 0
text = true                         # find copied pictures by the text in them, off at first

[plugins.screenshots]
text = false                        # find screenshots by the text in them, on at first

[plugins.dock]                      # the popup of dockctl, for the keys of the Dock
theme = "neo-brutalist"             # or glass-pill, slot-strip, or css = "~/dock.css"
duration = 550                      # milliseconds. popup = false for none

[[plugins.commands.list]]
name = "Search the docs"
open = "https://docs.example.com/?q={query}"
key = "d"                           # d moon phase
```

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

`engine/` is a list with previews, one key away, that anything can be built with. `launcher/` is navgator, which is built with it. `cargo run -p navgator-panel --example bare` starts the engine alone. [AGENTS.md](AGENTS.md) has the layout and the checks, [the pillars](docs/pillars.md) why navgator is as it is, and [the specs](docs/specs/README.md) what it does. MIT license.
