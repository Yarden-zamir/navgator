//! The checks, one for each thing that the user does.

mod actions;
mod forms;
mod keys;
mod look;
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
    ("enter runs the first action and hides", actions::enter),
    ("the action menu filters and runs", actions::menu),
    (
        "the action editor adds, tries, edits, and overrides plugins",
        actions::action_editor_and_plugins,
    ),
    ("a key of the config runs an action", actions::own_key),
    ("an action hands over to another one", actions::hand_over),
    ("a failure says why and offers a fix", actions::failure),
    (
        "a long run shows itself and can go on alone",
        actions::long_run,
    ),
    ("a stopped run says nothing more", actions::stopped),
    ("what cannot be undone asks first", actions::confirm),
    ("copy and open page", actions::copy_and_page),
    ("a shell gets the picked path", actions::pick),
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
    ("a source from a form lands in the config", forms::source),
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
    (
        "settings change the config and keep comments",
        look::settings,
    ),
    ("the width of the list can be dragged", look::drag),
    ("the wide preview and the narrow window", look::one_pane),
];
