//! The contract of a plugin. Built-in features, external programs and the demo
//! page all use it; there is no other way in.
//!
//! A plugin has up to four powers: bring items, preview an item, act on an
//! item and create items. Calls that can take time get a [`Sink`]. On the Mac
//! they run on a worker thread and may block; in the browser they must return
//! at once and can send later. A call ends with its sink.

// spec: docs/specs/plugins.md

pub use crate::base::Base;
use crate::{
    command::Command,
    doc::Doc,
    item::{Icon, Item, ItemId, Name},
    name::ActionName,
    popup,
    problem::Problem,
    secret::Secret,
};
use schemars::{schema_for, JsonSchema};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    ops::Deref,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

/// The version of this contract in the JSON protocol.
pub const PROTOCOL: u32 = 1;

/// The plugin of an action that is a [`Command`] of the app itself.
pub const APP: &str = "app";

pub type Values = BTreeMap<String, String>;

pub fn values<const N: usize>(pairs: [(&str, &str); N]) -> Values {
    pairs.map(|(key, value)| (key.to_string(), value.to_string())).into()
}

/// What the user typed into a field, without the space around it.
pub fn typed<'a>(values: &'a Values, field: &str) -> &'a str {
    values.get(field).map_or("", |value| value.trim())
}

/// What a word in `Item::kind` means to a person.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    pub id: String,
    /// Such as "Pull request".
    pub name: String,
    /// A glyph for the corner of the picture. Without one, the picture says
    /// enough, as that of an app does.
    #[serde(default)]
    pub sign: String,
    /// The glyph in place of a picture. Without one, it is the first letter.
    #[serde(default)]
    pub picture: String,
    /// As a part of something, its name says best what that is about. So a
    /// worktree has the title of its pull request.
    #[serde(default)]
    pub titles: bool,
    /// They are copies of what they hang on, such as the worktrees of a repo,
    /// and this fact tells them apart. A folded line then speaks for the copy
    /// that was used last.
    #[serde(default)]
    pub copies: String,
    /// Some are here and some are elsewhere, and that makes a difference: each
    /// side has previews of its own.
    #[serde(default)]
    pub far: bool,
    /// Everyone sees what it is, so its line in a search does not say it.
    #[serde(default)]
    pub obvious: bool,
    /// To copy it means the thing itself, and not its path.
    #[serde(default)]
    pub itself: bool,
    /// To open one makes something else of it, such as a worktree of a branch.
    /// So only what the user says about it keeps it in the list.
    #[serde(default)]
    pub brief: bool,
}

impl Kind {
    pub fn new(id: &str, name: &str, sign: &str) -> Self {
        let [id, name, sign] = [id, name, sign].map(str::to_string);
        Self { id, name, sign, ..Self::default() }
    }

    pub fn picture(self, picture: &str) -> Self {
        Self { picture: picture.to_string(), ..self }
    }

    /// See [`Self::copies`].
    pub fn copies(self, fact: &str) -> Self {
        Self { copies: fact.to_string(), ..self }
    }

    /// See [`Self::titles`].
    pub fn titles(self) -> Self {
        Self { titles: true, ..self }
    }

    /// See [`Self::far`].
    pub fn far(self) -> Self {
        Self { far: true, ..self }
    }

    /// See [`Self::obvious`].
    pub fn obvious(self) -> Self {
        Self { obvious: true, ..self }
    }

    /// See [`Self::itself`].
    pub fn itself(self) -> Self {
        Self { itself: true, ..self }
    }

