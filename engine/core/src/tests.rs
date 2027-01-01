//! One made-up world, and what the list makes of it.

use crate::{
    catalog::{build, Catalog, Hidden, Mark, Marks},
    config::{Rule, Sort},
    dice::cases,
    doc::Block,
    item::{Inside, Item, ItemId, Tier},
    list::{chips, complete, rule_matches, starts, suggest_rules, Ask, Row, View},
    memory::{Memory, NOW},
    plugin::{Effect, Hand},
    presets,
    product::Product,
    query::{told, Query},
    secret::Secret,
    starter, user, user_preview, words,
    world::{hash, Place, World},
};
use serde_json::json;

/// A harbor of everything that the list treats in a way of its own.
const HARBOR: &str = r#"
shelf Apps
  app Tide changed=2
  app Moon changed=1
shelf Clips
  clip zebra changed=4 facts={"holds":"low\ntide","side":"b"}
  clip tide_at_noon changed=3 facts={"holds":"a-whole-letter-of-the-harbor-that-somebody-copied-with-more-than-eighty-bytes-in-it"}
  clip anchor changed=1 flags=["kept"] facts={"holds":"moon","side":"a"}
group acorn
  repo tidepool changed=1000 path=/c/tide same_as=["git:tide"] tags=["maps","lang/rust"] prefix=acorn/ flags=["dirty"] facts={"lang":"Rust","files":"Cargo.toml\nREADME.md"}
    worktree main changed=5000 path=/c/tide/main
    worktree moon-phase changed=9000 path=/c/tide/moon same_as=["branch:moon","path:/c/tide/moon"]
    worktree dst-offset changed=500 path=/c/tide/dst
  group team
    repo lantern changed=7000 facts={"lang":"Jupyter\u0020Notebook"}
      worktree kelp changed=100
      worktree buoy changed=90
      worktree oar changed=80
      worktree rope changed=70
      worktree sail changed=60
      worktree mast changed=50
  repo tidepool-docs changed=2000
repo barnacle changed=9500 tier=mine flags=["dirty"] tags=["lang/rust"] facts={"lang":"TypeScript"}
pull Show_the_moon on=["branch:moon","git:tide"] part=true
agent Fix_the_tests on=["path:/c/tide/moon/src/deep"] part=true
pull From_elsewhere on=["branch:gone","git:tide"] part=true
pull Of_a_far_repo on=["git:far"] part=true
issue Upside_down on=["git:tide"] links=["Show_the_moon"] aside=true
"#;

/// Each line is the kind and the name of an item, below its parent, then other
/// fields of it. A `_` in a name is a space.
pub fn items(text: &str) -> Vec<Item> {
    let mut above = Vec::<&str>::new();
    let lines = text.lines().filter(|line| !line.is_empty());
    let read = lines.map(|line| {
        let mut words = line.split_whitespace();
        let (kind, name) = (words.next().expect("a kind"), words.next().expect("a name"));
        above.truncate((line.len() - line.trim_start().len()) / 2);
        let parent = above.last().copied();
        above.push(name);
        let mut item = json!({
            "id": name, "kind": kind, "name": name.replace('_', " "), "parent": parent,
        });
        for (key, value) in words.filter_map(|word| word.split_once('=')) {
            item[key] = serde_json::from_str(value).unwrap_or_else(|_| json!(value));
        }
        serde_json::from_value(item).expect(line)
    });
    read.collect()
}

pub fn catalog(text: &str, marks: &[(&str, Mark)], rules: &[Rule]) -> Catalog {
    let marks = marks.iter().map(|(id, mark)| (ItemId::new(id), mark.clone()));
    let items = items(text);
    let source =
        |item: &Item| if item.kind == "clip" || item.name == "Clips" { "clips" } else { "code" };
    build(items.iter().map(|item| (source(item), item)), &marks.collect(), rules, 10_000)
}

