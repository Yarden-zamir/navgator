//! What the host needs from the place where it runs: a Mac, a test or a page.

use crate::{plugin::Cancel, problem::Problem, product::Product};

pub type Job = Box<dyn FnOnce() + Send>;

/// The files of the host. `User` data is made by the user and is never thrown
/// away; `Cache` can go at any time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Config,
    User,
    Cache,
}

/// The same in each version, for the names of files in [`Place::Cache`].
pub fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// What a world does not say itself, it passes on to its `inner` one. So a
/// world that only changes how jobs run cannot lose a lock on the way.
pub trait World: Send + Sync + 'static {
    /// The world that this one wraps.
    fn inner(&self) -> Option<&dyn World> {
        None
    }

    /// What runs here.
    fn product(&self) -> &'static Product {
        self.inner().map_or(&Product::BARE, World::product)
    }

    /// Unix seconds.
    fn now(&self) -> i64;

    /// Run `job` soon and return at once: on a worker thread, or in a page
    /// after this turn. Jobs for something the user looks at are `urgent`.
    fn spawn(&self, urgent: bool, job: Job);

    /// `None` when there is no such file.
    fn read(&self, place: Place, name: &str) -> Result<Option<String>, Problem>;

    /// All of it or nothing: a crash never leaves half a file.
    fn write(&self, place: Place, name: &str, text: &str) -> Result<(), Problem>;

    /// Delete a file or a folder of ours, there or not.
    fn remove(&self, place: Place, name: &str) -> Result<(), Problem> {
        self.inner().map_or(Ok(()), |inner| inner.remove(place, name))
    }

    /// Read a file, change it and write it, while no other program does the
    /// same. When `change` fails or changes nothing, nobody writes.
    fn change(
        &self,
        place: Place,
        name: &str,
        change: &mut dyn FnMut(Option<String>) -> Result<String, Problem>,
    ) -> Result<(), Problem> {
        if let Some(inner) = self.inner() {
            return inner.change(place, name, change);
        }
        let old = self.read(place, name)?;
        let text = change(old.clone())?;
        match old.is_some_and(|old| old == text) {
            true => Ok(()),
            false => self.write(place, name, &text),
        }
    }

    /// Copy a file as it is, also one that is no text. `false` when `to` is
    /// there already.
    fn copy(&self, place: Place, from: &str, to: &str) -> Result<bool, Problem> {
        if let Some(inner) = self.inner() {
            return inner.copy(place, from, to);
        }
        if self.read(place, to)?.is_some() {
            return Ok(false);
        }
        let text = self.read(place, from)?.unwrap_or_default();
        self.write(place, to, &text)?;
        Ok(true)
    }

    /// The config for a place that has none yet.
    fn first_config(&self) -> Result<String, Problem> {
        self.inner().map_or(Ok(String::new()), World::first_config)
    }

    /// The names of the files in a folder of ours, sorted. None when there is no
    /// such folder.
    fn list(&self, place: Place, folder: &str) -> Result<Vec<String>, Problem> {
        self.inner().map_or(Ok(Vec::new()), |inner| inner.list(place, folder))
    }

    /// The full path of a file or folder of ours, there or not. A page has none.
    fn path(&self, place: Place, name: &str) -> Option<String> {
        self.inner()?.path(place, name)
    }

    /// How many bytes our files take. It looks at each one, so call it in a job.
    fn size(&self, place: Place) -> u64 {
        self.inner().map_or(0, |inner| inner.size(place))
    }

    /// Throw away what can be made again. Never what the user made: only
    /// [`Place::Cache`] can go.
    fn clear_cache(&self) -> Result<(), Problem> {
        self.inner().map_or(Ok(()), World::clear_cache)
    }

    /// Run a program to its end and give what it printed. It blocks, so only
    /// call it in a job. A page cannot run programs.
    fn output(
        &self,
        program: &str,
        args: &[String],
        folder: Option<&str>,
        cancel: &Cancel,
    ) -> Result<String, Problem> {
        if let Some(inner) = self.inner() {
            return inner.output(program, args, folder, cancel);
        }
        Err(Problem::new(format!("Cannot run {program} here"))
            .because("Programs only run in the app for the Mac"))
    }

    /// Text that people read, such as `~/x` for a path in the home folder.
    fn show_path(&self, path: &str) -> String {
        self.inner().map_or_else(|| path.to_string(), |inner| inner.show_path(path))
    }
}

#[cfg(test)]
mod tests {
    /// Another number would lose what the cache has.
    #[test]
    fn a_name_in_the_cache_stays() {
        let [empty, one] = ["", "a"].map(super::hash);
        assert_eq!((empty, one), (0xcbf2_9ce4_8422_2325, 0xaf63_dc4c_8601_ec8c));
    }
}
