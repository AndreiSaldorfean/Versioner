set -eu
v=$1
hooks="$PWD/.githooks"
sandbox=$(mktemp -d)
trap 'rm -rf "$sandbox"' EXIT
cd "$sandbox"
reject() {
 if "$@"; then echo "unexpected success $*"; exit 1; fi
}
git init -q --bare remote
git init -q -b main client
cd client
git config user.name Tester
git config user.email test@example.org
"$v" init
sed -i 's/tickets: false/tickets: true/;s|{type}/{description}|{type}/{issue}-{description}|' versioner.yaml
sed -i '/^release:/a\  package: {name: "demo-{version}", paths: [versioner.yaml]}\n  assets: {files: [manual.txt], check: ["test -f manual.txt"]}' versioner.yaml
echo "Tagged manual" >manual.txt
git add manual.txt
cat >>versioner.yaml <<'YAML'
github:
  link_branches: true
  reference_issue: true
  require_milestone: true
  close_on: develop_merge
YAML
git add versioner.yaml
git commit -qm 'chore(core): initialize' -m 'Enable GitHub'
git branch develop
git remote add origin "$sandbox/remote"
git push -q origin main develop
git config core.hooksPath "$hooks"
mkdir .git/bin
export REAL_GIT="$(command -v git)"
export PATH="$PWD/.git/bin:$PATH"
ln -s "$v" .git/bin/versioner
cat >.git/bin/git <<'MOCK'
#!/bin/sh
if [ "$*" = "remote get-url origin" ] || [ "$*" = "remote get-url --push origin" ]; then echo "git@github.com:demo/project.git"; exit; fi
exec "$REAL_GIT" "$@"
MOCK
cat >.git/bin/gh <<'MOCK'
#!/bin/sh
set -eu
case "$*" in
 'api --paginate repos/{owner}/{repo}/issues?state=open'*) echo '[]' ;;
 'api repos/{owner}/{repo}/issues -f title='*)
 printf '%s\n' "$4" "$6" >.git/ticket
 echo '{"number":15}' ;;
 'api repos/{owner}/{repo}/issues/15')
 printf '%s\n' '{"state":"open","title":"[RELEASE] From v0.1.0 to v0.2.0","body":"## Goal\nBetter exports\n\nRelease v0.2.0 from develop.\n\n## Acceptance criteria\n- [ ] Verify exports","milestone":{"number":4}}' ;;
 'issue create '*)
 printf '%s\n' "$*" >.git/submitted
 echo https://github.com/demo/project/issues/6 ;;
 'pr list '*)
 if test -f .git/open-pr; then
   printf '[{"url":"https://github.com/demo/project/pull/8","isCrossRepository":false,"headRefOid":"%s"}]\n' "$(git rev-parse HEAD)"
 else echo '[]'; fi ;;
 'api --paginate repos/{owner}/{repo}/pulls?'*)
 if test -f .git/hotfix-pr; then cat .git/hotfix-pr; exit; fi
 printf '[{"merged_at":"today","number":16,"merge_commit_sha":"%s","head":{"ref":"release/15-0.2.0","sha":"%s","repo":{"full_name":"%s"}},"base":{"ref":"main","repo":{"full_name":"demo/project"}}}]\n' "$(git rev-parse main~1)" "$(git rev-parse release/15-0.2.0)" "${SOURCE:-demo/project}" ;;
 'api --paginate repos/{owner}/{repo}/releases?per_page=100')
 if test -f .git/releases; then cat .git/releases
 elif test -f .git/guided-published; then echo '[{"tag_name":"v0.2.0"}]'; else echo '[]'; fi ;;
 'api repos/{owner}/{repo}/commits/v0.2.0')
 printf '{"sha":"%s"}\n' "$(git --git-dir=../remote rev-parse 'refs/tags/v0.2.0^{}')" ;;
 'release create v0.2.0 '*)
 test "$4" = "--verify-tag"
 test "$7" = "--notes"
 printf '%s\n' "$8" | grep -q '### Features'
 printf '%s\n' "$8" | grep -q 'Improve exports'
 if printf '%s\n' "$8" | grep -q 'Explain exports'; then exit 1; fi
 shift 8
 test "${1##*/}" = demo-0.2.0.zip
 test -s "$1"
 test "${2##*/}" = manual.txt
 grep -q 'Tagged manual' "$2"
 echo published >>.git/guided-published
 echo https://github.com/demo/project/releases/tag/v0.2.0 ;;
 'auth status') exit 0 ;;
 'api repos/{owner}/{repo}') echo '{"allow_squash_merge":true,"allow_merge_commit":true}' ;;
 'api repos/{owner}/{repo}/compare/main...'*) echo '{"status":"ahead"}' ;;
 'api repos/{owner}/{repo}/compare/develop...'*) echo '{"status":"identical"}' ;;
 'api repos/{owner}/{repo}/commits/v0.1.0') printf '{"sha":"%s"}\n' "$(git --git-dir=../remote rev-parse 'refs/tags/v0.1.0^{}')" ;;
 'release create v0.1.0 '*) touch .git/published; echo "https://github.com/demo/project/releases/tag/v0.1.0" ;;
 'repo view '*)
 printf '{"nameWithOwner":"demo/project","url":"https://github.com/demo/project","defaultBranchRef":{"name":"%s"}}\n' "${DEFAULT:-main}" ;;
 'api repos/{owner}/{repo}/issues/6')
 printf '%s\n' '{"state":"open","title":"Add CSV export","body":"## Goal\nSupport exports\n## Acceptance criteria\nExport works","milestone":{"number":4}}' ;;
 'api repos/{owner}/{repo}/issues/7')
 printf '%s\n' '{"state":"open","title":"No milestone","body":"## Goal\nSupport exports\n## Acceptance criteria\nExport works"}' ;;
 'api graphql -f query=query'*)
 branches='[]'
 if test -f .git/link; then branches='[{"ref":{"name":"feature/6-add-csv-export","repository":{"nameWithOwner":"demo/project"}}}]'; fi
 printf '{"data":{"repository":{"issue":{"id":"I_6","state":"OPEN","linkedBranches":{"nodes":%s},"closedByPullRequestsReferences":{"nodes":[]}}}}}\n' "$branches" ;;
 'api graphql -f query=mutation'*)
 test "$8" = "sha=$(git rev-parse develop)"
 branch=${10#branch=}
 git --git-dir=../remote update-ref "refs/heads/$branch" "$(git rev-parse develop)"
 touch .git/link
 printf '{"data":{"createLinkedBranch":{"linkedBranch":{"ref":{"name":"%s"}}}}}\n' "$branch" ;;
 'api repos/{owner}/{repo}/git/ref/heads/'*)
 ref=${2##*/heads/}
 sha=$(git --git-dir=../remote rev-parse --verify "refs/heads/$ref")
 printf '{"object":{"sha":"%s"}}\n' "$sha" ;;
 'pr create '*)
 printf '%s\n' "$*" >.git/pr
 echo "https://github.com/demo/project/pull/8" ;;
 'api repos/{owner}/{repo}/pulls/8')
 printf '{"merged":%s,"merge_commit_sha":"%s","head":{"repo":{"full_name":"%s"},"ref":"feature/6-add-csv-export"},"base":{"repo":{"full_name":"demo/project"},"ref":"develop"},"body":"Refs #6"}\n' "${MERGED:-true}" "$(git rev-parse HEAD)" "${SOURCE:-demo/project}" ;;
 'api repos/{owner}/{repo}/compare/'*) printf '{"status":"%s"}\n' "${CONTAINS:-behind}" ;;
 'api repos/{owner}/{repo}/releases/tags/v1.0.0') echo '{"tag_name":"v1.0.0","draft":false,"prerelease":false,"published_at":"today"}' ;;
 'api repos/{owner}/{repo}/commits/v1.0.0') printf '{"sha":"%s"}\n' "$(git rev-parse HEAD)" ;;
 'api repos/{owner}/{repo}/milestones/4'|'api --paginate repos/{owner}/{repo}/milestones/4') echo '{"number":4,"title":"CSV","state":"open"}' ;;
 'api --paginate repos/{owner}/{repo}/issues?milestone=4&state=all&per_page=100') echo '[{"number":6,"state":"closed"}]' ;;
 'api --method PATCH repos/{owner}/{repo}/milestones/4 -f state=closed') touch .git/milestone; echo '{"state":"closed"}' ;;
 'issue close 6 --reason completed') touch .git/closed ;;
 *) echo "unexpected gh $*" >&2; exit 1 ;;
