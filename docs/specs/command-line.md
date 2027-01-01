---
state: implemented
part: launcher
pillars: [2, 3, 6]
---

# Command line

`navgator` gives the shell, scripts and agents what the app gives a person, with the same words.

## Requirements

1. `list` takes the same search as the app, with views. It gives only what fits, and not what is around it.
2. An id or a path in a line of text is exact. Where it cannot be, the command says so and names `--json`.
3. Every action of the app can be run. What the user would be asked is an error with the command that answers it, and `--yes` counts only for the question of the action that was started.
4. A value that looks like an option stays a value, and after `--` nothing is an option.
5. Config edits keep comments, and two at once both count. A new entry has its keys in the order in which they were given.
6. When the app runs, the command asks it. When it ends in the middle, the command says so.
7. A command that fails ends with 1 and says why on the error output. When a source failed, it still gives what is known.
8. A reader that leaves early is no failure.
9. The shell goes to exactly what was picked, whatever is in its name.
10. The skill in `skills/navgator` is enough for an agent to find, tag, open and configure. (untested: a person tries it with an agent)
11. What others wrote, such as a name or a message, cannot control the terminal. Its control characters are spaces for a person and escapes in JSON.
