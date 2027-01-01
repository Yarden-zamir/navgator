//! The settings page, in a harbor with a form, a broken plugin and rules.

use super::{
    harbor,
    Check::{self, Do, Page},
};
use crate::{
    world::{self, Kind, HARBOR},
    Ui, PAGE,
};
use gpui::{px, size};
use navgator_core::{
    config::Config,
    host::Change,
    world::{Job, Place},
};
use navgator_panel::shell::{
    settings::{Control, Spot},
    Section,
};
use serde_json::Value;
use std::sync::{Arc, Mutex};

pub const CHECKS: &[Check] = &[
    // spec: docs/specs/settings.md#6
    Page("settings lie beside the list", "look", &[
        // The list is still there, and a click on it goes back to it.
        ("click:200,300", "above=nothing pane=list"),
        ("'>rules' enter", "section=rules"),
        ("ctrl-tab", "section=actions"),
        ("ctrl-shift-tab ctrl-shift-tab", "section=sources"),
        // The section with the sources, in the column on the left.
        ("ctrl-tab click:546.4,113.2", "section=sources"),
        ("'row'", "row=look.density searches=yes"),
        ("escape escape", "above=nothing"),
    ]),
    // spec: docs/specs/settings.md#3,5,6
    Page("a change shows at once and can be undone", "look", &[
        ("go:look.density left", "height=1.5 file^'# Mine' look.density=compact"),
        ("left go:look.size right right", "look.size=16.0 look.density=compact"),
        // Every comment is back.
        ("cmd-z cmd-z cmd-z", "file=same height=1.75 toast~'Row height'"),
        ("cmd-z", "toast~'nothing left'"),
        ("cmd-shift-z", "height=1.5"),
        // Someone else saves another setting, also in the part that is new. Only
        // ours goes back, also after the page closed.
        ("theirs:'[look]\n>[look]\nmode = \"dark\"\n' hear:", "look.mode=dark"),
        ("cmd-z", "file!density look.mode=dark"),
        ("cmd-shift-z escape cmd-, cmd-z", "height=1.75"),
        // A default leaves no value, but one with a comment keeps its place.
        ("theirs:'mode = \"dark\"\n>density = \"compact\" # tight\nsize = 9\n' hear:", "look.size=9.0"),
        ("go:look.density right go:look.size left left", "file~'density = \"normal\" # tight\nsize = 8\n'"),
        ("right right right right right right", "file!size"),
    ]),
    // spec: docs/specs/settings.md#8,15
    Page("the search finds settings of every section", "look", &[
        ("'row height'", "row=look.density"),
        ("cmd-a 'key everywhere'", "row=app.hotkey"),
        ("cmd-a 'launchagent'", "row=app.login"),
        ("cmd-a 'keyboard hide' enter shot:01-settings-search", "app.hide_on_blur=false"),
        // What was not found leaves two ways on.
        ("cmd-a 'whale' shot:02-settings-not-found", "shows=found.clear shows=found.file"),
        ("enter", "searches=no"),
        ("'whale'", "searches=yes"),
        ("escape", "searches=no"),
        ("escape", "above=nothing"),
    ]),
    Page("sources turn off, change and go", "sources", &[
        ("", "value:source:1='6 items' about:source:1=~/harbor"),
        ("go:source:1 right", "has!gull off:source:1=yes"),
        ("left", "has=gull file=same"),
        // Another name, and nothing for the fields that nobody touched.
        ("enter field:name 'boats' shot:01-settings-source enter", "edits=no file~'path = \"~/harbor\"\nname = \"boats\"\n\n'"),
        ("alt-up", "row=source:0 sources.0.name=boats"),
        // Without any, it is not the default ones.
        ("cmd-backspace cmd-backspace", "sources=[]"),
        ("cmd-z cmd-z 'harbor'", "row=source:0"),
        // In a search the key belongs to the text.
        ("cmd-backspace", "sources.1.plugin=demo"),
        // One that fails says why, and one that finds nothing says so.
        ("theirs:'~/harbor>~/nowhere' theirs:'\"demo\">\"raft\"' hear:", "broken:source:0=yes value:source:1='0 items'"),
    ]),
    // spec: docs/specs/settings.md#7
    Page("a new source shows what it finds first", "sources", &[
        // A source has that one already.
        ("", "shows!offer:harbor:~/harbor"),
        ("go:add:harbor enter", "trial= hints='Save, Next field, Close'"),
        ("enter", "edits=yes"),
        ("'~/nowhere' shot:01-settings-source-fails", "trial~'failed yes'"),
        ("cmd-a backspace 'doc' down", "hints='Take it, Back to the text'"),
        ("enter", "hints='Save, Next field, Discard, Close' trial^'6 repos' trial~harbor-labs/gull trial~'failed no' file=same"),
        ("tab right right space shot:02-settings-source-new enter", "row=source:2 sources.2.path=~/docks"),
        ("", "sources.2.show='[\"sail\",\"motor\",\"sunk\"]' sources.2.depth="),
        // One click takes what the plugin found.
        ("cmd-z go:offer:harbor:~/docks enter", "sources.2.path=~/docks shows!offer:harbor:~/docks"),
    ]),
    // spec: docs/specs/settings.md#7
    Page("rules count what they change", "rules", &[
        ("", "about:rule:0^'Hide · ' about:rule:0~harbor-labs/wreck"),
        ("go:add:rule enter enter", "edits=yes"),
        ("'@harbor' down enter shot:01-settings-rule", "matches=8"),
        ("enter", "has!gull rules.1.when=@harbor-labs rules.1.hide=true"),
        // It becomes one that marks, and a rule without an effect is none.
        ("enter tab right enter", "problem~nothing"),
        ("tab left field:tags 'sea, work' enter", "has=gull rules.1.boost=5 rules.1.tags='[\"sea\",\"work\"]'"),
        ("", "rules.1.hide="),
        // The form of an entry removes it, and a new one is not there yet.
        ("go:rule:0 enter cmd-shift-backspace", "edits=no rules.0.when=@harbor-labs"),
        ("go:add:rule enter cmd-shift-backspace", "edits=yes"),
    ]),
    // spec: docs/specs/settings.md#18
    Page("a form says which key removes its entry", "rules", &[
        ("go:rule:0 enter shot:01-settings-form-remove cmd-shift-backspace", "rules=[]"),
    ]),
    // spec: docs/specs/forms.md#12
    Page("a search is picked, and its text says the same", "rules", &[
        ("go:add:rule enter shot:01-settings-search-starts choose:State shot:02-settings-search-values", "offers~'Archived: 2 items'"),
        ("choose:Archived", "typed~'\"is:archived \"' matches=2"),
        ("choose:Not… choose:Changed", "offers~'Not changed in the last 7 days: ' offers!': ,'"),
        ("choose:'Not changed in the last 7 days'", "typed~'\"is:archived !changed:<7d \"'"),
        ("shot:03-settings-search-picked", "offers~'Kind: ' offers!'Kind: ,'"),
        // Out with the first part: the rest stays as it was.
        ("drop-part:", "typed~'\"!changed:<7d \"'"),
    ]),
    Page("a suggested rule is one click", "rules", &[
        ("", "shows='idea:is:remote kind:repo !is:mine !is:starred changed:>90d' shows!idea:is:archived"),
        ("shot:01-settings-rules go:'idea:is:remote kind:repo !is:mine !is:starred changed:>90d'", "has=pelican"),
        ("enter", "has!pelican has=gull shows!'idea:is:remote kind:repo !is:mine !is:starred changed:>90d'"),
        ("cmd-z", "has=pelican"),
    ]),
    // spec: docs/specs/list.md#8
    Page("a hidden item says why and can stay", "rules", &[
        ("go:lookup enter 'harbor-labs'", "offers^harbor-labs/wreck"),
        ("cmd-a 'wre' shot:01-settings-hidden", "offers='harbor-labs/wreck: the rule is:archived'"),
        // The word of the user is stronger.
        ("enter", "has=wreck"),
        ("cmd-a backspace 'wre'", "offers='harbor-labs/wreck: it shows'"),
        ("cmd-a backspace 'moon' shot:02-settings-shown", "offers='moon-phase: it shows, inside tidepool'"),
        ("enter", "above=nothing on=moon-phase"),
        // Nobody brings the last one, so the sources are the place to look.
        ("section:rules cmd-z", "has!wreck"),
        ("go:lookup enter 'submarine'", "offers='No source brings this: see the sources'"),
        ("enter", "section=sources"),
    ]),
    // spec: docs/specs/settings.md#3
    Page("own actions are forms", "actions", &[
        ("", "about:action:0='lang:rust · cargo test' on-off:action:0=cmd+j"),
        ("go:add:action enter 'Tests' enter", "problem~'nothing to do'"),
        ("field:run 'open -a `My Editor` {path}' field:when 'kind:repo' shot:01-settings-action enter", "actions.1.id=tests-2"),
        ("", "actions.1.run='[\"open\",\"-a\",\"My Editor\",\"{path}\"]' actions.1.when=kind:repo actions.1.terminal="),
        ("section:previews", "label:tab:harbor/site=Harbor"),
        ("go:tab:harbor/cargo enter", "preview.off='[\"harbor/cargo\"]'"),
        ("enter", "preview.off=[]"),
        ("go:add:preview enter 'Log' field:run 'git log' enter shot:02-settings-previews", "previews.0.run='[\"git\",\"log\"]'"),
        // What cannot be undone asks first, also when the user only tries it.
        ("theirs:'terminal = true>confirm = \"Sure?\"' hear: section:actions go:action:0 enter field:#try enter", "did="),
        ("enter", "did~cargo"),
        ("escape enter field:#keys", "hints='Record a key, Next field, Close, In its file'"),
        // Each key is recorded.
        ("enter", "hints=Stop"),
    ]),
    // spec: docs/specs/keys.md#7
    Page("a key moves after a look at both sides", "keys", &[
        ("cmd-shift-right go:key:themes enter shot:01-settings-key-recording escape", "above=settings"),
        ("enter x", "problem~X"),
        ("enter cmd-k shot:02-settings-key-taken", "bound='cmd+j tests'"),
        ("escape", "bound='cmd+j tests'"),
        ("enter cmd-k enter", "bound='cmd+j tests, cmd+k themes'"),
        ("", "on-off:key:themes='cmd+k, cmd+t' on-off:key:actions=ctrl+enter"),
        ("cmd-backspace", "on-off:key:themes=cmd+k"),
        // The app uses them right away.
        ("escape cmd-k", "above=themes"),
        ("escape section:keys cmd-z cmd-z", "on-off:key:actions='cmd+k, ctrl+enter' bound='cmd+j tests'"),
        // Shift with = is + on many keyboards, which is a key of its own.
        ("go:key:themes enter cmd-shift-=", "bound='cmd+j tests'"),
        ("enter", "bound='cmd++ themes, cmd+j tests' on-off:key:bigger=cmd+="),
        // The settings have some keys of a menu, and their own ones win there.
        ("go:key:menu-up enter cmd-z", "bound!menu-up"),
        ("enter", "bound~'cmd+z menu-up'"),
        ("cmd-z", "bound!menu-up"),
        // Of a plugin with too many, only a search shows them.
        ("", "shows=key:action/horn shows!key:action/row-7"),
        ("'row 7'", "shows=key:action/row-7"),
        // One letter finds more than a frame can draw.
        ("cmd-a 'o'", "shows=found.more"),
        ("go:found.more enter", "shows!found.more"),
    ]),
    Do("what a key would do shows before it is taken", taken_keys),
    // spec: docs/specs/settings.md#13
    // spec: docs/specs/keys.md#12
    Page("a long section folds", "keys", &[
        ("", "shows='keys.find' rows-shown^'keys.find, fold:yours, yours:key:action/tests, fold:always, fold:list'"),
        ("shot:01-settings-keys", "value:fold:list~' commands, ' shows!key:open"),
        // Right unfolds, left goes to the heading first and then folds it.
        ("go:fold:list right", "shows=key:open shows!key:themes"),
        ("down down left", "row=fold:list"),
        ("left", "shows!key:open"),
        ("enter shot:02-settings-keys-unfolded", "shows=key:open"),
        // It is still there after the page closed.
        ("escape cmd-, section:keys", "shows=key:open"),
        ("cmd-shift-right go:key:undo cmd-shift-left", "row=fold:settings shows!key:undo"),
        ("cmd-up", "row=keys.find"),
        ("cmd-down", "row=fold:actions"),
        // A search sees through folds, and shows this section first.
        ("'undo'", "row=key:undo value:key:undo='In the settings'"),
        ("escape", "shows!key:undo"),
        ("section:plugins", "shows=plugin:harbor"),
        ("go:fold:plugins left", "shows!plugin:harbor"),
    ]),
    // spec: docs/specs/keys.md#12
    Page("a key is found, changed and reset by keyboard", "keys", &[
        ("'themes' go:key:themes enter cmd-k enter", "on-off:key:themes='cmd+k, cmd+t'"),
        ("escape shot:01-settings-keys-yours", "about:yours:key:actions='⌘K does “Themes” now'"),
        ("go:yours:key:themes cmd-shift-backspace", "bound='cmd+j tests' shows!yours:key:actions"),
        ("go:keys.find enter enter", "rows-shown='keys.find, key:open, key:menu-pick, key:confirm' row=key:open"),
        ("go:keys.find enter cmd-shift-=", "rows-shown='keys.find, key:bigger'"),
        ("escape", "shows=fold:list"),
        // Another section forgets the key.
        ("go:keys.find enter enter ctrl-tab ctrl-shift-tab", "shows=fold:list"),
    ]),
    // spec: docs/specs/settings.md#16,17
    Do("every button of a row has a way by keyboard", by_keyboard),
    // spec: docs/specs/settings.md#8
    Do("every key of the config has a row", every_key),
    Page("the layout and the lines of a worktree are settings", "app", &[
        ("go:app.input right shot:01-settings-layout", "app.input=com.apple.keylayout.ABC"),
        // Yours stays, so there is nothing to say.
        ("left", "file=same"),
        ("section:list go:list.split enter shot:02-settings-list", "list.split=true"),
        // One that is not turned on keeps its place.
        ("theirs:'[list]>[app]\ninput = \"com.reef.Tide\"\n[list]' hear: section:app", "on-off:app.input~'not turned on'"),
    ]),
    // spec: docs/specs/keys.md#12
    Do("the shortcuts are on the keys page", shortcuts),
    // spec: docs/specs/settings.md#14
    Do("the settings wait for no plugin and no count", waits_for_nothing),
    Page("the key from everywhere is recorded", "app", &[
        // A key that every text needs is none for everywhere.
        ("go:app.hotkey enter alt-n", "app.hotkey=alt+n hotkey=alt+n"),
        ("enter escape enter x", "app.hotkey=alt+n hotkey=alt+n"),
        ("cmd-z", "app.hotkey=alt+space"),
        // It sleeps while it is recorded, and only then.
        ("go:app.hotkey enter", "hotkey=off"),
        ("click:200,300", "hotkey=alt+space"),
        ("section:app go:app.hotkey enter", "hotkey=off"),
        ("hide:", "hotkey=alt+space"),
    ]),
    // spec: docs/specs/look.md#3
    Do("a theme of the user is a file", theme_files),
    // spec: docs/specs/plugins.md#3
    // spec: docs/specs/settings.md#20
    Page("plugins say what they bring and what is wrong", "plugins", &[
        ("shot:01-settings-plugins", "broken:plugin:raft=yes value:plugin:harbor='1 source · 2 previews · 1 action'"),
        // Nothing to discard, and nothing to remove.
        ("go:plugin:harbor enter cmd-alt-z", "edits=yes"),
        // A text is saved when the user rests, and a choice at once.
        ("'gull, \"a, b\"' wait:700", "plugins.harbor='{\"first\":[\"gull\",\"a, b\"]}'"),
        ("tab space shot:02-settings-plugin", "plugins.harbor.quiet=true"),
        // What does not fit is not saved, and the field says why.
        ("field:crew cmd-a '12' tab", "wrong~'a whole number from 1 up to 9' plugins.harbor.crew="),
        ("field:first cmd-a 'wreck' tab shot:03-settings-plugin-wrong", "wrong~'cannot come' plugins.harbor.first~gull"),
        ("enter", "edits=yes"),
        // Discard is one change more, which can be undone too.
        ("cmd-alt-z", "file=same wrong="),
        ("enter cmd-z", "plugins.harbor.quiet=true"),
        ("cmd-z", "plugins.harbor='{\"first\":[\"gull\",\"a, b\"]}'"),
        // Also the last text, before the user rests.
        ("enter field:berth right field:run 'tow --rope `3 m` {boat}' shot:04-settings-plugin-command escape", "plugins.harbor.berth=buoy"),
        ("", "plugins.harbor.run='[\"tow\",\"--rope\",\"3 m\",\"{boat}\"]'"),
        // Another program changes it while the form is open. Discard leaves that.
        ("enter field:quiet space theirs:'berth = \"buoy\">berth = \"pier\"' hear: cmd-alt-z enter", "plugins.harbor.berth=pier plugins.harbor.quiet="),
        ("go:add:plugin enter 'Tide table' enter", "written:plugins/tide-table/plugin.toml~id did~tide-table"),
        // There is one with this name.
        ("enter 'tide-table' enter", "edits=yes"),
    ]),
    // spec: docs/specs/settings.md#21
    Do("a plugin shows its keys, on and off", keys_of_a_plugin),
    // spec: docs/specs/settings.md#22
    Do("everything opens in its file, at its line", in_its_file),
    // spec: docs/specs/settings.md#23
    Do("what is not saved waits in its form", drafts),
    // spec: docs/specs/keys.md#14,15
    // spec: docs/specs/forms.md#10
    Page("a key means the same on the page and in a form", "list", &[
        ("go:list.group space", "list.group=true"),
        ("space home", "list.group=false row=list.sort"),
        ("end", "row=views"),
        ("tab", "row=list.sort"),
        // A text goes on, and Space belongs to it.
        ("'row' space 'h'", "searches=yes list.group=false"),
        // The buttons of a row are stops between it and the next one.
        ("escape section:plugins go:plugin:harbor tab", "row=plugin:harbor picked='Turn off'"),
        ("space", "off='[\"harbor\"]'"),
        // A number takes the arrows and digits.
        ("cmd-z section:sources go:add:harbor enter field:depth 1 2", "typed~'12'"),
        ("right", "typed~'13'"),
        ("backspace 7", "typed~'17'"),
        ("left 4", "typed~'4'"),
        // Also out of a form.
        ("ctrl-tab", "section=rules"),
    ]),
    // spec: docs/specs/settings.md#24
    Page("a setting says what it does, and how once it counts", "look", &[
        ("go:look.mode", "how=NSAppearance"),
        ("go:look.density", "how="),
        ("section:plugins go:plugin:harbor enter field:berth", "how~'Pier: At the shore.'"),
    ]),
    // spec: docs/specs/list.md#14
    Do("Enter adds the first source", first_source),
    // spec: docs/specs/user-data.md#1
    Page("cache and login", "app", &[
        ("shot:01-settings-app go:app.login", "on-off:app.login=no"),
        ("enter", "on-off:app.login=yes"),
        ("enter", "on-off:app.login=no value:app.cache~B"),
        // The lists are saved again.
        ("go:app.cache enter", "has=gull cached=yes"),
        ("go:app.sites enter", "about:app.sites~'cannot be undone'"),
        ("up down", "about:app.sites!'cannot be undone'"),
        ("go:app.config enter", "did~/config.toml"),
        ("go:app.terminal enter 'open -a iTerm {script}' enter", "app.terminal='[\"open\",\"-a\",\"iTerm\",\"{script}\"]'"),
    ]),
    Do("a low window shows the open section", low_sidebar),
    // spec: docs/specs/settings.md#4
    Do("a change is for the entry that the user saw, or for none", same_entry),
    // spec: docs/specs/settings.md#3,4
    Page("a new key keeps the others", "keys", &[
        ("cmd-shift-right go:key:themes enter theirs:'[keys]\n>[keys]\n\"cmd+9\" = \"actions\"\n' cmd-8", "bound='cmd+8 themes, cmd+9 actions, cmd+j tests'"),
        // The key itself went to something else, which the user has not seen.
        ("enter theirs:'[keys]\n>[keys]\n\"cmd+7\" = \"sort\"\n' cmd-7", "file~'\"cmd+7\" = \"sort\"' problem~Sort"),
        ("theirs:'\"cmd+8\" = \"themes\">\"cmd+8\" = \"sort\"' cmd-backspace", "file~'\"cmd+8\" = \"sort\"'"),
        // The form of an action changes the same part of the file.
        ("section:actions go:action:0 enter field:#keys enter cmd-6", ""),
        ("theirs:'[keys]\n>[keys]\n\"cmd+5\" = \"sort\"\n' tab enter", "bound^'cmd+5 sort, cmd+6 tests, cmd+7 sort'"),
        // The last one goes with Backspace. Removing the action takes its keys
        // along, and no others.
        ("enter field:#keys backspace tab enter", "bound!'cmd+j' bound~'cmd+6 tests'"),
        ("theirs:'[keys]\n>[keys]\n\"cmd+4\" = \"sort\"\n' cmd-backspace", "bound^'cmd+4 sort, cmd+5 sort, cmd+7 sort' bound!tests"),
    ]),
];

