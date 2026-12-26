---
name: navgator
description: Find, tag or open navgator items and edit sources, rules, actions or external plugins.
---

Inspect `navgator source list` before adding a duplicate. Config values use TOML syntax with a fallback to plain text. List positions for removal start at 1.

```sh
navgator source add folders path="$HOME/code" name=code
navgator list 'in:code kind:repo acorn' --json
```

Use the exact returned `id` as `$id`. A failed list can contain stale results. Check stderr before acting.

```sh
navgator tag "$id" +focus
navgator show "$id"
navgator open "$id"
```

Open needs the running app. For other actions, inspect `navgator actions "$id"` then use `navgator run "$id" PLUGIN:ACTION key=value`. Use `-` for a standalone creator. Pass `--yes` only with authorization for the displayed confirmation.

```sh
navgator rule add '#focus' boost=20
navgator action add status label='Git status' when='kind:repo' 'run=["git","-C","{path}","status","--short"]'
navgator config check
navgator actions "$id"
```

For a new source plugin, run `dir=$(navgator plugin new acorn)`. Edit the generated `main.rb` in that directory. Keep the info reply. On scan, read options from `request["scan"]["options"]`, emit JSON lines with stable item IDs, and emit `"complete"` only after a full listing. Programs run with user permissions. Review code before checking or installing it.

```sh
navgator plugin check "$dir"
navgator source add acorn
navgator list in:acorn --json
```
