//! The checks, one for each thing that the user does.

mod actions;
mod aim;
mod forms;
mod keys;
mod late;
mod look;
mod many;
pub mod settings;
mod walk;

use crate::Ui;

/// A name and the check itself.
type Step = (&'static str, fn(&mut Ui));

pub const STEPS: &[Step] = &[
    ("the list shows repos, folded", walk::first_look),
    (
        "search a repo, fold it, go to the next",
        walk::fold_and_go_on,
    ),
    ("left and right walk the tree", walk::tree),
    ("option jumps over what is inside", walk::siblings),
    (
        "right unfolds, then goes into the preview, and left comes back",
        walk::into_the_preview,
    ),
    (
        "letters, copy and enter work in the preview too",
        walk::from_the_preview,
    ),
    (
        "the right button has a menu for what is under it",
        walk::menus,
    ),
    (
        "shift selects several, and Enter is for all",
        many::open_all,
    ),
    ("a click selects a range or one more", many::clicks),
    ("tags of several keep what each one has", many::tags),
    ("an action that needs a yes asks once for all", many::asks),
    ("what failed for some says for which", many::fails),
    ("a tab can be dragged with the mouse", many::drag_a_tab),
    (
        "a request for a hidden item is not for the first row",
        aim::no_row,
    ),
    (
        "a command of the search is for the item from before",
        aim::found_command,
    ),
    ("the one that is left is the selected one", aim::one_is_left),
    ("a click elsewhere ends an edit", aim::edit_ends),
    ("a range leaves out the groups", aim::no_groups),
    ("a range ends at the last item", aim::past_the_end),
    ("a search does not change what opens", aim::search_keeps),
    ("many runs can be stopped", aim::stop),
    (
        "the end of many runs leaves work alone",
        aim::batch_leaves_work_alone,
    ),
    ("the end of a run leaves a pick alone", aim::pick_is_safe),
    (
        "an action that changed asks what it asks now",
        aim::changed_action_asks,
    ),
    ("late actions come into a search too", aim::late_choices),
    (
        "a changed config changes the actions",
        aim::config_changes_them,
    ),
    ("fold all keeps the place", walk::fold_all),
    ("owners are groups that unfold", walk::groups),
    ("a folded repo opens its last worktree", walk::stands_for),
    ("news keeps the selection", walk::news),
    ("filters become chips", walk::chips),
    ("completions choose with the arrows", walk::completions),
    ("a search without a match offers ways on", walk::nothing),
    ("a thin search asks the sources", walk::live_search),
    (
        "add a source is last and only without a search",
        walk::add_row,
    ),
    (
        "a click selects, two open, the right one lists",
        walk::clicks,
    ),
    (
        "only the row under the pointer has buttons",
        walk::hover_buttons,
    ),
    ("enter runs the first action and hides", actions::enter),
    ("the action menu filters and runs", actions::menu),
    (
        "the action editor adds, tries, edits, and overrides plugins",
        actions::action_editor_and_plugins,
    ),
    (
        "both action editors change one thing and keep the rest",
        actions::editors_keep_the_rest,
    ),
    (
        "down goes past the suggestions, tab through the kinds",
        forms::past_the_suggestions,
    ),
    (
        "each kind keeps what the user said",
        forms::a_kind_remembers,
    ),
    ("a key of the config runs an action", actions::own_key),
    ("an action hands over to another one", actions::hand_over),
    ("a yes is for the item that failed", actions::fix_belongs),
    ("a fix from a message too", actions::fix_from_message),
    (
        "a stop that came too late shows the result",
        late::stopped_too_late,
    ),
    ("quit stops the runs and waits for them", late::quit),
    ("quit does not wait for ever", late::quit_anyway),
    (
        "actions that come late take no place away",
        late::more_actions,
    ),
    ("an open editor holds up nothing", late::open_editor),
    ("a new worktree is what Enter opens", late::new_worktree),
    ("a link leads to its item", late::link),
    ("Enter waits for what is on its way", late::on_its_way),
    ("a late result leaves the search alone", late::selects),
    ("a late end does not hide the panel", late::dismisses),
    ("a late failure takes no key", late::fails),
    ("a late step asks before it opens", late::goes_on),
    ("a failure in the back waits for the panel", late::hidden),
    ("live results stay while the user types", late::live_search),
    ("asking for changes looks at old checkouts", late::changes),
    ("a hidden panel searches nothing", late::hidden_search),
    ("showing the panel starts no scan", late::show),
    ("a hidden panel loads nothing", late::hidden_preview),
    ("a badge and its time belong together", late::badge),
    ("the footer offers what works", late::footer),
    ("the keys have names", late::key_names),
    ("a fix can run a command of the app", late::app_fix),
    ("the settings cover the preview", late::settings_cover),
    ("a failure says why and offers a fix", actions::failure),
    (
        "a long run shows itself and can go on alone",
        actions::long_run,
    ),
    ("a stopped run says nothing more", actions::stopped),
    ("what cannot be undone asks first", actions::confirm),
    ("copy and open page", actions::copy_and_page),
    ("a shell gets the picked path", actions::pick),
    ("a shell gets the path of what it made", actions::make),
    ("open from the shell", actions::open_from_outside),
    ("a broken source shows in the footer", actions::trouble),
    (
        "a form checks, suggests and keeps its values",
        forms::action_form,
    ),
    (
        "the create sheet understands input and Tab keeps text",
        forms::create_smart_and_tab,
    ),
    ("fields come and go with a choice", forms::dependent_field),
    ("tags, notes and names save", forms::marks),
    (
        "inline tags and note open under first, middle, last, and nested rows",
        forms::inline_under_row_positions,
    ),
    (
        "a failed inline save keeps the text",
        forms::inline_edit_failed_save,
    ),
    ("a hidden item leaves the list", forms::hide),
    ("tab and command digits move the keyboard", keys::panes),
    ("escape steps back, then hides", keys::escape),
    ("holding a modifier shows its keys", keys::held),
    (
        "the hotkey's own modifier shows nothing",
        keys::held_at_show,
    ),
    (
        "every control shows the key of the config",
        keys::from_config,
    ),
    ("the command search does what it names", keys::commands),
    ("zoom goes in steps and stays", look::zoom),
    ("themes show at once, cancel and save", look::themes),
    ("the width of the list can be dragged", look::drag),
    ("the wide preview and the narrow window", look::one_pane),
    ("settings lie beside the list", settings::beside),
    ("a change shows at once and can be undone", settings::undo),
    (
        "the search finds settings of every section",
        settings::search,
    ),
    ("sources turn off, change and go", settings::sources),
    (
        "a new source shows what it finds first",
        settings::new_source,
    ),
    ("rules count what they change", settings::rules),
    ("a suggested rule is one click", settings::suggested_rule),
    ("a hidden item says why and can stay", settings::hidden),
    ("own actions and previews are forms", settings::own),
    ("a key moves after a look at both sides", settings::keys),
    ("a key finds what it does", settings::find_key),
    ("the key from everywhere is recorded", settings::hotkey),
    ("a theme of the user is a file", settings::theme_files),
    (
        "plugins say what they bring and what is wrong",
        settings::plugins,
    ),
    ("Enter adds the first source", settings::first_source),
    ("cache and login", settings::app),
    ("the mouse does what the keys do", settings::mouse),
    ("a narrow window shows the settings alone", settings::narrow),
    ("a menu fits into a low window", walk::low_menu),
    ("a low window shows the open section", settings::low_sidebar),
    ("a default leaves no value", settings::defaults_go),
    ("a form saves the entry it opened", settings::same_entry),
    ("a lost entry changes nothing", settings::lost_entry),
    ("a moved entry is found", settings::moved_entry),
    (
        "a move after a deletion says why",
        settings::move_after_a_deletion,
    ),
    ("a new key keeps the others", settings::keys_of_others),
    (
        "undo leaves the rest of a new section",
        settings::undo_in_a_new_section,
    ),
    (
        "a key counts under both its names",
        settings::both_names_of_a_key,
    ),
    (
        "a menu key says when the settings win",
        settings::menu_key_in_the_settings,
    ),
    ("the hints of a form are true", settings::hints_of_a_form),
];