fn first_source(_: &mut Ui) {
    let mut ui = Ui::open(Kind::Harbor, "sources = []\n", PAGE);
    ui.walk(&[
        // A search without a result adds no source.
        ("'tide' enter", "above=nothing rows="),
        ("cmd-a backspace enter", "section=sources"),
    ]);
}

fn taken_keys(_: &mut Ui) {
    for (key, chord, name) in [
        ("themes", "cmd-shift-=", "settings-key-other-name"),
        ("menu-up", "cmd-z", "settings-key-in-the-settings"),
    ] {
        let mut ui = harbor(HARBOR, "keys");
        ui.keys(&format!("cmd-shift-right go:key:{key} enter {chord} shot:01-{name}"));
        assert_eq!(ui.tell("bound"), "cmd+j tests", "it asks first");
    }
    // Where a key does something else, no hint shows it.
    let config = HARBOR.replace("[keys]\n", "[keys]\n\"cmd+z\" = \"menu-pick\"\n");
    harbor(&config, "look").keys("shot:01-settings-hint-of-the-settings");
    harbor(HARBOR, "sources")
        .keys("go:add:harbor enter 'doc' down shot:01-settings-hint-suggestion");
    harbor(HARBOR, "keys").keys("go:keys.find enter cmd-shift-= shot:01-settings-find-key");
}

