//! The config file and the plugins in its folder, while the app runs.

use super::{Change, Host};
use crate::{
    config::{Config, Source, FILE},
    plugin::{Info, Plugin},
    popup::{Ask, Style},
    problem::Problem,
    sync::{Held, Shared},
    world::{Place, World},
};
use serde_json::Value;
use std::{collections::HashSet, sync::Arc};

impl Host {
    pub(super) fn read_config(&self) -> Result<Config, Problem> {
        let text = self.world.read(Place::Config, FILE)?;
        Config::parse(text.as_deref().unwrap_or_default(), self.world.product())
    }

    /// Check, save and use a new config text.
    pub fn write_config(self: &Arc<Self>, text: &str) -> Result<(), Problem> {
        let config = Config::parse(text, self.world.product())?;
        self.world.write(Place::Config, FILE, text)?;
        self.change_config(config);
        Ok(())
    }

    /// Change one value of the config, such as `look.theme`. The rest of the
    /// file stays as the user wrote it.
    pub fn set_config(self: &Arc<Self>, path: &str, value: &Value) -> Result<(), Problem> {
        self.edit_config(&mut |text| crate::edit::set_path(text, path, value))
    }

    /// Change the config from what is in the file now, while no other program
    /// does the same. When `change` fails, or its result is no config, the file
    /// stays as it is.
    pub fn edit_config(
        self: &Arc<Self>,
        change: &mut dyn FnMut(&str) -> Result<String, Problem>,
    ) -> Result<(), Problem> {
        let mut config = None;
        self.world.change(Place::Config, FILE, &mut |text| {
            let text = change(&text.unwrap_or_default())?;
            config = Some(Config::parse(&text, self.world.product())?);
            Ok(text)
        })?;
        if let Some(config) = config {
            self.change_config(config);
        }
        Ok(())
    }

    /// Put the config aside and start with a new one. Gives the name of the old
    /// file.
    pub fn fresh_config(self: &Arc<Self>) -> Result<Option<String>, Problem> {
        let aside = start_over(&*self.world)?;
        self.change_config(self.read_config()?);
        Ok(aside)
    }

    /// Read the file again after another program changed it.
    pub fn reload_config(self: &Arc<Self>) -> Result<(), Problem> {
        let config = self.read_config()?;
        // Our own change comes back as news of the disk.
        if config != *self.config() {
            self.change_config(config);
        }
        Ok(())
    }

    /// Look again only where the change counts: another theme brings no items.
    fn change_config(self: &Arc<Self>, config: Config) {
        let due = self.use_config(config);
        self.look(&[], false, |found, _| due.contains(&found.number));
        self.later();
    }

    /// Gives the numbers of the sources that need a look.
    pub(super) fn use_config(&self, config: Config) -> Vec<u64> {
        let config = Arc::new(config);
        let before = self.config();
        self.configure(&config, &self.every_plugin());
        let mut state = self.state.held();
        let mut old = std::mem::take(&mut state.found);
        let mut due = Vec::new();
        let is_on = |source: &&Source| !source.off && !config.off.contains(&source.plugin);
        for source in config.sources.iter().filter(is_on) {
            let known = old.iter().position(|found| found.source == *source);
            let known = known.map(|at| old.swap_remove(at));
            let settings = |config: &Config| config.plugins.get(&source.plugin).cloned();
            let same = known.is_some() && settings(&before) == settings(&config);
            let found = known.unwrap_or_else(|| {
                state.next += 1;
                self.last_known(state.next, source)
            });
            if !same {
                due.push(found.number);
            }
            state.found.push(found);
        }
        for gone in old {
            gone.cancel.cancel();
        }
        drop(state);
        *self.config.changed() = config;
        self.tell(&Change::Config);
        due
    }

    fn configure(&self, config: &Config, plugins: &[(Info, Arc<dyn Plugin>)]) {
        for (info, plugin) in plugins {
            let all = config.plugins.get(&info.id).cloned().unwrap_or_default();
            let own = own_settings(info, all).map(|(style, own)| {
                self.styles.changed().insert(info.id.clone(), style);
                own
            });
            // With a mistake nobody knows what may show, so the plugin gets none.
            let result = plugin.configure(own.as_ref().unwrap_or(&Value::Null));
            self.or_tell(own.and(result));
        }
    }

    /// Show what the popup of a plugin would be with these settings. They stay
    /// unsaved.
    pub fn sample(&self, plugin: &str, settings: &Value) {
        let plugins = self.every_plugin();
        let found = plugins.iter().find(|(info, _)| info.id == plugin);
        let Some((info, found)) = found else { return };
        // The form says what is wrong.
        let Ok((style, own)) = own_settings(info, settings.clone()) else { return };
        let sample = found.sample(&own);
        if !sample.is_empty() {
            self.show_popup(plugin, Ask::Sample(sample), style);
        }
    }

    /// Use these plugins in place of all that came from a folder before. The
    /// built-in ones stay.
    pub fn use_folder_plugins(self: &Arc<Self>, found: Vec<Arc<dyn Plugin>>) {
        let found = found.into_iter().map(super::known).collect::<Vec<_>>();
        self.configure(&self.config(), &found);
        let mut plugins = self.plugins.changed();
        let mut all = plugins.to_vec();
        let old = all.extract_if(.., |(info, _)| info.folder.is_some()).collect::<Vec<_>>();
        let changed = old.into_iter().chain(found.iter().cloned()).map(|(info, _)| info.id);
        let changed = changed.collect::<HashSet<_>>();
        all.extend(found);
        *plugins = Arc::new(all);
        drop(plugins);
        self.tell(&Change::Plugins);
        self.look(&[], false, |found, _| changed.contains(&found.source.plugin));
        self.later();
    }
}

/// How the popup of a plugin looks, and the settings that are for the plugin.
fn own_settings(info: &Info, all: Value) -> Result<(Style, Value), Problem> {
    match info.settings.as_ref().filter(|_| info.popup) {
        Some(schema) => Style::read(&info.id, &all, schema),
        None => Ok((Style::default(), all)),
    }
}

/// Put the config aside and write the first one again, while no other program
/// changes it. Gives the name of the old file. It works also when the old one
/// cannot be read.
pub fn start_over(world: &dyn World) -> Result<Option<String>, Problem> {
    let new = world.first_config()?;
    if world.read(Place::Config, FILE).is_err() {
        // Nobody can be in the middle of a change of it.
        let aside = put_aside(world)?;
        world.write(Place::Config, FILE, &new)?;
        return Ok(Some(aside));
    }
    let mut aside = None;
    world.change(Place::Config, FILE, &mut |old| {
        aside = old.map(|_| put_aside(world)).transpose()?;
        Ok(new.clone())
    })?;
    Ok(aside)
}

/// Copy the config to a file of its own, also one that nobody can read. Gives
/// its name.
fn put_aside(world: &dyn World) -> Result<String, Problem> {
    let mut name = "config.old.toml".to_string();
    let mut at = 1;
    while !world.copy(Place::Config, FILE, &name)? {
        at += 1;
        name = format!("config.old-{at}.toml");
    }
    Ok(name)
}