    /// See [`Self::brief`].
    pub fn brief(self) -> Self {
        Self { brief: true, ..self }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Info {
    /// Discovery failed. Keep the plugin visible even without a source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<Problem>,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub about: String,
    pub icon: Option<Icon>,
    /// The JSON schema of `[[sources]]` entries that use this plugin. The
    /// settings draw a form from it. `None` when it brings no items.
    pub source: Option<Value>,
    /// The JSON schema of `[plugins.<id>]`.
    pub settings: Option<Value>,
    /// Listing takes seconds, for example over a network. The command line then
    /// shows the last known list.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slow: bool,
    /// It answers a search from this Mac within a moment, so it is always asked
    /// and not only when the lists hold little.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub near: bool,
    /// Its items are what the user may want to forget again, such as something
    /// copied. The host writes nothing of them to the disk: no list, and no
    /// preview, also not one that another plugin has of them. So each start
    /// asks the plugin again, which has to answer fast.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    /// Its items are files, so it wants to hear when some of them change. All
    /// others look again from time to time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paths: bool,
    /// It shows a few words over all apps. The keys of [`popup::Style`] join its
    /// settings, and the host reads them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub popup: bool,
    /// What it calls the things that it brings.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<Kind>,
    /// Facts of its items that are names too: a search finds them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    /// Parts of a search, such as `is:dirty`, that it looks up only when the
    /// user asks for them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_request: Vec<String>,
    /// Where its files are, for a plugin that the user can edit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

impl Info {
    pub fn new(id: &str, name: &str, icon: Option<Icon>) -> Self {
        Self { id: id.to_string(), name: name.to_string(), icon, ..Self::default() }
    }

    pub fn about(self, about: impl Into<String>) -> Self {
        Self { about: about.into(), ..self }
    }

    /// It brings these, and its entries have no keys of their own.
    pub fn brings<const N: usize>(self, kinds: [Kind; N]) -> Self {
        Self { source: Self::no_options(), kinds: kinds.into(), ..self }
    }

    /// The settings are what [`settings`] reads as a `T`.
    pub fn settings<T: JsonSchema>(self) -> Self {
        Self { settings: Some(json!(schema_for!(T))), ..self }
    }

    /// See [`Self::near`].
    pub fn near(self) -> Self {
        Self { near: true, ..self }
    }

    /// See [`Self::private`].
    pub fn private(self) -> Self {
        Self { private: true, ..self }
    }

    /// The `source` of a plugin whose entries have no keys of their own.
    pub fn no_options() -> Option<Value> {
        Some(json!({ "type": "object", "properties": {} }))
    }
}

/// `[plugins.<id>]` as a plugin wants it. Without one, it is the usual.
pub fn settings<T: Default + DeserializeOwned>(id: &str, value: &Value) -> Result<T, Problem> {
    let settings = Option::<T>::deserialize(value);
    let settings = settings
        .map_err(|error| Problem::new(format!("[plugins.{id}] is wrong")).because(error))?;
    Ok(settings.unwrap_or_default())
}

/// The `action` of [`Plugin::suggest`] for a field of a `[[sources]]` entry.
/// The settings ask for the fields whose schema says `"suggest": true`.
pub const SOURCE: &str = "source";
/// The same for a field of `[plugins.<id>]`.
pub const SETTINGS: &str = "settings";

/// A look at one `[[sources]]` entry of the config.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scan {
    /// Names the entry. Batches replace only what this scan brought before.
    pub source: String,
    /// The keys of the entry.
    pub options: Value,
    /// Only these paths changed. Empty: look at everything.
    #[serde(default)]
    pub changed: Vec<String>,
    /// The user asked to look again: what the plugin remembers is too old.
    #[serde(default)]
    pub fresh: bool,
    /// The user has not saved this source yet and wants to see what it would
    /// bring. Remember nothing of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trial: bool,
}

/// What a scan found. A failed scan sends a [`Problem`] and changes nothing, so
/// a missing network never deletes an item.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Batch {
    /// Add or update.
    Put(Vec<Item>),
    /// These are gone for sure.
    Gone(Vec<ItemId>),
    /// The scan could not look below these, for example a folder that it may
    /// not read. `Complete` keeps what was there.
    Unsure(Vec<ItemId>),
    /// The list is complete: what this scan did not put is gone.
    Complete,
}

/// A tab of the preview.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    /// Unique in the plugin.
    pub id: String,
    pub title: String,
    pub icon: Option<Icon>,
    /// Higher comes first.
    #[serde(default)]
    pub rank: i32,
    #[serde(default)]
    pub load: Load,
    /// Move to first place once it is ready, unless the user already looked at
    /// another tab.
    #[serde(default)]
    pub promote: bool,
    /// Nobody knows yet whether there is anything to see, such as a website that
    /// a file may name. Load it without showing the tab, and show the tab once a
    /// document came.
    #[serde(default)]
    pub maybe: bool,
}

impl Tab {
    pub fn new(id: &str, title: &str, icon: &str) -> Self {
        let (id, title) = (id.to_string(), title.to_string());
        Self { id, title, icon: Icon::glyph(icon), ..Self::default() }
    }

    pub fn rank(self, rank: i32) -> Self {
        Self { rank, ..self }
    }

    pub fn load(self, load: Load) -> Self {
        Self { load, ..self }
    }

