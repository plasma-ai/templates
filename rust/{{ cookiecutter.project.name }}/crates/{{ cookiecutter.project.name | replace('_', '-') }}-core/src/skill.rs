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
pub const CHECKOUT_DIR: &str = env!("SKILL_CHECKOUT_DIR");

/// The skills folder of the clone this crate was built in, which the bundled
/// skills are embedded from.
pub const SOURCE_DIR: &str = concat!(env!("SKILL_CHECKOUT_DIR"), "/{{ cookiecutter.project.name }}/skills");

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
    placed: impl FnMut(InstalledSkill) -> Result<(), E>,
) -> Result<(), E>
where
    E: From<InstallSkillsError>,
{
    copy_skills(root, Path::new(SOURCE_DIR), placed)
}

/// Copy the embedded skills, protecting the build checkout when present.
fn copy_skills<E>(
    root: Root<'_>,
    source: &Path,
    mut placed: impl FnMut(InstalledSkill) -> Result<(), E>,
) -> Result<(), E>
where
    E: From<InstallSkillsError>,
{
    let mut skills: Vec<&Dir<'_>> = SKILLS.dirs().filter(|dir| has_bundled_file(dir)).collect();
    let source = build_source(source)
        .map_err(PrepareError::from)
        .map_err(InstallSkillsError::PrepareDirectory)?;
    let names = skills.iter().map(|skill| skill.path());
    let targets = prepare_targets(root, source.as_ref(), names)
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
    let names = source.skills.iter().map(|(name, _)| Path::new(name));
    let targets =
        prepare_targets(root, Some(&source), names).map_err(LinkSkillsError::PrepareDirectory)?;
    for target in &targets {
        for (name, skill) in &source.skills {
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

/// A packaged binary can outlive its build directory or come from a
/// private build machine. A visible checkout still needs protection,
/// even if a link to its skills or package directory has gone stale.
fn build_source(source: &Path) -> Result<Option<Source>, PathError> {
    // If we cannot even reach the package entry, an install cannot
    // replace it. Fail on errors inside a reachable package.
    if let Some(package) = source.parent()
        && fs::symlink_metadata(package)
            .is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
    {
        return Ok(None);
    }
    match fs::symlink_metadata(source) {
        Ok(_) => source_skills(source).map(Some),
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                && !source.parent().is_some_and(Path::is_symlink) =>
        {
            Ok(None)
        }
        Err(error) => Err(error).with_path(source),
    }
}

/// Returns the skills of the git checkout.
fn checkout_source(checkout: &Path) -> Result<Source, PathError> {
    // A source archive unpacked into an installer's cache holds the skills
    // folder too, and a link into it breaks once the cache is cleaned.
    let git = checkout.join(CHECKOUT_GIT);
    fs::symlink_metadata(&git).with_path(&git)?;
    source_skills(&checkout.join(CHECKOUT_SKILLS))
}

/// Keep the links and directories on the way to the physical source too.
struct Source {
    path: PathBuf,
    required: Vec<PathBuf>,
    skills: Vec<(String, PathBuf)>,
}

/// List the source skills in name order before either install mode writes
/// anything. A link could point to the only copy in an agent's directory.
fn source_skills(source: &Path) -> Result<Source, PathError> {
    let mut required = Vec::new();
    resolve(source.to_path_buf(), &mut required)?;
    let path = fs::canonicalize(source).with_path(source)?;
    let mut skills = Vec::new();
    for entry in fs::read_dir(&path).with_path(&path)? {
        let entry = entry.with_path(&path)?;
        let path = entry.path();
        let kind = entry.file_type().with_path(&path)?;
        if kind.is_symlink() {
            return Err(io::Error::other("the source skill is a symbolic link")).with_path(&path);
        }
        if kind.is_dir() && check_skill(&path)? {
            let Ok(name) = entry.file_name().into_string() else {
                return Err(io::Error::other("the source skill name is not valid UTF-8"))
                    .with_path(&path);
            };
            skills.push((name, path));
        }
    }
    skills.sort();
    Ok(Source {
        path,
        required,
        skills,
    })
}

/// Check every descendant, even after finding a file. An empty tree left
/// by a failed install must not replace a user's skill on retry.
fn check_skill(skill: &Path) -> Result<bool, PathError> {
    let mut pending = vec![skill.to_path_buf()];
    let mut found = false;
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).with_path(&dir)? {
            let entry = entry.with_path(&dir)?;
            let path = entry.path();
            let kind = entry.file_type().with_path(&path)?;
            if kind.is_symlink() {
                return Err(io::Error::other(
                    "the source skill contains a symbolic link",
                ))
                .with_path(&path);
            }
            if kind.is_dir() {
                pending.push(path);
            } else {
                found |= kind.is_file();
            }
        }
    }
    Ok(found)
}

/// An empty tree is not a skill in a packaged copy either.
fn has_bundled_file(dir: &Dir<'_>) -> bool {
    dir.files().next().is_some() || dir.dirs().any(has_bundled_file)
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
    source: Option<&Source>,
    names: impl Iterator<Item = &'a Path> + Clone,
) -> Result<Vec<PathBuf>, PrepareError> {
    let mut required = Vec::new();
    let [claude, codex] = AGENT_DIRS.map(|dir| resolve(root.path().join(dir), &mut required));
    let resolved = [claude?, codex?];
    if let Root::Project {
        path,
        pwd,
        git_vars,
        git_ceilings,
    } = root
    {
        project::check(path, pwd, git_vars, git_ceilings, &resolved, &mut required)?;
    }
    let paths = resolved.each_ref().map(|dir| dir.path.clone());
    check_targets(&paths, &required, source, names.clone())?;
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
    // A case-insensitive volume can reveal new aliases after creation.
    check_targets(&targets, &required, source, names)?;
    Ok(targets)
}

/// Replacing one skill must never remove the source or the other agent's destination.
fn check_targets<'a>(
    targets: &[PathBuf],
    required: &[PathBuf],
    source: Option<&Source>,
    names: impl Iterator<Item = &'a Path>,
) -> Result<(), PathError> {
    // Even with no skills to install, creating a destination here would
    // add a directory to the source.
    if let Some(source) = source
        && let Some(target) = targets.iter().find(|dir| contains(&source.path, dir))
    {
        return Err(io::Error::other(
            "installing here would overwrite the source skills",
        ))
        .with_path(target);
    }
    for name in names {
        for target in targets {
            let path = target.join(name);
            if source.is_some_and(|source| {
                contains(&path, &source.path)
                    || source.required.iter().any(|part| contains(&path, part))
            }) {
                return Err(io::Error::other(
                    "installing here would overwrite the source skills",
                ))
                .with_path(&path);
            }
            if targets
                .iter()
                .chain(required)
                .any(|other| contains(&path, other))
            {
                return Err(io::Error::other(
                    "installing here would overwrite an agent's skills directory",
                ))
                .with_path(&path);
            }
        }
    }
    Ok(())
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
fn resolve(agent: PathBuf, required: &mut Vec<PathBuf>) -> Result<Destination, PathError> {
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
                // This directory must survive even though it is absent
                // from the resolved path.
                required.push(resolved.clone());
                resolved.pop();
                continue;
            }
            resolved.push(part);
            match fs::symlink_metadata(&resolved) {
                Ok(metadata) if !metadata.is_symlink() => {
                    // The next lookup checks every directory except the last.
                    if !metadata.is_dir() && parts.as_path().as_os_str().is_empty() {
                        return Err(io::Error::from(io::ErrorKind::NotADirectory))
                            .with_path(&resolved);
                    }
                    continue;
                }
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
            required.push(resolved.clone());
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

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    /// Embedded skills can be installed by another user who cannot
    /// traverse the build account's home directory.
    #[test]
    fn a_packaged_copy_works_without_access_to_the_build_account() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        let home = root.path().join("builder");
        let source = home.join("checkout").join(CHECKOUT_SKILLS);
        fs::create_dir(&home)?;
        let destinations = Root::Home(root.path());
        fs::set_permissions(&home, Permissions::from_mode(0o000))?;
        let result = copy_skills::<InstallSkillsError>(destinations, &source, |_| Ok(()));
        fs::set_permissions(&home, Permissions::from_mode(0o700))?;
        result?;
        for agent in [".agents", ".claude"] {
            assert!(
                root.path()
                    .join(agent)
                    .join("skills/{{ cookiecutter.project.name }}/SKILL.md")
                    .is_file()
            );
        }
        Ok(())
    }

    /// A branch switch can remove the crate but keep the checkout's skills.
    #[test]
    fn a_copy_protects_the_source_after_the_crate_moves() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        let skills = root.path().join(CHECKOUT_SKILLS);
        let skill = skills.join("{{ cookiecutter.project.name }}");
        fs::create_dir_all(&skill)?;
        let draft = skill.join("SKILL.md");
        fs::File::create(&draft)?.write_all(b"local edits")?;
        fs::create_dir(root.path().join(".agents"))?;
        unix::fs::symlink(&skills, root.path().join(".agents/skills"))?;

        // Replay the binary's source path in a checkout with no crates.
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        let checkout = manifest.ancestors().nth(2).unwrap();
        let source = root
            .path()
            .join(Path::new(SOURCE_DIR).strip_prefix(checkout)?);
        let root_dir = Root::Home(root.path());
        assert!(matches!(
            copy_skills::<InstallSkillsError>(root_dir, &source, |_| Ok(())),
            Err(InstallSkillsError::PrepareDirectory(_))
        ));
        assert!(!root.path().join(".claude").exists());
        assert_eq!(fs::read(draft)?, b"local edits");
        Ok(())
    }

    /// A package or skills link can outlive its target.
    #[test]
    fn a_dangling_source_link_survives_a_copy() -> anyhow::Result<()> {
        for part in ["{{ cookiecutter.project.name }}", CHECKOUT_SKILLS] {
            let root = tempfile::tempdir()?;
            let checkout = root.path().join("checkout");
            let source = checkout.join(CHECKOUT_SKILLS);
            let alias = checkout.join(part);
            fs::create_dir_all(alias.parent().unwrap())?;
            unix::fs::symlink("missing-target", &alias)?;
            fs::create_dir(root.path().join(".agents"))?;
            unix::fs::symlink(&checkout, root.path().join(".agents/skills"))?;

            let root_dir = Root::Home(root.path());
            assert!(matches!(
                copy_skills::<InstallSkillsError>(root_dir, &source, |_| Ok(())),
                Err(InstallSkillsError::PrepareDirectory(_))
            ));
            assert_eq!(fs::read_link(alias)?, Path::new("missing-target"));
            assert!(!root.path().join(".claude").exists());
        }
        Ok(())
    }

    /// Replacing an invalid byte with U+FFFD would select a different skill.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_invalid_skill_name_preserves_the_other_draft() -> anyhow::Result<()> {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt as _;

        let root = tempfile::tempdir()?;
        let checkout = root.path().join("checkout");
        let source = checkout.join(CHECKOUT_SKILLS);
        let skill = source.join(OsStr::from_bytes(b"draft-\xff"));
        fs::create_dir_all(&skill)?;
        fs::File::create(skill.join("SKILL.md"))?;
        fs::create_dir(checkout.join(CHECKOUT_GIT))?;
        let installed = root.path().join(".agents/skills/draft-\u{fffd}");
        fs::create_dir_all(&installed)?;
        let draft = installed.join("SKILL.md");
        fs::File::create(&draft)?.write_all(b"only copy")?;

        let root_dir = Root::Home(root.path());
        assert!(matches!(
            copy_skills::<InstallSkillsError>(root_dir, &source, |_| Ok(())),
            Err(InstallSkillsError::PrepareDirectory(_))
        ));
        assert!(matches!(
            link(&checkout, root_dir, |_| Ok::<_, LinkSkillsError>(())),
            Err(LinkSkillsError::ReadSource(_))
        ));
        assert!(!root.path().join(".claude").exists());
        assert_eq!(fs::read(draft)?, b"only copy");
        Ok(())
    }

    /// A nested source link can point at the only draft of the skill.
    #[test]
    fn a_link_inside_a_skill_preserves_the_draft_it_leads_to() -> anyhow::Result<()> {
        for name in ["SKILL.md", "references/draft.md"] {
            let root = tempfile::tempdir()?;
            let checkout = root.path().join("checkout");
            let source = checkout.join(CHECKOUT_SKILLS);
            let skill = source.join("{{ cookiecutter.project.name }}");
            fs::create_dir_all(skill.join("references"))?;
            fs::create_dir(checkout.join(CHECKOUT_GIT))?;
            let installed = root.path().join(".agents/skills/{{ cookiecutter.project.name }}");
            fs::create_dir_all(&installed)?;
            let draft = installed.join("SKILL.md");
            fs::File::create(&draft)?.write_all(b"only copy")?;
            unix::fs::symlink(&draft, skill.join(name))?;

            let root_dir = Root::Home(root.path());
            assert!(matches!(
                copy_skills::<InstallSkillsError>(root_dir, &source, |_| Ok(())),
                Err(InstallSkillsError::PrepareDirectory(_))
            ));
            assert!(matches!(
                link(&checkout, root_dir, |_| Ok::<_, LinkSkillsError>(())),
                Err(LinkSkillsError::ReadSource(_))
            ));
            assert!(!root.path().join(".claude").exists());
            assert_eq!(fs::read(&draft)?, b"only copy");
            assert_eq!(fs::read(skill.join(name))?, b"only copy");
        }
        Ok(())
    }

    /// Replacing the package link would hide the source even though the
    /// physical folder lies outside the destination.
    #[test]
    fn a_link_on_the_way_to_the_source_survives_both_install_modes() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        let checkout = root.path().join("checkout");
        fs::create_dir_all(checkout.join(CHECKOUT_GIT))?;
        let source = checkout.join(CHECKOUT_SKILLS);
        let package = root.path().join("package");
        let skill = package.join("skills/{{ cookiecutter.project.name }}");
        fs::create_dir_all(&skill)?;
        fs::File::create(skill.join("SKILL.md"))?.write_all(b"local edits")?;
        unix::fs::symlink(&package, checkout.join("{{ cookiecutter.project.name }}"))?;
        fs::create_dir(root.path().join(".agents"))?;
        unix::fs::symlink(&checkout, root.path().join(".agents/skills"))?;

        let root_dir = Root::Home(root.path());
        assert!(matches!(
            copy_skills::<InstallSkillsError>(root_dir, &source, |_| Ok(())),
            Err(InstallSkillsError::PrepareDirectory(_))
        ));
        assert!(matches!(
            link(&checkout, root_dir, |_| Ok::<_, LinkSkillsError>(())),
            Err(LinkSkillsError::PrepareDirectory(_))
        ));
        assert!(!root.path().join(".claude").exists());
        assert_eq!(fs::read_link(checkout.join("{{ cookiecutter.project.name }}"))?, package);
        assert_eq!(fs::read(source.join("{{ cookiecutter.project.name }}/SKILL.md"))?, b"local edits");
        Ok(())
    }

    /// Creating a destination inside the source would make the next link
    /// install replace an unrelated skill with an empty directory.
    #[test]
    fn a_refused_install_does_not_add_a_skill_on_retry() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        let checkout = root.path().join("checkout");
        let source = checkout.join(CHECKOUT_SKILLS);
        let skill = source.join("{{ cookiecutter.project.name }}");
        fs::create_dir_all(&skill)?;
        fs::File::create(skill.join("SKILL.md"))?;
        fs::create_dir(checkout.join(CHECKOUT_GIT))?;
        let personal = root.path().join(".agents/skills/personal-draft");
        fs::create_dir_all(&personal)?;
        let draft = personal.join("SKILL.md");
        fs::File::create(&draft)?.write_all(b"only copy")?;
        let agent = root.path().join(".claude/skills");
        fs::create_dir(root.path().join(".claude"))?;
        unix::fs::symlink(source.join("personal-draft"), &agent)?;

        let root_dir = Root::Home(root.path());
        assert!(matches!(
            copy_skills::<InstallSkillsError>(root_dir, &source, |_| Ok(())),
            Err(InstallSkillsError::PrepareDirectory(_))
        ));
        assert!(!source.join("personal-draft").exists());
        assert!(matches!(
            link(&checkout, root_dir, |_| Ok::<_, LinkSkillsError>(())),
            Err(LinkSkillsError::PrepareDirectory(_))
        ));
        assert!(!source.join("personal-draft").exists());

        fs::remove_file(agent)?;
        // An empty tree may also be left over from a separate attempt.
        fs::create_dir_all(source.join("personal-draft/nested"))?;
        link(&checkout, root_dir, |_| Ok::<_, LinkSkillsError>(()))?;
        assert!(root.path().join(".agents/skills/{{ cookiecutter.project.name }}").is_symlink());
        assert_eq!(fs::read(draft)?, b"only copy");
        Ok(())
    }
}
