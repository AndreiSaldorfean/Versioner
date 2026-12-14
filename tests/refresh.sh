set -eu
v=$1
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
export GIT_AUTHOR_NAME=Test GIT_AUTHOR_EMAIL=test@example.org
export GIT_COMMITTER_NAME=Test GIT_COMMITTER_EMAIL=test@example.org
git init -qb main writer
cd writer
"$v" init >/dev/null
git add versioner.yaml
git commit -qm 'chore(core): initialize' -m 'Initial configuration'
git switch -qc develop
cd ..
git clone -q writer reader
cd reader
git branch main origin/main
before=$(git rev-parse HEAD)
echo draft >draft
git add draft
staged=$(git write-tree)
# Keep stdin open. Protected branches must fail without reading it.
mkfifo .git/input
exec 3<>.git/input
if timeout 5 "$v" commit <&3 2>.git/error; then exit 1; fi
grep -q 'protected branch develop' .git/error
git -C ../writer commit -q --allow-empty -m 'feat(core): add support' -m 'Remote change'
remote=$(git -C ../writer rev-parse HEAD)
"$v" readiness --json >.git/report
grep -q "\"head\":\"$remote\"" .git/report
grep -q '"tag":"v0.1.0"' .git/report
grep -q 'behind origin/develop' .git/report
grep -q '"ready":false' .git/report
test "$(git rev-parse HEAD)" = "$before"
test "$(git write-tree)" = "$staged"
"$v" readiness --current --json | grep -q "\"head\":\"$before\""
"$v" preview --json | grep -q '"tag":null'
git switch -qc feature/example
if "$v" commit </dev/null 2>.git/error; then exit 1; fi
grep -q 'versioner commit -m' .git/error
printf 'fix(core): fix draft\n\nExplain draft' | "$v" commit --dry-run | grep -q draft
"$v" readiness --json | grep -q "\"head\":\"$remote\""
git switch -q develop
git commit -qm 'fix(core): local change' -m 'Different work'
"$v" readiness --json >.git/report
grep -q 'diverged' .git/report
grep -q '"ready":false' .git/report
git remote set-url origin ../missing
"$v" readiness --json >.git/report
grep -q 'Could not refresh' .git/report
grep -q '"ready":false' .git/report
