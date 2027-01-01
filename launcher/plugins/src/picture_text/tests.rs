use super::*;
use crate::dice::cases;
use std::{collections::BTreeMap, os::unix::fs::PermissionsExt, sync::Weak};

/// Draw a picture with these words.
pub fn draw(path: &Path, words: &str) {
    let plan = path.with_extension("svg");
    let text = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='900' height='200'>\
         <rect width='900' height='200' fill='white'/><text x='30' y='120' font-size='60'>{words}</text></svg>"
    );
    fs::write(&plan, text).expect("written");
    let mut sips = Command::new("/usr/bin/sips");
    sips.args(["-s", "format", "png"]).arg(&plan).arg("--out").arg(path);
    assert!(sips.output().expect("macOS has it").status.success());
    fs::remove_file(plan).expect("ours");
}

/// What happens while a picture is read.
#[derive(Clone)]
enum Meanwhile {
    Nothing,
    Forget,
    Want(Vec<&'static str>),
}

fn want(texts: &Texts, names: &[&str]) {
    let one = |name: &&str| Wanted { key: name.to_string(), path: format!("/tide/{name}").into() };
    texts.want(names.iter().map(one).collect());
}

/// What should be there.
#[derive(Default)]
struct Model {
    texts: HashSet<&'static str>,
    /// The tries of each picture that nobody can read.
    missed: BTreeMap<&'static str, usize>,
    /// Not again before the next start.
    skip: HashSet<&'static str>,
    wanted: Vec<&'static str>,
}

impl Model {
    fn want(&mut self, names: &[&'static str], reads: Option<&str>) {
        self.texts.retain(|name| names.contains(name));
        self.missed.retain(|name, _| names.contains(name));
        self.skip.retain(|name| names.contains(name));
        let new = names.iter().filter(|name| {
            !self.texts.contains(*name) && !self.skip.contains(*name) && Some(**name) != reads
        });
        self.wanted = new.copied().collect();
    }
}

/// Any order of looks at the list, pictures that are read, starts of the app and
/// changes of the setting, also in the middle of a picture.
// spec: docs/specs/picture-text.md#2,4,5
#[test]
fn what_is_kept_is_what_the_pictures_say() {
    const NAMES: &[&str] = &["tide", "moon", "reef", "broken"];
    cases(300, |dice| {
        let folder = tempfile::tempdir().expect("a folder");
        fs::write(folder.path().join("tide.png"), "").expect("written");
        let now = Arc::new(Mutex::new((Meanwhile::Nothing, Weak::<Texts>::new())));
        let start = || {
            let own = Arc::clone(&now);
            let reader = move |path: &Path, cancel: &Cancel, behind: bool| {
                assert!(behind, "all others go first");
                let (meanwhile, texts) = own.held().clone();
                let texts = texts.upgrade().expect("it reads");
                match &meanwhile {
                    Meanwhile::Nothing => {}
                    Meanwhile::Forget => texts.forget(),
                    Meanwhile::Want(names) => want(&texts, names),
                }
                assert_eq!(cancel.is_cancelled(), matches!(meanwhile, Meanwhile::Forget));
                match path.ends_with("broken") {
                    true => Err(Miss::Failed("no picture".to_string())),
                    false => Ok(format!("{}\nat  noon", path.display())),
                }
            };
            let texts = Texts::with(folder.path().to_path_buf(), Box::new(reader));
            now.held().1 = Arc::downgrade(&texts);
            texts
        };
        let (mut texts, mut model) = (start(), Model::default());
        for _ in 0..30 {
            let some = NAMES.iter().copied().filter(|_| dice.roll(3) > 0).collect::<Vec<_>>();
            match dice.roll(8) {
                0 | 1 => {
                    want(&texts, &some);
                    model.want(&some, None);
                }
                2 => {
                    texts = start();
                    model.wanted.clear();
                    model.skip =
                        model.missed.iter().filter(|one| *one.1 >= 3).map(|one| *one.0).collect();
                }
                3 => {
                    texts.forget();
                    model = Model::default();
                }
                _ => {
                    let meanwhile = match dice.roll(6) {
                        0 => Meanwhile::Forget,
                        1 => Meanwhile::Want(some),
                        _ => Meanwhile::Nothing,
                    };
                    now.held().0 = meanwhile.clone();
                    let read = texts.next();
                    if model.wanted.is_empty() {
                        assert_eq!(read, None);
                        continue;
                    }
                    let name = model.wanted.remove(0);
                    let mut stays = true;
                    match meanwhile {
                        Meanwhile::Nothing => {}
                        Meanwhile::Forget => (model, stays) = (Model::default(), false),
                        Meanwhile::Want(names) => {
                            model.want(&names, Some(name));
                            stays = names.contains(&name);
                        }
                    }
                    if stays && name == "broken" {
                        *model.missed.entry(name).or_default() += 1;
                        model.skip.insert(name);
                    } else if stays {
                        model.texts.insert(name);
                    }
                    assert_eq!(read, Some(stays && name != "broken"), "{name}");
                }
            }
            for (name, count) in &model.missed {
                let noted = fs::read_to_string(folder.path().join(format!("{name}.missed")));
                assert_eq!(noted.expect("a note"), count.to_string(), "the tries over all starts");
            }
            let files = fs::read_dir(folder.path()).expect("a folder").flatten();
            let files = files.map(|one| one.file_name().into_string().expect("a name"));
            let own = model.texts.iter().map(|name| format!("{name}.txt"));
            let wanted = own.chain(model.missed.keys().map(|name| format!("{name}.missed")));
            let wanted = wanted.chain(["tide.png".to_string()]).collect::<HashSet<_>>();
            assert_eq!(files.collect::<HashSet<_>>(), wanted);
            for name in NAMES {
                let text = model.texts.contains(name).then(|| format!("/tide/{name} at noon"));
                assert_eq!(texts.get(name).map(|one| one.text().to_string()), text);
            }
        }
    });
}

// spec: docs/specs/picture-text.md#3,6,7
#[test]
fn a_text_is_short_and_only_for_the_user() {
    let all = tempfile::tempdir().expect("a folder");
    let folder = all.path().join("own");
    let long = |_: &Path, _: &Cancel, _: bool| Ok("é".repeat(MOST * 2));
    let texts = Texts::with(folder.clone(), Box::new(long));
    want(&texts, &["a"]);
    assert_eq!(texts.next(), Some(true));
    let text = texts.get("a").expect("a text");
    assert_eq!(text.text().chars().count(), MOST);
    assert!(!format!("{text:?} {texts:?}").contains('é'), "nobody logs it");
    let mode = |path: &Path| fs::metadata(path).expect("there").permissions().mode() & 0o777;
    assert_eq!((mode(&folder), mode(&folder.join("a.txt"))), (0o700, 0o600));

    let done = copied(Ok("high\ntide".to_string())).expect("a text").then;
    let what = Hand::Text("high\ntide".to_string());
    assert_eq!(done, Some(Effect::Hand { what, paste: false }));
    let said = |text| copied(text).expect_err("no text").to_string();
    assert_eq!(said(Ok(" \n".to_string())), "There is no text in this picture");
    assert!(said(Err(Miss::Failed("It took too long".to_string()))).contains("too long"));
}

#[test]
#[ignore = "it reads real pictures and says only numbers: NAVGATOR_PICTURES=<folder>"]
fn speed_of_real_pictures() {
    let Some(folder) = env::var_os("NAVGATOR_PICTURES") else { return };
    let all = fs::read_dir(folder).expect("a folder").flatten().map(|one| one.path());
    for path in all.filter(|path| is_picture(path)).take(10) {
        let read = || read_here(&path).map_or(0, |text| text.chars().count());
        crate::finder::speed::report("letters of a picture", 1, read);
    }
}
