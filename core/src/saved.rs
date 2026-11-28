//! What the user saved in nerka-gui, for every front end: the files in
//! `<config>/nerka` ([`crate::config_dir`]) that say how logs are analysed,
//! and how they are read. The GUI writes them; the CLI (and an agent
//! through it) reads them the same way, so a command on the user's
//! computer sees what their window sees (`--no-saved` leaves them out).
//!
//! - `checks`: the checks (✔ Checks), one spec a line, `off` ones too.
//! - `signals`: the signals and lifecycles (📈 Signals), one spec a line.
//!
//! Parsing is the items' own ([`Checks::parse_text`],
//! [`Signals::parse_text`]); this module knows where they are and says what
//! couldn't be read, by file and line. A missing file means none.

use crate::check::Checks;
use crate::signal::Signals;
use std::path::PathBuf;

/// The saved checks' file.
pub fn checks_path() -> Option<PathBuf> {
    crate::config_dir().map(|d| d.join("checks"))
}

/// The saved signals' and lifecycles' file.
pub fn signals_path() -> Option<PathBuf> {
    crate::config_dir().map(|d| d.join("signals"))
}

/// Items read from a saved file, and what couldn't be (`PATH: line N: …`).
#[derive(Debug, Default)]
pub struct Loaded<T> {
    pub items: T,
    /// The file they came from (none: there's no config folder).
    pub path: Option<PathBuf>,
    pub errors: Vec<String>,
}

/// A saved file's text; `None` when it doesn't exist (or there's no config
/// folder), an error when it can't be read.
fn read(path: Option<&PathBuf>) -> Result<Option<String>, String> {
    let Some(path) = path else { return Ok(None) };
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn load<T: Default>(path: Option<PathBuf>, parse: impl Fn(&str) -> (T, Vec<String>)) -> Loaded<T> {
    match read(path.as_ref()) {
        Ok(Some(text)) => {
            let (items, errors) = parse(&text);
            let shown = path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
            let errors = errors.into_iter().map(|e| format!("{shown}: {e}")).collect();
            Loaded { items, path, errors }
        }
        Ok(None) => Loaded { items: T::default(), path, errors: Vec::new() },
        Err(e) => Loaded { items: T::default(), path, errors: vec![e] },
    }
}

/// The saved checks, `off` ones included ([`Checks::run_all`] runs those
/// on).
pub fn checks() -> Loaded<Checks> {
    load(checks_path(), Checks::parse_text)
}

/// The saved signals and lifecycles, `off` ones included
/// ([`Signals::on`] keeps those on). Lifecycles that use library queries
/// are as written: [`Signals::resolve_lifecycles`] expands them.
pub fn signals() -> Loaded<Signals> {
    load(signals_path(), Signals::parse_text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_read_with_its_bad_lines_named() {
        let d = std::env::temp_dir().join(format!("nerka-saved-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("checks");
        std::fs::write(&p, "# nerka checks\ncrash: lines type == fatal; exists\nnot a check\n").unwrap();
        let l = load(Some(p.clone()), Checks::parse_text);
        assert_eq!(l.items.iter().map(|c| c.name()).collect::<Vec<_>>(), ["crash"]);
        assert_eq!(l.errors.len(), 1);
        assert!(l.errors[0].starts_with(&format!("{}: line 3: ", p.display())), "{:?}", l.errors);
        // A file that isn't there: none, no error.
        let l = load(Some(d.join("nope")), Checks::parse_text);
        assert!(l.items.iter().next().is_none() && l.errors.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
