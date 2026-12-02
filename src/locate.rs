use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// Policy governing how [`ConfigLocator::resolve`] handles multiple existing candidate files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConflictPolicy {
    /// Return [`ResolveError::Ambiguous`] if two or more candidate files exist.
    #[default]
    Deny,
    /// Return the first candidate file that exists in declaration order.
    FirstWins,
}

/// Error returned by [`ConfigLocator::resolve`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    /// Multiple candidate configuration files exist on disk under [`ConflictPolicy::Deny`].
    Ambiguous(Vec<PathBuf>),
    /// An I/O error occurred while probing a candidate path.
    Io {
        /// The kind of I/O error that occurred.
        kind: io::ErrorKind,
        /// Human-readable error message from the underlying [`io::Error`].
        message: String,
    },
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ambiguous(paths) => {
                write!(f, "ambiguous configuration files found: ")?;
                for (i, path) in paths.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", path.display())?;
                }
                Ok(())
            }
            Self::Io { message, .. } => write!(f, "I/O error while resolving config: {message}"),
        }
    }
}

impl std::error::Error for ResolveError {}

impl From<io::Error> for ResolveError {
    fn from(err: io::Error) -> Self {
        Self::Io {
            kind: err.kind(),
            message: err.to_string(),
        }
    }
}

/// Builder for resolving a configuration file across ordered candidate locations
/// within a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigLocator {
    root: PathBuf,
    candidates: Vec<PathBuf>,
    policy: ConflictPolicy,
}

