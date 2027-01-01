---
state: implemented
part: engine
pillars: [2]
---

# Keys

Everything can be done from the keyboard, and nobody has to learn the keys before.

## Requirements

1. Every control is bound to a command or an action and shows its key from one table. A change in `[keys]` changes the control, the menus, the footer and the hints at once. An action has its id there, or `plugin:id`, which it needs where its id is that of a command.
2. No two commands have one key in one place.
3. Holding Cmd, Control or Option shows the keys that use it, at once, in place and in the footer. Release hides them. The modifier of the hotkey counts after its release.
4. A hint shows only a key that works where it stands.
5. One key does what fits the place. Cmd+C copies the selected text, else the row of the preview, else the path.
6. A letter in a preview goes on with the search.
7. A key that belongs to something else moves only after the user saw both sides, under each name that the keystroke has.
8. The recorder leaves the keys alone that texts and menus need.
9. The right button shows what can be done with what is under it. The menu holds nothing that has no other way.
10. The pane with the keyboard is easy to tell: an accent frame, another header and a selection at full strength. (untested: the gallery shows it to a person)
11. The numbers of the tabs count while Option is down, through both rows.
12. The keys page starts with what is the user's own, and the rest is folded. A command that lost a built-in key says who has it. To find a key by its name or by pressing it, to change it and to go back to the built-in ones needs no mouse.
13. One key takes the selected thing away, in the way that its plugin has for it, and that action shows the key. It asks first where the action does, and says so when nothing takes the thing away.
14. A key means the same on every screen. Up and Down go to the thing before or after, Left and Right to another value, Enter does the main thing, and Space switches or presses what has the keyboard. Space types only where a text has begun. Tab goes to the next stop and Shift+Tab back. Ctrl+Tab and Ctrl+Shift+Tab go to another tab, section or kind. Home, End and the page keys work wherever something scrolls; in a text that has begun, Home and End stay in it. Esc goes one step back.
15. A button that shows its key needs no stop. Every other one is a stop of Tab, also those of a row, a menu or a failure, and shows that it has the keyboard.
