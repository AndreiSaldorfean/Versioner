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

## Try it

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

## Configure the policy

- Use each placeholder once. Surrounding text is literal. For example, try
  `"[{scope}] {type} - {subject}"`. To omit scope, set `scopes: []` and remove
  `{scope}`. Type and scope names accept ASCII letters, digits, underscores and hyphens.
- The subject limit counts Unicode characters in the subject alone. Separate the
  body with a blank line. Choose `required`, `optional` or `forbidden`.
- Assign each type a bump of `none`, `patch`, `minor` or `major`. Use the explicit
  breaking type for a major change. Footers have no special meaning.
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
the default view examines **local develop**, even from a feature branch.
Select Current branch or pass `--current` to review the checked-out branch.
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
its repository selection. Manual mode with an empty check list needs no
network for readiness. Ticket enforcement remains independent.

### Preparing and stabilizing

1. Review the report, including the full head, proposed tag, changes and
   blockers. A blocked report is still a successful query. Agents must
   inspect `ready`. Get explicit approval for that head and tag.
2. Select **Prepare release** and confirm, or use the following command.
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
   Obtain fresh approval for the final **main** commit and tag. Run
   `versioner release --tag "$REVIEWED_TAG" --head "$MAIN_SHA"`. This creates
   a local annotated tag and rechecks the configured requirements. The CLI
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

Branch protection and required checks on the Git host are separate. A local
hook cannot stop arbitrary pushes, fast-forwards or bypasses. Use a trusted
policy in CI and validate PR source and target names with `versioner route`.

### Other workflows

Existing custom policies remain supported. Disable Gitflow in the editor
or run `versioner init --guided` in a new project for custom integration
branches and merge methods. With Gitflow enabled, `versioner configure`
keeps the fixed routes and prompts for ticket enforcement.

## Desktop editor

Run `cargo run --locked -- gui` here or `versioner gui` in a repository with
a valid versioner.yaml. Run `versioner init` first for a new repository.

Select nodes in Git workflow to edit the work pattern, integration branch
and release branch. Commit rules pairs a sample header with per-type version
bumps. The right pane previews the draft. Save policy validates it and asks
before replacing the file. Saving reformats YAML and removes comments.
Closing the window discards unsaved edits.

GitHub issues uses the current authenticated gh repository. Load open issues
on demand or review a draft before posting. Release preview reads local history
without tagging. Agent guide generates text to copy into AGENTS.md. Its options
affect the generated text only.
