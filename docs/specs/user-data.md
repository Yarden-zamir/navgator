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
6. Only the user can read the files of navgator that hold their data. Each folder and file in the cache and beside the notes is closed by itself, also when someone opens the one above.
7. A file is written beside the old one and then takes its place. Half a file never counts.
8. A tag of the user joins the tags of the source, and each of several items keeps its own.
9. What a private plugin (`Info::private`) brings is only in its own store. The cache has no list of it and no preview, also not one that another plugin made of it.
10. When a private item is gone, nothing says when it was used: at once when its source stops to bring it. What was used before a start or before other settings, and is not there since, can be of the settings before. It goes when those of now stood for a day. A tag or a note of the user stays, as for every item. One of a search is copied into `kept.json` only for what the user said about it, and goes from there at the next start when they took that back. While nobody can read what they said, it stays.
11. A script for a terminal removes itself when it starts. One that no terminal opened goes after ten minutes, or at the next start, and never sooner: macOS can ask the user first.
