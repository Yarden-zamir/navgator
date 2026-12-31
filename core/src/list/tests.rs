use super::*;
use crate::{
    catalog::{build, Mark, Marks},
    config::Rule,
    item::{Item, Tier},
    memory::NOW,
};

fn item(kind: &str, name: &str, parent: &str, changed: i64) -> Item {
    let mut item = Item::new(ItemId::new(name), kind, name);
    item.parent = Some(ItemId::new(parent));
    item.changed = Some(changed);
    item
}

/// A group with three repos, one with worktrees, and a repo on the web.
fn acorn() -> Vec<Item> {
    let mut items = vec![
        item(kind::GROUP, "acorn", "", 0),
        item(kind::REPO, "tidepool", "acorn", 1_000),
        item(kind::WORKTREE, "main", "tidepool", 5_000),
        item(kind::WORKTREE, "moon-phase", "tidepool", 9_000),
        item(kind::WORKTREE, "dst-offset", "tidepool", 500),
        item(kind::REPO, "tidepool-docs", "acorn", 2_000),
        item(kind::REPO, "lantern", "acorn", 7_000),
        item(kind::REPO, "barnacle", "", 9_500),
        item(kind::WORKTREE, "kelp", "lantern", 100),
    ];
    items[1].tags = vec!["maps".to_string()];
    items[7].tier = Tier::Mine;
    items
}

fn asking(text: &str) -> Ask {
    Ask { text: text.to_string(), now: 10_000, ..Ask::default() }
}

fn hide(name: &str, hidden: bool) -> (ItemId, Mark) {
    (ItemId::new(name), Mark { hidden: Some(hidden), ..Mark::default() })
}

/// The rows as a person sees them. `<` names the child that a folded row stands
/// for.
fn draw(catalog: &Catalog, ask: &Ask) -> Vec<String> {
    let name = |at: usize| &catalog.entries[at].item.name;
    let rows = View::of(catalog, ask).rows.into_iter().map(|row| match row {
        Row::Item(row) => {
            let because = row.because.map(|at| format!(" < {}", name(at)));
            format!("{}{}{}", "  ".repeat(row.depth), name(row.entry), because.unwrap_or_default())
        }
        Row::More { hidden, depth, .. } => format!("{}+{hidden}", "  ".repeat(depth)),
        Row::Title(title) => format!("{title}?"),
    });
    rows.collect()
}

fn catalog(items: &[Item], marks: &Marks) -> Catalog {
    build(items.iter().map(|item| ("code", item)), marks, &[], 10_000)
}

// spec: docs/specs/items.md#1
#[test]
fn search_a_repo_fold_it_and_go_to_the_next_one() {
    let catalog = catalog(&acorn(), &Marks::new());
    let folded = ["tidepool < moon-phase", "lantern", "tidepool-docs", "barnacle"];
    assert_eq!(draw(&catalog, &asking("")), folded, "the near ones first, then the latest");

    let mut ask = asking("tidepool");
    let open = ["tidepool < moon-phase", "  moon-phase", "  main", "  dst-offset", "tidepool-docs"];
    assert_eq!(draw(&catalog, &ask), open);
    let view = View::of(&catalog, &ask);
    assert!(matches!(&view.rows[0], Row::Item(row) if row.hits[0] == (0..8)));
    assert_eq!((view.next_sibling(0), view.prev_sibling(4)), (Some(4), Some(0)));
    assert_eq!((view.parent_row(2), view.parent_row(0)), (Some(0), None));
    let trees = View::of(&catalog, &asking("kind:worktree"));
    assert_eq!((trees.next_sibling(3), trees.prev_sibling(5)), (None, None), "another parent");
    ask.open.insert(ItemId::new("tidepool"), false);
    assert_eq!(draw(&catalog, &ask), ["tidepool < moon-phase", "tidepool-docs"]);
}

// spec: docs/specs/list.md#4
#[test]
fn a_parent_shows_what_fits_and_offers_the_rest() {
    let catalog = catalog(&acorn(), &Marks::new());
    let mut ask = asking("moon");
    assert_eq!(draw(&catalog, &ask), ["tidepool < moon-phase", "  moon-phase", "  +2"]);
    ask.all.insert(ItemId::new("tidepool"));
    let all = ["tidepool < moon-phase", "  moon-phase", "  main", "  dst-offset"];
    assert_eq!(draw(&catalog, &ask), all);
}