/// The rows as a person sees them: `>` for each level, `+` for what is folded,
/// the child that it stands for, and the other sides of it.
fn see(catalog: &Catalog, text: &str, change: impl FnOnce(&mut Ask)) -> String {
    let mut ask = Ask { text: text.to_string(), now: 10_000, ..Ask::default() };
    change(&mut ask);
    let name = |at: &usize| catalog.entries[*at].item.name.clone();
    let rows = View::of(catalog, &ask).rows.into_iter().map(|row| match row {
        Row::Item(row) => {
            let fold = if row.open == Some(false) { "+" } else { "" };
            let because = row.because.map(|at| format!("({})", name(&at))).unwrap_or_default();
            let parts = row.parts.iter().map(|at| format!("[{}]", name(at))).collect::<String>();
            format!("{}{}{fold}{because}{parts}", ">".repeat(row.depth), name(&row.entry))
        }
        Row::More { hidden, depth, .. } => format!("{}{hidden} more", ">".repeat(depth)),
        Row::Title(title) => format!("{title}:"),
    });
    rows.collect::<Vec<_>>().join(", ")
}

// spec: docs/specs/items.md#1,4,5,6,7
// spec: docs/specs/list.md#3,4,5,9,10,11
// spec: docs/specs/search.md#6,9
#[test]
fn the_list_as_a_person_sees_it() {
    let all = catalog(HARBOR, &[], &[]);
    let open = |ids: &[&str]| ids.iter().map(|id| (ItemId::new(id), true)).collect();
    let tree = ">moon-phase[Fix the tests][Show the moon], >main, >dst-offset, >Upside down";
    let tide = "tidepool(moon-phase)[From elsewhere]";
    for (text, rows) in [
        // The near ones first, then the latest.
        ("", "Apps+(Tide), Clips+(zebra), tidepool+(moon-phase)[From elsewhere], lantern+, tidepool-docs, barnacle"),
        ("tidepool", &format!("{tide}, {tree}, tidepool-docs")),
        ("tdiepool", &format!("Did you mean:, {tide}, {tree}, tidepool-docs")),
        ("acorn tdiepool", &format!("Did you mean:, {tide}, {tree}, tidepool-docs")),
        ("tdiepool #web", ""),
        ("moon-phase", &format!("{tide}, >moon-phase[Fix the tests][Show the moon], >3 more")),
        // Worktrees only come along, and a few of them.
        ("lantern", "lantern, >kelp, >buoy, >oar, >rope, >sail, >1 more"),
        ("lantern oar", "lantern, >oar, >5 more"),
        ("in:clips", "anchor, zebra, tide at noon"),
        ("clips", "Clips(zebra), >anchor, >zebra, >tide at noon"),
        ("far", "Of a far repo"),
        // What the search finds has a line of its own.
        ("show", &format!("{tide}, >moon-phase[Fix the tests], >>Show the moon, >3 more")),
        ("view:needs-me", &format!("{tide}, >moon-phase, >>Fix the tests, >>Show the moon, >3 more")),
        ("view:needs-me tests", &format!("{tide}, >moon-phase[Show the moon], >>Fix the tests, >3 more")),
        ("view:nobody", ""),
    ] {
        let views = ["kind:agent", "kind:pull show"].map(Query::parse).to_vec();
        let views = [("needs-me".to_string(), views)].into();
        assert_eq!(see(&all, text, |ask| ask.views = views), rows, "{text}");
    }
    let all_of = [ItemId::new("tidepool")].into();
    assert_eq!(see(&all, "moon-phase", |ask| ask.all = all_of), format!("{tide}, {tree}"));
    for (sort, group, rows) in [
        (Sort::Recent, true, "acorn+(tidepool), barnacle"),
        (
            Sort::Name,
            false,
            "lantern+, tidepool+(moon-phase)[From elsewhere], tidepool-docs, barnacle",
        ),
    ] {
        let seen = see(&all, "", |ask| (ask.sort, ask.group) = (sort, group));
        assert_eq!(seen, format!("Apps+(Tide), Clips+(zebra), {rows}"));
    }
    let seen = see(&all, "", |ask| {
        (ask.open, ask.split) = (open(&["Clips", "moon-phase", "tidepool"]), true);
    });
    assert_eq!(seen, "Apps+(Tide), Clips, >anchor, >zebra, >tide at noon, tidepool, >moon-phase, \
        >>Fix the tests, >>Show the moon, >main, >dst-offset, >From elsewhere, lantern+, tidepool-docs, barnacle");
    for (id, rows) in [
        ("moon-phase", "Fix the tests, Show the moon"),
        ("Show_the_moon", "Upside down"),
        ("tidepool", "moon-phase[Fix the tests][Show the moon], main, dst-offset, From elsewhere, Upside down"),
    ] {
        assert_eq!(see(&all, "", |ask| ask.inside = Some(ItemId::new(id))), rows);
    }
    // To hide what it stands for changes the line, and all of them leave none.
    let hide = |names: &[&'static str]| {
        let mark = |hides| Mark { hidden: Some(hides), ..Mark::default() };
        let marks = names.iter().map(|name| match name.strip_prefix('!') {
            Some(name) => (name, mark(false)),
            None => (*name, mark(true)),
        });
        catalog(HARBOR, &marks.collect::<Vec<_>>(), &[])
    };
    for (names, text, rows) in [
        (&["moon-phase"][..], "", Some("tidepool+(main)[From elsewhere]")),
        (&["moon-phase", "main", "dst-offset"], "", Some("tidepool[From elsewhere]")),
        (&["tidepool"], "", None),
        (&["tidepool"], "moon-phase", Some(">moon-phase")),
        (&["tidepool", "!main"], "", Some("tidepool+(moon-phase)")),
    ] {
        let seen = see(&hide(names), text, |_| {});
        let wanted = if text.is_empty() { "tidepool" } else { ">" };
        let mut all = seen.split(", ").filter(|row| !row.contains("docs"));
        assert_eq!(all.find(|row| row.contains(wanted)), rows, "{names:?}: {seen}");
    }
}

