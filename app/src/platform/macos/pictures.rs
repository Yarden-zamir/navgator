//! The pictures of `navgator_local`, as gpui draws them.

use crate::pictures::{Picture, Pictures, Shade, Subject};
use crate::ui::Ui;
use gpui::{App, RenderImage};
use navgator_core::world::World;
use navgator_local::icons::{self, Icons, Want};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

/// Icons take 4 KB each, photos up to some MB.
const MOST_ICONS: usize = 2_000;
const MOST_PHOTOS: usize = 24;
/// Many pictures arrive together. Draw once for all of them.
const BREATH: Duration = Duration::from_millis(30);
/// What was drawn so recently is still on the screen. A text with more
/// pictures than the shelf holds would load them for ever.
const SEEN: Duration = Duration::from_secs(5);

struct Kept {
    picture: Picture,
    used: Instant,
}

struct Shelf {
    kept: HashMap<(Want, u32), Kept>,
    /// Takes what leaves the shelf out of the graphics memory.
    gone: UnboundedSender<Arc<RenderImage>>,
}

struct Local {
    icons: Arc<Icons>,
    shelf: Mutex<Shelf>,
}

/// Give the views real pictures from now on.
pub fn install(world: Arc<dyn World>, cache: &Path, cx: &mut App) {
    let (send, mut news) = unbounded_channel();
    let (gone, mut old) = unbounded_channel();
    let icons = Icons::new(world, cache, move || {
        // Nobody draws any more when the app ends.
        let _ = send.send(());
    });
    let local = Arc::new(Local {
        icons,
        shelf: Mutex::new(Shelf {
            kept: HashMap::new(),
            gone,
        }),
    });
    Ui::change(cx, |ui| ui.pictures = local);
    cx.spawn(async move |cx| {
        while news.recv().await.is_some() {
            cx.background_executor().timer(BREATH).await;
            while news.try_recv().is_ok() {}
            cx.update(|cx| cx.refresh_windows());
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        while let Some(image) = old.recv().await {
            cx.update(|cx| cx.drop_image(image, None));
        }
    })
    .detach();
}

impl Local {
    fn shelf(&self) -> std::sync::MutexGuard<'_, Shelf> {
        self.shelf.lock().expect("no thread panics with the lock")
    }
}

impl Pictures for Local {
    fn get(&self, subject: Subject, px: u32) -> Option<Picture> {
        let wants = match subject {
            Subject::Item(item) => Want::item(item),
            Subject::Icon(icon) => Want::icon(icon).into_iter().collect(),
            Subject::Photo(address) => vec![Want::Photo(address.to_string())],
            Subject::InText(address, folder) => {
                vec![Want::InText(address.to_string(), folder.map(PathBuf::from))]
            }
        };
        let mut shelf = self.shelf();
        let now = Instant::now();
        // A photo is only here and on the disk, an icon also stays in `icons`,
        // which knows what is missing.
        let photo = wants.first().is_some_and(Want::is_photo);
        if photo {
            let first = (wants.first()?.clone(), px);
            if let Some(kept) = shelf.kept.get_mut(&first) {
                kept.used = now;
                return Some(kept.picture.clone());
            }
        }
        let (at, found) = self.icons.find(&wants, px)?;
        // It can be the second best, or another size until this one is there.
        let size = if photo { px } else { found.width };
        let key = (wants[at].clone(), size);
        if let Some(kept) = shelf.kept.get_mut(&key) {
            kept.used = now;
            return Some(kept.picture.clone());
        }
        let picture = picture(&found)?;
        if photo {
            self.icons.release(&key.0, px);
        }
        shelf.keep(key, picture.clone(), now);
        Some(picture)
    }
}

impl Shelf {
    fn keep(&mut self, key: (Want, u32), picture: Picture, now: Instant) {
        let photo = key.0.is_photo();
        let kept = Kept { picture, used: now };
        if let Some(before) = self.kept.insert(key, kept) {
            self.drop(before);
        }
        let most = if photo { MOST_PHOTOS } else { MOST_ICONS };
        let same = |want: &Want| want.is_photo() == photo;
        let mut count = self.kept.keys().filter(|(want, _)| same(want)).count();
        while count > most {
            let kept = self.kept.iter().filter(|((want, _), _)| same(want));
            let oldest = kept.min_by_key(|(_, kept)| kept.used);
            let oldest = oldest.filter(|(_, kept)| now.duration_since(kept.used) > SEEN);
            let oldest = oldest.map(|(key, _)| key.clone());
            let Some(gone) = oldest.and_then(|key| self.kept.remove(&key)) else {
                return;
            };
            self.drop(gone);
            count -= 1;
        }
    }

    fn drop(&self, kept: Kept) {
        // Nobody listens any more when the app ends.
        let _ = self.gone.send(kept.picture.image);
    }
}

fn picture(from: &icons::Picture) -> Option<Picture> {
    let mut bytes = from.rgba.clone();
    for pixel in bytes.as_chunks_mut::<4>().0 {
        // gpui wants blue first.
        pixel.swap(0, 2);
    }
    let buffer = image::RgbaImage::from_raw(from.width, from.height, bytes)?;
    Some(Picture {
        image: Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])),
        shade: match from.shade {
            icons::Shade::Any => Shade::Any,
            icons::Shade::Dark => Shade::Dark,
            icons::Shade::Light => Shade::Light,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_leaves_the_shelf_leaves_the_graphics_memory_at_once() {
        let (gone, mut old) = unbounded_channel();
        let mut shelf = Shelf {
            kept: HashMap::new(),
            gone,
        };
        let one = icons::Picture {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
            shade: icons::Shade::Any,
        };
        let mut keep = |n: usize, now: Instant| {
            let key = (Want::InText(n.to_string(), None), 100);
            shelf.keep(key, picture(&one).expect("a picture"), now);
            shelf.kept.len()
        };
        let start = Instant::now();
        let many = MOST_PHOTOS + 10;
        for n in 0..many {
            assert_eq!(keep(n, start), n + 1, "all of them are on the screen");
        }
        assert!(old.try_recv().is_err());
        assert_eq!(keep(many, start + SEEN * 2), MOST_PHOTOS);
        let dropped = std::iter::from_fn(|| old.try_recv().ok()).count();
        assert_eq!(dropped, many + 1 - MOST_PHOTOS);
        assert_eq!(keep(many, start + SEEN * 2), MOST_PHOTOS);
        assert!(old.try_recv().is_ok(), "the same picture again");
    }
}
