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
if [ "$*" = "remote get-url origin" ]; then echo "git@github.com:demo/project.git"; exit; fi
exec "$REAL_GIT" "$@"
MOCK
cat >.git/bin/gh <<'MOCK'
#!/bin/sh
set -eu
case "$*" in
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
 'api --paginate repos/{owner}/{repo}/milestones/4') echo '{"number":4,"title":"CSV","state":"open"}' ;;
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
"$v" start 6 --apply
test "$(git rev-parse --abbrev-ref '@{u}')" = origin/feature/6-add-csv-export
"$v" links 6 --json | grep -q 'feature/6-add-csv-export'
echo 'work' > file
git add file
"$v" commit -m 'feat(core): add csv export' --dry-run --json | grep -q 'Refs #6'
"$v" commit -m 'feat(core): add csv export'
test "$(git log -1 --format=%B | grep -c 'Refs #6')" = 1
git commit -qm 'fix(core): fix csv export' --allow-empty
git log -1 --format=%B | grep -q 'Refs #6'
"$v" preview --json | grep -q '"issues":\[6\]'
"$v" finish --json | grep -q manual_development_sidebar
reject "$v" finish --create
test ! -f .git/pr
git push -q origin HEAD
"$v" finish --create
grep -q 'Refs #6' .git/pr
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
