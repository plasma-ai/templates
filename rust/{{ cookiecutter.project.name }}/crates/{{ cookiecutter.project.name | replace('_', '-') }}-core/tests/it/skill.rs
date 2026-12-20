//! Tests for the installation of the bundled skills.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::unix;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context as _;
use {{ cookiecutter.project.name }}_core::skill;
use {{ cookiecutter.project.name }}_core::skill::InstallSkillsError;
use {{ cookiecutter.project.name }}_core::skill::InstalledSkill;
use {{ cookiecutter.project.name }}_core::skill::LinkSkillsError;
use {{ cookiecutter.project.name }}_core::skill::Root;
use tempfile::TempDir;

use crate::support::TestResult;

/// Checks that an install copies the bundled skills for both agents, and that
/// a second install restores a changed copy.
#[test]
fn install_copies_the_bundled_skills_and_replaces_an_earlier_copy() -> TestResult {
    let (_guard, root) = temp_root()?;
    let bundled = read_tree(Path::new(skill::SOURCE_DIR))?;

    let installed = install(&root)?;
    assert_eq!(read_tree(&root.join(".claude/skills"))?, bundled);
    assert_eq!(read_tree(&root.join(".agents/skills"))?, bundled);

    let first = installed.first().context("a skill should be bundled")?;
    fs::write(first.path.join("stray.md"), "left by an earlier version")?;
    fs::remove_file(first.path.join("SKILL.md"))?;
    assert_eq!(install(&root)?, installed);
    assert_eq!(read_tree(&root.join(".claude/skills"))?, bundled);
    assert_eq!(read_tree(&root.join(".agents/skills"))?, bundled);
    Ok(())
}

/// The links under a root with their targets, the folders made first, and the
/// skills directories that receive the skills, or `None` where the links form
/// a loop.
type LinkCase = (
    &'static [(&'static str, &'static str)],
    &'static [&'static str],
    Option<&'static [&'static str]>,
);

/// Checks that an install and a link make each agent's skills directory where
/// the links on its path lead: a link to a folder not made yet makes that
/// folder, agent directories that lead to one place receive the skills once,
/// and a loop of links fails with the error the system gives for it.
#[test]
fn skills_are_placed_where_the_links_on_an_agent_directory_lead() -> TestResult {
    let cases: [LinkCase; 5] = [
        (
            &[(".agents/skills", "../.claude/skills")],
            &[".claude/skills"],
            Some(&[".claude/skills"]),
        ),
        (
            &[(".claude/skills", "../.agents/skills")],
            &[],
            Some(&[".agents/skills"]),
        ),
        (
            &[(".claude/skills", "../shared")],
            &[],
            Some(&["shared", ".agents/skills"]),
        ),
        (
            &[(".claude", "config/claude")],
            &[],
            Some(&["config/claude/skills", ".agents/skills"]),
        ),
        (
            &[
                (".claude/skills", "../.agents/skills"),
                (".agents/skills", "../.claude/skills"),
            ],
            &[],
            None,
        ),
    ];
    let mut names = Vec::new();
    for entry in fs::read_dir(skill::SOURCE_DIR)? {
        names.push(entry?.file_name());
    }
    names.sort();
    for (links, made, places) in cases {
        for linking in [false, true] {
            let (_guard, root) = temp_root()?;
            for folder in made {
                fs::create_dir_all(root.join(folder))?;
            }
            for (link, target) in links {
                let link = root.join(link);
                let parent = link
                    .parent()
                    .context("a link under the root has a parent")?;
                fs::create_dir_all(parent)?;
                unix::fs::symlink(target, &link)?;
            }

            let placed: TestResult<Vec<InstalledSkill>> = if linking {
                link(Path::new(skill::CHECKOUT_DIR), &root).map_err(Into::into)
            } else {
                install(&root).map_err(Into::into)
            };
            let case = format!("{links:?}, linking: {linking}");
            match places {
                Some(places) => {
                    let paths: Vec<PathBuf> = placed?.into_iter().map(|skill| skill.path).collect();
                    let mut expected = Vec::new();
                    for place in places {
                        for name in &names {
                            expected.push(root.join(place).join(name));
                        }
                    }
                    assert_eq!(paths, expected, "{case}");
                    for path in &paths {
                        assert!(path.join("SKILL.md").is_file(), "{case}");
                    }
                }
                None => {
                    let looped = fs::metadata(root.join(links[0].0))
                        .err()
                        .context("the links should form a loop")?;
                    let error = placed.err().context("a loop of links should fail")?;
                    let found = error.root_cause().downcast_ref::<io::Error>();
                    assert_eq!(
                        found.and_then(io::Error::raw_os_error),
                        looped.raw_os_error(),
                        "{case}: {error:#}"
                    );
                }
            }
        }
    }
    Ok(())
}

