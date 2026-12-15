//! Guided Gitflow releases. Preview unless explicitly approved.
use super::*;
use std::{collections::BTreeMap, io::IsTerminal};
use workflow::gh;

#[derive(clap::Args, Default)]
pub struct Mode {
    /// Perform this step without prompting, including push and publication at tag time
    #[arg(long, conflicts_with = "interactive")]
    pub apply: bool,
    /// Prompt before each action in a terminal
    #[arg(long)]
    pub interactive: bool,
}

#[derive(Subcommand)]
pub enum Step {
    /// Review develop, create a release issue and check out its linked branch
    Start {
        #[command(flatten)]
        mode: Mode,
        /// Commit the new root package version in Cargo.toml and tracked Cargo.lock
        #[arg(long)]
        bump_cargo: bool,
        #[arg(short, long)]
        description: Option<String>,
        /// Separate tracking milestone when issue policy requires one
        #[arg(long)]
        milestone: Option<u64>,
    },
    /// Review the release branch and open the required pull requests
    Pr {
        /// Limit the release to one required PR destination
        #[arg(long)]
        base: Option<String>,
        #[command(flatten)]
        mode: Mode,
        #[arg(short, long)]
        description: Option<String>,
    },
    /// Tag a merged release PR and publish its GitHub Release
    Tag {
        #[command(flatten)]
        mode: Mode,
        /// Trust the tagged asset build and check commands with --apply
        #[arg(long, requires = "apply")]
        allow_build: bool,
    },
}

struct Flow<'a> {
    r: &'a Rules,
    repo: String,
    main: String,
    develop: String,
    interactive: bool,
    apply: bool,
    allow_build: bool,
    remote: bool,
}

fn pages(endpoint: &str) -> Result<Vec<Value>> {
    let mut items = Vec::new();
    for page in readiness::pages(endpoint)? {
        let Value::Array(values) = page else {
            anyhow::bail!("Expected a list from GitHub")
        };
        items.extend(values);
    }
    Ok(items)
}

fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key]
        .as_str()
        .with_context(|| format!("Missing {key} in release data"))
}

/// Notes for every previewed change since the last release, rendered by
/// git-cliff. Some may already be on production through an untagged hotfix.
fn notes(r: &Rules, preview: &Value) -> Result<String> {
    if !r.policy.release.changelog {
        return Ok(String::new());
    }
    let commits = preview["commits"].as_array().context("missing changes")?;
    let mut selected = vec![];
    for c in commits {
        let bump: Bump = serde_json::from_value(c["bump"].clone())?;
        if bump != Bump::None {
            selected.push((text(c, "id")?.to_owned(), bump));
        }
    }
    crate::changelog::render(
        text(preview, "tag")?,
        text(preview, "head")?,
        preview["base"].as_str(),
        &selected,
    )
}

fn description(input: Option<&str>) -> Result<String> {
    let s = input.unwrap_or_default().trim();
    ensure!(
        !s.contains(['\n', '\r']) && s.chars().count() <= 500,
        "Provide a one-line description of up to 500 characters"
    );
    Ok(if s.is_empty() {
        String::new()
    } else {
        format!("{s}\n\n")
    })
}

impl Step {
    pub fn run(self, r: &Rules, json_output: bool) -> Result<Value> {
        ensure!(r.gitflow(), "Guided releases require Gitflow");
        let mode = match &self {
            Self::Start { mode, .. } | Self::Pr { mode, .. } | Self::Tag { mode, .. } => mode,
        };
        let interactive = mode.interactive;
        ensure!(
            !interactive
                || (!json_output && io::stdin().is_terminal() && io::stdout().is_terminal()),
            "--interactive requires a terminal without --json. Use --apply for automation."
        );
        let apply = mode.apply;
        let preview = !interactive && !apply;
        let allow_build = matches!(
            self,
            Self::Tag {
                allow_build: true,
                ..
            }
        );
        let command = match self {
            Self::Start { .. } => "start",
            Self::Pr { .. } => "pr",
            Self::Tag { .. } => "tag",
        };
        let remote = git(&["remote"])?.lines().any(|name| name == "origin");
        let repo = if r.tickets()
            || matches!(self, Self::Tag { .. })
            || (!preview && matches!(self, Self::Pr { .. }))
        {
            let repo=github::repo().context("GitHub PRs and publication require gh auth login and a matching origin. For local tagging use versioner preview and versioner release --tag TAG --head SHA.")?;
            text(&repo, "nameWithOwner")?.to_owned()
        } else if remote {
            "origin".into()
        } else {
            "Local repository".into()
        };
        let main = &r.policy.branch.main;
        let refs = if remote {
            git(&[
                "fetch",
                "--atomic",
                "--no-write-fetch-head",
                "--tags",
                "origin",
                &format!("+refs/heads/{main}:refs/remotes/origin/{main}"),
                "+refs/heads/develop:refs/remotes/origin/develop",
            ])?;
            "refs/remotes/origin"
        } else {
            "refs/heads"
        };
        let flow = Flow {
            r,
            repo,
            main: git(&["rev-parse", "--verify", &format!("{refs}/{main}")])?,
            develop: git(&["rev-parse", "--verify", &format!("{refs}/develop")])?,
            interactive,
            apply,
            allow_build,
            remote,
        };
        let mut result = match self {
            Self::Start {
                description,
                milestone,
                bump_cargo,
                ..
            } => flow.start(description.as_deref(), milestone, bump_cargo),
            Self::Pr {
                description, base, ..
            } => flow.pr(description.as_deref(), base),
            Self::Tag { .. } => flow.tag(),
        }?;
        result["preview"] = json!(preview);
        if preview {
            let hint = if result.get("head").is_some() {
                format!(
                    " Run versioner release {command} with the same options and --apply to proceed."
                )
            } else {
                String::new()
            };
            result["summary"] = json!(format!(
                "{}\nPreview only. Nothing created or published.{hint}",
                text(&result, "summary")?
            ));
        }
        Ok(result)
    }
}

