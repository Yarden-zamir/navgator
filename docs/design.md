# Design

One key opens a list of everything you can open: folders, repos, worktrees, GitHub repos you never cloned, servers, and whatever a plugin brings. The right side shows the most useful live view of the selected thing. One more key opens it in the right tool.

## Five ideas

1. **Items in a tree.** The core knows no projects and no worktrees. An item has a parent, at any depth.
2. **One plugin contract.** A plugin brings items, previews them, acts on them or creates them. The features of navgator, a program in any language and the demo on the website all use the same contract. See [plugins](plugins.md).
3. **One query language.** The search box, the rules, the `when` of an action or a preview, and the command line share one grammar. A rule is a query with an effect.
4. **Nothing waits, and nothing fails silently.** The last known state shows at once and refreshes behind the scenes. A failed refresh keeps the old data. A failure is a problem with a cause and, where there is one, a fix.
5. **Every control knows its key.** Buttons, tooltips, the footer, the hints while you hold a modifier and the `>` search read one table.

## Rules that must stay true

- `core/`, `demo/` and `app/` outside `platform/macos` build for the browser: no files, processes, threads or clocks. The host gets them through `core::world::World`.
- The app talks to `core::host::Host` only. A plugin knows no other plugin.
- Nothing that reads the folders of the user, asks macOS or starts a program runs on the main thread: macOS can hold up each of these until the user answers a question. `Plugin::actions` says what is known, and `Plugin::look` finds out the rest on a worker.
- A picture in a text comes from the web or from the folder that `Block::Markdown` names: the checkout or folder of a file on this Mac, or the pictures that navgator got from GitHub. Links count by where they lead. Only a normal file up to a limit is read, here and in every preview.
- Tags, notes and names are the user's. They are never treated as cache, and never lost with a source that fails.
- A website that is not the user's own loads only after a yes.
- Nothing of a stranger reaches the user's own network. A download looks a name up, checks the addresses and asks exactly those. Known limit: in the website preview, WebKit looks names up itself. There the addresses and names that are private by themselves are blocked, but not a public name that leads to a private address.
- Nothing is deleted or overwritten that exists only here, such as uncommitted changes, ignored files or another worktree inside a worktree. `git::only_here` lists it, and everything that removes or changes a checkout asks it first. Commits that only the log of a worktree leads to are kept under `refs/navgator/kept/` when it goes, and the message says so. A worktree whose disk or parent folder is away, or that is locked, is never forgotten.
- Every form is `app`'s `shell::form::Fields`: the same keys, suggestions, key recorder and drawing for an action, the create sheet and the settings. An editor changes what the user edited in an entry and nothing else.

What the app does in detail, by number:

## Panel

1. The app shows one panel over all other windows, on every Space, without a Dock icon or a menu bar. It fills the screen that has the pointer, below the menu bar and a camera notch.
2. When the panel hides, the window that had the keyboard before gets it back.
3. `app.hotkey` shows and hides the panel from every app. The default is `alt+space`; `off` turns it off. When macOS refuses a key, the old one stays and the app says so.
4. The panel hides when another window takes the keyboard, unless `app.hide_on_blur` is false, or a form, a run or the settings are open.
5. After Esc or an action, the next session starts at the top, folded, with an empty search. After the hotkey or a lost keyboard, the search stays.
6. One process runs. `navgator-app show|toggle|actions|create|settings|quit` and `navgator pick|create|open` talk to it over `core::remote::SOCKET` in the cache folder. A pick answers when the user chooses, or with `Cancelled`. A create does the same with the path of what was made: the panel hides and nothing opens, because the shell goes there. Quit stops all runs and waits up to 3 seconds for them, so none ends in the middle of a step. A program that an action opened, such as an editor, is no part of its run: it goes on without the app, no time limit ends it, and nothing waits for it.

## List

7. The list is a tree of any depth. Right unfolds, and on what is open or has nothing inside it goes into the preview. Left folds, else goes to the parent. On "more" and "Add a source", Right does what Enter does. Option with an arrow goes to the next item of the same level. A key never wraps around the ends.
8. A folded repo names the worktree that made it recent, or its last worktree when it is bare, with the time of that worktree. Enter, the actions and Copy path are for that worktree. One that the user or a rule hides is never that worktree. Unfold the repo by hand to act on the repo itself. A search that unfolds it changes nothing.
9. Enter on a group folds or unfolds it.
10. Folds during a search belong to that search.
11. New results never move the selection to another item while the panel shows. An item that a scan has yet to bring gets the selection when it comes; until then Enter opens nothing in its place.
12. "Add a source" is the last row, only without a search.
13. Buttons for a row show over its time while the pointer is on it. They take no room. No other row builds them.

- Shift with Up, Down or a click selects a range, Cmd with a click one more or one less. Enter, the actions, tags, Copy path and Hide are then for all of them. Only actions that each of them has and that ask for no values are offered. One question comes before something that cannot be undone or opens more than 6, four run at a time, and one message tells the end. A search, an arrow or Esc selects one again.