// spec: docs/specs/search.md#6
#[test]
fn a_typo_finds_what_it_is_close_to() {
    let catalog = catalog(&acorn(), &Marks::new());
    // One word may be right.
    for text in ["tdiepool", "acorn tdiepool"] {
        let rows = draw(&catalog, &asking(text));
        assert_eq!((rows[0].as_str(), &rows[1][..8]), ("Did you mean?", "tidepool"), "{text}");
    }
    assert!(draw(&catalog, &asking("tdiepool #web")).is_empty(), "a filter is no typo");
}

#[test]
fn rules_and_groups_change_the_order() {
    let boost = Rule { when: "docs".to_string(), boost: Some(5), ..Rule::default() };
    let items = acorn();
    let catalog = build(items.iter().map(|item| ("code", item)), &Marks::new(), &[boost], 10_000);
    assert_eq!(draw(&catalog, &asking(""))[0], "tidepool-docs");
    let mut ask = asking("");
    ask.sort = Sort::Name;
    assert_eq!(draw(&catalog, &ask)[1], "lantern");
    ask.group = true;
    assert_eq!(draw(&catalog, &ask), ["acorn < tidepool", "barnacle"]);
}

// spec: docs/specs/list.md#11
#[test]
fn without_groups_every_repo_is_on_the_first_level() {
    let group = |name, parent| item(kind::GROUP, name, parent, 0);
    let items = [group("company", ""), group("team", "company"), item("repo", "reef", "team", 0)];
    assert_eq!(draw(&catalog(&items, &Marks::new()), &asking("")), ["reef"]);
}

// spec: docs/specs/list.md#5
#[test]
fn a_repo_does_not_bury_the_list_below_its_worktrees() {
    let mut repo = item("repo", "kitchen", "", 0);
    repo.path = Some("/c/kitchen".to_string());
    let mut items = vec![repo, item("repo", "old-kitchen", "", 0)];
    items.extend((0..10).map(|at| {
        let mut tree = item("worktree", &format!("tree-{at}"), "kitchen", 0);
        tree.path = Some(format!("/c/kitchen/tree-{at}"));
        tree
    }));
    let catalog = catalog(&items, &Marks::new());
    let mut ask = asking("kitchen");
    assert_eq!(View::of(&catalog, &ask).found, 2, "worktrees only come along");
    let rows = draw(&catalog, &ask);
    assert_eq!((rows.len(), rows[1 + ALONG].as_str()), (1 + ALONG + 1 + 1, "  +5"));
    ask.all.insert(ItemId::new("kitchen"));
    assert_eq!(draw(&catalog, &ask).len(), 1 + 10 + 1);
    // A word of its own makes a worktree fit, also beside one of the repo.
    for text in ["kitchen tree-3", "tree-3"] {
        assert_eq!(draw(&catalog, &asking(text)), ["kitchen", "  tree-3", "  +9"], "{text}");
    }
}

// spec: docs/specs/list.md#8
#[test]
fn what_is_below_something_hidden_goes_with_it() {
    let items = acorn();
    let mut marks = Marks::from([hide("tidepool", true)]);
    let hidden = catalog(&items, &marks);
    assert_eq!(draw(&hidden, &asking("")), ["lantern", "tidepool-docs", "barnacle"]);
    assert_eq!(draw(&hidden, &asking("moon"))[1], "  moon-phase", "a search finds it");
    let why = why_hidden(&hidden, &ItemId::new("main"), &marks, &[], 0);
    assert_eq!(why, Some(HiddenReason::Below("tidepool".to_string())));
    marks.extend([hide("main", false)]);
    let mut ask = asking("");
    ask.open.insert(ItemId::new("tidepool"), true);
    let rows = draw(&catalog(&items, &marks), &ask);
    assert!(rows.contains(&"  main".to_string()), "one stays by choice: {rows:?}");
    assert!(!rows.contains(&"  moon-phase".to_string()));
}

// spec: docs/specs/list.md#3
#[test]
fn a_hidden_child_never_stands_for_its_repo() {
    let items = &acorn()[1..5];
    let row = |hidden: &[&str], text: &str| {
        let marks = hidden.iter().map(|name| hide(name, true)).collect();
        let catalog = catalog(items, &marks);
        let Row::Item(row) = View::of(&catalog, &asking(text)).rows.remove(0) else {
            panic!("no item");
        };
        (row.open, draw(&catalog, &asking(text)).remove(0))
    };
    let folded = |name: &str| (Some(false), format!("tidepool < {name}"));
    assert_eq!(row(&[], ""), folded("moon-phase"));
    assert_eq!(row(&["moon-phase"], ""), folded("main"));
    let marks = [hide("moon-phase", true)].into();
    let rest = ["tidepool < main", "  main", "  dst-offset"];
    assert_eq!(draw(&catalog(&items[..4], &marks), &asking("tidepool")), rest);
    let all = ["moon-phase", "main", "dst-offset"];
    assert_eq!(row(&all, ""), (None, "tidepool".to_string()), "nothing to unfold");
    assert_eq!(row(&all, "tidepool").0, Some(true), "a search can still show them");
}

