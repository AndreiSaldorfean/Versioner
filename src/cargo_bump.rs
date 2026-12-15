//! Change only the root package's version tokens, without running Cargo or
//! resolving dependencies from the network.
use super::*;
use toml_edit::{Document, Item};

pub struct Update {
    pub old: String,
    files: Vec<(&'static str, String, String)>,
    message: String,
}

fn replace(raw: &str, item: &Item, next: &str) -> Result<String> {
    let mut output = raw.to_owned();
    output.replace_range(
        item.span().context("missing version token")?,
        &format!("\"{next}\""),
    );
    Ok(output)
}

/// A policy-valid, non-bumping chore message for an automatic release commit.
pub(crate) fn chore_message(r: &Rules, subject: &str, body: &str) -> Result<String> {
    let c = &r.policy.commit;
    let mut message = c
        .format
        .replace("{type}", "chore")
        .replace("{scope}", c.scopes.first().map_or("", String::as_str))
        .replace("{subject}", subject);
    if matches!(c.body, policy::Body::Required) {
        message.push_str(&format!("\n\n{body}"));
    }
    ensure!(
        r.check(&message)
            .context("Policy rejects the automatic release commit. Make it manually instead")?
            == Bump::None,
        "Automatic release commits need a non-bumping chore type"
    );
    Ok(message)
}

impl Update {
    pub fn plan(r: &Rules, head: &str, next: &str) -> Result<Self> {
        let raw = git(&["show", &format!("{head}:Cargo.toml")])
            .context("Expected a tracked root Cargo.toml")?;
        let doc = Document::parse(raw.as_str())?;
        ensure!(
            doc.get("workspace").is_none(),
            "Update workspace versions manually and omit --bump-cargo"
        );
        let package = doc.get("package").context("Missing root package")?;
        let name = package
            .get("name")
            .and_then(Item::as_str)
            .context("Missing package name")?;
        let version = package.get("version").context("Expected package.version")?;
        let old = version
            .as_str()
            .context("Expected a literal package.version")?
            .to_owned();
        ensure!(
            semver::Version::parse(&old)? <= stable(next)?,
            "Refusing to downgrade Cargo version {old} to {next}"
        );
        let mut files = vec![];
        if old != next {
            files.push(("Cargo.toml", raw.clone(), replace(&raw, version, next)?));
            if !git(&["ls-tree", "--name-only", head, "Cargo.lock"])?.is_empty() {
                let lock = git(&["show", &format!("{head}:Cargo.lock")])?;
                let parsed = Document::parse(lock.as_str())?;
                let mut entries = parsed
                    .get("package")
                    .and_then(Item::as_array_of_tables)
                    .context("Unsupported Cargo.lock")?
                    .iter()
                    .filter(|p| {
                        p.get("source").is_none()
                            && p.get("name").and_then(Item::as_str) == Some(name)
                    });
                let entry = entries
                    .next()
                    .context("Missing root package in Cargo.lock")?;
                let token = entry.get("version").context("Missing Cargo.lock version")?;
                ensure!(
                    entries.next().is_none() && token.as_str() == Some(&old),
                    "Refresh Cargo.lock before releasing"
                );
                files.push(("Cargo.lock", lock.clone(), replace(&lock, token, next)?));
            }
        }
        let message = if files.is_empty() {
            String::new()
        } else {
            chore_message(
                r,
                &format!("bump version to {next}"),
                "Align the Cargo package with the release tag.",
            )?
        };
        Ok(Self {
            old,
            files,
            message,
        })
    }
    pub fn paths(&self) -> Vec<&str> {
        self.files.iter().map(|f| f.0).collect()
    }
    pub fn commit(self, r: &Rules, branch: &str, head: &str) -> Result<()> {
        if self.files.is_empty() {
            return Ok(());
        }
        ensure!(
            current()? == branch && git(&["rev-parse", "HEAD"])? == head,
            "Release checkout changed"
        );
        clean_tree(false)?;
        let message = github::message(r, branch, &self.message)?;
        let root = std::path::PathBuf::from(git(&["rev-parse", "--show-toplevel"])?);
        let mut edits = vec![];
        for (name, old, new) in &self.files {
            let path = root.join(name);
            ensure!(
                path.symlink_metadata()?.is_file(),
                "Expected a regular {name}"
            );
            let contents = fs::read_to_string(&path)?;
            ensure!(
                contents.trim_end_matches('\n') == old,
                "Unexpected {name} contents"
            );
            edits.push((path, format!("{new}{}", &contents[old.len()..])));
        }
        for (path, contents) in edits {
            fs::write(path, contents)?;
        }
        let mut args = vec!["commit", "--only", "-m", &message, "--"];
        args.extend(self.paths());
        git(&args)?;
        Ok(())
    }
}
