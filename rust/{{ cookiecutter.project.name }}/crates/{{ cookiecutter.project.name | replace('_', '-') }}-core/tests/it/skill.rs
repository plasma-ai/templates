//! Tests for the installation of the bundled skills.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context as _;
use {{ cookiecutter.project.name }}_core::skill;
use {{ cookiecutter.project.name }}_core::skill::LinkSkillsError;
use tempfile::TempDir;

use crate::support::TestResult;

/// Checks that an install copies the bundled skills for both agents, and that
/// a second install restores a changed copy.
#[test]
fn install_copies_the_bundled_skills_and_replaces_an_earlier_copy() -> TestResult {
    let (_guard, root) = temp_root()?;
    let bundled = read_tree(Path::new(skill::SOURCE_DIR))?;

    let installed = skill::install(&root)?;
    assert_eq!(read_tree(&root.join(".claude/skills"))?, bundled);
    assert_eq!(read_tree(&root.join(".agents/skills"))?, bundled);

    let first = installed.first().context("a skill should be bundled")?;
    fs::write(first.path.join("stray.md"), "left by an earlier version")?;
    fs::remove_file(first.path.join("SKILL.md"))?;
    assert_eq!(skill::install(&root)?, installed);
    assert_eq!(read_tree(&root.join(".claude/skills"))?, bundled);
    assert_eq!(read_tree(&root.join(".agents/skills"))?, bundled);
    Ok(())
}

/// Checks that an install and a link make each agent's skills directory where
/// the links on its path lead: a link to a folder not made yet makes that
/// folder, and agent directories that lead to one place receive the skills
/// once.
#[test]
fn skills_are_placed_where_the_links_on_an_agent_directory_lead() -> TestResult {
    // Each case is a link under the root, its target, whether the target is
    // made first, and the skills directories that receive the skills.
    let cases: [(&str, &str, bool, &[&str]); 4] = [
        (
            ".agents/skills",
            "../.claude/skills",
            true,
            &[".claude/skills"],
        ),
        (
            ".claude/skills",
            "../.agents/skills",
            false,
            &[".agents/skills"],
        ),
        (
            ".claude/skills",
            "../shared",
            false,
            &["shared", ".agents/skills"],
        ),
        (
            ".claude",
            "config/claude",
            false,
            &["config/claude/skills", ".agents/skills"],
        ),
    ];
    let mut names = Vec::new();
    for entry in fs::read_dir(skill::SOURCE_DIR)? {
        names.push(entry?.file_name());
    }
    names.sort();
    for (link, target, made, places) in cases {
        for linking in [false, true] {
            let (_guard, root) = temp_root()?;
            let link = root.join(link);
            let parent = link
                .parent()
                .context("a link under the root has a parent")?;
            fs::create_dir_all(parent)?;
            if made {
                fs::create_dir_all(parent.join(target))?;
            }
            unix::fs::symlink(target, &link)?;

            let placed = if linking {
                skill::link(Path::new(skill::SOURCE_DIR), &root)?
            } else {
                skill::install(&root)?
            };
            let paths: Vec<PathBuf> = placed.into_iter().map(|skill| skill.path).collect();
            let mut expected = Vec::new();
            for place in places {
                for name in &names {
                    expected.push(root.join(place).join(name));
                }
            }
            let case = format!("{} -> {target}, linking: {linking}", link.display());
            assert_eq!(paths, expected, "{case}");
            for path in &paths {
                assert!(path.join("SKILL.md").is_file(), "{case}");
            }
        }
    }
    Ok(())
}

/// Checks that a link replaces an installed copy and points each agent at the
/// source folder, so an edit there needs no further install.
#[test]
fn link_points_both_agents_at_the_source_folder() -> TestResult {
    let (_guard, root) = temp_root()?;
    let source = Path::new(skill::SOURCE_DIR).canonicalize()?;
    let installed = skill::install(&root)?;

    let linked = skill::link(&source, &root)?;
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

/// Checks that a source folder that is not there is a typed failure, which is
/// what a binary built on another machine meets.
#[test]
fn link_fails_when_the_source_folder_is_missing() -> TestResult {
    let (_guard, root) = temp_root()?;
    let result = skill::link(&root.join("no-clone"), &root);
    assert!(
        matches!(result, Err(LinkSkillsError::ReadSource(_))),
        "{result:?}"
    );
    Ok(())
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
