set -eu
bin=$1
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
git init -q
git config user.name Tester
git config user.email test@example.com
"$bin" init
sed -i '/^release:/a\  assets:\n    files: [dist/demo.h, manual.pdf]\n    build: ["sh generate.sh {version}"]\n    check: ["gcc -std=c99 -Wall -Wextra -Werror -x c -fsyntax-only dist/demo.h"]' versioner.yaml
printf 'mkdir dist\necho "#define VERSION \\"$1\\"" > dist/demo.h\n' >generate.sh
printf '%%PDF-test' >manual.pdf
git add .
git commit -qm "test fixture"
git tag -a v1.2.3 -m fixture
head=$(git rev-parse HEAD)
echo 'exit 1' >generate.sh
"$bin" assets --tag v1.2.3 --json | grep -q '"built":false'
if "$bin" assets --tag v1.2.3 --build --head wrong --output wrong; then exit 1; fi
"$bin" assets --tag v1.2.3 --build --head "$head" --output files --json
grep -q '1.2.3' files/demo.h
cmp manual.pdf files/manual.pdf
test ! -e dist
if "$bin" assets --tag v1.2.3 --build --head "$head" --output files; then exit 1; fi
printf 'mkdir dist\necho "broken !" > dist/demo.h\n' >generate.sh
git commit -qam broken
git tag v1.2.4
if "$bin" assets --tag v1.2.4 --build --head "$(git rev-parse HEAD)" --output broken; then exit 1; fi
test ! -e broken
