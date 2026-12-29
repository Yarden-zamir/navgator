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

#[test]
fn a_parent_shows_what_fits_and_offers_the_rest() {
    let catalog = catalog(&acorn(), &Marks::new());
    let mut ask = asking("moon");
    assert_eq!(draw(&catalog, &ask), ["tidepool < moon-phase", "  moon-phase", "  +2"]);
    ask.all.insert(ItemId::new("tidepool"));
    let all = ["tidepool < moon-phase", "  moon-phase", "  main", "  dst-offset"];
    assert_eq!(draw(&catalog, &ask), all);
}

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

#[test]
fn without_groups_every_repo_is_on_the_first_level() {
    let group = |name, parent| item(kind::GROUP, name, parent, 0);
    let items = [group("company", ""), group("team", "company"), item("repo", "reef", "team", 0)];
    assert_eq!(draw(&catalog(&items, &Marks::new()), &asking("")), ["reef"]);
}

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
