---
state: implemented
part: launcher
pillars: [1, 3]
---

# The launcher

Navgator, the launcher for everything on a Mac: the engine with the plugins, the words and the defaults that make it one. This is what most people use, and what the engine is tried on.

## Requirements

1. It adds plugins, words, defaults and presets, and no window, list, form or key handling of its own. (untested: `launcher/app` is one call of the engine)
2. Without a file, it has sources and rules that make sense. A search in them loses no term.
3. The words that its plugins share, such as `repo` or `is:dirty`, have one place, `launcher/product`. The demo in the browser uses the same. (untested: the crates only build that way)
