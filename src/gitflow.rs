use super::*;
use policy::Method;

pub struct Path {
    pub origin: &'static str,
    pub destinations: &'static [&'static str],
}
pub fn path(name: &str) -> Result<Path> {
    Ok(match name.split_once('/').map(|s| s.0) {
        Some("feature") => Path {
            origin: "develop",
            destinations: &["develop"],
        },
        Some("release") => Path {
            origin: "develop",
            destinations: &["main", "develop"],
        },
        Some("hotfix") => Path {
            origin: "main",
            destinations: &["main", "develop"],
        },
        _ => anyhow::bail!("expected feature/, release/ or hotfix/"),
    })
}
pub fn route(
    r: &Rules,
    source: String,
    base: Option<String>,
    method: Option<Method>,
) -> Result<Value> {
    r.check_branch(&source)?;
    let path = path(&source)?;
    let dest = base.as_deref().unwrap_or(path.destinations[0]);
    ensure!(
        path.destinations.contains(&dest),
        "expected a merge into {:?}",
        path.destinations
    );
    ensure!(
        method.is_none_or(|m| m == Method::Merge),
        "Gitflow requires a merge commit"
    );
    let ticket = check_branch(r, &source)?;
    Ok(
        json!({"source":source,"origin":path.origin,"base":dest,"required_bases":path.destinations,"method":"merge","ticket":ticket}),
    )
}

// Only a real pending two-parent merge may commit on a long-lived branch.
pub fn merge(r: &Rules, base: &str) -> Result<()> {
    let id = git(&["rev-parse", "--verify", "MERGE_HEAD"])
        .context("direct commits blocked; use git merge --no-ff --no-commit BRANCH")?;
    let refs = git(&[
        "for-each-ref",
        "--format=%(refname:strip=2)",
        "--points-at",
        &id,
        "refs/heads/",
    ])?;
    let sources: Vec<_> = refs.lines().filter(|s| r.check_branch(s).is_ok()).collect();
    ensure!(
        sources.len() == 1,
        "merge requires one unambiguous local Gitflow source branch"
    );
    route(r, sources[0].into(), Some(base.into()), Some(Method::Merge))?;
    Ok(())
}

pub fn before_tag(head: &str) -> Result<()> {
    let second = git(&["rev-parse", "--verify", &format!("{head}^2")])
        .context("main must end in a release or hotfix merge")?;
    git(&["merge-base", "--is-ancestor", &second, "refs/heads/develop"])
        .context("merge the same change into develop before tagging")?;
    Ok(())
}
