//! Repository-level `.config/` directory discovery and config path resolution.
//!
//! `repo-dirs` is the repository-level counterpart to user-level XDG crates such
//! as `directories` and `etcetera`. It locates a project's `.config/` directory
//! (stopping before `$HOME`, with VCS root fallback), supports custom markers,
//! search order, stop boundaries, and monorepo root collection via
//! [`DiscoverOptions`] and [`SearchOrder`], and resolves candidate configuration
//! file paths with explicit conflict handling.
//!
//! # Example
//!
//! ```no_run
//! use std::path::Path;
//! use repo_dirs::{ConflictPolicy, RepoDirs};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! if let Some(repo) = RepoDirs::discover(Path::new("."))? {
//!     let config = repo
//!         .locate()
//!         .in_config("mytool.toml")
//!         .in_root(".mytool.toml")
//!         .conflict_policy(ConflictPolicy::Deny)
//!         .resolve()?;
//!
//!     println!("resolved config: {:?}", config);
//! }
//! # Ok(())
//! # }
//! ```

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod locate;
mod root;

pub use locate::{ConfigLocator, ConflictPolicy, ResolveError};
pub use root::{DiscoverOptions, NamespaceDirs, RepoDirs, SearchOrder};
