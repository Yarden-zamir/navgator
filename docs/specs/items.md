---
state: implemented
part: engine
pillars: [1, 3, 5]
---

# Items

An item is one thing that the user can find: a repo, an app, a pull request, a copied text. The engine knows nothing about what it means. Plugins bring items without knowing each other, and the engine makes one tree of them.

## Requirements

1. An item has an id that stays the same over scans and restarts, a kind, a name, and whatever else the plugin says: flags, facts, times, a picture, a page, a website.
2. Items with one id, or that share a name in `same_as`, are one item. The nearest one (`tier`) keeps its id, and the others fill its gaps. So a clone wins over its page on GitHub.
3. An item has at most one parent. A parent that is not there makes it a root, and a circle of parents ends. The tree has at most 32 levels, and what is deeper hangs on the last one that can have something below it.
4. An item says by name what it hangs on (`on`), the best first, and what it is about (`links`). The engine finds these. A `path:` also means the nearest item above that place. Linked items show each other.
5. A part (`part`) is one side of a piece of work, such as the pull request of a worktree. It stands on the line of what it hangs on, as long as it is the only one of its kind there. Of two, each has a line of its own below.
6. A record (`aside`) is no place to go to. It does not show in the list without a search. It shows in a search, in a preview and inside of what it hangs on.
7. A part whose owner is not here behaves like a record, so work in repos that were never cloned does not flood the list.
8. A `state` says how it goes with an item, with a tone and a word or two. The engine does not know what it is about.
9. A worktree has the title of its pull request, unless the user gave it a name.
10. The branch of a worktree shows only when the name of its folder does not tell it.
11. What a rule says about an item gives way to what the user said about the item itself.
12. The words inside of an item (`inside`), such as those in a picture, are only in memory: no cache, no output and no message has them. A plugin brings them again with each look.