/// A missing directory or regular file cannot be traversed with `..`.
/// Installing into the shortened path would replace an unrelated skill.
#[test]
fn an_invalid_link_does_not_replace_a_skill_at_a_shorter_path() -> TestResult {
    for file in [false, true] {
        let (_guard, root) = temp_root()?;
        let skill = root.join("shared/{{ cookiecutter.project.name }}");
        fs::create_dir_all(&skill)?;
        let marker = skill.join("draft.md");
        fs::write(&marker, "draft")?;
        if file {
            fs::write(root.join("part"), "a file")?;
        }
        fs::create_dir(root.join(".agents"))?;
        unix::fs::symlink("../part/../shared", root.join(".agents/skills"))?;
        assert!(install(&root).is_err());
        assert!(link(Path::new(skill::CHECKOUT_DIR), &root).is_err());
        assert_eq!(fs::read_to_string(marker)?, "draft");
        assert!(!root.join(".claude").exists());
    }
    Ok(())
}

/// A directory traversed before `..` must survive the install. Replacing
/// it with a link would redirect the agent to the checkout.
#[test]
fn replacing_a_skill_preserves_directories_the_other_agent_needs() -> TestResult {
    for suffix in ["..", "stale/../../../shared"] {
        let (_guard, root) = temp_root()?;
        let skill = root.join(".claude/skills/{{ cookiecutter.project.name }}");
        fs::create_dir_all(skill.join("stale"))?;
        fs::write(skill.join("draft.md"), "only copy")?;
        fs::create_dir(root.join(".agents"))?;
        let target = Path::new("../.claude/skills/{{ cookiecutter.project.name }}").join(suffix);
        unix::fs::symlink(target, root.join(".agents/skills"))?;

        assert!(matches!(
            install(&root),
            Err(InstallSkillsError::PrepareDirectory(_))
        ));
        assert!(matches!(
            link(Path::new(skill::CHECKOUT_DIR), &root),
            Err(LinkSkillsError::PrepareDirectory(_))
        ));
        assert!(skill.join("stale").is_dir());
        assert_eq!(fs::read(skill.join("draft.md"))?, b"only copy");
        assert!(!root.join(".claude/shared").exists());
    }
    Ok(())
}

/// The second agent may create the first skill directory under another
/// spelling before the first skill is placed.
#[test]
fn a_new_destination_cannot_be_inside_the_first_skill() -> TestResult {
    let (_guard, root) = temp_root()?;
    fs::create_dir(root.join(".agents"))?;
    if !root.join(".AGENTS").is_dir() {
        return Ok(());
    }
    let name = "{{ cookiecutter.project.name }}".to_uppercase();
    let target = root.join(".claude/skills").join(name).join("nested");
    unix::fs::symlink(&target, root.join(".agents/skills"))?;
    assert!(install(&root).is_err());
    assert!(!target.join("{{ cookiecutter.project.name }}/SKILL.md").exists());
    Ok(())
}

/// A skill can contain the other destination or the checkout itself.
/// Use a disposable source tree so a regression cannot damage the clone.
#[test]
fn replacing_a_skill_preserves_the_checkout_and_both_destinations() -> TestResult {
    for destination in ["source", "checkout", "other agent", "other agent link"] {
        let (_guard, root) = temp_root()?;
        let tree = root.join("tree");
        let source = tree.join("{{ cookiecutter.project.name }}/skills");
        let skill = source.join("{{ cookiecutter.project.name }}");
        fs::create_dir_all(&skill)?;
        fs::create_dir(tree.join(".git"))?;
        fs::write(skill.join("SKILL.md"), "uncommitted edit")?;
        let first = root.join(".claude/skills/{{ cookiecutter.project.name }}");
        if destination == "other agent link" {
            fs::create_dir_all(first.parent().unwrap())?;
            fs::create_dir(root.join("shared"))?;
            unix::fs::symlink(root.join("shared"), &first)?;
        } else {
            fs::create_dir_all(&first)?;
        }
        fs::write(first.join("draft.md"), "draft")?;
        fs::create_dir(root.join(".agents"))?;
        let target = match destination {
            "source" => &source,
            "checkout" => &tree,
            _ => &first,
        };
        unix::fs::symlink(target, root.join(".agents/skills"))?;
        if target == &first {
            assert!(install(&root).is_err());
        }
        assert!(link(&tree, &root).is_err(), "{destination}");
        assert_eq!(
            fs::read_to_string(skill.join("SKILL.md"))?,
            "uncommitted edit"
        );
        assert_eq!(fs::read_to_string(first.join("draft.md"))?, "draft");
    }
    Ok(())
}

