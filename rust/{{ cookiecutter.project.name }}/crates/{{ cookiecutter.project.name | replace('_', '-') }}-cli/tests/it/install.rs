//! Tests for the `install` command.

use std::fs;
use std::fs::Permissions;
use std::os::unix;
use std::os::unix::fs::MetadataExt as _;
use std::os::unix::fs::PermissionsExt as _;

use insta::assert_snapshot;

use crate::support::Sandbox;
use crate::support::TestResult;

/// Checks that the skill lands in both agent directories of the home
/// directory, and that the narration is on stderr.
#[test]
fn install_writes_the_skill_for_both_agents() -> TestResult {
    let sandbox = Sandbox::new()?;
    assert_snapshot!(sandbox.run(&["install"])?, @"
    ------- stderr -------
    Installed {{ cookiecutter.project.name }} -> [ROOT]/home/.claude/skills/{{ cookiecutter.project.name }}.
    Installed {{ cookiecutter.project.name }} -> [ROOT]/home/.agents/skills/{{ cookiecutter.project.name }}.
    ");
    for agent in [".claude", ".agents"] {
        let skill = sandbox.home().join(agent).join("skills/{{ cookiecutter.project.name }}/SKILL.md");
        assert!(skill.is_file(), "{} should exist", skill.display());
    }
    Ok(())
}

/// Checks that the skill's files and folders take the modes a package installs
/// them with whatever the umask, and that the folders `install` makes on the
/// way to them do too in a project, which other users read, but keep the
/// umask's mode in a home. A folder already there keeps its own.
#[test]
fn install_writes_fixed_modes_under_any_umask() -> TestResult {
    let sandbox = Sandbox::new()?;
    // Each case is the command, the folder it installs under, and the mode of
    // the folders it makes there under `umask 077`.
    for (command, root, made) in [
        ("install", sandbox.home(), 0o700),
        ("install --project", sandbox.work(), 0o755),
    ] {
        let agents = root.join(".agents");
        fs::create_dir(&agents)?;
        fs::set_permissions(&agents, Permissions::from_mode(0o700))?;
        let script = format!("umask 077; exec \"$0\" {command}");
        let output = sandbox.observe(sandbox.shell(&script))?;
        assert!(output.status.success(), "{command}: {output}");
        let claude = root.join(".claude");
        let skill = claude.join("skills/{{ cookiecutter.project.name }}");
        for (path, mode) in [
            (claude.clone(), made),
            (claude.join("skills"), made),
            (agents.clone(), 0o700),
            (agents.join("skills"), made),
            (skill.clone(), 0o755),
            (skill.join("SKILL.md"), 0o644),
            (skill.join("agents"), 0o755),
            (skill.join("agents/openai.yaml"), 0o644),
        ] {
            let found = fs::metadata(&path)?.permissions().mode() & 0o7777;
            assert_eq!(found, mode, "{command}: {}", path.display());
        }
    }
    Ok(())
}

/// Checks that `--project` installs into the working directory, and that
/// `--quiet` silences the narration.
#[test]
fn quiet_project_install_writes_into_the_working_directory_in_silence() -> TestResult {
    let sandbox = Sandbox::new()?;
    assert_snapshot!(sandbox.run(&["--quiet", "install", "--project"])?, @"");
    let skill = sandbox.work().join(".claude/skills/{{ cookiecutter.project.name }}/SKILL.md");
    assert!(skill.is_file(), "{} should exist", skill.display());
    Ok(())
}

/// Checks that `--link` links each agent's skill to the development clone the
/// binary was built in.
#[test]
fn link_points_the_agents_at_the_development_clone() -> TestResult {
    let sandbox = Sandbox::new()?;
    assert_snapshot!(sandbox.run(&["install", "--link"])?, @"
    ------- stderr -------
    Linked {{ cookiecutter.project.name }} -> [ROOT]/home/.claude/skills/{{ cookiecutter.project.name }}.
    Linked {{ cookiecutter.project.name }} -> [ROOT]/home/.agents/skills/{{ cookiecutter.project.name }}.
    ");
    let skill = sandbox.home().join(".claude/skills/{{ cookiecutter.project.name }}");
    assert!(skill.is_symlink(), "{} should be a link", skill.display());
    assert!(
        skill.join("SKILL.md").is_file(),
        "{} should resolve",
        skill.display()
    );
    Ok(())
}

/// Checks that an agent's skills directory that is a link to a folder not made
/// yet, such as the other agent's, is followed and made, and that the skill
/// lands there once.
#[test]
fn install_follows_a_skills_link_to_a_folder_not_made_yet() -> TestResult {
    let sandbox = Sandbox::new()?;
    fs::create_dir(sandbox.home().join(".claude"))?;
    unix::fs::symlink("../.agents/skills", sandbox.home().join(".claude/skills"))?;
    assert_snapshot!(sandbox.run(&["install"])?, @"
    ------- stderr -------
    Installed {{ cookiecutter.project.name }} -> [ROOT]/home/.agents/skills/{{ cookiecutter.project.name }}.
    ");
    let skill = sandbox.home().join(".claude/skills/{{ cookiecutter.project.name }}/SKILL.md");
    assert!(skill.is_file(), "{} should exist", skill.display());
    Ok(())
}

/// Checks that a failure prints its whole cause chain and exits 2.
#[test]
fn a_failure_prints_its_cause_chain() -> TestResult {
    let sandbox = Sandbox::new()?;
    fs::write(
        sandbox.home().join(".claude"),
        "a file where a directory belongs",
    )?;
    assert_snapshot!(sandbox.run(&["install"])?, @r#"
    ------- stderr -------
    error: cannot prepare the skills directory
    caused by: cannot access "[ROOT]/home/.claude/skills"
    caused by: Not a directory (os error 20)
    [exit status: 2]
    "#);
    Ok(())
}

/// Checks that each skill is named as it lands, so a failure in the second
/// agent's directory still names the copy already written in the first.
#[test]
fn a_failure_after_a_copy_names_the_copy() -> TestResult {
    let sandbox = Sandbox::new()?;
    // Root writes into a read-only folder, so the failure cannot be made.
    if fs::metadata(sandbox.home())?.uid() == 0 {
        eprintln!("skipped: the test runs as root");
        return Ok(());
    }
    let agents = sandbox.home().join(".agents/skills");
    fs::create_dir_all(&agents)?;
    fs::set_permissions(&agents, Permissions::from_mode(0o555))?;
    let output = sandbox.run(&["install"]);
    fs::set_permissions(&agents, Permissions::from_mode(0o755))?;
    assert_snapshot!(output?, @r#"
    ------- stderr -------
    Installed {{ cookiecutter.project.name }} -> [ROOT]/home/.claude/skills/{{ cookiecutter.project.name }}.
    error: cannot write skill "{{ cookiecutter.project.name }}"
    caused by: cannot access "[ROOT]/home/.agents/skills/{{ cookiecutter.project.name }}"
    caused by: Permission denied (os error 13)
    [exit status: 2]
    "#);
    let skill = sandbox.home().join(".claude/skills/{{ cookiecutter.project.name }}/SKILL.md");
    assert!(skill.is_file(), "{} should exist", skill.display());
    Ok(())
}

/// A tracked link at either level must stop both modes before a write,
/// even when the caller names another git index.
#[test]
fn project_install_refuses_tracked_links_before_writing() -> TestResult {
    for name in [".claude", ".agents", ".claude/skills", ".agents/skills"] {
        let sandbox = Sandbox::new()?;
        let work = sandbox.work();
        sandbox.git(&work, &["init", "-q"])?;
        let link = work.join(name);
        fs::create_dir_all(link.parent().unwrap())?;
        unix::fs::symlink(sandbox.home(), &link)?;
        sandbox.git(&work, &["add", "--", name])?;
        for linking in [false, true] {
            let mut run = sandbox.command(&["install", "--project"]);
            run.env("GIT_INDEX_FILE", sandbox.home().join("other-index"));
            if linking {
                run.arg("--link");
            }
            let output = sandbox.observe(run)?;
            assert_eq!(output.status.code(), Some(2), "{name}: {output}");
            assert!(output.stderr.contains("tracked symlink"), "{output}");
            assert_eq!(fs::read_dir(sandbox.home())?.count(), 0);
            assert!(!work.join(".claude/skills/{{ cookiecutter.project.name }}").exists());
            assert!(!work.join(".agents/skills/{{ cookiecutter.project.name }}").exists());
            if name.starts_with(".agents") {
                assert!(!work.join(".claude").exists());
            }
        }
    }
    Ok(())
}

/// An untracked alias can lead through a link the repository controls.
#[test]
fn project_install_checks_links_reached_through_an_alias() -> TestResult {
    for alias in [".agents", ".agents/skills", "project"] {
        let sandbox = Sandbox::new()?;
        let work = sandbox.work();
        sandbox.git(&work, &["init", "-q"])?;
        unix::fs::symlink(sandbox.home(), work.join("tracked"))?;
        sandbox.git(&work, &["add", "--", "tracked"])?;
        let link = work.join(alias);
        fs::create_dir_all(link.parent().unwrap())?;
        unix::fs::symlink(work.join("tracked"), &link)?;
        for linking in [false, true] {
            let mut run = sandbox.command(&["install", "--project"]);
            if alias == "project" {
                run.current_dir(sandbox.home()).env("PWD", &link);
            }
            if linking {
                run.arg("--link");
            }
            let output = sandbox.observe(run)?;
            assert_eq!(output.status.code(), Some(2), "{alias}: {output}");
            assert!(output.stderr.contains("tracked symlink"), "{output}");
            assert_eq!(fs::read_dir(sandbox.home())?.count(), 0);
            assert!(!work.join(".claude").exists());
        }
    }
    Ok(())
}

/// The shell knows the route into the project. A stale `PWD` naming a
/// different folder must not prevent an install.
#[test]
fn project_install_checks_the_route_named_by_pwd() -> TestResult {
    let sandbox = Sandbox::new()?;
    let work = sandbox.work();
    sandbox.git(&work, &["init", "-q"])?;
    let link = work.join("alias\n\u{1b}\u{202e}");
    unix::fs::symlink(sandbox.home(), &link)?;
    sandbox.git(&work, &["add", "--", "."])?;
    let mut run = sandbox.command(&["install", "--project"]);
    run.current_dir(sandbox.home()).env("PWD", &link);
    let output = sandbox.observe(run)?;
    assert_eq!(output.status.code(), Some(2), "{output}");
    assert!(output.stderr.contains(r"alias\n\u{1b}\u{202e}"), "{output}");
    assert_eq!(fs::read_dir(sandbox.home())?.count(), 0);
    let mut run = sandbox.command(&["install", "--project"]);
    run.env("PWD", &link);
    let output = sandbox.observe(run)?;
    assert!(output.status.success(), "{output}");
    assert!(work.join(".claude/skills/{{ cookiecutter.project.name }}/SKILL.md").is_file());
    Ok(())
}

/// The two agents can share an existing or future folder, even a user's
/// symlink. Two tracked links pointing outside the project cannot vouch
/// for each other.
#[test]
fn project_install_checks_the_other_end_of_a_shared_skills_link() -> TestResult {
    for other in ["absent", "folder", "untracked", "tracked"] {
        let sandbox = Sandbox::new()?;
        let work = sandbox.work();
        sandbox.git(&work, &["init", "-q"])?;
        fs::create_dir(work.join(".claude"))?;
        unix::fs::symlink("../.agents/skills", work.join(".claude/skills"))?;
        sandbox.git(&work, &["add", "--", ".claude/skills"])?;
        let shared = work.join(".agents/skills");
        match other {
            "folder" => fs::create_dir_all(&shared)?,
            "untracked" | "tracked" => {
                fs::create_dir(work.join(".agents"))?;
                unix::fs::symlink(sandbox.home().join("shared"), &shared)?;
                if other == "tracked" {
                    sandbox.git(&work, &["add", "--", ".agents/skills"])?;
                }
            }
            _ => {}
        }
        let output = sandbox.run(&["install", "--project", "--link"])?;
        if other == "tracked" {
            assert_eq!(output.status.code(), Some(2), "{output}");
            assert!(!sandbox.home().join("shared").exists());
        } else {
            assert!(output.status.success(), "{other}: {output}");
            assert_eq!(output.stderr.lines().count(), 1, "{output}");
            let skill = shared.join("{{ cookiecutter.project.name }}");
            assert!(skill.is_symlink() && skill.join("SKILL.md").is_file());
        }
    }
    Ok(())
}

/// A link outside a repository needs no git. Inside one, a missing git or
/// an index belonging to a different work tree must stop the install.
#[test]
fn project_install_requires_a_reliable_index_in_a_repository() -> TestResult {
    for repository in ["none", "missing git", "wrong work tree", "ordinary"] {
        let sandbox = Sandbox::new()?;
        let work = sandbox.work();
        if repository != "none" {
            sandbox.git(&work, &["init", "-q"])?;
        }
        if repository == "wrong work tree" {
            sandbox.git(&work, &["config", "core.worktree", "../../home"])?;
        }
        unix::fs::symlink(sandbox.home(), work.join(".agents"))?;
        let mut run = sandbox.command(&["install", "--project"]);
        if matches!(repository, "none" | "missing git") {
            run.env("PATH", sandbox.home());
        }
        let output = sandbox.observe(run)?;
        if matches!(repository, "none" | "ordinary") {
            assert!(output.status.success(), "{repository}: {output}");
            assert!(sandbox.home().join("skills/{{ cookiecutter.project.name }}/SKILL.md").is_file());
        } else {
            assert_eq!(output.status.code(), Some(2), "{repository}: {output}");
            assert!(!work.join(".claude").exists());
            assert_eq!(fs::read_dir(sandbox.home())?.count(), 0);
        }
    }
    Ok(())
}

/// A loop or a file at the second destination must leave the first untouched.
#[test]
fn an_unresolvable_second_destination_leaves_the_first_untouched() -> TestResult {
    for looped in [false, true] {
        let sandbox = Sandbox::new()?;
        let work = sandbox.work();
        let agents = work.join(".agents");
        if looped {
            unix::fs::symlink(".agents", &agents)?;
        } else {
            fs::create_dir(&agents)?;
            fs::write(agents.join("skills"), "a file")?;
        }
        let output = sandbox.run(&["install", "--project"])?;
        assert_eq!(output.status.code(), Some(2), "{output}");
        assert!(!work.join(".claude").exists());
    }
    Ok(())
}

/// A nested repository cannot hide an outer index, but git's explicit
/// discovery ceiling excludes the folder it names.
#[test]
fn project_install_checks_enclosing_indexes_up_to_the_git_ceiling() -> TestResult {
    let sandbox = Sandbox::new()?;
    let work = sandbox.work();
    let agent = work.join(".agents");
    fs::create_dir(&agent)?;
    unix::fs::symlink(sandbox.home(), agent.join("skills"))?;
    sandbox.git(&work, &["init", "-q"])?;
    sandbox.git(&work, &["add", "--", ".agents/skills"])?;
    sandbox.git(&agent, &["init", "-q"])?;
    let refused = sandbox.run(&["install", "--project"])?;
    assert_eq!(refused.status.code(), Some(2), "{refused}");
    assert_eq!(fs::read_dir(sandbox.home())?.count(), 0);
    let mut run = sandbox.command(&["install", "--project"]);
    run.env("GIT_CEILING_DIRECTORIES", &work);
    let allowed = sandbox.observe(run)?;
    assert!(allowed.status.success(), "{allowed}");
    assert!(sandbox.home().join("{{ cookiecutter.project.name }}/SKILL.md").is_file());
    Ok(())
}