impl Flow<'_> {
    fn approve(&self, prompt: &str) -> Result<bool> {
        if self.interactive {
            workflow::yes(prompt)
        } else {
            Ok(self.apply)
        }
    }
    fn confirm(&self, plan: &Value, action: &str) -> Result<bool> {
        if self.interactive {
            eprintln!(
                "{}\n{}\n{}",
                self.repo,
                text(plan, "summary")?,
                text(plan, "head")?
            );
        }
        self.approve(&format!("{action}? [y/N]"))
    }

    fn preview(&self, head: &str) -> Result<Value> {
        diagnostics::policy_at(self.r, head, "release source")?;
        let p = preview_with_main(self.r, None, head.into(), &self.main)?;
        ensure!(p["tag"].is_string(), "No version bump pending");
        Ok(p)
    }

    fn start(&self, desc: Option<&str>, milestone: Option<u64>, bump_cargo: bool) -> Result<Value> {
        let r = self.r;
        let (pending, deferred) = pending_merge(r, &self.main)?;
        if let Some(pending) = pending {
            anyhow::bail!("{}", text(&pending, "message")?);
        }
        let linked = r.policy.github.as_ref().is_some_and(|g| g.link_branches);
        ensure!(
            r.tickets() || milestone.is_none(),
            "Tickets are disabled. Omit --milestone."
        );
        ensure!(
            !r.policy
                .github
                .as_ref()
                .is_some_and(|g| g.require_milestone)
                || milestone.is_some(),
            "Provide --milestone NUMBER for the release tracking issue"
        );
        ensure!(
            milestone.is_none() || milestone != r.policy.release.milestone,
            "Keep the tracking issue outside the release milestone"
        );
        let p = self.preview(&self.develop)?;
        // A deferred hotfix is already on production but still needs a release.
        ensure!(
            deferred
                || !git(&[
                    "rev-list",
                    "--no-merges",
                    &self.develop,
                    "--not",
                    &self.main
                ])?
                .is_empty(),
            "No changes ahead of production. Check versioner release tag for a pending release."
        );
        let tag = text(&p, "tag")?;
        let from = r
            .policy
            .release
            .tag_format
            .replace("{version}", text(&p, "current")?);
        let title = format!("[RELEASE] From {from} to {tag}");
        let body = format!(
            "## Goal\n{}Release {tag} from develop.\n\n## Acceptance criteria\n- [ ] Merge the reviewed release and tag {tag}.\n\n{}",
            description(desc)?,
            notes(r, &p)?
        );
        let mut plan = json!({"commits":p["commits"],"bump":p["bump"],"current":p["current"],"next":p["next"],"milestone":milestone,"tag":tag,"head":self.develop,"title":title,"body":body,"created":false,
            "summary":format!("{title}\n\n{body}")});
        let issues = if r.tickets() {
            pages("issues?state=open&per_page=100")?
        } else {
            let branch = format!("release/{}", text(&p, "next")?);
            let body = format!("{}{}", description(desc)?, notes(r, &p)?);
            plan["branch"] = json!(branch);
            plan["issue"] = Value::Null;
            plan["title"] = json!(format!("Release {tag}"));
            plan["body"] = json!(body);
            plan["summary"] = json!(format!("{from} → {tag} · {branch}\n\n{body}"));
            vec![]
        };
        let mut existing = issues
            .iter()
            .filter(|i| i["title"] == title && i.get("pull_request").is_none());
        let prior = existing.next();
        ensure!(
            existing.next().is_none(),
            "Multiple matching release issues. Resolve duplicates first."
        );
        if let Some(issue) = prior {
            ensure!(
                issue["milestone"]["number"].as_u64() == milestone,
                "Existing release ticket has a different milestone"
            );
            ensure!(
                text(issue, "body")?.replace("\r\n", "\n").trim() == body.trim(),
                "Existing release issue differs. Review its description and changelog before retrying."
            );
            plan["summary"] = json!(format!(
                "Reuse issue #{}\n{title}\n\n{body}",
                issue["number"]
            ));
        }
        if let Some(number) = milestone {
            plan["summary"] = json!(format!(
                "{}\nTracking milestone #{number}",
                text(&plan, "summary")?
            ));
        }
        let next = text(&p, "next")?;
        let local = git(&[
            "for-each-ref",
            "--format=%(refname:strip=2)",
            "refs/heads/release/",
        ])?;
        let remote = if self.remote {
            git(&["ls-remote", "--heads", "origin", "refs/heads/release/*"])?
        } else {
            String::new()
        };
        for name in local.lines().chain(
            remote
                .lines()
                .filter_map(|line| line.split_once("\trefs/heads/").map(|(_, name)| name)),
        ) {
            ensure!(
                r.branch
                    .captures(name)
                    .is_none_or(|cap| &cap["description"] != next),
                "Release branch {name} already exists. Review it with versioner release pr from that branch, or check versioner release tag if merged."
            );
        }
        let approval = format!(
            "Develop {} is the starting commit. At tag time, review and approve the new merge commit on {}.",
            self.develop, r.policy.branch.main
        );
        let mut instructions = approval.clone();
        let bump = if bump_cargo {
            let update = crate::cargo_bump::Update::plan(r, &self.develop, next)?;
            if update.paths().is_empty() {
                instructions.push_str("\nCargo version is already current.");
            } else {
                instructions.push_str(&format!(
                    "\nCommit Cargo version {} → {next} in {} on the release branch.",
                    update.old,
                    update.paths().join(", ")
                ));
            }
            plan["cargo"] = json!({"from":update.old,"to":next,"files":update.paths()});
            Some(update)
        } else {
            if !git(&["ls-tree", "--name-only", &self.develop, "Cargo.toml"])?.is_empty() {
                instructions.push_str("\nAdd --bump-cargo to commit the root package version.");
            }
            None
        };
        let record = crate::changelog::Update::plan(r, &self.develop, tag, &notes(r, &p)?)?;
        if record.is_some() {
            instructions
                .push_str("\nCommit the git-cliff notes to CHANGELOG.md on the release branch.");
            plan["changelog_file"] = json!("CHANGELOG.md");
        }
        plan["summary"] = json!(format!("{}\n{instructions}", text(&plan, "summary")?));
        if let Ok(local) = git(&["rev-parse", "--verify", "refs/heads/develop"]) {
            git(&["merge-base", "--is-ancestor", &local, &self.develop]).context(
                "Local develop has unpublished or divergent work. Reconcile it before releasing.",
            )?;
        }
        if !self.confirm(
            &plan,
            if r.tickets() {
                "Fast-forward local bases, use this ticket and create the release branch"
            } else {
                "Refresh local bases and prepare this release branch without a ticket"
            },
        )? {
            return Ok(plan);
        }
        clean_tree(true)?;
        if self.remote {
            diagnostics::refresh_base(&r.policy.branch.main)?;
            diagnostics::refresh_base("develop")?;
        }
        ensure!(
            git(&["rev-parse", &format!("refs/heads/{}", r.policy.branch.main)])? == self.main,
            "Local production branch differs from the reviewed remote"
        );
        let check = readiness::inspect(r, false)?;
        readiness::require(&check)?;
        ensure!(
            check["head"] == self.develop && check["tag"] == tag,
            "Develop changed. Review the release again."
        );
        let issue = if !r.tickets() {
            None
        } else {
            Some(match prior {
                Some(i) => i["number"].as_u64().context("missing issue number")?,
                None => {
                    let title_arg = format!("title={title}");
                    let body_arg = format!("body={body}");
                    let mut args = vec![
                        "api",
                        "repos/{owner}/{repo}/issues",
                        "-f",
                        &title_arg,
                        "-f",
                        &body_arg,
                    ];
                    let field;
                    if let Some(number) = milestone {
                        field = format!("milestone={number}");
                        args.extend(["-F", &field]);
                    }
                    let created: Value = serde_json::from_str(&gh(&args)?)?;
                    created["number"]
                        .as_u64()
                        .context("GitHub did not return an issue number")?
                }
            })
        };
        let result =
            readiness::prepare(r, tag, &self.develop, issue, linked).with_context(|| {
                issue.map_or_else(
                    || "Check the release branch before retrying".into(),
                    |id| format!("Release ticket #{id} exists. Check its links before retrying"),
                )
            })?;
        let branch = text(&result, "branch")?;
        if issue.is_none()
            && let Some(desc) = desc
        {
            git(&[
                "config",
                "--local",
                &format!("branch.{branch}.description"),
                desc,
            ])?;
        }
        if let Some(update) = bump {
            update.commit(r,branch,&self.develop).context("Release branch created. Review git status and complete the Cargo bump before opening PRs")?;
            plan["branch_head"] = json!(git(&["rev-parse", "HEAD"])?);
        }
        if let Some(update) = record {
            update.commit(r, branch).context(
                "Release branch created. Review git status and commit CHANGELOG.md before opening PRs",
            )?;
            plan["branch_head"] = json!(git(&["rev-parse", "HEAD"])?);
        }
        let prefix = issue
            .map(|id| format!("Ticket #{id} · "))
            .unwrap_or_default();
        plan["issue"] = json!(issue);
        plan["branch"] = json!(branch);
        plan["created"] = json!(true);
        plan["summary"] = json!(format!(
            "{prefix}{branch}\n{approval}\nRun versioner release pr when ready."
        ));
        if let Some(head) = plan["branch_head"].as_str() {
            plan["summary"] = json!(format!(
                "Release branch prepared for {next} at {head}\n{}",
                text(&plan, "summary")?
            ));
        }
        Ok(plan)
    }

    fn pr(&self, desc: Option<&str>, selected: Option<String>) -> Result<Value> {
        let r = self.r;
        let name = current()?;
        ensure!(
            name.starts_with("release/"),
            "Check out the release branch first"
        );
        let route = workflow::route(r, name.clone(), selected.clone(), None)?;
        let ticket = &route["ticket"];
        let id = ticket["number"].as_str();
        let head = git(&["rev-parse", "HEAD"])?;
        let p = self.preview(&head)?;
        let tag = text(&p, "tag")?;
        ensure!(
            r.branch.captures(&name).context("invalid release branch")?["description"]
                == *text(&p, "next")?,
            "Release version changed. Review the branch and bump."
        );
        let saved = if id.is_none() {
            git(&[
                "config",
                "--local",
                "--get",
                &format!("branch.{name}.description"),
            ])
            .ok()
        } else {
            None
        };
        let inherited = ticket["body"]
            .as_str()
            .and_then(|body| body.strip_prefix("## Goal\n"))
            .and_then(|goal| goal.split_once("\n\n"))
            .map(|(s, _)| s)
            .filter(|s| *s != format!("Release {tag} from develop."));
        let title = format!("Release {tag}");
        let reference = id.map(|n| format!("\nRefs #{n}\n")).unwrap_or_default();
        let body = format!(
            "{}{}{reference}\nUse Create a merge commit.",
            description(desc.or(inherited).or(saved.as_deref()))?,
            notes(r, &p)?
        );
        let mut targets = Vec::new();
        for (base, tip) in [
            (&*r.policy.branch.main, &self.main),
            ("develop", &self.develop),
        ] {
            if selected.as_deref().is_none_or(|b| b == base)
                && git(&["merge-base", "--is-ancestor", &head, tip]).is_err()
            {
                targets.push(base);
            }
        }
        ensure!(
            !targets.is_empty(),
            "Selected targets already contain this release"
        );
        let mut plan = json!({"head":head,"tag":tag,"title":title,"body":body,"targets":targets,"created":false,
            "summary":format!("{title} → {}\n\n{body}",targets.join(", "))});
        if !self.confirm(&plan, "Publish this release branch and open missing PRs")? {
            return Ok(plan);
        }
        github::push_branch(&name, &head)?;
        let mut urls = Vec::new();
        let mut created = false;
        for base in targets {
            let (url, new) = github::open_pr(&name, &head, base, &title, &body)?;
            created |= new;
            urls.push(url);
        }
        plan["summary"] = json!(format!(
            "{}\nMerge with merge commits, then run versioner release tag.",
            urls.join("\n")
        ));
        plan["urls"] = json!(urls);
        plan["created"] = json!(created);
        Ok(plan)
    }

    fn tag(&self) -> Result<Value> {
        let r = self.r;
        let main = &r.policy.branch.main;
        let merges = release_merges(r, &self.repo)?;
        let releases = pages("releases?per_page=100")?;
        let mut pending = None;
        let mut deferred = None;
        // Walk production history in order, even when the branch advanced after review.
        for sha in git(&["rev-list", "--reverse", "--first-parent", &self.main])?.lines() {
            let Some((named, pr)) = merges.get(sha) else {
                continue;
            };
            let kind = if named.is_some() { "Release" } else { "Hotfix" };
            // A hotfix has no version in its name. Use a stable tag already on
            // the merge, otherwise predict one below.
            let known = named.clone().or_else(|| {
                stable_tags(r, &["--points-at", sha])
                    .ok()?
                    .into_iter()
                    .next()
            });
            if let Some(tag) = &known {
                let reference = format!("refs/tags/{tag}");
                git(&["check-ref-format", &reference])?;
                if let Ok(existing) =
                    git(&["rev-parse", "--verify", &format!("{reference}^{{commit}}")])
                {
                    ensure!(
                        existing == sha,
                        "{tag} already points to a different commit. Review tag history."
                    );
                    if !releases.iter().any(|entry| entry["tag_name"] == *tag)
                        && git(&["cat-file", "-t", &reference])? == "tag"
                    {
                        // Prefer a new release over filling an older gap on GitHub.
                        pending = Some((tag.clone(), pr, sha.to_owned()));
                    }
                    continue;
                }
            }
            if !stable_tags(r, &["--contains", sha])?.is_empty() {
                // A later release already shipped this merge.
                continue;
            }
            let parents = git(&["show", "-s", "--format=%P", sha])?;
            let parents = parents.split_whitespace().collect::<Vec<_>>();
            let source = match parents.as_slice() {
                [_, second] if pr["head"]["sha"] == *second => {
                    git(&["merge-base", "--is-ancestor", second, &self.develop])
                        .context("Merge the release into develop before tagging")?;
                    sha
                }
                [_] => verified_squash(pr, sha, &self.develop)?,
                _ => anyhow::bail!(
                    "PR #{} merge parents do not match the reviewed release tip",
                    pr["number"]
                ),
            };
            diagnostics::policy_at(r, sha, main)?;
            // A squash has a generated message. Compute its impact from the PR
            // commits, but always run CI checks and create the tag on production.
            let mut p = preview_with_main(r, None, source.to_owned(), sha)?;
            if named.is_none() && p["bump"] != "patch" {
                // Only a normal release can ship this merge. Keep walking, since
                // a later release PR may already contain it.
                if p["bump"] != "none" {
                    deferred = Some(format!(
                        "Hotfix PR #{} needs a {} release ({}), but hotfixes are patch-only. Run versioner release start to ship it from develop.",
                        pr["number"],
                        text(&p, "bump")?,
                        text(&p, "tag")?
                    ));
                }
                continue;
            }
            let tag = match &known {
                Some(tag) => {
                    ensure!(
                        p["tag"] == *tag,
                        "Release branch proposes {tag}, but history predicts {}. Review manually.",
                        p["tag"]
                    );
                    tag.clone()
                }
                None => text(&p, "tag")?.to_owned(),
            };
            let tag = &tag;
            let body = notes(r, &p)?;
            p["head"] = json!(sha);
            readiness::require(&readiness::assess(r, p, named.is_none())?)?;
            let method = if source == sha {
                "merge"
            } else {
                "verified squash"
            };
            let mut plan = json!({"tag":tag,"head":sha,"method":method,"source":source,"pr":pr["number"],"created":false,
                "kind":kind.to_lowercase(),
                "summary":format!("{kind} {tag} · PR #{} on {main} ({method})\n\n{body}",pr["number"])});
            ensure!(
                !releases.iter().any(|entry| entry["tag_name"] == *tag),
                "GitHub already has a release or draft for {tag}. Review the missing tag first."
            );
            self.publication_plan(&mut plan, r, sha)?;
            if !self.confirm(&plan, "Create this local annotated tag")? {
                return Ok(plan);
            }
            git(&[
                "tag",
                "-a",
                "--cleanup=verbatim",
                "-m",
                &format!("Release {tag}\n\n{body}"),
                tag,
                sha,
            ])?;
            plan["created"] = json!(true);
            return self.publish(tag, sha, plan, r);
        }
        if let Some((tag, pr, sha)) = pending {
            let tag = &tag;
            let tagged = Rules::parse(&git(&["show", &format!("{sha}:versioner.yaml")])?)?;
            let parents = git(&["show", "-s", "--format=%P", &sha])?;
            let parents = parents.split_whitespace().collect::<Vec<_>>();
            match parents.as_slice() {
                [_, source] if pr["head"]["sha"] == *source => {
                    git(&["merge-base", "--is-ancestor", source, &self.develop])
                        .context("Merge the release into develop before publishing")?;
                }
                [_] => {
                    verified_squash(pr, &sha, &self.develop)?;
                }
                _ => anyhow::bail!("Cannot verify the release source for {tag}"),
            }
            let mut plan = json!({"tag":tag,"head":sha,"pr":pr["number"],"created":false,
                "summary":format!("Existing tag {tag} at {sha} has no GitHub Release.")});
            self.publication_plan(&mut plan, &tagged, &sha)?;
            return self.publish(tag, &sha, plan, &tagged);
        }
        if let Some(message) = deferred {
            anyhow::bail!(message);
        }
        Ok(
            json!({"created":false,"summary":format!("No untagged release or hotfix PRs or missing GitHub Releases found on {main}.")}),
        )
    }

    fn publish(&self, tag: &str, sha: &str, mut plan: Value, r: &Rules) -> Result<Value> {
        let reference = format!("refs/tags/{tag}");
        let object = git(&["rev-parse", &reference])?;
        ensure!(
            git(&["rev-parse", &format!("{object}^{{commit}}")])? == sha,
            "Tag changed during review"
        );
        let notes = git(&["for-each-ref", "--format=%(contents)", &reference])?;
        ensure!(
            notes.lines().next() == Some(&format!("Release {tag}")),
            "Review non-Versioner tag {tag} manually"
        );
        if !self.interactive && !self.apply {
            return Ok(plan);
        }
        let remote = git(&["ls-remote", "--tags", "origin", &reference])?;
        if remote.is_empty() {
            if !self.approve(&format!("Push {tag} at {sha} to origin? [y/N]"))? {
                plan["summary"] = json!(format!(
                    "Kept local {tag}. Run versioner release tag --interactive to resume."
                ));
                return Ok(plan);
            }
            github::push_tag(tag, sha, &object)?;
        } else {
            ensure!(
                remote.split_whitespace().next() == Some(object.as_str()),
                "Remote tag differs from the reviewed local tag"
            );
        }
        // A tag-triggered workflow may have published while we were pushing.
        if let Some(existing) = pages("releases?per_page=100")?
            .iter()
            .find(|entry| entry["tag_name"] == tag)
        {
            plan["summary"] = json!(format!(
                "GitHub already has a release or draft for {tag}. {}",
                existing["html_url"]
            ));
            return Ok(plan);
        }
        let config = &r.policy.release;
        let version = &r
            .tag
            .captures(tag)
            .context("Tag format does not match the tagged policy")?["version"];
        let publish_notes = match plan["notes_source"].as_str() {
            Some("tag") => notes.as_str(),
            _ => "",
        };
        plan["summary"] = json!(format!(
            "Tag {tag} is on origin. Run versioner release tag --interactive to resume publication."
        ));
        let tmp = tempfile::tempdir()?;
        let mut files = Vec::new();
        let checkout;
        if config.package.is_some() || config.assets.is_some() {
            eprintln!(
                "Tagged packaging settings for {tag} at {sha}\n{}",
                plan["packaging"]
            );
            if !self.approve(
                "Build these files and run any listed commands with your account permissions? [y/N]",
            )? {
                return Ok(plan);
            }
            checkout = assets::checkout(sha)?;
            if let Some(pkg) = &config.package {
                let zip = package::plan_at(
                    pkg,
                    checkout.path().to_owned(),
                    tmp.path(),
                    version,
                    sha.into(),
                    Some(tag.into()),
                )?;
                package::write_zip(&zip)?;
                files.push(zip.output);
            }
            if let Some(recipe) = &config.assets {
                recipe.execute(checkout.path(), version)?;
                files.extend(recipe.paths(checkout.path())?);
            }
            let mut names = std::collections::BTreeSet::new();
            for path in &files {
                let name = path
                    .file_name()
                    .context("Missing upload filename")?
                    .to_string_lossy();
                ensure!(
                    !name.contains('#') && names.insert(name.to_lowercase()),
                    "Duplicate or invalid release filename {name}"
                );
                eprintln!("  {name} ({} bytes)", path.metadata()?.len());
            }
        }
        eprintln!("{} · {tag} at {sha}\n{}", self.repo, publish_notes);
        if !self.approve("Publish this GitHub Release and listed files? [y/N]")? {
            return Ok(plan);
        }
        ensure!(
            github::repo()?["nameWithOwner"] == self.repo,
            "GitHub repository changed"
        );
        let url = github::create_release(tag, sha, publish_notes, &files)?;
        plan["published"] = json!(true);
        plan["url"] = json!(url);
        plan["summary"] = json!(format!("Published {tag} at {sha}\n{url}"));
        Ok(plan)
    }
    fn publication_plan(&self, plan: &mut Value, r: &Rules, sha: &str) -> Result<()> {
        let config = &r.policy.release;
        let commands = config
            .assets
            .as_ref()
            .is_some_and(|a| !a.build.is_empty() || !a.check.is_empty());
        ensure!(
            !commands || !self.apply || self.allow_build,
            "Review the tagged build and check commands with versioner release tag, then add --allow-build to --apply if trusted."
        );
        let (source, description) = if config.changelog {
            (
                "tag",
                "The GitHub Release will use the git-cliff notes from the annotated tag.",
            )
        } else {
            ("disabled", "Release notes are disabled.")
        };
        plan["notes_source"] = json!(source);
        plan["packaging"] = json!({"assets":config.assets,"package":config.package});
        plan["published"] = json!(false);
        let mut summary = format!(
            "{}\nProduction commit {sha}\nPush the tag and publish the GitHub Release. {description}",
            text(plan, "summary")?
        );
        if config.assets.is_some() || config.package.is_some() {
            summary.push_str(&format!("\nPackaging: {}", plan["packaging"]));
        }
        if commands {
            summary.push_str("\nWith --apply, add --allow-build only if you trust these commands.");
        }
        plan["summary"] = json!(summary);
        Ok(())
    }
}
/// Inspect production history without requiring GitHub access. This is a
/// blocker only. Tagging still verifies the actual PR and both destinations.
/// Also reports whether an untagged hotfix is too large to tag as a patch and
/// so waits for the next normal release.
pub(crate) fn pending_merge(r: &Rules, main: &str) -> Result<(Option<Value>, bool)> {
    let mut refs = BTreeMap::new();
    for row in git(&[
        "for-each-ref",
        "--format=%(objectname) %(refname)",
        "refs/heads/release/",
        "refs/remotes/origin/release/",
    ])?
    .lines()
    {
        let Some((sha, name)) = row.split_once(' ') else {
            continue;
        };
        if let Some(name) = name
            .strip_prefix("refs/heads/")
            .or_else(|| name.strip_prefix("refs/remotes/origin/"))
        {
            refs.insert(sha.to_owned(), name.to_owned());
        }
    }
    let mut args = vec!["log", "--first-parent", "--format=%H %P%x09%s", main];
    if let Some(base) = &r.policy.release.start_after {
        ensure!(
            matches!(base.len(), 40 | 64) && base.bytes().all(|b| b.is_ascii_hexdigit()),
            "start_after requires a full commit ID"
        );
        args.extend(["--not", base]);
    }
    let mut pending = None;
    let mut deferred = false;
    for row in git(&args)?.lines() {
        let Some((ids, subject)) = row.split_once('\t') else {
            continue;
        };
        let mut ids = ids.split_whitespace();
        let sha = ids.next().context("missing production commit")?;
        let second = ids.nth(1);
        let subject = subject
            .rsplit_once(" (#")
            .filter(|(_, end)| {
                end.strip_suffix(')')
                    .is_some_and(|id| id.parse::<u64>().is_ok())
            })
            .map_or(subject, |(title, _)| title);
        let branch = subject
            .strip_prefix("Merge pull request #")
            .and_then(|s| s.split_once(" from "))
            .and_then(|(_, name)| name.split_once('/'))
            .map(|(_, b)| b)
            .or_else(|| {
                subject
                    .strip_prefix("Merge branch '")
                    .and_then(|s| s.split_once("'"))
                    .map(|(b, _)| b)
            })
            .or_else(|| second.and_then(|id| refs.get(id).map(String::as_str)));
        if branch.is_some_and(|n| n.starts_with("hotfix/") && r.check_branch(n).is_ok()) {
            if !stable_tags(r, &["--contains", sha])?.is_empty() {
                break;
            }
            // release tag cannot tag anything but a patch here, so blocking the
            // next release would leave no way to ship the merge.
            if preview_with_main(r, None, sha.to_owned(), sha).is_ok_and(|p| p["bump"] != "patch") {
                deferred = true;
                continue;
            }
            let message = format!(
                "Hotfix merged into {} at {sha} is untagged. Run versioner release tag to review it before starting another release.",
                r.policy.branch.main
            );
            pending = Some(json!({"tag":null,"head":sha,"message":message}));
            continue;
        }
        let tag = if let Some(tag) = subject
            .strip_prefix("Release ")
            .filter(|t| r.tag.is_match(t))
        {
            tag.to_string()
        } else if let Some(name) =
            branch.filter(|n| n.starts_with("release/") && r.check_branch(n).is_ok())
        {
            let version =
                &r.branch.captures(name).context("invalid release branch")?["description"];
            if stable(version).is_err() {
                continue;
            }
            r.policy.release.tag_format.replace("{version}", version)
        } else {
            continue;
        };
        let reference = format!("refs/tags/{tag}^{{commit}}");
        if let Ok(actual) = git(&["rev-parse", "--verify", &reference]) {
            if actual == sha {
                break;
            }
            // A differently placed tag needs manual review.
            anyhow::bail!(
                "{tag} points to {actual}, but the release merged at {sha}. Review the tag history."
            );
        }
        let message = format!(
            "Release {tag} merged into {} at {sha} is untagged. Run versioner release tag to review it before starting another release.",
            r.policy.branch.main
        );
        pending = Some(json!({"tag":tag,"head":sha,"message":message}));
    }
    Ok((pending, deferred))
}

