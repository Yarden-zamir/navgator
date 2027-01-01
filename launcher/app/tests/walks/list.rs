//! The list, the search and the keys.

use super::Check::{self, Do, Walk};
use crate::{Ui, ROW};
use gpui::{point, px, Modifiers, MouseButton, ScrollDelta, ScrollEvent};
use navgator_panel::{platform, shell::Request};
use std::time::Duration;

pub const CHECKS: &[Check] = &[
    Walk("the list shows repos, folded", &[
        ("shot:01-start", "on=tidepool target=moon-phase has!acorn nested=0"),
    ]),
    // spec: docs/specs/list.md#4
    Walk("search a repo, fold it, go to the next", &[
        ("'t' shot:02-search", "on=tidepool rows^'tidepool, moon-phase'"),
        ("left", "on=tidepool rows^'tidepool, tiny-synth'"),
        ("down", "on=tiny-synth query=t"),
    ]),
    // spec: docs/specs/list.md#1,2,3
    // spec: docs/specs/previews.md#12
    Walk("the arrows walk the tree, the preview and back", &[
        ("right", "on=tidepool pane=list target=tidepool nested=3"),
        ("down", "on=moon-phase"),
        ("down shot:03-tree left", "on=tidepool"),
        ("right", "pane=preview"),
        ("left", "pane=list nested=3"),
        ("alt-down", "on=Downloads"),
        ("alt-up", "on=tidepool"),
        // From the last child, go on outside instead of getting stuck.
        ("down alt-down alt-down alt-down", "on=Downloads"),
        ("alt-up down right", "pane=preview"),
        ("left left left", "nested=0"),
        ("left up up", "on=tidepool"),
        ("cmd-shift-right", "nested=9"),
        ("down down cmd-shift-left", "on=tidepool nested=0"),
        // The rows that are no items do what they say.
        ("cmd-down down right", "above=settings"),
        ("escape '>row comp' right", "pane=list"),
        // A search unfolds it, and Enter still opens the same.
        ("escape 'lantern'", "target=dark-paper nested=3"),
    ]),
    // spec: docs/specs/keys.md#5,6
    Walk("letters, copy and enter work in the preview too", &[
        ("'kett' right", "pane=preview"),
        ("'l'", "pane=list query=kettl"),
        ("'e' cmd-c", "on=kettle did='copy /code/acorn/kettle'"),
        // The text is for the clipboard.
        ("cmd-a cmd-c", "did="),
        ("end right cmd-c", "pane=preview did='copy /code/acorn/kettle'"),
        ("enter", "ran='code kettle' shown=no"),
    ]),
    // spec: docs/specs/keys.md#5
    Walk("copy and open page", &[
        ("cmd-shift-c", "toast~moon-phase did='copy /code/acorn/tidepool/moon-phase'"),
        // A worktree has the page of its repo.
        ("right down cmd-o", "did='open https://github.com/acorn/tidepool'"),
    ]),
    // spec: docs/specs/keys.md#9
    Walk("the right button has a menu for what is under it", &[
        ("press-right:Downloads shot:04-context", "on=Downloads above=menu"),
        ("click:1000,700", "above=nothing"),
        ("shift-f10 'copy path' enter", "toast^Copied"),
        // A text field has the menu of the system, and never two.
        ("right:300,18", "above=nothing"),
        // Where no item is, it is about the list.
        ("right:200,700 'unfold everything' enter", "nested=9"),
        ("cmd-shift-left 'is:dirty ' right:90,18 'leave out' enter", "query=!is:dirty"),
        ("right:90,18 'remove' enter", "query="),
    ]),
    // spec: docs/specs/list.md#12
    Walk("shift selects several, and Enter is for all", &[
        ("down shift-down shift-down shot:05-many", "many='Downloads, dark-paper, gravel'"),
        ("shift-up", "many='Downloads, dark-paper'"),
        ("down", "many= shown=yes"),
        ("shift-down escape", "many= shown=yes"),
        ("cmd-up shift-down enter", "ran='code moon-phase, code Downloads' shown=no"),
        // A range ends at the last item, and has no group in it.
        ("show: cmd-down up shift-up shift-down shift-down shift-down shift-down", "on!'+ Add'"),
        ("fresh: cmd-g wait:0 cmd-up right down right cmd-up", ""),
        ("shift-down shift-down shift-down shift-down shift-down shift-down shift-down", "many!acorn many~tidepool"),
    ]),
    // spec: docs/specs/list.md#12
    Walk("a click selects a range or one more", &[
        ("press:Downloads press-shift:kettle", "many='Downloads, dark-paper, gravel, kettle'"),
        ("press-cmd:lantern", "many='Downloads, gravel, kettle'"),
        ("press-cmd:ferry-times cmd-shift-c", "many~'kettle, islands' did~gravel\n"),
        ("press:Downloads press-cmd:lantern press-cmd:lantern", "many= on=Downloads"),
        ("enter", "ran='code Downloads'"),
    ]),
    // spec: docs/specs/user-data.md#8
    Walk("tags of several keep what each one has", &[
        ("cmd-up shift-down ctrl-t 'both' enter", "tags:acorn/tidepool~', both' tags:downloads=both"),
        ("ctrl-t backspace enter", "tags:acorn/tidepool='maps, lang/rust' tags:downloads="),
    ]),
    // spec: docs/specs/list.md#11
    Walk("owners are groups that unfold", &[
        ("cmd-g", "list.group=true has=acorn"),
        ("want:acorn enter shot:09-groups", "has=tidepool shown=yes ran="),
        ("cmd-g", "has!acorn"),
    ]),
    // spec: docs/specs/list.md#6,14
    Walk("news keeps the selection, and add a source is last", &[
        ("down down cmd-r", "on=lantern"),
        ("cmd-down", "on!'+ Add'"),
        ("down cmd-r", "on='+ Add a source'"),
        ("enter shot:13-add-source", "above=settings section=sources"),
        ("escape 'tide'", "has!'+ Add a source'"),
    ]),
    // spec: docs/specs/search.md#7
    Walk("filters become chips", &[
        ("'#mac !is:remote kett' shot:10-chips", "chips='#mac, !is:remote' on=kettle"),
        ("backspace backspace backspace backspace", "chips='#mac, !is:remote'"),
        ("backspace", "chips=#mac"),
        ("cmd-backspace", "query="),
    ]),
    // spec: docs/specs/search.md#8
    Walk("completions choose with the arrows", &[
        // An unfinished filter does not empty the list.
        ("'#m'", "has=barnacle has=gravel"),
        ("backspace", "on=tidepool options^'#"),
        ("down shot:11-completions", "on=tidepool"),
        ("enter", "query^# shown=yes did="),
        ("cmd-a backspace 'is:' escape", "query=is:"),
        ("escape", "query="),
    ]),
    // spec: docs/specs/search.md#13
    Walk("a search without a match offers ways on", &[
        ("'#web zzqqxx' shot:12-nothing enter", "rows= shown=yes did= hints=create"),
    ]),
    // spec: docs/specs/search.md#12
    Walk("the command search does what it names", &[
        ("'>nothing like it' enter", "ran= shown=yes"),
        ("escape '>row comp' shot:24-commands", "on=Compact"),
        ("enter", "look.density=compact query="),
        ("'>keys' enter shot:25-keys escape", ""),
        // Commands are about the item from before.
        ("'dark-paper' down cmd-shift-p 'hide from' enter", "marks:acorn/lantern/dark-paper='hidden true'"),
    ]),
    // spec: docs/specs/items.md#5,9
    // spec: docs/specs/list.md#9
    Walk("a line has all sides of a piece of work, and inside is what belongs to it", &[
        ("config:'[[sources]]\nplugin = \"work\"' 'lantern' down", "on=dark-paper has!'Plan the paper'"),
        ("", "parts='Fold the paper, feat: paper that glows' title='paper that glows'"),
        ("shot:15-one-line", ""),
        // What the search finds has a line of its own.
        ("cmd-a 'glows' down", "parts='Fold the paper'"),
        ("cmd-a 'dark-paper' down alt-right shot:16-inside", "query= rows~Plan rows~Fold rows~glows"),
        ("alt-right", "toast~'Nothing belongs to'"),
        ("alt-left", "query=dark-paper on=dark-paper"),
        ("alt-right escape", "shown=yes has=dark-paper"),
        ("f2 cmd-a 'my paper' enter", "title='my paper'"),
    ]),
    // spec: docs/specs/search.md#9
    Walk("a view shows what one of its searches finds", &[
        ("config:'[[sources]]\nplugin = \"work\"\n[[views]]\nname = \"Needs me\"\nshow = [\"kind:pull\", \"kind:agent plan\"]'", ""),
        ("'view:needs-me '", "has='feat: paper that glows' has='Plan the paper' has!'Fold the paper'"),
    ]),
    // spec: docs/specs/keys.md#11
    // spec: docs/specs/panel.md#4,5
    Walk("keys go from pane to pane, and escape steps back, then hides", &[
        ("tab shot:22-preview-focus", "pane=preview"),
        ("shift-tab", "pane=list"),
        ("cmd-2", "pane=preview"),
        ("cmd-f 'tide' tab cmd-k escape", "above=nothing pane=preview"),
        ("escape", "pane=list query=tide"),
        ("escape", "query= shown=yes"),
        ("escape", "shown=no"),
    ]),
    // spec: docs/specs/keys.md#3
    Walk("holding a modifier shows its keys, but not that of the hotkey", &[
        ("hold:cmd", "held=yes"),
        ("shot:23-held hold:", "held=no"),
        // A key that was pressed needs no hint, and shift types.
        ("hold:cmd cmd-2 wait:400", "held=no"),
        ("hold: hold:shift", "held=no"),
        // The hotkey itself holds a modifier when the panel comes.
        ("hold:alt show: hold:alt", "held=no"),
        ("hold: hold:alt", "held=yes"),
    ]),
    // spec: docs/specs/panel.md#13,14
    Do("the panel hides at once, and a second key in a hurry counts", at_once),
    // spec: docs/specs/panel.md#3
    Walk("another window hides the panel, but no work", &[
        ("cmd-n blur:", "shown=yes"),
        ("fresh: ctrl-t blur:", "shown=yes"),
        ("fresh: cmd-, blur:", "shown=yes"),
        ("fresh: cmd-k up enter blur:", "shown=yes"),
        ("fresh: start:slow blur:", "shown=yes"),
        ("fresh: cmd-k blur:", "shown=no"),
        ("fresh: config:'[app]\nhide_on_blur = false' blur:", "shown=yes"),
    ]),
    // spec: docs/specs/keys.md#1
    Walk("every control shows the key of the config", &[
        ("", "sign:themes=⌘T"),
        ("config:'\"cmd+t\" = \"off\"\n\"cmd+shift+y\" = \"themes\"'", "sign:themes=⇧⌘Y"),
        ("cmd-t", "above=nothing"),
        ("cmd-shift-y", "above=themes"),
    ]),
    // spec: docs/specs/keys.md#4
    Walk("the footer offers what works", &[
        ("", "hints~actions"),
        ("ctrl-t shot:03-footer-edit", "hints='confirm, back'"),
        ("'harbor' do:confirm", "tags:acorn/tidepool~harbor"),
        ("ctrl-t 'never' do:back", "tags:acorn/tidepool!never shown=yes"),
    ]),
    Do("the keys have names", key_names),
    // spec: docs/specs/list.md#13
    Walk("a click selects, the right one lists", &[
        ("press:lantern", "on=lantern"),
        // The keyboard stays in the search.
        ("'x'", "query=x"),
        ("backspace press-right:lantern", "above=menu on=lantern"),
        ("escape shot:14-hover", ""),
    ]),
    // spec: docs/specs/list.md#13
    Do("only the row under the pointer has buttons", hover_buttons),
    Do("what is open fits into a low window", low_windows),
    // spec: docs/specs/search.md#10,11
    Walk("a thin search asks the sources, and its results stay while the user types", &[
        ("'wha' wait:400", "searched=wha rows~whal-3"),
        // Each letter alone asks nobody.
        ("'l'", "rows~whal-3"),
        ("wait:400", "searched=whal rows~whal-3"),
        ("escape 'whale' wait:400", "rows=whale-song"),
        ("escape", "has!whale-song searched=whale"),
    ]),
    // spec: docs/specs/freshness.md#8
    Walk("asking for changes looks at old checkouts", &[
        // The word alone reaches the sources. An owner or a name beside it would
        // start a search on GitHub, where nothing has changes.
        ("'is:dirty ' wait:400", "searched=is:dirty"),
        ("cmd-a backspace cmd-backspace '@acorn moon is:dirty ' wait:400", "searched=is:dirty"),
        // Two repos of an owner are few, and GitHub knows the others.
        ("cmd-a backspace cmd-backspace '@harbor-labs ' wait:400", "searched=@harbor-labs"),
        ("cmd-a backspace cmd-backspace '@acorn ' wait:400", "searched="),
        // The sources read a filter better than its loose words.
        ("cmd-backspace '@acorn lang:rust \"night sky\"' wait:400", "searched='@acorn lang:rust \"night sky\"'"),
        ("cmd-a backspace cmd-backspace 'ab' wait:400", "searched="),
        ("cmd-a backspace '-@acorn zz' wait:400", "searched="),
    ]),
    // spec: docs/specs/freshness.md#4,5,15
    Walk("a hidden panel searches and loads nothing, and is right when it shows", &[
        ("hide:reset clock:60 show:", "scans=0"),
        ("cmd-r", "scans=1"),
        ("'whale' hide: show:", "searched=whale rows=whale-song"),
        ("hide: show:", "searched="),
        ("hide: search:whal wait:1000", "searched="),
        ("show:", "searched=whal"),
        // One that runs already stops, and starts again.
        ("cmd-a backspace 'whelk'", "running=yes"),
        ("hide:", "running=no"),
        ("show:", "running='no, yes'"),
        ("cmd-a backspace 'whale'", "running='no, no' searched='whelk, whelk, whale'"),
        ("hide:reset show:", "searched= has!whale-song"),
        ("clock:7200 hide: show:", "ages=7200"),
        ("'kettle' clock:18000 hide: show:", "ages=18000 query=kettle"),
    ]),
    // spec: docs/specs/freshness.md#5
    Do("a hidden panel loads no preview", hidden_preview),
];

