//! What the host needs from the place where it runs: a Mac, a test or a page.

use crate::{plugin::Cancel, problem::Problem};

pub type Job = Box<dyn FnOnce() + Send>;

/// The files of the host. `User` data is made by the user and is never thrown
/// away; `Cache` can go at any time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Config,
    User,
    Cache,
}

pub trait World: Send + Sync + 'static {
    /// Unix seconds.
    fn now(&self) -> i64;

    /// Run `job` soon and return at once: on a worker thread, or in a page
    /// after this turn. Jobs for something the user looks at are `urgent`.
    fn spawn(&self, urgent: bool, job: Job);

    /// `None` when there is no such file.
    fn read(&self, place: Place, name: &str) -> Result<Option<String>, Problem>;

    /// All of it or nothing: a crash never leaves half a file.
    fn write(&self, place: Place, name: &str, text: &str) -> Result<(), Problem>;

    /// Read a file, change it and write it, while no other program does the
    /// same. When `change` fails, the file stays as it is.
    fn change(
        &self,
        place: Place,
        name: &str,
        change: &mut dyn FnMut(Option<String>) -> Result<String, Problem>,
    ) -> Result<(), Problem> {
        let text = change(self.read(place, name)?)?;
        self.write(place, name, &text)
    }

    /// The names of the files in a folder of ours, sorted. None when there is no
    /// such folder.
    fn list(&self, _place: Place, _folder: &str) -> Result<Vec<String>, Problem> {
        Ok(Vec::new())
    }

    /// The full path of a file or folder of ours, there or not. A page has none.
    fn path(&self, _place: Place, _name: &str) -> Option<String> {
        None
    }

    /// How many bytes our files take. It looks at each one, so call it in a job.
    fn size(&self, _place: Place) -> u64 {
        0
    }

    /// Throw away what can be made again. Never what the user made: only
    /// [`Place::Cache`] can go.
    fn clear_cache(&self) -> Result<(), Problem> {
        Ok(())
    }

    /// Run a program to its end and give what it printed. It blocks, so only
    /// call it in a job. A page cannot run programs.
    fn output(
        &self,
        program: &str,
        _args: &[String],
        _folder: Option<&str>,
        _cancel: &Cancel,
    ) -> Result<String, Problem> {
        Err(Problem::new(format!("Cannot run {program} here"))
            .because("Programs only run in the app for the Mac"))
    }

    /// Text that people read, such as `~/x` for a path in the home folder.
    fn show_path(&self, path: &str) -> String {
        path.to_string()
    }
}
