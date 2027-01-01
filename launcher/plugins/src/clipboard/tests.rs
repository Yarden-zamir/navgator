use super::*;
use navgator_core::{host::Host, host::Preview, memory::hear, plugin::Cancel, world::Place};
use navgator_mac::icons::{Icons, Want};
use objc2::AnyThread;
use std::{collections::BTreeSet, fs, os::unix::fs::PermissionsExt, sync::mpsc};

const DAY: i64 = 86_400;

/// Any order of what the app and the command line do, at any time of any clock,
/// beside a plain list with the rules.
// spec: docs/specs/clipboard.md#3,4,5,8,15,16
#[test]
fn the_store_keeps_what_it_should_and_nothing_else() {
    const TEXTS: [&str; 5] = [" reef\n", "reef", "tide", "moon", "kelp"];
    const JUMPS: [i64; 13] = [
        0,
        DAY / 4,
        DAY - 1,
        DAY,
        DAY + 1,
        29 * DAY,
        30 * DAY,
        7 * DAY,
        90 * DAY,
        4_000 * DAY,
        -1,
        -DAY - 1,
        -99 * DAY,
    ];
    let body = |which: usize| match TEXTS.get(which) {
        Some(text) => Body::Text(text.to_string()),
        None => Body::Picture { name: which.to_string(), width: 1, height: 1 },
    };
    let mut seed = 7_u64;
    let mut dice = |most: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % most
    };
    let (mut file, mut now, mut seen, mut jumped) = (None, 1_798_300_000, 0, 0);
    // How many, how many pictures and how many days, 0 for no limit.
    type Room = (usize, usize, u32);
    const ROOMS: [Room; 4] = [(4, 2, 90), (0, 0, 0), (1, 1, 7), (3, 0, 30)];
    let (mut asked, mut since) = (vec![(0, 0, 0)], 0);
    // Which one, its id, when and whether the user keeps it.
    let mut want = Vec::<(usize, String, i64, bool)>::new();
    let (mut ids, mut secrets, mut paused) = (BTreeSet::new(), BTreeSet::new(), false);
    for step in 0..60_000 {
        now += if dice(3) == 0 { JUMPS[dice(13)] } else { dice(5) as i64 * DAY / 8 };
        let (which, what) = (dice(8), dice(200));
        let mut store = Store::parse(file).expect("it reads back");
        // The app and the command can know other limits for a while.
        let asks = if dice(30) == 0 { ROOMS[dice(4)] } else { asked[asked.len() - 1] };
        let (most, pictures, days) = asks;
        let limits = Limits { most, pictures, days, text: dice(2) == 0 };
        // What counts is the widest of all that was asked for, until the last one
        // stood for a whole day.
        let ask = |asked: &mut Vec<Room>, since: &mut i64, jumped: i64| {
            *since = (*since).min(now);
            if asked[asked.len() - 1] != asks {
                asked.push(asks);
                *since = now;
            } else if now >= *since + DAY && now >= jumped + DAY {
                *asked = vec![asks];
            }
        };
        let widest = |asked: &[Room]| {
            let all = asked.iter().map(|(most, pictures, days)| {
                [*most as i64, *pictures as i64, i64::from(*days)].map(|one| match one {
                    0 => i64::MAX / DAY,
                    one => one,
                })
            });
            all.reduce(|one, two| [0, 1, 2].map(|at| one[at].max(two[at]))).expect("one")
        };
        let stay = |want: &[(usize, String, i64, bool)], room: [i64; 3], jumped: i64| {
            let (mut all, mut pictures) = (0, 0);
            let stays = want.iter().map(|(which, _, at, kept)| {
                (all, pictures) = (all + 1, pictures + i64::from(*which > 4));
                let old = now >= jumped + DAY && now - at >= room[2] * DAY;
                *kept || all <= room[0] && (*which < 5 || pictures <= room[1]) && !old
            });
            stays.collect::<Vec<_>>()
        };
        let (mut next, mut then) = (asked.clone(), since);
        ask(&mut next, &mut then, jumped);
        let news = next.last() != asked.last() || widest(&next) != widest(&asked);
        let unseen = !(0..DAY / 4).contains(&(now - seen));
        let due = !want.is_empty() && (unseen || news)
            || stay(&want, widest(&next), jumped).contains(&false);
        assert_eq!(store.is_due(now, limits), due, "{step}");
        let agrees = seen < jumped + DAY && (DAY..30 * DAY).contains(&(now - jumped));
        jumped = if (now - seen).abs() > DAY && !agrees { now } else { jumped };
        seen = now;
        let work = |store: &mut Store| {
            match what {
                0..10 => store.clips.retain(|clip| clip.body != body(which)),
                10..20 => {
                    store.clips.iter_mut().for_each(|one| one.kept ^= one.body == body(which))
                }
                20..30 => store.paused ^= true,
                30 => store.secrets = Secrets::default(),
                31..40 if which < 5 => {
                    // The same key in each run of the test.
                    store.secrets.key[0] |= 1;
                    store.hide(TEXTS[which])?;
                }
                _ => store.put(body(which), Some(now.to_string()), now),
            }
            Ok(())
        };
        store.turn(now, limits, work).expect("it works");
        match what {
            0..10 => want.retain(|one| one.0 != which),
            10..20 => want.iter_mut().for_each(|one| one.3 ^= one.0 == which),
            20..30 => paused ^= true,
            30 => secrets.clear(),
            31..40 if which < 5 => {
                // The first two are the same but for the space around.
                want.retain(|one| one.0.max(1) != which.max(1));
                secrets.insert(which.max(1));
            }
            _ if paused || secrets.contains(&which.max(1)) => {}
            _ => {
                let had = want.iter().position(|one| one.0 == which).map(|at| want.remove(at));
                let new = || (which, store.clips[0].id.clone(), now, false);
                let (_, id, _, kept) = had.unwrap_or_else(|| {
                    assert!(ids.insert(new().1), "a new id");
                    new()
                });
                want.insert(0, (which, id, now, kept));
            }
        }
        ask(&mut asked, &mut since, jumped);
        let mut stays = stay(&want, widest(&asked), jumped).into_iter();
        want.retain(|_| stays.next() == Some(true));
        let have = store
            .clips
            .iter()
            .map(|clip| (&clip.body, &clip.id, clip.at, clip.kept, clip.from.clone()));
        let bodies = want.iter().map(|one| body(one.0)).collect::<Vec<_>>();
        let listed = bodies
            .iter()
            .zip(&want)
            .map(|(body, one)| (body, &one.1, one.2, one.3, Some(one.2.to_string())));
        assert!(have.eq(listed), "{step}: {want:?} {:?}", store.clips);
        let have = (store.paused, store.secrets.len(), store.jumped);
        assert_eq!(have, (paused, secrets.len(), jumped), "{step}");
        file = Some(serde_json::to_string(&store).expect("JSON"));
    }
}

