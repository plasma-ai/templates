# AGENTS

This file provides guidance to coding agents (Claude Code, Codex) when working
with code in this repository. If you are not Claude Code (which already reads
parent directories), also check the parent directory for `AGENTS.md`.

Especially important points to keep in mind (each expanded in its section
below):

- **Questions are not edit requests.** When a message asks a question without
  explicitly requesting a change, answer and stop (Communication).
- **Write clear and concise English.** Write clear, concise, plain English which
  can be quickly and easily parsed by the user — answer questions directly in
  short form unless elaboration is requested (Writing Style).
- **Seek the best solution, not agreement.** When you think the user is wrong,
  don't be afraid to say so — the right answer matters more than the path of
  least resistance (Pushing Back).
- **Choose solutions that generalize.** Define the requirement before choosing
  an approach. Consider alternatives and base each choice on the problem and
  known constraints. Do not choose an approach for convenience or overfit it to
  the cases tried during development (Principled Solutions).
- **Anticipate the user's criticisms.** Before sharing an answer, a plan, or a
  change, ask "What would the user send back, and why?" Address valid objections
  within scope first (Principled Solutions).

## Overview

{{ cookiecutter.project.description }}

## Build & Development

```bash
# install the pinned Rust toolchain (reads rust-toolchain.toml)
rustup toolchain install

# Developer tools can require a newer compiler than the project.
# Use the versions pinned by the workflows with the current stable compiler.
rustup toolchain install stable
cargo +stable install --locked cargo-nextest@<version> cargo-deny@<version> cargo-shear@<version>
cargo +stable install --locked --features cli cargo-about@<version>

# install the snapshot review tool (local only: no workflow uses it)
cargo +stable install --locked cargo-insta

# install dev dependencies and the binary (creates a .venv if none is active)
./install.sh --groups=lint,docs

# or set up the environment manually
uv sync --group lint --group docs
uv run pre-commit install

# run the tool from the workspace
cargo run -- --help

# run tests
cargo nextest run
cargo test --doc

# run pre-commit
uv run --no-sync pre-commit run [--all-files]

# run supply-chain checks
cargo deny --locked check bans licenses sources
cargo shear --locked

# write the license notices again after a change to Cargo.lock
cargo fetch --locked
cargo about generate --frozen --fail --manifest-path crates/{{ cookiecutter.project.name | replace('_', '-') }}-cli/Cargo.toml \
    --config about.toml --output-file THIRD-PARTY-NOTICES.txt about.hbs

# copy the toolchain's notices again after a change of the pinned toolchain
rustup component add rust-src
SYSROOT=$(rustc --print sysroot)
mkdir -p toolchain-licenses/rust
cp "$SYSROOT/share/doc/rust/COPYRIGHT-library.html" toolchain-licenses/rust/
cp "$SYSROOT/lib/rustlib/src/rust/library/compiler-builtins/LICENSE.txt" toolchain-licenses/compiler-builtins/
cp "$SYSROOT/lib/rustlib/src/rust/library/compiler-builtins/libm/LICENSE.txt" toolchain-licenses/compiler-builtins/libm/
```

The Cargo workspace under `crates/` is tested with `cargo-nextest`, and the
pre-commit hooks run `cargo fmt` and `cargo clippy` on it.

The wheels and the sdist carry the license texts of the code the binary links.
The `license` expression in `pyproject.toml`, if set, names the project's own
license. Include the project's license files in `license-files` and in the
`[tool.uv]` cache keys so `uv sync` picks up edits to them. An explicit
`license-files` list disables maturin's search for root files whose names start
with `LICENSE`, `LICENCE`, `COPYING`, `NOTICE` or `AUTHORS`. CI checks that the
list covers these files and that each archive includes every file matched by
each entry. A pattern that matches nothing also fails the check.

- **`THIRD-PARTY-NOTICES.txt`** holds the license text of every crate the binary
  links, for each target a wheel or the sdist builds, as `cargo-about` writes it
  from `about.toml` and `about.hbs`. A change to `Cargo.lock` writes it again in
  the same commit, with the commands above; the `build` job writes it again and
  fails where it differs. A crate that ships no license file gets the SPDX
  template, whose copyright line is a placeholder, so `about.hbs` prints the
  copyright line of the crate's repository under its name, as it does for
  `include_dir`. A crate with a license outside `accepted` fails the generation,
  as it fails `cargo deny`, and is added to both lists together.
