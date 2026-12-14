use super::*;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub name: String,
    pub paths: Vec<String>,
}

pub(crate) fn safe(path: &str) -> Result<()> {
    ensure!(
        !path.contains(['\\', ':'])
            && !path.chars().any(char::is_control)
            && path
                .split('/')
                .all(|part| !matches!(part, "" | "." | "..") && !part.eq_ignore_ascii_case(".git")),
        "Use repository-relative paths such as docs or dist/setup.exe"
    );
    Ok(())
}

impl Package {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.name.contains("{version}")
                && self
                    .name
                    .replace("{version}", "")
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)),
            "Use letters, numbers, dots, - or _ and include {{version}} in the ZIP name"
        );
        ensure!(
            !self.paths.is_empty(),
            "Add a file or folder to the package"
        );
        for path in &self.paths {
            safe(path)?;
        }
        Ok(())
    }
}

#[derive(PartialEq)]
pub struct Plan {
    pub files: BTreeMap<String, u64>,
    pub output: PathBuf,
    pub head: String,
    pub tag: Option<String>,
    root: PathBuf,
}

fn collect(root: &Path, path: &str, files: &mut BTreeMap<String, u64>) -> Result<()> {
    safe(path)?;
    let mut full = root.to_owned();
    for part in path.split('/') {
        full.push(part);
        ensure!(
            !full
                .symlink_metadata()
                .with_context(|| format!("Cannot read {path}"))?
                .is_symlink(),
            "Links are unsupported: {path}"
        );
    }
    let meta = full.metadata()?;
    if meta.is_dir() {
        let mut entries = fs::read_dir(full)?.peekable();
        ensure!(entries.peek().is_some(), "Empty folder: {path}");
        for entry in entries {
            let name = entry?
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("Use UTF-8 filenames"))?;
            collect(root, &format!("{path}/{name}"), files)?;
        }
    } else {
        ensure!(meta.is_file(), "Expected a regular file: {path}");
        files.insert(path.to_owned(), meta.len());
    }
    Ok(())
}

pub fn inspect(yaml: &str, destination: &Path) -> Result<Plan> {
    let rules = Rules::parse(yaml)?;
    let pkg = rules
        .policy
        .release
        .package
        .as_ref()
        .context("Enable packaging first")?;
    let root = PathBuf::from(git(&["rev-parse", "--show-toplevel"])?);
    let head = git(&["rev-parse", "HEAD"])?;
    let mut versions = Vec::new();
    for tag in git(&["tag", "--points-at", &head])?.lines() {
        if let Some(cap) = rules.tag.captures(tag) {
            versions.push((stable(&cap["version"])?, tag.to_owned()));
        }
    }
    let latest = versions.into_iter().max();
    let version = latest
        .as_ref()
        .map(|(v, _)| v.to_string())
        .unwrap_or_else(|| "{version}".into());
    plan_at(
        pkg,
        root,
        destination,
        &version,
        head,
        latest.map(|(_, tag)| tag),
    )
}

pub(crate) fn plan_at(
    pkg: &Package,
    root: PathBuf,
    destination: &Path,
    version: &str,
    head: String,
    tag: Option<String>,
) -> Result<Plan> {
    let output = destination.join(format!("{}.zip", pkg.name.replace("{version}", version)));
    let mut files = BTreeMap::new();
    for path in &pkg.paths {
        collect(&root, path, &mut files)?;
    }
    Ok(Plan {
        files,
        output,
        head,
        tag,
        root,
    })
}

pub fn build(yaml: &str, plan: &Plan) -> Result<String> {
    ensure!(plan.tag.is_some(), "Check out a tagged release first");
    let dir = plan.output.parent().context("Missing output folder")?;
    ensure!(
        dir.is_absolute() && dir.is_dir(),
        "Choose an existing absolute output folder"
    );
    ensure!(
        inspect(yaml, dir)? == *plan,
        "Package changed. Preview again."
    );
    ensure!(
        git(&["status", "--porcelain", "--untracked-files=no"])?.is_empty(),
        "Commit or restore tracked changes first"
    );
    let saved = Rules::parse(&fs::read_to_string(plan.root.join("versioner.yaml"))?)?;
    ensure!(
        serde_yaml::to_string(&saved.policy)? == yaml,
        "Save and commit the reviewed policy first"
    );
    write_zip(plan)?;
    Ok(format!("Created {}", plan.output.display()))
}

pub(crate) fn write_zip(plan: &Plan) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(plan.output.parent().unwrap())?;
    let mut zip = zip::ZipWriter::new(tmp.as_file_mut());
    for (name, size) in &plan.files {
        let mut file = fs::File::open(plan.root.join(name))?;
        let mut options =
            zip::write::SimpleFileOptions::default().large_file(*size >= u32::MAX as u64);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if file.metadata()?.permissions().mode() & 0o111 != 0 {
                options = options.unix_permissions(0o755);
            }
        }
        zip.start_file(name, options)?;
        ensure!(
            io::copy(&mut file, &mut zip)? == *size,
            "File size changed: {name}"
        );
    }
    zip.finish()?.sync_all()?;
    tmp.persist_noclobber(&plan.output)
        .context("Cannot save ZIP. Choose a new name or folder if it already exists")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn package_rules() -> Result<()> {
        let mut policy = Rules::parse(include_str!("default.yaml"))?.policy;
        policy.release.package = Some(Package {
            name: "app-{version}".into(),
            paths: vec!["dist/app.zip".into()],
        });
        let yaml = serde_yaml::to_string(&policy)?;
        Rules::parse(&yaml)?;
        for path in [
            "../secret",
            ".git/config",
            "folder/.git",
            "/absolute",
            "C:\\bad",
            "./file",
            "",
        ] {
            assert!(safe(path).is_err());
        }
        assert!(Rules::parse(&yaml.replace("app-{version}", "../{version}")).is_err());
        Ok(())
    }

    #[test]
    fn zip_selected_files_only() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::create_dir(root.join("docs"))?;
        fs::write(root.join("docs/guide.txt"), "hello")?;
        fs::write(root.join("app.zip"), [0, 255, 1])?;
        fs::write(root.join("private"), "skip")?;
        let mut files = BTreeMap::new();
        for path in ["docs", "docs/guide.txt", "app.zip"] {
            collect(root, path, &mut files)?;
        }
        assert!(collect(root, "missing", &mut files).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("docs"), root.join("link"))?;
            assert!(collect(root, "link/guide.txt", &mut files).is_err());
        }
        let plan = Plan {
            files,
            root: root.to_owned(),
            output: root.join("test.zip"),
            head: String::new(),
            tag: None,
        };
        write_zip(&plan)?;
        assert!(write_zip(&plan).is_err());
        let mut zip = zip::ZipArchive::new(fs::File::open(&plan.output)?)?;
        assert_eq!(zip.len(), 2);
        assert_eq!(io::read_to_string(zip.by_name("docs/guide.txt")?)?, "hello");
        let mut bytes = Vec::new();
        io::copy(&mut zip.by_name("app.zip")?, &mut bytes)?;
        assert_eq!(bytes, [0, 255, 1]);
        Ok(())
    }
}