// spec: docs/specs/items.md#1
// spec: docs/specs/list.md#4
#[test]
fn search_a_repo_fold_it_and_go_to_the_next_one() {
    let all = catalog(HARBOR, &[], &[]);
    let ask = Ask { text: "tidepool".to_string(), now: 10_000, ..Ask::default() };
    let view = View::of(&all, &ask);
    assert!(matches!(&view.rows[0], Row::Item(row) if row.hits[0] == (0..8)));
    assert_eq!((view.next_sibling(0), view.prev_sibling(5)), (Some(5), Some(0)));
    assert_eq!((view.parent_row(2), view.parent_row(0)), (Some(0), None));
    let fold = |ask: &mut Ask| ask.open = [(ItemId::new("tidepool"), false)].into();
    let folded = "tidepool+(moon-phase)[From elsewhere], tidepool-docs";
    assert_eq!(see(&all, "tidepool", fold), folded);
}

// spec: docs/specs/list.md#1
#[test]
fn a_step_back_leads_where_it_came_from() {
    let all = catalog(HARBOR, &[], &[]);
    cases(300, |dice| {
        let mut ask = Ask { now: 10_000, split: dice.coin(), ..Ask::default() };
        ask.text = dice.pick(&["", "tide", "moon", "kind:worktree", "o"]).to_string();
        ask.open = all.entries.iter().map(|one| (one.item.id.clone(), dice.coin())).collect();
        let view = View::of(&all, &ask);
        let depth = |at: usize| match &view.rows[at] {
            Row::Item(row) => Some(row.depth),
            _ => None,
        };
        for at in (0..view.rows.len()).filter(|at| depth(*at).is_some()) {
            let Row::Item(row) = &view.rows[at] else { continue };
            assert!(!ask.text.is_empty() || row.children.0 == row.children.1, "what is aside");
            let mut rest = (at + 1..view.rows.len()).filter(|one| depth(*one).is_some());
            let next = rest.find(|one| depth(*one) <= depth(at));
            assert_eq!(view.next_sibling(at), next.filter(|one| depth(*one) == depth(at)));
            if let Some(next) = view.next_sibling(at) {
                assert_eq!(view.prev_sibling(next), Some(at));
                assert_eq!(view.parent_row(next), view.parent_row(at));
            }
            let above = view.parent_row(at);
            assert_eq!(above.and_then(depth), depth(at).and_then(|depth| depth.checked_sub(1)));
        }
    });
}

