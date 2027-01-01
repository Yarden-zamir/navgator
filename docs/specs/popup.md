---
state: implemented
part: engine
pillars: [3, 4, 6]
---

# Popup

A few words over all apps that go away by themselves, such as what a key just did. Any plugin can say them, and there is one popup for all of them.

## Requirements

1. A plugin says that it is ready, what to show, and that it is done. What a plugin says that is off does not show.
2. The last ones stay side by side, four unless the user wants another number. All of them go together, once nothing came for the time that the last one asked for. They fade only when the user wants it.
3. A note is a quiet word about the popup itself. It stands alone.
4. It is at one of nine places, clear of the menu bar, the notch and the Dock, and as far from the edge as the user wants. A distance or a size that is too big for the screen stops at its edge. Without a word of the user it is in the middle of the lower edge, above the Dock and above the small popup that a Dock tool can have there.
5. It has the look of the panel, or a look of its own: `glass-pill` and `neo-brutalist`, as dockctl has them. Each one is easy to read.
6. It takes no key, no click and no focus, and it is there over apps in full screen and on every Space. (untested: it needs a real window)
7. What it says is in no log, no crash note and no file. Only what is on the screen now is in memory.
8. The window is made when a plugin says that it is ready, and goes when none needs it any more. Between two popups it is not on the screen and draws nothing. (untested: it needs a real window)
9. It never waits for the list, and the list does not draw for it.
10. A plugin can ask that it stays out of a shared screen. macOS decides whether a program that records follows that. (untested: it needs a real window)
11. The same one again counts up. The user can also have it without a number, or each one by itself.
12. How it looks and where it is are settings with the same names and limits in every plugin that has a popup. A number out of its limits is named, with the limits.
13. They can be a stack, with the newest next to the edge. What has no room on the screen goes, the oldest first, and the newest always shows.
14. While the user changes these settings, a made-up sample shows each change at once, also for a plugin that is off. It is saved with the change, like every setting of a plugin. A change of what shows brings the whole sample, and a change of the look as many as have a place.
15. Over the open panel it is at the same place, whole and in front. Its window has nothing but the popup: macOS draws no frame and no line around it.
16. It is on the screen with the keyboard. The user can have it on the one with the pointer, the main one or all of them. (untested: it needs several screens)
