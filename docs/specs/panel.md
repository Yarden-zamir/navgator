---
state: implemented
part: engine
pillars: [4, 2]
---

# Panel

One panel over all other windows. It comes with a key, takes the keyboard, and leaves everything as it was.

## Requirements

1. The panel fills the screen that has the pointer, below the menu bar and a camera notch. It has no Dock icon and no menu bar.
2. When it hides, the window that had the keyboard before gets it back. (untested: it needs two real windows)
3. It hides when another window takes the keyboard, unless `app.hide_on_blur` is false or a form, a run or the settings are open. A run goes on.
4. After Esc or an action, the next time starts at the top with an empty search. After the hotkey or a lost keyboard, the search stays.
5. Esc goes back one step: dialog, website, preview, search, panel.
6. Only one app runs for a user. A second start talks to the first.
7. A shell can ask it to pick or create, and gets the path of what the user chose or made, or that they chose nothing.
8. Quit stops all runs and waits for them a moment, so none ends in the middle of a step.
9. `app.input` names a keyboard layout for as long as the panel shows. The one of the user comes back after it, unless they chose another one meanwhile. (untested: it changes the real layout)
10. Nothing that reads the folders of the user, asks macOS or starts a program runs on the main thread. (untested: `actions.md#14` and `plugins.md#12` prove parts of it)
11. When the app ends by a mistake of its own, it writes down where, and nothing that the user had in it. (untested: it would have to crash)
12. A message waits for the panel to show.
13. It comes and goes at once. It hides before anything is cleared up, and waits for no timer.
14. A hotkey that is pressed again in a hurry counts: twice is as before, three times is once.
15. macOS adds no animation of its own when it comes or goes, and the first frame shows nothing of a search that is over. (untested: it needs the real window)
16. An app that is not in a bundle, such as a build in `target/` or a copy of the program, never reaches the installed one or its files. It starts only with a folder of its own (`NAVGATOR_HOME`). Else it ends and says both ways on, without a notification.