fn shortcuts(_: &mut Ui) {
    let more = "\n[shortcuts]\n\"cmd+t\" = \"lang:rust\"\n\"alt+h\" = { run = \"harbor:horn\" }\n";
    harbor(&format!("{HARBOR}{more}"), "keys").walk(&[
        ("shot:01-settings-shortcuts", "label:shortcut:cmd+t='Search lang:rust'"),
        ("cmd-shift-right", "about:key:themes~'every app'"),
        ("go:shortcut:cmd+t enter alt-h", "problem~taken"),
        ("enter x", "problem~needs"),
        ("enter alt-r", "row=shortcut:alt+r shortcuts='alt+h, alt+r'"),
        ("cmd-backspace", "shortcuts=alt+h"),
        ("cmd-z cmd-z", "shortcuts='alt+h, cmd+t'"),
        // Pressing it says so too.
        ("go:keys.find enter alt-h", "rows-shown='keys.find, shortcut:alt+h'"),
    ]);
}

/// Every form that keeps "Add" or "Save".
fn drafts(_: &mut Ui) {
    let more = "\n[[previews]]\nid = \"log\"\ntitle = \"Log\"\nrun = [\"log\"]\n";
    let config = format!("{HARBOR}{more}");
    for (section, row, field) in [
        ("sources", "add:harbor", "path"),
        ("sources", "source:1", "path"),
        ("rules", "add:rule", "when"),
        ("rules", "rule:0", "tags"),
        ("actions", "add:action", "run"),
        ("actions", "action:0", "label"),
        ("previews", "add:preview", "title"),
        ("previews", "preview:0", "title"),
        ("plugins", "add:plugin", "id"),
        ("app", "app.terminal", "terminal"),
    ] {
        let mut ui = harbor(&config, section);
        let open = format!("section:{section} go:{row} enter");
        ui.keys(&open);
        let first = ui.tell("typed");
        ui.keys(&format!("field:{field} cmd-a 'reef'"));
        let changed = ui.tell("typed");
        assert_ne!(changed, first, "{row}");
        // It waits after Esc, in another section and with the page closed.
        for way in ["escape", "section:look", "do:back"] {
            ui.keys(way);
            assert!(way == "do:back" || ui.tell("toast").contains("Not saved yet"), "{row}, {way}");
            ui.keys(&open);
            assert_eq!(ui.tell("typed"), changed, "{row}, {way}");
        }
        assert_eq!(ui.tell("file"), "same", "{row}: nothing is saved");
        ui.keys("cmd-alt-z");
        assert_eq!(ui.tell("typed"), first, "{row}");
        ui.keys("escape enter");
        assert_eq!(ui.tell("typed"), first, "{row}: what is discarded is gone");
    }
    // What is saved is no draft, and the keys of an action wait too.
    harbor(HARBOR, "actions").walk(&[
        ("go:action:0 enter field:#keys enter cmd-u escape enter field:#keys cmd-enter", ""),
        ("field:label enter", "bound='cmd+j tests, cmd+u tests'"),
        ("enter", "hints!Discard"),
    ]);
}

