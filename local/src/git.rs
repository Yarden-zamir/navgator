use navgator_core::plugin::{Info, Plugin};

#[derive(Default)]
pub struct Git {}

impl Plugin for Git {
    fn info(&self) -> Info {
        Info {
            id: "git".to_string(),
            name: "Git".to_string(),
            ..Info::default()
        }
    }
}
