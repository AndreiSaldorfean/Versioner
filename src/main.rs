mod assets;
mod cargo_bump;
mod changelog;
mod diagnostics;
mod display;
mod gitflow;
mod github;
mod gui;
mod package;
mod policy;
mod readiness;
mod release;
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
#[command(version,about="Manage Git branches, commits, pull requests and releases",
    disable_help_subcommand=false,after_help=display::EXAMPLES)]
struct Cli {
    /// Print machine-readable output
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// List all commands, including automation and maintenance tools
    #[command(hide = true, long_flag = "help-all")]
    Commands,
    /// Check branches, policy and GitHub settings
    #[command(display_order = 7)]
    Doctor,
    /// Preview pushing an annotated release tag and publishing its notes to GitHub
    #[command(hide = true)]
    Publish {
        tag: String,
        /// Check the exact commit from the preview
        #[arg(long)]
        head: Option<String>,
        /// Push the tag and create the GitHub release
        #[arg(long, requires = "head")]
        apply: bool,
    },
    /// Alias for sync without a PR number
    #[command(hide = true)]
    SyncBranches {
        #[arg(long)]
        apply: bool,
    },
    /// Preview standalone files from a release tag. Use --build to run trusted recipes
    #[command(hide = true)]
    Assets(assets::Args),
    /// Start a branch or worktree using this repository’s policy
    #[command(display_order = 2)]
    Start(github::Start),
    /// Show native GitHub links and repair guidance for an ISSUE number
    #[command(hide = true)]
    Links {
        issue: u64,
        /// Create a missing remote link for the current unpublished branch
        #[arg(long)]
        repair: bool,
    },
    /// Validate a Git commit-msg hook file and append the configured reference
    #[command(hide = true)]
    Hook { file: PathBuf },
    /// Validate and commit staged files
    #[command(display_order = 3)]
    Commit {
        /// Commit message. Omit to read a piped message
        #[arg(short, long)]
        message: Option<String>,
        /// Show the validated message and staged files without committing
        #[arg(long)]
        dry_run: bool,
    },
    /// Preview a pull request or push and open it with --apply
    #[command(display_order = 4)]
    Finish {
        /// Push the current branch and open all required PRs, or only --base
        #[arg(long, conflicts_with = "create")]
        apply: bool,
        /// Include all destinations when using --create
        #[arg(long, conflicts_with = "base")]
        all: bool,
        /// Select a single allowed destination
        #[arg(long)]
        base: Option<String>,
        /// Open a PR for an already pushed branch
        #[arg(long)]
        create: bool,
    },
    /// Update base branches or close an issue after a PR merges
    #[command(display_order = 5)]
    Sync(github::Sync),
    /// Check the published release milestone and optionally close it
    #[command(hide = true)]
    CloseMilestone {
        #[arg(long)]
        tag: String,
        #[arg(long)]
        apply: bool,
    },
    /// Open the desktop app to work, release and edit the policy
    #[command(display_order = 8)]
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
    /// Set up versioner.yaml. Add --github for linked issues
    #[command(display_order = 1)]
    Init {
        /// Enable Gitflow with GitHub issues and linked branches
        #[arg(long, conflicts_with = "guided")]
        github: bool,
        /// Choose branch and merge settings interactively
        #[arg(long)]
        guided: bool,
    },
    /// Draft an issue interactively or from flags. Only --create submits
    #[command(hide = true)]
    Ticket(workflow::Ticket),
    /// Show or validate the allowed pull request route
    #[command(hide = true)]
    Route {
        #[arg(long)]
        source: Option<String>,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        method: Option<policy::Method>,
    },
    /// Preview and optionally save workflow settings
    #[command(hide = true)]
    Configure,
    /// Show effective rules
    #[command(hide = true)]
    Policy,
    /// Validate a message from stdin or a file
    #[command(hide = true)]
    Validate {
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long)]
        check_branch: bool,
    },
    /// Check a JSON array of proposed messages from stdin
    #[command(hide = true)]
    Plan,
    /// Check a branch (defaults to current), optionally create and switch
    #[command(hide = true)]
    Branch {
        name: Option<String>,
        #[arg(long, requires = "name")]
        create: bool,
        /// Create a linked GitHub branch before checkout
        #[arg(long, requires = "create")]
        remote: bool,
    },
    /// Validate history and calculate the next local tag
    #[command(hide = true)]
    Preview,
    /// Refresh develop from origin for assessment, or use local HEAD with --current
    #[command(hide = true)]
    Readiness {
        #[arg(long)]
        current: bool,
    },
    /// Approve preparation of a local release branch from reviewed develop
    #[command(hide = true)]
    Prepare {
        /// Create a GitHub branch linked to the release issue (requires github.link_branches)
        #[arg(long)]
        remote: bool,
        #[arg(long)]
        tag: String,
        #[arg(long)]
        head: String,
        #[arg(long)]
        issue: Option<u64>,
    },
    /// Create an annotated release candidate after reviewing the stable tag and HEAD
    #[command(hide = true)]
    Candidate {
        #[arg(long)]
        tag: String,
        #[arg(long)]
        head: String,
        #[arg(long)]
        number: u32,
    },
    /// Prepare a release, open PRs, then tag and publish
    #[command(
        arg_required_else_help = true,
        subcommand_negates_reqs = true,
        args_conflicts_with_subcommands = true,
        override_usage = "versioner release <COMMAND> [OPTIONS]",
        after_help = "Preview each step by default. Add --apply to execute or --interactive for prompts.\nRun start, then pr. Merge on GitHub, then run tag to push and publish.\nAdvanced commands: versioner prepare, candidate, publish. See versioner --help-all.\nFor manual local tagging preview versioner release --tag TAG --head SHA, then add --apply."
    )]
    #[command(display_order = 6)]
    Release {
        #[command(subcommand)]
        step: Option<release::Step>,
        #[arg(long, required = true, hide = true)]
        tag: Option<String>,
        #[arg(long, required = true, hide = true)]
        head: Option<String>,
        /// Create the local tag. Without it, only preview the manual tag
        #[arg(long, hide = true)]
        apply: bool,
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
fn clean_tree(allow_setup: bool) -> Result<()> {
    let status = git(&["status", "--porcelain=v1", "--untracked-files=all"])?;
    let dirty = status
        .lines()
        .filter(|s| !allow_setup || !matches!(*s, "?? versioner.yaml" | "?? AGENTS.md"))
        .collect::<Vec<_>>();
    ensure!(
        dirty.is_empty(),
        "Clean working tree required. Commit or stash these changes first. To start separate work without moving this checkout, use versioner start --worktree with --title or an issue number.\nChanged files\n{}",
        dirty.join("\n")
    );
    Ok(())
}
fn current() -> Result<String> {
    git(&["symbolic-ref", "--quiet", "--short", "HEAD"]).or_else(|_| {
        // A quiet failure means detached. Report anything else, such as running
        // outside a repository, as Git describes it.
        let head = git(&["rev-parse", "--short", "HEAD"])?;
        anyhow::bail!(
            "No branch is checked out (detached HEAD at {head}). Run git switch BRANCH first. To check this commit as is, use versioner preview."
        )
    })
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
    preview_with_main(r, publish, head, &production_ref(r)?)
}
/// The production branch to read release tags from. Fresh clones and CI may
/// only have origin's copy, and a local copy may be behind it.
fn production_ref(r: &Rules) -> Result<String> {
    let main = &r.policy.branch.main;
    let local = format!("refs/heads/{main}");
    let remote = format!("refs/remotes/origin/{main}");
    let exists = |name: &str| git(&["rev-parse", "--verify", "--quiet", name]).is_ok();
    Ok(match (exists(&local), exists(&remote)) {
        (true, true) if git(&["merge-base", "--is-ancestor", &local, &remote]).is_ok() => remote,
        (false, true) => remote,
        (false, false) if r.gitflow() => anyhow::bail!(
            "Branch {main} not found locally or on origin. Release tags are read from it. Run git fetch --tags origin +{local}:{remote}"
        ),
        _ => local,
    })
}
/// The version that follows `version` when its largest change is `bump`.
pub(crate) fn next_version(version: &semver::Version, bump: Bump) -> Result<semver::Version> {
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
    Ok(next)
}
fn preview_with_main(
    r: &Rules,
    publish: Option<(String, String)>,
    head: String,
    main_ref: &str,
) -> Result<Value> {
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
    if r.gitflow() && git(&["rev-parse", "--verify", main_ref]).is_ok() {
        tag_args.extend(["--merged", main_ref]);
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
    let mut selected = vec![];
    let recovered = gitflow::recovered_squash(r, &head)?;
    for id in git(&history)?.lines() {
        if recovered.as_deref() == Some(id) {
            continue;
        }
        let msg = git(&["show", "-s", "--format=%B", id])?;
        let impact = r
            .check(&msg)
            .with_context(|| if r.gitflow() && id==head && git(&["rev-parse","--verify",main_ref]).is_ok_and(|sha|sha==head) {
                format!("invalid commit {id}. If this is a squashed release, verify the original release branch has the same tree, then merge it with git merge --no-ff --no-commit release/NAME and review before committing. Keep the release branch. Do not rewrite history")
            }else{format!("invalid commit {id}")})?;
        bump = bump.max(impact);
        let title = msg.lines().next().unwrap();
        let refs: std::collections::BTreeSet<_> = msg
            .lines()
            .filter_map(|line| line.trim().strip_prefix("Refs #")?.parse::<u64>().ok())
            .collect();
        let mut breaking = policy::breaking_notes(&msg);
        breaking.retain(|note| !note.is_empty());
        commits.push(
            json!({"id":id,"title":title,"type":r.header_type(title),"bump":impact,"issues":refs,"breaking":breaking}),
        );
        if impact != Bump::None {
            selected.push((id.to_owned(), impact));
        }
    }
    let next = next_version(&version, bump)?;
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
    let notes = match &tag {
        Some(t) if release.changelog => changelog::render(
            t,
            &head,
            base.as_deref().or(release.start_after.as_deref()),
            &selected,
        )?,
        _ => String::new(),
    };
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
        clean_tree(false)?;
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
    let next_step = created.then_some("Local tag created. Candidate tags remain local. Review versioner publish TAG before pushing and publishing.");
    Ok(
        json!({"recovered_squash":recovered,"next_step":next_step,"base":base,"start_after":release.start_after,"head":head,"current":version.to_string(),"next":next.to_string(),"tag":tag,"bump":bump,"commits":commits,"changelog":notes,"created":created}),
    )
}

fn run(action: Action, json_output: bool) -> Result<Value> {
    if matches!(action, Action::Commands) {
        return Ok(display::commands());
    }
    let path = PathBuf::from(git(&["rev-parse", "--show-toplevel"])?).join("versioner.yaml");
    if let Action::Init { guided, github } = action {
        let mut template: serde_yaml::Value = serde_yaml::from_str(include_str!("default.yaml"))?;
        let exists = |s: &str| git(&["show-ref", "--verify", "--quiet", s]).is_ok();
        if !exists("refs/heads/main")
            && (exists("refs/heads/master") || current().is_ok_and(|s| s == "master"))
        {
            template["branch"]["main"] = "master".into();
            template["workflow"]["routes"] = serde_yaml::to_value(gitflow::routes("master"))?;
        }
        if let Ok(id) = git(&["rev-parse", "--verify", "HEAD"]) {
            template["release"]["start_after"] = id.into();
        }
        if github {
            template["workflow"]["tickets"] = true.into();
            template["branch"]["format"] = "{type}/{issue}-{description}".into();
            template["github"] = serde_yaml::to_value(github::Settings::default())?;
        }
        let yaml = if guided {
            template["workflow"]["gitflow"] = false.into();
            workflow::setup(serde_yaml::to_string(&template)?)?
        } else {
            serde_yaml::to_string(&template)?
        };
        let yaml = if github {
            yaml
        } else {
            format!(
                "{yaml}\n# Optional GitHub integration. Set workflow.tickets to true and use\n# branch.format: '{{type}}/{{issue}}-{{description}}' before enabling this section.\n# github:\n#   link_branches: true\n#   reference_issue: true\n#   require_milestone: false\n#   close_on: develop_merge\n"
            )
        };
        Rules::parse(&yaml).context("invalid starter policy")?;
        fs::File::create_new(&path)
            .context("cannot create versioner.yaml")?
            .write_all(yaml.as_bytes())?;
        return Ok(
            json!({"created":path,"next":"Review versioner.yaml and commit it through your normal workflow before preparing a release. Run versioner doctor to check setup."}),
        );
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
        Action::Commands | Action::Assets(_) => unreachable!(),
        Action::Publish { tag, head, apply } => github::publish(&r, &tag, head, apply),
        Action::Doctor => diagnostics::doctor(&r),
        Action::SyncBranches { apply } => diagnostics::sync(&r, apply),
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
            if r.gitflow() && (branch == r.policy.branch.main || branch == "develop") {
                gitflow::merge(&r, &branch)?;
                return Ok(json!({"valid":true,"merge":true}));
            }
            check_branch(&r, &branch)?;
            // Read the file itself. A custom hook may leave stdin open.
            let stripped = Command::new("git")
                .args(["stripspace", "--strip-comments"])
                .stdin(fs::File::open(&file).context("cannot read commit message file")?)
                .output()?;
            ensure!(stripped.status.success(), "git stripspace failed");
            let msg = String::from_utf8(stripped.stdout)?;
            let updated = github::message(&r, &branch, &msg)?;
            if updated != msg.trim_end() {
                fs::write(file, format!("{updated}\n"))?;
            }
            Ok(json!({"valid":true}))
        }
        Action::Commit { message, dry_run } => github::commit(&r, message, dry_run),
        Action::Finish {
            base,
            create,
            all: _,
            apply,
        } if r.gitflow() && !create && current()?.starts_with("release/") => release::Step::Pr {
            base,
            description: None,
            mode: release::Mode {
                apply,
                ..Default::default()
            },
        }
        .run(&r, json_output),
        Action::Finish {
            base,
            create,
            all,
            apply,
        } => github::finish(&r, base, create, all, apply),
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
                if r.gitflow() && (name == r.policy.branch.main || name == "develop") {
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
            let mut impacts = Vec::new();
            let mut errors = Vec::new();
            for (i, message) in messages.iter().enumerate() {
                match r.check(message) {
                    Ok(bump) => impacts.push(bump),
                    Err(e) => errors.push(json!({"message":i+1,"reason":e.to_string()})),
                }
            }
            if !errors.is_empty() {
                let summary = errors
                    .iter()
                    .map(|e| {
                        format!(
                            "message {}: {}",
                            e["message"],
                            e["reason"].as_str().unwrap()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                return Ok(json!({"error":summary,"errors":errors}));
            }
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
                    "Set github.link_branches: true and workflow.tickets: true in versioner.yaml"
                );
                let parts = r.branch.captures(&name).context("invalid branch")?;
                return github::Start {
                    issue: Some(parts["issue"].parse()?),
                    kind: Some(parts["type"].to_string()),
                    slug: Some(parts["description"].to_string()),
                    apply: true,
                    ..Default::default()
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
                        gitflow::path(&r.policy.branch.main, &name)?.origin
                    } else {
                        workflow::target(&r)
                    };
                    clean_tree(true)?;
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
                            readiness::switch(
                                &r,
                                &name,
                                base,
                                info["head"].as_str().unwrap(),
                                None,
                            )?;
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
        Action::Prepare {
            tag,
            head,
            issue,
            remote,
        } => readiness::prepare(&r, &tag, &head, issue, remote),
        Action::Preview => preview(&r, None),
        Action::Candidate { tag, head, number } => readiness::candidate(&r, &tag, &head, number),
        Action::Release {
            step: Some(step), ..
        } => step.run(&r, json_output),
        Action::Release {
            tag, head, apply, ..
        } => {
            let (tag, head) = (tag.context("missing tag")?, head.context("missing head")?);
            if apply {
                return preview(&r, Some((tag, head)));
            }
            ensure!(
                current()? == r.policy.branch.main,
                "release from {} only",
                r.policy.branch.main
            );
            let plan = preview(&r, None)?;
            ensure!(
                plan["tag"] == tag.as_str() && plan["head"] == head.as_str(),
                "Preview predicts {} at {}. Review it before tagging.",
                plan["tag"],
                plan["head"]
            );
            let hotfix = r.gitflow() && readiness::is_hotfix(&r, &head)?;
            let mut plan = readiness::assess(&r, plan, hotfix)?;
            plan["next_step"] = json!(format!(
                "Preview only. Run versioner release --tag {tag} --head {head} --apply on {} to create the local tag.",
                r.policy.branch.main
            ));
            Ok(plan)
        }
    }
}
fn output(value: impl std::fmt::Display) {
    if let Err(error) = writeln!(io::stdout().lock(), "{value}") {
        if error.kind() == io::ErrorKind::BrokenPipe {
            return;
        }
        eprintln!("Cannot write output: {error}");
        std::process::exit(1);
    }
}

fn main() {
    let cli = display::parse();
    let preview = matches!(
        &cli.command,
        Action::Preview
            | Action::Readiness { .. }
            | Action::SyncBranches { apply: false }
            | Action::Sync(github::Sync { apply: false, .. })
            | Action::Publish { apply: false, .. }
            | Action::Release {
                step: None,
                apply: false,
                ..
            }
            | Action::CloseMilestone { apply: false, .. }
            | Action::Ticket(workflow::Ticket { create: false, .. })
            | Action::Finish {
                apply: false,
                create: false,
                ..
            }
    );
    let format = display::formatter(&cli.command);
    let result = run(cli.command, cli.json).unwrap_or_else(|e| json!({"error":format!("{e:#}")}));
    let error = result["error"].as_str();
    if cli.json {
        output(&result);
    } else if let Some(message) = error {
        eprintln!("{message}");
    } else {
        let rendered = format(&result);
        if (preview || result["built"] == false)
            && !rendered.lines().any(|l| l.starts_with("Preview only."))
        {
            output(format!("{rendered}\nPreview only."));
        } else {
            output(rendered);
        }
    }
    if error.is_some() {
        std::process::exit(1)
    }
}
