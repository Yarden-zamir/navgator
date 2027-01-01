---
state: implemented
part: launcher
pillars: [5, 6, 7]
---

# Keys on screen

The keys that you press, in the [popup](popup.md): to show others what a key does, and to see what a keyboard really sends. It listens where the keys come in, so it also shows those that macOS or another app takes, such as Cmd+Tab.

## Requirements

1. A key shows with its modifiers, in the order of the menus of macOS. F-keys, arrows, keys for the sound and the extra buttons of a mouse show too.
2. A key has the name that the current layout gives it. With Command, Control or Option it is the one of the Latin layout, because shortcuts are called like that.
3. A modifier that is pressed and let go alone shows once it is let go, and several together as one. With a key, a click or a scroll it is no press of its own.
4. There is a switch for each sort of key, and every key is of one sort: shortcuts, special keys, modifiers alone, sound and media keys, extra mouse buttons, letters, capital letters, digits with punctuation. From the start, letters, digits and punctuation are hidden while they only write. What a key writes decides that, in the current layout and with Shift, and not its place: `!` is punctuation, and so is a comma where others have a letter. With Command, Control or Option each key is a shortcut.
5. The user can name keys that never show and keys that always show by pressing them, and choose apps in which nothing shows. These win over the switches, and never wins over always.
7. With a mistake in the settings nothing shows, and it is said.
8. While macOS keeps the keys for a password, nothing shows, and the popup says so once.
9. It only listens, and it cannot hold up, change or lose a key. What navgator itself presses for the user does not show, also not its paste.
10. A command in the list turns it on and off, also from a shortcut. It says when it is on. This is a setting, so it survives a restart and can be undone.
11. It is off until the user turns it on. While it is off, nothing listens and there is no window.
12. What was pressed goes to the popup and nowhere else. The types that hold it cannot be printed. (untested: the compiler checks it)
13. The settings of the popup are among those of the keys, and what people change most comes first. The sample is a made-up key of each sort without those that would not show, and never one that the user pressed.
14. Modifiers show as signs, or as words when the user wants that.
