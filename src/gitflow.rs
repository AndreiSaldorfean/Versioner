use super::*;
use policy::Method;

#[derive(serde::Serialize, serde::Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Route {
    from: String,
    merge_into: Vec<String>,
}
pub type Routes = std::collections::BTreeMap<String, Route>;
pub fn routes(main: &str) -> Routes {
    ["feature", "release", "hotfix"]
        .into_iter()
        .map(|kind| {
            let p = path(main, &format!("{kind}/")).unwrap();
            (
                kind.to_owned(),
                Route {
                    from: p.origin.into(),
                    merge_into: p.destinations.iter().map(|s| s.to_string()).collect(),
                },
            )
        })
        .collect()
}
pub struct Path<'a> {
    pub origin: &'a str,
    pub destinations: Vec<&'a str>,
}
pub fn path<'a>(main: &'a str, name: &str) -> Result<Path<'a>> {
    Ok(match name.split_once('/').map(|s| s.0) {
        Some("feature") => Path {
            origin: "develop",
            destinations: vec!["develop"],
        },
        Some("release") => Path {
            origin: "develop",
            destinations: vec![main, "develop"],
        },
        Some("hotfix") => Path {
            origin: main,
            destinations: vec![main, "develop"],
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
    let path = path(&r.policy.branch.main, &source)?;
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
        json!({"source":source,"origin":path.origin,"base":dest,"required_bases":path.destinations,"method":"merge","merge_hint":"Use Create a merge commit. Squash and rebase lose Gitflow ancestry.","ticket":ticket}),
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
        .context("Expected a two-parent release or hotfix merge. If squashed, retain the original branch and merge it with git merge --no-ff after review. Do not force-push.")?;
    git(&["merge-base", "--is-ancestor", &second, "refs/heads/develop"])
        .context("merge the same change into develop before tagging")?;
    Ok(())
}

#[test]
fn explicit_routes_match_legacy_gitflow() -> Result<()> {
    let yaml = include_str!("default.yaml");
    let legacy = yaml.split_once("  routes:").unwrap().0;
    let normalized = Rules::parse(legacy)?.policy;
    let serialized = serde_yaml::to_string(&normalized)?;
    assert!(serialized.contains("merge_into:"));
    assert_eq!(
        serde_json::to_value(Rules::parse(&serialized)?.policy)?,
        serde_json::to_value(Rules::parse(yaml)?.policy)?
    );
    assert!(Rules::parse(&yaml.replace("from: main", "from: develop")).is_err());
    assert!(Rules::parse(&yaml.replace("[main, develop]", "[main]")).is_err());
    Ok(())
}

// An accidental squash can be followed by a real --no-ff merge of the retained
// release branch. Only the duplicate first parent may be omitted from notes.
pub fn recovered_squash(r: &Rules, head: &str) -> Result<Option<String>> {
    if !r.gitflow()
        || git(&[
            "rev-parse",
            "--verify",
            &format!("refs/heads/{}", r.policy.branch.main),
        ])
        .as_deref()
        .ok()
            != Some(head)
    {
        return Ok(None);
    }
    let parents = git(&["show", "-s", "--format=%P", head])?;
    let ids = parents.split_whitespace().collect::<Vec<_>>();
    let [first, second] = ids.as_slice() else {
        return Ok(None);
    };
    if git(&["show", "-s", "--format=%P", first])?
        .split_whitespace()
        .count()
        != 1
    {
        return Ok(None);
    }
    let tree = git(&["show", "-s", "--format=%T", head])?;
    if git(&["show", "-s", "--format=%T", first])? != tree
        || git(&["show", "-s", "--format=%T", second])? != tree
    {
        return Ok(None);
    }
    let title = git(&["show", "-s", "--format=%s", first])?;
    for branch in git(&[
        "for-each-ref",
        "--points-at",
        second,
        "--format=%(refname:strip=2)",
        "refs/heads/release/",
    ])?
    .lines()
    {
        if let Some(cap) = r.branch.captures(branch) {
            let label = r
                .policy
                .release
                .tag_format
                .replace("{version}", &cap["description"]);
            let expected = format!("Release {label}");
            let subject = title
                .rsplit_once(" (#")
                .filter(|(_, end)| {
                    end.strip_suffix(')')
                        .is_some_and(|n| n.parse::<u64>().is_ok())
                })
                .map_or(title.as_str(), |(s, _)| s);
            if subject == expected || r.header_subject(subject) == Some(expected.as_str()) {
                before_tag(head)?;
                return Ok(Some(first.to_string()));
            }
        }
    }
    Ok(None)
}
