set -eu
v=$1
hooks="$PWD/.githooks"
repo=$(mktemp -d)
trap 'rm -rf "$repo"' EXIT
cd "$repo"
# Help works before a repository exists and keeps script entry points discoverable.
"$v" --help | grep -q 'finish --apply'
if "$v" --help | grep -q 'commit-msg hook'; then exit 1; fi
"$v" --help-all | grep -q 'commit-msg hook'
"$v" help validate | grep -q 'check-branch'
"$v" commands --json | grep -q '"name":"sync-branches"'
"$v" release --help | grep -q 'release <COMMAND>'
git init -q -b main
git config user.name Tester
git config user.email test@example.org
reject() {
  if "$@"; then echo "unexpected success $*"; exit 1; fi
}
"$v" init --github
"$v" policy --json | grep -q '"link_branches":true'
"$v" policy --json | grep -q '"tickets":true'
rm versioner.yaml
git commit -qm legacy --allow-empty
git tag v1.2.3
git commit -qm legacy2 --allow-empty
"$v" init
reject "$v" init
# Initialization on existing history must preserve the nested release route.
"$v" policy --json | grep -q '"release":{"from":"develop","merge_into":\["main","develop"\]}'
test "$(grep -c start_after versioner.yaml)" = 1
"$v" preview --json | grep -Fq '"start_after":"'$(git rev-parse HEAD)'"'
# Exercise a legacy policy without a workflow section.
sed -i '/^workflow:/,$d' versioner.yaml
reject "$v" branch main
reject "$v" branch feat/Bad
"$v" branch feat/example --create
printf 'feat(core): add support\n\nExplain why\n' | "$v" validate --check-branch
printf 'fix(core): missing body' | reject "$v" validate
printf 'fix(bad): scope\n\nWhy' | reject "$v" validate
printf '%s' '["fix(cli): handle errors\n\nWhy","breaking(core): drop v1\n\nWhy"]' | "$v" plan --json | grep -q '"bump":"major"'
printf 'feat(core)!: remove api\n\nWhy' | "$v" validate | grep -q '^Valid commit (version bump: major)'
printf 'fix(core): change api\n\nWhy\n\nBREAKING CHANGE: remove api' | "$v" validate --json | grep -q '"bump":"major"'
# Trailers after the footer, or text on its next line, must not hide the bump.
for footer in 'BREAKING CHANGE: x\n\nRefs #3' 'BREAKING-CHANGE: x\n\nCo-Authored-By: A <a@example.org>' \
 'BREAKING CHANGE: x\nRefs #3' 'BREAKING CHANGE:\n- remove api' 'BREAKING CHANGE: x\r\n\r\nRefs #3'; do
 printf "fix(core): change api\n\n$footer\n" | "$v" validate --json | grep -q '"bump":"major"'
done
for prose in 'This is no BREAKING CHANGE: really' 'BREAKING CHANGE:' 'BREAKING CHANGES: none'; do
 printf "fix(core): change api\n\n$prose\n" | "$v" validate --json | grep -q '"bump":"patch"'
done
printf '%s' '["fix(ui): wrong","fix(core):missing space","feat(core): ok\n\nWhy"]' | reject "$v" plan --json > .git/errors
grep -q '"message":1' .git/errors
grep -q '"message":2' .git/errors
grep -q 'missing space after colon' .git/errors
grep -q 'Unknown scope' .git/errors
sed -i '/^commit:/a\  lowercase_subject: true\n  no_trailing_period: true' versioner.yaml
printf 'fix(core): Capital\n\nWhy' | reject "$v" validate
printf 'fix(core): period.\n\nWhy' | reject "$v" validate
sed -i '/^  lowercase_subject:/d;/^  no_trailing_period:/d' versioner.yaml
git add versioner.yaml
git commit -qm 'feat(cli): add rules' -m 'Support custom messages'
old=$(git rev-parse HEAD)
reject "$v" release --tag v1.3.0 --head "$old"
git switch -q main
git merge -q --ff-only feat/example
git commit -qm 'fix(cli): handle errors' -m Why --allow-empty
"$v" preview --json | grep -q '"tag":"v1.3.0"'
reject "$v" release --tag v1.3.0 --head "$old"
head=$(git rev-parse HEAD)
touch dirty
reject "$v" release --tag v1.3.0 --head "$head" --apply
rm dirty
# The manual form previews first and only tags with --apply.
"$v" release --tag v1.3.0 --head "$head" --json | grep -q '"next_step":"Preview only'
test -z "$(git tag -l v1.3.0)"
"$v" release --tag v1.3.0 --head "$head" --apply
test "$(git cat-file -t v1.3.0)" = tag
"$v" preview --json | grep -q '"tag":null'
git commit -qm invalid --allow-empty
reject "$v" preview
sed -i 's/{type}({scope}): {subject}/[{scope}] {type} - {subject}/' versioner.yaml
printf '[cli] fix - handle errors\n\nWhy' | "$v" validate

