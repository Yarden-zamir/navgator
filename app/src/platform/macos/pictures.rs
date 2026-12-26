//! The pictures of `navgator_local`, as gpui draws them.

use crate::pictures::{Picture, Pictures, Shade, Subject};
use crate::ui::Ui;
use gpui::{App, RenderImage};
use navgator_core::world::World;
use navgator_local::icons::{self, Icons, Want};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Icons take 4 KB each, photos up to some MB.
const MOST_ICONS: usize = 2_000;
const MOST_PHOTOS: usize = 24;
/// Many pictures arrive together. Draw once for all of them.
const BREATH: Duration = Duration::from_millis(30);

struct Kept {
    picture: Picture,
    used: u64,
}

#[derive(Default)]
struct Shelf {
    kept: HashMap<(Want, u32), Kept>,
    turn: u64,
    /// They left the shelf, but the graphics memory still has them.
    dropped: Vec<Arc<RenderImage>>,
}

struct Local {
    icons: Arc<Icons>,
    shelf: Mutex<Shelf>,
}

/// Give the views real pictures from now on.
pub fn install(world: Arc<dyn World>, cache: &Path, cx: &mut App) {
    let (send, mut news) = tokio::sync::mpsc::unbounded_channel();
    let icons = Icons::new(world, cache, move || {
        // Nobody draws any more when the app ends.
        let _ = send.send(());
    });
    let local = Arc::new(Local {
        icons,
        shelf: Mutex::default(),
    });
    let pictures = Arc::clone(&local);
    Ui::change(cx, |ui| ui.pictures = pictures);
    cx.spawn(async move |cx| {
        while news.recv().await.is_some() {
            cx.background_executor().timer(BREATH).await;
            while news.try_recv().is_ok() {}
            cx.update(|cx| {
                let dropped = std::mem::take(&mut local.shelf().dropped);
                for image in dropped {
                    cx.drop_image(image, None);
                }
                cx.refresh_windows();
            });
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
        };
        let mut shelf = self.shelf();
        shelf.turn += 1;
        let turn = shelf.turn;
        // A photo is only here and on the disk, an icon also stays in `icons`,
        // which knows what is missing.
        let photo = matches!(subject, Subject::Photo(_));
        if photo {
            let first = (wants.first()?.clone(), px);
            if let Some(kept) = shelf.kept.get_mut(&first) {
                kept.used = turn;
                return Some(kept.picture.clone());
            }
        }
        let (at, found) = self.icons.find(&wants, px)?;
        // It can be the second best, or another size until this one is there.
        let size = if photo { px } else { found.width };
        let key = (wants[at].clone(), size);
        if let Some(kept) = shelf.kept.get_mut(&key) {
            kept.used = turn;
            return Some(kept.picture.clone());
        }
        let picture = picture(&found)?;
        if photo {
            self.icons.release(&key.0, px);
        }
        shelf.keep(key, picture.clone(), turn);
        Some(picture)
    }
}

impl Shelf {
    fn keep(&mut self, key: (Want, u32), picture: Picture, turn: u64) {
        let photo = matches!(key.0, Want::Photo(_));
        let kept = Kept {
            picture,
            used: turn,
        };
        self.kept.insert(key, kept);
        let same = |want: &Want| matches!(want, Want::Photo(_)) == photo;
        let most = if photo { MOST_PHOTOS } else { MOST_ICONS };
        if self.kept.keys().filter(|(want, _)| same(want)).count() > most {
            let oldest = self
                .kept
                .iter()
                .filter(|((want, _), _)| same(want))
                .min_by_key(|(_, kept)| kept.used)
                .map(|(key, _)| key.clone());
            if let Some(gone) = oldest.and_then(|key| self.kept.remove(&key)) {
                self.dropped.push(gone.picture.image);
            }
        }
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