// spec: docs/specs/search.md#2,8
#[test]
fn what_is_offered_finds_as_many_as_it_says() {
    let all = catalog(HARBOR, &[], &[]);
    for (typed, offers) in [
        ("#", 2),
        ("@", 7),
        ("@aco", 1),
        ("is:", 2),
        ("!is:d", 1),
        ("kind:", 9),
        ("in:", 2),
        ("has:c", 1),
        ("files:", 2),
        ("lang:", 3),
        ("lang:Rust|", 3),
        ("lang:Rust|jup", 1),
        ("lang:\"Visual Basic|jup", 1),
        // A whole text is nothing that somebody types.
        ("holds:", 1),
        ("tide", 0),
    ] {
        let found = complete(&all, &format!("x {typed} y"), 2 + typed.len());
        assert_eq!(found.len(), offers, "{typed}: {found:?}");
        for one in found {
            assert_eq!(one.range.start, 2);
            assert_eq!(Query::parse(&one.text).to_string(), one.text);
            let last = one.text.trim_start_matches('!').rsplit('|').next().unwrap_or_default();
            let last = match (last.len() < one.text.len(), one.text.split_once(':')) {
                (true, Some((key, _))) if one.text.contains('|') => format!("{key}:\"{last}"),
                _ => last.to_string(),
            };
            let has = rule_matches(&all, &last.into(), 0, 0).count;
            let items = if has == 1 { "item" } else { "items" };
            assert_eq!(one.about, format!("{has} {items}"), "{}", one.text);
        }
    }
    let first = |typed: &str| complete(&all, typed, typed.len()).remove(0).text;
    assert_eq!(["is:", "lang:t"].map(first), ["is:dirty", "lang:TypeScript"], "the best first");
}

// spec: docs/specs/search.md#7
#[test]
fn a_filter_is_finished_with_a_space() {
    assert_eq!(chips("@acorn !#old lang:rust tide in: \"two w\" #wip"), [0..6, 7..12, 13..22]);
}

#[test]
fn suggestions_say_what_they_would_hide() {
    let far = |name: &str, flags: &str, time: i64| {
        format!("repo {name} prefix=harbor/ changed={time} flags=[\"remote\"{flags}]\n")
    };
    let text = ["reef", "kelp", "gull"].map(|name| far(name, "", 0)).concat()
        + &far("tide", "", -200 * 86_400)
        + &far("dune", ",\"archived\"", 0)
        + "repo mast prefix=harbor/";
    let ideas = [("Old", "is:remote changed:>90d"), ("Archived", "is:archived"), ("None", "is:x")];
    let now = 10_000;
    let all = catalog(&text, &[], &[]);
    let told = |catalog: &Catalog, rules: &[Rule]| {
        let found = suggest_rules(catalog, rules, &ideas, now).into_iter();
        found.map(|one| (one.rule.when.to_string(), one.hides.count)).collect::<Vec<_>>()
    };
    let says = |when: &str, count| (when.to_string(), count);
    let old = says("is:remote changed:>90d", 1);
    assert_eq!(
        told(&all, &[]),
        [old.clone(), says("is:archived", 1), says("@harbor is:remote", 5)]
    );
    // A rule that is there, or has nothing left to hide, is no idea.
    let rule = Rule { when: "is:archived".into(), hide: Some(true), ..Rule::default() };
    let rules = [rule];
    assert!(!told(&all, &rules).contains(&says("is:archived", 1)));
    assert_eq!(told(&catalog(&text, &[], &rules), &[]), [old]);
    let some = rule_matches(&all, &"@harbor".into(), now, 2);
    assert_eq!((some.count, some.names.join(" ")), (6, "harbor/reef harbor/kelp".to_string()));
}

