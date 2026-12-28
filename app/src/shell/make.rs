//! `navgator create`: a shell waits for the path of what the user makes. The
//! shell goes there itself, so nothing opens in the end.

use super::{Answer, Overlay, Shell};
use gpui::{Context, Window};
use navgator_core::{plugin::Outcome, problem::Problem, remote::Reply};
use std::sync::Arc;

/// Dropping it tells the shell that there is nothing.
pub(super) struct Making {
    answer: Answer,
    /// The run that makes it. `None` while the user still fills in the form, or
    /// when one action handed over to the next one.
    pub run: Option<u64>,
}

/// Which run a shell may wait for: the one of the sheet that it opened, and the
/// next step of that one. Never another one that starts meanwhile.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum For {
    Shell,
    Nobody,
}

impl Shell {
    pub(super) fn make(
        &mut self,
        text: &str,
        near: Option<String>,
        answer: Answer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.is_some() {
            self.close(window, cx);
        }
        self.show(window, cx);
        let known = near.is_some_and(|path| self.go_near(&path, window, cx));
        // Another project that happens to be selected has nothing to do with it.
        let item = self.list.read(cx).item().filter(|_| known).cloned();
        self.create_sheet_near(item.map(Arc::new), None, window, cx);
        if !matches!(self.overlay, Some(Overlay::Create(_))) {
            answer(Reply::Failed(Problem::new("There is nothing to create")));
            return self.dismiss(true, window, cx);
        }
        self.picking = None;
        self.making = Some(Making { answer, run: None });
        if text.is_empty() {
            return;
        }
        if let Some(form) = self.form() {
            form.fields.set_text(0, text, window, cx);
        }
        self.form_changed(window, cx);
    }

    /// The shell waits for this run.
    pub(super) fn makes(&self, id: u64) -> bool {
        self.making.as_ref().is_some_and(|one| one.run == Some(id))
    }

    /// The user closed the dialog. `false` when no shell waited for it.
    pub(super) fn stop_making(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let made = self.making.take().is_some();
        if made {
            self.dismiss(true, window, cx);
        }
        made
    }

    /// It is there: tell the shell where, and leave.
    pub(super) fn made(&mut self, outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        let catalog = self.host.catalog();
        let path = outcome.select.as_ref().and_then(|id| {
            let known = || catalog.get(id)?.item.path.clone();
            id.on_disk().map(str::to_string).or_else(known)
        });
        let reply = path.map(Reply::Made).unwrap_or_else(|| {
            let title = match outcome.say.is_empty() {
                true => "It is done".to_string(),
                false => outcome.say,
            };
            Reply::Failed(Problem::new(title).because("It has no folder to go to."))
        });
        self.end_making(reply, window, cx);
    }

    pub(super) fn end_making(&mut self, reply: Reply, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(making) = self.making.take() {
            (making.answer)(reply);
        }
        self.dismiss(true, window, cx);
    }
}
