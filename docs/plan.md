# What is next

In this order. Each has a draft that says what it has to do. When it is there, the draft becomes `implemented` and gets its tests.

1. **[Live plugins](specs/live-plugins.md).** A program in any language can do what a built-in plugin does.
2. **[One table](specs/one-table.md).** Commands, actions and menus are one system, so everything can have a key, a shortcut and a command line.
3. **[Telling](specs/telling.md).** A view says when something enters it.
4. **[Selection](specs/selection.md).** Go from what is selected in any app to its item.

Smaller, without a draft: a key that does one thing when tapped and another one when held, text in pictures of the clipboard (off by default), pull requests and agents in the demo on the website, and whether an agent waits for an answer.

A gap in a spec counts as work too: `cargo test -p navgator-core --test specs -- --nocapture` says how many requirements have no test.