    /// See [`Self::maybe`].
    pub fn maybe(self) -> Self {
        Self { maybe: true, ..self }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Load {
    /// When the selection rests on the item.
    #[default]
    Auto,
    /// Only when the user opens the tab.
    OnOpen,
    /// Only when the user confirms, for example a website of a stranger.
    OnConfirm,
}

/// Something to do with an item, or on its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Action {
    /// Unique in the plugin.
    pub id: String,
    pub label: String,
    pub icon: Option<Icon>,
    /// The plugin that runs it. The host fills it in.
    #[serde(default)]
    pub plugin: String,
    /// Higher comes first.
    #[serde(default)]
    pub rank: i32,
    /// Ask this before the action runs, because it cannot be undone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
    /// Ask for these first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
    /// Values that the action already has.
    #[serde(default, skip_serializing_if = "Values::is_empty")]
    pub values: Values,
    /// The panel stays open after it.
    #[serde(default)]
    pub stay: bool,
    /// It takes the item away, and [`Command::TakeAway`] runs it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub takes_away: bool,
    /// It needs only the folder of an item, as an editor does. So it is also
    /// offered for things that live in a folder or can get one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folder: bool,
    /// After it, the thing has a folder on this Mac, and the outcome selects
    /// it. `hint` says how, such as "makes a worktree first".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gives: bool,
    /// A few words after the label.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
    /// Run it for this item instead. The host fills it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<Name>,
    /// Run this one first, for what it needs. The host fills it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<Box<Action>>,
}

impl Action {
    /// Tell the app to do something, for example as a way out of a problem.
    pub fn command(command: Command) -> Self {
        Self {
            plugin: APP.to_string(),
            stay: true,
            ..Self::new(command.id(), command.title(), command.icon())
        }
    }

    pub fn new(id: &str, label: &str, icon: &str) -> Self {
        Self {
            id: id.to_string(),
            label: label.to_string(),
            icon: Icon::glyph(icon),
            ..Self::default()
        }
    }

    pub fn of(self, plugin: &str) -> Self {
        Self { plugin: plugin.to_string(), ..self }
    }

    /// The name that no other action has.
    pub fn name(&self) -> ActionName {
        ActionName::whole(&self.plugin, &self.id)
    }

    /// The same action, maybe with other values or for another item.
    pub fn is(&self, other: &Self) -> bool {
        (&self.plugin, &self.id) == (&other.plugin, &other.id)
    }

    pub fn rank(self, rank: i32) -> Self {
        Self { rank, ..self }
    }

    pub fn stay(self) -> Self {
        Self { stay: true, ..self }
    }

    /// See [`Self::takes_away`].
    pub fn takes_away(self) -> Self {
        Self { takes_away: true, ..self }
    }

    /// See [`Self::folder`].
    pub fn folder(self) -> Self {
        Self { folder: true, ..self }
    }

    /// See [`Self::gives`].
    pub fn gives(self, hint: &str) -> Self {
        Self { gives: true, hint: hint.to_string(), ..self }
    }

    pub fn confirm(self, question: impl Into<String>) -> Self {
        Self { confirm: Some(question.into()), ..self }
    }

    pub fn fields(self, fields: impl IntoIterator<Item = Field>) -> Self {
        Self { fields: fields.into_iter().collect(), ..self }
    }

    pub fn value(mut self, key: &str, value: impl Into<String>) -> Self {
        self.values.insert(key.to_string(), value.into());
        self
    }

    /// Its own values with those that were given, which count more.
    pub fn with(&self, given: &Values) -> Values {
        let fields = self.fields.iter().filter(|field| !field.value.is_empty());
        let mut values =
            fields.map(|field| (field.id.clone(), field.value.clone())).collect::<Values>();
        values.extend(self.values.clone());
        values.extend(given.clone());
        values
    }

