set -eu
v=$1
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
export GIT_AUTHOR_NAME=Test GIT_AUTHOR_EMAIL=test@example.org
export GIT_COMMITTER_NAME=Test GIT_COMMITTER_EMAIL=test@example.org
reject() {
    if "$@"; then echo "unexpected success $*"; exit 1; fi
}
git init -qb main client
cd client
"$v" init
printf '[package]\nname = "demo"\nversion = "0.0.1" # keep comment\n' >Cargo.toml
printf 'version = 4\n[[package]]\nname = "demo"\nversion = "0.0.1"\n' >Cargo.lock
git add versioner.yaml Cargo.toml Cargo.lock
git commit -qm 'chore(core): initialize project' -m 'Set policy'
git switch -qc develop
"$v" --help | grep -q 'Work without tickets'
"$v" start --help | grep -q worktree
if "$v" start --help | grep -q milestone; then exit 1; fi
"$v" policy | grep -q 'tickets no'
"$v" policy --json | grep -q '"tickets":false'
reject "$v" start 42 --apply
reject "$v" start --title 'New work' --kind release --apply
"$v" start --title 'Add policy summary' --json | grep -q 'feature/add-policy-summary'
test "$(git branch --show-current)" = develop
echo draft >file
git add file
echo more >>file
staged=$(git write-tree)
reject "$v" start --title 'Add policy summary' --apply 2>.git/error
grep -q -- '--worktree' .git/error
reject "$v" start --title 'Add policy summary' --worktree .. --apply
"$v" start --title 'Add policy summary' --worktree --apply
test "$(git branch --show-current)" = develop
test "$(git write-tree)" = "$staged"
grep -q more file
wt="$tmp/client-feature-add-policy-summary"
test "$(git -C "$wt" branch --show-current)" = feature/add-policy-summary
test ! -e "$wt/file"
git worktree remove "$wt"
git restore --staged file
rm file
"$v" start --slug local-fix --kind hotfix --apply
test "$(git branch --show-current)" = hotfix/local-fix
git switch -q develop

git init -q --bare ../remote
git remote add origin "$tmp/remote"
git push -q origin main develop
# A different developer updated develop. Don't move this checkout to refresh a worktree.
old=$(git rev-parse HEAD)
base=$(git commit-tree 'HEAD^{tree}' -p HEAD -m 'docs(docs): update readme' -m 'Explain usage')
git push -q origin "$base:refs/heads/develop"
echo local >dirty
"$v" start --title 'Improve exports' --worktree "$tmp/feature" --apply
test "$(git rev-parse HEAD)" = "$old"
test "$(git -C "$tmp/feature" rev-parse HEAD)" = "$base"
rm dirty
cd "$tmp/feature"
echo work >exports
git add exports
"$v" commit -m "$(printf 'feat(cli): improve exports\n\nSupport exports')"
if git log -1 --format=%B | grep -q 'Refs #'; then exit 1; fi
# Use a fake gh that rejects any issue operations. Actual Git remotes are local.
mkdir "$tmp/bin"
export REAL_GIT="$(command -v git)"
export PATH="$tmp/bin:$PATH"
ln -s "$v" "$tmp/bin/versioner"
cat >"$tmp/bin/git" <<'MOCK'
#!/bin/sh
if [ "$*" = "remote get-url origin" ] || [ "$*" = "remote get-url --push origin" ]; then echo "git@github.com:demo/project.git"; exit; fi
exec "$REAL_GIT" "$@"
MOCK
export TESTROOT="$tmp"
cat >"$tmp/bin/gh" <<'MOCK'
#!/bin/sh
set -eu
echo "$*" >>"$TESTROOT/requests"
case "$*" in
 'repo view '*) echo '{"nameWithOwner":"demo/project","url":"https://github.com/demo/project","defaultBranchRef":{"name":"main"}}' ;;
 'api repos/{owner}/{repo}/git/ref/heads/'*)
 ref=${2##*/heads/}
 printf '{"object":{"sha":"%s"}}\n' "$(git --git-dir="$TESTROOT/remote" rev-parse "refs/heads/$ref")" ;;
 'pr list '*) echo '[]' ;;
 'pr create '*) printf '%s\n' "$*" > "$TESTROOT/pr"; echo "https://github.com/demo/project/pull/5" ;;
 'api --paginate repos/{owner}/{repo}/pulls?'*)
 printf '[{"merged_at":"today","number":5,"merge_commit_sha":"%s","head":{"ref":"release/0.1.0","sha":"%s","repo":{"full_name":"demo/project"}},"base":{"ref":"main","repo":{"full_name":"demo/project"}}}]\n' "$(git rev-parse main)" "$(git rev-parse release/0.1.0)" ;;
 'api --paginate repos/{owner}/{repo}/releases?'*) echo '[]' ;;
 *) echo "Unexpected gh $*" >&2; exit 1 ;;
