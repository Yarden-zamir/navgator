# Plan: one kernel, everything else a plugin

navgator is where you find anything that you work with, see how it goes and act on it. This plan says how it gets there. What is done has a check mark.

## The kernel knows five things

| | |
| --- | --- |
| **Item** | A repo, a pull request, an agent, a copied text. It has facts, a state and a picture. |
| **Link** | What an item hangs on (`on`) and what it is about (`links`), by name. So a pull request finds its worktree, and no plugin knows another one. |
| **View** | A search and how it shows. The list, the inside of an item and the rows of a preview are the same thing. |
| **Action** | What can be done. It says whether it needs a folder (`folder`) or gives one (`gives`), and the kernel puts the two together. |
| **Rule** | A search with an effect: hide, raise, nest, tag. |

The kernel never says "GitHub", "agent" or "clipboard". When a feature needs a word for one of these, the word belongs into the plugin.

## Where a thing shows

- A place to go to is in the list: a repo, a worktree, an app.
- One side of a piece of work (`part`) stands on the line of that work: its pull request, its server, its agent. Two of a kind do not fit on one line, so they go below.
- A record (`aside`) shows in a search, in a preview and inside of what it hangs on: issues, old agents, shell commands.
- To go deeper, step inside. The list then starts at that item, so nothing is ever deeper than a few levels.
- A rule with `nest` changes any of it.

A picture says which one it is, the sign in its corner what kind of thing, the ring how it goes. Words show when something needs the user.

## Steps

1. ✅ Items that know what they hang on, parts on one line, stepping inside.
2. ✅ Real items in previews, with every action, key and tag.
3. ✅ An action that needs a folder gets one first.
4. ✅ Plugins that can be off, that watch by themselves and name their kinds.
5. ✅ Presets, at the first start and any time.
6. ✅ Keys that run an action from every app.
7. ✅ Atuin: agents and shell commands, each with its project.
8. ✅ Small tools: system, commands and links, notes, snippets, emoji, calculator, random texts, Apple Shortcuts, Dock.
9. A plugin in any language can do all of this too: watch, answer a live search, bring parts. Today it gets the items, links and states, but runs once for each question.
10. One system for all that can be done. Commands of the app, actions and the choices of a menu are still three. A shortcut can run the first two.
11. Rules that tell: a message when something enters a view.
12. Take what is selected in any app and go to that item. Each plugin says what it recognises.
13. ✅ Windows: sizes and switching, and the menus of the app in front.
14. ✅ The keyboard: swapped keys, by the table of macOS and not by a process of our own, and one modifier alone. Tap-or-hold is not there yet.
15. ✅ Files without Spotlight, from a list of our own.
16. Text in pictures of the clipboard, off by default.

## What it does not become

An editor, a chat or a dashboard. It shows them, takes a short answer and opens the right one.
