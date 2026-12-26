use navgator_core::plugin::{Info, Plugin};

#[derive(Default)]
pub struct Folders {}

impl Plugin for Folders {
    fn info(&self) -> Info {
        Info {
            id: "folders".to_string(),
            name: "Folders".to_string(),
            ..Info::default()
        }
    }
}
