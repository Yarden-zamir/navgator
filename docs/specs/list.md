---
state: implemented
part: engine
pillars: [1, 2, 4]
---

# List

The left side: a tree that the user walks with the arrow keys, and that never jumps under their hands.

## Requirements

1. The list is a tree of any depth. Right unfolds. On what is open or has nothing inside, it goes into the preview. Left folds, else goes to the parent.
2. Option with Up or Down goes to the next item of the same level. No key wraps around the ends.
3. A folded repo names the worktree that made it recent, with its time. Enter, the actions and Copy path are for that worktree. One that is hidden never stands for its repo.
4. A parent that fits a search shows what fits below it, and offers the rest. Folds during a search belong to that search.
5. A repo does not bury the list below its worktrees: a few show, and "more" shows the others.
6. News never move the selection to another item while the panel shows.
7. An item that a scan has yet to bring gets the selection when it comes. Until then Enter opens nothing in its place.
8. What is below something hidden is hidden with it. A hidden item says why, and can stay.
9. Alt+Right steps inside of an item: the list then holds only what belongs to it, with a way back. So nothing is ever deeper than a few levels.
10. A shelf holds things of one sort, such as the apps. Shelves stay folded at the top in the order of their sources, with the newest thing first. A search looks through one as if it was not there.
11. Groups, such as owner folders, can be the first level or not show at all. Enter on a group folds or unfolds it.
12. Shift with an arrow or a click selects a range, Cmd with a click one more or one less. Commands and actions are then for all of them. A search, an arrow or Esc selects one again.
13. A single click selects, two open. Buttons of a row show over its time while the pointer is on it, and take no room.
14. "Add a source" is the last row, only without a search. In a list without any source, Enter adds the first one.
