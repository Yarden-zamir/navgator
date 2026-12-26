use navgator_core::plugin::{Info, Plugin};

#[derive(Default)]
pub struct Github {}

impl Plugin for Github {
    fn info(&self) -> Info {
        Info {
            id: "github".to_string(),
            name: "GitHub".to_string(),
            ..Info::default()
        }
    }
}
