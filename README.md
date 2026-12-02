# repo-dirs

Repository-level `.config/` directory discovery and config path resolution for Rust.

`repo-dirs` is the repository-level counterpart to user-level XDG path crates such as [`directories`](https://crates.io/crates/directories) and [`etcetera`](https://crates.io/crates/etcetera). It has **zero runtime dependencies** (`std` only).

## Why `repo-dirs`?

Many developer tools support repository-local configuration inside `<repo>/.config/` (for example `.config/mytool.toml` or `.config/mytool/config.toml`) alongside legacy root-level fallbacks like `.mytool.toml`.

`repo-dirs` standardizes two common steps without pulling in extra dependencies:

1. **Root discovery** — walking up from a starting path to find the repository root.
2. **Config path resolution** — checking ordered candidate paths with explicit conflict handling.

## Root Discovery

`RepoDirs::discover(start)` normalizes `start` with `std::path::absolute` (preserving symlinks, and stepping to the parent directory if `start` is a file) and then searches in two phases:

1. **`.config/` discovery (`RepoDirs::discover_config`)**: Walks upward looking for a `.config/` directory, stopping **before** `$HOME` (or `%USERPROFILE%` on Windows) so `$HOME/.config` is never mistaken for a repository root.
2. **VCS root fallback (`RepoDirs::discover_vcs`)**: If no `.config/` directory is found below `$HOME`, walks upward looking for VCS markers (`.jj`, `.git`, `.hg`, `.svn`, `.pijul`, `.fossil`) via `Path::try_exists()`, so file-based `.git` markers in worktrees and submodules are matched as well.

For custom workflows, use [`DiscoverOptions`](src/root.rs) with `RepoDirs::discover_with`, `RepoDirs::discover_markers`, or `RepoDirs::discover_all`:

- **Custom config dir or markers**: `.config_dir(Some(".mytool"))` / `.config_dir(None)` and `.markers(&["Cargo.toml"])` / `.markers(&[])`.
- **Search order (`SearchOrder`)**: `Innermost` *(default)* or `Outermost` (e.g. finding a Cargo workspace root instead of a nested crate).
- **Stop boundary**: `.stop_at(path)` sets an explicit stop boundary; `.no_home_stop()` disables the `$HOME` guard.
- **Hierarchical / monorepo roots**: `RepoDirs::discover_all(start, &options)` collects all matching roots in `SearchOrder` order.

## Config Resolution & Conflict Policies

Use `repo.locate()` (`ConfigLocator`) to declare candidate paths in order (`.in_config(...)` for `<root>/.config/<rel>`, `.in_root(...)` for `<root>/<rel>`, and `.candidate(...)` for arbitrary explicit paths such as CLI/env overrides):

- **`ConflictPolicy::Deny`** *(default)*: Returns `Err(ResolveError::Ambiguous(paths))` if two or more candidate files exist on disk, preventing silent configuration shadowing.
- **`ConflictPolicy::FirstWins`**: Returns the first existing candidate in declaration order.
- **`resolve_all()`**: Returns all existing candidate files in declaration order (useful for layered/merged configs).
- **`preferred()`**: Returns the first declared candidate path (useful for `init` commands creating a new config file).

## Example

```rust
use std::path::Path;
use repo_dirs::{ConflictPolicy, RepoDirs};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if let Some(repo) = RepoDirs::discover(Path::new("."))? {
        // Direct path helpers
        let namespaced = repo.namespace("mytool").config_file("config.toml");
        println!("namespaced path: {}", namespaced.display());

        // Candidate resolution with conflict detection
        let resolved = repo
            .locate()
            .in_config("mytool.toml")
            .in_root(".mytool.toml")
            .conflict_policy(ConflictPolicy::Deny)
            .resolve()?;

        println!("resolved config: {resolved:?}");
    }
    Ok(())
}
```

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option.
