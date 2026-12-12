# GitHub integration

Versioner 0.2.0 uses the authenticated GitHub CLI. Install the new binary before
updating the included commit-msg hook. Use `gh auth status` and check that
`gh repo view` and your Git origin identify the same repository.

## Enable it

In the repository, run `versioner init` only if no versioner.yaml exists.
Run `versioner gui --github`, select **Connect GitHub issue workflow**, choose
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

For a repository with master and develop, use `main: master` and
`gitflow: false`, and remove the fixed Gitflow routes section. Use
`--kind feat` for custom workflows whose branch types follow commit types.
Leave the repository default branch unchanged. Local branch checks still
use the commit-msg hook. Protect your shared branches separately on GitHub.

## Work through a ticket

1. Draft a title, goal and acceptance criteria with `versioner ticket`. Use
   `--milestone 4` to assign a GitHub milestone by number and `--create` to post.
   An existing issue needs Goal and Acceptance criteria Markdown headings.
2. Run `versioner start 6 --json` to preview the ticket and branch.
   Add `--apply` after approval. The default Gitflow type is feature.
   Use `--kind hotfix` for a production fix or `--slug csv-export` to override
   the title-derived slug. An explicit alternative is
   `versioner branch feature/6-csv-export --create --remote`.
   Remote creation uses GitHub's createLinkedBranch API with the exact base
   commit, fetches it and checks out a tracking branch. It requires a clean
   checkout, origin, and matching local and remote bases. With link_branches
   disabled, start only creates the local branch.
3. Stage the intended files and review `git diff --cached`. Use
   `versioner commit --dry-run -m "feat(core): export CSV"`. Omit --dry-run
   to commit the staged changes. You can also pipe a multiline message on stdin.
   The new hook supports ordinary git commit. References are added once.
4. Check `versioner finish --json`. Push the reviewed branch when authorized.
   Then `versioner finish --create` opens a PR against the validated destination.
   This command never pushes. For two-target routes use --base main and
   --base develop in separate calls. Release preparation stays local.
   Follow it with `versioner links ISSUE --repair` before the first push.
5. After merging, preview `versioner sync 8` with the PR number and add
   --apply to close the issue. The branch issue must match an explicit
   Refs or Closes line or an existing native link. Unmerged and fork PRs
   cannot close issues via this command.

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
