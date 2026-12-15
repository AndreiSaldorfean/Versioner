//! Release notes rendered by git-cliff.
//!
//! Versioner decides the version and exactly which commits belong to a
//! release. git-cliff parses and formats those commits. A `cliff.toml` in the
//! released tree may replace the `[changelog]` templates, but Versioner always
//! supplies the `[git]` section, so the notes can never disagree with the bump.
use super::*;
use std::collections::BTreeSet;
use toml_edit::DocumentMut;

const FILE: &str = "CHANGELOG.md";
const TEMPLATE: &str = r#"[changelog]
trim = true
body = """
## {{ version }}
{% for group, commits in commits | group_by(attribute="group") %}
### {{ group | striptags | trim }}
{% for commit in commits %}
- {% if commit.scope %}**{{ commit.scope }}:** {% endif %}{{ commit.message | upper_first }}\
{% for footer in commit.footers | default(value=[]) %}{% if footer.token == "Refs" %} #{{ footer.value }}{% endif %}{% endfor %} \
({{ commit.id | truncate(length=8, end="") }})\
{% if commit.extra.breaking %}{% for text in commit.extra.breaking %}\
{% set list = text is starting_with("- ") or text is starting_with("* ") %}\
{% for line in text | split(pat="\n") %}
{% if list %}  {% elif loop.first %}  - {% else %}    {% endif %}{{ line }}\
{% endfor %}{% endfor %}{% endif %}
{%- endfor %}
{% endfor %}
"""
"#;

fn group(bump: Bump) -> &'static str {
    match bump {
        Bump::Major => "<!-- 0 -->Breaking changes",
        Bump::Minor => "<!-- 1 -->Features",
        _ => "<!-- 2 -->Fixes and improvements",
    }
}

/// The git-cliff configuration for one release: the repository's templates (or
/// the built-in one) plus a commit selection that admits only `entries`.
fn config(head: &str, entries: &[(String, Bump)]) -> Result<String> {
    let tracked = !git(&["ls-tree", "--name-only", head, "cliff.toml"])?.is_empty();
    let source = if tracked {
        git(&["show", &format!("{head}:cliff.toml")])?
    } else {
        TEMPLATE.to_owned()
    };
    let mut doc: DocumentMut = source.parse().context("cliff.toml is not valid TOML")?;
    ensure!(
        doc.get("changelog").and_then(|c| c.get("body")).is_some(),
        "cliff.toml needs a [changelog] body template"
    );
    let mut parsers = String::new();
    for (id, bump) in entries {
        ensure!(
            id.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid commit ID"
        );
        parsers.push_str(&format!(
            "  {{ field = \"id\", pattern = \"^{id}$\", group = \"{}\" }},\n",
            group(*bump)
        ));
    }
    let selection: DocumentMut = format!(
        "[git]\nconventional_commits = true\nfilter_unconventional = false\nsplit_commits = false\n\
         protect_breaking_commits = false\nfilter_commits = false\ntag_pattern = \"^$\"\n\
         sort_commits = \"oldest\"\ncommit_parsers = [\n{parsers}  {{ message = \".*\", skip = true }},\n]\n"
    )
    .parse()?;
    doc["git"] = selection["git"].clone();
    // Keep rendering offline and repeatable.
    doc.remove("remote");
    doc.remove("bump");
    Ok(doc.to_string())
}

fn cliff(args: &[&str], input: Option<&str>) -> Result<String> {
    let mut command = Command::new("git-cliff");
    command
        .args(args)
        .env("NO_COLOR", "1")
        .stdin(if input.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    // Environment overrides would change notes between machines.
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_CLIFF") {
            command.env_remove(key);
        }
    }
    let mut child = command.spawn().map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            anyhow::anyhow!(
                "git-cliff is required to render release notes. Install it with cargo install git-cliff --locked, or set release.changelog: false"
            )
        } else {
            e.into()
        }
    })?;
    if let Some(text) = input {
        child
            .stdin
            .take()
            .context("git-cliff stdin")?
            .write_all(text.as_bytes())?;
    }
    let output = child.wait_with_output()?;
    ensure!(
        output.status.success(),
        "git-cliff failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?)
}

