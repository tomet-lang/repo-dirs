use std::io;
use std::path::{Path, PathBuf};

use crate::locate::ConfigLocator;

/// Version control system markers checked in priority order by [`RepoDirs::discover_vcs`]
/// and [`DiscoverOptions::new`].
const VCS_MARKERS: &[&str] = &[".jj", ".git", ".hg", ".svn", ".pijul", ".fossil"];

/// Controls which matching root is preferred when multiple ancestors match during discovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SearchOrder {
    /// Return the closest matching ancestor to `start` (default).
    #[default]
    Innermost,
    /// Return the furthest matching ancestor from `start` within the search boundary.
    Outermost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopBoundary<'a> {
    HomeForConfig,
    Path(&'a Path),
    None,
}

/// Configuration for [`RepoDirs::discover_with`] and [`RepoDirs::discover_all`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverOptions<'a> {
    config_dir: Option<&'a str>,
    markers: &'a [&'a str],
    stop: StopBoundary<'a>,
    order: SearchOrder,
}

impl Default for DiscoverOptions<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> DiscoverOptions<'a> {
    /// Creates default discovery options:
    ///
    /// - `config_dir`: `Some(".config")`
    /// - `markers`: `[".jj", ".git", ".hg", ".svn", ".pijul", ".fossil"]`
    /// - stop boundary: stops before `$HOME` during the `.config` phase; unbounded for markers
    /// - `order`: [`SearchOrder::Innermost`]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            config_dir: Some(".config"),
            markers: VCS_MARKERS,
            stop: StopBoundary::HomeForConfig,
            order: SearchOrder::Innermost,
        }
    }

    /// Customizes or disables (`None`) the config directory name checked in phase 1.
    #[must_use]
    pub const fn config_dir(mut self, name: Option<&'a str>) -> Self {
        self.config_dir = name;
        self
    }

    /// Customizes or disables (`&[]`) the root markers checked in phase 2.
    #[must_use]
    pub const fn markers(mut self, markers: &'a [&'a str]) -> Self {
        self.markers = markers;
        self
    }

    /// Sets an explicit stop directory boundary for both phases.
    ///
    /// Discovery stops **before** reaching `path` (i.e. `path` itself is not matched).
    #[must_use]
    pub const fn stop_at(mut self, path: &'a Path) -> Self {
        self.stop = StopBoundary::Path(path);
        self
    }

    /// Disables the default `$HOME` stop boundary for the `.config` phase,
    /// allowing unbounded upward traversal.
    #[must_use]
    pub const fn no_home_stop(mut self) -> Self {
        self.stop = StopBoundary::None;
        self
    }

    /// Sets whether [`SearchOrder::Innermost`] or [`SearchOrder::Outermost`] matches are preferred.
    #[must_use]
    pub const fn order(mut self, order: SearchOrder) -> Self {
        self.order = order;
        self
    }

    fn resolve_stop_boundaries(&self) -> io::Result<(Option<PathBuf>, Option<PathBuf>)> {
        match self.stop {
            StopBoundary::HomeForConfig => Ok((home_dir(), None)),
            StopBoundary::Path(path) => {
                let abs = std::path::absolute(path)?;
                Ok((Some(abs.clone()), Some(abs)))
            }
            StopBoundary::None => Ok((None, None)),
        }
    }
}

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
    /// Equivalent to calling [`RepoDirs::discover_with`] with [`DiscoverOptions::new()`]:
    /// first searches upward for a `.config/` directory below `$HOME`, then falls back
    /// to searching upward for a VCS root marker.
    ///
    /// Returns `Ok(None)` if neither a `.config/` directory nor a VCS root is found.
    ///
    /// # Errors
    ///
    /// Returns an [`io::Error`] if `start` cannot be made absolute or if probing
    /// a filesystem entry fails with an I/O error other than `NotFound`.
    pub fn discover(start: &Path) -> io::Result<Option<Self>> {
        Self::discover_with(start, &DiscoverOptions::new())
    }

    /// Discovers the repository root starting from `start` using custom [`DiscoverOptions`].
    ///
    /// If `config_dir` is enabled, phase 1 searches upward for a matching directory
    /// within the configured stop boundary. If phase 1 finds no match and `markers`
    /// is non-empty, phase 2 searches upward for any matching marker entry.
    ///
    /// # Errors
    ///
    /// Returns an [`io::Error`] if `start` (or an explicit `stop_at` path) cannot be made
    /// absolute, or if probing a filesystem entry fails with an I/O error other than `NotFound`.
    pub fn discover_with(start: &Path, options: &DiscoverOptions<'_>) -> io::Result<Option<Self>> {
        let dir = normalize_start(start)?;
        let (config_stop, marker_stop) = options.resolve_stop_boundaries()?;

        if let Some(dir_name) = options.config_dir
            && let Some(found) =
                find_matching_root(&dir, config_stop.as_deref(), options.order, |ancestor| {
                    Ok(ancestor.join(dir_name).is_dir())
                })?
        {
            return Ok(Some(found));
        }

        if !options.markers.is_empty()
            && let Some(found) =
                find_matching_root(&dir, marker_stop.as_deref(), options.order, |ancestor| {
                    any_marker_exists(ancestor, options.markers)
                })?
        {
            return Ok(Some(found));
        }

        Ok(None)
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
        Self::discover_with(start, &DiscoverOptions::new().markers(&[]))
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
        Self::discover_with(start, &DiscoverOptions::new().config_dir(None))
    }

    /// Walks upward from `start` looking for any of the given `markers` in `order`.
    ///
    /// Unlike [`RepoDirs::discover`], this skips the `.config/` phase and searches
    /// unboundedly for the specified markers (such as `&["Cargo.toml"]` or `&[".git"]`).
    ///
    /// # Errors
    ///
    /// Returns an [`io::Error`] if `start` cannot be made absolute or if
    /// [`Path::try_exists`] fails with an I/O error.
    pub fn discover_markers(
        start: &Path,
        markers: &[&str],
        order: SearchOrder,
    ) -> io::Result<Option<Self>> {
        Self::discover_with(
            start,
            &DiscoverOptions::new()
                .config_dir(None)
                .markers(markers)
                .order(order),
        )
    }

    /// Collects all matching repository roots starting from `start` in [`SearchOrder`] order.
    ///
    /// Useful for monorepos and hierarchical configurations where multiple nested roots
    /// (for example a workspace root and a package root) may exist along the ancestor chain.
    /// Each matching ancestor is returned at most once even if it satisfies both `config_dir`
    /// and `markers`.
    ///
    /// # Errors
    ///
    /// Returns an [`io::Error`] if `start` (or an explicit `stop_at` path) cannot be made
    /// absolute, or if probing a filesystem entry fails with an I/O error other than `NotFound`.
    pub fn discover_all(start: &Path, options: &DiscoverOptions<'_>) -> io::Result<Vec<Self>> {
        let dir = normalize_start(start)?;
        let (config_stop, marker_stop) = options.resolve_stop_boundaries()?;
        let mut results = Vec::new();
        let mut config_stopped = options.config_dir.is_none();
        let mut marker_stopped = options.markers.is_empty();

        for ancestor in dir.ancestors() {
            if !config_stopped
                && config_stop
                    .as_deref()
                    .is_some_and(|limit| ancestor == limit)
            {
                config_stopped = true;
            }
            if !marker_stopped
                && marker_stop
                    .as_deref()
                    .is_some_and(|limit| ancestor == limit)
            {
                marker_stopped = true;
            }
            if config_stopped && marker_stopped {
                break;
            }

            let config_match = !config_stopped
                && options
                    .config_dir
                    .is_some_and(|name| ancestor.join(name).is_dir());
            let marker_match = !marker_stopped && any_marker_exists(ancestor, options.markers)?;

            if config_match || marker_match {
                results.push(Self::from_root(ancestor));
            }
        }

        if options.order == SearchOrder::Outermost {
            results.reverse();
        }
        Ok(results)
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

fn find_matching_root(
    start_dir: &Path,
    stop_at: Option<&Path>,
    order: SearchOrder,
    mut predicate: impl FnMut(&Path) -> io::Result<bool>,
) -> io::Result<Option<RepoDirs>> {
    let mut matched = None;
    for ancestor in start_dir.ancestors() {
        if stop_at.is_some_and(|limit| ancestor == limit) {
            break;
        }
        if predicate(ancestor)? {
            let repo = RepoDirs::from_root(ancestor);
            match order {
                SearchOrder::Innermost => return Ok(Some(repo)),
                SearchOrder::Outermost => matched = Some(repo),
            }
        }
    }
    Ok(matched)
}

fn any_marker_exists(dir: &Path, markers: &[&str]) -> io::Result<bool> {
    for marker in markers {
        if dir.join(marker).try_exists()? {
            return Ok(true);
        }
    }
    Ok(false)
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
    fn discover_config_stops_before_stop_at() {
        let tmp = TempDir::new("home-stop");
        let fake_home = tmp.path().join("home");
        let project = fake_home.join("projects/my-app/src");
        fs::create_dir_all(fake_home.join(".config")).unwrap();
        fs::create_dir_all(&project).unwrap();

        let opts = DiscoverOptions::new().markers(&[]).stop_at(&fake_home);

        // Must stop before fake_home and NOT return fake_home as a repo root.
        let found = RepoDirs::discover_with(&project, &opts).unwrap();
        assert_eq!(found, None);

        // When project itself has .config, it IS discovered.
        let app_root = fake_home.join("projects/my-app");
        fs::create_dir_all(app_root.join(".config")).unwrap();
        let found = RepoDirs::discover_with(&project, &opts).unwrap();
        assert_eq!(found, Some(RepoDirs::from_root(&app_root)));
    }

    #[test]
    fn discover_config_ignores_dotconfig_file() {
        let tmp = TempDir::new("config-file");
        let root = tmp.path().join("repo");
        let nested = root.join("sub");
        fs::create_dir_all(&nested).unwrap();
        fs::write(root.join(".config"), "not a directory").unwrap();

        let opts = DiscoverOptions::new().markers(&[]).stop_at(tmp.path());
        let found = RepoDirs::discover_with(&nested, &opts).unwrap();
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

        let opts = DiscoverOptions::new().markers(&[]).stop_at(tmp.path());
        let found = RepoDirs::discover_with(&file, &opts).unwrap();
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

    #[test]
    fn discover_markers_custom_and_search_order() {
        let tmp = TempDir::new("markers-order");
        let outer = tmp.path().join("workspace");
        let inner = outer.join("crates/pkg");
        let deep = inner.join("src");
        fs::create_dir_all(&deep).unwrap();
        fs::write(outer.join("Cargo.toml"), "[workspace]\n").unwrap();
        fs::write(inner.join("Cargo.toml"), "[package]\n").unwrap();

        // Innermost finds the crate root.
        let found_inner =
            RepoDirs::discover_markers(&deep, &["Cargo.toml"], SearchOrder::Innermost).unwrap();
        assert_eq!(found_inner, Some(RepoDirs::from_root(&inner)));

        // Outermost finds the workspace root.
        let found_outer =
            RepoDirs::discover_markers(&deep, &["Cargo.toml"], SearchOrder::Outermost).unwrap();
        assert_eq!(found_outer, Some(RepoDirs::from_root(&outer)));
    }

    #[test]
    fn discover_with_custom_config_dir_and_outermost() {
        let tmp = TempDir::new("custom-config-dir");
        let outer = tmp.path().join("outer");
        let inner = outer.join("inner");
        let deep = inner.join("src");
        fs::create_dir_all(outer.join(".mytool")).unwrap();
        fs::create_dir_all(inner.join(".mytool")).unwrap();
        fs::create_dir_all(&deep).unwrap();

        let opts = DiscoverOptions::new()
            .config_dir(Some(".mytool"))
            .markers(&[])
            .stop_at(tmp.path())
            .order(SearchOrder::Outermost);

        let found = RepoDirs::discover_with(&deep, &opts).unwrap();
        assert_eq!(found, Some(RepoDirs::from_root(&outer)));
    }

    #[test]
    fn discover_with_stop_at_bounds_markers_too() {
        let tmp = TempDir::new("stop-markers");
        let outer = tmp.path().join("outer");
        let boundary = outer.join("sandbox");
        let deep = boundary.join("project/src");
        fs::create_dir_all(outer.join(".git")).unwrap();
        fs::create_dir_all(&deep).unwrap();

        let opts = DiscoverOptions::new().stop_at(&boundary);
        let found = RepoDirs::discover_with(&deep, &opts).unwrap();
        assert_eq!(found, None);
    }

    #[test]
    fn discover_with_no_home_stop_allows_unbounded_config() {
        let tmp = TempDir::new("no-home-stop");
        let root = tmp.path().join("repo");
        let deep = root.join("a/b");
        fs::create_dir_all(root.join(".config")).unwrap();
        fs::create_dir_all(&deep).unwrap();

        let opts = DiscoverOptions::new().no_home_stop().markers(&[]);
        let found = RepoDirs::discover_with(&deep, &opts).unwrap();
        assert_eq!(found, Some(RepoDirs::from_root(&root)));
    }

    #[test]
    fn discover_all_collects_hierarchical_roots_without_duplicates() {
        let tmp = TempDir::new("discover-all");
        let outer = tmp.path().join("monorepo");
        let middle = outer.join("packages/pkg-a");
        let inner = middle.join("sub");
        let deep = inner.join("src");
        // `outer` has BOTH `.git` and `.config` -> must only appear once.
        fs::create_dir_all(outer.join(".git")).unwrap();
        fs::create_dir_all(outer.join(".config")).unwrap();
        fs::create_dir_all(middle.join(".config")).unwrap();
        fs::create_dir_all(inner.join(".git")).unwrap();
        fs::create_dir_all(&deep).unwrap();

        let opts_inner = DiscoverOptions::new()
            .stop_at(tmp.path())
            .order(SearchOrder::Innermost);
        let all_inner = RepoDirs::discover_all(&deep, &opts_inner).unwrap();
        assert_eq!(
            all_inner,
            vec![
                RepoDirs::from_root(&inner),
                RepoDirs::from_root(&middle),
                RepoDirs::from_root(&outer),
            ]
        );

        let opts_outer = DiscoverOptions::new()
            .stop_at(tmp.path())
            .order(SearchOrder::Outermost);
        let all_outer = RepoDirs::discover_all(&deep, &opts_outer).unwrap();
        assert_eq!(
            all_outer,
            vec![
                RepoDirs::from_root(&outer),
                RepoDirs::from_root(&middle),
                RepoDirs::from_root(&inner),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn discover_preserves_symlinks() {
        let tmp = TempDir::new("symlink");
        let real_root = tmp.path().join("real-repo");
        fs::create_dir_all(real_root.join(".config")).unwrap();
        let link_root = tmp.path().join("link-repo");
        std::os::unix::fs::symlink(&real_root, &link_root).unwrap();

        let opts = DiscoverOptions::new().markers(&[]).stop_at(tmp.path());
        let found = RepoDirs::discover_with(&link_root, &opts).unwrap();
        assert_eq!(found, Some(RepoDirs::from_root(&link_root)));
    }
}