/// Merged same-repository release and hotfix PRs on production, by merge
/// commit. A release names its tag; a hotfix takes the predicted version.
fn release_merges(r: &Rules, repo: &str) -> Result<BTreeMap<String, (Option<String>, Value)>> {
    let main = &r.policy.branch.main;
    let prs = pages("pulls?state=closed&per_page=100")?;
    let mut merges = BTreeMap::new();
    for pr in prs {
        if pr["merged_at"].is_null()
            || pr["base"]["ref"] != *main
            || pr["head"]["repo"]["full_name"] != repo
            || pr["base"]["repo"]["full_name"] != repo
        {
            continue;
        }
        let name = text(&pr["head"], "ref")?;
        if r.check_branch(name).is_err() {
            continue;
        }
        let tag = if name.starts_with("release/") {
            let version = &r.branch.captures(name).context("invalid release ref")?["description"];
            Some(r.policy.release.tag_format.replace("{version}", version))
        } else if name.starts_with("hotfix/") {
            None
        } else {
            continue;
        };
        let sha = text(&pr, "merge_commit_sha")?.to_owned();
        merges.insert(sha, (tag, pr));
    }
    Ok(merges)
}

/// Stable version tags selected by a `git tag` filter such as --contains SHA.
fn stable_tags(r: &Rules, filter: &[&str]) -> Result<Vec<String>> {
    let mut args = vec!["tag", "--list"];
    args.extend(filter);
    Ok(git(&args)?
        .lines()
        .filter(|t| {
            r.tag.captures(t).is_some_and(|c| {
                semver::Version::parse(&c["version"]).is_ok_and(|v| v.pre.is_empty())
            })
        })
        .map(String::from)
        .collect())
}

