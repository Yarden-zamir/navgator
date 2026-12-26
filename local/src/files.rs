use navgator_core::plugin::{Info, Plugin};

pub mod paths;

#[derive(Default)]
pub struct Files {}

impl Plugin for Files {
    fn info(&self) -> Info {
        Info {
            id: "files".to_string(),
            name: "Files".to_string(),
            ..Info::default()
        }
    }
}
