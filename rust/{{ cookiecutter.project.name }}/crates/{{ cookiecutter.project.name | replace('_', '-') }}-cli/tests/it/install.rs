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
