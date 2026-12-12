mod assets;
mod gitflow;
mod github;
mod gui;
mod package;
mod policy;
mod readiness;
mod timeline;
mod workflow;
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use policy::{Bump, Rules, stable};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
    process::Command,
};

#[derive(Parser)]
#[command(version, about = "Apply repository Git rules from versioner.yaml")]
struct Cli {
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Preview standalone files from a release tag. Use --build to run trusted recipes
    Assets(assets::Args),
    /// Plan issue work. Use --apply to create and check out the branch
    Start(github::Start),
    /// Show native GitHub issue links and repair guidance
    Links {
        issue: u64,
        /// Create a missing remote link for the current unpublished branch
        #[arg(long)]
        repair: bool,
    },
    /// Validate a Git commit-msg hook file and append the configured reference
    Hook { file: PathBuf },
    /// Validate and commit only staged changes. Omit -m to read stdin
    Commit {
        #[arg(short, long)]
        message: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Preview a PR for the current branch. Never pushes
    Finish {
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        create: bool,
    },
    /// Evaluate issue closure for a merged GitHub PR
    Sync(github::Sync),
    /// Check the published release milestone and optionally close it
    CloseMilestone {
        #[arg(long)]
        tag: String,
        #[arg(long)]
        apply: bool,
    },
    /// Open the desktop policy editor
    Gui {
        /// Open the release dashboard directly
        #[arg(long)]
        releases: bool,
        /// Open GitHub integration directly
        #[arg(long, conflicts_with = "releases")]
        github: bool,
        /// Open release package settings directly
        #[arg(long, conflicts_with_all = ["releases","github"])]
        package: bool,
    },
    /// Write the starter policy, excluding existing history
    Init {
        #[arg(long)]
        guided: bool,
    },
    /// Draft an issue interactively or from flags. Only --create submits
    Ticket(workflow::Ticket),
    /// Show or validate the allowed pull request route
    Route {
        #[arg(long)]
        source: Option<String>,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        method: Option<policy::Method>,
    },
    /// Preview and optionally save workflow settings
    Configure,
    /// Show effective rules
    Policy,
    /// Validate a message from stdin or a file
    Validate {
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long)]
        check_branch: bool,
    },
    /// Check a JSON array of proposed messages from stdin
    Plan,
    /// Check a branch (defaults to current), optionally create and switch
    Branch {
        name: Option<String>,
        #[arg(long, requires = "name")]
        create: bool,
        /// Create a linked GitHub branch before checkout
        #[arg(long, requires = "create")]
        remote: bool,
    },
    /// Validate history and calculate the next local tag
    Preview,
    /// Assess develop, or the checked-out branch with --current
    Readiness {
        #[arg(long)]
        current: bool,
    },
    /// Approve preparation of a local release branch from reviewed develop
    Prepare {
        #[arg(long)]
        tag: String,
        #[arg(long)]
        head: String,
        #[arg(long)]
        issue: Option<u64>,
    },
    /// Create an annotated release candidate after reviewing the stable tag and HEAD
    Candidate {
        #[arg(long)]
        tag: String,
        #[arg(long)]
        head: String,
        #[arg(long)]
        number: u32,
    },
    /// Create a local annotated tag for a reviewed preview
    Release {
        #[arg(long)]
        tag: String,
        #[arg(long)]
        head: String,
    },
}

fn git(args: &[&str]) -> Result<String> {
    let output = Command::new("git").args(args).output()?;
    ensure!(
        output.status.success(),
        "git {} failed: {}",
        args[0],
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?
        .trim_end_matches('\n')
        .to_owned())
}
fn current() -> Result<String> {
    git(&["symbolic-ref", "--short", "HEAD"])
}
fn check_branch(r: &Rules, name: &str) -> Result<Value> {
    r.check_branch(name)?;
    git(&["check-ref-format", &format!("refs/heads/{name}")])?;
    ensure!(!name.starts_with('-'), "invalid branch");
    workflow::issue(r, name)
}