esac
MOCK
chmod +x .git/bin/gh .git/bin/git
reject "$v" start 7
"$v" start 6 --json | grep -q 'feature/6-add-csv-export'
test ! -f .git/link
touch dirty
reject "$v" start 6 --apply
rm dirty
test ! -f .git/link
touch AGENTS.md
"$v" --help | grep -q 'Work with GitHub issues'
# Draft and apply a new issue, refreshing just the branch base.
new_work() {
 "$v" start --title 'Add CSV export' --goal 'Support exports' --acceptance 'Export works' --milestone 4 "$@"
}
new_work --json | grep -q 'feature/{issue}-add-csv-export'
reject new_work --apply --slug Bad
reject new_work 6
test ! -f .git/submitted
new_base=$(git commit-tree 'develop^{tree}' -p develop -m 'chore(core): refresh base' -m 'Remote change')
git push -q origin "$new_base:refs/heads/develop"
"$v" sync --json | grep -q different
test "$(git rev-parse develop)" != "$new_base"
printf 'Add CSV export\nSupport exports\nExport works\n' | "$v" start --milestone 4 --apply | grep -q 'feature/6-add-csv-export'
grep -q 'Add CSV export' .git/submitted
test "$(git rev-parse HEAD)" = "$new_base"
test "$(git rev-parse --abbrev-ref '@{u}')" = origin/feature/6-add-csv-export
"$v" links 6 --json | grep -q 'feature/6-add-csv-export'
touch dirty
"$v" start 6 --slug separate-task --worktree "$sandbox/other checkout" --apply
test "$(git -C "$sandbox/other checkout" rev-parse --abbrev-ref '@{u}')" = origin/feature/6-separate-task
test "$(git branch --show-current)" = feature/6-add-csv-export
test -e dirty
rm dirty
git worktree remove "$sandbox/other checkout"
echo 'work' > file
git add file
printf 'fix(core): change api\n\nBREAKING CHANGE: retire v1' | "$v" commit --dry-run --json | grep -Fq 'Refs #6\n\nBREAKING CHANGE:'
"$v" commit -m 'feat(core): add csv export' --dry-run --json | grep -q 'Refs #6'
"$v" commit -m 'feat(core): add csv export'
test "$(git log -1 --format=%B | grep -c 'Refs #6')" = 1
git commit -qm 'fix(core): fix csv export' -m 'Co-Authored-By: Other <other@example.org>' --allow-empty
git log -1 --format=%B | git interpret-trailers --parse | grep -q '^Co-Authored-By: Other'
git log -1 --format=%B | grep -q 'Refs #6'
"$v" preview --json | grep -q '"issues":\[6\]'
git commit -qm 'docs(docs): update readme' -m 'Explain usage' --allow-empty
"$v" preview --json > .git/preview
grep -q 'docs(docs)' .git/preview
if grep -q -- '- docs(docs)' .git/preview; then exit 1; fi
"$v" finish --json | grep -q linked_branch
reject "$v" finish --create
test ! -f .git/pr
"$v" finish --apply | grep -q 'https://github.com/demo/project/pull/8'
test "$(git --git-dir=../remote rev-parse refs/heads/feature/6-add-csv-export)" = "$(git rev-parse HEAD)"
touch .git/open-pr
mv .git/pr .git/first-pr
"$v" finish --apply --json | grep -q '"created":false'
test ! -e .git/pr
rm .git/open-pr
"$v" finish --create
grep -q 'Refs #6' .git/pr
grep -q 'feat(core): add csv export' .git/pr
rm AGENTS.md
DEFAULT=develop "$v" finish --json | grep -q 'Closes #6'
MERGED=false reject "$v" sync 8 --apply
SOURCE=demo/fork reject "$v" sync 8 --apply
"$v" sync 8
test ! -f .git/closed
"$v" sync 8 --apply
test -f .git/closed
sed -i 's/close_on: develop_merge/close_on: release/' versioner.yaml
reject "$v" sync 8 --release v1.0.0
CONTAINS=ahead "$v" sync 8 --release v1.0.0
sed -i 's/close_on: release/close_on: manual/' versioner.yaml
reject "$v" sync 8
git restore versioner.yaml
git switch -qc feature/6-local develop
git commit --allow-empty -qm 'fix(core): preserve unpublished work'
local_commit=$(git rev-parse HEAD)
"$v" links 6 --repair
test "$(git rev-parse HEAD)" = "$local_commit"
test "$(git rev-parse '@{u}')" = "$(git rev-parse develop)"

