//! The command itself, as a person or a script types it.

use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
    path::{Path, PathBuf},
    process::{Command, Output},
    thread,
    time::Duration,
};
use talk::said;
use tempfile::{tempdir_in, TempDir};

mod talk;

const CONFIG: &str = "config/config.toml";
/// What the plugin of these tests reads, and how it says what it was asked. It
/// gives the items of a file, and `one` hands over to `two`.
const PLUGIN: &str = r#"read -r line
case $line in
*'"ask":"run"'*)
  echo "$line" | sed 's/.*"item":\(.*\),"action":"\([a-z]*\)".*"values":\({[^}]*}\).*/\2 \3 \1/' >>"$HOME/ran"
  case $line in
  *'"action":"one"'*) echo '{"finished":{"say":"Did one","then":{"action":{"plugin":"acorn","id":"two","label":"Do two","values":{"target":"the ferry'"'"'s"}}}}}' ;;
  *'"action":"make"'*) echo '{"finished":{"say":"Made it","select":"path:/c/moon"}}' ;;
  *) echo '{"finished":{"say":"Done"}}' ;;
  esac ;;
*) cat "$HOME/items" ;;
esac
"#;

/// A home folder with a config that asks for nothing.
struct Home(TempDir);

impl Home {
    fn new() -> Self {
        // The path of a socket has 104 letters at most, and the usual folder of
        // macOS takes half of them.
        let short = |folder: &PathBuf| folder.as_os_str().len() < 48;
        let folder = Some(std::env::temp_dir()).filter(short);
        let home = Self(tempdir_in(folder.unwrap_or("/tmp".into())).unwrap());
        home.write(CONFIG, "sources = []\nrules = []\n[look]\nsize = 12 # keep\n");
        home
    }

    /// One with a plugin that is a source, and its actions in the manifest. How
    /// fast it answers says how busy this Mac is, so it gets all the time.
    fn with_plugin(actions: &str) -> Self {
        let home = Self::new();
        home.write("config/plugins/acorn/main.sh", PLUGIN);
        let manifest =
            "id = \"acorn\"\nname = \"acorn\"\nprotocol = 1\nrun = [\"sh\", \"main.sh\"]\n\
                        timeout_ms = 300000\n[source]\ntype = \"object\"\n";
        home.write("config/plugins/acorn/plugin.toml", format!("{manifest}{actions}"));
        home.write(CONFIG, "rules = []\n[[sources]]\nplugin = \"acorn\"\n");
        home.brings(json!([{ "id": "acorn:acorn", "kind": "project", "name": "Acorn" }]));
        home
    }

    fn brings(&self, items: Value) {
        self.write("items", format!("{}\n\"complete\"\n", json!({ "put": items })));
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A shell in this home. `$C` is the config, and `$P` the plugin.
    fn shell(&self, script: &str) -> Output {
        let bin = Path::new(env!("CARGO_BIN_EXE_navgator")).parent().unwrap();
        let path = format!("{}:{}:/usr/bin:/bin", self.path("bin").display(), bin.display());
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]).current_dir(self.0.path()).env("PATH", path);
        for name in ["NAVGATOR_HOME", "HOME"] {
            command.env(name, self.0.path());
        }
        for name in ["AUTHOR", "COMMITTER"] {
            command.env(format!("GIT_{name}_NAME"), "Test");
            command.env(format!("GIT_{name}_EMAIL"), "test@example.invalid");
        }
        command.env("C", CONFIG).env("P", "config/plugins/acorn");
        command.env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1");
        // Never the clipboard of the user.
        command.env("NAVGATOR_CLIPBOARD", self.path("clipboard")).output().unwrap()
    }

    fn talk(&self, lines: &str) {
        talk::talk(|script| self.shell(script), lines);
    }
}