// spec: docs/specs/items.md#2
#[test]
fn one_thing_of_many_sources_is_one_item() {
    cases(500, |dice| {
        const TIERS: [Tier; 4] = [Tier::Here, Tier::Mine, Tier::Ours, Tier::Others];
        let all = dice.some(8, |dice| {
            let mut item = Item::new(ItemId::new(dice.text("abcdef", 1)), "repo", "x");
            item.tier = *dice.pick(&TIERS);
            item.same_as =
                dice.some(2, |dice| dice.pick(&["git:x", "git:y", "git:z"]).to_string().into());
            item.same_as.dedup();
            item.flags.insert("remote".to_string());
            item
        });
        let mut all = all;
        for (at, item) in all.iter_mut().enumerate() {
            item.facts.insert(at.to_string(), String::new());
        }
        let list = build(all.iter().map(|item| ("x", item)), &Marks::new(), &[], 0);
        let nearest = |id: &ItemId| {
            all.iter().filter(|one| one.id == *id).map(|one| one.tier).min().expect("there")
        };
        for (at, item) in all.iter().enumerate() {
            let entry = &list.get(&item.id).expect("no id gets lost").item;
            assert!(entry.fact(&at.to_string()).is_some(), "it fills the gaps");
            assert!(entry.tier <= item.tier && nearest(&entry.id) == entry.tier);
            assert_eq!(entry.is("remote"), entry.tier != Tier::Here || entry.facts.len() == 1);
            let names = list.names(&item.id);
            assert!(names[0] == entry.id && names.contains(&item.id));
            // Two clones stay two.
            assert!(nearest(&item.id) != Tier::Here || entry.id == item.id);
            let clones = all.iter().filter(|one| nearest(&one.id) == Tier::Here);
            let mut clones =
                clones.filter(|one| one.same_as.iter().any(|name| item.same_as.contains(name)));
            assert!(clones.next().is_none() || entry.tier == Tier::Here, "a clone wins");
        }
    });
    let mut near = Item::new(ItemId::new("a"), "repo", "near");
    let far = Item { about: Some("far".to_string()), url: Some("x".to_string()), ..near.clone() };
    near.url = Some("near".to_string());
    near.absorb(&far);
    assert_eq!((near.about.as_deref(), near.url.as_deref()), (Some("far"), Some("near")));
}

// spec: docs/specs/items.md#3
// spec: docs/specs/plugins.md#7
#[test]
fn whatever_hangs_on_whatever_it_is_a_tree() {
    cases(200, |dice| {
        // Mostly chains, up or down.
        let (count, step) = (1 + dice.roll(120), *dice.pick(&[-1, 1]));
        let wants = (0..count).map(|at| match dice.roll(12) {
            0 => dice.roll(count),
            _ => (at as isize + step) as usize,
        });
        let wants = wants.collect::<Vec<_>>();
        let text = wants.iter().enumerate().map(|(at, up)| format!("repo {at} parent=\"{up}\"\n"));
        let list = catalog(&text.collect::<String>(), &[], &[]);
        let children = list.entries.iter().map(|one| one.children.len()).sum::<usize>();
        assert_eq!(children + list.roots.len(), count, "none is lost");
        for at in 0..count {
            let mut way = vec![at];
            while let Some(up) = wants.get(way[way.len() - 1]).filter(|up| !way.contains(up)) {
                way.push(*up);
            }
            let circle = way.iter().position(|one| Some(one) == wants.get(way[way.len() - 1]));
            let parent = list.entries[at].parent;
            match circle {
                // One of them is the root of the others.
                Some(0) => {
                    let cut = way.iter().filter(|one| list.entries[**one].parent.is_none());
                    assert_eq!(cut.count(), 1);
                }
                None if way.len() <= 32 => {
                    assert_eq!(parent, wants.get(at).copied().filter(|up| *up < count))
                }
                _ => assert!(parent.is_some()),
            }
            let deep = list.above(at).count();
            assert_eq!(list.entries[at].item.above.len(), deep);
            assert!(deep == 31 || deep < 31 && deep <= way.len());
        }
    });
}

// spec: docs/specs/items.md#11
// spec: docs/specs/list.md#8
#[test]
fn the_user_wins_over_the_rules() {
    let text = "repo near same_as=[\"git:x\"] facts={\"in\":\"a\"}\n  repo below\n\
                repo far tier=mine same_as=[\"git:x\"] tags=[\"web\"]\n";
    let rule = |when: &str, hide| Rule { when: when.into(), hide, ..Rule::default() };
    let tag = Rule {
        tags: vec!["old".to_string(), "web".to_string()],
        boost: Some(3),
        ..rule("near", None)
    };
    let by = |when: &str| Some(Hidden::Rule(when.into()));
    let hide = rule("near", Some(true));
    for (rules, near, far, why) in [
        (vec![], None, None, None),
        (vec![hide.clone(), rule("#web", None)], None, None, by("near")),
        (vec![hide.clone(), rule("#web", Some(false))], None, None, None),
        (vec![hide.clone()], Some(false), Some(true), None),
        (vec![], None, Some(true), Some(Hidden::ByUser)),
        (vec![tag.clone(), rule("#old", Some(true))], None, None, by("#old")),
        // A tag that comes later hides nothing.
        (vec![rule("#old", Some(true)), tag.clone()], None, None, None),
    ] {
        let mark = |hidden, note: &str, opened| Mark {
            hidden,
            note: Some(note.to_string()),
            opened: Some(opened),
            ..Mark::default()
        };
        let marks = [("near", mark(near, "first", 3)), ("far", mark(far, "second", 9))];
        let list = catalog(text, &marks, &rules);
        let entry = &list.entries[0];
        assert_eq!((&entry.hidden, entry.item.opened), (&why, Some(9)), "{rules:?}");
        assert_eq!(entry.note.as_deref(), Some("first"));
        let below = list.get(&ItemId::new("below")).expect("there");
        assert_eq!(below.hidden, why.map(|_| Hidden::Below(0)));
        let old = rules.contains(&tag);
        assert_eq!((entry.item.tags.len(), entry.boost), if old { (2, 3) } else { (1, 0) });
    }
}