/// Every file and folder below this one whose name or content has one of these.
fn traces(folder: &Path, words: &[&str]) -> Vec<PathBuf> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let all = all.flat_map(|path| [traces(&path, words), vec![path]].concat());
    let text = |path: &Path| fs::read(path).unwrap_or_default();
    let text = |path: &Path| format!("{path:?}{}", String::from_utf8_lossy(&text(path)));
    all.filter(|path| words.iter().any(|word| text(path).contains(word))).collect()
}

/// The app with all that shows something of a clip, and the command beside it.
// spec: docs/specs/clipboard.md#2,3,6,7,8,10,11,12,13,15,16
// spec: docs/specs/user-data.md#6
#[test]
fn what_goes_is_gone_from_every_file_for_every_program() {
    let home = tempfile::tempdir().expect("a folder");
    let [house, config, user, cache] =
        ["home", "config", "user", "cache"].map(|name| home.path().join(name));
    let (product, first) = (&navgator_product::PRODUCT, crate::first::text);
    let world = Arc::new(Mac::at(product, first, house, config, user, cache.clone()));
    let config = "[[sources]]\nplugin = \"clipboard\"\n[plugins.clipboard]\ntext = true\n";
    world.write(Place::Config, "config.toml", config).expect("written");
    let command = Clipboard { conceal: |_| Ok(true), ..Clipboard::open(&world) };
    let (shelf, folder) = (&command.shelf, &command.shelf.folder);
    let store = || shelf.now().expect("it reads");
    let copy = |body: Body| {
        let now = world.now();
        let put = |store: &mut Store| {
            store.put(body, None, now);
            Ok(())
        };
        shelf.change(put).expect("saved");
    };
    let text = |text: &str| copy(Body::Text(text.to_string()));
    let picture = store::save_picture(folder, include_bytes!("../../../../demo/words.png"));
    let name = picture.expect("saved");
    let (key, png) = (name.trim_end_matches(".png"), folder.join(&name));
    paths::replace(&png.with_extension("txt"), b"hunter2lantern").expect("written");
    let words = ["hunter2lantern", "12ab34", key];
    let link = "https://github.com/ferry/tide?utm_id=hunter2lantern";
    ["\npw  hunter2lantern\nmore", link, "#12ab34"].into_iter().for_each(text);
    copy(Body::Picture { name: name.clone(), width: 9, height: 9 });

    let shows = ["clipboard", "files", "web", "finder", "git", "dev", "apps"];
    let plugins = crate::plugins(&world).into_iter();
    let plugins = plugins.filter(|one| shows.contains(&&*one.info().id));
    let host = Host::start(Arc::clone(&world) as _, plugins.collect());
    let clips = || {
        let catalog = host.catalog();
        let items = catalog.entries.iter().map(|entry| Item::clone(&entry.item));
        items.filter(|item| item.kind == kind::CLIP).collect::<Vec<_>>()
    };
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        let end = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < end, "{what}: {:?}", traces(home.path(), &words));
            thread::sleep(Duration::from_millis(20));
        }
    };
    wait("the text in the picture", &|| clips().iter().any(|item| item.inside.is_some()));
    let icons = Icons::new(Arc::clone(&world) as _, &cache, || {});
    let mut all = clips();
    all.sort_by(|one, other| one.name.cmp(&other.name));
    let names = all.iter().map(|item| item.name.as_str()).collect::<Vec<_>>();
    assert_eq!(names, ["#12ab34", "Picture 9 × 9", link, "pw hunter2lantern"]);
    assert!(!all[2].site.as_ref().expect("a website").trusted, "it asks first");
    let swatch = traces(folder, &["12ab34ff.png"]).pop().expect("a picture of the color");
    assert_eq!(all[0].icon, Some(Icon::File(swatch.display().to_string())));
    let act = |item: &Item, action: &str| {
        let run = |sink| command.run(Some(item), action, &Values::new(), sink);
        match hear(&Cancel::default(), run).last() {
            Ok(Step::Finished(outcome)) => outcome,
            other => panic!("{action}: {other:?}"),
        }
    };
    for (at, action, want) in [
        (1, "copy", "Picture("),
        (0, "as:rgb", "Text(\"rgb(18, 171, 52)\"), paste: true"),
        (2, "clone", "https://github.com/ferry/tide\""),
        (2, "link", "OpenUrl("),
        (3, "paste", "more\"), paste: true"),
        (3, "copy", "more\"), paste: false"),
    ] {
        let then = format!("{:?}", act(&all[at], action).then);
        assert!(then.contains(want), "{action}: {then}");
        assert!(command.actions(&all[at]).iter().any(|one| one.id == action), "{action}");
    }
    for item in &all {
        let wants = Want::item(item);
        wait("an icon", &|| wants.is_empty() || icons.get(&wants, 32).is_some());
        for tab in host.all_tabs(item) {
            let (send, said) = mpsc::channel();
            host.preview(item, &tab, move |said| {
                let _ = send.send(matches!(said, Preview::Done(_)));
            });
            assert!(said.iter().any(|done| done), "a preview");
        }
        host.opened(&item.id).expect("it saves");
        let actions = command.actions(item);
        let away = actions.iter().filter(|one| one.takes_away).map(|one| (&*one.id, &one.confirm));
        assert!(away.eq([("forget", &None)]), "one key and no question");
        let has = ["secret", picture_text::COPY].map(|id| actions.iter().any(|one| one.id == id));
        let text = item.fact("what") != Some("picture");
        assert_eq!((has, command.tabs(item).len()), ([text, !text], 1));
    }
    assert!(traces(&cache, &words).is_empty(), "{:?}", traces(&cache, &words));
    for path in [vec![folder.clone()], traces(folder, &[""])].concat() {
        let about = fs::metadata(&path).expect("there");
        assert!(about.len() == 0 || about.permissions().mode() & 0o077 == 0, "{path:?}");
    }

    // A copy takes the pictures that no clip has, but not one of another program
    // that is about to get its clip.
    for (name, age) in [("new.png", 0), ("lost.png", 99)] {
        let file = fs::File::create(folder.join(name)).expect("a file");
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(age)).expect("set");
    }
    text("kelp");
    let there = [&png, &swatch, &folder.join("new.png"), &folder.join("lost.png")];
    assert_eq!(there.map(|path| path.exists()), [true, true, true, false]);

    // The command marks while the app copies the same again and again.
    thread::scope(|scope| {
        scope.spawn(|| (0..99).for_each(|at| text(["pw  hunter2lantern\nmore", "kelp"][at % 2])));
        for item in &all {
            match item.fact("what") {
                Some("picture") => assert_eq!(act(item, "forget").say, "Forgotten"),
                _ => assert!(act(item, "secret").say.contains("marked for other histories")),
            }
        }
    });
    text("#12ab34");
    let secrets = json!(store().secrets);
    assert!(store().secrets.key != [0; 16] && secrets["prints"][2].as_u64() < Some(1 << 20));
    host.refresh_plugin(ID);
    let ids = all.iter().map(|item| item.id.as_str()).collect::<Vec<_>>();
    let gone = [&words[..], &ids].concat();
    wait("they are gone", &|| clips().len() == 1 && traces(home.path(), &gone).is_empty());

    let scan = || {
        let heard = hear(&Cancel::default(), |sink| command.scan(&Scan::default(), sink));
        let items = heard.items.into_iter().filter_map(|batch| match batch {
            Batch::Put(items) => Some(items),
            _ => None,
        });
        items.flatten().collect::<Vec<_>>()
    };
    let kelp = &clips()[0];
    // What the shelf says and offers then.
    for (action, count, kept, shelf) in [
        ("keep", 1, 1, "What pause forget-secrets forget-all"),
        ("pause", 1, 1, "Paused: resume forget-secrets forget-all"),
        ("forget-all", 1, 1, "Paused: resume forget-secrets forget-all"),
        ("let-go", 1, 0, "Paused: resume forget-secrets forget-all"),
        ("resume", 1, 0, "What pause forget-secrets forget-all"),
        ("forget-secrets", 1, 0, "What pause forget-all"),
        ("forget-all", 0, 0, "What pause forget-all"),
    ] {
        assert_eq!(act(kelp, action).say == "Nothing new is kept", action == "pause");
        let items = scan();
        assert_eq!(command.tabs(&items[0]).len(), 1, "the shelf has a preview");
        let about = items[0].about.as_ref().and_then(|about| about.split(' ').next());
        let offers = command.actions(&items[0]).into_iter().map(|one| one.id);
        let have = about.map(str::to_string).into_iter().chain(offers).collect::<Vec<_>>();
        let keeps = items.iter().filter(|item| item.is(flag::KEPT)).count();
        assert_eq!((items.len() - 1, keeps, &*have.join(" ")), (count, kept, shelf), "{action}");
    }
    // An old one goes without a new copy, once the limits are known and stood a day.
    let anchor = || {
        let old = json!({ "id": "a", "at": 1, "body": { "text": "an anchor" } });
        let asked = json!({ "most": 500, "pictures": 100, "days": 90 });
        let old = json!({ "clips": [old], "seen": world.now(), "rule": { "asked": asked } });
        world.write(Place::User, "clipboard/clips.json", &old.to_string()).expect("written");
    };
    anchor();
    assert_eq!(scan().len(), 2, "nobody told it the limits");
    // At a start with a config that nobody can read, nobody does either.
    world.write(Place::Config, "config.toml", "[plugins.clipboard\ndays = 0").expect("written");
    let app = Arc::new(Clipboard::open(&world));
    let _host = Host::start(Arc::clone(&world) as _, vec![Arc::clone(&app) as _]);
    app.shelf.tidy().expect("it works");
    assert_eq!(traces(folder, &["anchor"]).len(), 1);
    anchor();
    command.configure(&json!({ "text": true })).expect("valid");
    assert!(scan().len() == 1 && traces(folder, &["anchor"]).is_empty());
    fs::write(folder.join("x.txt"), "a lantern").expect("written");
    command.configure(&Value::Null).expect("valid");
    assert!(!folder.join("x.txt").exists(), "off is the start, and nothing is kept");
}