sed -i 's/strategy: manual/strategy: milestone/; s/milestone: null/milestone: 4/' versioner.yaml
git add versioner.yaml
git commit -qm 'chore(core): track release milestone'
reject "$v" close-milestone --tag v1.0.0 --apply
git tag v1.0.0
"$v" close-milestone --tag v1.0.0
test ! -f .git/milestone
"$v" close-milestone --tag v1.0.0 --apply
test -f .git/milestone

git switch -q develop
git -c core.hooksPath=/dev/null merge --no-ff feature/6-add-csv-export -m 'Merge feature'
git push -q origin develop
DEFAULT=master reject "$v" doctor --json > .git/mismatch
grep -q "GitHub defaults to master" .git/mismatch
"$v" doctor --json | grep -q 'Squash merging is enabled'
"$v" readiness --json | grep -q '"requires_issue":true'
dev=$(git rev-parse HEAD)
reject "$v" prepare --head "$dev" --tag v0.1.0
"$v" prepare --head "$dev" --tag v0.1.0 --issue 6 --remote
test "$(git rev-parse --abbrev-ref '@{u}')" = origin/release/6-0.1.0
"$v" finish --all --create --json | grep -q '"skip":true'
grep -q 'chore(core): Release v0.1.0' .git/pr
grep -q 'base main' .git/pr
git switch -q main
git merge --no-ff --no-commit release/6-0.1.0
git commit --no-edit
git push -q origin main
sha=$(git rev-parse HEAD)
"$v" release --head "$sha" --tag v0.1.0 --apply
CONTAINS=identical "$v" publish v0.1.0 --json | grep -q '"published":false'
test ! -e .git/published
# --head alone previews and checks the commit; only --apply acts.
CONTAINS=identical "$v" publish v0.1.0 --head "$sha" --json | grep -q '"published":false'
CONTAINS=identical reject "$v" publish v0.1.0 --head stale
CONTAINS=identical reject "$v" publish v0.1.0 --head stale --apply
CONTAINS=identical "$v" publish v0.1.0 --head "$sha" --apply
test -f .git/published