mkdir guided
cd guided
git init -q -b master
git config user.name Tester
git config user.email test@example.org
git commit --allow-empty -qm 'Existing project'
printf 'master\ndev\ny\nsquash\n' | "$v" init --guided
git add versioner.yaml
git commit -qm setup
git branch dev
reject "$v" branch dev
reject "$v" branch master
reject "$v" branch feat/no-number
"$v" route --source dev --base master --method merge
reject "$v" route --source dev --base master --method squash
printf 'Show release history\nCompare past versions\nLatest tag shown first\n' | "$v" ticket --json | grep -q 'Acceptance criteria'
mkdir .git/bin
export PATH="$PWD/.git/bin:$PATH"
ln -s "$v" .git/bin/versioner
cat > .git/bin/gh <<'MOCK'
#!/bin/sh
case "$*" in
 'api repos/{owner}/{repo}/issues/42') printf '%s\n' '{"state":"open","title":"Show release history","body":"### Goal\r\n\r\nCompare past versions\r\n\r\n### Acceptance criteria\r\n\r\nLatest tag shown first"}';;
 'api repos/{owner}/{repo}/issues/43') printf '%s\n' '{"state":"closed"}';;
 'api repos/{owner}/{repo}/issues/44') printf '%s\n' '{"state":"open","title":"Missing details"}';;
 'issue create --title Show release history --body '* ) echo "mock-url";;
 *) exit 1;;
esac
MOCK
chmod +x .git/bin/gh
"$v" ticket --title 'Show release history' --goal 'Compare past versions' --acceptance 'Latest tag shown first' --create | grep -q mock-url
reject "$v" branch feat/43-closed
reject "$v" branch feat/44-incomplete
reject "$v" branch feat/45-unavailable
reject "$v" route --source feat/42-history --base master
git config core.hooksPath "$hooks"
reject git commit --allow-empty -m 'feat(cli): invalid location' -m 'Check hook'
"$v" branch feat/42-history --create
"$v" route --base dev --method squash
git commit --allow-empty -m 'feat(cli): show release history' -m 'Compare versions'
printf '\n\nn\n\nn\n' | "$v" configure --json | grep -q '"saved":false'
"$v" route --base dev --method squash
printf '\n\nn\nrebase\ny\n' | "$v" configure --json | grep -q '"saved":true'
"$v" route --source feat/history --base master --method rebase