- A shelf holds things of one sort, such as the apps, the clipboard and the recent files. Shelves stay folded at the top, in the order of their sources, and their newest thing comes first, whatever the order of the list. A search looks through a shelf as if it was not there. Enter only unfolds it.

## Search

14. A finished filter becomes a chip. Backspace in the empty field removes the last one.
15. The arrow keys belong to the completions while there are any. A filter that is only begun does not filter yet.
16. Fewer than 8 results in the lists for 3 or more letters, or for an `@owner`, ask the sources for more, 300 ms after the last key. The sources get the whole search with its filters and quotes. A hidden panel asks nothing; the same search goes on when it shows. The header shows that it runs. The results of the last question stay until the new ones are there. `is:dirty` asks for a look at old checkouts and never searches on GitHub.
- A source that is `near`, such as Spotlight, is asked for each search of 3 or more letters, also when the lists hold enough.
- `[shortcuts]` has more keys from everywhere, each with its search or action, such as `"ctrl+alt+v" = "in:clipboard"`. A modifier alone is a key too: `left-cmd` is pressed and let go, with nothing else. The same key again hides the panel. `navgator-app search TEXT` does it from a script.
17. `>` finds commands, the actions of the selected item and the values of the settings.
18. A search without a result says so and offers ways on.

## Keys and controls

19. Every control is bound to a command or an action and shows its key from the keymap. A change in `[keys]` changes all of them.
20. Pressing cmd, ctrl or alt at once shows the keys that use it, in place and in the footer. Release hides them at once. A pressed key shows nothing. The modifier of the hotkey counts after its release.
21. The pane with the keyboard has an accent frame, a header in another tone and a selection at full strength.
22. Esc goes back one step: dialog, website, preview, search, panel.

## Preview

- The list, the upper row of tabs and the lower one are one path for Left and Right. They fold and unfold first when the cursor is on something that folds. Tab visits each pane.
- In a preview, a letter goes on with the search, and Enter opens the item when no row is selected and no website is there.
- One key does what fits the place. Cmd+C copies the selected text, else the row of the preview, else the path. A new key needs a reason why none of these can do it.
- `preview.top` and `preview.bottom` name previews by plugin and id. `bottom` makes the lower row, and both give the order. What they do not name follows in the order of the plugins. The lower row shows only while it has something, and the line above it can be dragged. With all previews down there, only the header of the upper row is left.
- There are three levels of rows: for one item, for items like it, and for all. The closest one that says anything counts as a whole. A change goes to the level that counts now, and the message about it offers the other two. A closer level then takes over the change alone, and a wider one replaces what is closer. The message goes with the next change of the rows. The first is kept with the tags and notes, the others are `[preview]` and `[[preview.layouts]]` with a `when`, of which the last that fits counts.
- Tabs can be dragged in their row, to the other one, and to the place of a second row while there is none.
- A pinned preview stays in the lower row while the user goes on in the list. The upper row then has the previews of both. Esc out of the panel or an action lets it go. While the keyboard is in it, commands and actions are for the pinned item.
- An item shows the tab that the user chose last for `preview.remember`, an hour by default. Only the running app remembers it.
- Option with a number goes to a tab, counted through both rows. The tabs show the numbers while Option is down.
- A website that becomes ready comes to the front by itself, unless the user gave it a place. Then it shows only in place of a later tab.
- The arrows scroll a website and go on to the next tab. It gets the keyboard itself after Enter or a click, and Esc takes it back.
- What is known stays on the screen when GitHub cannot answer now, with one quiet line that says why and how old it is. Only a preview with nothing to show is a failure. GitHub has two budgets for each login, REST and GraphQL, which navgator shares with every program that uses the login. Once REST is used up, the page and the checks of a repo come from GraphQL.
- The right button, or `context-menu` for what the keyboard is on, shows what can be done with a row, a tab, a filter, a tag, a link, a website or the list. The menu holds nothing that has no other way.

## Actions

23. An action that asks for values opens a form. The form shows what would happen, and marks what is wrong. After a failure, it gives the values back.
24. An action that cannot be undone asks first. A dialog, a fix and a message belong to the item that they started from, whatever is selected by now.
25. A run shows itself after 180 ms. The user can stop it or let it go on. A stop that came too late says so and shows what was done; a last step that did not start stays undone. Once they typed or selected something else, or hid the panel, its end is only a message: it opens nothing, selects nothing and hides nothing. A click on the message leads to the item, the reason or the next step. A message waits for the panel to show.
26. After an action the panel hides, unless the action says that it stays or selects something.
27. A failure shows what did not happen, why, and buttons that fix it.

- An action that a plugin finds after the selection takes its place at once. When the user had time to read the others, it goes to the end, so that no key and no row changes its meaning.

## Things that belong together

