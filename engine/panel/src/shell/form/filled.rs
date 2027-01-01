//! What the user does with a field, by key or by mouse, and what a form makes
//! of it.

use super::{fields::Fields, plan::Shape};
use crate::components::click;
use gpui::{App, ClickEvent, Context, EntityId, Window};
use navgator_core::query;
use std::rc::Rc;

/// What the user did with a field, by key or by mouse.
#[derive(Clone, Debug, PartialEq)]
pub enum Did {
    /// The text field has the key.
    Text,
    Nothing,
    /// The text of a field changed.
    Changed,
    /// A click into this text field.
    Into(EntityId),
    /// To the next field, or to the one before.
    Go(isize),
    /// Another value of a choice.
    Turn(usize, isize),
    /// This one of many goes in or out.
    Flip(usize, usize),
    /// Space, on a choice.
    Next(usize),
    /// Put this text into the field.
    Insert(usize, String),
    /// Take one out of the list.
    Drop(usize, usize),
    /// Take this suggestion.
    Accept(usize),
    /// Do what the field is for.
    Press(usize),
    Submit,
    /// A digit for a number, or away with the last one.
    Digit(usize, Option<char>),
    /// A page up or down, without another field.
    Page(isize),
    /// To the first or the last field.
    Edge(isize),
    /// The mouse is over this field, or not any more.
    Over(usize, bool),
}

/// Something with a form. It gets one behavior for keys and mouse.
pub trait Filled: Sized + 'static {
    fn fields(&mut self) -> Option<&mut Fields>;
    /// Ask what the values lead to and what can follow. `changed` is false when
    /// only the keyboard went to another field.
    fn ask(&mut self, changed: bool, window: &mut Window, cx: &mut Context<Self>);
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>);
    /// Give the keyboard to the active field.
    fn refocus(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn press(&mut self, _at: usize, _: &mut Window, _: &mut Context<Self>) {}

    fn accept(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(fields) = self.fields() {
            let one = fields.suggestions.all.get(at);
            if let Some(value) = one.map(|one| one.value.clone()) {
                fields.accept(&value, window, cx);
            }
        }
        self.ask(true, window, cx);
        self.refocus(window, cx);
    }

    /// `false` lets the text field have the key.
    fn did(&mut self, did: Did, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(fields) = self.fields() else { return false };
        // The keyboard goes where the mouse is.
        if let Did::Turn(at, _)
        | Did::Flip(at, _)
        | Did::Next(at)
        | Did::Insert(at, _)
        | Did::Drop(at, _)
        | Did::Digit(at, _)
        | Did::Press(at) = did
        {
            fields.active = at;
        }
        let active = fields.active;
        match did {
            Did::Text => return false,
            Did::Nothing => cx.notify(),
            Did::Changed => self.ask(true, window, cx),
            Did::Into(input) => {
                if fields.go_into(input) {
                    self.ask(false, window, cx);
                }
            }
            Did::Accept(at) => self.accept(at, window, cx),
            Did::Submit => self.submit(window, cx),
            Did::Press(at) => {
                self.press(at, window, cx);
                cx.notify();
            }
            Did::Over(at, over) => {
                if over || fields.over == Some(at) {
                    fields.over = over.then_some(at);
                    cx.notify();
                }
            }
            Did::Page(by) => {
                fields.page(by);
                cx.notify();
            }
            Did::Go(by) | Did::Edge(by) => {
                match did {
                    Did::Go(_) => fields.walk(by, cx),
                    _ => fields.edge(by, cx),
                }
                self.ask(false, window, cx);
                self.refocus(window, cx);
            }
            edit => {
                let text = fields.all[active].text(cx);
                let field = &mut fields.all[active];
                match edit {
                    Did::Turn(_, by) => field.turn(by),
                    Did::Digit(_, digit) => field.digit(digit),
                    Did::Flip(_, index) => field.flip(index),
                    Did::Insert(_, more) => {
                        let apart = text.is_empty() || text.ends_with([' ', '/', '=', '"', '\'']);
                        let gap = field.plan.shape == Shape::Words && !apart;
                        let gap = if gap { " " } else { "" };
                        fields.set_text(active, &format!("{text}{gap}{more}"), window, cx);
                    }
                    Did::Drop(_, index) if field.plan.shape == Shape::Query => {
                        if let Some((place, _)) = query::told(&text).into_iter().nth(index) {
                            let (before, after) = (&text[..place.start], &text[place.end..]);
                            let rest = format!("{}{after}", before.trim_end());
                            fields.set_text(active, rest.trim_start(), window, cx);
                        }
                    }
                    Did::Drop(_, index) => {
                        let all = field.value.as_array_mut().filter(|all| index < all.len());
                        all.map(|all| all.remove(index));
                    }
                    _ => field.next(),
                }
                self.ask(true, window, cx);
                self.refocus(window, cx);
            }
        }
        true
    }
}

/// Brings what the mouse does with a field to its form.
#[derive(Clone)]
pub struct Hear(Rc<Tell>);

type Tell = dyn Fn(Did, &mut Window, &mut App);

pub fn hear<T: Filled>(cx: &Context<T>) -> Hear {
    let this = cx.weak_entity();
    Hear(Rc::new(move |did, window, cx| {
        // Without its form, a field is gone.
        let _ = this.update(cx, |this, cx| this.did(did, window, cx));
    }))
}

impl Hear {
    /// For the click that does this.
    pub fn on(&self, did: Did) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let hear = Rc::clone(&self.0);
        click(move |window, cx| hear(did.clone(), window, cx))
    }

    pub fn tell(&self, did: Did, window: &mut Window, cx: &mut App) {
        (self.0)(did, window, cx);
    }
}
