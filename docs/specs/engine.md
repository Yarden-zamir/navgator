---
state: implemented
part: engine
pillars: [3]
---

# The engine

A list with previews, one key away: find something as you type, see it beside the list, do the next thing with it, also from every other app. It is complete without navgator, which is one product that is built with it.

## Requirements

1. The engine needs nothing of what is built with it, also not for its tests. The launcher needs the engine.
2. Its code says no word of a product, of a plugin or of what they are about. The few places where it has to are listed with their reason.
3. A product is its name, its defaults and its plugins, and no change of the engine. The list, the previews, the actions, the forms and the settings then work for whatever it brings.
4. Without a plugin and without a config it opens, can be searched and configured, and says where to go on.
5. Two products on one Mac share nothing: each has its own config, data, cache, sign-ins on websites, start at login and running app. (untested: it needs two installed apps. Each place is made from `Product::id` or `Product::bundle`)
6. What the engine treats in a way of its own, a plugin says about its kinds: which ones are copies of their parent, which are here and elsewhere, which name the line that they are part of. The engine never asks what a kind is called. (untested: `alone.rs` and the tests of the list have kinds of their own, but no test looks for a name in a string)