// spec: docs/specs/command-line.md#5
// spec: docs/specs/settings.md#12
#[test]
fn config_edits_preserve_comments_and_defaults() {
    Home::new().talk(
        r##"
        navgator config path => config/config.toml
        navgator config set look.size 14 && cat $C => 14 # keep
        cp $C before; navgator config set look.density roomy && cat $C => density
        navgator config get look.density => ="roomy"
        navgator config set list.group true && cat $C => group
        navgator config set look.density normal && navgator config set list.group false
        cmp $C before => =
        navgator config set look.density unknown => !
        navgator source remove 0 => ! positions start at 1
        navgator source remove 1 => ! out of range
        cmp $C before && navgator config schema => properties
        navgator config check 2>&1 => =OK
        printf '[app]\nhotkey = "banana"\n[[sources]]\nplugin = "gone"\n' >$C
        navgator config check => =OK
        navgator config check 2>&1 => banana & gone
        : >$C; navgator rule add kind:host boost=4; navgator rule list => "when":"kind:host" & "boost":4 & "hide":true
        while navgator rule remove 1 2>said; do :; done; navgator rule list => =[]
        navgator rule add kind:host tags='["x"]' boost=4; tr '\n' ' ' <$C => when = "kind:host" tags = ["x"] boost = 4
        navgator rule remove 1
        navgator rule add kind:host => ! hide=true

        printf '[[rules]] # one\nwhen = "#a"\nhide = true # why\n\n# two\n[[rules]]\nwhen = "#b"\nhide = true\n' >$C
        navgator rule add '#c' boost=2 tags='["x"]' && cat $C => # why & # two
        navgator rule list => "tags":["x"]
        navgator rule remove 1 && cat $C => ~# why & # two
        navgator rule remove 2; navgator rule list => #b & ~#c
        printf 'rules = [\n  { when = "#a", hide = true }, # why\n  # two\n  { when = "#b", hide = true },\n]\n' >$C
        navgator rule add '#c' boost=2 && cat $C => # why & # two
        navgator rule remove 1 && cat $C => ~# why & # two & #b

        printf '[look]\nsize = 12\n' >$C; navgator config set look.size.x 1 => ! expected a table in key path
        navgator config set look..size 1 => ! empty key
        navgator config set rules 1 => !
        navgator config set look 1 => ! cannot replace a whole table
        printf 'sources = []\nplugins = {}\nlook = { theme = "quiet", size = 12 } # keep\n' >$C
        navgator config set look.theme console; navgator config set look.mode dark; cat $C => size = 12 & # keep
        navgator config set plugins.acorn.depth 2; navgator config get => "depth":2 & "theme":"console" & "mode":"dark"
        navgator config get sources.0 => ! no config key

        printf '[paths]\nindex_folders = ["/code"]\n' >$C; cp $C before; navgator list => !
        navgator config check => !
        navgator config fresh && cmp before config/config.old.toml && navgator config check => OK
        printf '\377\376\200' >$C; cp $C before; navgator config fresh && ls config => config.old
        for old in config/config.old*; do cmp -s before "$old" && echo kept; done; navgator config check => kept & OK
        "##,
    );
}

/// The tests are built with parts of the app, which keep the order of keys anyway.
/// So this asks for the command as it is released, alone.
// spec: docs/specs/command-line.md#5
#[test]
fn the_command_alone_keeps_the_order_of_keys_too() {
    let mut cargo = Command::new(env!("CARGO"));
    cargo.args([
        "tree",
        "--offline",
        "-p",
        "navgator-cli",
        "-e",
        "no-dev,features",
        "-i",
        "serde_json",
    ]);
    let out = cargo.current_dir(env!("CARGO_MANIFEST_DIR")).output().unwrap();
    let tree = String::from_utf8_lossy(&out.stdout);
    assert!(tree.contains("serde_json feature \"preserve_order\""), "{tree}{}", said(&out));
}

// spec: docs/specs/command-line.md#5
#[test]
fn edits_of_two_programs_add_up() {
    let edit = |args: &str, kept: &str| {
        let home = Home::new();
        let before = "sources = []\n[[rules]]\nwhen = \"#old\"\nhide = true\n";
        home.write(CONFIG, before);
        // Another program is in the middle of its edit.
        let lock = fs::File::create(home.path("config/config.toml.lock")).unwrap();
        lock.lock().unwrap();
        thread::scope(|scope| {
            let edit = scope.spawn(|| home.talk(&format!("navgator {args}")));
            thread::sleep(Duration::from_millis(700));
            assert!(!edit.is_finished(), "{args} waits");
            home.write(CONFIG, format!("{before}[[rules]]\nwhen = \"#theirs\"\nhide = true\n"));
            lock.unlock().unwrap();
            edit.join().unwrap();
        });
        home.talk(&format!("cat {kept} => #theirs"));
    };
    thread::scope(|scope| {
        scope.spawn(|| edit("rule remove 1", CONFIG));
        scope.spawn(|| edit("config set look.size 14", CONFIG));
        scope.spawn(|| edit("config fresh", "config/config.old.toml"));
    });
    // Agents mark things at the same time.
    Home::with_plugin("").talk(
        "for at in 1 2 3 4 5 6 7 8; do navgator tag acorn:acorn +t$at & done; wait
         navgator tag acorn:acorn => t1 & t2 & t3 & t4 & t5 & t6 & t7 & t8",
    );
}

