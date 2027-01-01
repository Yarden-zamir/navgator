# Programs as navgator plugins

## Copy a shell command for a local checkout

This complete Ruby plugin adds **Copy cd command** to local repos and worktrees. It quotes spaces and shell punctuation in the path. Run the example once in a shell with navgator on PATH.

```sh
dir=$(navgator plugin new copy-cd) || exit 1
cat > "$dir/plugin.toml" <<'TOML'
id = "copy-cd"
name = "Copy cd"
protocol = 1
run = ["ruby", "main.rb"]
[[actions]]
id = "copy-cd"
label = "Copy cd command"
when = "is:local kind:repo|worktree"
TOML
cat > "$dir/main.rb" <<'RUBY'
require "json"
require "shellwords"
path = JSON.parse(STDIN.readline).fetch("item").fetch("path")
puts JSON.generate(finished: {then: {copy: "cd -- " + Shellwords.escape(path)}})
RUBY
navgator plugin check "$dir"
```

Use `navgator actions ID` to check the menu for a local checkout. Run `navgator run ID copy-cd` to copy the command. The running app picks up a changed manifest by itself.

## What belongs in the manifest

A plugin lives in a folder inside `plugins` beside the file printed by `navgator config path`. Programs run with your permissions. Review code before installation. `navgator plugin check DIR` reads and validates the manifest without starting the program. `navgator plugin list` includes broken plugins with a `problem` explaining why loading failed.

Use a unique id with ASCII letters, digits, underscores and hyphens. The ids of the built-in plugins, `app` and `yours` are taken. The example above shows the required keys. Optional keys include `about`, `icon`, `timeout_ms` (default 10000) and `slow = true` for a source that needs seconds, such as one over a network. The command line then shows its last known list unless you pass `--fresh`. A scan with `"fresh": true` means the user asked to look again, so skip your own cache. The following declarations determine what navgator offers.

- `[source]` contains the JSON schema for a source, expressed as TOML. For a source without options, use `type = "object"`. Add an instance with `navgator source add ID`.
  The app draws the form of a source from this schema: `title`, `description`, `default`, `enum`, `required`, and lists of texts or of an `enum`. References and `oneOf` with one value each work too, and each `description` shows. A list of texts with `command = true` is a program with its arguments, and with `keys = true` keys that the user presses, such as `cmd+k`. A number with `minimum`, `maximum` and `step` changes with the arrow keys. `columns = 3` puts an `enum` in lines of three. `order = ["path", "depth"]` beside `properties` says which fields come first. What no field can hold, such as an object, stays out of the form. A property with `suggest = true` gets values while the user types, from a `suggest` request with the action `source`, or `settings` for a field of `[settings]`. When it is a list of texts, the user can only choose from these, one after the other. A value that ends with a space stays in the text and waits for the rest. A scan with `"trial": true` shows the user what a source would bring before they save it, so do not remember its options.
- `[settings]` describes `[plugins.ID]` in the user's config using the same schema format.
- `[[previews]]` takes the fields of a Tab, including id, title and load. **Use `load = "on-open"` for previews that contact servers.** It waits until the user chooses the tab or goes to the preview, also when it is the first or only tab. Use `on-confirm` for destinations that need explicit consent.
- `[[kinds]]` names the kinds of items: `id`, `name` and a `sign` for the corner of the picture. `picture` is the glyph for one without a picture. What is special about a kind is said here too: `copies = "branch"` for copies of their parent that this fact tells apart, as the worktrees of a repo are, `far = true` when some are here and some elsewhere, `titles = true` when its name is the best title for the line that it is part of, `itself = true` when a copy means the thing and not its path.
- `names = ["skipper"]` lists facts that a search finds like a name.
- `[[actions]]` and `[[create]]` take Action fields including id, label, fields, values and confirm. `takes_away = true` is for the one that takes the item away, and gives it the key for that. Creators can add `result = "{path}/{branch}"`. The host fills the template from the selected item and field values and reports missing required fields as the user types.

Each preview, action and creator can include a `when` query. It runs against each item in memory. Leave it out for a standalone creator. For actions that depend on live data, return a preview with a `rows` block and a row such as `{"text":"Connect","to":{"action":{"id":"connect","label":"Connect"}}}`. The host assigns the plugin id.