/// What it is, and the other ways to paste it.
// spec: docs/specs/clipboard.md#6
#[test]
fn a_text_says_what_it_is() {
    for (text, want) in [
        ("https://a.example/x?utm_id=1&page=2&si=9#top", "link|https://a.example/x?page=2#top"),
        ("https://a.example/x?q=a%20b", "link|[a.example](https://a.example/x?q=a%20b)"),
        ("see https://a.example", "text"),
        ("#f80", "color|#ff8800|rgb(255, 136, 0)|hsl(32, 100%, 50%)"),
        (
            "hsl(32deg 100% 50% / 50%)",
            "color|#ff880080|rgba(255, 136, 0, 0.5)|hsla(32, 100%, 50%, 0.5)",
        ),
        ("#1234", "text"),
        ("#ééé", "text"),
        ("{\n\"a\":1}", "json|{\n  \"a\": 1\n}|{\"a\":1}"),
        ("", "text"),
        ("{tide}", "text"),
        ("~/code/tidepool", "path"),
        ("// a remark", "code"),
        ("ada@a.example", "mail"),
        ("git@github.com:ferry/tide.git", "text"),
        ("High tide.\nBring boots. ", "text|High tide. Bring boots.|High tide.\nBring boots."),
    ] {
        let what = What::of(text);
        let ways = what.ways(text).into_iter().map(|(_, _, way)| way);
        let have = [what.word().to_string()].into_iter().chain(ways).collect::<Vec<_>>().join("|");
        assert!(have == want || what.word() == "link" && have.contains(&want[5..]), "{have}");
    }
    let repo = |path: &str| what::repo(&format!("https://github.com/{path}").parse().ok()?);
    assert_eq!(repo("ferry/tide.git/pull/7").as_deref(), Some("https://github.com/ferry/tide"));
    assert_eq!(repo("ferry").or(repo("settings/keys")), None);
    // macOS can read the picture of a color.
    let folder = tempfile::tempdir().expect("a folder");
    let file = swatch::save(folder.path(), [255, 136, 0, 255]).expect("saved");
    let data = objc2_foundation::NSData::with_bytes(&fs::read(file).expect("a file"));
    let empty = objc2_app_kit::NSBitmapImageRep::alloc();
    let picture = objc2_app_kit::NSBitmapImageRep::initWithData(empty, &data).expect("a picture");
    assert_eq!((picture.pixelsWide(), picture.pixelsHigh()), (160, 160));
}
