//! What nerka-gui saved, on the command line (`nerka_core::saved`): the
//! signals, lifecycles and checks of a run, an agent's signals on the files
//! opened, `--no-saved`, and the part of `help agent` that lists them.

use super::*;

/// The checks of this run: the saved ones (unless `--no-saved`; `warn`:
/// say what couldn't be read) with every `--check` on top, replacing a
/// saved one of its name.
pub(crate) fn run_checks(warn: bool) -> Result<nerka_core::check::Checks> {
    use nerka_core::check::{CheckDef, Checks};
    let mut all = if use_saved() {
        let loaded = nerka_core::saved::checks();
        if warn {
            warn_saved(&loaded.errors);
        }
        loaded.items
    } else {
        Checks::default()
    };
    for spec in CHECKS.get_or_init(Default::default) {
        let d = CheckDef::parse_spec(spec).map_err(|e| {
            anyhow::anyhow!(
                "--check: {}
  {spec}
  {}^",
                e.msg,
                " ".repeat(e.column(spec) - 1)
            )
        })?;
        all.set(d);
    }
    Ok(all)
}

/// The names `--signal`, `--lifecycle` and `--check` give, set once in
/// `main`: `nerka open` tells them from saved ones.
pub(crate) static GIVEN: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

/// The `--check` specs, set once in `main`.
pub(crate) static CHECKS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

/// The files opened (unless `--no-saved`): an agent's signals on them count.
pub(crate) static OPENED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// The signals agents defined on the files opened (nerka-gui remembers them
/// per file).
pub(crate) fn agent_signals() -> Vec<SignalDef> {
    let opened = OPENED.lock().expect("not poisoned");
    if opened.is_empty() { Vec::new() } else { nerka_core::saved::agent_signals(&opened) }
}

/// `--no-saved`, set once in `main`.
pub(crate) static NO_SAVED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Whether what is saved in the config folder counts (not `--no-saved`).
pub(crate) fn use_saved() -> bool {
    !NO_SAVED.get().copied().unwrap_or(false)
}

/// The saved signals and lifecycles that are on (nerka-gui's 📈 Signals).
/// A lifecycle whose library queries aren't loaded is left out, said: a
/// saved item never stops a command.
pub(crate) fn saved_signals(packs: &[PathBuf]) -> Signals {
    let loaded = nerka_core::saved::signals();
    warn_saved(&loaded.errors);
    let mut s = loaded.items.on();
    if s.lifecycles().any(|l| !l.unresolved().is_empty()) {
        let lib = library(packs).unwrap_or_else(|e| {
            eprintln!("nerka: warning: packs: {e:#}");
            Library::new()
        });
        s.resolve_lifecycles(&lib);
        let bad: Vec<String> =
            s.lifecycles().filter(|l| !l.unresolved().is_empty()).map(|l| l.name().to_owned()).collect();
        for n in bad {
            eprintln!("nerka: warning: saved lifecycle '{n}': a library query it uses isn't loaded (left out)");
            s.remove(&n);
        }
    }
    s
}

/// Say what of a saved file couldn't be read: it is left out, the command
/// goes on.
pub(crate) fn warn_saved(errors: &[String]) {
    for e in errors {
        eprintln!("nerka: warning: {e} (left out)");
    }
}

/// The user's saved signals, lifecycles and checks, for `help agent`: what
/// every command here uses (unless `--no-saved`), and how to run them.
pub(crate) fn saved_for_agents() -> String {
    if !use_saved() {
        return String::new();
    }
    let (signals, checks) = (nerka_core::saved::signals().items, nerka_core::saved::checks().items);
    let mut out = String::new();
    for d in signals.iter() {
        let what = if d.as_lifecycle().is_some() { "lifecycle" } else { "signal @" };
        let off = if d.is_on() { "" } else { " (off: not used)" };
        out += &format!("- {what}{}{off}\n  `{}`\n", d.name(), d.spec());
    }
    for c in checks.iter() {
        let off = if c.is_on() { "" } else { " (off: runs only when named, `-n`)" };
        out += &format!("- check {}{off}\n  `{}`\n", c.name(), c.spec());
    }
    if out.is_empty() {
        return out;
    }
    format!(
        "\n## The user's signals, lifecycles and checks\n\nSaved in nerka-gui; every command here uses them as \
         the user's window does (`--no-saved`: only your command line). Use `@name` in queries, \
         `nerka lifecycles --json FILE` for the lifecycles, and run the checks first: `nerka check --json -e 3 \
         FILE` runs those that are on, `-n NAME` one of them. They are what the user already knows to look for; \
         a `--check` or `--signal` of the same name replaces one for your command only.\n\n{out}"
    )
}