// spec: docs/specs/items.md#10,12
// spec: docs/specs/clipboard.md#14
#[test]
fn what_is_private_is_in_no_text() {
    let inside = Some(Inside::new("lantern", "In the picture"));
    let item = Item { inside, ..Item::default() };
    let text = serde_json::to_string(&item).expect("it is JSON");
    let step = Effect::Hand { what: Hand::Secret(Secret::new("lantern")), paste: true };
    let all = format!("{text} {item:?} {step:?} {step:#?}");
    assert!(!all.contains("lantern"), "{all}");
    let json = serde_json::to_string(&step).expect("it is JSON");
    assert!(json.contains(r#"{"secret":"lantern"}"#), "a plugin gets it: {json}");
    assert_eq!(serde_json::from_str::<Effect>(&json).expect("it reads"), step);
    for (name, says) in [("main", true), ("reef", false), ("feat-reef", false), ("x.reef", false)] {
        let mut item = Item { name: name.to_string(), ..Item::default() };
        assert_eq!(item.other_name("branch"), None);
        item.facts.insert("branch".to_string(), "feat/reef".to_string());
        assert_eq!(item.other_name("branch"), says.then_some("feat/reef"), "{name}");
    }
}

// spec: docs/specs/previews.md#11
// spec: docs/specs/forms.md#1,7
#[test]
fn what_the_user_wrote_keeps_its_shape() {
    for (number, word, text) in [
        (1, "branch", "1 branch"),
        (2, "branch", "2 branches"),
        (0, "box", "0 boxes"),
        (2, "library", "2 libraries"),
        (2, "day", "2 days"),
    ] {
        assert_eq!(words::count(number, word), text);
    }
    // What a shell makes of a word is the word.
    cases(500, |dice| {
        let all = dice.some(3, |dice| dice.text("a $\"\\\\n", 4));
        let text = all.iter().map(|word| words::for_shell(word)).collect::<Vec<_>>().join(" ");
        assert_eq!(words::split_words(&text), all);
    });
    assert_eq!(words::for_shell("it's"), r"'it'\''s'");
    assert_eq!(words::slug("Run the tests!"), "run-the-tests");
    let item = items("repo tide path=/c/tide changed=5184000 facts={\"host\":\"api\",\"lang\":\"Go\"} tags=[\"sea\"]").remove(0);
    let given = crate::plugin::values([("branch", "reef")]);
    for (text, then) in [
        ("code {path} {name} {host} {branch}", Some("code /c/tide tide api reef")),
        ("{url}", None),
        ("a { b } {\"x\": 1} {} {", Some("a { b } {\"x\": 1} {} {")),
    ] {
        assert_eq!(user::fill(text, Some(&item), &given).as_deref(), then);
    }
    for (kind, text, wrong) in [
        ("site", "https://x.example/{name}", ""),
        ("site", "{url}", "site"),
        ("site", "x.example", "site"),
        ("run", "ssh {host}", ""),
        ("run", "ssh {port}", "run"),
        ("when", "lang:rust", "when"),
        ("when", "changed:>30d", ""),
    ] {
        let form = crate::plugin::values([
            ("kind", if kind == "site" { kind } else { "run" }),
            (kind, text),
        ]);
        let wrongs = user_preview::outlook(Some(&item), &form, 100 * 86_400).wrong.into_iter();
        let wrongs = wrongs.map(|(id, _)| id).collect::<Vec<_>>().join(" ");
        assert_eq!(wrongs, wrong, "{text}");
    }
    let places = user_preview::places(&item);
    assert_eq!(places.len(), 4);
    assert!(places.iter().all(|one| Query::parse(&one.value).matches(&item, 0)));
    let red = "\u{1b}[1;33mabc\u{1b}[22md\u{1b}[m e\u{1b}[90mf\u{1b}[38;5;2mg\u{1b}[38;2;1;2;3mh\u{1b}[0m \u{1b}]8;;http://x\u{7}i\u{1b}]8;;\u{7}\u{1b}[2K";
    let said =
        [red, "a  b\nc", "\n# Title\ntext", " \n"].map(|text| match user_preview::show(text) {
            Block::Lines { lines } => {
                let lines = lines
                    .iter()
                    .flatten()
                    .map(|one| format!("{} {:?} {}", one.text, one.tone, one.bold));
                lines.collect::<Vec<_>>().join(",")
            }
            Block::Markdown { text, .. } => text,
            other => format!("{other:?}"),
        });
    assert_eq!(said[0], "abc Yellow true,d Yellow false, e Plain false,f Quiet false,g Green false,h Green false,  Plain false,i Plain false");
    assert_eq!(said[1..3], ["a  b Plain false,c Plain false", "\n# Title\ntext"]);
    assert!(said[3].starts_with("Note"));
}

// spec: docs/specs/settings.md#10,11
// spec: docs/specs/plugins.md#13
#[test]
fn what_is_new_takes_the_place_of_nothing() {
    let product: &'static Product = &Product {
        presets: &[("empty", "name = \"Start empty\""), ("reef", "name = \"Reef\"")],
        ..Product::BARE
    };
    let world = Memory::new(|job| job())
        .of(product)
        .with(Place::Config, "presets/mine.toml", "name = \"Mine\"\nplugins = [\"web\"]\n")
        .with(Place::Config, "presets/empty.toml", "name = \"Bare\"\n");
    let names = presets::all(&world).expect("valid").into_iter().map(|preset| preset.name);
    assert_eq!(names.collect::<Vec<_>>(), ["Bare", "Reef", "Mine"]);
    world.write(Place::Config, "presets/bad.toml", "nmae = 1\n").expect("it writes");
    assert!(presets::all(&world).is_err());
    assert_eq!(world.now(), NOW);
    assert_eq!(starter::create(&world, "tide"), Ok("plugins/tide".to_string()));
    for id in ["tide", "../tide", "", "app", "yours"] {
        assert!(starter::create(&world, id).is_err(), "{id:?}");
    }
    // Another number would lose what the cache has.
    assert_eq!(["", "a"].map(hash), [0xcbf2_9ce4_8422_2325, 0xaf63_dc4c_8601_ec8c]);
}

// spec: docs/specs/forms.md#12
#[test]
fn a_search_can_be_picked_and_reads_in_plain_words() {
    let repo = |name: &str, lang: &str| {
        let mut item = Item::new(ItemId::new(name), "repo", name);
        item.facts.insert("lang".to_string(), lang.to_string());
        item.facts.insert("files".to_string(), name.to_string());
        item
    };
    let items = [repo("tide", "Rust"), repo("reef", "Go")];
    let catalog = build(items.iter().map(|item| ("code", item)), &Marks::new(), &[], 0);
    let all = starts(&catalog).into_iter().map(|one| format!("{}={}", one.name, one.such));
    let want =
        ["Kind=repo", "Source=code", "Changed=in the last day, over a year ago", "Lang=Go, Rust"];
    assert_eq!(all.collect::<Vec<_>>(), want, "nothing that no item has");
    let text = "!is:archived lang:rust|go changed:>90d opened:<1w #maps stars:>5 tide";
    let told = told(text).into_iter().map(|(_, told)| told).collect::<Vec<_>>();
    assert_eq!(
        told.join(", "),
        "Not archived, Lang: rust or go, Changed over 90 days ago, Opened in the last week, \
         Tag maps, Stars: above 5, Says “tide”"
    );
}
