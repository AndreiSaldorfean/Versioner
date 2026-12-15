//! Shared release checks. Readiness is evaluated again at each mutation.
use super::*;
use policy::Strategy;

pub(crate) fn pages(endpoint: &str) -> Result<Vec<Value>> {
    let raw = workflow::gh(&[
        "api",
        "--paginate",
        &format!("repos/{{owner}}/{{repo}}/{endpoint}"),
    ])?;
    let values = serde_json::Deserializer::from_str(&raw)
        .into_iter::<Value>()
        .collect::<std::result::Result<Vec<_>, _>>()?;
    ensure!(!values.is_empty(), "GitHub returned no data");
    Ok(values)
}

pub(crate) fn milestone(id: u64, stops: &mut Vec<String>) -> Result<Value> {
    let meta = pages(&format!("milestones/{id}"))?.remove(0);
    let title = meta["title"].as_str().context("missing milestone title")?;
    ensure!(meta["number"] == id, "unexpected milestone");
    if meta["state"] != "open" {
        stops.push("Select an open milestone".into());
    }
    let mut closed = 0;
    let mut issues = vec![];
    for page in pages(&format!("issues?milestone={id}&state=all&per_page=100"))? {
        for item in page.as_array().context("expected GitHub issues")? {
            if item.get("pull_request").is_some() {
                continue;
            }
            let number = item["number"].as_u64().context("missing issue number")?;
            let done = item["state"] == "closed" && item["state_reason"] != "not_planned";
            let blocker = item["labels"].as_array().is_some_and(|ls| {
                ls.iter().any(|l| {
                    l["name"]
                        .as_str()
                        .is_some_and(|n| n.eq_ignore_ascii_case("blocker"))
                })
            });
            if done {
                closed += 1;
            } else if blocker {
                stops.push(format!("Unresolved blocker #{number}"));
            }
            issues
                .push(json!({"number":number,"title":item["title"],"done":done,"blocker":blocker}));
        }
    }
    if issues.is_empty() {
        stops.push("Milestone contains no issues".into());
    } else if closed != issues.len() {
        stops.push(format!("{} issues incomplete", issues.len() - closed));
    }
    Ok(json!({"number":id,"title":title,"completed":closed,"total":issues.len(),"issues":issues}))
}

pub fn assess(r: &Rules, mut report: Value, hotfix: bool) -> Result<Value> {
    let config = &r.policy.release;
    let mut stops = vec![];
    let head = report["head"]
        .as_str()
        .context("missing commit")?
        .to_owned();
    if report["tag"].is_null() {
        stops.push("No version bump pending".into());
    }
    if hotfix && report["bump"] != "patch" {
        stops.push("Hotfixes require a patch-only release. Ship larger changes with a release from develop".into());
    }
    if config.strategy == Strategy::Milestone && !hotfix {
        report["milestone"] = milestone(
            config.milestone.context("select a milestone number")?,
            &mut stops,
        )?;
    }
    let mut checks = vec![];
    if !config.required_checks.is_empty() {
        let mut runs = vec![];
        for page in pages(&format!(
            "commits/{head}/check-runs?filter=latest&per_page=100"
        ))? {
            runs.extend_from_slice(
                page["check_runs"]
                    .as_array()
                    .context("expected check runs")?,
            );
        }
        for name in &config.required_checks {
            let matching: Vec<_> = runs.iter().filter(|v| v["name"] == *name).collect();
            let passed = !matching.is_empty()
                && matching.iter().all(|v| {
                    v["head_sha"] == head
                        && v["status"] == "completed"
                        && v["conclusion"] == "success"
                });
            if !passed {
                stops.push(format!("Missing or unsuccessful check: {name}"));
            }
            checks.push(json!({"name":name,"passed":passed}));
        }
    }
    report["checks"] = json!(checks);
    report["strategy"] = if hotfix {
        json!("hotfix")
    } else {
        json!(config.strategy)
    };
    report["ready"] = json!(stops.is_empty());
    report["blockers"] = json!(stops);
    report["approval_required"] = json!(true);
    Ok(report)
}

pub fn require(report: &Value) -> Result<()> {
    ensure!(
        report["ready"] == true,
        "release blocked: {}",
        report["blockers"]
    );
    Ok(())
}