// spec: docs/specs/command-line.md#3,4,7
// spec: docs/specs/plugins.md#7
#[test]
fn a_new_plugin_brings_items_to_mark_and_to_run() {
    Home::new().talk(
        r##"
        navgator plugin new ../escape => !
        navgator plugin new acorn => config/plugins/acorn
        navgator plugin new acorn => !
        sed -i '' 's/^timeout_ms.*/timeout_ms = 300000/' $P/plugin.toml; navgator source add acorn
        navgator plugin list => "id":"acorn" & "id":"git"
        navgator list --tsv => acorn:acorn	project	Acorn
        navgator source remove 1; navgator source list => =[]

        echo "File.write('ran', 'yes')" >$P/main.rb; navgator plugin check acorn => "name":"acorn"
        navgator plugin check "$HOME/$P" >out && navgator plugin list >out && ls $P => ~ran
        echo 'timout_ms=1000' >>$P/plugin.toml; sed -i '' '/source/,/type/d' $P/plugin.toml; navgator plugin check acorn => !
        navgator plugin list => timout_ms
        "##,
    );
    Home::with_plugin("").talk(
        r##"
        navgator tag acorn:acorn +green +green && navgator list '#green' --json => "id":"acorn:acorn" & "tags":["green"]
        navgator tag acorn:acorn + => ! empty tag
        navgator tag acorn:acorn -green; navgator tag acorn:acorn => =[]
        navgator note acorn:acorn ready; navgator show acorn:acorn => "note":"ready" & "hidden":false
        navgator --fresh note acorn:acorn keep --fresh; navgator note acorn:acorn => =keep --fresh
        navgator note acorn:acorn --fresh; navgator note acorn:acorn => =--fresh
        navgator note --fresh acorn:acorn -- -- x; navgator note acorn:acorn => =-- x
        navgator list --fresh --json => acorn:acorn
        navgator list -- --json => =acorn:acorn	Acorn
        navgator show acorn:acorn --fresh => "id":"acorn:acorn"
        navgator list --unknown => ! --unknown
        navgator list --json --tsv => !
        navgator hide acorn:acorn; navgator list --json => =[]
        navgator hide acorn:acorn false; navgator list => Acorn
        navgator action add print label=Print 'run=["/bin/echo","{name}"]' confirm=Print?
        navgator run acorn:acorn print => ! --yes
        navgator run acorn:acorn print --yes => =Acorn
        navgator run acorn:acorn dance => ! unknown action
        navgator show missing => ! no item
        sed -i '' 's/^plugin.*/plugin = "acorn"\npath = "\/a reef"/' $C; navgator list => Acorn
        echo "cat >asked; echo 'scan failed' >&2; exit 4" >$P/main.sh; navgator list >out => ! scan failed
        cat out $P/asked => acorn:acorn	Acorn & "path":"/a reef"
        echo broken >user/marks.json; navgator tag acorn:acorn new => ! Cannot read tags
        cat user/marks.json => =broken
        "##,
    );
}

