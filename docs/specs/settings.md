---
state: implemented
part: engine
pillars: [6, 3, 7]
---

# Settings

The config is one file that the user, the settings page, the command and a dotfiles repo can all edit. None of them breaks the work of another.

## Requirements

1. Without a file, everything has the default of the product. The first start writes a config that fits this Mac, as with the folders that hold repos.
2. A mistake in the file says where it is and changes nothing. At a start no plugin gets other settings in place of those. A part that is not there has its default.
3. An edit keeps comments, order and format, and what another program wrote meanwhile. A value that is the default is not written.
4. An edit finds its entry by what the user saw. When that is gone or there twice, nothing is written and the reason shows.
5. Every change can be undone, also after the page closed. Undo leaves alone what others wrote since.
6. The settings lie beside the list and never over it, and a change shows on the real thing at once.
7. A source shows what it finds before it is saved. A rule shows how many items it finds, and which.
8. Every key of the config has a row on the page, and its search finds each of them. All have a form but `views`, `create` and `action_overrides`: their rows say how many there are, and where they change.
9. The config, the themes and the plugins are followed while the app runs.
10. A preset turns plugins on and off and gives them a start. It never takes a source, a setting or a key away, so going from one to another loses nothing.
11. The first start offers the presets once. A file of the user is a preset too.
12. An old config that cannot be read can go aside, and a new one starts.
13. A long section folds, with the keys and the signs of the list, and a heading says what it holds. It stays as the user left it while the app runs. A search sees through folds and shows the open section first. When it finds more than a frame can draw, the last row shows the rest.
14. The page never waits for a plugin or a count. It shows what it knew last, and the news comes behind it.
15. A name or a description says in plain words what it does, and in brackets how: the API, the program, the file, the limit or the permission. Every plugin that comes with the product does, and the search finds these words.
16. Everything that a row offers can be done with the keyboard alone. Enter does the main thing and the button shows that key. Tab or `actions` goes to the other buttons, the arrows from one to the next, and Enter or Space presses one.
17. Enter on a plugin configures it, whoever made it. One without settings says so, and what it brings.
18. "Remove" in the form of an entry has a key, which the button shows. It never belongs to the text of a field.
19. `config check` warns about what loads and does nothing, such as a key, a theme or a plugin that does not exist. It never stops a config that works.
20. The settings of a plugin have no "Save". A switch or a choice is written when it is made, and a text when the user rests or leaves it. A value that the plugin does not take is not written, and its field says why. "Discard" has a key and puts back what the form changed since it opened, as one more change that can be undone. It leaves alone what others wrote, and it is off while nothing changed. However the form goes, what was changed last is written too. A new entry of a list keeps "Add", since half of one is none.
21. The form of a plugin shows every key that is about it: for its actions in the panel and in every app, and for its list, gestures too, each with what it does. Enter on one goes to its row on the keys page, and one more row leads to the actions that can get a key: Enter records one for the panel, and a button one for every app, on the selected item or on the only one that has the action. The name of the plugin finds them all. The keys of a plugin that is off show too.
22. What a file says can be opened there, with one key for all of it: a setting, an entry, a key, a shortcut, a theme, the manifest of a plugin in a folder, and in the menu of all actions the own action or the plugin that brings one. It opens in the editor of the user (the app for that file, else an editor that is here, else the app of macOS for texts), at the line of the entry where the editor takes one. When the config leaves it out, the file opens and navgator says that it has its default.
23. What the user leaves in a form without "Add" or "Save", or what a plugin did not take, waits in it while the app runs. Navgator says so when the form closes and when it opens again, and "Discard" puts the form back.
24. A row and a field say in one sentence what they do. How it works, the brackets and all that follows, shows in a place of its own below the rows, for what has the keyboard or is under the mouse. Nothing moves when it changes. In a low window, each one says all of it in place.
25. A setting that is saved at once never deletes, overwrites or sends something because of a value that only passed by. What can go because of it goes when the value stood for a day. What navgator can make again, such as the text that it read in a picture, can go at once.
