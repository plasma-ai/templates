//! The values the binary reads from its environment.

use std::env;
use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt as _;
use std::path::PathBuf;

/// The environment, read once at startup.
#[derive(Debug)]
pub(crate) struct Config {
    /// The user's home directory: the one `HOME` names, or the user's entry in
    /// the user database where `HOME` is unset or empty.
    pub(crate) home: Option<PathBuf>,
    /// The route the shell took into the working directory.
    pub(crate) pwd: Option<PathBuf>,
    /// Inherited git variables that could redirect a repository lookup.
    pub(crate) git_vars: Vec<OsString>,
    /// Directories at which git stops looking for a repository.
    pub(crate) git_ceilings: Vec<PathBuf>,
}

impl Config {
    /// Reads the environment variables the binary uses.
    #[expect(
        clippy::disallowed_methods,
        reason = "this is the one place that reads the environment"
    )]
    pub(crate) fn from_env() -> Self {
        Self {
            home: env::home_dir().filter(|home| !home.as_os_str().is_empty()),
            pwd: env::var_os("PWD").map(PathBuf::from),
            git_vars: env::vars_os()
                .map(|(name, _)| name)
                .filter(|name| {
                    name.as_bytes().starts_with(b"GIT_") && name != "GIT_CEILING_DIRECTORIES"
                })
                .collect(),
            git_ceilings: git_ceilings(env::var_os("GIT_CEILING_DIRECTORIES")),
        }
    }
}

/// Git resolves each absolute entry up to the first empty one. After that
/// the caller promises that the entries are already resolved.
fn git_ceilings(value: Option<OsString>) -> Vec<PathBuf> {
    let Some(value) = value else {
        return Vec::new();
    };
    let mut ceilings = Vec::new();
    let mut resolve = true;
    for folder in env::split_paths(&value) {
        if folder.as_os_str().is_empty() {
            resolve = false;
        } else if folder.is_absolute() {
            if resolve {
                ceilings.extend(folder.canonicalize().ok());
            } else {
                ceilings.push(folder);
            }
        }
    }
    ceilings
}