fn preview(r: &Rules, publish: Option<(String, String)>) -> Result<Value> {
    preview_at(r, publish, git(&["rev-parse", "HEAD"])?)
}
fn preview_at(r: &Rules, publish: Option<(String, String)>, head: String) -> Result<Value> {
    let release = &r.policy.release;
    ensure!(
        git(&["rev-parse", "--is-shallow-repository"])? == "false",
        "fetch full history and tags first"
    );
    let mut version = stable(&release.initial)?;
    let mut base = None;
    // A Gitflow tag points to the main-side merge, which need not be
    // reachable from the independent back-merge into develop.
    let mut tag_args = vec!["tag", "--merged", &head];
    if r.gitflow() && git(&["rev-parse", "--verify", "refs/heads/main"]).is_ok() {
        tag_args.extend(["--merged", "refs/heads/main"]);
    }
    for name in git(&tag_args)?.lines() {
        if let Some(cap) = r.tag.captures(name) {
            let v = stable(&cap["version"])?;
            if base.is_none() || v > version {
                version = v;
                base = Some(format!("refs/tags/{name}"))
            }
        }
    }
    if let Some(id) = &release.start_after {
        ensure!(
            matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "start_after requires a full commit ID"
        );
        git(&["merge-base", "--is-ancestor", id, &head])
            .context("baseline must be an ancestor of HEAD")?;
    }
    let mut history = vec!["rev-list", "--reverse", "--no-merges", &head, "--not"];
    history.extend(base.as_deref());
    history.extend(release.start_after.as_deref());
    let mut bump = Bump::None;
    let mut commits = vec![];
    let mut notes = String::new();
    for id in git(&history)?.lines() {
        let msg = git(&["show", "-s", "--format=%B", id])?;
        let impact = r
            .check(&msg)
            .with_context(|| format!("invalid commit {id}"))?;
        bump = bump.max(impact);
        let title = msg.lines().next().unwrap();
        let refs: std::collections::BTreeSet<_> = msg
            .lines()
            .filter_map(|line| line.trim().strip_prefix("Refs #")?.parse::<u64>().ok())
            .collect();
        commits.push(json!({"id":id,"title":title,"bump":impact,"issues":refs}));
        if release.changelog {
            let links = refs.iter().map(|n| format!(" #{n}")).collect::<String>();
            notes.push_str(&format!("- {title}{links} ({})\n", &id[..8]))
        }
    }
    let mut next = version.clone();
    let inc = |n: u64| n.checked_add(1).context("version overflow");
    match bump {
        Bump::Major => {
            next.major = inc(next.major)?;
            next.minor = 0;
            next.patch = 0
        }
        Bump::Minor => {
            next.minor = inc(next.minor)?;
            next.patch = 0
        }
        Bump::Patch => next.patch = inc(next.patch)?,
        Bump::None => {}
    }
    let tag =
        (bump != Bump::None).then(|| release.tag_format.replace("{version}", &next.to_string()));
    if let Some(t) = &tag {
        ensure!(!t.starts_with('-'), "invalid tag");
        git(&["check-ref-format", &format!("refs/tags/{t}")])?;
        ensure!(
            git(&["tag", "--list", t])?.is_empty(),
            "tag {t} already exists"
        );
    }
    let created = publish.is_some();
    if let Some((expected, id)) = publish {
        ensure!(
            tag.as_ref() == Some(&expected) && id == head,
            "preview again and approve the current tag and HEAD"
        );
        ensure!(
            current()? == r.policy.branch.main,
            "release from {} only",
            r.policy.branch.main
        );
        ensure!(
            git(&["status", "--porcelain"])?.is_empty(),
            "clean working tree required"
        );
        if r.gitflow() {
            gitflow::before_tag(&head)?;
        }
        let hotfix = r.gitflow() && readiness::is_hotfix(r, &head)?;
        readiness::require(&readiness::assess(
            r,
            json!({"head":head,"tag":tag,"bump":bump}),
            hotfix,
        )?)?;
        ensure!(
            git(&["rev-parse", "HEAD"])? == head
                && current()? == r.policy.branch.main
                && git(&["status", "--porcelain"])?.is_empty(),
            "repository changed during checks"
        );
        git(&[
            "tag",
            "-a",
            "-m",
            &format!("Release {expected}\n\n{notes}"),
            &expected,
            &head,
        ])?;
    }
    Ok(
        json!({"base":base,"start_after":release.start_after,"head":head,"current":version.to_string(),"next":next.to_string(),"tag":tag,"bump":bump,"commits":commits,"changelog":notes,"created":created}),
    )
}

