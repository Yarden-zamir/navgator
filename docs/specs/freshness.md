---
state: implemented
part: engine
pillars: [4, 7]
---

# Freshness

The user sees what navgator knew last at once, and trusts that it is or soon will be true. Behind that, it works as little as it can.

## Requirements

1. The list is there from the last time when the app starts. No source is asked before it shows. What is [private](user-data.md) is the exception: its plugin brings it a moment later.
2. A look that fails, is stopped or sees only a part never empties a list. What it could not see stays, and the footer says what is wrong.
3. A look that was stopped changes nothing any more, whatever it still brings.
4. Showing the panel starts no scan.
5. While the panel is hidden, nothing is searched or loaded for it, and changes on the disk wait up to two minutes. What waited is looked at when the panel shows.
6. Only changes that can change an item count: the files of git, and folders that come and go. An edit marks its checkout.
7. A start where nothing changed runs no git.
8. Whether a checkout has changes is looked up behind the list: recent ones first, old ones one by one. Asking for `is:dirty` looks at them now.
9. An answer from GitHub that did not change is not sent again. A list asks only for its news, and for all of it once a day.
10. After the limit of GitHub nothing is asked until it ends. What has a second way takes it.
11. A failed page of a list keeps the others, and the next look goes on there.
12. A source that a config change does not touch is not asked again.
13. A look that finds what was there already changes nothing: no new list is built for it. The user opened the panel and types.
14. No letter waits for a list that is being built. What a search needs of the items is ready before the list shows. (untested: `NAVGATOR_WAKE=1` measures it on real lists. The app writes each letter that waited over 33 ms into `slow` in its cache, without the letter)
15. What counts from now is right each time the panel shows, also when no item changed: ages, and the order of the list. A rule that asks for a time is applied again after a look, when the list is older than ten minutes.
16. What nobody tells of, such as a new screenshot or the apps in the Dock, is looked at when the panel shows, and only what is different makes a new list. While the panel is hidden, nobody looks.
