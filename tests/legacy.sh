set -eu
v=$1
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
git init -qb master
git config user.name Tester
git config user.email test@example.org
git commit -qm legacy --allow-empty
git branch develop
"$v" init
grep -q '^# github:' versioner.yaml
"$v" route --source hotfix/recover --json | grep -q '"origin":"master"'
"$v" readiness --json | grep -q 'not committed on develop'
touch AGENTS.md
touch unexpected
if "$v" branch feature/setup --create 2> .git/error; then exit 1; fi
grep -q unexpected .git/error
rm unexpected
"$v" branch feature/setup --create
git add versioner.yaml
git commit -qm 'feat(core): add support' -m 'Include policy'
git switch -q develop
git merge -q --no-ff feature/setup -m 'Merge feature'
dev=$(git rev-parse HEAD)
"$v" prepare --head "$dev" --tag v0.1.0
rm AGENTS.md
git switch -q master
git merge -q --squash release/0.1.0
git commit -qm 'Release v0.1.0 (#12)'
squash=$(git rev-parse HEAD)
if "$v" preview 2>.git/error; then exit 1; fi
grep -q 'Do not rewrite' .git/error
git merge -q --no-ff release/0.1.0 -m 'Merge reviewed release'
"$v" preview --json | grep -q "\"recovered_squash\":\"$squash\""
"$v" release --head "$(git rev-parse HEAD)" --tag v0.1.0 --apply
"$v" readiness --json | grep -q '"current":"0.1.0"'
if "$v" readiness --json | grep -q 'Missing merge'; then exit 1; fi
git init -q --bare .git/remote
git remote add origin "$tmp/.git/remote"
git push -q origin master develop
git push -q origin master:develop
"$v" sync-branches --json | grep -q different
test "$(git rev-parse develop)" = "$dev"
"$v" sync-branches --apply --json | grep -q updated
test "$(git rev-parse develop)" = "$(git rev-parse master)"
