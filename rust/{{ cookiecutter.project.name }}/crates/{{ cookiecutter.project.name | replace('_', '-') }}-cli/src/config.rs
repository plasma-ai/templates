//! The values the binary reads from its environment.

use std::env;
use std::ffi::OsString;
use std::path::PathBuf;

/// The environment, read once at startup.
#[derive(Debug)]
pub(crate) struct Config {
    /// The user's home directory: the one `HOME` names, or the user's entry in
    /// the user database where `HOME` is unset or empty.
    pub(crate) home: Option<PathBuf>,
}

impl Config {
    /// Reads the environment variables the binary uses.
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the one place that reads the environment"
    )]
    pub(crate) fn from_env() -> Self {
        Self {
            home: home(env::var_os("HOME")),
        }
    }
}

/// Returns the home directory that `home`, the value of `HOME`, names, or the
/// user's entry in the user database where it is unset or empty. An empty path
/// names no home.
#[expect(
    clippy::disallowed_methods,
    reason = "the configuration module reads the user database where `HOME` names no home"
)]
fn home(home: Option<OsString>) -> Option<PathBuf> {
    // std's `home_dir` reads `HOME` again before the user database. Before
    // Rust 1.90 it returns an empty `HOME` as it is, and every version returns
    // an entry's empty home, so an empty path is dropped at the end.
    home.filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(env::home_dir)
        .filter(|home| !home.as_os_str().is_empty())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// Checks that the home directory is the one `HOME` names, and that one is
    /// still found where `HOME` is unset or empty. That one is the runner's own
    /// `HOME` or user entry, so the test fails for a runner with neither.
    #[test]
    fn a_home_is_found_where_home_names_none() {
        let named = home(Some(OsString::from("/home/ada")));
        assert_eq!(named.as_deref(), Some(Path::new("/home/ada")));
        for value in [None, Some(OsString::new())] {
            let found = home(value.clone());
            assert!(found.is_some(), "{value:?}: {found:?}");
        }
    }
}
