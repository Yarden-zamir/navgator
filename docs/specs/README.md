# Specs

A spec says what navgator does in one area: short, complete and testable. The [pillars](../pillars.md) say why.

- **It describes behavior, not code and not history.** It names a file or a function only where that explains the behavior.
- **It has less than 100 lines.** What is longer is two specs.
- **It holds each edge that a new implementation would get wrong.**

## Form

```md
---
state: implemented
part: engine
pillars: [1, 4]
---

# Name

One paragraph: what this is and for whom.

## Requirements

1. One statement that a test can prove.
2. One that no test proves yet. (untested: why)
```

`state` is `implemented`, or `draft` for what is wanted and not there yet. `part` is `engine` or `launcher`: whose code keeps the promise. A spec of the engine is true for every product that is built with it. `pillars` are the numbers of those that ask for it.

## How a spec is bound to the code

- The code that owns the behavior has the line `// spec: docs/specs/list.md`. One for each owner, not one for each call.
- A test that proves a requirement has the line `// spec: docs/specs/list.md#7`, or `#7,8` for two. A check of the app has it above its row in `launcher/app/tests/steps/mod.rs`.
- The links go only from the code to the spec. They are the index: `rg 'docs/specs/list.md'` finds the owner and its tests.
- `engine/core/tests/specs.rs` fails when an anchor points to nothing, when an implemented spec has no code in its part or no test, when a draft has an anchor, when a requirement has no test and does not say so, or when it says so and has one.

## Rules

- Change what anchored code does, and the spec changes in the same commit. If the spec is right, it is the code that has a bug.
- Never give a number of a requirement to another one. One that goes away leaves a gap. A new one takes the next free number at the end.
- `(untested: why)` is honest, and not a way out. A new requirement comes with its test.

## Index

The [engine](engine.md) is a list with previews that anything can be built with. The [launcher](launcher.md) is navgator.

### Engine

| Spec | What it is about |
| --- | --- |
| [engine](engine.md) | what it is without a product |
| [items](items.md) | what an item is, how things of many sources become one tree |
| [search](search.md) | the language of the search box, the rules and the views, and what comes first |
| [list](list.md) | rows, folds, the selection |
| [actions](actions.md) | what can be done, how it runs, how it ends |
| [forms](forms.md) | values for an action, and making something new |
| [previews](previews.md) | the right side: tabs, rows, live websites |
| [plugins](plugins.md) | the contract of everything that brings, shows or changes items |
| [freshness](freshness.md) | what shows at once, what is looked at again, and when navgator rests |
| [panel](panel.md) | the window, its focus and its process |
| [keys](keys.md) | keys inside the panel, and how they show |
| [shortcuts](shortcuts.md) | keys and gestures in every app, and swapped keys |
| [popup](popup.md) | a few words over all apps that go away by themselves |
| [settings](settings.md) | the config, its page, undo and presets |
| [user-data](user-data.md) | tags, notes, names and what else the user said |
| [strangers](strangers.md) | what comes from others: websites, texts, pictures, addresses |
| [look](look.md) | pictures, signs, themes and density |

### Launcher

| Spec | What it is about |
| --- | --- |
| [launcher](launcher.md) | what makes it navgator |
| [checkouts](checkouts.md) | clones and worktrees, and what must never be lost with them |
| [clipboard](clipboard.md) | what the user copied |
| [screenshots](screenshots.md) | the last pictures and films of the screen |
| [text in pictures](picture-text.md) | how the words in a picture find it, and who can read them |
| [files](files.md) | every file by its name, with and without Spotlight |
| [other-apps](other-apps.md) | windows, menus, the pointer and pasting |
| [keys-on-screen](keys-on-screen.md) | the keys that you press, for others to see and to test a keyboard |
| [command-line](command-line.md) | `navgator` for the shell, scripts and agents |

### Drafts

Wanted, and not there yet: [live-plugins](live-plugins.md), [one-table](one-table.md), [telling](telling.md), [selection](selection.md).
