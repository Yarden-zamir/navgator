use super::*;
use crate::{
    catalog::{build, Marks},
    config::Rule,
    item::{Item, Tier},
};

const NOW: i64 = 1_798_300_000;

fn sample_catalog() -> Catalog {
    let mut group = Item::new(ItemId::path("/code/acorn"), kind::GROUP, "acorn");
    group.path = Some("/code/acorn".to_string());

    let mut tidepool = Item::new(ItemId::path("/code/acorn/tidepool"), kind::REPO, "tidepool");
    tidepool.parent = Some(group.id.clone());
    tidepool.prefix = Some("acorn/".to_string());
    tidepool.path = Some("/code/acorn/tidepool".to_string());
    tidepool.about = Some("Realtime tide charts".to_string());
    tidepool.tags = vec!["maps".to_string(), "lang/rust".to_string()];
    tidepool
        .facts
        .insert("lang".to_string(), "Rust".to_string());
    tidepool.changed = Some(NOW - 10_000);

    let mut wt_main = Item::new(
        ItemId::path("/code/acorn/tidepool/main"),
        kind::WORKTREE,
        "main",
    );
    wt_main.parent = Some(tidepool.id.clone());
    wt_main.path = Some("/code/acorn/tidepool/main".to_string());
    wt_main.changed = Some(NOW - 5_000);

    let mut wt_moon = Item::new(
        ItemId::path("/code/acorn/tidepool/moon-phase"),
        kind::WORKTREE,
        "moon-phase",
    );
    wt_moon.parent = Some(tidepool.id.clone());
    wt_moon.path = Some("/code/acorn/tidepool/moon-phase".to_string());
    wt_moon.flags.insert("dirty".to_string());
    wt_moon
        .facts
        .insert("branch".to_string(), "feat/moon-phase".to_string());
    wt_moon.changed = Some(NOW - 1_000);

    let mut wt_dst = Item::new(
        ItemId::path("/code/acorn/tidepool/dst-offset"),
        kind::WORKTREE,
        "dst-offset",
    );
    wt_dst.parent = Some(tidepool.id.clone());
    wt_dst.path = Some("/code/acorn/tidepool/dst-offset".to_string());
    wt_dst.changed = Some(NOW - 20_000);

    let mut tide_docs = Item::new(
        ItemId::path("/code/acorn/tidepool-docs"),
        kind::REPO,
        "tidepool-docs",
    );
    tide_docs.parent = Some(group.id.clone());
    tide_docs.prefix = Some("acorn/".to_string());
    tide_docs.path = Some("/code/acorn/tidepool-docs".to_string());
    tide_docs.about = Some("Documentation for tidepool".to_string());
    tide_docs.tags = vec!["docs".to_string()];
    tide_docs.changed = Some(NOW - 8_000);

    let mut lantern = Item::new(ItemId::path("/code/acorn/lantern"), kind::REPO, "lantern");
    lantern.parent = Some(group.id.clone());
    lantern.prefix = Some("acorn/".to_string());
    lantern.path = Some("/code/acorn/lantern".to_string());
    lantern.tags = vec!["web".to_string()];
    lantern
        .facts
        .insert("lang".to_string(), "TypeScript".to_string());
    lantern.changed = Some(NOW - 3_000);

    let mut remote = Item::new(ItemId::new("github:acorn/barnacle"), kind::REPO, "barnacle");
    remote.prefix = Some("acorn/".to_string());
    remote.tier = Tier::Mine;
    remote.flags.insert("remote".to_string());
    remote.changed = Some(NOW - 500);

    let items = [
        ("code", &group),
        ("code", &tidepool),
        ("code", &wt_main),
        ("code", &wt_moon),
        ("code", &wt_dst),
        ("code", &tide_docs),
        ("code", &lantern),
        ("github", &remote),
    ];
    build(items, &Marks::new(), &[], NOW)
}

fn row_ids<'a>(catalog: &'a Catalog, view: &View) -> Vec<(&'a str, usize)> {
    view.rows
        .iter()
        .filter_map(|row| match row {
            Row::Item(item) => Some((catalog.entries[item.entry].item.name.as_str(), item.depth)),
            _ => None,
        })
        .collect()
}