/// No clock moves in here, so nothing can wait for a timer.
fn at_once(ui: &mut Ui) {
    let toggle = |ui: &mut Ui, times: usize| {
        for _ in 0..times {
            ui.with(|shell, window, cx| shell.request(Request::Toggle, window, cx));
        }
        ui.cx.run_until_parked();
        ui.tell("shown") == "yes"
    };
    ui.text("lantern");
    ui.with(|shell, window, cx| {
        shell.dismiss(true, window, cx);
        assert!(!platform::is_up(), "in the same turn");
    });
    assert_eq!(ui.tell("query"), "", "nothing of it is left for the next time");
    assert!(toggle(ui, 1));
    ui.text("lantern");
    let shown = [2, 3, 2, 1].map(|times| toggle(ui, times));
    assert_eq!(shown, [true, false, false, true], "twice is as before, three times is once");
    assert_eq!(ui.tell("query"), "lantern", "the hotkey keeps the search");
}

fn key_names(ui: &mut Ui) {
    // An own action has its name also when it is not for the selected item.
    ui.keys("config:'\"cmd+u\" = \"polish\"\n[[actions]]\nid = \"polish\"\nlabel = \"Polish the brass\"\nwhen = \"zzqqxx\"\nrun = [\"polish\"]' f1");
    assert_eq!(ui.tell("above"), "keys");
    let keys = ui.with(|shell, _, cx| shell.listed_keys(cx));
    let place = |name: &str| {
        let (_, lines) = keys.iter().find(|(at, _)| *at == name).expect("a group");
        lines.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>()
    };
    let has = |name| place("Everywhere").contains(&name);
    assert_eq!(["Run the tests", "Polish the brass", "test"].map(has), [true, true, false]);
    assert!(place("In the preview").len() > 5);
}

