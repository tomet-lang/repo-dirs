use std::io;
use std::path::{Path, PathBuf};

use crate::locate::ConfigLocator;

/// Version control system markers checked in priority order by [`RepoDirs::discover_vcs`].
const VCS_MARKERS: &[&str] = &[".jj", ".git", ".hg", ".svn", ".pijul", ".fossil"];

/// Represents a discovered or explicit repository root and its `.config/` directory.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepoDirs {
    root: PathBuf,
}

/// Represents a tool-specific namespace directory inside `<root>/.config/<name>/`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NamespaceDirs {
    dir: PathBuf,
}

impl RepoDirs {
    /// Creates a [`RepoDirs`] directly from a known repository root path.
    #[must_use]
    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Discovers the repository root starting from `start`.
    ///
    /// First searches upward for a `.config/` directory below `$HOME` via
    /// [`RepoDirs::discover_config`]. If none is found, falls back to searching
    /// upward for a VCS root marker via [`RepoDirs::discover_vcs`].
    ///
    /// Returns `Ok(None)` if neither a `.config/` directory nor a VCS root is found.
    ///
    /// # Errors
    ///
    /// Returns an [`io::Error`] if `start` cannot be made absolute or if probing
    /// a filesystem entry fails with an I/O error other than `NotFound`.
    pub fn discover(start: &Path) -> io::Result<Option<Self>> {
        if let Some(found) = Self::discover_config(start)? {
            return Ok(Some(found));
        }
        Self::discover_vcs(start)
    }

    /// Walks upward from `start` looking for a `.config/` directory.
    ///
    /// Stops before `$HOME` (or `%USERPROFILE%` on Windows) so that the user's
    /// home `.config/` directory is never mistaken for a repository root.
    ///
    /// # Errors
    ///
    /// Returns an [`io::Error`] if `start` cannot be made absolute.
    pub fn discover_config(start: &Path) -> io::Result<Option<Self>> {
        let home = home_dir();
        Self::discover_config_before(start, home.as_deref())
    }

    pub(crate) fn discover_config_before(
        start: &Path,
        stop_at: Option<&Path>,
    ) -> io::Result<Option<Self>> {
        let dir = normalize_start(start)?;
        for ancestor in dir.ancestors() {
            if let Some(limit) = stop_at
                && ancestor == limit
            {
                break;
            }
            if ancestor.join(".config").is_dir() {
                return Ok(Some(Self::from_root(ancestor)));
            }
        }
        Ok(None)
    }

    /// Walks upward from `start` looking for a VCS root marker.
    ///
    /// Checks `.jj`, `.git`, `.hg`, `.svn`, `.pijul`, and `.fossil` using
    /// [`Path::try_exists`], so file-based markers such as `.git` in worktrees
    /// and submodules are also matched.
    ///
    /// # Errors
    ///
    /// Returns an [`io::Error`] if `start` cannot be made absolute or if
    /// [`Path::try_exists`] fails with an I/O error.
    pub fn discover_vcs(start: &Path) -> io::Result<Option<Self>> {
        let dir = normalize_start(start)?;
        for ancestor in dir.ancestors() {
            for marker in VCS_MARKERS {
                if ancestor.join(marker).try_exists()? {
                    return Ok(Some(Self::from_root(ancestor)));
                }
            }
        }
        Ok(None)
    }

    /// Returns the repository root path.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns `<root>/.config`.
    #[must_use]
    pub fn config_dir(&self) -> PathBuf {
        self.root.join(".config")
    }

    /// Returns `<root>/.config/<name>`.
    #[must_use]
    pub fn config_file(&self, name: impl AsRef<Path>) -> PathBuf {
        self.config_dir().join(name)
    }

    /// Returns a [`NamespaceDirs`] rooted at `<root>/.config/<name>`.
    #[must_use]
    pub fn namespace(&self, name: impl AsRef<Path>) -> NamespaceDirs {
        NamespaceDirs {
            dir: self.config_dir().join(name),
        }
    }

    /// Returns a [`ConfigLocator`] builder bound to this repository root.
    #[must_use]
    pub fn locate(&self) -> ConfigLocator {
        ConfigLocator::new(&self.root)
    }
}

impl NamespaceDirs {
    /// Returns `<root>/.config/<namespace>`.
    #[must_use]
    pub fn config_dir(&self) -> &Path {
        &self.dir
    }

    /// Returns `<root>/.config/<namespace>/<file>`.
    #[must_use]
    pub fn config_file(&self, file: impl AsRef<Path>) -> PathBuf {
        self.dir.join(file)
    }
}

