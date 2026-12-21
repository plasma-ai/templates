//! The `install` command.

use std::ffi::OsStr;
use std::path::Path;

use clap::Args;
use {{ cookiecutter.project.name }}_core::skill;
use {{ cookiecutter.project.name }}_core::skill::InstalledSkill;
use {{ cookiecutter.project.name }}_core::skill::Root;

use crate::command::CommandError;
use crate::command::CommandOutcome;
use crate::config::Config;
use crate::output::Output;

/// Install the {{ cookiecutter.project.name }} skill for Claude Code and Codex
///
/// Copies the bundled skill into the Claude (.claude/skills) and Codex
/// (.agents/skills) skill directories, replacing any earlier copy. Targets your
/// home directory by default, or the current directory with --project.
#[derive(Debug, Args)]
pub(crate) struct InstallArgs {
    /// Install into the current directory instead of the home directory
    ///
    /// Refuses tracked symlinks along the way, except when one agent's
    /// skills directory points to the other's.
    #[arg(long)]
    project: bool,
    /// Link the skill of the development clone instead of copying it
    ///
    /// Edits to the skill then apply without reinstalling. Only a binary built
    /// in a git checkout can link; build it in a development clone, since a git
    /// install builds in a checkout its installer may delete.
    #[arg(long)]
    link: bool,
}

/// Runs the `install` command, and names each skill on stderr as it is
/// placed, so a failure names the copies already written.
pub(crate) fn run(
    output: &mut Output,
    args: &InstallArgs,
    config: &Config,
) -> Result<CommandOutcome, CommandError> {
    let root = if args.project {
        Root::Project {
            path: Path::new("."),
            pwd: config.pwd.as_deref(),
            git_vars: &config.git_vars,
            git_ceilings: &config.git_ceilings,
        }
    } else {
        let home = config.home.as_deref();
        Root::Home(home.ok_or(CommandError::NoHomeDirectory)?)
    };
    let mut placed = |verb: &str, skill: InstalledSkill| -> Result<(), CommandError> {
        let name = display(OsStr::new(&skill.name));
        let path = display(skill.path.as_os_str());
        output.status(&format!("{verb} {name} -> {path}."))?;
        Ok(())
    };
    if args.link {
        skill::link(Path::new(skill::CHECKOUT_DIR), root, |skill| {
            placed("Linked", skill)
        })?;
    } else {
        skill::install(root, |skill| placed("Installed", skill))?;
    }
    Ok(CommandOutcome::Success)
}

/// Keep ordinary paths readable, but quote names that could alter a
/// terminal line or lose bytes when printed.
fn display(name: &OsStr) -> String {
    if let Some(text) = name.to_str()
        && !text.chars().any(|ch| {
            ch.is_control()
                || matches!(
                    ch,
                    '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
                )
        })
    {
        return text.to_owned();
    }
    format!("{name:?}")
}
