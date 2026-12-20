//! The agent skills bundled with the binary, and their installation.

use std::ffi::OsString;
use std::fs;
use std::fs::Permissions;
use std::io;
use std::os::unix;
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use include_dir::Dir;
use include_dir::DirEntry;
use include_dir::include_dir;

use crate::path_error::IoResultExt as _;
use crate::path_error::PathError;

mod project;

pub use project::PrepareError;

/// The skills folder of the repository, embedded at build time.
static SKILLS: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../../{{ cookiecutter.project.name }}/skills");

/// The root of the clone this crate was built in.
///
/// The tree exists only on the machine that built the crate, and only while
/// it does. It is the checkout [`link`] is given in a development build, and
/// [`link`] refuses a tree that is no checkout, such as the one an installer
/// unpacks a source archive into and may delete later. A git install builds in
/// a checkout of its own in the installer's cache, which [`link`] cannot tell
/// from a development clone.
pub const CHECKOUT_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// The skills folder of the clone this crate was built in, which the bundled
/// skills are embedded from.
pub const SOURCE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../{{ cookiecutter.project.name }}/skills");

/// The skills folder of a checkout, relative to its root.
const CHECKOUT_SKILLS: &str = "{{ cookiecutter.project.name }}/skills";

/// The git folder or file that marks a checkout, relative to its root.
const CHECKOUT_GIT: &str = ".git";

/// The mode of a file of a skill, as a package installs it.
const FILE_MODE: u32 = 0o644;

/// The mode of a directory of a skill, as a package installs it.
const DIR_MODE: u32 = 0o755;

/// The skills directory of each agent, relative to the installation root.
const AGENT_DIRS: [&str; 2] = [".claude/skills", ".agents/skills"];

/// The most links [`resolve`] follows on one path, as many as Linux follows in
/// one lookup.
const MAX_LINKS: usize = 40;

/// A bundled skill as written into one agent's skills directory.
#[derive(Debug, PartialEq, Eq)]
pub struct InstalledSkill {
    /// The skill's name, which is also the name of its directory.
    pub name: String,
    /// The directory the skill was written to.
    pub path: PathBuf,
}

/// The folder the skills are placed under, which decides the mode of the
/// folders made on the way to each agent's skills directory.
#[derive(Debug, Clone, Copy)]
pub enum Root<'a> {
    /// A user's home directory, whose folders made here keep the mode the
    /// user's umask gives them, as the rest of the home does.
    Home(&'a Path),
    /// A project, whose copy every user of the checkout reads, so the folders
    /// made here take the mode a package installs a folder with.
    Project {
        /// The directory to install into.
        path: &'a Path,
        /// The shell's logical working directory, if set.
        pwd: Option<&'a Path>,
        /// Inherited git variables to drop when looking up the project's index.
        git_vars: &'a [OsString],
        /// Directories at which to stop looking for a repository.
        git_ceilings: &'a [PathBuf],
    },
}

impl<'a> Root<'a> {
    /// Returns the folder itself.
    fn path(self) -> &'a Path {
        match self {
            Self::Home(path) | Self::Project { path, .. } => path,
        }
    }
}

