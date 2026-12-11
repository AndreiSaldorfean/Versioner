# Working with Versioner

Read `versioner policy --json` before proposing branches or commits. If the CLI
isn't installed, use `cargo run --quiet --locked --` in place of `versioner`.

Group changes by intent. Check proposed messages together using `versioner plan --json`
with a JSON array of strings on stdin. Review the staged diff for each commit.
Use `versioner validate --check-branch` with the full message on stdin before committing.
Run `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`
and `cargo test --locked` before release.

Use `versioner preview --json` to report the proposed tag, commit ID and changes.
Obtain explicit user approval for that release before creating a tag. Treat pushing
or publishing as a separate action requiring authorization.