# Guided release with an isolated origin and a simulated GitHub CLI.
git config core.hooksPath /dev/null
git switch -q develop
git commit -qm 'feat(core): improve exports' -m 'Export rows' --allow-empty
git commit -qm 'docs(docs): explain exports' -m 'Document usage' --allow-empty
git push -q origin develop
"$v" release start --milestone 4 -d 'Better exports' --json >.git/start
grep -Fq '[RELEASE] From v0.1.0 to v0.2.0' .git/start
grep -Fq '### Features' .git/start
grep -Fq 'Improve exports' .git/start
grep -Fq 'CHANGELOG.md' .git/start
test ! -f .git/ticket
printf 'y\n' | script -qec "versioner release start --interactive --milestone 4 -d 'Better exports'" /dev/null
grep -Fq '### Features' .git/ticket
test "$(git branch --show-current)" = release/15-0.2.0
# The release branch records the same git-cliff notes in CHANGELOG.md.
git log -1 --format=%s | grep -q 'update changelog for v0.2.0'
head -1 CHANGELOG.md | grep -q '^# Changelog'
grep -q '^## v0.2.0' CHANGELOG.md
grep -q 'Improve exports' CHANGELOG.md
"$v" release pr --json | grep -Fq '"targets":["main","develop"]'
"$v" release pr --apply --json </dev/null | grep -q '"created":true'
grep -Fq 'Release v0.2.0 --body Better exports' .git/pr
grep -Fq 'Improve exports' .git/pr
git switch -q main
git merge -q --no-ff release/15-0.2.0 -m 'Release v0.2.0'
merge=$(git rev-parse HEAD)
git commit -qm 'fix(core): later work' -m 'After release' --allow-empty
git push -q origin main
git switch -q develop
# The CHANGELOG.md commit exists only on the release branch, so develop needs it too.
git merge -q --no-ff release/15-0.2.0 -m 'Merge release v0.2.0 into develop'
git push -q origin develop
SOURCE=fork/project "$v" release tag --json | grep -q 'No untagged'
"$v" release tag --json | grep -q "$merge"
test -z "$(git tag -l v0.2.0)"
printf 'y\nn\n' | script -qec 'versioner release tag --interactive' /dev/null
test "$(git rev-parse 'v0.2.0^{}')" = "$merge"
test -z "$(git ls-remote origin refs/tags/v0.2.0)"
# Retrying must resume publication without recreating the local tag.
original=$(git rev-parse refs/tags/v0.2.0)
"$v" release tag --json | grep -q '"published":false'
printf 'y\nn\n' | script -qec 'versioner release tag --interactive' /dev/null
test ! -f .git/guided-published
test "$(git --git-dir=../remote rev-parse refs/tags/v0.2.0)" = "$original"
echo "Uncommitted manual" > manual.txt
"$v" release tag --apply --allow-build --json | grep -q '"published":true'
grep -q 'Uncommitted' manual.txt
git restore manual.txt
test "$(git rev-parse refs/tags/v0.2.0)" = "$original"
"$v" release tag --json | grep -q 'No untagged'
test "$(wc -l <.git/guided-published)" = 1
git --git-dir=../remote update-ref -d refs/tags/v0.2.0
rm .git/guided-published

