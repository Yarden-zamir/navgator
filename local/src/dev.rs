use navgator_core::plugin::{Info, Plugin};

#[derive(Default)]
pub struct Dev {}

impl Plugin for Dev {
    fn info(&self) -> Info {
        Info {
            id: "dev".to_string(),
            name: "Development".to_string(),
            ..Info::default()
        }
    }
}