esac
MOCK
chmod +x "$tmp/bin/git" "$tmp/bin/gh"
"$v" finish --json >"$tmp/preview"
grep -q '"base":"develop"' "$tmp/preview"
grep -q 'gh pr create' "$tmp/preview"
grep -q 'git push' "$tmp/preview"
grep -q '"ticket":null' "$tmp/preview"
test ! -e "$tmp/requests"
"$v" finish --apply
grep -q 'base develop' "$tmp/pr"
grep -q 'feat(cli): improve exports' "$tmp/pr"
if grep -Eq 'Refs #|Closes #' "$tmp/pr"; then exit 1; fi
cd "$tmp/client"
git merge -q --ff-only feature/improve-exports
git push -q origin develop
rm "$tmp/requests"
"$v" release start --json | grep -q '"branch":"release/0.1.0"'
script -qec "versioner release start --bump-cargo" /dev/null </dev/null >"$tmp/start"
grep -q 'Preview only' "$tmp/start"
grep -q 'merge commit on main' "$tmp/start"
grep -q '0.0.1' Cargo.toml
test "$(git branch --show-current)" = develop
"$v" release start -d 'Improved export support' --apply --bump-cargo --json </dev/null | grep -q '"preview":false'
grep -q 'version = "0.1.0" # keep comment' Cargo.toml
grep -q 'version = "0.1.0"' Cargo.lock
test -z "$(git status --porcelain)"
test "$(git branch --show-current)" = release/0.1.0
"$v" release pr --json | grep -q 'Improved export support'
test ! -e "$tmp/requests"
reject "$v" release start --json >"$tmp/existing"
grep -q 'already exists' "$tmp/existing"
test "$("$v" finish --json)" = "$("$v" release pr --json)"
"$v" finish --base main --json | grep -Fq '"targets":["main"]'
"$v" finish | grep -q 'Preview only'
"$v" finish --apply </dev/null
grep -q 'Release v0.1.0 --body Improved export support' "$tmp/pr"
if grep -Eq 'Refs #|Closes #' "$tmp/pr"; then exit 1; fi
git switch -q develop
git merge -q --no-ff release/0.1.0 -m 'Merge release branch'
git push -q origin develop
git switch -q main
git merge -q --no-ff release/0.1.0 -m 'Release v0.1.0'
git push -q origin main
merged=$(git rev-parse main)
git switch -q develop
git commit -q --allow-empty -m 'feat(core): add followup' -m 'Followup changes'
git push -q origin develop
"$v" readiness --json >"$tmp/blocked"
grep -q '"ready":false' "$tmp/blocked"
grep -q "$merged" "$tmp/blocked"
grep -q 'versioner release tag' "$tmp/blocked"
reject "$v" release start --bump-cargo --json >"$tmp/blocked-start"
grep -q "$merged" "$tmp/blocked-start"
reject "$v" release start --apply --json >"$tmp/blocked-apply"
grep -q 'versioner release tag' "$tmp/blocked-apply"
test "$(git branch --show-current)" = develop
"$v" release tag | grep -q 'Preview only'
test -z "$(git tag -l v0.1.0)"
printf 'y\nn\n' | script -qec 'versioner release tag --interactive' /dev/null
test "$(git rev-parse 'v0.1.0^{}')" = "$(git rev-parse main)"
if grep -q 'issues' "$tmp/requests"; then exit 1; fi
"$v" readiness --json | grep -q '"tag":"v0.2.0"'
"$v" release start --bump-cargo --json >"$tmp/after"
grep -q '"tag":"v0.2.0"' "$tmp/after"
grep -q 'add followup' "$tmp/after"
if grep -q 'improve exports' "$tmp/after"; then exit 1; fi