/// Render the notes for `tag` from exactly `entries`, all reachable from
/// `head` and not from `exclude`.
pub fn render(
    tag: &str,
    head: &str,
    exclude: Option<&str>,
    entries: &[(String, Bump)],
) -> Result<String> {
    if entries.is_empty() {
        return Ok(String::new());
    }
    let file = tempfile::Builder::new().suffix(".toml").tempfile()?;
    fs::write(file.path(), config(head, entries)?)?;
    let config = file.path().to_str().context("temporary path")?;
    let range = exclude.map_or_else(|| head.to_owned(), |base| format!("{base}..{head}"));
    let root = git(&["rev-parse", "--show-toplevel"])?;
    let base = ["--repository", &root, "--config", config];
    let context = cliff(
        &[&base[..], &["--tag", tag, "--context", &range]].concat(),
        None,
    )?;
    let mut releases: Vec<Value> =
        serde_json::from_str(&context).context("unexpected git-cliff context")?;
    let rendered: BTreeSet<&str> = releases
        .iter()
        .flat_map(|r| r["commits"].as_array().into_iter().flatten())
        .filter_map(|c| c["id"].as_str())
        .collect();
    let expected: BTreeSet<&str> = entries.iter().map(|(id, _)| id.as_str()).collect();
    ensure!(
        releases.len() == 1 && rendered == expected,
        "git-cliff selected different commits than Versioner. Check .cliffignore and cliff.toml"
    );
    // Tell readers what breaks. Templates see it as commit.extra.breaking.
    for commit in releases[0]["commits"].as_array_mut().into_iter().flatten() {
        let id = commit["id"].as_str().context("missing commit ID")?;
        let mut breaking = policy::breaking_notes(&git(&["show", "-s", "--format=%B", id])?);
        breaking.retain(|text| !text.is_empty());
        if !breaking.is_empty() {
            commit["extra"] = json!({"breaking":breaking});
        }
    }
    let context = serde_json::to_string(&releases)?;
    let notes = cliff(
        &[&base[..], &["--from-context", "-", "--strip", "all"]].concat(),
        Some(&context),
    )?;
    Ok(format!("{}\n", notes.trim()))
}

/// Put the newest section first, below an existing top-level title.
fn insert(current: &str, section: &str) -> String {
    let section = section.trim();
    let contents = match current.split_once('\n') {
        Some((title, rest)) if title.starts_with("# ") => {
            format!("{title}\n\n{section}\n\n{}", rest.trim_start())
        }
        _ if current.trim().is_empty() => format!("# Changelog\n\n{section}"),
        _ if current.starts_with("# ") => format!("{}\n\n{section}", current.trim_end()),
        _ => format!("# Changelog\n\n{section}\n\n{current}"),
    };
    format!("{}\n", contents.trim_end())
}

/// A commit that adds the release section to CHANGELOG.md on a release branch.
pub struct Update {
    previous: String,
    contents: String,
    message: String,
}

impl Update {
    /// Plan the edit against `head`. None when the section is already present.
    pub fn plan(r: &Rules, head: &str, tag: &str, section: &str) -> Result<Option<Self>> {
        if section.trim().is_empty() {
            return Ok(None);
        }
        let current = if git(&["ls-tree", "--name-only", head, FILE])?.is_empty() {
            String::new()
        } else {
            git(&["show", &format!("{head}:{FILE}")])?
        };
        if current.contains(section.trim()) {
            return Ok(None);
        }
        let contents = insert(&current, section);
        let message = cargo_bump::chore_message(
            r,
            &format!("update changelog for {tag}"),
            "Record the release notes rendered by git-cliff.",
        )?;
        Ok(Some(Self {
            previous: current,
            contents,
            message,
        }))
    }

    pub fn commit(self, r: &Rules, branch: &str) -> Result<()> {
        ensure!(current()? == branch, "Release checkout changed");
        clean_tree(false)?;
        let message = github::message(r, branch, &self.message)?;
        let tracked = !git(&["ls-tree", "--name-only", "HEAD", FILE])?.is_empty();
        let now = if tracked {
            git(&["show", &format!("HEAD:{FILE}")])?
        } else {
            String::new()
        };
        ensure!(now == self.previous, "{FILE} changed since review");
        let path = PathBuf::from(git(&["rev-parse", "--show-toplevel"])?).join(FILE);
        ensure!(
            path.symlink_metadata().map_or(true, |m| m.is_file()),
            "Expected a regular {FILE}"
        );
        fs::write(&path, &self.contents)?;
        git(&["add", "--", FILE])?;
        git(&["commit", "-m", &message, "--", FILE])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_section_goes_below_the_title() {
        let one = insert("", "## v0.1.0\n\n- First\n");
        assert_eq!(one, "# Changelog\n\n## v0.1.0\n\n- First\n");
        let two = insert(&one, "## v0.2.0\n\n- Second");
        assert_eq!(
            two,
            "# Changelog\n\n## v0.2.0\n\n- Second\n\n## v0.1.0\n\n- First\n"
        );
        assert_eq!(insert("# Project log", "## v1"), "# Project log\n\n## v1\n");
        assert_eq!(
            insert("Notes\n", "## v1"),
            "# Changelog\n\n## v1\n\nNotes\n"
        );
    }
}