/// A source link can lead to the only copy of a different skill in the
/// second agent's directory. Neither agent should be touched.
#[test]
fn a_source_link_preserves_the_installed_skills() -> TestResult {
    let (_guard, root) = temp_root()?;
    let tree = root.join("tree");
    let source = tree.join("{{ cookiecutter.project.name }}/skills");
    fs::create_dir_all(source.join("alpha"))?;
    fs::create_dir(tree.join(".git"))?;
    let installed = root.join(".agents/skills/alpha");
    fs::create_dir_all(&installed)?;
    fs::write(installed.join("SKILL.md"), "only copy")?;
    unix::fs::symlink(&installed, source.join("beta"))?;

    let result = link(&tree, &root);
    assert!(matches!(result, Err(LinkSkillsError::ReadSource(_))));
    assert!(!root.join(".claude").exists());
    assert_eq!(fs::read_to_string(installed.join("SKILL.md"))?, "only copy");
    Ok(())
}

/// Checks that a link replaces an installed copy and points each agent at the
/// source folder, so an edit there needs no further install.
#[test]
fn link_points_both_agents_at_the_source_folder() -> TestResult {
    let (_guard, root) = temp_root()?;
    let source = Path::new(skill::SOURCE_DIR).canonicalize()?;
    let installed = install(&root)?;

    let linked = link(Path::new(skill::CHECKOUT_DIR), &root)?;
    assert_eq!(linked, installed);
    for skill in &linked {
        assert_eq!(fs::read_link(&skill.path)?, source.join(&skill.name));
    }
    assert_eq!(
        read_tree(&root.join(".agents/skills"))?,
        read_tree(&source)?
    );
    Ok(())
}

/// Checks that a link is made only into a git checkout: a tree that is not
/// there, which a binary built on another machine meets, and a tree that holds
/// the skills but no `.git`, as a source archive unpacked into an installer's
/// cache does, are typed failures that write nothing. From a checkout, every
/// skill is linked into one agent's folder, then the next.
#[test]
fn link_takes_the_skills_of_a_checkout_alone() -> TestResult {
    let names = ["alpha", "beta"];
    // Each case is whether the tree holds the skills, and whether it holds a
    // `.git`.
    for (skills, git) in [(false, false), (true, false), (true, true)] {
        let (_guard, root) = temp_root()?;
        let tree = root.join("tree");
        let source = tree.join("{{ cookiecutter.project.name }}/skills");
        if skills {
            for name in names {
                fs::create_dir_all(source.join(name))?;
                fs::write(source.join(name).join("SKILL.md"), "a skill\n")?;
            }
        }
        if git {
            fs::create_dir(tree.join(".git"))?;
        }
        let home = root.join("home");
        fs::create_dir(&home)?;

        let result = link(&tree, &home);
        if git {
            let mut expected = Vec::new();
            for agent in [".claude/skills", ".agents/skills"] {
                for name in names {
                    expected.push((home.join(agent).join(name), source.join(name)));
                }
            }
            let mut found = Vec::new();
            for placed in result? {
                let target = fs::read_link(&placed.path)?;
                found.push((placed.path, target));
            }
            assert_eq!(found, expected);
        } else {
            assert!(
                matches!(result, Err(LinkSkillsError::ReadSource(_))),
                "skills: {skills}, {result:?}"
            );
            assert_eq!(fs::read_dir(&home)?.count(), 0, "skills: {skills}");
        }
    }
    Ok(())
}

/// Installs the bundled skills under `root`, as under a home, and returns each
/// as placed.
fn install(root: &Path) -> Result<Vec<InstalledSkill>, InstallSkillsError> {
    let mut placed = Vec::new();
    skill::install(
        Root::Home(root),
        |skill| -> Result<(), InstallSkillsError> {
            placed.push(skill);
            Ok(())
        },
    )?;
    Ok(placed)
}

/// Links the skills of the checkout `checkout` under `root`, as under a home,
/// and returns each link as placed.
fn link(checkout: &Path, root: &Path) -> Result<Vec<InstalledSkill>, LinkSkillsError> {
    let mut placed = Vec::new();
    skill::link(
        checkout,
        Root::Home(root),
        |skill| -> Result<(), LinkSkillsError> {
            placed.push(skill);
            Ok(())
        },
    )?;
    Ok(placed)
}

/// Creates a temporary directory for one test and returns it with its
/// canonical path, since a temporary directory is often behind a symlink.
fn temp_root() -> TestResult<(TempDir, PathBuf)> {
    let guard = tempfile::Builder::new()
        .prefix("{{ cookiecutter.project.name }}-test-")
        .tempdir()?;
    let root = guard.path().canonicalize()?;
    Ok((guard, root))
}

/// Reads the tree under `root` as relative paths, each with its contents when
/// it is a file.
fn read_tree(root: &Path) -> TestResult<BTreeMap<PathBuf, Option<Vec<u8>>>> {
    let mut tree = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            let relative = path.strip_prefix(root)?.to_path_buf();
            if path.is_dir() {
                tree.insert(relative, None);
                pending.push(path);
            } else {
                tree.insert(relative, Some(fs::read(&path)?));
            }
        }
    }
    Ok(tree)
}
