set -eu
v=$1
repo=$(mktemp -d)
trap 'rm -rf "$repo"' EXIT
cd "$repo"
git init -q -b main
git config user.name Tester
git config user.email test@example.org
reject() {
  if "$@"; then echo "unexpected success $*"; exit 1; fi
}
git commit -qm legacy --allow-empty
git tag v1.2.3
git commit -qm legacy2 --allow-empty
"$v" init
reject "$v" init
reject "$v" branch main
reject "$v" branch feat/Bad
"$v" branch feat/example --create
printf 'feat(core): add support\n\nExplain why\n' | "$v" validate --check-branch
printf 'fix(core): missing body' | reject "$v" validate
printf 'fix(bad): scope\n\nWhy' | reject "$v" validate
printf '%s' '["fix(cli): handle errors\n\nWhy","breaking(core): drop v1\n\nWhy"]' | "$v" plan --json | grep -q '"bump":"major"'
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
reject "$v" release --tag v1.3.0 --head "$head"
rm dirty
"$v" release --tag v1.3.0 --head "$head"
test "$(git cat-file -t v1.3.0)" = tag
"$v" preview --json | grep -q '"tag":null'
git commit -qm invalid --allow-empty
reject "$v" preview
sed -i 's/{type}({scope}): {subject}/[{scope}] {type} - {subject}/' versioner.yaml
printf '[cli] fix - handle errors\n\nWhy' | "$v" validate
