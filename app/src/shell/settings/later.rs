//! Work that a thread hands back to the view that waits for it.

use gpui::Context;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

type Work<T> = Box<dyn FnOnce(&mut T, &mut Context<T>) + Send>;

pub struct Later<T>(UnboundedSender<Work<T>>);

impl<T> Clone for Later<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: 'static> Later<T> {
    pub fn new(cx: &mut Context<T>) -> Self {
        let (send, mut incoming) = unbounded_channel::<Work<T>>();
        cx.spawn(async move |this, cx| {
            while let Some(work) = incoming.recv().await {
                if this.update(cx, |this, cx| work(this, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        Self(send)
    }

    pub fn run(&self, work: impl FnOnce(&mut T, &mut Context<T>) + Send + 'static) {
        // The view may be closed by now.
        let _ = self.0.send(Box::new(work));
    }
}
