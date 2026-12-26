use navgator_core::plugin::{Info, Plugin};

#[derive(Default)]
pub struct Web {}

impl Plugin for Web {
    fn info(&self) -> Info {
        Info {
            id: "web".to_string(),
            name: "Websites".to_string(),
            ..Info::default()
        }
    }
}