fn verified_squash<'a>(pr: &'a Value, sha: &str, develop: &str) -> Result<&'a str> {
    let source = text(&pr["head"], "sha")?;
    let number = pr["number"].as_u64().context("missing PR number")?;
    ensure!(
        source.len() == sha.len() && source.bytes().all(|b| b.is_ascii_hexdigit()) && source != sha,
        "PR #{number} has no distinct original release tip"
    );
    if git(&["cat-file", "-e", &format!("{source}^{{commit}}")]).is_err() {
        git(&[
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            "origin",
            &format!("refs/pull/{number}/head"),
        ])
        .with_context(|| {
            format!("Cannot fetch the original tip of PR #{number} for squash verification")
        })?;
    }
    ensure!(
        git(&["rev-parse", &format!("{source}^{{tree}}")])?
            == git(&["rev-parse", &format!("{sha}^{{tree}}")])?,
        "PR #{number} has different release and production trees. Review the differences before tagging."
    );
    ensure!(
        [source, sha]
            .iter()
            .any(|tip| git(&["merge-base", "--is-ancestor", tip, develop]).is_ok()),
        "Develop must include the release tip or the verified squash of PR #{number} before tagging."
    );
    Ok(source)
}

pub(crate) fn verify_published_squash(r: &Rules, repo: &str, tag: &str, sha: &str) -> Result<()> {
    let merges = release_merges(r, repo)?;
    let (expected, pr) = merges
        .get(sha)
        .context("No merged release PR matches this single-parent tag")?;
    ensure!(
        expected.as_deref().is_none_or(|e| e == tag),
        "Release PR version does not match {tag}"
    );
    git(&[
        "fetch",
        "--no-tags",
        "--no-write-fetch-head",
        "origin",
        "+refs/heads/develop:refs/remotes/origin/develop",
    ])?;
    verified_squash(pr, sha, "refs/remotes/origin/develop")?;
    Ok(())
}
