# App Spec

`navgator-app` is the navigator as a native macOS app. It lives in `app/` and calls the shared library directly.

## Panel

1. The app shows one panel. It has no Dock icon and no menu bar.
2. The panel floats over other windows, on every Space and over full-screen apps.
3. The panel does not activate the app. When it hides, the window that had the keyboard before gets it back.
4. The panel fills the screen that has the pointer, below the menu bar and a camera notch.
5. On a page of at least 105 rem width, the details sit beside the files. On a smaller page, they sit below.
6. The `app.hotkey` key shows and hides the panel from every app. The default is `alt+space`. `none` turns it off. A key without ctrl, alt or super is refused, except the function keys. When macOS refuses a key, the old one keeps working and the app says so.
7. When another window takes the keyboard, the panel hides, unless `app.hide_on_blur` is false or a task, a create form or the settings are open.
8. After Esc or an action, the next show starts with an empty search. After the hotkey or a blur, the search stays.
9. Only one app process runs. A later `navgator-app` hands its command to it and exits.
10. `navgator-app show`, `toggle`, `actions [PATH]`, `create [RECIPE] [PATH]`, `settings` and `quit` control the running app. `start` starts the app without showing the panel. Each command returns at once; the app confirms that it has the request. While a create form, the tag editor, unsaved work or a failed task is open, a command that opens something else is refused. `quit` waits for a running git or create task.

## Navigator

11. The app reads the same config, caches, tags and usage history as the terminal UI.
12. The app has the same results, preview, detail tabs, action picker, create flow, remote branches and sort modes as the terminal UI.
13. The app resolves key presses with the configured keymap before any widget sees them.
14. A `navigate` binding runs the first action of the picker for the target. When no action is visible, it opens the picker.
15. An action of type `navigate` opens a new terminal window with the user's shell in the folder. `app.terminal` sets the program.
16. An action with `terminal = true` runs in a new terminal window. `app.terminal` sets the program; the default is Ghostty when it is installed, else Terminal.
17. Other actions run without a terminal. Stdin is closed and the app captures the output.
18. After an action succeeds, the panel hides. When an action fails, the panel shows the error, also when it was hidden.
19. Esc on a running action closes its overlay and lets the action go on. Its success then changes nothing on screen; its error waits until the open form, settings or tag editor closes. A git or create task cannot close. After a failed create task, the form returns with its values.
20. A task that ends within 180 ms shows no overlay.
21. In the navigator, Esc moves the focus to the search, then clears the query, then hides the panel.
22. Cmd+K opens the action picker, Cmd+comma opens the settings, Cmd+W hides the panel and F1 lists every key binding. Cmd+R reads the projects again. In the search, Page Up and Page Down move by one page, Cmd+Up and Cmd+Down go to the first and the last result. These work next to the configured keys.
23. A double click on a row runs the first action. A right-click, or the "…" that shows under the pointer, opens the action picker. The name shows its full path. The sort button opens a menu of every mode; the `cycle-sort` key goes through them.
24. A drag on the line between two panels resizes them. The app keeps the sizes. A double click on the line restores the default size.

## Freshness and speed

25. The search runs on every key press, without a delay.
26. The files of a row load at once. During fast moves, such as a held arrow key, they wait until the selection rests for 120 ms. git, GitHub and the neighbor rows always wait for that.
27. When the panel shows, cached previews stay on screen while the app loads them again.
28. When the panel shows and the last read is older than 10 seconds, the app reads the config, the folders, the dates and the tags again.

## Look

29. `app.theme` selects the look: `quiet` (default), `neo-brutalism` or `console`. Each has a light and a dark version, its own shapes and its own font weight or family. No theme changes what is on the page or what a key does. `quiet` has neutral surfaces, thin lines and one green; the gator shows only in the frame, as two small eyes and a faint edge of teeth. `neo-brutalism` puts the panels as cards with thick ink borders and hard shadows on a dotted canvas. `console` uses one monospaced font, square corners and an inverted selection.
30. The pupils follow the position of the selection in the list. The lids close while the app loads or runs a task.
31. The panel fades out in 90 ms. With "Reduce motion" on, it hides at once.
32. Text has a contrast of at least 4.5:1 on every fill, in the light and the dark version of every theme.
33. `ui.theme` selects the light or the dark version. `auto` follows the system appearance.
34. Body text has the size of `app.font_size`, else `web.font_size`, else the Ghostty `font-size`, else 14 points. Everything else scales with it.
35. A tag has the same hue as in the terminal UI and the web app.
36. The app bundles its fonts, so icons show on machines without a Nerd Font.
37. README text shows without raw HTML and without images. The app never loads an image from the network. A link opens only web and mail addresses; a relative link opens the file on GitHub.

## Settings

38. The form comes from the config JSON schema, as in the web app (requirements 21 to 31 of [web-app-spec.md](web-app-spec.md)). A test fails when the schema has a type that the form cannot edit.
39. Cmd+S saves. Esc closes; with unsaved changes, it asks for a second Esc.
40. After a save, the hotkey, colors and font size change without a restart.
41. A save keeps what another program wrote to the config meanwhile. When both changed the same setting, the save stops and names it.
42. An open picker, create form or tag editor keeps the config and the project it opened with.
43. A file tree that takes more than 3 seconds shows the top level only.
44. Cmd+T, or the brush in the footer, opens the themes. The page shows the selected one at once. Enter keeps it and writes `app.theme` to the config; Esc goes back to the old one.
