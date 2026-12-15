use super::*;

pub fn policy_at(r: &Rules, head: &str, branch: &str) -> Result<()> {
    let source = git(&["show", &format!("{head}:versioner.yaml")]).with_context(|| {
        format!(
            "versioner.yaml is not committed on {branch}. Merge the policy into {branch} first."
        )
    })?;
    let saved = Rules::parse(&source)?;
    ensure!(
        serde_json::to_value(saved.policy)? == serde_json::to_value(&r.policy)?,
        "Reviewed policy differs from {branch}. Commit and merge versioner.yaml before preparing."
    );
    Ok(())
}

fn branches(r: &Rules) -> Vec<&str> {
    let mut list = vec![r.policy.branch.main.as_str()];
    if workflow::target(r) != list[0] {
        list.push(workflow::target(r));
    }
    list
}

pub fn github_checks(r: &Rules) -> Result<Value> {
    let repo = github::repo()?;
    let settings: Value = workflow::gh(&["api", "repos/{owner}/{repo}"])
        .and_then(|output| Ok(serde_json::from_str(&output)?))
        .unwrap_or_else(|e| json!({"error":e.to_string()}));
    let default = &repo["defaultBranchRef"]["name"];
    let mut warnings = Vec::new();
    if let Some(error) = settings["error"].as_str() {
        warnings.push(format!("Cannot inspect merge settings: {error}"));
    }
    if default != workflow::target(r) {
        warnings.push(format!("GitHub default is {default}. For PRs into {}, use Development for native issue links and versioner sync PR after merge.",workflow::target(r)));
    }
    if r.gitflow() && settings["allow_squash_merge"] == true {
        warnings.push(
            "Squash merging is enabled. Choose Create a merge commit for Gitflow PRs.".into(),
        );
    }
    let method = r
        .policy
        .workflow
        .as_ref()
        .map(|w| &w.merge)
        .unwrap_or(&policy::Method::Merge);
    let flag = match method {
        policy::Method::Merge => "allow_merge_commit",
        policy::Method::Squash => "allow_squash_merge",
        policy::Method::Rebase => "allow_rebase_merge",
    };
    if settings[flag] == false {
        warnings.push(format!(
            "GitHub disables the required merge method. Enable {flag}."
        ));
    }
    Ok(
        json!({"default_branch":default,"merge":settings["allow_merge_commit"],"squash":settings["allow_squash_merge"],"rebase":settings["allow_rebase_merge"],"warnings":warnings}),
    )
}

pub fn doctor(r: &Rules) -> Result<Value> {
    let mut refs = vec![];
    for branch in branches(r) {
        let branch_ref = format!("refs/heads/{branch}");
        let local = git(&["rev-parse", "--verify", &branch_ref]).ok();
        let remote = git(&["ls-remote", "--heads", "origin", &branch_ref]);
        let sha = remote
            .as_ref()
            .ok()
            .and_then(|v| v.split_whitespace().next());
        let policy_error = policy_at(r, &branch_ref, branch)
            .err()
            .map(|e| e.to_string());
        refs.push(json!({"branch":branch,"local":local,"origin":sha,"remote_error":remote.as_ref().err().map(|e|e.to_string()),"policy_error":policy_error,"in_sync":sha.is_some() && local.as_deref()==sha}));
    }
    let auth = workflow::gh(&["auth", "status"]).is_ok();
    let github = github_checks(r).unwrap_or_else(|e| json!({"error":e.to_string()}));
    let mut report = json!({"branches":refs,"gh_authenticated":auth,"github":github,"link_branches":r.policy.github.as_ref().is_some_and(|g|g.link_branches),"next":"Review versioner sync before applying fast-forwards."});
    if let Some(default) = github["default_branch"].as_str()
        && default != r.policy.branch.main
    {
        report["error"] = json!(format!(
            "branch.main is {}, but GitHub defaults to {default}. Review both branches and align versioner.yaml or the GitHub default branch.",
            r.policy.branch.main
        ));
    }
    Ok(report)
}

pub fn sync(r: &Rules, apply: bool) -> Result<Value> {
    sync_bases(branches(r), apply)
}

