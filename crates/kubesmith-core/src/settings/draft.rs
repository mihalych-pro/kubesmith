//! The draft of changes to the user settings file.

use std::collections::BTreeMap;

use super::keys::{Key, Value, ValueProblem};
use super::load::Loaded;
use super::write::{self, Entry, SaveError};

/// The largest number of entries of `sources.recent`.
pub const RECENT_LIMIT: usize = 10;

/// One change of a draft, compared by parsed value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The changed key.
    pub key: Key,
    /// The value without overrides before the change. `None` is the
    /// built-in policy of a secret pattern key.
    pub before: Option<Value>,
    /// The value without overrides after the change.
    pub after: Option<Value>,
    /// True when an override sets the key for this run, so the change
    /// applies from the next run.
    pub overridden: bool,
}

/// Changes to the values of the user file of one load.
///
/// A draft holds only valid values. Overrides never enter a draft. A change
/// back to the stored value leaves no change.
#[derive(Debug, Clone)]
pub struct Draft {
    loaded: Loaded,
    entries: BTreeMap<Key, Entry>,
}

impl Draft {
    /// Start an empty draft on `loaded`.
    pub fn new(loaded: Loaded) -> Self {
        Self {
            loaded,
            entries: BTreeMap::new(),
        }
    }

    /// Return the load that the draft changes.
    pub fn loaded(&self) -> &Loaded {
        &self.loaded
    }

    /// Return true when the draft has no change.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Set `key` to `value`.
    ///
    /// # Errors
    ///
    /// Returns the [`ValueProblem`] when the key does not allow `value`. The
    /// draft is then unchanged.
    pub fn set(&mut self, key: Key, value: Value) -> Result<(), ValueProblem> {
        if key == Key::WebPassword {
            return Err(ValueProblem::NotAllowed);
        }
        key.check(&value)?;
        self.put(key, Entry::Set(value));
        Ok(())
    }

    /// Remove `key` from the user file, so that the next layer applies.
    pub fn reset(&mut self, key: Key) {
        self.put(key, Entry::Reset);
    }

    /// Drop the change of `key`.
    pub fn revert(&mut self, key: Key) {
        self.entries.remove(&key);
    }

    /// Put `path` first in `sources.recent`, remove an equal entry and keep
    /// [`RECENT_LIMIT`] entries.
    ///
    /// # Errors
    ///
    /// Returns [`ValueProblem::EmptyItem`] when `path` is empty.
    pub fn add_recent(&mut self, path: impl Into<String>) -> Result<(), ValueProblem> {
        let path = path.into();
        let current = match self.entries.get(&Key::RecentSources) {
            Some(Entry::Set(value)) => Some(value.clone()),
            Some(Entry::Reset) => self.loaded.below_user(Key::RecentSources).value,
            None => self.loaded.stored(Key::RecentSources).value,
        };
        let mut list = vec![path.clone()];
        if let Some(Value::List(items)) = current {
            list.extend(items.into_iter().filter(|item| *item != path));
        }
        list.truncate(RECENT_LIMIT);
        self.set(Key::RecentSources, Value::List(list))
    }

    /// Return each change with the value before and after it, in the order
    /// of the keys.
    pub fn changes(&self) -> Vec<Change> {
        self.entries
            .iter()
            .map(|(key, entry)| Change {
                key: *key,
                before: self.loaded.stored(*key).value,
                after: match entry {
                    Entry::Set(value) => Some(value.clone()),
                    Entry::Reset => self.loaded.below_user(*key).value,
                },
                overridden: self.loaded.is_overridden(*key),
            })
            .collect()
    }

    /// Return the full text that [`Draft::save`] writes.
    ///
    /// # Errors
    ///
    /// Returns [`SaveError`] when the user file cannot be saved or an edit
    /// fails.
    pub fn preview(&self) -> Result<String, SaveError> {
        write::render(&self.loaded, &self.entries)
    }

    /// Write the preview to the user file, atomically and with the check for
    /// outside changes, and return the load of the written text. A draft
    /// without changes writes nothing.
    ///
    /// # Errors
    ///
    /// Returns [`SaveError`]. [`SaveError::is_conflict`] is true when the
    /// file changed on disk after the load: reload, [`Draft::rebase`] and
    /// save again. The file is then unchanged.
    pub fn save(&self) -> Result<Loaded, SaveError> {
        if !self.loaded.can_save() {
            return Err(match self.loaded.save_target() {
                None => SaveError::NoLocation,
                Some(_) => SaveError::NotSaveable,
            });
        }
        if self.entries.is_empty() {
            return Ok(self.loaded.clone());
        }
        let text = self.preview()?;
        if self.loaded.is_in_memory() {
            return Loaded::in_memory(text);
        }
        write::save(&self.loaded, text)
    }

    /// Move the draft onto `newer`, a newer load of the user file. The
    /// changes stay, and a change equal to the newer stored value drops out.
    pub fn rebase(&mut self, newer: Loaded) {
        self.loaded = newer;
        let entries = std::mem::take(&mut self.entries);
        for (key, entry) in entries {
            self.put(key, entry);
        }
    }

    /// Keep `entry` for `key` only when it changes the user file.
    fn put(&mut self, key: Key, entry: Entry) {
        let user = &self.loaded.user;
        let changes_file = match &entry {
            Entry::Set(value) => {
                user.invalid.contains(&key) || self.loaded.stored(key).value.as_ref() != Some(value)
            }
            Entry::Reset => user.has(key),
        };
        if changes_file {
            self.entries.insert(key, entry);
        } else {
            self.entries.remove(&key);
        }
    }
}
