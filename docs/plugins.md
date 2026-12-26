# Programs as navgator plugins

A plugin is a folder inside `plugins` beside the file printed by `navgator config path`. Installing one authorizes local code execution, including during discovery. Read the program first. Powers describe what navgator asks the program to do. They provide no sandbox.

## Start with a working source

```sh
dir=$(navgator plugin new acorn)
navgator plugin check "$dir"
navgator source add acorn
navgator list in:acorn --json
```

Edit the generated Ruby script or replace it with any executable. The check runs the info handshake. Start a new CLI command or restart the app to discover a new plugin. Use a temporary `NAVGATOR_HOME` to isolate configuration, marks and caches. For a test without default sources, set `navgator config set sources '[]'` **only in the temporary home**.

## Manifest and protocol

The file `plugin.toml` supplies the command and deadline.

```toml
id = "acorn"
name = "Acorn"
protocol = 1
powers = ["source"]
run = ["ruby", "main.rb"]
timeout_ms = 5000
```

Use a unique id with ASCII letters, digits, underscores and hyphens. Each request starts one process in the plugin folder. Arguments go directly to the executable. The default limit is 10 seconds. On timeout or cancellation the host kills the process group. Keep stdout within 64 MiB and stderr within 1 MiB. The last stderr line can appear in an error, so keep credentials out of diagnostics.

Read one UTF-8 JSON line from stdin. Each request includes `protocol`, `ask` and `settings` from `[plugins.ID]` (null during discovery). Write one JSON value per stdout line. This example shows a scan request.

```json
{"protocol":1,"settings":null,"ask":"scan","scan":{"source":"acorn","options":{},"changed":[],"search":null}}
```

A successful response can end at exit code zero or with an explicit final `"done"` line and exit code zero.

```json
{"put":[{"id":"acorn:ferry","kind":"project","name":"Ferry"}]}
"complete"
"done"
```

Use `{"failed":{"title":"Could not read inventory","cause":"Choose an existing file"}}` to report failure. Keep item ids stable and use `parent` for a hierarchy. Send `"complete"` only if every item is accounted for. A partial update can send `{"gone":["acorn:ferry"]}` for known removals. The host commits scan batches after a successful exit. Preview documents and progress stream immediately.

| Power | Request and inputs | Answer keys |
| --- | --- | --- |
| All | info | info with matching id and name, optional source and settings schemas |
| source | scan with scan | put, gone, complete |
| preview | tabs with item | tabs |
| preview | preview with item and tab | doc with blocks |
| action | actions with item | actions |
| create | creators with near (nullable) | actions |
| action or create | run with item (nullable), action, values | say, finished |
| action or create | suggest with item, action, field, values | suggestions |
| action or create | outlook with item, action, values | outlook |

Return one info object per handshake. Menus are cached by item kind until settings change, so keep the same tabs, actions and creators for all items of that kind. Resolve item-specific arguments during run. For full JSON shapes see [the protocol](../core/src/plugin.rs), [items](../core/src/item.rs) and [preview blocks](../core/src/doc.rs).

## SSH Fleet

[SSH Fleet](../plugins/ssh-fleet/fleet.rb) uses Ruby's standard library. From the checkout, after reviewing the code, install it once.

```sh
root="$(dirname "$(navgator config path)")/plugins"
mkdir -p "$root"
ln -s "$PWD/plugins/ssh-fleet" "$root/ssh-fleet"
navgator plugin check "$root/ssh-fleet"
navgator source add ssh-fleet
navgator list kind:host --json
```

The plugin reads literal Host aliases in `~/.ssh/config`. It skips wildcard patterns and does not follow Include directives. The optional inventory groups aliases by environment and lists systemd services. Each line contains an environment, an SSH alias and zero or more services.

```text
dev ferry api worker
prod lantern
```

Set `navgator config set plugins.ssh-fleet.inventory "$HOME/fleet.txt"` to use an existing file. The add creator appends an alias to the inventory and leaves SSH configuration alone. The file's parent directory must exist. An inventory entry takes precedence over an ungrouped SSH alias.

```sh
navgator run - ssh-fleet:add environment=dev host=acorn
navgator actions ssh:acorn
navgator run ssh:acorn copy
```

Listing makes no connections. A confirmed status preview uses noninteractive SSH with strict host key checking to run uptime or query a service. The ssh and tunnel actions start interactive SSH in the current CLI terminal. Tunnel fields are `local` and `remote`, with a loopback-only listener.

## Shell output

`list --json` returns an array of items. TSV columns are id, kind, name and path, without a header. `show ID` adds note, hidden and sources. Actions, plugins, sources and rules list as JSON arrays. `config get` uses dotted keys and zero-based array indices. To remove a source, action or rule use its **one-based** position, for example `navgator rule remove 1`. Review the list immediately before removing.

`pick [QUERY]` prints a chosen path. Both pick and open require a running app with the same cache directory. Exit codes are 0 for success, 1 for errors and 130 for a cancelled socket request. List can return cached items alongside a nonzero exit and diagnostics on stderr.
