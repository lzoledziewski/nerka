//! A saved list of definitions (the checks, the signals and lifecycles) as
//! a window holds it: what it read or wrote last (the base a save merges
//! from, `sync`), the command line's definitions over the saved ones (not
//! saved), and a generation that changes with it.

use crate::sync;
use nerka_core::saved::SpecList;
use std::path::Path;

/// Definitions given on the command line, by name, each with the saved
/// one it replaced: they last the session, unless the user adds or edits
/// one in the GUI (then it is theirs, and saved).
pub struct SessionOnly<T>(pub Vec<(String, Option<T>)>);

impl<T> Default for SessionOnly<T> {
    fn default() -> Self {
        SessionOnly(Vec::new())
    }
}

impl<T> SessionOnly<T> {
    fn add(&mut self, name: &str, replaced: Option<T>) {
        if !self.0.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            self.0.push((name.to_owned(), replaced));
        }
    }

    /// The user added or edited `name`: saved from now on.
    pub fn adopt(&mut self, name: &str) {
        self.0.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
    }

    /// The names given (lower case).
    pub fn names(&self) -> impl Iterator<Item = String> + '_ {
        self.0.iter().map(|(n, _)| n.to_lowercase())
    }
}

/// The window's copy of one saved list (`L`: checks or signals).
pub struct SavedList<L: SpecList> {
    /// The saved ones, with the command line's in place of theirs.
    pub items: L,
    /// The command line's (`--check`, `--signal`, `--lifecycle`).
    pub session: SessionOnly<L::Item>,
    /// The file as this window last read or wrote it.
    pub base: String,
    /// Changes when `items` does.
    pub generation: u64,
}

impl<L: SpecList> Default for SavedList<L> {
    fn default() -> Self {
        SavedList { items: L::default(), session: SessionOnly::default(), base: String::new(), generation: 0 }
    }
}

impl<L: SpecList> SavedList<L> {
    /// A command line's definition: used like a saved one, not saved.
    pub fn add_session(&mut self, item: L::Item) {
        let name = L::item_name(&item).to_owned();
        self.session.add(&name, self.items.get_item(&name));
        self.items.set_item(item);
    }

    /// The saved ones without the session's: where one replaced a saved
    /// one, that one (owner, 2026-11-07: test checks given with --check
    /// ended up in the file at the next edit).
    pub fn to_save(&self) -> L {
        let mut keep = self.items.clone();
        for (name, replaced) in &self.session.0 {
            keep.remove_item(name);
            if let Some(o) = replaced {
                keep.set_item(o.clone());
            }
        }
        keep
    }

    /// The file's `text` as this window's list; the session's stay on
    /// top. The errors of lines that aren't definitions.
    pub fn take_text(&mut self, text: &str) -> Option<String> {
        let (fresh, errors) = L::parse_text(text);
        let session: Vec<L::Item> = self.session.0.iter().filter_map(|(n, _)| self.items.get_item(n)).collect();
        self.items = fresh;
        for (n, replaced) in &mut self.session.0 {
            *replaced = self.items.get_item(n);
        }
        for item in session {
            self.items.set_item(item);
        }
        self.base = text.to_owned();
        (!errors.is_empty()).then(|| errors.join("; "))
    }

    /// The file to write, given what it holds now (`theirs`): this
    /// window's list, or, when another window changed the file since, this
    /// window's changes applied to it (and taken here too), with what the
    /// merge took in.
    pub fn text_to_write(&mut self, theirs: &str) -> (String, Option<sync::Merge>) {
        let mine = self.to_save();
        if theirs == self.base || theirs.is_empty() {
            return (mine.to_text(), None);
        }
        let (base, _) = L::parse_text(&self.base);
        let (now, _) = L::parse_text(theirs);
        let m = sync::merge3(&base.saved(), &mine.saved(), &now.saved());
        let lines: String = m.items.iter().map(|(_, spec)| format!("{spec}\n")).collect();
        let text = L::parse_text(&lines).0.to_text();
        self.take_text(&text);
        self.generation += 1;
        (text, Some(m))
    }

    /// Read the file at `path` again (none there: nothing changes). The
    /// errors, by file.
    pub fn load(&mut self, path: &Path) -> Option<String> {
        let text = std::fs::read_to_string(path).ok()?;
        self.take_text(&text).map(|e| format!("{}: {e}", path.display()))
    }

    /// Write this window's list into the file at `path`, merged with what
    /// another window wrote since; what the merge took in.
    pub fn save(&mut self, path: &Path) -> std::io::Result<Option<sync::Merge>> {
        self.generation += 1;
        let theirs = std::fs::read_to_string(path).unwrap_or_default();
        let (text, merge) = self.text_to_write(&theirs);
        path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        nerka_core::write_atomic(path, &text)?;
        self.base = text;
        Ok(merge)
    }
}