    /// The fields that show and need a value.
    pub fn lacks<'a>(&'a self, values: &'a Values) -> impl Iterator<Item = &'a Field> {
        self.fields.iter().filter(|field| {
            let shows =
                field.only.as_ref().is_none_or(|(key, value)| values.get(key) == Some(value));
            let empty = values.get(&field.id).is_none_or(|value| value.trim().is_empty());
            field.required && shows && empty
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub kind: FieldKind,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub required: bool,
    /// Show the field only while another field has this value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub only: Option<(String, String)>,
    /// Hints for the create sheet: what kinds of typed or pasted text fit this
    /// field. Empty means any text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<String>,
}

impl Field {
    pub fn new(id: &str, label: &str, kind: FieldKind) -> Self {
        Self { id: id.to_string(), label: label.to_string(), kind, ..Self::default() }
    }

    pub fn hint(self, hint: impl Into<String>) -> Self {
        Self { hint: hint.into(), ..self }
    }

    pub fn value(self, value: impl Into<String>) -> Self {
        Self { value: value.into(), ..self }
    }

    pub fn required(self) -> Self {
        Self { required: true, ..self }
    }

    pub fn takes<const N: usize>(self, takes: [&str; N]) -> Self {
        Self { takes: takes.map(str::to_string).to_vec(), ..self }
    }

    /// Only while another field has this value.
    pub fn only(self, field: &str, value: &str) -> Self {
        Self { only: Some((field.to_string(), value.to_string())), ..self }
    }
}

/// What a text can be that the user typed or pasted to make something, as
/// [`Plugin::reads`] says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// Words that a [`Field::takes`], the most specific first.
    pub kinds: Vec<String>,
    /// Its name, when it is something specific. That is a strong signal, which
    /// can take another creator than the default one.
    pub what: Option<String>,
}

impl Reading {
    /// A short name for something new.
    pub const NAME: &str = "name";
    /// Any web address.
    pub const URL: &str = "url";

    pub fn new(what: Option<&str>, kinds: &[&str]) -> Self {
        let kinds = kinds.iter().map(|kind| kind.to_string()).collect();
        Self { kinds, what: what.map(str::to_string) }
    }

    /// What it is when no plugin knows it.
    pub fn plain(text: &str) -> Self {
        match text.trim() {
            "" => Self::default(),
            text if text.starts_with("http://") || text.starts_with("https://") => {
                Self::new(Some("URL"), &[Self::URL])
            }
            _ => Self::new(None, &[Self::NAME]),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FieldKind {
    #[default]
    Text,
    /// Text with suggestions from [`Plugin::suggest`].
    Pick,
    Folder,
    /// One of a few.
    Choice(Vec<Suggestion>),
    Switch,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suggestion {
    pub value: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub about: String,
    pub icon: Option<Icon>,
}

impl Suggestion {
    pub fn new(value: impl Into<String>) -> Self {
        Self { value: value.into(), ..Self::default() }
    }

    pub fn label(self, label: impl Into<String>) -> Self {
        Self { label: label.into(), ..self }
    }

    pub fn about(self, about: impl Into<String>) -> Self {
        Self { about: about.into(), ..self }
    }

    pub fn icon(self, icon: &str) -> Self {
        Self { icon: Icon::glyph(icon), ..self }
    }
}

/// What a form will do with the values that it has now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outlook {
    /// Such as `~/Github/owner/name.branch`.
    pub result: String,
    /// Field id and what is wrong with it.
    pub wrong: Vec<(String, String)>,
}

/// News from a running action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    Say(String),
    /// The action ended.
    Finished(Outcome),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outcome {
    /// One line for the user. Empty when the result speaks for itself.
    pub say: String,
    /// Select this item, for example a new worktree.
    pub select: Option<ItemId>,
    /// Paths that changed, so the host looks at them again.
    pub changed: Vec<String>,
    /// Then do this.
    pub then: Option<Effect>,
}

impl Outcome {
    pub fn say(text: impl Into<String>) -> Self {
        Self { say: text.into(), ..Self::default() }
    }

    pub fn then(self, effect: Effect) -> Self {
        Self { then: Some(effect), ..self }
    }

    pub fn select(self, id: ItemId) -> Self {
        Self { select: Some(id), ..self }
    }

    pub fn changed(self, paths: impl IntoIterator<Item = String>) -> Self {
        Self { changed: paths.into_iter().collect(), ..self }
    }
}

impl From<Effect> for Outcome {
    fn from(effect: Effect) -> Self {
        Self::default().then(effect)
    }
}

/// The result speaks for itself.
impl From<()> for Outcome {
    fn from((): ()) -> Self {
        Self::default()
    }
}

/// Things that only the front end or the system can do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Effect {
    OpenUrl(String),
    Copy(String),
    /// Put it on the clipboard, and with `paste` also into the app that had the
    /// keyboard before.
    Hand {
        what: Hand,
        #[serde(default)]
        paste: bool,
    },
    /// Run a program without a window of ours. It may run as long as it likes,
    /// also when the app is gone.
    Launch {
        program: String,
        #[serde(default)]
        args: Vec<String>,
        folder: Option<String>,
    },
    /// Run a program in a new terminal window. No program: a shell.
    Terminal {
        program: Option<String>,
        #[serde(default)]
        args: Vec<String>,
        folder: Option<String>,
    },
    /// Open a file in the editor of the user, at this line where it can. The
    /// first line is 1.
    Edit {
        path: String,
        #[serde(default)]
        line: Option<usize>,
    },
    /// Show the list with this search.
    Search(String),
    /// Change one setting of the plugin itself, in `[plugins.<id>]` of the
    /// config. The user can take it back like any other change.
    Set {
        name: String,
        value: Value,
    },
    /// Go on with an action, often of another plugin, such as the clone of git.
    /// It has a plugin, an id and values; [`crate::host::Host::complete`] adds
    /// the fields, so the user sees the form with these values in it.
    Action(Box<Action>),
}

impl Effect {
    /// [`Self::Launch`] in the usual folder.
    pub fn launch<T: Into<String>>(program: &str, args: impl IntoIterator<Item = T>) -> Self {
        let args = args.into_iter().map(Into::into).collect();
        Self::Launch { program: program.to_string(), args, folder: None }
    }
}

/// What can go to another app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Hand {
    Text(String),
    /// A text that no clipboard history may keep.
    Secret(Secret),
    /// These files themselves, by their paths.
    Files(Vec<String>),
    /// The picture in this PNG file, not the file.
    Picture(String),
}

/// Tells a plugin that nobody waits for the answer any more.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

pub enum Event<T> {
    Item(T),
    Done(Result<(), Problem>),
}

/// Where a plugin puts its answers, from any thread, now or later.
pub struct Out<T> {
    send: Arc<dyn Fn(Event<T>) + Send + Sync>,
    /// Counts also after a cancel.
    counts: fn(&T) -> bool,
    pub cancel: Cancel,
}

impl<T> Clone for Out<T> {
    fn clone(&self) -> Self {
        Self { send: Arc::clone(&self.send), counts: self.counts, cancel: self.cancel.clone() }
    }
}

impl<T> Out<T> {
    pub fn put(&self, item: T) {
        if !self.cancel.is_cancelled() || (self.counts)(&item) {
            (self.send)(Event::Item(item));
        }
    }
}

/// An [`Out`] with the end of the call. There is one, and each way to end takes
/// it. A plugin that loses it, as in a panic, ends the call with a problem.
pub struct Sink<T> {
    out: Out<T>,
    ended: bool,
}

impl<T> Deref for Sink<T> {
    type Target = Out<T>;

    fn deref(&self) -> &Out<T> {
        &self.out
    }
}

impl<T> Drop for Sink<T> {
    fn drop(&mut self) {
        if !self.ended {
            let lost = Problem::new("The plugin stopped before it was done");
            (self.out.send)(Event::Done(Err(lost
                .because("It broke, or it forgot to say that it is done")
                .try_again())));
        }
    }
}

impl<T> Sink<T> {
    pub fn new(cancel: Cancel, send: impl Fn(Event<T>) + Send + Sync + 'static) -> Self {
        let out = Out { send: Arc::new(send), counts: |_| false, cancel };
        Self { out, ended: false }
    }

    /// These get through although nobody waits any more: what was done is done,
    /// and the user must hear of it.
    pub fn counting(mut self, counts: fn(&T) -> bool) -> Self {
        self.out.counts = counts;
        self
    }

    pub fn done(mut self, result: Result<(), Problem>) {
        self.ended = true;
        (self.out.send)(Event::Done(result));
    }

    /// The only answer, and the end.
    pub fn end(self, result: Result<T, Problem>) {
        self.end_with(|out| result.map(|item| out.put(item)));
    }

    /// The end is how `work` ends, which puts its answers meanwhile.
    pub fn end_with(self, work: impl FnOnce(&Out<T>) -> Result<(), Problem>) {
        let result = work(&self);
        self.done(result);
    }
}

impl Sink<Batch> {
    /// The whole list, and the end.
    pub fn list(self, items: Result<Vec<Item>, Problem>) {
        self.end_with(|out| {
            out.put(Batch::Put(items?));
            out.put(Batch::Complete);
            Ok(())
        });
    }
}

impl Sink<Step> {
    pub fn finish<T: Into<Outcome>>(self, result: Result<T, Problem>) {
        self.end(result.map(|done| Step::Finished(done.into())));
    }
}

/// Finds out what [`Plugin::actions`] has to know. It says whether the plugin
/// offers something else now.
pub type Look = Box<dyn FnOnce() -> bool + Send>;

pub trait Plugin: Send + Sync + 'static {
    fn info(&self) -> Info;

    /// New settings from `[plugins.<id>]`.
    fn configure(&self, _settings: &Value) -> Result<(), Problem> {
        Ok(())
    }

    /// What its popup would be with these settings, which are not saved yet: the
    /// user changes them and wants to see it. Never what they really did.
    fn sample(&self, _settings: &Value) -> Vec<popup::Popup> {
        Vec::new()
    }

    /// Watch what it brings, on a thread of its own. The app calls it once, and
    /// the command line never.
    fn follow(&self, _base: Base) {}

    /// The user opened the panel. Return at once: they wait for it.
    fn shown(&self) {}

    /// The config or the list is another one now, which can have other things to
    /// watch. Return at once.
    fn listed(&self) {}

    /// Bring the items of one source.
    fn scan(&self, _scan: &Scan, sink: Sink<Batch>) {
        sink.done(Ok(()));
    }

    /// Look for `text` beyond the list, in one source. What it puts joins the
    /// list until the next search.
    fn search(&self, _scan: &Scan, _text: &str, sink: Sink<Batch>) {
        sink.done(Ok(()));
    }

    /// The tabs for an item. It runs for each selection: no files, no network.
    fn tabs(&self, _item: &Item) -> Vec<Tab> {
        Vec::new()
    }

    fn preview(&self, _item: &Item, _tab: &str, sink: Sink<Doc>) {
        sink.done(Ok(()));
    }

    /// What can be done with an item, as far as the plugin knows. It runs for
    /// each selection and holds up the window: no files, no network and no
    /// question to the system, which can wait until the user allows something.
    /// [`Self::look`] is the place for these.
    fn actions(&self, _item: &Item) -> Vec<Action> {
        Vec::new()
    }

    /// What [`Self::actions`] should know about this item and has to look up. It
    /// is asked where `actions` is, and the answer runs on a worker. `None` when
    /// there is nothing to look up, or someone does it already.
    fn look(&self, _item: &Item) -> Option<Look> {
        None
    }

    /// Ways to make something new. `near` is the selected item.
    fn creators(&self, _near: Option<&Item>) -> Vec<Action> {
        Vec::new()
    }

    /// What a text is that the user typed or pasted to make something new.
    /// `None` when that is nothing of this plugin. It runs for each key press.
    fn reads(&self, _text: &str) -> Option<Reading> {
        None
    }

    /// Run an action or a creator with its values.
    fn run(&self, _item: Option<&Item>, _action: &str, _values: &Values, sink: Sink<Step>) {
        sink.done(Err(Problem::new("This plugin cannot run actions")));
    }

    /// Values for a field while the user types.
    fn suggest(
        &self,
        _item: Option<&Item>,
        _action: &str,
        _field: &str,
        _values: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        sink.done(Ok(()));
    }

    /// What `run` would do now. It runs for each key press: be quick.
    fn outlook(&self, _item: Option<&Item>, _action: &str, _values: &Values) -> Outlook {
        Outlook::default()
    }
}

/// One line that the host writes to an external plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub protocol: u32,
    /// `[plugins.<id>]` of the config.
    #[serde(default)]
    pub settings: Value,
    #[serde(flatten)]
    pub ask: Ask,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "kebab-case")]
pub enum Ask {
    Scan {
        scan: Question,
    },
    Preview {
        item: Item,
        tab: String,
    },
    Run {
        item: Option<Item>,
        action: String,
        #[serde(default)]
        values: Values,
    },
    Suggest {
        item: Option<Item>,
        action: String,
        field: String,
        #[serde(default)]
        values: Values,
    },
}

/// A scan as a program gets it: one question for the list and for a search.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Question {
    #[serde(flatten)]
    pub scan: Scan,
    /// Search for this text instead of listing.
    pub search: Option<String>,
}

/// One line that an external plugin writes back. The last one is `done` or
/// `failed`; a program that ends with code 0 may leave `done` out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
    Put(Vec<Item>),
    Gone(Vec<ItemId>),
    Unsure(Vec<ItemId>),
    Complete,
    Doc(Doc),
    Say(String),
    Finished(Outcome),
    Suggestions(Vec<Suggestion>),
    Done,
    Failed(Problem),
}
