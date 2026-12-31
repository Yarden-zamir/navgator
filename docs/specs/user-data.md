---
state: implemented
part: engine
pillars: [6]
---

# What the user said

Tags, notes, names, hidden items, the time of the last use: small things that nobody can bring back.

## Requirements

1. What the user said about an item is never treated as cache. Clearing the cache keeps it.
2. It outlives the item. A note is there again when a repo is cloned a second time, and stays when its source fails.
3. When a clone takes the place of a page, or the other way around, both keep what was said.
4. Two programs that change it at the same time both count.
5. A file that nobody can read stays as it is, and the user hears of it.
6. Only the user can read the files of navgator that hold their data.
7. A file is written beside the old one and then takes its place. Half a file never counts.
8. A tag of the user joins the tags of the source, and each of several items keeps its own.
