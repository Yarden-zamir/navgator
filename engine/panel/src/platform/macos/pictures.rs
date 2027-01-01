//! The pictures of `navgator_mac`, as gpui draws them.

use crate::{
    pictures::{Picture, Pictures, Shade, Subject},
    ui::Ui,
};
use gpui::{App, RenderImage};
use navgator_core::world::World;
use navgator_mac::icons::{self, Draws, Icons, Want};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

/// Many pictures arrive together. Draw once for all of them.
const BREATH: Duration = Duration::from_millis(30);

struct Local {
    news: UnboundedSender<()>,
    /// Takes what nobody needs out of the graphics memory.
    gone: UnboundedSender<Arc<RenderImage>>,
}

impl Draws for Local {
    type Own = Picture;

    fn own(&self, from: icons::Picture) -> Option<Picture> {
        let mut bytes = from.rgba;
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

    // Nobody listens to these two any more when the app ends.
    fn gone(&self, own: Picture) {
        let _ = self.gone.send(own.image);
    }

    fn news(&self) {
        let _ = self.news.send(());
    }
}

/// Give the views real pictures from now on.
pub fn install(world: Arc<dyn World>, cache: &Path, cx: &mut App) {
    let (news, mut came) = unbounded_channel();
    let (gone, mut old) = unbounded_channel();
    let pictures = Arc::new(Shown(Icons::new(world, cache, Local { news, gone })));
    Ui::change(cx, |ui| ui.pictures = pictures);
    cx.spawn(async move |cx| {
        while came.recv().await.is_some() {
            cx.background_executor().timer(BREATH).await;
            while came.try_recv().is_ok() {}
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

struct Shown(Arc<Icons<Local>>);

impl Pictures for Shown {
    fn get(&self, subject: Subject, px: u32) -> Option<Picture> {
        let wants = match subject {
            Subject::Item(item) => Want::item(item),
            Subject::Icon(icon) => Want::icon(icon).into_iter().collect(),
            Subject::Photo(address) => vec![Want::Photo(address.to_string())],
            Subject::InText(address, folder) => {
                vec![Want::InText(address.to_string(), folder.map(PathBuf::from))]
            }
        };
        self.0.get(&wants, px)
    }
}
