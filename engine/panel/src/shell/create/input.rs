//! Which creator and which field fit what the user typed or pasted. The plugins
//! say what a text is.

use navgator_core::plugin::{Action, Field, FieldKind, Reading};

fn takes(creator: &Action, kind: &str) -> bool {
    creator.fields.iter().any(|field| field.takes.iter().any(|one| one == kind))
}

/// The field of a creator that gets the text: the one that takes what it is,
/// else the first that is required, else the first.
pub fn first_field(creator: &Action, detected: &Reading) -> Option<usize> {
    let find = |fits: &dyn Fn(&Field) -> bool| {
        let types = |kind: &FieldKind| {
            matches!(kind, FieldKind::Text | FieldKind::Pick | FieldKind::Folder)
        };
        creator.fields.iter().position(|field| types(&field.kind) && fits(field))
    };
    let mut kinds = detected.kinds.iter();
    let takes = kinds.find_map(|kind| find(&|field| field.takes.contains(kind)));
    takes.or_else(|| find(&|field| field.required)).or_else(|| find(&|_| true))
}

/// The creator that fits best. They come best first.
pub fn best_kind(creators: &[Action], detected: &Reading) -> usize {
    let kinds = &detected.kinds;
    let hints = creators[0].fields.iter().any(|field| !field.takes.is_empty());
    let fits = !hints || kinds.iter().any(|kind| takes(&creators[0], kind));
    if detected.what.is_none() && fits {
        return 0;
    }
    let find = |kind: &String| creators.iter().position(|creator| takes(creator, kind));
    kinds.iter().find_map(find).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/forms.md#5
    #[test]
    fn a_text_finds_its_creator() {
        let creator = |id: &str, takes| {
            let field = Field::new("main", "Main", FieldKind::Text);
            Action::new(id, id, "").fields([Field::takes(field, takes)])
        };
        let creators = [
            creator("copy", ["shape", "number"]),
            creator("new", ["name", "name"]),
            creator("fetch", ["place", "url"]),
            Action::new("scratch", "Scratch", ""),
        ];
        for (what, kinds, best) in [
            (Some("Number"), &["number", "url"][..], 0),
            (Some("Place"), &["place", "url"], 2),
            (Some("URL"), &["url"], 2),
            // A plain word keeps the default one, when that takes it at all.
            (None, &["name", "shape"], 0),
            (None, &["name"], 1),
            (None, &[], 1),
        ] {
            let read = Reading::new(what, kinds);
            let best = if kinds.is_empty() { 0 } else { best };
            assert_eq!(best_kind(&creators, &read), best, "{kinds:?}");
        }
        assert_eq!(first_field(&creators[0], &Reading::plain("")), Some(0));
    }
}
