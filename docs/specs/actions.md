---
state: implemented
part: engine
pillars: [2, 6, 7]
---

# Actions

What can be done with an item. Plugins offer actions, the user can add, hide and move them, and the engine puts them together.

## Requirements

1. Enter runs the first action of the selected item. Cmd+K shows all of them. The order comes from the plugins, and what the user changed about it wins.
2. An action that needs a folder is also offered for what can get one, such as a pull request without a worktree. It says so before, makes the folder first and then goes on, in the app and on the command line.
3. An action that cannot be undone asks first. The yes counts for that item and that question only. When the action changed meanwhile, it asks again. One with a form asks after the form, and a no goes back to it.
4. A dialog, a run and its message belong to the item that they started from, whatever is selected by now.
5. An action whose values are all known runs at once. One that lacks a value opens a form.
6. One action can hand over to another one, also of another plugin, with the values that it knows. The user sees the form of the next one.
7. A run shows itself after 180 ms. The user can stop it or let it go on. A stop that came too late says so, and what was done.
8. After an action the panel hides, unless the action says that it stays or selects something.
9. Once the user went on, the end of a run is only a message: it opens nothing, selects nothing and hides nothing. What has something to ask waits behind the message.
10. For several items, only actions that each of them has and that ask for no values are offered. One question comes before something that cannot be undone or opens more than 6. Four run at a time, and one message tells the end and what failed for which.
11. An action that a plugin finds later takes its place at once. When the user had time to read the others, it goes to the end, so that no key and no row changes its meaning.
12. A failure says what did not happen and why, and offers what fixes it.
13. A program that an action opened is no part of its run: it goes on without navgator, and nothing waits for it.
14. An app opens without waiting: the panel goes at once, however long the app takes. (untested: it starts a real app)
15. An action can change a setting of its own plugin. It is a change of the config like any other: it is written there, and can be undone.