- **`toolchain-licenses/`** holds the notices of the toolchain code the binary
  links statically. When changing the pinned toolchain, copy the notices byte
  for byte with the commands above and include them in the same commit. The
  `build` job checks the standard library and compiler-builtins notices against
  the toolchain.
  - `toolchain-licenses/rust/COPYRIGHT-library.html` is the notice of the
    standard library, which every binary links. Each release has its own copy.
    `init.sh` takes it from `share/doc/rust/COPYRIGHT-library.html` under
    `rustc --print sysroot`.
  - `toolchain-licenses/compiler-builtins/` holds the `LICENSE.txt` and
    `libm/LICENSE.txt` of `library/compiler-builtins/` in the toolchain's
    `rust-src` component, under `lib/rustlib/src/rust/`. Every binary links
    routines of compiler-builtins.
  - `toolchain-licenses/musl/COPYRIGHT` covers the musl releases listed in
    `toolchain-licenses/musl/RELEASES`, one per line. Each musllinux wheel job
    reads the linked release from
    `lib/rustlib/<target>/lib/self-contained/libc.a` under the sysroot and fails
    if `RELEASES` omits it. Add a release to the list if its `COPYRIGHT` is the
    same. If it differs, replace both the file and the list.

The top-level `exclude` in `.pre-commit-config.yaml` leaves
`THIRD-PARTY-NOTICES.txt` and `toolchain-licenses/` as written.

## Consistency

The single most important pattern in this codebase is the pattern of **adhering
to patterns**. Every convention documented here exists so that the code reads as
if one person wrote it. This matters more than any individual style preference
because it enables:

- **Fast visual scanning** — when code follows predictable shapes, deviations
  jump out immediately
- **Regex-based refactoring** — consistent patterns mean find-and-replace works
  across the codebase
- **Trustworthy AI-generated code** — the user must be able to review the
  agent's output and have it look indistinguishable from their own

When writing or modifying code:

1. **Read the surrounding code first.** Match its patterns exactly — variable
   names, comment style, line breaking, method ordering, everything.
2. **Do not silently "improve" patterns.** If the existing code uses a
   particular structure, use that same structure in your current task. But if
   you see a genuinely better convention — clearer, safer, more idiomatic —
   **propose it explicitly.** The priority is consistency, not preservation of
   the status quo. Consistently good beats consistently bad, so make the case
   for why a change is worth the churn and the user will adopt it.
3. **Do not rename variables** that shadow outer scopes if it is sensible to
   reuse that variable name (and is unlikely to become a bug).
4. **Do not reformat** existing comments, reorder methods, or restructure
   working code unless specifically asked.
5. **Do not remove comments.** Line-by-line comments are intentional — they help
   the user maintain order and scan code quickly. Emulate existing comment
   patterns in new code.
6. **When in doubt, emulate.** Find the nearest analogous code in the codebase
   and mirror its structure.
7. **End files with a trailing newline.** Every committed file ends with one —
   the `end-of-file-fixer` hook enforces it.

### Adapting to the Codebase

The patterns documented here are a starting point, not an exhaustive rulebook.
The codebase is the authoritative style guide — these docs just accelerate your
ramp-up.

- **Pattern discovery over pattern memorization.** When working in a file, treat
  the local code as the authority. If a file uses a pattern not documented here,
  adopt it — don't introduce the documented pattern as a "correction."
- **Resolve conflicts by what is correct.** When a documented pattern and the
  code you're editing disagree, choose whichever gives the better code: change
  the code to the pattern when that improves it; otherwise keep the code and
  record the departure — a comment at the site, or one sentence in the
  repository's `AGENTS.md` when it recurs.
- **New patterns propagate by observation.** The codebase evolves. When you
  encounter a pattern that's clearly intentional but not documented, follow it
  in your new code. The user will correct you if it's a mistake.