// spec: docs/specs/actions.md#2,6
// spec: docs/specs/command-line.md#3
#[test]
fn a_yes_and_values_are_only_for_the_action_that_was_started() {
    let action =
        |id: &str, more: &str| format!("[[actions]]\nid = \"{id}\"\nlabel = \"Do {id}\"\n{more}\n");
    let target = "fields = [{ id = \"target\", label = \"Target\" }]";
    let ask = |id: &str| action(id, &format!("confirm = \"Do {id}?\"\n{target}"));
    let home = Home::with_plugin(&(ask("one") + &ask("two")));
    home.talk(
        r#"
        navgator run acorn:acorn one => ! Do one?
        navgator run acorn:acorn one target=acorn --yes 2>said; cat said ran => Did one & Do two? & one {"target":"acorn"} & ~two {
        sed -n 's/To confirm: //p' said >next; sh next => =Done
        cat ran => two {"target":"the ferry's"}
        grep -c one ran => =1
        "#,
    );
    let depth = "fields = [{ id = \"depth\", label = \"Depth\", required = true }]";
    Home::with_plugin(&(action("one", "") + &action("two", depth))).talk(
        "navgator run acorn:acorn one depth=1 => ! Did one & navgator run acorn:acorn acorn:two & depth=...",
    );
    let make = action("make", "gives = true");
    for (asks, lines) in [
        (
            "",
            r#"navgator run acorn:pull edit 2>&1 => Made it & Done
               cat ran => make {} & edit {} & "path":"/c/moon""#,
        ),
        // The yes came before there was a folder to open.
        (
            "confirm = \"Open it?\"",
            "navgator run acorn:pull edit --yes => ! Open it? & navgator run --yes path:/c/moon acorn:edit
             cat ran => make {} & ~edit",
        ),
    ] {
        let edit = action("edit", &format!("folder = true\n{asks}"));
        let home = Home::with_plugin(&format!("{make}{edit}"));
        home.brings(json!([{ "id": "acorn:pull", "kind": "pull", "name": "Moon", "on": ["branch:gone"] }]));
        home.talk(lines);
    }
}

/// A pull request stands on the line of its worktree in the app. A script asks
/// for it alone, by the name of a view.
// spec: docs/specs/command-line.md#1,2,11
#[test]
fn a_list_has_only_what_fits_exact_ids_and_no_control_characters() {
    let home = Home::with_plugin("");
    let pull = |id: &str, tag: &str| {
        json!({ "id": id, "name": id, "kind": "pull", "tags": [tag],
            "parent": "acorn:oak", "on": ["acorn:oak"], "part": true })
    };
    let oak = || json!({ "id": "acorn:oak", "name": "Oak", "kind": "repo" });
    home.brings(json!([oak(), pull("acorn:1", "red"), pull("acorn:2", "green")]));
    home.talk(
        "printf '[[views]]\\nname = \"Needs me\"\\nshow = [\"kind:pull #red\"]\\n' >>$C
         navgator list view:needs-me => =acorn:1	acorn:1
         navgator list kind:pull => acorn:1 & acorn:2 & ~oak
         navgator list view:nobody-knows --json => =[]",
    );
    for sign in ["\\t", "\\n", "\\r"] {
        let id = serde_json::from_str::<String>(&format!("\"acorn:a{sign}b\"")).unwrap();
        home.brings(json!([oak(), { "id": id, "name": "Odd", "kind": "repo" }]));
        home.talk(&format!(
            "navgator list >out => ! --json
             navgator list --tsv >>out => ! --json
             cat out => =
             navgator list --json => acorn:a{sign}b"
        ));
    }
    // A path is something to act on, too, and a name is not.
    home.brings(json!([{ "id": "acorn:c", "name": "Odd\tone", "kind": "repo", "path": "/a\tb" }]));
    home.talk("navgator list --tsv => ! path\nnavgator list => =acorn:c	Odd one");

    // It would name the window of the terminal and clear it.
    let name = "\u{1b}]0;owned\u{7}re\u{9b}2Jef";
    home.brings(json!([{ "id": "acorn:c", "name": name, "kind": "x" }]));
    let plugin = home.path("config/plugins/acorn/plugin.toml");
    let manifest = fs::read_to_string(&plugin).unwrap();
    fs::write(plugin, manifest.replace("name = \"acorn\"", "name = \"re\u{9b}2Jef\"")).unwrap();
    home.talk("navgator rule add acorn 'tags=[\"re\u{9b}2Jef\"]'");
    let clean = |args: &str| {
        let out = home.shell(&format!("navgator {args} 2>&1"));
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.contains("ef"), "{args}: {text:?}");
        assert!(
            !text.contains(|sign: char| sign.is_control() && !"\t\n".contains(sign)),
            "{args}: {text:?}"
        );
        text
    };
    for args in ["plugin check acorn", "plugin list", "config get", "rule list"] {
        assert!(clean(args).contains(r"\u009b"), "{args}");
    }
    clean("list");
    clean("list --tsv");
    // For a program each letter counts, and JSON can say it without the sign.
    assert_eq!(serde_json::from_str::<Value>(&clean("list --json")).unwrap()[0]["name"], name);
    home.write("items", json!({ "failed": { "title": name } }).to_string());
    clean("list --fresh");
}

