use super::*;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub build: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub check: Vec<String>,
}

fn argv(line: &str) -> Result<Vec<String>> {
    let args = shlex::split(line).context("Unclosed quote in asset command")?;
    ensure!(
        args.first().is_some_and(|s| !s.is_empty()) && !line.contains(['\n', '\0']),
        "Enter one asset command per row"
    );
    Ok(args)
}

impl Recipe {
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.files.is_empty(), "Add at least one standalone file");
        let mut names = std::collections::HashSet::new();
        for path in &self.files {
            package::safe(path)?;
            let name = path.rsplit('/').next().unwrap();
            ensure!(
                !name.starts_with('-') && names.insert(name.to_lowercase()),
                "Invalid or duplicate asset filename: {name}"
            );
        }
        for line in self.build.iter().chain(&self.check) {
            argv(line)?;
        }
        Ok(())
    }

    fn commands(&self, version: &str) -> Result<Vec<(&'static str, Vec<String>)>> {
        let mut steps = Vec::new();
        for (stage, lines) in [("build", &self.build), ("check", &self.check)] {
            for line in lines {
                let args = argv(line)?
                    .into_iter()
                    .map(|arg| arg.replace("{version}", version))
                    .collect();
                steps.push((stage, args));
            }
        }
        Ok(steps)
    }
}

#[derive(clap::Args)]
pub struct Args {
    #[arg(long)]
    tag: String,
    /// Execute repository commands with your account's permissions
    #[arg(long, requires_all=["head","output"])]
    build: bool,
    /// Full commit ID from the preview
    #[arg(long, requires = "build")]
    head: Option<String>,
    /// New directory for validated files
    #[arg(long, requires = "build")]
    output: Option<PathBuf>,
}

fn execute(cmd: &mut Command, stage: &str) -> Result<()> {
    let result = cmd
        .stdin(std::process::Stdio::null())
        .output()
        .with_context(|| format!("Cannot run {stage}: {:?}", cmd.get_program()))?;
    ensure!(
        result.status.success(),
        "{stage} failed ({:?}): {}{}",
        cmd.get_program(),
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

impl Args {
    pub fn run(self) -> Result<Value> {
        let tag = self.tag;
        let reference = format!("refs/tags/{tag}");
        git(&["check-ref-format", &reference])?;
        let head = git(&["rev-parse", "--verify", &format!("{reference}^{{commit}}")])?;
        let rules = Rules::parse(&git(&["show", &format!("{head}:versioner.yaml")])?)?;
        let cap = rules
            .tag
            .captures(&tag)
            .context("Expected a stable release tag")?;
        let version = stable(&cap["version"])?.to_string();
        let recipe = rules
            .policy
            .release
            .assets
            .context("No release.assets recipe at this tag")?;
        let steps = recipe.commands(&version)?;
        let mut report = json!({"tag":tag,"head":head,"version":version,"steps":steps,"files":recipe.files,"built":false});
        if !self.build {
            return Ok(report);
        }
        ensure!(
            self.head.as_ref() == Some(&head),
            "Tag changed. Review the current commit first."
        );
        let out = std::env::current_dir()?.join(self.output.context("Specify --output")?);
        ensure!(!out.try_exists()?, "Select a new output directory");
        let tmp = checkout(&head)?;
        recipe.execute(tmp.path(), &version)?;
        let dir = tmp.path();
        let mut outputs = Vec::new();
        for path in recipe.paths(dir)? {
            let dest = out.join(path.file_name().unwrap());
            outputs.push((path, dest));
        }
        fs::create_dir(&out)?;
        let mut copied = Vec::new();
        for (src, dest) in outputs {
            if let Err(err) = fs::copy(src, &dest) {
                let _ = fs::remove_file(dest);
                for path in copied {
                    let _ = fs::remove_file(path);
                }
                let _ = fs::remove_dir(&out);
                return Err(err.into());
            }
            copied.push(dest);
        }
        report["built"] = json!(true);
        report["outputs"] = json!(copied);
        Ok(report)
    }
}

fn regular_file(dir: &Path, file: &str) -> Result<PathBuf> {
    let mut path = dir.to_owned();
    for part in file.split('/') {
        path.push(part);
        ensure!(
            !path
                .symlink_metadata()
                .with_context(|| format!("Missing asset {file}"))?
                .is_symlink(),
            "Asset links are unsupported: {file}"
        );
    }
    ensure!(
        path.is_file() && path.metadata()?.len() > 0,
        "Expected a non-empty file: {file}"
    );
    Ok(path)
}

pub(crate) fn checkout(head: &str) -> Result<tempfile::TempDir> {
    let root = git(&["rev-parse", "--show-toplevel"])?;
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    execute(
        Command::new("git")
            .args([
                "clone",
                "--quiet",
                "--no-local",
                "--no-checkout",
                "--",
                &root,
            ])
            .arg(dir),
        "clone",
    )?;
    execute(
        Command::new("git")
            .current_dir(dir)
            .args(["checkout", "--quiet", "--detach", head]),
        "checkout",
    )?;
    Ok(tmp)
}

impl Recipe {
    pub(crate) fn execute(&self, dir: &Path, version: &str) -> Result<()> {
        for (stage, args) in self.commands(version)? {
            execute(
                Command::new(&args[0]).args(&args[1..]).current_dir(dir),
                stage,
            )?;
        }
        Ok(())
    }
    pub(crate) fn paths(&self, dir: &Path) -> Result<Vec<PathBuf>> {
        self.files.iter().map(|f| regular_file(dir, f)).collect()
    }
}
