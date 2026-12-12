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
/// user's entry in the user database where it is unset or empty.
fn home(home: Option<OsString>) -> Option<PathBuf> {
    // std's `home_dir` reads `HOME` first, which is unset or empty here, and
    // then the user database.
    home.filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(env::home_dir)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// Checks that the home directory is the one `HOME` names, and that one is
    /// still found where `HOME` is unset or empty.
    #[test]
    fn a_home_is_found_where_home_names_none() {
        let named = home(Some(OsString::from("/home/ada")));
        assert_eq!(named.as_deref(), Some(Path::new("/home/ada")));
        for value in [None, Some(OsString::new())] {
            let found = home(value.clone());
            assert!(
                found.as_deref().is_some_and(Path::is_absolute),
                "{value:?}: {found:?}"
            );
        }
    }
}