/// Whatever moves: the pointer, the list or the selection.
fn hover_buttons(ui: &mut Ui) {
    // So low that the list has to scroll.
    ui.keys("size:1280,420 cmd-shift-right");
    let at = |x: f32, row: f32| point(px(x), px(40. + ROW * (row + 0.5)));
    // The row that has the pointer, and the end of this one, where the time or
    // the buttons are.
    let see = |ui: &mut Ui, row: f32| {
        let image = ui.image();
        let scale = image.width() / 1280;
        let [x, y, wide, high] = [430, (44. + ROW * row) as u32, 48, 16].map(|side| side * scale);
        let end = image::imageops::crop_imm(&image, x, y, wide, high).to_image().into_raw();
        (ui.with(|shell, _, cx| shell.list.read(cx).hovered), end)
    };
    let [(_, third), (_, fourth)] = [3., 4.].map(|row| see(ui, row));
    ui.mouse(at(200., 3.), None, Modifiers::default());
    assert!(see(ui, 3.).1 != third && see(ui, 4.) == (Some(3), fourth.clone()));
    ui.mouse(at(200., 4.), None, Modifiers::default());
    let on = see(ui, 4.);
    assert!(on.0 == Some(4) && on.1 != fourth && see(ui, 3.).1 == third);
    // The list moves below the pointer, there and back.
    for (by, row) in [(-2., 6), (9., 4)] {
        let (position, delta) = (at(200., 4.), ScrollDelta::Pixels(point(px(0.), px(ROW * by))));
        let window = ui.window;
        ui.cx.simulate_event(window, ScrollEvent { position, delta, ..Default::default() });
        ui.settle();
        assert_eq!(see(ui, 4.).0, Some(row));
    }
    assert_eq!(see(ui, 4.), on);
    // A key hides them, and the selection has none of its own.
    ui.keys("down down");
    assert_eq!(see(ui, 4.), (None, fourth));
    // They work for their row, not for the selected one.
    let name = ui.rows()[4].trim().to_string();
    assert_ne!(ui.tell("on"), name);
    ui.mouse(at(200., 4.), None, Modifiers::default());
    ui.mouse(at(464., 4.), Some(MouseButton::Left), Modifiers::default());
    assert_eq!((ui.tell("above"), ui.tell("on")), ("actions".to_string(), name));
}