impl ConfigLocator {
    /// Creates a new [`ConfigLocator`] rooted at `root` with [`ConflictPolicy::Deny`]
    /// as the default conflict policy.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            candidates: Vec::new(),
            policy: ConflictPolicy::default(),
        }
    }

    /// Appends `<root>/.config/<rel>` as a candidate path.
    #[must_use]
    pub fn in_config(mut self, rel: impl AsRef<Path>) -> Self {
        let path = self.root.join(".config").join(rel);
        self.push_unique(path);
        self
    }

    /// Appends `<root>/<rel>` as a candidate path (for root-level fallbacks).
    #[must_use]
    pub fn in_root(mut self, rel: impl AsRef<Path>) -> Self {
        let path = self.root.join(rel);
        self.push_unique(path);
        self
    }

    /// Appends an explicit candidate path (for example from a CLI flag or environment variable).
    #[must_use]
    pub fn candidate(mut self, path: impl Into<PathBuf>) -> Self {
        self.push_unique(path.into());
        self
    }

    /// Sets the [`ConflictPolicy`] used when resolving candidates.
    #[must_use]
    pub fn conflict_policy(mut self, policy: ConflictPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Returns the ordered slice of candidate paths configured on this locator.
    #[must_use]
    pub fn candidates(&self) -> &[PathBuf] {
        &self.candidates
    }

    /// Returns the first candidate path, if any, for writing or initializing a new config.
    #[must_use]
    pub fn preferred(&self) -> Option<PathBuf> {
        self.candidates.first().cloned()
    }

    /// Resolves which candidate configuration file exists on disk.
    ///
    /// - Under [`ConflictPolicy::Deny`] (the default): returns `Ok(None)` if no
    ///   candidate exists, `Ok(Some(path))` if exactly one exists, or
    ///   `Err(ResolveError::Ambiguous(paths))` if two or more exist.
    /// - Under [`ConflictPolicy::FirstWins`]: returns the first candidate in
    ///   declaration order that exists, or `Ok(None)` if none exist.
    ///
    /// # Errors
    ///
    /// Returns [`ResolveError::Ambiguous`] when multiple candidates exist under
    /// [`ConflictPolicy::Deny`], or [`ResolveError::Io`] if probing a path fails.
    pub fn resolve(&self) -> Result<Option<PathBuf>, ResolveError> {
        match self.policy {
            ConflictPolicy::FirstWins => {
                for candidate in &self.candidates {
                    if candidate.try_exists()? {
                        return Ok(Some(candidate.clone()));
                    }
                }
                Ok(None)
            }
            ConflictPolicy::Deny => {
                let found = self.resolve_all()?;
                match found.len() {
                    0 => Ok(None),
                    1 => Ok(found.into_iter().next()),
                    _ => Err(ResolveError::Ambiguous(found)),
                }
            }
        }
    }

    /// Returns all candidate configuration files that exist on disk, in declaration order.
    ///
    /// Unlike [`Self::resolve`], this method ignores [`ConflictPolicy`] and returns
    /// every existing candidate, which is useful for layered or merged configurations.
    ///
    /// # Errors
    ///
    /// Returns [`ResolveError::Io`] if probing a candidate path fails.
    pub fn resolve_all(&self) -> Result<Vec<PathBuf>, ResolveError> {
        let mut found = Vec::new();
        for candidate in &self.candidates {
            if candidate.try_exists()? {
                found.push(candidate.clone());
            }
        }
        Ok(found)
    }

    fn push_unique(&mut self, path: PathBuf) {
        if !self.candidates.contains(&path) {
            self.candidates.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RepoDirs;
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
                "repo-dirs-locate-{prefix}-{}-{id}",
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
    fn preferred_returns_first_candidate() {
        let repo = RepoDirs::from_root("/tmp/repo");
        let empty = repo.locate();
        assert_eq!(empty.preferred(), None);

        let locator = repo
            .locate()
            .in_config("mytool.toml")
            .in_root(".mytool.toml");
        assert_eq!(
            locator.preferred(),
            Some(PathBuf::from("/tmp/repo/.config/mytool.toml"))
        );
    }

    #[test]
    fn resolve_none_when_no_candidates_exist() {
        let tmp = TempDir::new("none");
        let repo = RepoDirs::from_root(tmp.path());

        let resolved = repo
            .locate()
            .in_config("mytool.toml")
            .in_root(".mytool.toml")
            .resolve()
            .unwrap();
        assert_eq!(resolved, None);
    }

    #[test]
    fn resolve_single_existing_candidate() {
        let tmp = TempDir::new("single");
        let repo = RepoDirs::from_root(tmp.path());
        let root_cfg = tmp.path().join(".mytool.toml");
        fs::write(&root_cfg, "key = 'value'").unwrap();

        let resolved = repo
            .locate()
            .in_config("mytool.toml")
            .in_root(".mytool.toml")
            .resolve()
            .unwrap();
        assert_eq!(resolved, Some(root_cfg));
    }

    #[test]
    fn resolve_deny_errors_on_multiple_candidates() {
        let tmp = TempDir::new("deny");
        let repo = RepoDirs::from_root(tmp.path());
        fs::create_dir_all(repo.config_dir()).unwrap();

        let cfg1 = repo.config_file("mytool.toml");
        let cfg2 = tmp.path().join(".mytool.toml");
        fs::write(&cfg1, "a = 1").unwrap();
        fs::write(&cfg2, "a = 2").unwrap();

        let err = repo
            .locate()
            .in_config("mytool.toml")
            .in_root(".mytool.toml")
            .resolve()
            .unwrap_err();

        assert_eq!(
            err,
            ResolveError::Ambiguous(vec![cfg1.clone(), cfg2.clone()])
        );
        let msg = err.to_string();
        assert!(msg.contains("ambiguous configuration files found"));
        assert!(msg.contains(&cfg1.display().to_string()));
        assert!(msg.contains(&cfg2.display().to_string()));
    }

    #[test]
    fn resolve_first_wins_returns_first_existing_in_order() {
        let tmp = TempDir::new("first-wins");
        let repo = RepoDirs::from_root(tmp.path());
        fs::create_dir_all(repo.config_dir()).unwrap();

        let cfg1 = repo.config_file("mytool.toml");
        let cfg2 = tmp.path().join(".mytool.toml");
        fs::write(&cfg1, "a = 1").unwrap();
        fs::write(&cfg2, "a = 2").unwrap();

        let resolved = repo
            .locate()
            .in_config("mytool.toml")
            .in_root(".mytool.toml")
            .conflict_policy(ConflictPolicy::FirstWins)
            .resolve()
            .unwrap();

        assert_eq!(resolved, Some(cfg1));
    }

    #[test]
    fn candidate_adds_arbitrary_path_and_deduplicates() {
        let tmp = TempDir::new("candidate");
        let repo = RepoDirs::from_root(tmp.path());
        let override_cfg = tmp.path().join("override.toml");
        fs::write(&override_cfg, "override = true").unwrap();

        let locator = repo
            .locate()
            .candidate(&override_cfg)
            .in_config("mytool.toml")
            .candidate(override_cfg.clone());

        assert_eq!(
            locator.candidates(),
            &[override_cfg.clone(), repo.config_file("mytool.toml")]
        );
        assert_eq!(locator.resolve().unwrap(), Some(override_cfg));
    }

    #[test]
    fn resolve_all_returns_existing_candidates_in_declaration_order() {
        let tmp = TempDir::new("resolve-all");
        let repo = RepoDirs::from_root(tmp.path());
        fs::create_dir_all(repo.config_dir()).unwrap();

        let cli_cfg = tmp.path().join("cli.toml");
        let cfg1 = repo.config_file("mytool.toml");
        let missing = tmp.path().join("missing.toml");
        let cfg2 = tmp.path().join(".mytool.toml");
        fs::write(&cli_cfg, "cli = 1").unwrap();
        fs::write(&cfg1, "a = 1").unwrap();
        fs::write(&cfg2, "a = 2").unwrap();

        let resolved = repo
            .locate()
            .candidate(&cli_cfg)
            .in_config("mytool.toml")
            .candidate(&missing)
            .in_root(".mytool.toml")
            .resolve_all()
            .unwrap();

        assert_eq!(resolved, vec![cli_cfg, cfg1, cfg2]);
    }
}