fn in_its_file(_: &mut Ui) {
    let more = "\n[shortcuts]\n\"alt+h\" = \"lang:rust\"\n\n[look]\nmode = \"dark\"\n\n\
                [plugins.harbor]\nquiet = true\n\n[[preview.layouts]]\nwhen = \"is:worktree\"\n";
    let text = format!("{HARBOR}{more}").replace("when = \"lang:rust\"\n", "");
    let mut ui = harbor(&text, "look");
    let line = |of: &str| text.lines().position(|line| line == of).map_or(0, |at| at + 1);
    let opens = |ui: &mut Ui, file: &str, of: &str| {
        let did = ui.tell("did");
        assert!(did.ends_with(&format!("{file}:{}", line(of))), "{of}: {did}");
    };
    for (section, row, of) in [
        ("look", "look.mode", "mode = \"dark\""),
        ("rules", "rule:0", "[[rules]]"),
        ("actions", "action:0", "[[actions]]"),
        ("previews", "layout:0", "[[preview.layouts]]"),
        ("plugins", "plugin:harbor", "[plugins.harbor]"),
        ("keys", "yours:key:action/tests", "\"cmd+j\" = \"tests\""),
        ("keys", "shortcut:alt+h", "\"alt+h\" = \"lang:rust\""),
        // These have their default.
        ("app", "app.hotkey", ""),
        ("list", "views", ""),
    ] {
        ui.keys(&format!("section:{section} go:{row} cmd-o"));
        let of = if of.is_empty() { "nowhere" } else { of };
        opens(&mut ui, "config.toml", of);
    }
    ui.walk(&[
        ("", "toast='views is not in the config file, so it has its default'"),
        ("section:plugins go:plugin:raft cmd-o", "did~plugin.toml"),
        // In a form too, and not for what no file says.
        ("go:plugin:harbor enter cmd-o", "did~config.toml"),
        ("escape go:add:plugin cmd-o", "did="),
        ("section:app go:app.cache cmd-o", "did="),
        // The menu of all actions: one of the user, and one that is built in.
        ("escape cmd-k cmd-o shot:01-actions-in-its-file", "did~config.toml"),
        ("down cmd-o", "did= toast~'built in'"),
        ("down cmd-o", "did~plugin.toml"),
    ]);
    // Each row that could, has its place in the config.
    let schema = Config::json_schema();
    for section in Section::ALL {
        ui.section(&section.title().to_lowercase());
        ui.keys("cmd-shift-right");
        let spots = ui.settings(|page, _| {
            let rows = page.parts.iter().filter_map(|part| part.row());
            rows.filter_map(|row| page.spot_of(row)).collect::<Vec<_>>()
        });
        for spot in spots {
            if let Spot::Config(path) = spot {
                let known = path.first().is_none_or(|part| !schema["properties"][part].is_null());
                assert!(known, "{path:?} is no part of the config");
            }
        }
    }
}