/// Apps on a shelf, clips on another, beside a repo.
fn shelves() -> Catalog {
    let mut items = Vec::new();
    for (shelf, word, names) in [
        ("Apps", kind::APP, ["Tide", "Moon"]),
        ("Clipboard", kind::CLIP, ["zebra", "tide at noon"]),
    ] {
        let id = ItemId::new(shelf);
        items.push(Item::new(id.clone(), kind::SHELF, shelf));
        for (at, name) in names.into_iter().enumerate() {
            let mut item = Item::new(ItemId::new(format!("{shelf}:{name}")), word, name);
            item.parent = Some(id.clone());
            item.changed = Some(NOW - at as i64);
            items.push(item);
        }
    }
    items.push(Item::new(ItemId::path("/a/acorn"), kind::REPO, "acorn"));
    let named = |item: &Item| {
        let clip = item.id.as_str().starts_with("Clip");
        if clip {
            "clips"
        } else {
            "code"
        }
    };
    let items = items.iter().map(|item| (named(item), item));
    build(items, &Marks::new(), &[], NOW)
}

fn shown(catalog: &Catalog, ask: &Ask) -> Vec<(usize, String)> {
    let view = View::of(catalog, ask);
    let rows = view.rows.iter().filter_map(|row| match row {
        Row::Item(row) => Some((row.depth, catalog.entries[row.entry].item.name.clone())),
        _ => None,
    });
    rows.collect()
}

// spec: docs/specs/list.md#10
#[test]
fn a_shelf_waits_at_the_top_and_steps_aside_for_a_search() {
    let catalog = shelves();
    let mut ask = Ask { sort: Sort::Name, now: NOW, ..Ask::default() };
    let names = |ask: &Ask| {
        let rows = shown(&catalog, ask).into_iter();
        rows.map(|(depth, name)| format!("{depth} {name}")).collect::<Vec<_>>()
    };
    assert_eq!(names(&ask), ["0 Apps", "0 Clipboard", "0 acorn"]);
    ask.open.insert(ItemId::new("Clipboard"), true);
    assert_eq!(
        names(&ask),
        ["0 Apps", "0 Clipboard", "1 zebra", "1 tide at noon", "0 acorn"],
        "the newest copy first, whatever the order of the list"
    );
    ask.open.clear();
    ask.text = "tide".to_string();
    assert_eq!(names(&ask), ["0 Tide", "0 tide at noon"]);
    ask.text = "in:clips".to_string();
    assert_eq!(names(&ask), ["0 zebra", "0 tide at noon"]);
    ask.text = "clipboard".to_string();
    assert_eq!(names(&ask)[0], "0 Clipboard", "the shelf has a name too");
}

/// A repo with worktrees, and what else there is about the work in them.
fn works() -> Catalog {
    let repo = |name: &str| Item {
        same_as: vec![format!("git:{name}")],
        path: Some(format!("/c/{name}")),
        ..Item::new(ItemId::path(&format!("/c/{name}")), kind::REPO, name)
    };
    let tree = |name: &str| Item {
        parent: Some(ItemId::path("/c/tide")),
        same_as: vec![format!("branch:tide#{name}")],
        path: Some(format!("/c/tide/{name}")),
        ..Item::new(ItemId::path(&format!("/c/tide/{name}")), kind::WORKTREE, name)
    };
    let pull = |number: u32, name: &str, branch: &str| Item {
        on: vec![format!("branch:tide#{branch}"), "git:tide".to_string()],
        part: true,
        ..Item::new(ItemId::new(format!("pull:{number}")), "pull", name)
    };
    let agent = Item {
        on: vec!["path:/c/tide/moon/src/deep".to_string()],
        part: true,
        ..Item::new(ItemId::new("agent:1"), "agent", "Fix the tests")
    };
    let issue = Item {
        on: vec!["git:tide".to_string()],
        links: vec!["pull:1".to_string()],
        aside: true,
        ..Item::new(ItemId::new("issue:9"), "issue", "Moon is upside down")
    };
    let items = [
        repo("tide"),
        tree("moon"),
        tree("clock"),
        pull(1, "Show the moon phase", "moon"),
        pull(2, "Read the clock", "clock"),
        pull(3, "Read it twice", "clock"),
        pull(4, "From elsewhere", "gone"),
        agent,
        issue,
        Item { on: vec!["git:far".to_string()], ..pull(5, "Of a repo that is not here", "x") },
    ];
    build(items.iter().map(|item| ("all", item)), &Marks::new(), &[], NOW)
}