# A squash can replace the source on both production and develop. Only
# equivalent trees may use the PR history for the bump and release notes.
git tag -d v0.2.0
git switch -q main
git switch -qc release/20-0.2.0 v0.1.0
echo 'more exports' >> file
git commit -qam 'feat(core): improve exports' -m 'Export rows'
tip=$(git rev-parse HEAD)
git switch -q main
squash=$(git commit-tree "$tip^{tree}" -p 'v0.1.0^{}' -m 'Release v0.2.0 (#16)')
later=$(git commit-tree "$tip^{tree}" -p "$squash" -m 'fix(core): later work' -m 'Later')
git switch -q develop
git branch -f main "$later"
git push -q origin "$later:refs/heads/simulation"
git --git-dir=../remote update-ref refs/heads/main "$later"
reject "$v" release tag --json >.git/mismatch-tree
grep -q 'different release and production trees' .git/mismatch-tree
git branch -f release/15-0.2.0 "$tip"
reject "$v" release tag --json >.git/missing-develop
grep -q 'Develop must include' .git/missing-develop
git --git-dir=../remote update-ref refs/heads/develop "$squash"
"$v" release tag --json >.git/squash
grep -q '"method":"verified squash"' .git/squash
grep -q '"notes_source":"tag"' .git/squash
grep -q 'Improve exports' .git/squash
grep -q "\"head\":\"$squash\"" .git/squash
reject "$v" release tag --apply --json >.git/untrusted
grep -q -- '--allow-build' .git/untrusted
test -z "$(git tag -l v0.2.0)"
"$v" release tag --apply --allow-build --json </dev/null | grep -q '"published":true'
test -f .git/guided-published
test "$(git rev-parse 'v0.2.0^{}')" = "$squash"
CONTAINS=identical "$v" publish v0.2.0 --json | grep -q '"published":false'