mkdir "$repo/gitflow"
cd "$repo/gitflow"
git init -q -b main
git config user.name Tester
git config user.email test@example.org
"$v" init
sed -i 's/strategy: manual/strategy: milestone/; s/milestone: null/milestone: 7/; s/required_checks: \[\]/required_checks: [verify]/' versioner.yaml
mkdir .git/mock
export PATH="$PWD/.git/mock:$PATH"
cat > .git/mock/gh <<'MOCK'
#!/bin/sh
set -eu
test "$1 $2" = "api --paginate"
case "$3" in
  */milestones/7)
    if [ "$MILESTONE" = offline ]; then exit 1; fi
    echo '{"number":7,"title":"History","state":"open"}' ;;
  */issues\?milestone=7*)
    if [ "$MILESTONE" = empty ]; then echo '[]'; exit; fi
    echo '[{"number":1,"title":"First task","state":"closed"},{"pull_request":{},"state":"open"}]'
    printf '[{"number":2,"title":"Second task","state":"%s","labels":[{"name":"blocker"}]}]\n' "$MILESTONE" ;;
  */commits/*/check-runs*)
    sha=${3#*/commits/}
    sha=${sha%%/*}
    if [ "$CHECK" = stale ]; then sha=stale; fi
    if [ "$CHECK" = missing ]; then echo '{"check_runs":[]}'; exit; fi
    printf '{"check_runs":[{"name":"verify","head_sha":"%s","status":"completed","conclusion":"%s"}]}\n' "$sha" "$CHECK" ;;
  *) exit 1 ;;
esac
MOCK
chmod +x .git/mock/gh
export CHECK=success MILESTONE=open
git add versioner.yaml
git commit -qm 'chore(core): initialize' -m 'Set up rules'
git branch develop
git config core.hooksPath "$hooks"
reject git commit --allow-empty -m 'fix(core): direct' -m Why
reject "$v" branch feat/test
reject "$v" branch release/not-semver
reject "$v" route --source develop --base main
reject "$v" route --source feature/history --base main
reject "$v" route --source hotfix/login --base develop --method squash
"$v" branch feature/history --create
git commit -q --allow-empty -m 'feat(core): add history' -m Why
merge_work() {
 git switch -q "$1"
 git merge --no-ff --no-commit "$2"
 git commit --no-edit
}
git switch -q main
git merge --no-ff --no-commit feature/history
reject git commit --no-edit
git merge --abort
merge_work develop feature/history
reject git commit --allow-empty -m 'fix(core): direct' -m Why
git switch -q main
dev=$(git rev-parse develop)
"$v" readiness --json | grep -q 'Unresolved blocker #2'
reject "$v" branch release/0.1.0 --create
MILESTONE=empty
reject "$v" prepare --head "$dev" --tag v0.1.0
MILESTONE=offline
reject "$v" readiness
MILESTONE=closed
for CHECK in failure missing stale; do
  reject "$v" prepare --head "$dev" --tag v0.1.0
done
CHECK=success
"$v" readiness --json | grep -q '"completed":2'
"$v" readiness --json | grep -q '"ready":true'
reject "$v" prepare --head "$(git rev-parse main)" --tag v0.1.0
reject "$v" branch release/1.0.0 --create
"$v" prepare --head "$dev" --tag v0.1.0
test "$(git rev-parse HEAD)" = "$(git rev-parse develop)"
reject git commit --allow-empty -m 'feat(core): new change' -m Why
git commit --allow-empty -m 'fix(core): stabilize' -m Why
rc=$(git rev-parse HEAD)
reject "$v" candidate --tag v0.1.0 --head "$dev" --number 1
"$v" candidate --tag v0.1.0 --head "$rc" --number 1
test "$(git rev-parse 'v0.1.0-rc.1^{}')" = "$rc"
"$v" preview --json | grep -q '"tag":"v0.1.0"'
merge_work main release/0.1.0
reject "$v" release --head "$(git rev-parse HEAD)" --tag v0.1.0 --apply
git tag v0.1.0
"$v" readiness --json > .git/missing
grep -q '"ready":false' .git/missing
grep -q 'Missing merge release/0.1.0 → develop' .git/missing
git tag -d v0.1.0
merge_work develop release/0.1.0
git switch -q main
MILESTONE=open
reject "$v" release --head "$(git rev-parse HEAD)" --tag v0.1.0 --apply
MILESTONE=closed
CHECK=failure
reject "$v" release --head "$(git rev-parse HEAD)" --tag v0.1.0 --apply
CHECK=success
"$v" release --head "$(git rev-parse HEAD)" --tag v0.1.0 --apply
MILESTONE=open
git switch -q develop
"$v" branch hotfix/login --create
test "$(git rev-parse HEAD)" = "$(git rev-parse main)"
reject git commit --allow-empty -m 'feat(core): new change' -m Why
git commit --allow-empty -m 'fix(core): repair login' -m Why
merge_work develop hotfix/login
merge_work main hotfix/login
CHECK=failure
reject "$v" release --head "$(git rev-parse HEAD)" --tag v0.1.1 --apply
CHECK=success
"$v" readiness --current --json | grep -q '"strategy":"hotfix"'
"$v" release --head "$(git rev-parse HEAD)" --tag v0.1.1 --apply
git switch -q develop
"$v" preview --json | grep -q '"current":"0.1.1"'
"$v" preview --json | grep -q '"tag":null'

# Release tags sit on main. Clones and CI may have only origin/main, and a local
# main may be behind it. Neither may make Versioner predict a released version.
mkdir "$repo/clone-test"
cd "$repo/clone-test"
git init -q --bare origin.git
git init -q -b main client
cd client
git config user.name Tester
git config user.email test@example.org
"$v" init
git add versioner.yaml
git commit -qm 'chore(core): initialize' -m Why
git tag v0.1.0
git switch -qc develop
git commit -qm 'feat(core): add api' -m Why --allow-empty
git switch -q main
git merge -q --no-ff develop -m 'Merge release'
git tag v0.2.0
git remote add origin ../origin.git
git push -q origin main develop --tags
git switch -q develop
released() {
 "$v" preview --json >.git/preview
 grep -q '"current":"0.2.0"' .git/preview
 grep -q '"tag":null' .git/preview
}
released
git branch -qf main v0.1.0
released
git branch -qD main
released
git switch -q --detach origin/develop
released
git switch -q develop
"$v" readiness --current --json | grep -q '"current":"0.2.0"'
git commit -qm 'feat(core): replace api' -m 'BREAKING CHANGE: call open() first
then read()' -m 'Refs #3' --allow-empty
git commit -qm 'fix(core): drop flags' -m 'BREAKING CHANGE:
- remove --old
- remove --older' --allow-empty
git commit -qm 'fix(core): plain fix' -m 'Ordinary body' --allow-empty
"$v" preview --json >.git/preview
grep -q '"tag":"v1.0.0"' .git/preview
# Notes explain what breaks, below the commit that breaks it.
grep -Fq ')\n  - call open() first\n    then read()\n- **core:** Drop flags' .git/preview
grep -Fq ')\n  - remove --old\n  - remove --older\n\n### Fixes' .git/preview
if grep -q 'Ordinary body' .git/preview; then exit 1; fi
# A detached checkout gets advice instead of a raw Git error.
git switch -q --detach
reject "$v" readiness --current --json >.git/detached
grep -q 'No branch is checked out' .git/detached
"$v" preview --json | grep -q '"tag":"v1.0.0"'
git switch -q develop
git update-ref -d refs/remotes/origin/main
reject "$v" preview --json >.git/preview
grep -q 'git fetch --tags origin' .git/preview

# hook reads its file argument and ignores stdin.
git switch -qc feature/use-file
printf 'fix(core): read file\n\nWhy\n# comment\n' >.git/message
printf 'invalid' | "$v" hook .git/message
printf 'invalid\n' >.git/message
printf 'fix(core): read file\n\nWhy\n' | reject "$v" hook .git/message
# The preview names what breaks, and leaves the list empty when nobody wrote it down.
notes=$(mktemp -d)
trap 'rm -rf "$repo" "$notes"' EXIT
cd "$notes"
git init -q -b main
git config user.name Tester
git config user.email test@example.org
"$v" init
git add versioner.yaml
git commit -qm 'chore(core): add the policy

Why'
git commit -q --allow-empty -m 'feat(core): return a list

Why

BREAKING CHANGE: read() now returns a list.
Use read()[0].'
git commit -q --allow-empty -m 'feat(cli)!: rename a flag

Why'
git commit -q --allow-empty -m 'breaking(core): drop v1

Why'
"$v" preview --json > "$notes/.git/preview"
grep -Fq '"breaking":["read() now returns a list.\nUse read()[0]."],"bump":"major"' "$notes/.git/preview"
test "$(grep -o '"breaking":\[\],"bump":"major"' "$notes/.git/preview" | wc -l)" = 2
grep -q '"breaking":\[\],"bump":"none"' "$notes/.git/preview"
