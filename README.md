# navgator

🐊 Everything you can open, one key away: folders, repos, worktrees, GitHub repos you never cloned, servers, and whatever a plugin brings.

Press Option+Space, type a few letters, press Enter. The list is a tree that you walk with the arrow keys. The right side shows the most useful view of the selected thing, often its running website.

## Install

The app, from a checkout:

```sh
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

Hold Cmd, Option or Control to see the keys that use it. F1 lists all of them. The usual ones: Left folds, Right unfolds, Option+Down goes to the next item of the same level, Tab goes to the preview, Cmd+K shows the actions, Cmd+N makes something new.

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

A program in any language can bring items, previews and actions: see [plugins](docs/plugins.md) and the example [ssh-fleet](plugins/ssh-fleet). Agents can use the [skill](skills/navgator/SKILL.md).

## Shell

With the app running, `navgator pick` shows the panel and prints the path that you choose. To go there with a key:

```sh
source "$(brew --prefix)/share/navgator/navgator.zsh"
bindkey '^T' navigate
```

## Development

See [AGENTS.md](AGENTS.md). MIT license.