// Fetch into the tracking ref only. Never move a local branch during review.
fn develop_head(
    main: &str,
    warnings: &mut Vec<String>,
    blockers: &mut Vec<String>,
) -> Result<String> {
    let local = git(&["rev-parse", "--verify", "refs/heads/develop"]);
    if !git(&["remote"])?.lines().any(|name| name == "origin") {
        return local.context("missing local develop branch");
    }
    let fetched = git(&[
        "fetch",
        "--atomic",
        "--no-write-fetch-head",
        "--tags",
        "origin",
        "+refs/heads/develop:refs/remotes/origin/develop",
        &format!("+refs/heads/{main}:refs/remotes/origin/{main}"),
    ])
    .and_then(|_| git(&["rev-parse", "--verify", "refs/remotes/origin/develop"]));
    let remote = match fetched {
        Ok(sha) => sha,
        Err(e) => {
            let reason = format!("Could not refresh origin/develop: {e}. Check access and retry.");
            blockers.push(reason.clone());
            warnings.push("Showing local develop only. Remote changes could be missing.".into());
            return local.context(reason);
        }
    };
    let Ok(local) = local else {
        blockers.push("Viewing origin/develop. Create local develop with git branch --track develop origin/develop before preparing.".into());
        return Ok(remote);
    };
    if local == remote {
        return Ok(local);
    }
    if git(&["merge-base", "--is-ancestor", &remote, &local]).is_ok() {
        warnings.push(
            "Local develop is ahead of origin/develop. Preview includes unpublished commits."
                .into(),
        );
        return Ok(local);
    }
    let reason = if git(&["merge-base", "--is-ancestor", &local, &remote]).is_ok() {
        "Local develop is behind origin/develop. Review versioner sync-branches and use --apply before preparing."
    } else {
        "Local develop and origin/develop have diverged. Reconcile them before preparing."
    };
    warnings.push(format!("{reason} Preview uses origin/develop."));
    blockers.push(reason.into());
    Ok(remote)
}