#[test]
fn walkthrough_search_a_repo_fold_it_and_go_to_the_next_one() {
    let catalog = sample_catalog();
    let mut ask = Ask {
        now: NOW,
        ..Ask::default()
    };

    // 1. Empty query: repos collapsed, owner group hidden, `because` points to moon-phase.
    let empty = View::of(&catalog, &ask);
    assert!(empty
        .rows
        .iter()
        .all(|row| matches!(row, Row::Item(item) if item.depth == 0)));
    let tide_row = empty
        .rows
        .iter()
        .find_map(|row| match row {
            Row::Item(item) if catalog.entries[item.entry].item.name == "tidepool" => Some(item),
            _ => None,
        })
        .expect("tidepool present");
    assert_eq!(tide_row.open, Some(false));
    let because = tide_row.because.expect("moon-phase drove recency");
    assert_eq!(catalog.entries[because].item.name, "moon-phase");

    // 2. Search "tidepool": tidepool ranks #1 with hits, auto-expands its 3 worktrees,
    //    and tidepool-docs sits right below the expanded subtree.
    ask.text = "tidepool".to_string();
    let searched = View::of(&catalog, &ask);
    assert_eq!(
        row_ids(&catalog, &searched),
        vec![
            ("tidepool", 0),
            ("moon-phase", 1),
            ("main", 1),
            ("dst-offset", 1),
            ("tidepool-docs", 0),
        ]
    );
    let Row::Item(first) = &searched.rows[0] else {
        panic!("expected item row");
    };
    assert_eq!(first.open, Some(true));
    assert_eq!(first.hits, vec![0..8]);
    // Opt+Down from tidepool skips worktrees straight to tidepool-docs.
    assert_eq!(searched.next_sibling(0), Some(4));
    assert_eq!(searched.prev_sibling(4), Some(0));
    // Left from a worktree jumps to its parent row.
    assert_eq!(searched.parent_row(2), Some(0));

    // 3. Press Left on tidepool to fold it.
    ask.open.insert(ItemId::path("/code/acorn/tidepool"), false);
    let folded = View::of(&catalog, &ask);
    assert_eq!(
        row_ids(&catalog, &folded),
        vec![("tidepool", 0), ("tidepool-docs", 0)]
    );
    // 4. Press Down: row 1 is now directly the next repo (`tidepool-docs`).
    let Row::Item(next) = &folded.rows[1] else {
        panic!("expected next repo");
    };
    assert_eq!(catalog.entries[next.entry].item.name, "tidepool-docs");
}

#[test]
fn partial_child_match_shows_more_row_and_all_expands_it() {
    let catalog = sample_catalog();
    let mut ask = Ask {
        text: "moon".to_string(),
        now: NOW,
        ..Ask::default()
    };
    let view = View::of(&catalog, &ask);
    assert_eq!(view.rows.len(), 3);
    let Row::Item(parent) = &view.rows[0] else {
        panic!("parent row");
    };
    assert_eq!(catalog.entries[parent.entry].item.name, "tidepool");
    assert_eq!(parent.children, (1, 3));
    assert!(matches!(
        view.rows[2],
        Row::More {
            hidden: 2,
            depth: 1,
            ..
        }
    ));

    // Activating "Show 2 more" reveals the remaining worktrees.
    ask.all.insert(ItemId::path("/code/acorn/tidepool"));
    let expanded = View::of(&catalog, &ask);
    assert_eq!(
        row_ids(&catalog, &expanded),
        vec![
            ("tidepool", 0),
            ("moon-phase", 1),
            ("main", 1),
            ("dst-offset", 1),
        ]
    );
}

