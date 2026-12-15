# Changelog

## v0.6.0

### Features

- **core:** Add guided releases, doctor and recoverable Gitflow steps (c2e4c995)
- **core:** Render release notes and CHANGELOG.md with git-cliff (644f437d)
- **core:** Tag merged hotfix PRs with versioner release tag (84c58673)
- **core:** Explain breaking changes in release notes (d10351df)
- **core:** Run the whole CLI workflow from the desktop app (7ec4f350)

### Fixes and improvements

- **cli:** Preview manual tags and publish --head before applying (74d27efb)
- **core:** Ship oversized hotfixes through a normal release (bcf31aa3)
- **core:** Detect breaking footers followed by other trailers (d6c6fb55)
- **core:** Read release tags from origin when main is missing or behind (697a753c)
- **cli:** Read the commit message from the hook file argument (052b04ed)
- **cli:** Explain detached checkouts (21745716)
- **core:** Keep the desktop app open when a merged release needs its tag (4eda5b83)