fn run(action: Action) -> Result<Value> {
    let path = PathBuf::from(git(&["rev-parse", "--show-toplevel"])?).join("versioner.yaml");
    if let Action::Init { guided } = action {
        let mut template: serde_yaml::Value = serde_yaml::from_str(include_str!("default.yaml"))?;
        if let Ok(id) = git(&["rev-parse", "--verify", "HEAD"]) {
            template["release"]["start_after"] = id.into();
        }
        let yaml = if guided {
            template["workflow"]["gitflow"] = false.into();
            workflow::setup(serde_yaml::to_string(&template)?)?
        } else {
            serde_yaml::to_string(&template)?
        };
        Rules::parse(&yaml).context("invalid starter policy")?;
        fs::File::create_new(&path)
            .context("cannot create versioner.yaml")?
            .write_all(yaml.as_bytes())?;
        return Ok(json!({"created":path}));
    }
    if let Action::Assets(args) = action {
        return args.run();
    }
    let yaml =
        fs::read_to_string(&path).context("cannot read versioner.yaml, try versioner init")?;
    if matches!(action, Action::Configure) {
        return workflow::configure(&path, yaml);
    }
    let r = Rules::parse(&yaml)?;
    match action {
        Action::Assets(_) => unreachable!(),
        Action::Start(args) => args.run(&r),
        Action::Links { issue, repair } => {
            if repair {
                github::repair(&r, issue)
            } else {
                github::links(issue)
            }
        }
        Action::Hook { file } => {
            let branch = current()?;
            if r.gitflow() && matches!(branch.as_str(), "main" | "develop") {
                gitflow::merge(&r, &branch)?;
                return Ok(json!({"valid":true,"merge":true}));
            }
            check_branch(&r, &branch)?;
            let msg = io::read_to_string(io::stdin())?;
            let updated = github::message(&r, &branch, &msg)?;
            if updated != msg.trim_end() {
                fs::OpenOptions::new()
                    .append(true)
                    .open(file)?
                    .write_all(&updated.as_bytes()[msg.trim_end().len()..])?;
            }
            Ok(json!({"valid":true}))
        }
        Action::Commit { message, dry_run } => github::commit(
            &r,
            match message {
                Some(m) => m,
                None => io::read_to_string(io::stdin())?,
            },
            dry_run,
        ),
        Action::Finish { base, create } => github::finish(&r, base, create),
        Action::Sync(args) => args.run(&r),
        Action::CloseMilestone { tag, apply } => github::close_milestone(&r, &tag, apply),
        Action::Gui {
            releases,
            github,
            package,
        } => gui::open(path, yaml, r, releases, github, package),
        Action::Configure | Action::Init { .. } => unreachable!(),
        Action::Ticket(t) => t.run(),
        Action::Route {
            source,
            base,
            method,
        } => workflow::route(
            &r,
            match source {
                Some(s) => s,
                None => current()?,
            },
            base,
            method,
        ),
        Action::Policy => Ok(serde_json::to_value(r.policy)?),
        Action::Validate {
            file,
            check_branch: branch,
        } => {
            let name = if branch {
                let name = current()?;
                if r.gitflow() && matches!(name.as_str(), "main" | "develop") {
                    gitflow::merge(&r, &name)?;
                    return Ok(json!({"valid":true,"merge":true}));
                }
                check_branch(&r, &name)?;
                Some(name)
            } else {
                None
            };
            let msg = match file {
                Some(p) => fs::read_to_string(p)?,
                None => io::read_to_string(io::stdin())?,
            };
            let bump = match name {
                Some(n) => r.check_work(&n, &msg)?,
                None => r.check(&msg)?,
            };
            Ok(json!({"valid":true,"bump":bump}))
        }
        Action::Plan => {
            let messages: Vec<String> = serde_json::from_reader(io::stdin())?;
            let impacts = messages
                .iter()
                .enumerate()
                .map(|(i, m)| r.check(m).with_context(|| format!("message {}", i + 1)))
                .collect::<Result<Vec<_>>>()?;
            Ok(json!({"bumps":impacts,"bump":impacts.iter().max().unwrap_or(&Bump::None)}))
        }
        Action::Branch {
            name,
            create,
            remote,
        } => {
            let name = match name {
                Some(n) => n,
                None => current()?,
            };
            let ticket = check_branch(&r, &name)?;
            if remote {
                ensure!(
                    r.policy.github.as_ref().is_some_and(|g| g.link_branches),
                    "enable GitHub branch linking first"
                );
                let parts = r.branch.captures(&name).context("invalid branch")?;
                return github::Start {
                    issue: parts["issue"].parse()?,
                    kind: Some(parts["type"].to_string()),
                    slug: Some(parts["description"].to_string()),
                    apply: true,
                }
                .run(&r);
            }
            if create {
                ensure!(
                    !r.policy.github.as_ref().is_some_and(|g| g.link_branches)
                        || (r.gitflow() && name.starts_with("release/")),
                    "use versioner start ISSUE --apply to create a linked branch"
                );
                if r.policy.workflow.is_some() {
                    let base = if r.gitflow() {
                        gitflow::path(&name)?.origin
                    } else {
                        workflow::target(&r)
                    };
                    ensure!(
                        git(&["status", "--porcelain"])?.is_empty(),
                        "clean working tree required"
                    );
                    if r.gitflow() {
                        git(&["rev-parse", "--verify", &format!("refs/heads/{base}")])
                            .with_context(|| format!("missing local {base} branch"))?;
                        if name.starts_with("release/") {
                            let expected = &r.branch.captures(&name).unwrap()["description"];
                            let info = readiness::inspect(&r, false)?;
                            readiness::require(&info)?;
                            ensure!(
                                info["next"] == expected,
                                "release must match develop preview (next {})",
                                info["next"]
                            );
                            readiness::switch(&r, &name, base, info["head"].as_str().unwrap())?;
                            return Ok(json!({"branch":name,"created":true,"ticket":ticket}));
                        }
                    }
                    git(&["switch", "-c", &name, &format!("refs/heads/{base}")])?;
                } else {
                    git(&["switch", "-c", &name])?;
                }
            }
            Ok(json!({"branch":name,"created":create,"ticket":ticket}))
        }
        Action::Readiness { current } => readiness::inspect(&r, current),
        Action::Prepare { tag, head, issue } => readiness::prepare(&r, &tag, &head, issue),
        Action::Preview => preview(&r, None),
        Action::Candidate { tag, head, number } => readiness::candidate(&r, &tag, &head, number),
        Action::Release { tag, head } => preview(&r, Some((tag, head))),
    }
}
fn main() {
    let cli = Cli::parse();
    match run(cli.command) {
        Ok(v) if cli.json => println!("{v}"),
        Ok(v) => println!("{v:#}"),
        Err(e) => {
            if cli.json {
                println!("{}", json!({"error":format!("{e:#}")}))
            } else {
                eprintln!("{e:#}")
            }
            std::process::exit(1)
        }
    }
}
