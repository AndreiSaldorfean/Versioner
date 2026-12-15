# GitHub integration

Versioner uses the authenticated GitHub CLI. Install the new binary before
updating the included commit-msg hook. Use `gh auth status` and check that
`gh repo view` and your Git origin identify the same repository.

## Pull requests without tickets

With `workflow.tickets: false`, use `versioner start --title "Add CSV export" --apply`.
No GitHub section is required. Use `versioner finish` for a local preview,
then `versioner finish --apply` to push and open a regular GitHub PR.
The release commands also work without issues. GitHub writes still require
an authenticated GitHub CLI and a matching origin.

## Enable issue integration

If the repository has no versioner.yaml, use `versioner init --github`.
For an existing policy, run `versioner gui --github`, select **Connect branches and pull requests to issues**, choose
the closing policy, and save. Commit the reviewed policy to your base branches
before starting work. The integration is opt-in. The following settings go
in the existing policy alongside the commit and release sections.

```yaml
github:
  link_branches: true
  reference_issue: true
  require_milestone: false
  close_on: develop_merge
branch:
  main: main
  direct_commits: false
  format: "{type}/{issue}-{description}"
workflow:
  gitflow: true
  integration: develop
  tickets: true
  merge: merge
```

For a repository with master and develop, set `branch.main` to `master`
and keep Gitflow enabled. Remove `workflow.routes` to derive the routes,
or use master for the release target and hotfix origin and target. Use
`--kind feat` for custom workflows whose branch types follow commit types.
Leave the repository default branch unchanged. Local branch checks still
use the commit-msg hook. Protect your shared branches separately on GitHub.

## Work through a ticket

1. Run `versioner start --apply` to enter a title, goal and acceptance
   criteria and create an issue with its branch. For example, to supply
   the same fields in a script, use

   ```sh
   versioner start --apply --title "Add CSV export" \
     --goal "Support offline reporting" --acceptance "Export all visible rows"
   ```

   Add `--milestone 4` if required. To start from an existing issue, use
   `versioner start 6 --apply`. The issue needs Goal and Acceptance criteria
   Markdown headings. Omit `--apply` to preview. A new draft shows
   `{issue}` in place of the number GitHub will assign.
   Use `--kind hotfix` for a production fix or `--slug csv-export` to
   override the default four-word limit. Add `--worktree` to keep the current
   checkout intact, for example `versioner start 6 --worktree --apply`.
   For linked branches the CLI
   refreshes the selected base, stops if it has diverged, creates the
   GitHub link and switches to the tracking branch. If you only need
   the ticket, `versioner ticket` is still available.
2. Stage the intended files and review `git diff --cached`. Use
   `versioner commit -m "feat(core): export CSV"` or pipe a multiline
   message. Use `--dry-run` for a preview. The commit hook also supports
   ordinary git commit. Issue references are added once.
3. Preview with `versioner finish`. Run `versioner finish --apply` to
   push the reviewed branch and open the required PRs. Versioner reuses
   matching open PRs and skips destinations containing the branch tip.
   Supply `--base NAME` to select one destination. The title comes from the
   highest-bump valid branch commit or the issue title. The older
   `finish --create` still requires an already pushed branch.
   On release branches `finish` delegates to `versioner release pr`. Add `--apply` to push and open the required PRs.
4. Review and merge the PRs on GitHub. After merging, `versioner sync 8`
   checks whether PR #8 can close its issue. Add `--apply` to close it
   when eligible. Without a PR number, `versioner sync --apply` only
   fast-forwards local base branches.

## Existing work and native links

`versioner links 6` reports the GitHub issue URL, linked branches and
closing PRs. Results cover up to 100 of each, with a truncation flag.
On an unpublished local issue branch, use `versioner links 6 --repair`
to create its linked remote at the base and establish tracking. Local commits
remain in place until you push. If remote creation succeeds but checkout fails,
inspect links and retry. Never delete work to get a link.

For an already published unlinked branch or PR, open the GitHub issue, select
**Development**, choose the branch or PR, and apply. GitHub only processes
closing keywords for PRs targeting the default branch. Versioner uses Closes
only for a single eligible default-branch target. Otherwise Refs creates a
mention. A native link on a default-branch PR can cause GitHub itself to
close the issue regardless of Versioner's policy. Avoid such links if you
want deferred closure.

## Closing policy

- `develop_merge` uses the integration merge or the single configured base.
  For hotfixes and releases the same tip must reach both required branches.
- `main_merge` verifies that the commit is included on the production branch.
- `release` requires `sync PR --release v1.2.3` and verifies that the published
  stable tag includes the change. Add --apply after review.
- `manual` disables sync closure.

A milestone-gated release cannot wait on main or publication to close its issues.
After publishing, `versioner close-milestone --tag v1.2.3` checks the same
milestone is configured in the tagged commit, checks the remote tag and requires
all issues complete. Add --apply to close the milestone.

For automatic integration closure copy examples/versioner-sync.yml into
.github/workflows/ in the target repository. Configure GitHub Actions repository
variables VERSIONER_PACKAGE_URL and VERSIONER_PACKAGE_SHA256 with a trusted
HTTPS Linux archive URL and its digest. Review and approve the workflow before
enabling it. It runs for merged same-repository PRs using the base policy.
For a two-destination route the first merge may report a pending back-merge.
The second merge can close the issue. Delayed policies require a later sync.