#[test]
fn typo_fallback_shows_did_you_mean_and_respects_filters() {
    let catalog = sample_catalog();
    let ask = Ask {
        text: "tdie".to_string(),
        now: NOW,
        ..Ask::default()
    };
    let view = View::of(&catalog, &ask);
    assert_eq!(
        view.rows.first(),
        Some(&Row::Title("Did you mean".to_string()))
    );
    assert!(row_ids(&catalog, &view)
        .iter()
        .any(|(name, _)| *name == "tidepool"));

    // Filters still hold in typo fallback: `#web` excludes `tidepool`.
    let filtered = View::of(
        &catalog,
        &Ask {
            text: "tdie #web".to_string(),
            now: NOW,
            ..Ask::default()
        },
    );
    assert!(filtered.rows.is_empty());
}

#[test]
fn boost_tier_and_group_ordering_work() {
    let mut catalog = sample_catalog();
    let rules = [Rule {
        when: "lantern".to_string(),
        boost: Some(5),
        ..Rule::default()
    }];
    let items: Vec<(String, Item)> = catalog
        .entries
        .iter()
        .map(|e| (e.sources[0].clone(), e.item.clone()))
        .collect();
    catalog = build(
        items.iter().map(|(s, i)| (s.as_str(), i)),
        &Marks::new(),
        &rules,
        NOW,
    );

    let view = View::of(
        &catalog,
        &Ask {
            now: NOW,
            ..Ask::default()
        },
    );
    let names = row_ids(&catalog, &view);
    assert_eq!(names[0].0, "lantern", "boosted repo comes first");
    assert_eq!(
        names.last().expect("last").0,
        "barnacle",
        "remote tier comes after local"
    );

    let grouped = View::of(
        &catalog,
        &Ask {
            group: true,
            now: NOW,
            ..Ask::default()
        },
    );
    assert!(row_ids(&catalog, &grouped)
        .iter()
        .any(|(name, depth)| *name == "acorn" && *depth == 0));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn speed_with_5000_items() {
    let mut items = Vec::with_capacity(5_000);
    let langs = ["Rust", "TypeScript", "Go", "Python", "Swift"];
    let tags = ["web", "cli", "maps", "infra", "docs"];

    for org in 0..20 {
        let gid = ItemId::path(&format!("/code/org-{org}"));
        let mut g = Item::new(gid.clone(), kind::GROUP, format!("org-{org}"));
        g.path = Some(format!("/code/org-{org}"));
        items.push(("code".to_string(), g));
    }

    // 1,245 repos * 4 items (1 repo + 3 worktrees) = 4,980 + 20 groups = 5,000 items.
    for r in 0..1_245 {
        let org = r % 20;
        let local = r < 400;
        let repo_name = format!("project-{r:04}-{}", tags[r % tags.len()]);
        let rid = if local {
            ItemId::path(&format!("/code/org-{org}/{repo_name}"))
        } else {
            ItemId::new(format!("github:org-{org}/{repo_name}"))
        };
        let mut repo = Item::new(rid.clone(), kind::REPO, repo_name.clone());
        repo.parent = Some(ItemId::path(&format!("/code/org-{org}")));
        repo.prefix = Some(format!("org-{org}/"));
        if local {
            repo.path = Some(format!("/code/org-{org}/{repo_name}"));
            repo.flags.insert("local".to_string());
            repo.tier = Tier::Here;
        } else {
            repo.flags.insert("remote".to_string());
            repo.tier = if r < 700 { Tier::Mine } else { Tier::Ours };
        }
        repo.tags.push(tags[r % tags.len()].to_string());
        repo.facts
            .insert("lang".to_string(), langs[r % langs.len()].to_string());
        repo.about = Some(format!("Service {r} for {}", langs[r % langs.len()]));
        repo.changed = Some(NOW - (r as i64) * 1_000);
        items.push((if local { "code" } else { "github" }.to_string(), repo));

        for w in 0..3 {
            let wname = if w == 0 {
                "main".to_string()
            } else {
                format!("feat-branch-{w}-{r}")
            };
            let wid = ItemId::path(&format!("/code/org-{org}/{repo_name}/{wname}"));
            let mut wt = Item::new(wid, kind::WORKTREE, wname.clone());
            wt.parent = Some(rid.clone());
            wt.path = Some(format!("/code/org-{org}/{repo_name}/{wname}"));
            wt.changed = Some(NOW - ((r * 3 + w) as i64) * 500);
            items.push(("code".to_string(), wt));
        }
    }

    let catalog = build(
        items.iter().map(|(s, i)| (s.as_str(), i)),
        &Marks::new(),
        &[],
        NOW,
    );
    assert_eq!(catalog.entries.len(), 5_000);

    let queries = [
        "",
        "p",
        "proj",
        "proj-0123",
        "org-5 maps",
        "@org-3 lang:rust",
        "feat-branch-1",
        "prjoect", // typo fallback
    ];
    // Warm up once, then measure 5 iterations per query.
    for q in &queries {
        let _ = View::of(
            &catalog,
            &Ask {
                text: (*q).to_string(),
                now: NOW,
                ..Ask::default()
            },
        );
    }

    let runs = 5;
    let mut sum_ms = 0.0_f64;
    for q in &queries {
        let start = std::time::Instant::now();
        let mut last_rows = 0usize;
        for _ in 0..runs {
            let view = View::of(
                &catalog,
                &Ask {
                    text: (*q).to_string(),
                    now: NOW,
                    ..Ask::default()
                },
            );
            last_rows = view.rows.len();
        }
        let empty = *q == "@org-3 lang:rust";
        assert_eq!(last_rows == 0, empty, "{q}");
        let per_ms = start.elapsed().as_secs_f64() * 1_000.0 / runs as f64;
        sum_ms += per_ms;
        println!("bench 5000 items query={q:?} -> {last_rows} rows in {per_ms:.3} ms");
    }
    println!(
        "bench 5000 items average: {:.3} ms",
        sum_ms / queries.len() as f64
    );
}

/// A repo with ten worktrees, one of them named after the repo's word too.
fn crowded() -> Catalog {
    let mut repo = Item::new(ItemId::path("/c/kitchen"), "repo", "kitchen");
    repo.path = Some("/c/kitchen".to_string());
    let mut items = vec![repo.clone()];
    for at in 0..10 {
        let name = format!("tree-{at}");
        let mut tree = Item::new(
            ItemId::path(&format!("/c/kitchen/{name}")),
            "worktree",
            name,
        );
        tree.parent = Some(repo.id.clone());
        tree.path = Some(format!("/c/kitchen/tree-{at}"));
        tree.changed = Some(NOW - at);
        items.push(tree);
    }
    items.push(Item::new(ItemId::path("/c/kit"), "repo", "old-kitchen"));
    build(
        items.iter().map(|item| ("c", item)),
        &Marks::new(),
        &[],
        NOW,
    )
}

fn asking(text: &str) -> Ask {
    Ask {
        text: text.to_string(),
        now: NOW,
        ..Ask::default()
    }
}

#[test]
fn a_repo_does_not_bury_the_list_below_its_worktrees() {
    let catalog = crowded();
    let view = View::of(&catalog, &asking("kitchen"));
    assert_eq!(view.found, 2, "worktrees only come along");
    assert_eq!(view.rows.len(), 1 + ALONG + 1 + 1);
    assert!(matches!(
        view.rows[1 + ALONG],
        Row::More {
            hidden: 5,
            depth: 1,
            ..
        }
    ));
    let mut all = asking("kitchen");
    all.all.insert(ItemId::path("/c/kitchen"));
    assert_eq!(View::of(&catalog, &all).rows.len(), 1 + 10 + 1);

    // A word of its own makes a worktree fit, also beside one of the repo.
    for text in ["kitchen tree-3", "tree-3"] {
        let view = View::of(&catalog, &asking(text));
        assert_eq!(view.found, 1, "{text}");
        assert!(
            matches!(&view.rows[1], Row::Item(row) if catalog.entries[row.entry].item.name == "tree-3")
        );
    }
}

#[test]
fn what_is_below_something_hidden_goes_with_it() {
    let repo = Item::new(ItemId::new("x:repo"), "repo", "reef");
    let tree = |name: &str| {
        let mut tree = Item::new(ItemId::new(format!("x:{name}")), "worktree", name);
        tree.parent = Some(repo.id.clone());
        tree
    };
    let (main, fix) = (tree("main"), tree("fix"));
    let hide = |hidden| crate::catalog::Mark {
        hidden: Some(hidden),
        ..Default::default()
    };
    let mut marks = Marks::from([(repo.id.clone(), hide(true))]);
    let found = [("x", &repo), ("x", &main), ("x", &fix)];
    let names = |marks: &Marks, text: &str| {
        let catalog = build(found, marks, &[], NOW);
        let view = View::of(&catalog, &asking(text));
        let rows = view.rows.iter().filter_map(|row| match row {
            Row::Item(row) => Some(catalog.entries[row.entry].item.name.clone()),
            _ => None,
        });
        rows.collect::<Vec<_>>()
    };
    assert!(names(&marks, "").is_empty());
    assert_eq!(names(&marks, "fix"), ["reef", "fix"], "a search finds it");
    let catalog = build(found, &marks, &[], NOW);
    let why = why_hidden(&catalog, &fix.id, &marks, &[], NOW);
    assert_eq!(why, Some(HiddenReason::Below("reef".to_string())));
    marks.insert(fix.id.clone(), hide(false));
    let mut open = asking("");
    open.open.insert(repo.id.clone(), true);
    let catalog = build(found, &marks, &[], NOW);
    assert_eq!(
        View::of(&catalog, &open).rows.len(),
        2,
        "one stays by choice"
    );
}

#[test]
fn without_groups_every_repo_is_on_the_first_level() {
    let company = Item::new(ItemId::new("x:company"), kind::GROUP, "company");
    let mut team = Item::new(ItemId::new("x:team"), kind::GROUP, "team");
    team.parent = Some(company.id.clone());
    let mut repo = Item::new(ItemId::new("x:repo"), "repo", "reef");
    repo.parent = Some(team.id.clone());
    let catalog = build(
        [("x", &company), ("x", &team), ("x", &repo)],
        &Marks::new(),
        &[],
        NOW,
    );
    let first = |ask: &Ask| match &View::of(&catalog, ask).rows[0] {
        Row::Item(row) => (catalog.entries[row.entry].item.name.clone(), row.depth),
        other => panic!("{other:?}"),
    };
    let mut ask = asking("");
    assert_eq!(first(&ask), ("reef".to_string(), 0));
    ask.group = true;
    assert_eq!(first(&ask), ("company".to_string(), 0));
}

#[test]
fn a_hidden_child_never_stands_for_its_repo() {
    let mut repo = Item::new(ItemId::new("x:repo"), "repo", "reef");
    repo.changed = Some(100);
    let tree = |name: &str, changed| {
        let mut tree = Item::new(ItemId::new(format!("x:{name}")), "worktree", name);
        tree.parent = Some(repo.id.clone());
        tree.changed = Some(changed);
        tree
    };
    let (main, fix) = (tree("main", 200), tree("fix", 500));
    let hide = |item: &Item| {
        let mark = crate::catalog::Mark {
            hidden: Some(true),
            ..Default::default()
        };
        (item.id.clone(), mark)
    };
    let found = [("x", &repo), ("x", &main), ("x", &fix)];
    let row = |marks: Marks, text: &str| {
        let catalog = build(found, &marks, &[], NOW);
        let view = View::of(&catalog, &asking(text));
        let Row::Item(row) = &view.rows[0] else {
            panic!("no item: {view:?}");
        };
        let because = row.because.map(|at| catalog.entries[at].item.name.clone());
        (row.open, because)
    };
    let because = |name: &str| Some(name.to_string());
    let folded = Some(false);
    assert_eq!(row(Marks::new(), ""), (folded, because("fix")));
    assert_eq!(
        row(Marks::from([hide(&fix)]), ""),
        (folded, because("main"))
    );
    let all = || Marks::from([hide(&fix), hide(&main)]);
    assert_eq!(row(all(), ""), (None, None), "nothing to unfold");
}
