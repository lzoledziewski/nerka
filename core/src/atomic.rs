//! Writing user files so that a crash, a full disk or a killed process never
//! leaves one truncated: the new contents go to a temporary file in the same
//! folder, are flushed to disk, and replace the file by a rename (atomic on
//! one volume, on Windows and Unix alike). A reader sees the old file or the
//! new one, never half of it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Replace `path`'s contents with `contents`, atomically. A symbolic link
/// is followed: its target is replaced, the link stays.
pub fn write_atomic(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    write_with(path.as_ref(), contents.as_ref(), false)
}

/// [`write_atomic`] for a file only its user may read, such as a window's
/// token (review 2026-11-28): on Unix it is created with mode 0600 (on
/// Windows the per-user folder's own access rules hold).
pub fn write_private(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    write_with(path.as_ref(), contents.as_ref(), true)
}

/// Create `path` as a new file only its user may read (0600 on Unix), with
/// `contents`. Fails if anything is there already, a link included, so it
/// never writes through a link someone planted (review 2026-11-29, R3).
pub fn write_new_private(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path)?;
    f.write_all(contents.as_ref())?;
    f.sync_all()
}

/// Make `dir` (created if missing) a folder only its user may list or
/// enter: mode 0700 on Unix; nothing to do on Windows (as above).
pub fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn write_with(path: &Path, contents: &[u8], private: bool) -> std::io::Result<()> {
    let target = match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => std::fs::canonicalize(path)?,
        _ => path.to_path_buf(),
    };
    let tmp = temp_name(&target);
    let written = (|| {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        #[cfg(not(unix))]
        let _ = private;
        let mut f = o.open(&tmp)?;
        f.write_all(contents)?;
        f.sync_all()
    })();
    let result = written.and_then(|()| std::fs::rename(&tmp, &target));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// `<name>.<pid>-<n>.tmp` next to `path`: unique per process and call, so
/// two windows saving the same file don't share one.
fn temp_name(path: &Path) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}-{n}.tmp", std::process::id()));
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window's token is its user's only: nobody else may read the file
    /// or list its folder (review 2026-11-28, S1: 0664 in a 0775 folder).
    #[cfg(unix)]
    #[test]
    fn a_private_file_and_folder_are_the_users_only() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("nerka-private-{}", std::process::id()));
        let dir = d.join("instances");
        private_dir(&dir).unwrap();
        let file = dir.join("1");
        write_private(&file, "1234 token\n").unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&file), 0o600);
        // Written again: still the user's only.
        write_private(&file, "1234 other\n").unwrap();
        assert_eq!(mode(&file), 0o600);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Review 2026-11-29 (security): a link planted where a moved tab's
    /// file goes (a shared /tmp) isn't followed.
    #[cfg(unix)]
    #[test]
    fn a_link_planted_where_a_move_file_goes_is_not_followed() {
        let d = dir("planted");
        let victim = d.join("victim");
        std::fs::write(&victim, "mine\n").unwrap();
        let planted = d.join("nerka-move-1-0.nerka-preset");
        std::os::unix::fs::symlink(&victim, &planted).unwrap();
        // A moved tab's file is written new (`link::write_moved_tab`):
        // refused where anything is, a link included.
        assert!(write_new_private(&planted, "preset moved tab\n").is_err());
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "mine\n");
        // A new one is the user's only.
        use std::os::unix::fs::PermissionsExt;
        let new = d.join("nerka-move-1-1.nerka-preset");
        write_new_private(&new, "preset moved tab\n").unwrap();
        assert_eq!(std::fs::metadata(&new).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(&d).unwrap();
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nerka-atomic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn creates_and_replaces_without_leftovers() {
        let d = dir("replace");
        let f = d.join("prefs");
        write_atomic(&f, "one\n").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "one\n");
        write_atomic(&f, "two\n").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "two\n");
        let names: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(names, ["prefs"], "no temporary file is left");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_failed_write_keeps_the_old_file() {
        let d = dir("fail");
        let f = d.join("pack.nerka-pack");
        write_atomic(&f, "pack a\n").unwrap();
        // The rename can't replace a folder: the write fails, the file in
        // the way and the folder's other files stay as they were.
        let blocked = d.join("sub");
        std::fs::create_dir_all(blocked.join("x")).unwrap();
        assert!(write_atomic(&blocked, "new").is_err());
        assert!(blocked.is_dir());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "pack a\n");
        let mut names: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name()).collect();
        names.sort();
        assert_eq!(names, ["pack.nerka-pack", "sub"], "no temporary file is left");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
