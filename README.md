# Versioner

Versioner gives people and coding agents the same Git rules through a Rust CLI.
Edit [versioner.yaml](versioner.yaml) to change the rules. No model or API key is required.

## Try it

With Git and a current stable Rust toolchain installed, run these commands from this checkout.

```sh
cargo install --locked --path .
versioner policy --json
versioner branch feat/preview-tags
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
It checks every commit message, including merge messages. Use squash merges
with compliant titles and bodies. Local hooks can be bypassed.

In CI, use a full checkout with tags and run `versioner preview --json` to reject
invalid unreleased non-merge commits. For a proposed squash message use
`versioner validate --file message.txt`. Runtime failures exit 1 and emit an
error object on stdout with `--json`. CLI usage errors exit 2. Configure required
checks and push restrictions on your Git host separately.

## Release locally

Run `versioner preview --json` after tests on the main branch. Versioner uses
the highest matching reachable version and excludes history reachable from
that tag or the configured baseline. The largest bump wins. A null tag means
no release. Review the changes and use the exact tag and full HEAD from the preview.

```sh
versioner release --tag "$REVIEWED_TAG" --head "$REVIEWED_HEAD"
```

Release recalculates the preview, requires a clean main branch and creates
a local annotated tag. With changelog enabled, commit titles appear in the
tag notes. Versioner leaves package files and remotes untouched. Tests and
human approval are workflow steps. The CLI cannot verify that they occurred.
Planning validates supplied messages only. The agent handles grouping and staging.

## Guided workflows

Run `versioner init --guided` in a new project or `versioner configure` to
choose workflow settings again. The latter previews the complete YAML before
saving. Saving reformats YAML and removes comments. Other policy settings
remain editable in the file.

This checkout uses work branches into main via squash, with tickets disabled.
For a development branch and required GitHub tickets, use these settings
alongside your existing commit and release sections.

```yaml
branch:
  main: main
  direct_commits: false
  format: "{type}/{issue}-{description}"
workflow:
  integration: dev
  tickets: true
  merge: squash
```

With a workflow, main, master, dev, develop and the configured release and
integration branches are protected by the branch check. Enable the commit-msg
hook described above to apply it to local commits. Configure GitHub rulesets
separately to require PRs and checks on protected branches.

1. With tickets enabled, authenticate using `gh auth login`. Use the GitHub
   task form or run `versioner ticket` for a local draft. For an agent, supply
   `--title "Show release history" --goal "Compare past versions" --acceptance "Latest tag appears first"`.
   Add `--create` to submit to the current gh repository. Check that gh targets the
   intended repository. The CLI formats your text and checks basic completeness.
2. With a clean tree and up-to-date local dev, run
   `versioner branch feat/42-history --create`. The branch starts at local dev.
   Branch checks query GitHub for open issue 42, its title, Goal and Acceptance
   criteria. Missing access, missing fields and closed tickets block the check.
   Review the returned issue before coding.
3. Run `versioner route` for the expected PR. To check a proposed route use
   `versioner route --source feat/42-history --base dev --method squash`.
   Work PRs allow the configured method (squash, merge or rebase).
   Promotions use `versioner route --source dev --base main --method merge`
   to preserve ancestry. Route checks do not open or merge PRs.
4. To skip dev, set integration to null. To work offline, set tickets to false
   and remove `{issue}-` from the branch format. Omit workflow entirely for
   original branch creation from HEAD.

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