fn keys_of_a_plugin(_: &mut Ui) {
    let more = "\"cmd+h\" = \"horn\"\n\n[shortcuts]\n\"force-click\" = \"in:harbor\"\n\
                \"alt+h\" = { run = \"harbor:horn\", on = \"boat:x\" }\n\"alt+t\" = \"lang:rust\"\n";
    let keys = "⌘H: Sound the horn, in the panel, ⌥H: Sound the horn: boat:x, in every app, \
                force click: Search in:harbor, in every app";
    let add = ", Add a key…: For an action of this plugin, in the panel or in every app";
    // A plugin that is off gets no new key.
    for (off, more_keys) in [("", add), ("off = [\"harbor\"]\n", "")] {
        let mut ui = harbor(&format!("{off}{HARBOR}{more}"), "plugins");
        ui.keys("go:plugin:harbor enter field:#key-0 shot:01-settings-plugin-keys");
        assert_eq!(ui.tell("keys"), format!("{keys}{more_keys}"));
        ui.walk(&[
            // Enter leads to the row of the key, where it can change and go.
            ("enter", "section=keys row=yours:key:action/horn"),
            ("escape", "section=plugins row=plugin:harbor"),
            ("section:keys 'keys harbor'", "shows=key:action/horn shows=shortcut:force-click"),
            ("", "shows=shortcut:alt+h shows!shortcut:alt+t"),
        ]);
    }
    let mut ui = harbor(HARBOR, "plugins");
    ui.walk(&[
        ("go:plugin:harbor enter field:#key-0 enter", "rows-shown=key:action/horn"),
        ("shot:01-settings-plugin-add-key enter cmd-h", "bound='cmd+h horn, cmd+j tests'"),
        // The other answer: in every app, on the selected item.
        ("go:key:action/horn cmd-k", "picked='Key for every app…'"),
        ("enter cmd-alt-h", "shortcuts=cmd+alt+h row=shortcut:cmd+alt+h"),
        ("", "shortcuts.cmd+alt+h.run=horn shortcuts.cmd+alt+h.on!null"),
        ("", "label:shortcut:cmd+alt+h~'Sound the horn: '"),
        ("escape", "row=plugin:harbor"),
    ]);
    // Tab goes to each field and round.
    let mut ui = Ui::open(Kind::Harbor, HARBOR, size(px(1000.), px(460.)));
    ui.keys("section:plugins go:plugin:harbor enter");
    let first = ui.tell("field");
    let count = (1..20).find(|_| {
        ui.keys("tab");
        ui.tell("field") == first
    });
    assert_eq!(count, Some(6), "five settings and a new key");
    ui.walk(&[("up", "field=#key-0"), ("escape", "row=plugin:harbor")]);
}