- An item says by name what it hangs on, the best first. The kernel finds it. A plugin never asks for another one. See the [plan](plan.md).
- The parts of a line are one of each kind. What a search finds has a line of its own.
- A worktree has the title of its pull request, unless the user gave it a name.
- An item in a preview is the same item as in the list. While the keyboard is on its row, every command and action is for it.
- An action that needs a folder is offered for what lives in one, and for what can get one. It says so before it does it.
- A plugin that is off brings nothing, runs nothing and asks macOS for nothing.
- A preset never takes a source, a setting or a key away.

## Launcher

- `launcher` brings the apps of this Mac, `clipboard` what the user copied and `finder` every file. Each is a source like any other, and off until the config has it.
- An app opens without waiting: the panel goes at once, however long the app takes.
- What a password manager marks as secret is never kept, and nothing copied in one. The history is in the folder of the user's notes, which only they can read. A clip that is forgotten is gone from every file. Its previews are `private` and never reach the disk.
- A paste goes to the app that had the keyboard before, as soon as the panel is gone. Without the permission of macOS it stays a copy, and says so.
- Where Spotlight is off, `finder` keeps a list of all file names of its own. It then finds names only, not what is in a file, and one of several words can be in a folder above. The list is made once. After that nothing is watched: when the panel opens, and each 15 minutes, it asks macOS which folders changed since the last time and reads only those. On a home folder with 3 million files in 830,000 folders, that takes 1 to 30 ms of a processor, a search 2 to 4 ms, and the list has 33 MB. Where macOS lost count, the dates of the folders say which ones to read, at most each 6 hours. `cargo test --release -p navgator-local speed -- --ignored --nocapture` measures it.
- Spotlight gets 1.2 seconds for each question. Files that the user opened themselves come first. Copies of one file, such as in many worktrees, count as one.

## Settings

28. The settings lie beside the list and never over it, so each change shows on the real thing at once.
29. Every change goes through `shell::config::Edits` and can be undone, also after the page closed. A change starts from the file as it is at that moment, under the lock of the `navgator` command, and finds its entry by what it was. When the entry is gone or there twice, nothing is written and the reason shows. Undo leaves alone what another program wrote meanwhile. The config keeps its comments and gets no value that is the default.
30. A row says what each key does with it, once. The mouse, the keyboard, the search and the hints read it from there.
31. A source shows what it finds before it is saved. A rule shows how many items it finds, and which.
32. A key that belongs to something else moves only after the user saw both sides. That counts for each name of a keystroke, such as `cmd+shift+=` and `cmd++`, and for menus and the settings, which share their keys: there the settings win. A hint shows only a key that works where it stands.
33. The page knows no plugin. Forms come from the JSON schemas in `Info`, suggestions from `Plugin::suggest`.
34. The config, the themes folder and the plugin manifests are followed while the app runs. A file with a mistake changes nothing and shows its reason.

## Look

35. A theme is data of `core::theme`: `quiet`, `neo-brutalism`, `console`, `catppuccin`, `tokyo-night`, or `themes/<name>.toml` in the config folder.
36. `look.density` sets the height of rows. Cmd with plus, minus and 0 zooms everything in steps; the app remembers it.
37. The width of the list can be dragged. Two clicks restore it. Below 48 rem, one pane shows at a time.
38. With "Reduce motion" on, nothing fades or spins.
39. A source that loads shows in the footer, and one that failed with its problem. The rest of the list stays usable.

- The eyes in the header look at the selection, at the search while it changes, and at the pane with the keyboard. They read while a source loads. A click makes them follow the mouse for 8 seconds. They are no control: whatever they show stands somewhere else too, and with "Reduce motion" on only the user moves them.

## Other apps

- `access` is the only module that asks other apps about their windows and menus. Each question has a quarter of a second. It needs the Accessibility permission, and macOS shows where to give it when the user first does something that needs it.
- A window command moves the window that had the keyboard before the panel. The same half again makes it a third, then two thirds. `windows:back` puts it where it was before the first move.
- Menus are read when the user first searches in them, and forgotten when the panel opens again. No menu opens for that.
- Swapped keys are a table that macOS keeps for each keyboard. Navgator only writes it, also after the Mac slept or a keyboard came, and leaves what other programs put there. So no key press waits for navgator, and the keys stay swapped when it ends.
- A modifier alone, such as `left-cmd`, needs an ear for the keyboard. It only listens, starts with the first such key in the config, and keeps nothing.
- A deep press on the trackpad (`force-click`) and the extra buttons of a mouse (`mouse-3` to `mouse-5`) are keys too. For these, navgator stands in the way of the events of the mouse, and only while the config has one of them. It never sees the keyboard there. An app has seen a click when the press gets deep, so the click ends where it does nothing: a link is not followed and a button is not pressed.
- `{ press = "cmd+[" }` presses another key in the app in front. `pointer:back` first looks for "Back" in the menus of the app, and else uses the button of a mouse.
