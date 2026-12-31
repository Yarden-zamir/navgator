use super::*;
use objc2::AnyThread;
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace, NSFont,
    NSFontAttributeName, NSGraphicsContext, NSRectFill, NSStringDrawing,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use std::os::unix::fs::PermissionsExt;

/// Draw a picture with these words.
pub fn draw(path: &Path, words: &str) {
    autoreleasepool(|_| {
        let size = NSSize::new(900., 300.);
        // SAFETY: a new picture with 8 bits for each of four colors, which
        // only this thread draws in.
        unsafe {
            let picture = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(), std::ptr::null_mut(), 900, 300, 8, 4, true, false,
                NSDeviceRGBColorSpace, 0, 0,
            )
            .expect("a picture");
            let board = NSGraphicsContext::graphicsContextWithBitmapImageRep(&picture);
            NSGraphicsContext::saveGraphicsState_class();
            NSGraphicsContext::setCurrentContext(board.as_deref());
            NSColor::whiteColor().setFill();
            NSRectFill(NSRect::new(NSPoint::ZERO, size));
            let font = NSFont::systemFontOfSize(40.);
            let look = NSDictionary::from_slices(&[NSFontAttributeName], &[&***font]);
            NSString::from_str(words)
                .drawAtPoint_withAttributes(NSPoint::new(30., 60.), Some(&look));
            NSGraphicsContext::restoreGraphicsState_class();
            let png = picture
                .representationUsingType_properties(
                    NSBitmapImageFileType::PNG,
                    &NSDictionary::new(),
                )
                .expect("a file");
            fs::write(path, png.to_vec()).expect("written");
        }
    });
}

fn wanted(key: &str) -> Wanted {
    Wanted { key: key.to_string(), path: PathBuf::from(format!("/tide/{key}.png")) }
}

/// Reads the name of each picture, and fails for a broken one.
fn texts(folder: &Path) -> Arc<Texts> {
    let reader = |path: &Path, _: &Cancel, _: bool| {
        let name = path.file_stem().expect("a name").to_string_lossy().into_owned();
        match name.as_str() {
            "broken" => Err(Miss::Failed("no picture".to_string())),
            _ => Ok(format!("{name}\nat  noon")),
        }
    };
    Texts::with(folder.to_path_buf(), Box::new(reader))
}

fn read_all(texts: &Texts) -> usize {
    std::iter::from_fn(|| texts.next()).count()
}

// spec: docs/specs/picture-text.md#1
#[test]
fn macos_reads_what_is_drawn() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("a.png");
    draw(&path, "Lantern harbor 4821\nThe ferry leaves at noon");
    let text = read_here(&path).expect("readable");
    for word in ["Lantern", "harbor", "4821", "ferry", "noon"] {
        assert!(text.contains(word), "{word} in {text:?}");
    }
    draw(&path, "");
    assert_eq!(read_here(&path), Ok(String::new()));
    fs::write(&path, "no picture").expect("written");
    assert!(read_here(&path).is_err());
}

// spec: docs/specs/picture-text.md#2,3
#[test]
fn each_picture_is_read_once_and_only_the_user_can_read_the_text() {
    let folder = tempfile::tempdir().expect("a folder");
    let own = folder.path().join("own");
    let first = texts(&own);
    first.want(vec![wanted("new"), wanted("old")]);
    assert_eq!(first.next(), Some(true));
    assert!(first.get("new").is_some() && first.get("old").is_none(), "the newest first");
    assert_eq!(read_all(&first), 1);
    assert_eq!(first.get("old").expect("a text").text(), "old at noon");
    let mode = |path: &Path| fs::metadata(path).expect("there").permissions().mode() & 0o777;
    assert_eq!((mode(&own), mode(&own.join("new.txt"))), (0o700, 0o600));
    let again = texts(&own);
    again.want(vec![wanted("new"), wanted("old")]);
    assert_eq!(read_all(&again), 0, "also after a restart");
    assert!(!format!("{:?} {again:?}", again.get("new")).contains("noon"), "nobody logs it");
}

// spec: docs/specs/picture-text.md#4
#[test]
fn a_broken_picture_is_not_tried_for_ever() {
    let folder = tempfile::tempdir().expect("a folder");
    let tried = (0..6).map(|_| {
        let texts = texts(folder.path());
        texts.want(vec![wanted("broken")]);
        let count = read_all(&texts);
        texts.want(vec![wanted("broken")]);
        assert_eq!(read_all(&texts), 0, "once for each start");
        count
    });
    assert_eq!(tried.collect::<Vec<_>>(), [1, 1, 1, 0, 0, 0]);
}

