//! A project can supply a link to an unrelated folder. Only follow a link
//! the user made, or one between the two destinations we already check.

use std::collections::HashMap;
use std::collections::HashSet;
use std::collections::hash_map::Entry;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::ExitStatus;
use std::process::Stdio;

use super::CHECKOUT_GIT;
use super::Destination;
use super::resolve;
use crate::path_error::IoResultExt as _;
use crate::path_error::PathError;

/// Why an agent's skills directory could not be checked or created.
#[derive(Debug, thiserror::Error)]
pub enum PrepareError {
    /// A directory could not be inspected, resolved or created.
    #[error(transparent)]
    Path(#[from] PathError),
    /// The repository could redirect the install through this link.
    #[error("refusing to install through the tracked symlink {0:?}")]
    Tracked(PathBuf),
    /// A git index may belong to another checkout, as when two submodule
    /// names differ only in case on a case-insensitive volume.
    #[error("cannot check symlinks in {0:?} because git names a different working tree")]
    WrongWorkTree(PathBuf),
    /// The install needs git to check a symlink in a repository.
    #[error("cannot run git to check symlinks in {folder:?}")]
    RunGit {
        /// The repository to check.
        folder: PathBuf,
        /// The failure to run git.
        source: io::Error,
    },
    /// Git failed to identify the work tree or list its links.
    #[error("git failed to check symlinks in {folder:?} ({status}): {stderr:?}")]
    Git {
        /// The repository to check.
        folder: PathBuf,
        /// How git exited.
        status: ExitStatus,
        /// Git's explanation.
        stderr: String,
    },
}

/// Checks the shell's route into the project and both agent directories.
/// The install replaces the skill itself, so a link there is never followed.
pub(super) fn check(
    root: &Path,
    pwd: Option<&Path>,
    git_vars: &[OsString],
    git_ceilings: &[PathBuf],
    destinations: &[Destination; 2],
    required: &mut Vec<PathBuf>,
) -> Result<(), PrepareError> {
    let mut indexes = Indexes {
        git_vars,
        git_ceilings,
        links: HashMap::new(),
    };
    if let Some(pwd) = pwd.filter(|pwd| names_project(pwd, root)) {
        for link in resolve(pwd.to_path_buf(), required)?.links {
            indexes.check_link(&link, None)?;
        }
    }
    let [claude, codex] = destinations;
    for (skills, other) in [(claude, codex), (codex, claude)] {
        for link in &skills.links {
            indexes.check_link(link, Some((skills, other)))?;
        }
    }
    Ok(())
}

/// A process that changes directories can leave a stale `PWD`. As in
/// `pwd -L`, accept only an absolute path with no dot components.
fn names_project(pwd: &Path, root: &Path) -> bool {
    let dotted = pwd
        .as_os_str()
        .as_bytes()
        .split(|&byte| byte == b'/')
        .any(|part| part == b"." || part == b"..");
    if !pwd.is_absolute() || dotted {
        return false;
    }
    matches!(
        (fs::metadata(pwd), fs::metadata(root)),
        (Ok(named), Ok(here)) if identity(&named) == identity(&here)
    )
}

/// A volume may find a tracked link by a spelling different from git's.
fn identity(metadata: &fs::Metadata) -> (u64, u64) {
    (metadata.dev(), metadata.ino())
}

/// The symlinks in each repository's index, listed once per install.
struct Indexes<'a> {
    git_vars: &'a [OsString],
    git_ceilings: &'a [PathBuf],
    links: HashMap<PathBuf, HashSet<(u64, u64)>>,
}

