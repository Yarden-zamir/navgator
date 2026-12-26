use navgator_core::plugin::{Info, Plugin};

#[derive(Default)]
pub struct Apps {}

impl Plugin for Apps {
    fn info(&self) -> Info {
        Info {
            id: "apps".to_string(),
            name: "Apps".to_string(),
            ..Info::default()
        }
    }
}
