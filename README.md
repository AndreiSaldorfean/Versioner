# Versioner

See [GitHub integration](GITHUB.md) for issue-linked branches, PRs and closure.

Versioner gives people and coding agents the same Git rules through a Rust CLI.
Edit [versioner.yaml](versioner.yaml) to change the rules. No model or API key is required.

## Install on Linux x86-64

With GitHub CLI installed, download and verify the release in a fresh directory.

```sh
(
  set -e
  cd "$(mktemp -d)"
  gh release download v0.3.0 -R AndreiSaldorfean/Versioner -p versioner-linux-x86_64.tar.gz -p SHA256SUMS
  sha256sum -c SHA256SUMS
  tar -xzf versioner-linux-x86_64.tar.gz versioner
  install -Dm755 versioner "$HOME/.local/bin/versioner"
)
```

Ensure `~/.local/bin` is on your PATH. Check `versioner --version` and run
`versioner gui --package` inside a configured repository.

Release notes are rendered by [git-cliff](https://git-cliff.org). Install it
with `cargo install git-cliff --locked` or your package manager. With
`release.changelog: true`, Versioner refuses to preview or tag a release while
git-cliff is missing. Set `changelog: false` to release without notes.

## Release notes

Versioner decides the next version and exactly which commits belong to a
release: the commits whose type bumps the version, excluding merges.
git-cliff only formats them, grouped into breaking changes, features and fixes
with `Refs #N` footers linked. The same text is used for the release issue,
the release PRs, `CHANGELOG.md`, the annotated tag and the GitHub Release.

To change the layout, commit a `cliff.toml` with a `[changelog]` section.
Versioner reads it from the released commit and keeps its templates, but
always supplies the `[git]` commit selection and drops `[remote]` and `[bump]`
so notes stay offline and match the version. Avoid dates in the template:
Versioner compares regenerated notes with the release issue on retries.
`.cliffignore` and `GIT_CLIFF_*` variables are not applied; if git-cliff ever
selects different commits, the release stops.

The text of each `BREAKING CHANGE:` footer appears below its commit. A custom
template can read it as the list `commit.extra.breaking`.

## Everyday commands

Run `versioner --help` for the common workflows and `versioner --help-all`
for the complete command reference. Use `--json` in scripts. Existing
automation commands and the commit hook remain available.

For a new GitHub project, run `versioner init --github` once. Review and
commit the policy on the base branches. See [GitHub setup](GITHUB.md)
to enable linked issues in an existing project.

### Work on a change

Run `versioner policy` for a summary of the active rules. The help examples
adapt to this repository. Use `versioner policy --json` for the full policy.

1. With tickets disabled, run `versioner start --title "Add CSV export" --apply`
   or supply `--slug csv-export`. With tickets enabled, use `versioner start --apply`
   for a new issue or `versioner start 42 --apply` for an existing one.
   Omit `--apply` to preview the branch and base.
2. Stage the intended files with `git add`. Use `versioner commit -m MESSAGE`
   or pipe a multiline message when a body is required. Add `--dry-run` to review.
3. Run `versioner finish` to preview the title, destinations and merge method.
   Without tickets this works locally and includes the manual push and PR
   commands. With GitHub CLI authenticated and origin set to the matching
   repository, run `versioner finish --apply` to push and open the PRs.

For a separate checkout, add `--worktree` to start. For example,
`versioner start --title "Add CSV export" --worktree --apply` creates
a sibling directory and prints its path. Use `--worktree ../exports`
for a specific new directory. The current branch, index and working files
stay in place. Change into the printed directory to do the work.
The new checkout starts from the configured base, excluding local edits.

After merging, use `versioner sync` to compare base branches with origin.
With linked issues, `versioner sync 8` checks whether PR #8 can close its
issue. Add `--apply` to perform the shown action.

### Ship a release

Use `versioner release start --apply`, then `versioner release pr --apply`. After merging
on GitHub, run `versioner release tag --apply` to tag and publish. See
[release planning](#release-planning) for details.

## Local validation and automation


With Git and a current stable Rust toolchain installed, run these commands from this checkout.

```sh
cargo install --locked --path .
versioner policy --json
versioner branch feature/preview-tags
printf 'feat(cli): preview tags\n\nShow the next version before tagging.\n' | versioner validate
versioner plan --json <<'JSON'
["feat(cli): preview tags\n\nShow the next version.", "test(tests): cover tags\n\nCheck duplicate names."]
JSON
versioner preview
```

These Versioner commands are read-only. Add `--create` to the branch command to
create and switch from HEAD. In another repository, run `versioner init` once.
It creates a starter policy at the repository root and records the current HEAD
as the exclusive history baseline if one exists. Review the main branch and scopes
before committing the file. See [AGENTS.md](AGENTS.md) for an example agent workflow.

`validate` prints a short result by default. Use `--json` for automation.
`plan` reports all invalid messages together and exits 1. Its JSON
`errors` array includes one-based message numbers and reasons.

## Configure the policy

- Use each placeholder once. Surrounding text is literal. For example, try
  `"[{scope}] {type} - {subject}"`. To omit scope, set `scopes: []` and remove
  `{scope}`. Type and scope names accept ASCII letters, digits, underscores and hyphens.
- The subject limit counts Unicode characters in the subject alone. Separate the
  body with a blank line. Choose `required`, `optional` or `forbidden`.
- Assign each type a bump of `none`, `patch`, `minor` or `major`. Conventional
  headers such as `feat(core)!: remove v1` and a `BREAKING CHANGE: description`
  or `BREAKING-CHANGE: description` footer request a major bump. The footer must start
  a line in the body. Trailers such as `Refs #12` may follow it, with or without a blank line.
  Release notes show the description below the commit, so write what users need to change. The explicit
  breaking type still works. Changelogs omit commits with a bump of `none`.
- Set `commit.lowercase_subject` to reject uppercase initials and
  `commit.no_trailing_period` to reject final periods. Both default to false.
- Branches use a configured type and a lowercase kebab-case description.
  `direct_commits` controls whether the main branch passes the branch check.
- Set `release.initial` for repositories without matching tags. Tag formats take
  one `{version}` placeholder for stable X.Y.Z versions.

## Enforcement

The optional [.githooks/commit-msg](.githooks/commit-msg) hook needs Versioner on
PATH. Enable with `git config --local core.hooksPath .githooks` if you have no
existing hooks to preserve. Otherwise integrate the check into your current hook.
It checks every commit message, including merge messages. Use merge commits in Gitflow mode. Local hooks can be bypassed.

In CI, use a full checkout with tags and run `versioner preview --json` to reject
invalid unreleased non-merge commits. For a proposed squash message use
`versioner validate --file message.txt`. Runtime failures exit 1 and emit an
error object on stdout with `--json`. CLI usage errors exit 2. Configure required
checks and push restrictions on your Git host separately.

## Release planning

Run `versioner gui --releases` or `versioner readiness --json`. In Gitflow
the default view fetches `origin/develop` and tags, even from a feature branch.
This updates Git tracking refs and tags without moving local branches or changing
staged files. If local develop is behind, the preview shows the remote bump.
Review `versioner sync` and run `versioner sync --apply`
before preparing. Divergence requires manual reconciliation. If fetching fails,
the report shows local history and blocks preparation until the refresh succeeds.
Local commits ahead of origin are included with a warning. Without origin,
Versioner uses local develop.
Select Current branch or pass `--current` to review the checked-out branch locally.
The report is a snapshot. Refresh after changes to Git, issues or CI.
The largest bump since the last release wins once. Two fixes and a feature
after 1.2.3 predict 1.3.0. No merge automatically tags or publishes anything.

New projects start with manual timing and no required remote checks.
For milestone-driven preparation, edit the existing release section.

```yaml
release:
  strategy: milestone
  milestone: 7
  required_checks: [verify]
  initial: 0.0.0
  tag_format: "v{version}"
  changelog: true
```

Keep any existing `start_after` value. Commit the reviewed policy to develop.
Use the GitHub milestone number, not an issue number. The open milestone must
contain at least one issue, all complete. Pull requests are excluded, declined
issues do not count as complete, and open issues labeled blocker are called out.
Keep the open release tracking ticket outside the milestone. Close the milestone
after publishing and choose a new milestone for the next cycle.

Both strategies can require named GitHub check runs. For example, `verify` is
the test job in this repo. Use exact job names. Missing, pending, skipped or
failed results block the operation. Push the reviewed commit through your normal
authorized process before expecting GitHub checks. Authenticate gh and check
its repository selection. Manual mode without checks or GitHub integration works offline.
Doctor exits 1 when the GitHub default differs from `branch.main`.
Gitflow readiness blocks a missing release or hotfix merge into develop.
Independent merge commits are fine when both contain the same source tip.

With GitHub enabled, readiness also reports repository merge settings and default branch warnings. Ticket enforcement remains independent.

### Guided GitHub releases in three commands

Each command previews by default, including in a terminal. Previews fetch
refs and tags. Use `--apply` to execute without prompts, or `--interactive`
for individual confirmations. Scripts can combine `--json` with `--apply`
and check the `preview`, `created` and (at publication) `published` fields.

```sh
versioner release start --apply
versioner release pr --apply
# Merge the required PRs on GitHub before continuing.
versioner release tag --apply
```

If a release has merged into production without a tag, `readiness` and
`release start` pause the next release. Run `versioner release tag` to
review the pending merge. After tagging, rerun `versioner readiness`.
The offline check recognizes retained release tips and standard Git and
GitHub release merge titles. Keep the release branch until tagging.

Start reviews the develop tip. Tag reviews the production merge commit,
which has a different SHA. Check the preview before applying each step.
`release tag --apply` authorizes tagging, pushing and publishing. If tagged
assets run build or check commands, review them and explicitly add
`--allow-build` to trust them. For separate approvals use `--interactive`.

1. Run `versioner release start -d "Improved EX3 output"`. The description is
   optional. Review the version, commit ID and changes. On confirmation,
   Versioner fast-forwards local bases where possible, rechecks readiness,
   and checks out the release branch. Without tickets, this creates a local
   branch such as `release/0.2.0` and saves the description in local Git
   configuration for the PR. With tickets, it creates or reuses a release
   issue and links the branch when configured. For a
   required tracking milestone, supply `--milestone NUMBER` outside the release
   milestone.

   For a standalone Rust package add `--bump-cargo` at start to commit
   the new version in the root Cargo.toml and tracked Cargo.lock on the
   release branch. The policy must allow a non-bumping chore commit.
   Update workspaces manually.

   With `changelog: true`, start also commits the git-cliff notes to the top
   of `CHANGELOG.md` on the release branch as a non-bumping chore commit, so
   the changelog is reviewed and tagged with the release. Rerunning skips a
   section that is already present.
2. Run `versioner release pr` from that branch after any stabilization.
   On a Gitflow release branch `finish` and `finish --apply` use this same flow.
   Versioner uses the saved description or a replacement supplied
   with `-d`. It refreshes the git-cliff notes. On confirmation it pushes the release branch and opens
   `Release v0.2.0` against the configured production branch. It also opens
   a PR into develop if the release contains changes missing there.
   **Review and merge the PRs on GitHub with merge commits.** Keep the
   branch until both destinations contain the release.
3. Run `versioner release tag` from any branch. Versioner checks merged
   same-repository release and hotfix PRs on the production branch, oldest first.
   It verifies the source tip reached develop and checks the predicted
   version at the merge itself. A release takes its version from the branch
   name. A hotfix takes the version predicted at its merge and must be a
   patch bump. Merges already shipped in a later tag are skipped, and an
   untagged hotfix blocks `release start` like an untagged release. A hotfix
   with a feature or breaking change is never tagged itself. Run `release start`
   to ship it in the next release from develop. In `--interactive` mode, confirm the displayed tag and commit to
   create a local annotated tag. A separate prompt offers to push that tag.
   The same command then offers to publish the GitHub Release. It reads
   `release` in the tagged `versioner.yaml`. When `changelog` is enabled it
   uses the git-cliff notes stored in the annotated tag.
   With `changelog: false`, the release description is empty.
   Configured `package` and `assets` are built in a temporary checkout of
   the tagged commit, with separate approval for packaging and running
   repository commands. Review the upload list before confirming publication.

   Rerun `versioner release tag --interactive` after an interrupted push or publication.
   New untagged PRs take priority, then the newest matching annotated tag
   missing a GitHub Release. Existing releases and drafts are left alone.
   Use `--json` to preview without building, pushing or publishing.
   If a separate workflow publishes releases, decline the publication prompt.

### Preparing and stabilizing

1. Review the report, including the full head, proposed tag, changes and
   blockers. A blocked report is still a successful query. Agents must
   inspect `ready`. Get explicit approval for that head and tag.
2. Use **Start release** in the desktop app, which also records the changelog, or the following command.
   Omit `--issue` if tickets are disabled.

   ```sh
   versioner prepare --head "$DEVELOP_SHA" --tag "$REVIEWED_TAG" --issue 42
   ```

   This rechecks readiness, requires a clean checkout and matching policy,
   then creates and switches to a local release branch. The existing
   `branch release/... --create` path also checks readiness.
3. Stabilize on the release branch. Optionally review `readiness --current`
   and approve a local candidate. Pass the predicted stable tag to
   `versioner candidate --tag "$REVIEWED_TAG" --head "$RC_SHA" --number 1`.
   For v1.3.0 this produces v1.3.0-rc.1. Candidates do not change the stable base.
4. Merge the same source into main and develop. Keep the local source branch
   through tagging. A unique hotfix branch at the main merge's second parent
   bypasses milestone completion for a patch release. Required checks still apply.
5. On main run `versioner readiness --current --json` and `versioner preview --json`.
   Obtain fresh approval for the final **main** commit and tag. Preview
   `versioner release --tag "$REVIEWED_TAG" --head "$MAIN_SHA"`, which checks the
   tag, commit and readiness without changing anything. Add `--apply` to create
   the local annotated tag; this rechecks the configured requirements.
   Prefer `versioner release tag` for merged release and hotfix PRs. The CLI
   cannot establish who approved a command. Tag pushes need separate approval.

### Standalone release files

Use **Release package** (`versioner gui --package`) or add `assets` under the
existing `release` key in versioner.yaml. Save and commit before tagging.
For a tracked PDF alone, use `assets: {files: [docs/manual.pdf]}`.
A project with a header generator can use the following recipe.

```yaml
release:
  # Keep your version settings here.
  assets:
    files: [dist/libobd2.h]
    build:
      - python3 scripts/amalgamate.py -o dist/libobd2.h --version {version}
    check:
      - gcc -std=c99 -Wall -Wextra -Werror -x c -fsyntax-only dist/libobd2.h
      - gcc -std=c99 -Wall -Wextra -Werror -DLIBOBD2_IMPLEMENTATION -x c -fsyntax-only dist/libobd2.h
```

These example checks test syntax. Add a project script for linking or runtime
tests. Commands use quoted arguments and run directly, without shell expansion.
The project supplies the scripts and the build machine supplies the tools.

1. Preview with `versioner assets --tag v1.2.3 --json`. Review the tagged
   commands and scripts. They run with your account's permissions.
2. After approval, run `versioner assets --tag v1.2.3 --build --head SHA --output artifacts --json`
   with the full preview SHA. Versioner checks out that commit in a temporary
   clone, runs builds then checks, and exports nonempty files by basename into
   a new directory. The clone excludes local changes and untracked inputs.
3. On failure, stop. After success, review the returned paths. With separate
   upload approval, attach them to the intended GitHub draft, for example
   `gh release upload v1.2.3 artifacts/libobd2.h`. Publication is separate.

The optional ZIP control bundles local paths independently. It can include
ignored build products. Review the file list before building.

### Packages and publication

The included GitHub Actions workflow is for Versioner itself. It runs tests
on branches and pull requests. A pushed v-prefixed tag also builds a Linux
x86-64 archive and SHA-256 checksum. Download them as the linux-package
artifact. This job does not publish a GitHub Release.

After explicit publication approval, run **Versioner packages** manually
from main, supplying the stable vX.Y.Z tag and reviewed full commit SHA.
It verifies the tag and main ancestry, retests and rebuilds the exact commit,
then publishes the archive and checksum with the annotated tag notes.
Restrict tag writes and workflow dispatch to authorized maintainers.
Other projects need their own package workflow. Versioner does not rewrite
package manifests or close milestones on its own.

## Gitflow

This repository and new `versioner init` policies use
[Gitflow](https://www.atlassian.com/git/tutorials/comparing-workflows/gitflow-workflow).
The examples use main. For master, set `branch.main` to `master` and omit
`workflow.routes` to derive the matching routes. Init detects master when main
is absent. Branch creation, start and finish tolerate untracked versioner.yaml
and AGENTS.md at the repository root. Commit the policy before preparing.

Use `versioner doctor --json` to check the policy, origin branches, gh login,
issue linking and merge settings. Preview `versioner sync`, then use
`--apply` to fast-forward existing local branches. Diverged branches and
branches checked out in other worktrees are skipped.

Keep local main and develop current. Create develop from main once with
`git branch develop main` if it does not exist. Commit the initial policy before
enabling the hook. Select a work type in the desktop workflow view to see its route.

| Branch | Start | Required merges |
| --- | --- | --- |
| feature/history | develop | develop |
| release/1.2.0 | develop | main and develop |
| hotfix/login | main | main and develop |

The desktop timeline reads left to right. Filled dots show work and hollow
circles show merges. Select Feature, Release or Hotfix to highlight a path.
Version labels illustrate the configured tag format using sample versions.

In YAML, each entry in `workflow.routes` declares a starting branch (`from`)
and all required destinations (`merge_into`). Gitflow validates these against
the table above. Older Gitflow files without routes use the same defaults.
The editor and `versioner policy --json` expand them automatically.

When tickets are enabled, include the issue number, e.g. `feature/42-history`,
`release/43-1.2.0` or `hotfix/44-login`. Use `versioner ticket` for a draft.
Only `--create` posts it. Keep the issue open through the last merge.

Use `versioner branch NAME --create` on a clean tree to enforce the start
point. Release names must match the next stable version from develop.
Branch-aware commit validation rejects feature, breaking, minor and major
changes during stabilization. Manually created branches lack provable origins.
Use `versioner route --source NAME --base develop --method merge` to validate
a proposed PR. Read required_bases to see every required destination.

For a local merge with the hook enabled, switch to the destination and run
`git merge --no-ff --no-commit NAME`, then `git commit --no-edit`. The hook
requires a pending merge and one matching local work branch at the source tip.
Repeat for the second destination and keep the source branch through tagging.
Release tagging checks that main ends in a merge whose second parent is
reachable from develop. Preview considers tags on local main as well as HEAD.

For a squashed GitHub release PR, run `versioner release tag --json` first.
Versioner verifies that the original PR tip and the production commit have
identical Git trees and that develop contains either commit. It calculates
the bump and changelog from the original commits and checks CI on the
production SHA. Run `versioner release tag --interactive` to confirm that SHA. No history
rewrite is needed. A different tree requires manual review.

For the legacy local workflow, if a release was accidentally squashed as `Release v1.2.0 (#12)`, retain the
original release branch. Verify the squash and branch trees match, then review
a real merge of that branch into the release target using the commands above.
Versioner omits the duplicate squash only when both parents and the merge have
identical trees, the retained release branch identifies the version, and
develop contains the source tip. The preview reports `recovered_squash`.
No history rewrite is needed. A separate merge into develop can leave the tag
itself off develop while preserving the correct baseline.

Preview `versioner publish v1.2.0 --json` for a notes-only GitHub release.
Add `--head FULL_SHA` to also check the reviewed commit; it still only previews.
After approval to push the tag and publish, add `--apply` with `--head`.
Projects with their own asset publication workflow should follow that workflow.

Branch protection and required checks on the Git host are separate. A local
hook cannot stop arbitrary pushes, fast-forwards or bypasses. Use a trusted
policy in CI and validate PR source and target names with `versioner route`.

### Other workflows

Existing custom policies remain supported. Disable Gitflow in the editor
or run `versioner init --guided` in a new project for custom integration
branches and merge methods. With Gitflow enabled, `versioner configure`
keeps the fixed routes and prompts for ticket enforcement.

## Desktop app

Run `versioner gui` in a repository with a valid versioner.yaml, or
`cargo run --locked -- gui` here. Run `versioner init` first for a new repository.

**Route** shows the repository as a live branch map. The map marks where you are,
and each stop on it opens one step:

- **Start**, **Commit**, **Pull request** and **Sync** take a change from a new
  branch to develop. Hotfixes follow the same stops and only offer patch changes.
- **Start release**, **Release PRs** and **Tag** do what `release start`,
  `release pr` and `release tag` do. `versioner gui --releases` opens there.
- A diamond on develop marks a breaking change. Select it to see what users will
  read about it and which commits have no upgrade note.

The right side shows what the step will do on this computer and on GitHub, with
the same command for the terminal. Pressing the button checks the plan again and
stops if the plan, commit or staged files changed. Save or discard rule changes
before running anything.

**Rules** edits versioner.yaml. It previews the draft, lists what differs from the
saved file and validates it before saving. Saving reformats YAML and removes
comments. Closing the window discards unsaved edits. Agent guide generates text to
copy into AGENTS.md. Its options affect the generated text only.

**Commands** has a searchable form for every other command and option, including
validation, readiness, candidates and manual tags. `init`, `configure` and
`--interactive` prompts stay in the terminal. **Check setup** runs doctor.

The window follows the light or dark theme of your system. The button at the top
right switches it.