/// The failure of [`install`].
#[derive(Debug, thiserror::Error)]
pub enum InstallSkillsError {
    /// An agent's skills directory could not be created or resolved.
    #[error("cannot prepare the skills directory")]
    PrepareDirectory(#[source] PrepareError),
    /// A skill could not be written into an agent's skills directory.
    #[error("cannot write skill {name:?}")]
    WriteSkill {
        /// The name of the skill.
        name: String,
        /// The filesystem call that failed.
        source: PathError,
    },
}

/// The failure of [`link`].
#[derive(Debug, thiserror::Error)]
pub enum LinkSkillsError {
    /// The skills of the development clone could not be read, as when no clone
    /// holds them, or the tree that holds them is no git checkout.
    #[error("cannot read the skills of the development clone")]
    ReadSource(#[source] PathError),
    /// An agent's skills directory could not be created or resolved.
    #[error("cannot prepare the skills directory")]
    PrepareDirectory(#[source] PrepareError),
    /// A skill could not be linked into an agent's skills directory.
    #[error("cannot link skill {name:?}")]
    LinkSkill {
        /// The name of the skill.
        name: String,
        /// The filesystem call that failed.
        source: PathError,
    },
}

/// Installs every bundled skill for Claude Code and Codex under `root`, and
/// hands each skill to `placed` as soon as it is written: every skill into one
/// agent's directory, then the next.
///
/// A project install refuses tracked symlinks on the way to either agent,
/// except for a link between their skills directories. A home install
/// follows the user's links, including those in a dotfiles repository.
///
/// Each skill replaces whatever its directory held before. An agent's skills
/// directory is made where the links on its path lead, so a link to a folder
/// not made yet makes that folder, and agent directories that resolve to one
/// place are written once. The folders made on the way to a skills directory
/// take their mode from `root`. A failure of `placed` stops the install there.
///
/// # Errors
///
/// Returns [`InstallSkillsError::PrepareDirectory`] when a skills directory
/// cannot be created or resolved or a source skill is a symlink,
/// [`InstallSkillsError::WriteSkill`] when a skill cannot be written, and the
/// error of `placed`.
pub fn install<E>(
    root: Root<'_>,
    mut placed: impl FnMut(InstalledSkill) -> Result<(), E>,
) -> Result<(), E>
where
    E: From<InstallSkillsError>,
{
    let mut skills: Vec<&Dir<'_>> = SKILLS.dirs().collect();
    // A packaged binary need not have a development checkout.
    let source = Path::new(SOURCE_DIR).canonicalize().ok();
    if let Some(source) = &source {
        source_skills(source)
            .map_err(PrepareError::from)
            .map_err(InstallSkillsError::PrepareDirectory)?;
    }
    let names = skills.iter().map(|skill| skill.path());
    let targets = prepare_targets(root, source.as_deref(), names)
        .map_err(InstallSkillsError::PrepareDirectory)?;
    skills.sort_by_key(|skill| skill.path());
    for target in &targets {
        for skill in &skills {
            let name = skill.path().display().to_string();
            let path = target.join(skill.path());
            if let Err(source) = remove(&path).and_then(|()| write_tree(skill, target)) {
                return Err(InstallSkillsError::WriteSkill { name, source }.into());
            }
            placed(InstalledSkill { name, path })?;
        }
    }
    Ok(())
}

/// Links every skill folder of the git checkout `checkout` for Claude Code and
/// Codex under `root`, and hands each link to `placed` as soon as it is made,
/// as [`install`] hands each skill. The same project link checks apply.
///
/// Each link replaces whatever its place held before, so an edit to a skill in
/// the checkout applies with no further install. Agent directories that
/// resolve to one place are linked once, and the folders made on the way to
/// them take their mode from `root`.
///
/// # Errors
///
/// Returns [`LinkSkillsError::ReadSource`] when `checkout` holds no `.git` or
/// its skills folder cannot be read, [`LinkSkillsError::PrepareDirectory`] when
/// a skills directory cannot be created or resolved,
/// [`LinkSkillsError::LinkSkill`] when a link cannot be created, and the error
/// of `placed`.
pub fn link<E>(
    checkout: &Path,
    root: Root<'_>,
    mut placed: impl FnMut(InstalledSkill) -> Result<(), E>,
) -> Result<(), E>
where
    E: From<LinkSkillsError>,
{
    let source = checkout_source(checkout).map_err(LinkSkillsError::ReadSource)?;
    let skills = source_skills(&source).map_err(LinkSkillsError::ReadSource)?;
    let names = skills.iter().map(|(name, _)| Path::new(name));
    let targets =
        prepare_targets(root, Some(&source), names).map_err(LinkSkillsError::PrepareDirectory)?;
    for target in &targets {
        for (name, skill) in &skills {
            let path = target.join(name);
            let made =
                remove(&path).and_then(|()| unix::fs::symlink(skill, &path).with_path(&path));
            if let Err(source) = made {
                let name = name.clone();
                return Err(LinkSkillsError::LinkSkill { name, source }.into());
            }
            placed(InstalledSkill {
                name: name.clone(),
                path,
            })?;
        }
    }
    Ok(())
}

/// Returns the canonical skills folder of the git checkout.
fn checkout_source(checkout: &Path) -> Result<PathBuf, PathError> {
    // A source archive unpacked into an installer's cache holds the skills
    // folder too, and a link into it breaks once the cache is cleaned.
    let git = checkout.join(CHECKOUT_GIT);
    fs::symlink_metadata(&git).with_path(&git)?;
    let source = checkout.join(CHECKOUT_SKILLS);
    fs::canonicalize(&source).with_path(&source)
}

/// List the source skills in name order before either install mode writes
/// anything. A link could point to the only copy in an agent's directory.
fn source_skills(source: &Path) -> Result<Vec<(String, PathBuf)>, PathError> {
    let mut skills = Vec::new();
    for entry in fs::read_dir(source).with_path(source)? {
        let entry = entry.with_path(source)?;
        let path = entry.path();
        let kind = entry.file_type().with_path(&path)?;
        if kind.is_symlink() {
            return Err(io::Error::other("the source skill is a symbolic link")).with_path(&path);
        }
        if kind.is_dir() {
            skills.push((entry.file_name().to_string_lossy().into_owned(), path));
        }
    }
    skills.sort();
    Ok(skills)
}

/// The path an agent uses, its destination, and every link in between.
struct Destination {
    agent: PathBuf,
    path: PathBuf,
    links: Vec<PathBuf>,
}

/// Checks and resolves both destinations before creating either one. A link
/// to a folder not made yet must create its target, and an error in the
/// second path's resolution must leave the first untouched.
fn prepare_targets<'a>(
    root: Root<'_>,
    source: Option<&Path>,
    names: impl Iterator<Item = &'a Path>,
) -> Result<Vec<PathBuf>, PrepareError> {
    let [claude, codex] = AGENT_DIRS.map(|dir| resolve(root.path().join(dir)));
    let resolved = [claude?, codex?];
    if let Root::Project {
        path,
        pwd,
        git_vars,
        git_ceilings,
    } = root
    {
        project::check(path, pwd, git_vars, git_ceilings, &resolved)?;
    }
    let mut targets = Vec::new();
    for Destination { agent, path, .. } in &resolved {
        // A folder already there keeps its own mode.
        let made: Vec<&Path> = match root {
            Root::Home(_) => Vec::new(),
            Root::Project { .. } => path
                .ancestors()
                .take_while(|folder| fs::symlink_metadata(folder).is_err())
                .collect(),
        };
        fs::create_dir_all(path).with_path(path)?;
        for folder in made {
            fs::set_permissions(folder, Permissions::from_mode(DIR_MODE)).with_path(folder)?;
        }
        // The agent must be able to follow the original path, too.
        let target = fs::canonicalize(agent).with_path(agent)?;
        if !targets.contains(&target) {
            targets.push(target);
        }
    }
    // Replacing one skill must not remove a source tree or the directory
    // where the other agent expects to find its skills.
    for name in names {
        for target in &targets {
            let path = target.join(name);
            if source.is_some_and(|source| contains(source, target) || contains(&path, source)) {
                return Err(io::Error::other(
                    "installing here would overwrite the source skills",
                ))
                .with_path(&path)
                .map_err(Into::into);
            }
            let links = resolved.iter().flat_map(|dir| &dir.links);
            if targets
                .iter()
                .chain(links)
                .any(|other| contains(&path, other))
            {
                return Err(io::Error::other(
                    "installing here would overwrite an agent's skills directory",
                ))
                .with_path(&path)
                .map_err(Into::into);
            }
        }
    }
    Ok(targets)
}

/// Check the identity of existing entries too. A case-insensitive
/// filesystem can find the same directory under different spellings.
/// Never follow the leaf link that the installer itself will replace.
fn contains(parent: &Path, child: &Path) -> bool {
    if child.starts_with(parent) {
        return true;
    }
    let Ok(parent) = fs::symlink_metadata(parent) else {
        return false;
    };
    child.ancestors().any(|path| {
        fs::symlink_metadata(path)
            .is_ok_and(|entry| (entry.dev(), entry.ino()) == (parent.dev(), parent.ino()))
    })
}

/// Follows every link on the way to an agent, including links reached
/// through another link. Missing directories can be created at the end.
fn resolve(agent: PathBuf) -> Result<Destination, PathError> {
    let mut rest = path::absolute(&agent).with_path(&agent)?;
    let mut links = Vec::new();
    'walk: loop {
        let mut resolved = PathBuf::new();
        let mut parts = rest.components();
        while let Some(part) = parts.next() {
            if part == Component::ParentDir {
                // A missing or non-directory component before `..` would
                // leave the agent unable to reach the resulting directory.
                let parent = resolved.join("..");
                fs::metadata(&parent).with_path(&parent)?;
                resolved.pop();
                continue;
            }
            resolved.push(part);
            match fs::symlink_metadata(&resolved) {
                Ok(metadata) if !metadata.is_symlink() => continue,
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error).with_path(&resolved),
            }
            if links.len() == MAX_LINKS {
                // Preserve the system's own error for a loop.
                fs::metadata(&agent).with_path(&agent)?;
                return Err(io::Error::other("too many symbolic links")).with_path(&agent);
            }
            let target = fs::read_link(&resolved).with_path(&resolved)?;
            links.push(resolved.clone());
            resolved.pop();
            rest = resolved.join(target).join(parts.as_path());
            continue 'walk;
        }
        return Ok(Destination {
            agent,
            path: resolved,
            links,
        });
    }
}

/// Removes what `path` holds: a directory tree, a file or a link.
fn remove(path: &Path) -> Result<(), PathError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path).with_path(path),
        Ok(_) => fs::remove_file(path).with_path(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_path(path),
    }
}

/// Writes the embedded directory `dir`, with everything in it, under `root`,
/// each file and directory under the mode a package installs it with, whatever
/// the umask.
fn write_tree(dir: &Dir<'_>, root: &Path) -> Result<(), PathError> {
    let path = root.join(dir.path());
    fs::create_dir(&path).with_path(&path)?;
    for entry in dir.entries() {
        match entry {
            DirEntry::Dir(child) => write_tree(child, root)?,
            DirEntry::File(file) => {
                let path = root.join(file.path());
                fs::write(&path, file.contents()).with_path(&path)?;
                fs::set_permissions(&path, Permissions::from_mode(FILE_MODE)).with_path(&path)?;
            }
        }
    }
    fs::set_permissions(&path, Permissions::from_mode(DIR_MODE)).with_path(&path)
}