impl Indexes<'_> {
    fn check_link(
        &mut self,
        path: &Path,
        pair: Option<(&Destination, &Destination)>,
    ) -> Result<(), PrepareError> {
        let metadata = fs::symlink_metadata(path).with_path(path)?;
        if !self.tracked(path, &metadata)? {
            return Ok(());
        }
        // The sharing exception applies only to the agent's own skills
        // link. An intermediate tracked link must still be refused.
        if let Some((skills, other)) = pair
            && fs::symlink_metadata(&skills.agent)
                .is_ok_and(|link| identity(&link) == identity(&metadata))
            && self.shares_skills(skills, other)?
        {
            return Ok(());
        }
        Err(PrepareError::Tracked(path.to_path_buf()))
    }

    /// Two committed links to one external folder do not count as a shared
    /// folder. The other agent's path must be its own, or a user's link.
    fn shares_skills(
        &mut self,
        skills: &Destination,
        other: &Destination,
    ) -> Result<bool, PrepareError> {
        if let Ok(link) = fs::symlink_metadata(&other.agent)
            && link.is_symlink()
            && self.tracked(&other.agent, &link)?
        {
            return Ok(false);
        }
        if let (Ok(here), Ok(there)) = (fs::metadata(&skills.agent), fs::metadata(&other.agent)) {
            return Ok(identity(&here) == identity(&there));
        }
        // A checkout can omit empty folders. Compare where the install
        // will create them when there are no inodes to compare yet.
        Ok(skills.path == other.path)
    }

    /// An enclosing repository can track a link inside a nested checkout.
    /// Run git only at a .git marker, never in a bare tree the project
    /// could have supplied.
    fn tracked(&mut self, path: &Path, link: &fs::Metadata) -> Result<bool, PrepareError> {
        let parent = path.parent().expect("a link has a parent");
        let parent = fs::canonicalize(parent).with_path(parent)?;
        for folder in parent.ancestors() {
            // Git always checks the starting folder, even at a ceiling.
            if folder != parent && self.git_ceilings.iter().any(|ceiling| ceiling == folder) {
                break;
            }
            let marker = folder.join(CHECKOUT_GIT);
            if !marker.try_exists().with_path(&marker)? {
                continue;
            }
            let links = match self.links.entry(folder.to_path_buf()) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => entry.insert(index_links(folder, self.git_vars)?),
            };
            if links.contains(&identity(link)) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Verify git's own work tree before overriding it to list the index. Two
/// submodules can share one git directory and thus one index.
fn index_links(folder: &Path, git_vars: &[OsString]) -> Result<HashSet<(u64, u64)>, PrepareError> {
    let run = |args: &[&str]| git(folder, git_vars, args);
    match run(&["rev-parse", "--show-toplevel"]) {
        Ok(top) => {
            // Only strip the newline git added. The name can end in one.
            let name = OsStr::from_bytes(top.strip_suffix(b"\n").unwrap_or(&top));
            let here = fs::metadata(folder).with_path(folder)?;
            let there = fs::metadata(name).with_path(Path::new(name))?;
            if identity(&here) != identity(&there) {
                return Err(PrepareError::WrongWorkTree(folder.to_path_buf()));
            }
        }
        Err(error) => {
            // A .git file can point to a bare repository, which has no
            // work tree. Its index still counts.
            if !run(&["rev-parse", "--is-bare-repository"]).is_ok_and(|bare| bare == b"true\n") {
                return Err(error);
            }
        }
    }
    let listed = run(&["--work-tree=.", "ls-files", "-z", "--stage"])?;
    let mut links = HashSet::new();
    for entry in listed.split(|&byte| byte == 0) {
        // Each record is <mode> <object> <stage> TAB <path>.
        if entry.starts_with(b"120000 ")
            && let Some(tab) = entry.iter().position(|&byte| byte == b'\t')
            && let Ok(link) =
                fs::symlink_metadata(folder.join(OsStr::from_bytes(&entry[tab + 1..])))
            && link.is_symlink()
        {
            links.insert(identity(&link));
        }
    }
    Ok(links)
}

/// An inherited GIT_DIR or GIT_INDEX_FILE can redirect git to an unrelated
/// index, even with an explicit working directory.
fn git(folder: &Path, git_vars: &[OsString], args: &[&str]) -> Result<Vec<u8>, PrepareError> {
    let mut command = Command::new("git");
    for name in git_vars {
        command.env_remove(name);
    }
    let output = command
        .current_dir(folder)
        .args(["--no-optional-locks", "-c", "safe.bareRepository=explicit"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|source| PrepareError::RunGit {
            folder: folder.to_path_buf(),
            source,
        })?;
    if !output.status.success() {
        return Err(PrepareError::Git {
            folder: folder.to_path_buf(),
            status: output.status,
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    Ok(output.stdout)
}