fn theme_files(_: &mut Ui) {
    let mut ui = harbor(HARBOR, "look");
    ui.walk(&[
        ("go:look.theme cmd-k", "picked='Copy as a new theme'"),
        ("enter", "look.theme=quiet-copy did~themes/quiet-copy.toml"),
    ]);
    // The user saves other colors, and then a mistake.
    let file = "themes/quiet-copy.toml";
    let theme = ui.tell(&format!("written:{file}"));
    let save = |ui: &mut Ui, text: &str| {
        ui.host.world().write(Place::Config, file, text).expect("it writes");
        ui.host.tell(&Change::Themes);
        ui.settle();
        ui.tell("surface")
    };
    // Light and dark: the app follows this Mac.
    let red = theme.lines().map(|line| match line.trim_start().starts_with("surface = ") {
        true => "surface = \"#FF0000\"\n".to_string(),
        false => format!("{line}\n"),
    });
    assert_ne!(save(&mut ui, &red.collect::<String>()), save(&mut ui, &theme));
    save(&mut ui, "id = 3");
    ui.walk(&[("shot:01-settings-theme-broken", "broken:theme:quiet-copy=yes toast~mistake")]);
    save(&mut ui, &theme);
    ui.walk(&[("cmd-z", "look.theme=quiet")]);
}

