# Rust Template

Template for Plasma command-line tools written in Rust and shipped on PyPI as a
binary wheel.

## Prerequisites

- Python 3.11+
- [rustup](https://rustup.rs)
- [Cruft](https://cruft.github.io/cruft/)
- Git
- [cargo-about](https://github.com/EmbarkStudios/cargo-about), at the version
  the template's build workflow pins. Install it separately with
  `cargo install --locked --features cli cargo-about@<version>`.

Rendering the template runs `cargo fmt`, so `cruft create`, `cruft update` and
`cruft diff` all need cargo and the toolchain the context pins. `init.sh` writes
the project's `Cargo.lock` and, with cargo-about, its `THIRD-PARTY-NOTICES.txt`,
installs the pinned toolchain's `rust-src` component and copies the standard
library and compiler-builtins notices. If generation fails, fix the error and
rerun `init.sh` with the same project name.

## What You Get

```text
<tool>/
├── .claude-plugin/        Claude Code plugin manifest
├── .codex-plugin/         Codex plugin manifest
├── .config/
│   └── nextest.toml       Test runner profile for CI
├── .github/workflows/     CI pipelines (build, docs, lint, tests)
├── crates/
│   ├── <tool>-cli/        Command-line interface, built as the binary
│   └── <tool>-core/       Domain library, with the skill installer
├── docs/                  Sphinx documentation
├── examples/              Example projects
├── toolchain-licenses/    Notices of the toolchain code the binary links
├── <tool>/
│   └── skills/            Skill definitions, embedded in the binary
│       └── <tool>/
│           ├── SKILL.md
│           └── agents/    Per-agent config
├── .gitattributes
├── .gitignore
├── .pre-commit-config.yaml
├── .python-version
├── .readthedocs.yaml
├── about.hbs              Template of THIRD-PARTY-NOTICES.txt
├── about.toml             cargo-about configuration
├── AGENTS.md
├── Cargo.lock
├── Cargo.toml
├── CLAUDE.md -> AGENTS.md
├── clippy.toml
├── codecov.yaml
├── deny.toml
├── install.sh
├── pyproject.toml
├── README.md
├── rust-toolchain.toml
├── rustfmt.toml
└── THIRD-PARTY-NOTICES.txt  License texts of the crates the binary links
```

## Codecov

1. Go to `codecov.io/gh/<org>` and add the repository.
2. Copy the *graphing token* — you will need it for the `project.codecov.token`
   field in the context file below.
3. Copy the *secret token* into GitHub Actions secrets as `CODECOV_TOKEN`.

## Initialization

**Important:** Cruft clones the templates repo from GitHub. Commit and push any
template changes before scaffolding.

1. Create a JSON context file with your project details:

   ```json
   {
       "branch": "main",
       "python": ">=3.11",
       "default_python": "3.14",
       "rust_toolchain": "1.100.0",
       "project": {
           "name": "tool_name",
           "package": "package-name",
           "title": "Tool Name",
           "description": "Description of tool.",
           "version": "0.0.0",
           "authors": [{"name": "...", "email": "..."}],
           "maintainers": [{"name": "...", "email": "..."}],
           "codecov": {"token": "..."}
       },
       "github": {
           "org": "...",
           "user": "...",
           "repo": "repo-name"
       },
       "urls": {
           "domain": "...",
           "docs": "..."
       }
   }
   ```

   Fields:

   - `branch` — default git branch (defaults to `main`)
   - `python` — Python version constraint for `requires-python` (required); the
     wheel runs no Python, so give a floor with no cap
   - `default_python` — Python version for `.python-version`, CI, and Read the
     Docs (required)
   - `rust_toolchain` — exact stable Rust release for `rust-toolchain.toml` and
     `rust-version`, e.g. `1.100.0`, 1.97.0 or later (required)
   - `project.name` — tool name (binary, skill folder and crate prefix), in
     lowercase letters, digits and underscores, starting with a letter
   - `project.package` — PyPI package name (for install commands and badges)
   - `project.title` — human-readable project title
   - `project.description` — one-line description
   - `project.version` — initial version string, in Cargo's spelling (`0.0.0`,
     `1.2.0-rc.1`)
   - `project.authors` / `project.maintainers` — list of `{name, email}` objects
   - `project.codecov.token` — Codecov graphing token for badge rendering
   - `github.org` — GitHub organization (used for repository URLs)
   - `github.user` — GitHub username (fallback when `org` is empty)
   - `github.repo` — repository name
   - `urls.domain` — base domain (optional, used in plugin manifests)
   - `urls.docs` — documentation host and path without scheme, e.g.
     `docs.example.com/name` (optional, enables Documentation link)

2. Run `init.sh` from the parent of where the project will be created:

   ```bash
   bash templates/init.sh <name> --template=rust --context=<path> --org=<org>
   ```

   - `name` is the repository name — the scaffold directory is renamed to it
     when it differs from `project.name` (e.g. a tool name with underscores).
   - `context` is the path to the JSON context file.
   - `org` is the GitHub organization name.

## Cruft

Lint warns when the upstream Rust template changes. Apply updates in a separate
change and review the generated diff. The pin must name a full commit ID and a
template folder with a `cookiecutter.json` at both the pinned commit and the
current tip. An invalid pin or an unresolved `.rej` file fails the check.

```bash
uv sync --inexact --group lint
uv run --no-sync cruft check
uv run --no-sync cruft update
```

The build and pre-commit checks use Cargo's warnings setting, which requires
Rust 1.97.0. If the project pins an older release, pass
`--variables-to-update '{"rust_toolchain":"1.100.0"}'` to `cruft update`,
substituting the exact release you want. The template checks the pin before
rendering.

If your project already ships toolchain notices in a different folder, keep the
build checks, license list and cache keys aligned with that folder when
resolving the update.

When upgrading a project that has no license notices yet, `cruft update` adds
the configuration but skips the setup that `init.sh` runs for new projects.
Before building a distribution, follow these steps in the updated checkout.

1. Install the version of cargo-about pinned in `.github/workflows/build.yaml`
   as shown in [Prerequisites](#prerequisites).
2. Use the commands in `AGENTS.md` to generate `THIRD-PARTY-NOTICES.txt` from
   `Cargo.lock` and copy the toolchain notices into `toolchain-licenses/`.
   Commit both the generated file and
   `toolchain-licenses/rust/COPYRIGHT-library.html`.
3. Include the project's own license files in `pyproject.toml` under
   `[project].license-files` and `[tool.uv].cache-keys`. The explicit list
   disables maturin's automatic search for files such as `LICENSE`. Check for
   merge conflicts if the project already had a list.
