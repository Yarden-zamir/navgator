---
state: implemented
part: engine
pillars: [3, 4, 6]
---

# Popup

A few words over all apps that go away by themselves, such as what a key just did. Any plugin can say them, and there is one popup for all of them.

## Requirements

1. A plugin says that it is ready, what to show, and that it is done. What a plugin says that is off does not show.
2. The last four stay side by side. The same one again counts up in place of a second one. All of them go together, once nothing came for the time that the last one asked for.
3. A note is a quiet word about the popup itself. It stands alone.
4. It is near the lower edge of the screen that has the keyboard, above the Dock and above the small popup that a Dock tool can have there.
5. It has the look of the panel, or a look of its own: `glass-pill` and `neo-brutalist`, as dockctl has them, or the id of a theme that is built in. Each one is easy to read.
6. It takes no key, no click and no focus, and it is there over apps in full screen and on every Space. (untested: it needs a real window)
7. What it says is in no log, no crash note and no file. Only what is on the screen now is in memory.
8. The window is made when a plugin says that it is ready, and goes when none needs it any more. Between two popups it is not on the screen and draws nothing. (untested: it needs a real window)
9. It never waits for the list, and the list does not draw for it.
10. A plugin can ask that it stays out of a shared screen. macOS decides whether a program that records follows that. (untested: it needs a real window)