// spec: docs/specs/command-line.md#4,6
#[test]
fn the_app_answers_the_shell() {
    let home = Home::new();
    home.talk("navgator pick => ! Start the navgator app");
    let here = home.0.path().canonicalize().unwrap();
    let pick = |text: &str| json!({ "pick": { "query": text } });
    let make = |text: &str| json!({ "make": { "text": text, "path": here } });
    let open = |id: &str| json!({ "open": { "id": id } });
    let cancelled = || json!("cancelled");
    let cases = [
        // Words that look like options stay words.
        ("pick a b", pick("a b"), json!({ "picked": "/a b" }), 0, "/a b\n"),
        ("open x", open("x"), json!("opened"), 0, ""),
        ("create new tide", make("new tide"), json!({ "made": "/n" }), 0, "/n\n"),
        ("open y", open("y"), json!({ "failed": { "title": "missing" } }), 1, ""),
        ("pick --fresh", pick("--fresh"), cancelled(), 130, ""),
        ("pick -- --fresh", pick("--fresh"), cancelled(), 130, ""),
        ("create -- --", make("--"), cancelled(), 130, ""),
        ("--fresh pick a --fresh", pick("a --fresh"), cancelled(), 130, ""),
        // More than fits into a socket, and the app ends while it reads it.
        ("pick $(head -c 200000 /dev/zero | tr '\\0' a)", Value::Null, Value::Null, 1, ""),
    ];
    fs::create_dir_all(home.path("cache")).unwrap();
    let app = UnixListener::bind(home.path("cache/app.sock")).unwrap();
    for (args, asked, answer, code, prints) in cases {
        let out = thread::scope(|scope| {
            scope.spawn(|| {
                let (mut socket, _) = app.accept().unwrap();
                if !asked.is_null() {
                    let mut line = String::new();
                    BufReader::new(&socket).read_line(&mut line).unwrap();
                    writeln!(socket, "{answer}").unwrap();
                    assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), asked);
                }
            });
            home.shell(&format!("exec navgator {args}"))
        });
        assert_eq!((out.status.code(), &*out.stdout), (Some(code), prints.as_bytes()), "{args}");
        assert_eq!(said(&out).trim().is_empty(), code != 1, "{args}: {}", said(&out));
    }
}

// spec: docs/specs/command-line.md#8
#[test]
fn a_reader_that_left_is_no_crash() {
    for args in ["config schema 2>said", "config schema 2>&1", "--help 2>said", "show missing 2>&1"]
    {
        // The pipe is one of this shell, so no program of another test has it.
        Home::new().talk(&format!(
            "{{ until test -e gone; do sleep 0.01; done; navgator {args}; echo $? >code; }} | {{ exec <&-; : >gone; }}
             cat code => =1
             touch said; cat said => ="
        ));
    }
}

// spec: docs/specs/checkouts.md#1
#[test]
fn a_new_user_makes_a_worktree_of_a_plain_clone() {
    // Nothing is set up yet, only a repo is there. Without a gh on this PATH, GitHub
    // is a problem but no reason to stop.
    Home::new().talk(
        r#"
        rm $C; git init -q -b main Github/acorn/reef && git -C Github/acorn/reef commit -q --allow-empty -m start
        navgator list kind:repo >list 2>said; cut -f1 list => path:
        navgator actions "$(cut -f1 list)" 2>said | grep -o '"id":"worktree",[^}]*},"plugin":"git"' | grep -c . => =1
        navgator run "$(cut -f1 list)" git:worktree branch=tide; ls Github/acorn => reef.tide
        "#,
    );
}