pub fn inspect(r: &Rules, here: bool) -> Result<Value> {
    let branch = if here || !r.gitflow() {
        current()?
    } else {
        "develop".into()
    };
    let mut warnings = Vec::new();
    let mut blockers = Vec::new();
    let head = if r.gitflow() && !here {
        develop_head(&r.policy.branch.main, &mut warnings, &mut blockers)?
    } else {
        git(&["rev-parse", "--verify", &format!("refs/heads/{branch}")])?
    };
    let mut production = format!("refs/heads/{}", r.policy.branch.main);
    if r.gitflow() && branch == "develop" {
        if !here && git(&["remote"])?.lines().any(|name| name == "origin") {
            let remote = format!("refs/remotes/origin/{}", r.policy.branch.main);
            if git(&["rev-parse", "--verify", &remote]).is_ok() {
                production = remote;
            }
        }
        if let Ok(tip) = git(&["rev-parse", "--verify", &production])
            && let (Some(pending), _) = release::pending_merge(r, &tip)?
        {
            blockers.push(pending["message"].as_str().unwrap().to_owned());
            return Ok(
                json!({"branch":branch,"head":head,"ready":false,"pending_release":pending,
                "blockers":blockers,"warnings":warnings,"tag":null,"next":null,"commits":[],"changelog":"","created":false}),
            );
        }
    }
    let mut info = preview_with_main(r, None, head.clone(), &production)?;
    let on_main = r.gitflow() && branch == r.policy.branch.main;
    let hotfix =
        r.gitflow() && (branch.starts_with("hotfix/") || (on_main && is_hotfix(r, &head)?));
    info["branch"] = json!(branch);
    if on_main && let Err(err) = gitflow::before_tag(&head) {
        blockers.push(err.to_string());
    }
    if r.gitflow() && branch == "develop" {
        if let Err(e) = diagnostics::policy_at(r, &head, &branch) {
            blockers.push(e.to_string());
        }
        if let Some(base) = info["base"].as_str()
            && git(&["merge-base", "--is-ancestor", base, &head]).is_err()
        {
            // Separate merge commits on main and develop share the source tip.
            let source = git(&["rev-parse", "--verify", &format!("{base}^2")])
                .or_else(|_| git(&["rev-parse", "--verify", &format!("{base}^{{commit}}")]))?;
            if git(&["merge-base", "--is-ancestor", &source, &head]).is_err() {
                let refs = git(&[
                    "for-each-ref",
                    "--format=%(refname:short)",
                    "--points-at",
                    &source,
                    "refs/heads/release",
                    "refs/heads/hotfix",
                    "refs/remotes/origin/release",
                    "refs/remotes/origin/hotfix",
                ])?;
                let name = refs.lines().next().unwrap_or(&source);
                let error = format!(
                    "Missing merge {name} → develop for {base}. Merge {name} into develop with a merge commit and rerun readiness."
                );
                blockers.push(error);
            }
        }
        if r.policy.workflow.as_ref().unwrap().tickets {
            info["requires_issue"] = json!(true);
        }
    }
    let mut report = assess(r, info, hotfix)?;
    if !blockers.is_empty() {
        report["ready"] = json!(false);
        report["blockers"]
            .as_array_mut()
            .unwrap()
            .extend(blockers.into_iter().map(Value::String));
    }
    if r.policy.github.is_some() {
        match diagnostics::github_checks(r) {
            Ok(info) => warnings.extend(
                info["warnings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|s| s.as_str().map(String::from)),
            ),
            Err(e) => warnings.push(format!("Could not inspect GitHub settings: {e}")),
        }
    }
    report["warnings"] = json!(warnings);
    Ok(report)
}

// The retained branch tip supplies the hotfix identity, never a caller flag.
pub fn is_hotfix(r: &Rules, head: &str) -> Result<bool> {
    let Ok(second) = git(&["rev-parse", "--verify", &format!("{head}^2")]) else {
        return Ok(false);
    };
    let refs = git(&[
        "for-each-ref",
        "--format=%(refname:strip=2)",
        "--points-at",
        &second,
        "refs/heads/",
    ])?;
    let mut sources = refs.lines().filter(|s| r.check_branch(s).is_ok());
    Ok(sources.next().is_some_and(|s| s.starts_with("hotfix/")) && sources.next().is_none())
}

pub fn prepare(
    r: &Rules,
    tag: &str,
    head: &str,
    issue: Option<u64>,
    remote: bool,
) -> Result<Value> {
    ensure!(r.gitflow(), "preparation requires Gitflow");
    let report = inspect(r, false)?;
    require(&report)?;
    ensure!(
        report["head"] == head && report["tag"] == tag,
        "review the latest develop preview before preparing"
    );
    let tickets = r.policy.workflow.as_ref().unwrap().tickets;
    ensure!(
        !tickets || issue.is_some(),
        "--issue NUMBER is required because workflow.tickets is enabled"
    );
    ensure!(
        tickets || issue.is_none(),
        "Omit --issue because workflow.tickets is disabled"
    );
    let prefix = issue.map(|n| format!("{n}-")).unwrap_or_default();
    let name = format!("release/{prefix}{}", report["next"].as_str().unwrap());
    check_branch(r, &name)?;
    let linked = if remote {
        ensure!(
            r.policy.github.as_ref().is_some_and(|g| g.link_branches),
            "Set github.link_branches: true before using --remote"
        );
        Some(issue.context("--remote requires --issue NUMBER")?)
    } else {
        None
    };
    switch(r, &name, "develop", head, linked)?;
    let next = if !remote && r.policy.github.as_ref().is_some_and(|g| g.link_branches) {
        format!(
            "Before pushing, run versioner links {} --repair with approval to link this branch. Then preview versioner finish.",
            issue.unwrap()
        )
    } else if r.policy.github.is_some() {
        "Publish reviewed changes with approval, then run versioner finish to inspect all PR targets.".into()
    } else {
        "Run versioner route and use merge commits for all outstanding targets.".into()
    };
    Ok(json!({"branch":name,"head":head,"tag":tag,"created":true,"linked":remote,"next_step":next}))
}

pub fn switch(r: &Rules, name: &str, base: &str, head: &str, linked: Option<u64>) -> Result<()> {
    ensure!(
        r.gitflow() && gitflow::path(&r.policy.branch.main, name)?.origin == base,
        "incorrect branch origin"
    );
    clean_tree(true)?;
    ensure!(
        git(&["rev-parse", &format!("refs/heads/{base}")])? == head,
        "branch moved during review"
    );
    diagnostics::policy_at(r, head, base)?;
    if let Some(issue) = linked {
        ensure!(
            git(&["branch", "--list", name])?.is_empty(),
            "Local release branch exists. Use versioner links instead."
        );
        let info = github::links(issue)?;
        let tracking = github::ensure_link(&info, name, base, head)?;
        ensure!(
            git(&["rev-parse", &tracking])? == head,
            "Linked release branch differs from reviewed commit. Inspect it before continuing."
        );
        git(&["switch", "--track", "-c", name, &tracking])?;
    } else {
        git(&["switch", "-c", name, head])?;
    }
    Ok(())
}

/// Only local RC tags are created here. Stable version discovery ignores them.
pub fn candidate(r: &Rules, tag: &str, head: &str, number: u32) -> Result<Value> {
    let branch = current()?;
    ensure!(
        r.gitflow() && branch.starts_with("release/"),
        "check out a Gitflow release branch first"
    );
    ensure!(number > 0, "candidate numbers start at 1");
    check_branch(r, &branch)?;
    let info = inspect(r, true)?;
    require(&info)?;
    let version = &r.branch.captures(&branch).unwrap()["description"];
    ensure!(
        info["head"] == head && info["tag"] == tag && info["next"] == version,
        "candidate must match the reviewed release version and commit"
    );
    let candidate = r
        .policy
        .release
        .tag_format
        .replace("{version}", &format!("{version}-rc.{number}"));
    ensure!(
        git(&["status", "--porcelain"])?.is_empty()
            && git(&["rev-parse", "HEAD"])? == head
            && current()? == branch,
        "clean, unchanged release branch required"
    );
    git(&[
        "tag",
        "-a",
        "-m",
        &format!(
            "Release candidate {candidate}\n\n{}",
            info["changelog"].as_str().unwrap_or_default()
        ),
        &candidate,
        head,
    ])?;
    Ok(json!({"tag":candidate,"head":head,"created":true,"local_only":true}))
}