fn normalize_start(start: &Path) -> io::Result<PathBuf> {
    let abs = std::path::absolute(start)?;
    if abs.is_file()
        && let Some(parent) = abs.parent()
    {
        return Ok(parent.to_path_buf());
    }
    Ok(abs)
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let raw = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    #[cfg(not(windows))]
    let raw = std::env::var_os("HOME");

    let raw = raw.filter(|v| !v.is_empty())?;
    std::path::absolute(raw).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(prefix: &str) -> Self {
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "repo-dirs-test-{prefix}-{}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn from_root_and_accessors() {
        let repo = RepoDirs::from_root("/tmp/example-repo");
        assert_eq!(repo.root(), Path::new("/tmp/example-repo"));
        assert_eq!(
            repo.config_dir(),
            PathBuf::from("/tmp/example-repo/.config")
        );
        assert_eq!(
            repo.config_file("tool.toml"),
            PathBuf::from("/tmp/example-repo/.config/tool.toml")
        );

        let ns = repo.namespace("sisho");
        assert_eq!(
            ns.config_dir(),
            Path::new("/tmp/example-repo/.config/sisho")
        );
        assert_eq!(
            ns.config_file("release.toml"),
            PathBuf::from("/tmp/example-repo/.config/sisho/release.toml")
        );
    }

    #[test]
    fn discover_config_stops_before_home() {
        let tmp = TempDir::new("home-stop");
        let fake_home = tmp.path().join("home");
        let project = fake_home.join("projects/my-app/src");
        fs::create_dir_all(fake_home.join(".config")).unwrap();
        fs::create_dir_all(&project).unwrap();

        // Must stop before fake_home and NOT return fake_home as a repo root.
        let found = RepoDirs::discover_config_before(&project, Some(&fake_home)).unwrap();
        assert_eq!(found, None);

        // When project itself has .config, it IS discovered.
        let app_root = fake_home.join("projects/my-app");
        fs::create_dir_all(app_root.join(".config")).unwrap();
        let found = RepoDirs::discover_config_before(&project, Some(&fake_home)).unwrap();
        assert_eq!(found, Some(RepoDirs::from_root(&app_root)));
    }

    #[test]
    fn discover_config_ignores_dotconfig_file() {
        let tmp = TempDir::new("config-file");
        let root = tmp.path().join("repo");
        let nested = root.join("sub");
        fs::create_dir_all(&nested).unwrap();
        fs::write(root.join(".config"), "not a directory").unwrap();

        let found = RepoDirs::discover_config_before(&nested, Some(tmp.path())).unwrap();
        assert_eq!(found, None);
    }

    #[test]
    fn discover_from_file_starts_at_parent() {
        let tmp = TempDir::new("from-file");
        let root = tmp.path().join("repo");
        let nested = root.join("a/b");
        fs::create_dir_all(root.join(".config")).unwrap();
        fs::create_dir_all(&nested).unwrap();
        let file = nested.join("main.rs");
        fs::write(&file, "fn main() {}").unwrap();

        let found = RepoDirs::discover_config_before(&file, Some(tmp.path())).unwrap();
        assert_eq!(found, Some(RepoDirs::from_root(&root)));
    }

    #[test]
    fn discover_vcs_matches_directory_and_worktree_file() {
        let tmp = TempDir::new("vcs");
        let repo = tmp.path().join("worktree");
        let nested = repo.join("crates/core");
        fs::create_dir_all(&nested).unwrap();
        // Worktrees/submodules have a `.git` file instead of a directory.
        fs::write(repo.join(".git"), "gitdir: /somewhere/else").unwrap();

        let found = RepoDirs::discover_vcs(&nested).unwrap();
        assert_eq!(found, Some(RepoDirs::from_root(&repo)));
    }

    #[test]
    fn discover_vcs_matches_jj_marker() {
        let tmp = TempDir::new("jj");
        let repo = tmp.path().join("jj-repo");
        let nested = repo.join("src");
        fs::create_dir_all(repo.join(".jj")).unwrap();
        fs::create_dir_all(&nested).unwrap();

        let found = RepoDirs::discover_vcs(&nested).unwrap();
        assert_eq!(found, Some(RepoDirs::from_root(&repo)));
    }

    #[test]
    fn discover_prefers_config_over_outer_vcs() {
        let tmp = TempDir::new("priority");
        let outer = tmp.path().join("monorepo");
        let inner = outer.join("packages/pkg-a");
        let deep = inner.join("src");
        fs::create_dir_all(outer.join(".git")).unwrap();
        fs::create_dir_all(inner.join(".config")).unwrap();
        fs::create_dir_all(&deep).unwrap();

        // `discover` checks `.config` first (discover_config), then VCS.
        // Here `inner` is inside tmp (not $HOME), so `.config` wins.
        let found = RepoDirs::discover(&deep).unwrap();
        assert_eq!(found, Some(RepoDirs::from_root(&inner)));
    }

    #[cfg(unix)]
    #[test]
    fn discover_preserves_symlinks() {
        let tmp = TempDir::new("symlink");
        let real_root = tmp.path().join("real-repo");
        fs::create_dir_all(real_root.join(".config")).unwrap();
        let link_root = tmp.path().join("link-repo");
        std::os::unix::fs::symlink(&real_root, &link_root).unwrap();

        let found = RepoDirs::discover_config_before(&link_root, Some(tmp.path())).unwrap();
        assert_eq!(found, Some(RepoDirs::from_root(&link_root)));
    }
}