# A merged hotfix is released through the same guided tag step.
git switch -q main
git switch -qc hotfix/30-fix-rows
git commit -qm 'fix(core): fix rows' -m 'Keep fractions' --allow-empty
fix=$(git rev-parse HEAD)
git switch -q main
git merge -q --no-ff hotfix/30-fix-rows -m 'Merge pull request #30 from demo/hotfix/30-fix-rows'
hmerge=$(git rev-parse HEAD)
git push -q origin main
git fetch -q origin
git switch -q -C develop origin/develop
git merge -q --no-ff hotfix/30-fix-rows -m 'Merge hotfix into develop'
git push -q origin develop
printf '[{"merged_at":"today","number":30,"merge_commit_sha":"%s","head":{"ref":"hotfix/30-fix-rows","sha":"%s","repo":{"full_name":"demo/project"}},"base":{"ref":"main","repo":{"full_name":"demo/project"}}}]\n' "$hmerge" "$fix" >.git/hotfix-pr
reject "$v" release start --milestone 4 --json >.git/hotfix-start
grep -q 'Hotfix merged into main' .git/hotfix-start
"$v" release tag --json >.git/hotfix
grep -q '"tag":"v0.2.1"' .git/hotfix
grep -q '"kind":"hotfix"' .git/hotfix
grep -q "\"head\":\"$hmerge\"" .git/hotfix
grep -q 'Fix rows' .git/hotfix
test -z "$(git tag -l v0.2.1)"
printf 'y\nn\n' | script -qec 'versioner release tag --interactive' /dev/null
test "$(git rev-parse 'v0.2.1^{}')" = "$hmerge"
test -z "$(git ls-remote origin refs/tags/v0.2.1)"
# Resuming finds the hotfix tag that has no GitHub Release yet.
"$v" release tag --json | grep -q 'Existing tag v0.2.1'

# Breaking bumps. An earlier fixture left an unrelated v1.0.0 tag.
git tag -d v1.0.0
git push -q origin :refs/tags/v1.0.0
echo '[{"tag_name":"v0.2.0"},{"tag_name":"v0.2.1"}]' >.git/releases
# Merge branch $2 into main and develop as PR $1 and expose it to the mock.
land() {
 git switch -q main
 git merge -q --no-ff "$2" -m "Merge pull request #$1 from demo/$2"
 merged=$(git rev-parse HEAD)
 git push -q origin main
 git switch -q develop
 git merge -q --no-ff "$2" -m "Merge $2 into develop"
 git push -q origin develop
 entry=$(printf '{"merged_at":"today","number":%s,"merge_commit_sha":"%s","head":{"ref":"%s","sha":"%s","repo":{"full_name":"demo/project"}},"base":{"ref":"main","repo":{"full_name":"demo/project"}}}' "$1" "$merged" "$2" "$(git rev-parse "$2")")
 sed -i "s|]\$|,$entry]|" .git/hotfix-pr
}
# A breaking release PR is tagged like any other release.
git commit -qm 'feat(core)!: drop old rows' -m 'Remove the format' --allow-empty
git push -q origin develop
git switch -qc release/40-1.0.0
land 40 release/40-1.0.0
"$v" release tag --json >.git/breaking
grep -q '"tag":"v1.0.0"' .git/breaking
grep -q '"kind":"release"' .git/breaking
grep -q 'Breaking changes' .git/breaking
git tag -a v1.0.0 -m 'Release v1.0.0' "$merged"
echo '[{"tag_name":"v0.2.0"},{"tag_name":"v0.2.1"},{"tag_name":"v1.0.0"}]' >.git/releases

# Hotfixes stay patch-only. A breaking one must not be tagged, but it must
# not block the normal release that ships it either.
git switch -q main
git switch -qc hotfix/41-change-rows
git commit -qm 'fix(core)!: change rows' -m 'Break the format' --allow-empty
land 41 hotfix/41-change-rows
reject "$v" release tag --json >.git/breaking
grep -q 'Hotfix PR #41 needs a major release (v2.0.0)' .git/breaking
"$v" release start --milestone 4 --json >.git/breaking
grep -q '"tag":"v2.0.0"' .git/breaking
grep -q 'Change rows' .git/breaking
git switch -qc release/42-2.0.0
git commit -qm 'docs(docs): describe the new rows' -m 'Prepare the release' --allow-empty
land 42 release/42-2.0.0
"$v" release tag --json >.git/breaking
grep -q '"tag":"v2.0.0"' .git/breaking
grep -q '"pr":42' .git/breaking
grep -q "\"head\":\"$merged\"" .git/breaking
# The notes keep the breaking change although production already had it.
grep -q 'Change rows' .git/breaking
