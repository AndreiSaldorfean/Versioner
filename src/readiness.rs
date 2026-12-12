//! Shared release checks. Readiness is evaluated again at each mutation.
use super::*;
use policy::Strategy;

fn pages(endpoint: &str) -> Result<Vec<Value>> {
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
        stops.push("Hotfixes require a patch-only release".into());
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

pub fn inspect(r: &Rules, here: bool) -> Result<Value> {
    let branch = if here || !r.gitflow() {
        current()?
    } else {
        "develop".into()
    };
    let head = git(&["rev-parse", "--verify", &format!("refs/heads/{branch}")])?;
    let mut info = preview_at(r, None, head.clone())?;
    let on_main = r.gitflow() && branch == "main";
    let hotfix =
        r.gitflow() && (branch.starts_with("hotfix/") || (on_main && is_hotfix(r, &head)?));
    info["branch"] = json!(branch);
    let mut report = assess(r, info, hotfix)?;
    if on_main && let Err(err) = gitflow::before_tag(&head) {
        report["ready"] = json!(false);
        report["blockers"]
            .as_array_mut()
            .unwrap()
            .push(json!(err.to_string()));
    }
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

pub fn prepare(r: &Rules, tag: &str, head: &str, issue: Option<u64>) -> Result<Value> {
    ensure!(r.gitflow(), "preparation requires Gitflow");
    let report = inspect(r, false)?;
    require(&report)?;
    ensure!(
        report["head"] == head && report["tag"] == tag,
        "review the latest develop preview before preparing"
    );
    let tickets = r.policy.workflow.as_ref().unwrap().tickets;
    ensure!(
        tickets == issue.is_some(),
        "supply --issue only when tickets are required"
    );
    let prefix = issue.map(|n| format!("{n}-")).unwrap_or_default();
    let name = format!("release/{prefix}{}", report["next"].as_str().unwrap());
    check_branch(r, &name)?;
    switch(r, &name, "develop", head)?;
    Ok(json!({"branch":name,"head":head,"tag":tag,"created":true}))
}

pub fn switch(r: &Rules, name: &str, base: &str, head: &str) -> Result<()> {
    ensure!(
        r.gitflow() && gitflow::path(name)?.origin == base,
        "incorrect branch origin"
    );
    ensure!(
        git(&["status", "--porcelain"])?.is_empty(),
        "clean working tree required"
    );
    ensure!(
        git(&["rev-parse", &format!("refs/heads/{base}")])? == head,
        "branch moved during review"
    );
    let source = Rules::parse(
        &git(&["show", &format!("{head}:versioner.yaml")])
            .context("commit the release policy on develop before preparing")?,
    )?;
    ensure!(
        serde_json::to_value(source.policy)? == serde_json::to_value(&r.policy)?,
        "the reviewed policy differs from develop; update develop before preparing"
    );
    git(&["switch", "-c", name, head])?;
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
    Ok(json!({"tag":candidate,"head":head,"created":true}))
}