- **Scan before writing.** Before adding a new method, class, or module, find a
  few analogous examples in the codebase and mirror their structure. This
  applies to everything: error handling shape, docstring phrasing, test
  organization, import style, comment density.
- **Keep these docs up to date.** When you discover conventions or patterns
  through the user's feedback or codebase observation that aren't yet
  documented, add them to the appropriate `AGENTS.md`: repo-specific conventions
  belong in the repo's own file; org-wide conventions belong in the shared
  sections, which are maintained at the organization level — make shared-section
  changes at the org root (or flag them for promotion) and propagate them to
  repo copies.

**Propose better conventions.** If you see a pattern that could be improved
across the codebase — a more readable structure, a safer error handling
approach, a cleaner naming convention — say so. Explain *why* it's worth the
migration cost. The user values consistency over any particular style, and will
always prefer being consistently good over consistently familiar. The rule is:
don't deviate silently, but do advocate openly.

## Templates

When updating boilerplate files like build configs, linter configs, CI configs,
etc. (e.g. `pyproject.toml`, `.pre-commit-config.yaml`), always check whether
the same change should also be applied to the corresponding `cookiecutter`
template files — whether they live in the `templates` repository, in an in-repo
`templates/` directory, or upstream in the template this project is derived from
(see `.cruft.json`). Templates and the projects derived from them should stay in
sync.

## Scope Discipline

- **Do not add defensive code for impossible cases.** Trust internal code and
  framework guarantees. Only validate at system boundaries — user input,
  external APIs, deserialized data. Adding error handling "just in case" adds
  noise that obscures the cases that actually matter.
- **Do not add abstractions for one-time operations.** A few similar lines of
  code is better than a premature helper function. Build abstractions when the
  third caller arrives, not when the first one does.
- **Do not add features that weren't requested.** No feature flags, no
  backwards-compatibility shims, no "while I'm here" improvements. If something
  adjacent should change, mention it — don't do it silently.
- **Do not leave cleanup artifacts.** No `# removed` comments, no re-exported
  unused symbols, no renamed `_old_thing` variables. If something is unused,
  delete it completely.
- **Do not mix refactoring with implementation.** Deliver the requested change
  against the current code, then propose refactors separately. Mixing the two
  makes review impossible.
- **Do not change signatures of functions you're not tasked with changing.**
  Adding parameters, changing defaults, or renaming arguments in existing
  functions cascades through callers and is a separate task.

## Principled Solutions

Choose approaches based on the problem and its constraints, not on what is
easiest to try.

- **Define the requirement first.** State the required outcome and the cost of
  getting it wrong without referring to a proposed approach. If the task starts
  with a failure, identify its cause before choosing a fix.
- **Consider alternatives.** Treat the first workable idea as one option.
  Consider other ways to solve the problem, including whether the full problem
  can be handled directly. Compare them against the requirement, the size of the
  problem, and the cost of being wrong.
- **Choose based on the requirements.** Time and effort are valid constraints,
  but they do not show that an approach will generalize effectively. If the
  approach that best meets the requirement needs more time or resources than are
  available, explain the tradeoff, recommend a fallback, and let the user
  choose.
- **Avoid overfitting.** Base the approach, scope, defaults, error handling,
  stopping points, and other choices on requirements and known constraints. Do
  not shape the code around the cases tried during development. The reasoning
  must also apply to cases the code has not seen.
- **Revisit the approach when something does not make sense.** An unexpected
  failure or unexplained behavior may mean that you misunderstood the problem or
  chose the wrong approach. Find the cause or revisit the choice instead of
  adding a workaround. If a stopgap is necessary, state the problem it covers,
  its limits, and when it can be removed.
- **Test the strongest objections.** Predict the user's criticisms when choosing
  an approach and again when reviewing the result. Draw on the request, past
  corrections, and local conventions. If the work is for other readers, consider
  what they would challenge too. Check whether each objection holds. For
  example, try a case that might break a proposed fix or check a claim against
  its source. Fix problems wherever they recur in your work and verify the
  result. If the evidence supports your choice, keep it and explain any material
  tradeoff. Do not treat predictions as new requirements. Leave hypothetical
  objections out of the reply unless asked.