/// A form, a switch, a removal and a move are for the entry that the user saw,
/// wherever it is by now. Without it, or with two of them, nothing is written.
fn same_entry(_: &mut Ui) {
    let other = "[[sources]]\nplugin = \"harbor\"\npath = \"~/other\"\n\n# The harbor";
    let moved = HARBOR.replace("# The harbor", other);
    let twice = HARBOR.replace("# The harbor", &other.replace("other", "harbor"));
    let gone = HARBOR.replace("~/harbor", "~/other");
    let (named, off) = (Some("name = \"b\"\n\n[[rules]]"), Some("off = true\n\n[[rules]]"));
    for (before, keys, after) in [
        ("enter field:name 'b'", "enter", named),
        ("", "right", off),
        ("", "cmd-backspace", None),
        ("", "alt-up", None),
    ] {
        for now in [&moved, &twice, &gone] {
            let mut ui = harbor(HARBOR, "sources");
            ui.keys(&format!("go:source:1 {before}"));
            ui.theirs(now);
            ui.keys(keys);
            let (text, lost) = (ui.tell("file"), !ui.tell("problem").is_empty());
            // A move past another entry than the user saw is none.
            if now != &moved || keys == "alt-up" {
                assert_eq!((&text, lost), (now, true), "{keys}");
                // The row goes a moment later. The reason stays in sight.
                ui.keys("hear:");
                assert!(!ui.tell("problem").is_empty(), "{keys}");
            } else if let Some(after) = after {
                assert_eq!(text, moved.replace("\n\n[[rules]]", &format!("\n{after}")), "{keys}");
                assert_eq!(ui.tell("row"), "source:2", "the selection stays on it");
            } else {
                assert!(text.contains("~/other") && !text.contains("~/harbor"), "{text}");
            }
        }
    }
}

/// Whatever a row offers can be picked, and no two have one name.
fn by_keyboard(_: &mut Ui) {
    let mut ui = harbor(HARBOR, "plugins");
    ui.walk(&[
        ("cmd-shift-right go:plugin:harbor enter shot:01-settings-configure", "edits=yes"),
        ("escape cmd-k shot:02-settings-pick", "picked='Turn off'"),
        ("escape", "above=settings picked="),
        ("cmd-k enter", "off='[\"harbor\"]'"),
        ("cmd-k enter", "off="),
        // A plugin without settings says so, and Enter leaves it.
        (
            "go:plugin:raft enter shot:03-settings-configure-nothing",
            "says~'This plugin has none' hints^'Show it'",
        ),
        ("escape", "edits=no"),
        // The arrows go around, and a letter goes on with the search.
        ("section:look go:look.theme cmd-k right", "picked='Open in its file'"),
        ("right", "picked='Copy as a new theme'"),
        ("d", "picked= searches=yes"),
        ("escape", ""),
    ]);
    for section in Section::ALL {
        ui.section(&section.title().to_lowercase());
        ui.keys("cmd-shift-right");
        let page = ui.page().expect("the settings");
        for at in 0..ui.keys_shown().len() {
            ui.with(|_, _, cx| {
                page.update(cx, |page, _| {
                    let rows = page.parts.iter().enumerate();
                    let mut rows = rows.filter_map(|(at, part)| Some((at, part.row()?.clone())));
                    let (at, row) = rows.nth(at).expect("it is there");
                    page.at = at;
                    let mut offers = page.offers().into_iter().map(|one| one.0).collect::<Vec<_>>();
                    assert!(row.more.iter().all(|one| offers.contains(&one.0)), "{}", row.key);
                    let count = offers.len();
                    offers.sort();
                    offers.dedup();
                    assert_eq!(offers.len(), count, "{}: two with one name", row.key);
                    // What only a control shows has a key of its own.
                    let button = matches!(row.control, Control::Button(_));
                    assert!(!button || row.main().is_some(), "{}: Enter does nothing", row.key);
                });
            });
        }
    }
}