// spec: docs/specs/picture-text.md#5
#[test]
fn a_text_goes_with_its_picture_and_with_the_setting() {
    let folder = tempfile::tempdir().expect("a folder");
    let names = || {
        let all = fs::read_dir(folder.path()).expect("a folder").flatten();
        let mut all =
            all.map(|one| one.file_name().into_string().expect("a name")).collect::<Vec<_>>();
        all.sort();
        all
    };
    let first = texts(folder.path());
    fs::write(folder.path().join("tide.png"), "").expect("written");
    first.want(vec![wanted("tide"), wanted("moon"), wanted("broken")]);
    read_all(&first);
    assert_eq!(names(), ["broken.missed", "moon.txt", "tide.png", "tide.txt"]);
    // The next start, and the picture went meanwhile.
    let next = texts(folder.path());
    next.want(vec![wanted("tide")]);
    assert_eq!(names(), ["tide.png", "tide.txt"]);
    assert!(next.get("moon").is_none());
    next.forget();
    assert_eq!(names(), ["tide.png"], "only what is ours");
    assert!(next.get("tide").is_none());
}

// spec: docs/specs/picture-text.md#5
#[test]
fn what_is_read_while_the_setting_goes_off_is_not_kept() {
    let folder = tempfile::tempdir().expect("a folder");
    let slot = Arc::new(OnceLock::<std::sync::Weak<Texts>>::new());
    let own = Arc::clone(&slot);
    let reader = move |_: &Path, cancel: &Cancel, _: bool| {
        own.get().and_then(std::sync::Weak::upgrade).expect("texts").forget();
        assert!(cancel.is_cancelled());
        Ok("tide".to_string())
    };
    let texts = Texts::with(folder.path().to_path_buf(), Box::new(reader));
    slot.set(Arc::downgrade(&texts)).expect("once");
    texts.want(vec![wanted("a")]);
    assert_eq!(texts.next(), Some(false));
    assert!(texts.get("a").is_none());
    assert_eq!(fs::read_dir(folder.path()).expect("a folder").count(), 0);
}

// spec: docs/specs/picture-text.md#2,5
#[test]
fn a_look_at_the_list_while_one_is_read_does_not_read_it_again() {
    for stays in [true, false] {
        let folder = tempfile::tempdir().expect("a folder");
        let slot = Arc::new(OnceLock::<std::sync::Weak<Texts>>::new());
        let own = Arc::clone(&slot);
        let reader = move |_: &Path, _: &Cancel, _: bool| {
            let texts = own.get().and_then(std::sync::Weak::upgrade).expect("texts");
            texts.want(if stays { vec![wanted("a")] } else { Vec::new() });
            Ok("tide".to_string())
        };
        let texts = Texts::with(folder.path().to_path_buf(), Box::new(reader));
        slot.set(Arc::downgrade(&texts)).expect("once");
        texts.want(vec![wanted("a")]);
        assert_eq!(read_all(&texts), 1);
        assert_eq!(texts.get("a").is_some(), stays, "the picture can go meanwhile");
        let files = fs::read_dir(folder.path()).expect("a folder").count();
        assert_eq!(files, usize::from(stays));
    }
}

// spec: docs/specs/picture-text.md#6
#[test]
fn a_long_text_is_cut_for_the_list() {
    let folder = tempfile::tempdir().expect("a folder");
    let long = |_: &Path, _: &Cancel, _: bool| Ok("é".repeat(MOST * 2));
    let texts = Texts::with(folder.path().to_path_buf(), Box::new(long));
    texts.want(vec![wanted("a")]);
    read_all(&texts);
    assert_eq!(texts.get("a").expect("a text").text().chars().count(), MOST);
}

// spec: docs/specs/picture-text.md#7
#[test]
fn a_copy_says_when_there_is_nothing_to_copy() {
    let done = copied(Ok("high\ntide".to_string())).expect("a text");
    let text = Hand::Text("high\ntide".to_string());
    assert_eq!(done.then, Some(Effect::Hand { what: text, paste: false }));
    let said = |text| copied(text).expect_err("no text").to_string();
    assert_eq!(said(Ok(" \n".to_string())), "There is no text in this picture");
    assert!(said(Err(Miss::Failed("It took too long".to_string()))).contains("too long"));
}

#[test]
#[ignore = "it reads real pictures and says only numbers: NAVGATOR_PICTURES=<folder>"]
fn speed_of_real_pictures() {
    let folder = PathBuf::from(env::var_os("NAVGATOR_PICTURES").expect("a folder"));
    let all = fs::read_dir(folder).expect("a folder").flatten().map(|one| one.path());
    for path in all.filter(|path| is_picture(path)).take(10) {
        let start = Instant::now();
        let letters = read_here(&path).map(|text| text.chars().count());
        println!("{:?} letters in {:?}", letters.ok(), start.elapsed());
    }
}