/// Each row as `depth name [parts]`.
fn lines(catalog: &Catalog, ask: &Ask) -> Vec<String> {
    let name = |at: usize| catalog.entries[at].item.name.clone();
    let rows = View::of(catalog, ask).rows.into_iter().filter_map(|row| match row {
        Row::Item(row) => {
            let parts = row.parts.iter().map(|&at| name(at)).collect::<Vec<_>>();
            Some(format!("{} {} {parts:?}", row.depth, name(row.entry)))
        }
        _ => None,
    });
    rows.collect()
}

// spec: docs/specs/items.md#4,5,6,7
#[test]
fn one_line_for_each_piece_of_work() {
    let catalog = works();
    let mut ask = Ask { sort: Sort::Name, now: NOW, ..Ask::default() };
    ask.open.insert(ItemId::path("/c/tide"), true);
    ask.open.insert(ItemId::path("/c/tide/clock"), true);
    let all = [
        "0 tide [\"From elsewhere\"]",
        "1 clock []",
        "2 Read it twice []",
        "2 Read the clock []",
        "1 moon [\"Fix the tests\", \"Show the moon phase\"]",
    ];
    assert_eq!(lines(&catalog, &ask), all, "two of a kind do not fit on one line");
    let View { rows, .. } = View::of(&catalog, &ask);
    let Row::Item(tide) = &rows[0] else { panic!("the repo comes first") };
    assert_eq!(tide.children, (2, 2), "the issue waits inside, the pull request is on the line");

    let found = Ask { text: "not here".to_string(), now: NOW, ..Ask::default() };
    assert_eq!(lines(&catalog, &found), ["0 Of a repo that is not here []"], "a search has it");

    ask.split = true;
    assert!(lines(&catalog, &ask).contains(&"0 tide []".to_string()));
    assert!(lines(&catalog, &ask).contains(&"1 From elsewhere []".to_string()));

    // What the search finds has a line of its own; the rest stays.
    let ask = Ask { text: "phase".to_string(), now: NOW, ..Ask::default() };
    let found =
        ["0 tide [\"From elsewhere\"]", "1 moon [\"Fix the tests\"]", "2 Show the moon phase []"];
    assert_eq!(lines(&catalog, &ask), found);
    let ask = Ask { text: "upside".to_string(), now: NOW, ..Ask::default() };
    assert_eq!(lines(&catalog, &ask).last().map(String::as_str), Some("1 Moon is upside down []"));
}

// spec: docs/specs/items.md#4
// spec: docs/specs/list.md#9
#[test]
fn inside_of_an_item_is_all_that_belongs_to_it() {
    let catalog = works();
    let inside = |id: ItemId, text: &str| {
        let text = text.to_string();
        let ask = Ask { inside: Some(id), text, sort: Sort::Name, now: NOW, ..Ask::default() };
        lines(&catalog, &ask)
    };
    let moon = inside(ItemId::path("/c/tide/moon"), "");
    assert_eq!(moon, ["0 Fix the tests []", "0 Show the moon phase []"]);
    let tide = inside(ItemId::path("/c/tide"), "");
    assert!(tide.contains(&"0 Moon is upside down []".to_string()), "{tide:?}");
    assert_eq!(inside(ItemId::path("/c/tide/moon"), "clock"), Vec::<String>::new());
    let linked = inside(ItemId::new("pull:1"), "");
    assert_eq!(linked, ["0 Moon is upside down []"], "a link goes both ways");
}

// spec: docs/specs/search.md#9
#[test]
fn a_view_finds_what_one_of_its_searches_finds() {
    let catalog = works();
    let searches = ["kind:agent", "kind:pull phase"].map(Query::parse);
    let views = HashMap::from([("needs-me".to_string(), searches.to_vec())]);
    let mut ask = asking("view:needs-me");
    ask.views = views;
    assert_eq!(View::of(&catalog, &ask).found, 2);
    ask.text = "view:needs-me tests".to_string();
    assert_eq!(View::of(&catalog, &ask).found, 1);
    ask.text = "view:nobody".to_string();
    assert_eq!(View::of(&catalog, &ask).found, 0);
}