/// What the schema of the config knows, the page has too.
fn every_key(_: &mut Ui) {
    let more =
        "\n[shortcuts]\n\"alt+h\" = \"lang:rust\"\n\n[[preview.layouts]]\nwhen = \"is:worktree\"\n";
    let mut ui = harbor(&format!("{HARBOR}{more}"), "look");
    // What is a list or a table has a row for each entry. The order and the rows
    // of the tabs are set with the + beside them.
    let entries = [
        ("sources", "source:0"),
        ("rules", "rule:0"),
        ("actions", "action:0"),
        ("previews", "add:preview"),
        ("keys", "key:open"),
        ("shortcuts", "shortcut:alt+h"),
        ("plugins", "plugin:harbor"),
        ("off", "plugin:harbor"),
        ("preview.off", "tab:harbor/cargo"),
        ("preview.top", "tab:harbor/cargo"),
        ("preview.bottom", "tab:harbor/cargo"),
        ("preview.layouts", "layout:0"),
    ];
    let schema = Config::json_schema();
    let named = |part: &Value| {
        let part = if part["$ref"].is_null() { &part["allOf"][0] } else { part };
        let name = part["$ref"].as_str().and_then(|name| name.strip_prefix('#'));
        name.and_then(|name| schema.pointer(name)).cloned().unwrap_or_default()
    };
    let mut keys = Vec::new();
    for (key, part) in schema["properties"].as_object().expect("keys") {
        match named(part)["properties"].as_object() {
            Some(inside) => keys.extend(inside.keys().map(|inside| format!("{key}.{inside}"))),
            None => keys.push(key.clone()),
        }
    }
    assert!(keys.contains(&"app.input".to_string()) && keys.len() > 20, "{keys:?}");
    let mut labels = std::collections::HashMap::new();
    for section in Section::ALL {
        ui.section(&section.title().to_lowercase());
        ui.keys("cmd-shift-right");
        for key in ui.keys_shown() {
            labels.insert(key.clone(), ui.tell(&format!("label:{key}")));
        }
    }
    for key in keys {
        let row = entries.iter().find(|(have, _)| *have == key).map_or(&*key, |(_, row)| row);
        let label = labels.get(row).unwrap_or_else(|| panic!("{key} has no row"));
        ui.keys("cmd-a backspace");
        ui.text(label);
        assert!(ui.keys_shown().iter().any(|have| have == row), "{label:?} does not find {row}");
    }
}

/// What takes long is asked behind the page, which shows without it.
fn waits_for_nothing(_: &mut Ui) {
    let jobs = Arc::new(Mutex::new(Vec::<Job>::new()));
    let line = Arc::clone(&jobs);
    let run = move |job| line.lock().expect("no job panics").push(job);
    let (host, hands) = world::open(Kind::Harbor, HARBOR, run);
    let mut ui = Ui::on(host, hands, Kind::Harbor, HARBOR, PAGE);
    let work = |ui: &mut Ui| {
        // Each job can bring others.
        loop {
            let some = std::mem::take(&mut *jobs.lock().expect("no job panics"));
            if some.is_empty() {
                break;
            }
            some.into_iter().for_each(|job| job());
        }
        ui.settle();
    };
    work(&mut ui);
    ui.walk(&[("section:rules", "loads:rule:0=yes value:rule:0=")]);
    work(&mut ui);
    ui.walk(&[
        ("", "loads:rule:0=no value:rule:0~items"),
        ("section:previews", "shows!tab:harbor/site"),
    ]);
    work(&mut ui);
    // The next page knows it at once, and the old answer holds until the new one.
    ui.walk(&[
        ("", "shows=tab:harbor/site"),
        ("escape cmd-, section:previews", "shows=tab:harbor/site"),
    ]);
    ui.host.tell(&Change::Actions);
    ui.settle();
    ui.walk(&[("", "shows=tab:harbor/site"), ("section:rules", "loads:rule:0=no")]);
}

/// The names of the sections scroll, and the one that is open is in sight.
fn low_sidebar(_: &mut Ui) {
    for (width, height) in [(480, 350), (980, 360)] {
        let mut ui = Ui::open(Kind::Harbor, HARBOR, PAGE);
        ui.keys(&format!("size:{width},{height} cmd-, shot:01-settings-{width}"));
        ui.keys(&["cmd-="; 12].join(" "));
        for _ in Section::ALL {
            ui.keys("ctrl-tab");
            let (list, one) = ui.with(|shell, _, cx| {
                let Some(navgator_panel::shell::Overlay::Settings(page)) = &shell.overlay else {
                    panic!("the settings are open")
                };
                let page = page.read(cx);
                let one = page.sidebar.bounds_for_item(page.section as usize).expect("it is drawn");
                (page.sidebar.bounds(), one + page.sidebar.offset())
            });
            assert!(f32::from(list.bottom()) < height as f32 - 30., "above the footer: {list:?}");
            assert!(
                one.top() >= list.top() && one.bottom() <= list.bottom(),
                "{one:?} in {list:?}"
            );
            if ui.tell("section") == "actions" {
                ui.keys(&format!("shot:02-settings-low-{width}"));
            }
        }
    }
}

/// Every section, for the gallery of a theme.
pub fn pictures(look: &str, name: &str) {
    let more =
        "[[previews]]\nid = \"log\"\ntitle = \"Log\"\nrun = [\"git\", \"log\", \"--oneline\"]\n";
    let config = format!("{look}\n{HARBOR}\n{more}").replace("~/harbor", "~/nowhere");
    let mut ui = Ui::open(Kind::Harbor, &config, PAGE);
    for (section, keys) in [
        ("look", ""),
        ("list", ""),
        // The form of a source takes a suggestion.
        ("sources", "go:add:harbor enter wait:0 down enter"),
        ("rules", "go:rule:0 enter"),
        ("actions", "go:action:0 enter"),
        ("previews", ""),
        ("plugins", "go:plugin:harbor enter tab"),
        ("keys", "cmd-shift-right go:key:open-page enter cmd-k"),
        ("app", ""),
    ] {
        ui.keys(&format!("section:{section} shot:{name}-settings-{section}"));
        if !keys.is_empty() {
            ui.keys(&format!("{keys} shot:{name}-settings-{section}-open escape"));
        }
    }
}