pub fn refresh_base(base: &str) -> Result<()> {
    let reference = format!("refs/heads/{base}");
    git(&["check-ref-format", &reference])?;
    if git(&["show-ref", "--verify", "--quiet", &reference]).is_err() {
        let tracking = format!("refs/remotes/origin/{base}");
        git(&[
            "fetch",
            "--no-tags",
            "origin",
            &format!("{reference}:{tracking}"),
        ])?;
        git(&["branch", "--track", base, &tracking])?;
    }
    let report = sync_bases(vec![base], true)?;
    let row = &report["branches"][0];
    ensure!(
        row["origin"].is_string()
            && git(&["rev-parse", "--verify", &format!("refs/heads/{base}")])
                .is_ok_and(|head| row["origin"] == head),
        "Cannot start from {base} ({})",
        row["status"]
    );
    Ok(())
}

fn sync_bases(bases: Vec<&str>, apply: bool) -> Result<Value> {
    let mut rows = Vec::new();
    let checked = git(&["worktree", "list", "--porcelain"])?;
    let here = current().ok();
    for branch in bases {
        let reference = format!("refs/heads/{branch}");
        git(&["check-ref-format", &reference])?;
        let remote = git(&["ls-remote", "--heads", "origin", &reference])?;
        let target = remote.split_whitespace().next();
        let local = git(&["rev-parse", "--verify", &reference]).ok();
        let status = match (target, local.as_deref()) {
            (None, _) => "missing on origin",
            (_, None) => "missing locally",
            (Some(to), Some(from)) if to == from => "current",
            _ if !apply => "different, --apply will only fast-forward",
            (Some(to), Some(from)) => {
                git(&["fetch", "--no-tags", "origin", &reference])?;
                ensure!(
                    git(&["rev-parse", "FETCH_HEAD"])? == to,
                    "Remote changed. Preview again."
                );
                if git(&["merge-base", "--is-ancestor", from, to]).is_err() {
                    "ahead or diverged, skipped"
                } else if here.as_deref() == Some(branch) {
                    clean_tree(true)?;
                    ensure!(
                        current()? == branch && git(&["rev-parse", "HEAD"])? == from,
                        "Checkout changed"
                    );
                    git(&["merge", "--ff-only", to])?;
                    "updated"
                } else if checked.lines().any(|s| s == format!("branch {reference}")) {
                    "checked out elsewhere, skipped"
                } else {
                    git(&["update-ref", &reference, to, from])?;
                    "updated"
                }
            }
        };
        rows.push(json!({"branch":branch,"before":local,"origin":target,"status":status}));
    }
    Ok(json!({"branches":rows,"applied":apply}))
}

// A separate worktree can start from the fetched SHA without moving a base
// branch that is checked out (and possibly dirty) in a different worktree.
pub fn start_base(base: &str, apply: bool, separate: bool, linked: bool) -> Result<String> {
    let reference = format!("refs/heads/{base}");
    git(&["check-ref-format", &reference])?;
    let tracking = format!("refs/remotes/origin/{base}");
    let local = git(&["rev-parse", "--verify", &reference]).ok();
    if !apply {
        return local
            .map(Ok)
            .unwrap_or_else(|| git(&["rev-parse", "--verify", &tracking]))
            .with_context(|| {
                format!("Missing base {base}. Fetch origin or create the base branch first.")
            });
    }
    let origin = git(&["remote"])?.lines().any(|name| name == "origin");
    if !origin {
        ensure!(!linked, "Linked branches need an origin remote");
        return local
            .with_context(|| format!("Missing base {base}. Create it before starting work."));
    }
    if !linked {
        let advertised = git(&["ls-remote", "--heads", "origin", &reference])?;
        let Some(remote) = advertised.split_whitespace().next() else {
            return local.with_context(|| format!("Missing {base} locally and on origin"));
        };
        if let Some(head) = &local
            && git(&["merge-base", "--is-ancestor", remote, head]).is_ok()
        {
            return Ok(head.clone());
        }
    }
    if separate {
        git(&[
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            "origin",
            &format!("+{reference}:{tracking}"),
        ])?;
        let remote = git(&["rev-parse", "--verify", &tracking])?;
        if let Some(local) = local
            && local != remote
            && git(&["merge-base", "--is-ancestor", &local, &remote]).is_err()
        {
            if !linked && git(&["merge-base", "--is-ancestor", &remote, &local]).is_ok() {
                return Ok(local);
            }
            anyhow::bail!(
                "Local {base} differs from origin. Reconcile the branches before starting work."
            );
        }
        return Ok(remote);
    }
    refresh_base(base)?;
    git(&["rev-parse", "--verify", &reference])
}
