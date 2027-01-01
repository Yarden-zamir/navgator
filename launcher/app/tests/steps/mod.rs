//! The checks, one for each thing that the user does.

mod actions;
mod aim;
mod forms;
mod keys;
mod late;
mod look;
mod many;
pub mod popup;
pub mod settings;
mod walk;
mod work;

use crate::Ui;

/// A name and the check itself.
type Step = (&'static str, fn(&mut Ui));

pub const STEPS: &[Step] = &[
    ("the list shows repos, folded", walk::first_look),
    // spec: docs/specs/list.md#4
    ("search a repo, fold it, go to the next", walk::fold_and_go_on),
    // spec: docs/specs/list.md#1
    ("left and right walk the tree", walk::tree),
    // spec: docs/specs/list.md#2
    ("option jumps over what is inside", walk::siblings),
    // spec: docs/specs/list.md#1
    // spec: docs/specs/previews.md#12
    ("right unfolds, then goes into the preview, and left comes back", walk::into_the_preview),
    // spec: docs/specs/keys.md#5,6
    ("letters, copy and enter work in the preview too", walk::from_the_preview),
    // spec: docs/specs/keys.md#9
    ("the right button has a menu for what is under it", walk::menus),
    // spec: docs/specs/list.md#12
    ("shift selects several, and Enter is for all", many::open_all),
    // spec: docs/specs/list.md#12
    ("a click selects a range or one more", many::clicks),
    // spec: docs/specs/user-data.md#8
    ("tags of several keep what each one has", many::tags),
    // spec: docs/specs/actions.md#10
    ("an action that needs a yes asks once for all", many::asks),
    // spec: docs/specs/actions.md#10
    ("what failed for some says for which", many::fails),
    ("what failed before a stop stays, also for one more try", many::fails_in_part),
    // spec: docs/specs/previews.md#4
    ("a tab can be dragged with the mouse", many::drag_a_tab),
    ("a request for a hidden item is not for the first row", aim::no_row),
    ("a command of the search is for the item from before", aim::found_command),
    // spec: docs/specs/actions.md#4
    ("a menu is for the item that it names", aim::menu_keeps_its_item),
    ("a click elsewhere ends an edit", aim::edit_ends),
    ("a range leaves out the groups", many::no_groups),
    ("a range ends at the last item", many::past_the_end),
    ("a search does not change what opens", aim::search_keeps),
    // spec: docs/specs/actions.md#10
    ("many runs can be stopped", many::stop),
    ("the end of many runs leaves work alone", many::leaves_work_alone),
    // spec: docs/specs/actions.md#9
    ("the end of a run leaves a pick alone", aim::pick_is_safe),
    // spec: docs/specs/actions.md#3
    ("an action that changed asks what it asks now", aim::changed_action_asks),
    ("a changed config changes the actions", aim::config_changes_them),
    ("fold all keeps the place", walk::fold_all),
    // spec: docs/specs/list.md#11
    ("owners are groups that unfold", walk::groups),
    // spec: docs/specs/list.md#3
    ("a folded repo opens its last worktree", walk::stands_for),
    // spec: docs/specs/list.md#6
    ("news keeps the selection", walk::news),
    // spec: docs/specs/search.md#7
    ("filters become chips", walk::chips),
    // spec: docs/specs/search.md#8
    ("completions choose with the arrows", walk::completions),
    // spec: docs/specs/search.md#13
    ("a search without a match offers ways on", walk::nothing),
    // spec: docs/specs/search.md#10
    ("a thin search asks the sources", walk::live_search),
    // spec: docs/specs/list.md#14
    ("add a source is last and only without a search", walk::add_row),
    // spec: docs/specs/list.md#13
    ("a click selects, two open, the right one lists", walk::clicks),
    // spec: docs/specs/list.md#13
    ("only the row under the pointer has buttons", walk::hover_buttons),
    // spec: docs/specs/items.md#5
    ("a line has all sides of a piece of work", work::one_line),
    // spec: docs/specs/list.md#9
    ("inside of an item is all that belongs to it", work::inside),
    // spec: docs/specs/previews.md#7
    ("an item in a preview is as real as one in the list", work::in_a_preview),
    // spec: docs/specs/actions.md#2
    ("what has no folder gets one first", work::gets_a_folder),
    // spec: docs/specs/search.md#9
    ("a view shows what one of its searches finds", work::views),
    // spec: docs/specs/shortcuts.md#3,4
    ("a key from every app runs an action without the panel", work::shortcuts),
    // spec: docs/specs/shortcuts.md#2
    ("a key from every app shows a search, and hides it again", work::searches),
    // spec: docs/specs/items.md#9
    ("a worktree has the title of its pull request", work::titles),
    // spec: docs/specs/settings.md#10,11
    ("a preset turns plugins on and off, and back", work::presets),
    // spec: docs/specs/actions.md#1,8
    // spec: docs/specs/panel.md#4
    ("enter runs the first action and hides", actions::enter),
    // spec: docs/specs/actions.md#1
    ("the action menu filters and runs", actions::menu),
    (
        "the action editor adds, tries and edits, and the menu hides and moves",
        actions::action_editor,
    ),
    ("an own action can be edited while it is hidden", actions::edits_a_hidden_one),
    ("both action editors change one thing and keep the rest", actions::editors_keep_the_rest),
    ("down goes past the suggestions, and tab to the next field", forms::past_the_suggestions),
    ("a key of the config runs an action", actions::own_key),
    // spec: docs/specs/actions.md#6
    ("an action hands over to another one", actions::hand_over),
    // spec: docs/specs/actions.md#4
    ("a yes is for the item that failed", actions::fix_belongs),
    // spec: docs/specs/actions.md#7
    ("a stopped run says only what was done", late::stopped),
    // spec: docs/specs/panel.md#8
    ("quit stops the runs and waits for them, but not for ever", late::quit),
    // spec: docs/specs/actions.md#11
    ("actions that come late take no place away", aim::late_actions),
    // spec: docs/specs/actions.md#13
    ("an open editor holds up nothing", late::open_editor),
    // spec: docs/specs/previews.md#8
    ("a link leads to its item", late::link),
    // spec: docs/specs/list.md#7
    ("Enter waits for what is on its way", late::on_its_way),
    // spec: docs/specs/actions.md#9
    ("the end of a run is only a message once the user went on", late::ends),
    ("a late step asks before it opens", late::goes_on),
    // spec: docs/specs/panel.md#12
    ("a failure in the back waits for the panel", late::hidden),
    // spec: docs/specs/search.md#11
    ("live results stay while the user types", late::live_search),
    // spec: docs/specs/freshness.md#8
    ("asking for changes looks at old checkouts", late::asks_the_sources),
    // spec: docs/specs/freshness.md#5
    ("a hidden panel searches nothing", late::hidden_search),
    // spec: docs/specs/freshness.md#4
    ("showing the panel starts no scan", late::show),
    // spec: docs/specs/freshness.md#5
    ("a hidden panel loads nothing", late::hidden_preview),
    // spec: docs/specs/freshness.md#15
    ("the ages are right when the panel shows", late::ages),
    ("a badge and its time belong together", late::badge),
    // spec: docs/specs/keys.md#4
    ("the footer offers what works", late::footer),
    ("the keys have names", late::key_names),
    ("a fix can run a command of the app", actions::app_fix),
    ("the settings cover the preview", late::settings_cover),
    // spec: docs/specs/actions.md#12
    ("a failure says why and offers a fix", actions::failure),
    // spec: docs/specs/actions.md#3
    // spec: docs/specs/keys.md#13
    ("what cannot be undone asks first", actions::confirm),
    // spec: docs/specs/actions.md#3
    ("a form asks its question too, and keeps its values", actions::form_and_question),
    // spec: docs/specs/actions.md#3,9
    ("a late question waits for the user", actions::late_question),
    // spec: docs/specs/keys.md#5
    ("copy and open page", actions::copy_and_page),
    // spec: docs/specs/panel.md#7
    ("a shell gets the picked path", actions::pick),
    // spec: docs/specs/panel.md#7
    ("a shell gets the path of what it made", actions::make),
    ("open from the shell", actions::open_from_outside),
    // spec: docs/specs/freshness.md#2
    ("a broken source shows in the footer", actions::trouble),
    // spec: docs/specs/forms.md#1
    ("a form checks, suggests and keeps its values", forms::action_form),
    // spec: docs/specs/forms.md#5
    ("the create sheet understands input and Tab keeps text", forms::smart_input),
    // spec: docs/specs/forms.md#4
    ("fields come and go with a choice, and each kind keeps them", forms::dependent_field),
    // spec: docs/specs/keys.md#14,15
    // spec: docs/specs/forms.md#10
    ("a key means the same on the page and in a form", settings::one_meaning),
    // spec: docs/specs/keys.md#1,15
    ("every button of a dialog and a menu has a way by keyboard", forms::every_button),
    // spec: docs/specs/settings.md#24
    ("a setting says what it does, and how once it counts", settings::says_how),
    // spec: docs/specs/forms.md#12
    ("a search is picked, and its text says the same", settings::picks_a_search),
    // spec: docs/specs/forms.md#9
    ("each field shows that it has the keyboard", forms::shows_the_keyboard),
    // spec: docs/specs/forms.md#3
    ("a late failure brings the form back", forms::slow_failure),
    // spec: docs/specs/user-data.md#8
    ("tags, notes and names save", forms::marks),
    ("tags and notes open below their row", forms::below_the_row),
    ("a failed inline save keeps the text", forms::failed_save),
    ("a hidden item leaves the list", forms::hide),
    // spec: docs/specs/keys.md#11
    // spec: docs/specs/previews.md#12
    ("tab and command digits move the keyboard", keys::panes),
    // spec: docs/specs/panel.md#4,5
    ("escape steps back, then hides", keys::escape),
    // spec: docs/specs/keys.md#3
    ("holding a modifier shows its keys, but not that of the hotkey", keys::hold),
    // spec: docs/specs/panel.md#13,14
    ("the panel hides at once, and a second key in a hurry counts", keys::at_once),
    // spec: docs/specs/panel.md#3
    ("another window hides the panel, but no work", keys::blur),
    // spec: docs/specs/keys.md#1
    ("every control shows the key of the config", keys::from_config),
    // spec: docs/specs/search.md#12
    ("the command search does what it names", keys::commands),
    // spec: docs/specs/look.md#5
    ("zoom goes in steps and stays", look::zoom),
    // spec: docs/specs/look.md#4
    ("themes show at once, cancel and save", look::themes),
    // spec: docs/specs/look.md#8
    ("the eyes follow the work, and the mouse after a click", look::eyes),
    // spec: docs/specs/look.md#6
    ("the width of the list can be dragged", look::drag),
    // spec: docs/specs/look.md#6
    ("the wide preview and the narrow window", look::one_pane),
    // spec: docs/specs/popup.md#2,9
    ("a popup counts, waits and goes", popup::comes_and_goes),
    // spec: docs/specs/popup.md#4,15
    ("a popup over the panel changes nothing else", popup::over_the_panel),
    // spec: docs/specs/popup.md#14
    // spec: docs/specs/forms.md#11
    ("the settings of a popup show at once", popup::tries),
    // spec: docs/specs/settings.md#20
    ("the form of a plugin loses nothing, however it goes", popup::keeps),
    // spec: docs/specs/actions.md#15
    // spec: docs/specs/keys-on-screen.md#10
    ("a command turns the keys on the screen on, and undo takes it back", popup::turns_on),
    // spec: docs/specs/settings.md#6
    ("settings lie beside the list", settings::beside),
    // spec: docs/specs/settings.md#5,6
    ("a change shows at once and can be undone", settings::undo),
    // spec: docs/specs/settings.md#8,15
    ("the search finds settings of every section", settings::search),
    ("sources turn off, change and go", settings::sources),
    // spec: docs/specs/settings.md#7
    ("a new source shows what it finds first", settings::new_source),
    // spec: docs/specs/settings.md#7
    ("rules count what they change", settings::rules),
    ("a suggested rule is one click", settings::suggested_rule),
    // spec: docs/specs/list.md#8
    ("a hidden item says why and can stay", settings::hidden),
    ("own actions and previews are forms", settings::own),
    // spec: docs/specs/keys.md#7
    ("a key moves after a look at both sides", settings::keys),
    ("a key finds what it does", settings::find_key),
    // spec: docs/specs/settings.md#13
    ("a long section folds", settings::folds),
    // spec: docs/specs/keys.md#12
    ("a key is found, changed and reset by keyboard", settings::keys_by_keyboard),
    // spec: docs/specs/settings.md#8
    ("every key of the config has a row", settings::every_key),
    ("the layout and the lines of a worktree are settings", settings::layout_and_lines),
    // spec: docs/specs/settings.md#18
    ("a form removes its entry by keyboard", settings::remove_in_the_form),
    // spec: docs/specs/settings.md#16,17
    ("every button of a row has a way by keyboard", settings::by_keyboard),
    // spec: docs/specs/keys.md#12
    ("the shortcuts are on the keys page", settings::shortcuts),
    // spec: docs/specs/settings.md#14
    ("the settings wait for no plugin and no count", settings::waits_for_nothing),
    ("the key from everywhere is recorded", settings::hotkey),
    // spec: docs/specs/look.md#3
    ("a theme of the user is a file", settings::theme_files),
    // spec: docs/specs/plugins.md#3
    // spec: docs/specs/settings.md#20
    ("plugins say what they bring and what is wrong", settings::plugins),
    // spec: docs/specs/settings.md#21
    ("a plugin shows its keys, on and off", settings::keys_of_a_plugin),
    // spec: docs/specs/settings.md#22
    ("everything opens in its file, at its line", settings::in_its_file),
    // spec: docs/specs/settings.md#23
    ("what is not saved waits in its form", settings::drafts),
    // spec: docs/specs/list.md#14
    ("Enter adds the first source", settings::first_source),
    // spec: docs/specs/user-data.md#1
    ("cache and login", settings::app),
    ("the mouse does what the keys do", settings::mouse),
    ("a menu fits into a low window", walk::low_menu),
    ("an editor below the last row is in sight", walk::low_editor),
    ("a low window shows the open section", settings::low_sidebar),
    // spec: docs/specs/settings.md#3
    ("a default leaves no value", settings::defaults_go),
    // spec: docs/specs/settings.md#4
    ("a change is for the entry that the user saw", settings::same_entry),
    // spec: docs/specs/settings.md#4
    ("a lost entry changes nothing", settings::lost_entry),
    ("a move past another entry than the user saw is none", settings::another_order),
    ("a new key keeps the others", settings::keys_of_others),
    ("a key counts under both its names", settings::both_names_of_a_key),
    ("a menu key says when the settings win", settings::menu_key_in_the_settings),
    // spec: docs/specs/keys.md#4
    ("the hints of a form are true", settings::hints_of_a_form),
];