## Program requests

The host starts one process per request in the plugin directory, passing the arguments in `run` directly. Read one UTF-8 JSON line from stdin. Each request includes `protocol`, `ask` and `settings` from `[plugins.ID]`. Write one JSON value per stdout line.

| Request and inputs | Answer keys |
| --- | --- |
| scan with scan | put, gone, unsure, complete |
| preview with item and tab | doc with blocks |
| run with item (nullable), action, values | say, finished |
| suggest with item, action, field, values | suggestions |

For example, a scan request looks like this.

```json
{"protocol":1,"settings":null,"ask":"scan","scan":{"source":"acorn","options":{},"changed":[],"search":null}}
```

A successful response ends at exit code zero. The final `"done"` line is optional.

```json
{"put":[{"id":"acorn:ferry","kind":"project","name":"Ferry"}]}
"complete"
"done"
```

Use `{"failed":{"title":"Could not read inventory","cause":"Choose an existing file"}}` to report failure. Keep item ids stable and use `parent` for a hierarchy of at most 32 levels. When the parent comes from another plugin, name it in `on`, the best first: an item id, a name such as `git:github.com/owner/name` or `branch:github.com/owner/name#branch`, or `path:/some/folder`, which also means the nearest item above. `links` names what an item is about. `part: true` puts it on the line of what it hangs on, `aside: true` keeps it out of the list until someone searches or steps inside, and `state: {"tone": "bad", "text": "checks fail"}` says how it goes. Send `"complete"` only after a full listing. A partial update can send `{"gone":["acorn:ferry"]}` for known removals. When a listing could not look below an item, send `{"unsure":["acorn"]}` before `"complete"`: what was there stays. The host commits scan batches after a successful exit. Preview documents and progress stream immediately.

The `then` of a finished action can change one setting of the plugin itself: `{"finished":{"then":{"set":{"name":"on","value":true}}}}` writes `on = true` into `[plugins.ID]`, and the user can undo it.

On timeout or cancellation the host kills the process group. A helper that the program leaves behind after a normal exit goes on, but nobody reads its output any more: start it with its output closed. Keep stdout within 64 MiB. Of stderr, navgator keeps the last 1 MiB and the first 4 KiB of each line. The last stderr line can appear in an error, so keep credentials out of diagnostics. A `markdown` block shows files of this disk as pictures only from the folder in its `pictures` key, and none without it. See [the protocol](../engine/core/src/plugin.rs), [items](../engine/core/src/item.rs) and [preview blocks](../engine/core/src/doc.rs) for full JSON shapes.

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

The plugin reads literal Host aliases in `~/.ssh/config`. It skips patterns and names with other characters than letters, digits and `_ . : -`, and does not follow Include directives. The optional inventory groups aliases by environment and lists systemd services. Each line contains an environment, an SSH alias and zero or more services.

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

Listing makes no connections. Opening the status tab uses noninteractive SSH with strict host key checking to run uptime or query a service. The ssh and tunnel actions start interactive SSH in the current CLI terminal. Tunnel fields are `local` and `remote`, with a loopback-only listener.

## Shell output

`list --json` returns an array of items. TSV columns are id, kind, name and path, without a header. `show ID` adds note, hidden and sources. Actions, plugins, sources and rules list as JSON arrays. `config get` uses dotted keys and zero-based array indices. To remove a source, action or rule use its **one-based** position, for example `navgator rule remove 1`. Review the list immediately before removing.

`pick [QUERY]` prints a chosen path. `create [TEXT]` opens the create dialog near the current folder and prints the path of what the user made; the `then` of the action does not run, unless it hands over to another action. Pick, create and open require a running app with the same cache directory. In the text of pick, create and `note`, a word such as `--fresh` is only a word. Put `--` before a text or an ID that can be anything: after it, nothing is an option.

`run ID ACTION --yes` answers the question of that action. When it hands over to another one, that one gets the values of its `then` and none of yours. If it asks a question of its own or misses a value, the command ends with 1, says what is done, and prints the command that goes on from there. `list` without `--json` fails before it prints anything when an ID has a tab or a line break, and with `--tsv` also when a path has one.

Exit codes are 0 for success, 1 for errors and 130 for a cancelled socket request. List can return cached items alongside a nonzero exit and diagnostics on stderr.
