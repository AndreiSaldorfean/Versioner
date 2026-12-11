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
