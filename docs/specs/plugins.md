---
state: implemented
part: engine
pillars: [3]
---

# Plugins

Everything that brings, shows, changes or creates items is a plugin. [How to write one](../plugins.md) is a guide; this is what it can rely on.

## Requirements

1. There is one contract. The built-in features, a program in any language and the demo in the browser use it, and there is no other way in. A plugin asks and tells through what it is given, and has no hold of the host.
2. The engine names no product and no plugin.
3. The panel talks to the host and knows no plugin. The settings find out what there is from what a plugin says about itself.
4. A plugin knows no other plugin. It says by name what an item hangs on, or hands over an action by its name.
5. The kernel, the words of the launcher, the demo and the panel outside of its platform folder build for the browser: no files, processes, threads or clocks. (untested: `web / build` checks it for each pull request)
6. A plugin that is off brings nothing, runs nothing and asks macOS for nothing.
7. A plugin that fails, hangs, crashes or talks nonsense takes nothing with it. Its problem has a cause, and what it brought before stays.
8. A program of a plugin ends with all that it started, after its time or a cancel.
9. A mistake in a manifest is shown where the plugin is, and does not hide it.
10. A plugin folder that changes is read again while the app runs.
11. A plugin can bring new kinds with their name, their picture and what is special about them.
12. A question that the user waits for, such as which actions there are, never touches a disk, a network or macOS. What needs that is looked up on a worker and comes later.
13. An id belongs to one plugin. A folder with the id of a built-in plugin, of another folder or of the app itself says so and does nothing.