/// The last line of a menu, and the editor below the last row.
fn low_windows(ui: &mut Ui) {
    ui.keys("size:480,350");
    for (count, at) in (1..).zip(["8,300", "463,300", "200,54"]) {
        // Up from the first one is the last one.
        ui.keys(&format!("right:{at} up shot:0{count}-context-low"));
        assert_eq!(ui.tell("above"), "menu");
        let (high, menu, last) = ui.with(|shell, window, _| {
            let scroll = &shell.overlay_scroll;
            let last = scroll.bounds_for_item(scroll.children_count() - 1).expect("a row");
            (window.viewport_size().height, scroll.bounds(), last + scroll.offset())
        });
        assert!(last.bottom() <= menu.bottom() && menu.bottom() <= high, "{last:?} in {menu:?}");
        ui.keys("escape");
    }
    ui.keys("size:1280,420 cmd-shift-right cmd-down");
    for edit in ["ctrl-t", "escape cmd-shift-n"] {
        ui.keys(edit);
        let (list, editor) = ui.with(|shell, _, cx| {
            let list = shell.list.read(cx);
            let editor = list.edit_scroll.bounds_for_item(list.at.min(40) + 1).expect("an editor");
            (list.edit_scroll.bounds(), editor + list.edit_scroll.offset())
        });
        assert!(editor.top() >= list.top() && editor.bottom() <= list.bottom(), "{edit}");
    }
}

fn hidden_preview(ui: &mut Ui) {
    // The next session starts at the top, where nobody looks yet.
    ui.keys("'moon-phase' down cmd-a backspace right down");
    ui.tell("viewed");
    ui.with(|shell, window, cx| {
        let down = navgator_core::command::Command::Down;
        shell.list.update(cx, |list, cx| list.command(down, cx));
        shell.dismiss(false, window, cx);
    });
    ui.wait(Duration::from_secs(1));
    ui.walk(&[("", "viewed="), ("show:", "viewed=main")]);
}
