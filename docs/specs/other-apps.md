---
state: implemented
part: launcher
pillars: [2, 6, 7]
---

# Other apps

The windows and menus of other apps, the pointer, and pasting. All of it needs the Accessibility permission of macOS.

## Requirements

1. Navgator asks for the permission when the user first does something that needs it, and never in the middle of a click. Without it, a paste stays a copy and says so. (untested: it needs the settings of macOS)
2. An app that hangs or does not answer holds up nothing and breaks nothing.
3. A window command is for the window that had the keyboard before the panel, on the screen that has most of it.
4. The same half again makes it a third, then two thirds. `windows:back` puts it where it was before the first move. A window never leaves its screen.
5. The next screen keeps the shares of the window. A window that is on no screen comes to the nearest one.
6. Every open window of every app is an item, and Enter goes to it, also when it is minimized. (untested: it needs real windows)
7. The menus of the app in front are read when the user first searches in them, without opening any, and forgotten when the panel opens again.
8. A window or a menu entry that is gone by now says so.
9. Back and forward choose the entry of the app. Without one, they are the side buttons of a mouse. (untested: it needs a real app)
10. A paste goes to the app that had the keyboard, as soon as the panel is gone. (untested: it needs a real app)
11. The popup that shows where a Dock key went looks and stays as the user wants, or does not show. `dockctl` gets only what the user said.
12. A mistake in the settings of the popup is said, and the key still goes to its app.
13. A place of the Dock is what the user sees there when they press the key: Finder is 1, then the apps that stay, then the others that run. Lines, folders and the Trash do not count. The Dock itself says it, in at most half a second.
14. The places 1 to 10 always exist, so a shortcut can have them. One that is empty says so.