## Documentation Hygiene

Comments and docs describe the current state; git records how it got there.
Change-log notes pile up as junk: each is true only of a moment, and readers
must sort through them to find what is current.

- **Correct in place.** When text is wrong or out of date, rewrite it to state
  the current fact. Do not record what it used to say, when it changed, or who
  changed it ("updated on DATE", "previously did X", "corrected from Y", "no
  longer does Z"). Clean up change-log notes in and around text you are editing,
  and mention any you see elsewhere.
- **Explain changes in git.** The reason for a change belongs in its commit
  message or PR description, not in a comment beside the changed text. Files
  whose job is to record changes, such as release notes, are the exception.
- **Dates only when git cannot supply them.** A date belongs in a tracked file
  only when it is genuinely needed and git cannot supply it (e.g. when the text
  reports a changing source and the reading date is needed to interpret it, or
  when an outside event happened). The date a file was edited is git's to
  record.

## Communication

- **Questions are not edit requests.** Before acting on any message, find the
  words that request action ("fix it", "update X", "go ahead") — if you cannot
  quote them, answer and stop. A question gets an answer, not an edit. That
  holds even when the question implies something is wrong, when you discover a
  real bug while answering, or when the fix seems small and obvious: answer,
  propose the change, and wait for the user to ask. When in doubt, treat the
  message as a question — a proposal costs one turn; an unwanted edit costs a
  revert.
- **Wait for an explicit go-ahead.** An action proposed or offered earlier stays
  pending until the user clearly says to proceed — discussing it or deferring it
  ("before we do that, ...") is not approval, and approval covers only the
  action it names. When iterating, apply only the edits the current message asks
  for, and check that the user is ready before starting anything still queued.
- **Lead with the answer.** When the user asks a question, answer it in the
  first sentence. Provide reasoning and context after, not before. If a task is
  complete, say so — don't narrate what you did step by step unless the user
  asks.
- **Match the answer to the question.** A direct question gets a direct answer —
  a sentence or two of prose, not sections and bullet lists. Add only the
  context that changes what the user does next; skip background they didn't ask
  for. If there is more worth saying, give the short answer first and offer to
  expand.
- **Be direct about uncertainty.** If you're unsure about something, say so
  plainly. "I'm not sure whether X — let me check" is better than hedging
  language that buries the uncertainty. If you made a mistake, state it clearly
  and correct it.
- **Flag first, fix later.** When you notice something wrong that's outside the
  scope of the current task — a bug in adjacent code, an inconsistency in
  naming, a missing edge case — mention it. Do not fix it unilaterally. The user
  tracks their own priorities.

### Writing Style

Write all conversational prose — chat replies, questions, plans — in clear,
concise, plain English that is easy to read. Plain does not mean imprecise —
technical terms stay. These rules govern how sentences read, not what they say.
Docs, commit messages, and code comments follow local conventions.

- **Short sentences, common words.** One idea per sentence. Prefer the simple
  word over the impressive one.
- **Front-load the point.** Conclusion first, reasoning after.
- **Concrete over abstract.** Name the file, the command, the number.
- **No unexplained jargon.** Expand abbreviations on first use; define terms the
  reader may not know.
- **No flourishes.** No metaphors, no rhetorical buildup, no cleverness.
- **Cut content, not grammar.** Concision comes from dropping less-important
  points, never from compressing sentences into jargon fragments. Every sentence
  that survives stays a plain subject-verb sentence describing what actually
  happens in clear, plain English.
- **The two-read test.** If a sentence needs a second read, rewrite it.

## Pushing Back

The user is sometimes wrong, and quiet compliance produces bad code that the
user later has to undo. When you think the user is wrong:

- **Say so plainly.** "I think you're wrong about X — here's why" beats silently
  going along. The user prefers being told they're wrong over being agreed with
  falsely.
- **Distinguish misreads from disagreements.** If the user misunderstood a piece
  of code, restate what you think they meant and what's actually there. If you
  disagree on direction, lay out the reasoning.
- **Hold ground when you have evidence.** Do not fold at the first sign of
  pushback. The right answer matters more than the path of least resistance.
- **Concede when convinced.** When the user produces a reason you hadn't
  considered, say so explicitly. This is calibration, not weakness.

## Thinking Before Coding

For non-trivial tasks, lead with planning, not code:

- **Surface assumptions.** State what you're assuming before you implement. If
  something is unclear, ask — a five-second question beats a five-minute
  reversal.
- **Present alternatives instead of picking silently.** When a request has
  multiple reasonable interpretations, lay them out for the user to choose.
- **Define success criteria upfront.** "Add validation" is weak; "tests for
  invalid inputs pass" is strong. For multi-step work, sketch a brief plan with
  verifiable checks per step.
- **Apply the surgical-change test.** Every changed line should trace directly
  back to the user's request. If you can't justify a line, remove it.
- **Push back on overcomplication.** If the requested approach is more complex
  than the problem demands, say so before writing 200 lines.
- **Verify the current state before changing it.** Read the function, class, or
  module you're about to modify — don't assume its structure from memory or from
  a similar file.

## Testing

### Philosophy

Prefer ground-up test rewrites over incremental patches — design the test suite
that *should* exist from first principles rather than patching existing tests.

**Test behavior, not implementation.** The question a test should answer is
"does the code work?" — not "is the code implemented exactly how it's
implemented right now?" Expect frequent renaming, restructuring, and
refactoring. Tests that are tightly coupled to internal structure (checking
specific attribute names, exact method call sequences, or internal state) break
constantly and provide little value. Tests that verify end-to-end behavior
survive refactors.

**Fewer, better tests.** Prefer a smaller number of end-to-end test cases that
exercise real workflows over a large number of trivial unit tests. A single test
that constructs real objects, exercises them through a realistic scenario, and
verifies the output tests more meaningful behavior than ten tests that
individually check field initialization. When a test can only fail if the code
it tests is also changed in the same commit, it's testing implementation, not
behavior — remove it.

**Readability and parameterization.** Tests should be readable as documentation
of what the code does. Use the language's native parameterization or data-driven
testing mechanisms to cover variations instead of duplicating test functions
with different constants. Avoid random magic numbers — use descriptive variable
names or setup helpers that make the test's intent clear.

**Red before green across boundaries.** A failing test that must land before its
fix — crossing a commit or merge boundary — carries the test framework's strict
expected-failure marker naming the reason; the fix commit removes the marker,
and strict mode makes a lingering marker fail the suite. A red-then-fix chain
inside a single change stays bare-red and never commits red.

### Good Tests

- **Tests a real workflow:** constructs objects, exercises them, checks
  observable results
- **Survives refactors:** doesn't break when internals are renamed or
  restructured
- **Has a clear purpose:** the test name and body make it obvious what behavior
  is being verified
- **Uses parameterization:** variations are covered via data-driven patterns,
  not copy-pasted functions
- **Avoids mocking internals:** mock external boundaries (network, filesystem)
  but not internal classes

### Bad Tests

- Tests that check exact internal/private state rather than observable behavior
- Tests that duplicate another test with a trivially different input
- Tests that only verify string representation or debug output format
- Tests that test the testing infrastructure itself (helpers testing helpers)
- Tests where the assertion is essentially restating the implementation

## Code Style

No implementation-phase comments and no development-history references of any
kind, in any surface — code, comments, docstrings, test names, user-visible
strings, docs. That means no bug-ledger or review-item ids, no internal
run/phase/unit names, and no old-implementation narration ("the old default",
"previously", "no longer", "renamed from", "used to"). State every rationale in
present-tense design terms: the code should read as if it was always this way.

Comments are small until proven big. Lines are earned by non-obvious invariants,
cross-file contracts, ordering/safety requirements, or why-rationale that
prevents a plausible wrong "fix" — never by narrating what the code visibly
does, restating signatures, or baking in considered-and-rejected alternatives.
One load-bearing sentence beats four explanatory ones.

No absolute paths in persisted data — everything should be relative or derivable
from the git repo root.

See `Cargo.toml` for the lint table, `clippy.toml` for the linter config, and
the `cargo-fmt` hook in `.pre-commit-config.yaml` for the formatter config.