#[test]
fn fleet_never_uses_real_ssh() {
    let home = Home::new();
    let fleet = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/ssh-fleet");
    home.write(".ssh/config", "Host * !skip -oProxyCommand=x\nHost acorn ferry\n");
    // A program that only keeps what it got.
    home.write(
        "bin/ssh",
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >\"$HOME/args\"\ncat >\"$HOME/input\"\necho active\n",
    );
    // A plugin can be a link to its folder.
    home.talk(&format!("cp -R '{}' fleet; chmod +x bin/ssh; mkdir config/plugins; ln -s ../../fleet config/plugins/ssh-fleet", fleet.display()));
    home.talk(
        r#"
        sed -i '' 's/^timeout_ms.*/timeout_ms = 300000/' fleet/plugin.toml; echo 'prod acorn api' >hosts
        navgator source add ssh-fleet; navgator config set plugins.ssh-fleet.inventory '~/hosts'
        navgator list kind:host => ssh:acorn & ssh:ferry & ~skip & ~Proxy
        navgator show ssh:acorn/api >service; cat service => "parent":"ssh:acorn"
        ls => ~args
        echo "{\"protocol\":1,\"ask\":\"preview\",\"item\":$(cat service),\"tab\":\"status\"}" | ruby fleet/fleet.rb => active
        tr '\n' ' ' <args => systemctl is-active -- api
        navgator run ssh:acorn ssh </dev/null >out; tr '\n' ' ' <args => =-- acorn
        navgator run ssh:acorn tunnel local=9000 </dev/null; cat args => 127.0.0.1:9000:localhost:80
        navgator run ssh:acorn tunnel remote=65536 => !
        navgator run ssh:acorn copy; cat clipboard => ={"public.utf8-plain-text":"acorn"}
        navgator run - ssh-fleet:add host=lantern environment=dev
        navgator run ssh:acorn add host=lantern environment=dev => !
        navgator run ssh:acorn add host=-bad environment=dev => !
        navgator show ssh:lantern => "environment":"dev"
        "#,
    );
}

/// One of the screen with these words, and the program of its own that reads it.
// spec: docs/specs/picture-text.md#1,3,7,8
// spec: docs/specs/clipboard.md#3,14,15
#[test]
fn the_command_reads_a_picture_and_keeps_no_secret() {
    let home = Home::new();
    // It says "Lantern harbor 4821".
    home.write("Desktop/tide.png", include_bytes!("../../../demo/words.png"));
    home.talk(
        r#"
        xattr -w com.apple.metadata:kMDItemScreenCaptureType x Desktop/tide.png
        printf %s "$HOME/Desktop/tide.png" | navgator --text-in-picture => Lantern & 4821
        printf %s "$HOME/$C" | navgator --text-in-picture => !
        printf '[[sources]]\nplugin = "screenshots"\n[plugins.screenshots]\ntext = false\n' >$C
        navgator run "path:$HOME/Desktop/tide.png" copy-text; cat clipboard => Lantern
        test ! -e user/screenshots
        sed -i '' 's/text = false//' $C; navgator list --json => tide.png & ~inside & ~Lantern
        navgator show "path:$HOME/Desktop/tide.png" => tide.png & ~inside

        printf '[[sources]]\nplugin = "generator"\n' >$C; navgator run generator:hex copy >out 2>&1; cat out => =
        grep -Ec '"public.utf8-plain-text":"[0-9a-f]{64}"' clipboard => =1
        cat clipboard => "org.nspasteboard.ConcealedType":""

        printf '[[sources]]\nplugin = "clipboard"\n' >$C; mkdir -p user/clipboard
        echo '{"clips":[{"id":"a","at":1,"body":{"text":"tide"}}]}' >clips; cp clips user/clipboard/clips.json
        echo '{"public.utf8-plain-text":"tide"}' >clipboard; navgator run clip:a clipboard:secret
        cat user/clipboard/clips.json => ~tide
        cat clipboard => "public.utf8-plain-text":"tide" & "org.nspasteboard.ConcealedType":""
        cp clips user/clipboard/clips.json; echo '{"public.utf8-plain-text":"a newer copy"}' >clipboard
        navgator run clip:a clipboard:secret; cat user/clipboard/clips.json => ~tide
        cat clipboard => a newer copy & ~Concealed
        "#,
    );
}
