---
state: implemented
part: engine
pillars: [2, 4]
---

# Shortcuts

Keys and gestures that work in every app: to open the panel, to search something, to run an action without it, or to be another key.

## Requirements

1. `app.hotkey` shows and hides the panel. `off` turns it off. When macOS refuses a key, the old one stays and navgator says so. (untested: it needs the real keyboard)
2. A shortcut with a text shows the panel with this search, and hides it when it shows that already. One with an empty text is a second hotkey.
3. A shortcut can run any action of any item without the panel, also one that a plugin has to look up first, such as a script. When the action asks something, the panel shows.
4. A shortcut whose item or action is not there says so.
5. A key that other apps need, such as a plain letter, is no shortcut.
6. A modifier that is pressed and let go alone is a key, such as `left-cmd`. With another key, a click, another modifier or for more than 400 ms, it is not.
7. `force-click` and `mouse-3` to `mouse-5` are keys. The app in front gets nothing of what became a shortcut.
8. A deep press begins as a click. That click ends without effect: a link is not followed, a button is not pressed and no text gets selected.
9. `{ press = "cmd+[" }` presses another key in the app in front. (untested: it would type into the app of the user)
10. A shortcut listens to the keyboard only for a modifier alone, and only listens. It is in the way of the mouse only for a gesture that the config has, and never of a key.
11. Swapped keys are the table that macOS has for each keyboard. They work without navgator, for every password, and never slow down a key.
12. What other programs put into the table stays.
13. Navgator checks what the keyboard uses and not what macOS stored. When they differ, it says so. (untested: only `the_real_table_takes_a_swap_and_gives_it_back` does, by hand)
14. A mistake in the swaps is named, and the keys stay as they are.
15. The table is written again after the Mac slept, a keyboard came or another program emptied it. (untested: tried by hand with a real keyboard)
16. A key, a click or a scroll that macOS or another app takes before navgator hears it makes a shortcut of the modifier too: Cmd+Tab and Cmd+Space are no tap of `left-cmd`. What was pressed before the modifier went down does not count.
