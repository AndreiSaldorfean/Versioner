use super::*;
use serde::{Deserialize, Serialize};
use workflow::gh;

#[derive(Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Close {
    #[default]
    DevelopMerge,
    MainMerge,
    Release,
    Manual,
}

#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub link_branches: bool,
    pub reference_issue: bool,
    pub require_milestone: bool,
    pub close_on: Close,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            link_branches: true,
            reference_issue: true,
            require_milestone: false,
            close_on: Close::DevelopMerge,
        }
    }
}

fn config(r: &Rules) -> Result<&Settings> {
    r.policy
        .github
        .as_ref()
        .context("enable GitHub integration in the editor first")
}
fn api(path: &str) -> Result<Value> {
    Ok(serde_json::from_str(&gh(&[
        "api",
        &format!("repos/{{owner}}/{{repo}}/{path}"),
    ])?)?)
}

pub fn repo() -> Result<Value> {
    let repo: Value = serde_json::from_str(&gh(&[
        "repo",
        "view",
        "--json",
        "nameWithOwner,defaultBranchRef,url",
    ])?)?;
    let name = repo["nameWithOwner"]
        .as_str()
        .context("unknown repository")?;
    let url = repo["url"].as_str().context("missing GitHub URL")?;
    let host = url
        .strip_prefix("https://")
        .and_then(|s| s.split_once('/'))
        .context("expected https GitHub repository URL")?
        .0;
    let remote = git(&["remote", "get-url", "origin"])?;
    let origin = remote.trim_end_matches('/').trim_end_matches(".git");
    ensure!(
        [
            url.to_owned(),
            format!("git@{host}:{name}"),
            format!("ssh://git@{host}/{name}")
        ]
        .iter()
        .any(|v| origin.eq_ignore_ascii_case(v)),
        "gh repository does not match origin. Check gh repo set-default and GH_REPO."
    );
    Ok(repo)
}

fn number(r: &Rules, name: &str) -> Result<u64> {
    r.check_branch(name)?;
    Ok(r.branch
        .captures(name)
        .and_then(|c| c.name("issue"))
        .context("expected issue number in branch")?
        .as_str()
        .parse()?)
}

pub fn links(issue: u64) -> Result<Value> {
    let repo = repo()?;
    let query = r#"query($owner:String!,$name:String!,$issue:Int!){
 repository(owner:$owner,name:$name){issue(number:$issue){
 id url state linkedBranches(first:100){nodes{ref{name repository{nameWithOwner}}} pageInfo{hasNextPage}}
 closedByPullRequestsReferences(first:100,includeClosedPrs:true){nodes{number url baseRefName headRefName merged} pageInfo{hasNextPage}}
 }}}"#;
    let response: Value = serde_json::from_str(&gh(&[
        "api",
        "graphql",
        "-f",
        &format!("query={query}"),
        "-F",
        "owner={owner}",
        "-F",
        "name={repo}",
        "-F",
        &format!("issue={issue}"),
    ])?)?;
    let data = &response["data"]["repository"]["issue"];
    ensure!(data["id"].is_string(), "issue #{issue} unavailable");
    let branches: Vec<_> = data["linkedBranches"]["nodes"]
        .as_array()
        .context("missing linked branches")?
        .iter()
        .filter(|b| b["ref"]["repository"]["nameWithOwner"] == repo["nameWithOwner"])
        .filter_map(|b| b["ref"]["name"].as_str())
        .collect();
    let prs = &data["closedByPullRequestsReferences"];
    ensure!(prs["nodes"].is_array(), "missing pull request links");
    Ok(
        json!({"repository":repo["nameWithOwner"],"default_branch":repo["defaultBranchRef"]["name"],"issue":issue,"state":data["state"],"url":data["url"],"id":data["id"],"branches":branches,"linked_prs":prs["nodes"],"truncated":data["linkedBranches"]["pageInfo"]["hasNextPage"]==true || prs["pageInfo"]["hasNextPage"]==true,"repair":"For an existing remote branch or PR, open the issue, select Development, choose the item and Apply. No history changes are needed."}),
    )
}

fn create_link(id: &str, head: &str, name: &str) -> Result<()> {
    let query = "mutation($id:ID!,$sha:GitObjectID!,$branch:String!){createLinkedBranch(input:{issueId:$id,oid:$sha,name:$branch}){linkedBranch{ref{name}}}}";
    let v: Value = serde_json::from_str(&gh(&[
        "api",
        "graphql",
        "-f",
        &format!("query={query}"),
        "-f",
        &format!("id={id}"),
        "-f",
        &format!("sha={head}"),
        "-f",
        &format!("branch={name}"),
    ])?)?;
    ensure!(
        v["data"]["createLinkedBranch"]["linkedBranch"]["ref"]["name"] == name,
        "GitHub did not confirm the linked branch. Check links before retrying"
    );
    Ok(())
}

#[derive(clap::Args)]
pub struct Start {
    pub issue: u64,
    #[arg(long)]
    pub kind: Option<String>,
    #[arg(long)]
    pub slug: Option<String>,
    /// Create the branch and switch. May write to GitHub when linked branches are enabled
    #[arg(long)]
    pub apply: bool,
}
impl Start {
    pub fn run(self, r: &Rules) -> Result<Value> {
        let g = config(r)?;
        let ticket = workflow::issue_by_number(r, &self.issue.to_string())?;
        let kind = self
            .kind
            .as_deref()
            .unwrap_or(if r.gitflow() { "feature" } else { "feat" });
        let slug = self.slug.unwrap_or_else(|| {
            let title = ticket["title"].as_str().unwrap_or_default();
            let words = title
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|s| !s.is_empty())
                .take(7)
                .collect::<Vec<_>>()
                .join("-")
                .to_ascii_lowercase();
            if words.is_empty() {
                "task".into()
            } else {
                words
            }
        });
        let name = r
            .policy
            .branch
            .format
            .replace("{type}", kind)
            .replace("{issue}", &self.issue.to_string())
            .replace("{description}", &slug);
        ensure!(
            number(r, &name)? == self.issue,
            "branch pattern changed the ticket number"
        );
        ensure!(
            !r.gitflow() || !name.starts_with("release/"),
            "use prepare for release branches"
        );
        let base = if r.gitflow() {
            gitflow::path(&name)?.origin
        } else {
            workflow::target(r)
        };
        let head = git(&["rev-parse", "--verify", &format!("refs/heads/{base}")])?;
        git(&["check-ref-format", &format!("refs/heads/{name}")])?;
        let mut result = json!({"branch":name,"base":base,"head":head,"ticket":ticket,"remote":g.link_branches,"created":false});
        if !self.apply {
            return Ok(result);
        }
        ensure!(
            git(&["status", "--porcelain"])?.is_empty(),
            "clean working tree required"
        );
        ensure!(
            git(&["branch", "--list", &name])?.is_empty(),
            "local branch exists; use links to inspect it"
        );
        if g.link_branches {
            let info = links(self.issue)?;
            let remote_ref = ensure_link(&info, &name, base, &head)?;
            git(&["switch", "--track", "-c", &name, &remote_ref])
                .context("linked branch exists on GitHub but checkout failed")?;
        } else {
            git(&["switch", "-c", &name, &head])?;
        }
        result["created"] = json!(true);
        Ok(result)
    }
}

pub fn message(r: &Rules, name: &str, msg: &str) -> Result<String> {
    let mut message = msg.trim_end().to_owned();
    ensure!(!message.is_empty(), "empty commit message");
    if r.policy.github.as_ref().is_some_and(|g| g.reference_issue) {
        let reference = format!("Refs #{}", number(r, name)?);
        if !message.lines().any(|l| l.trim() == reference) {
            message.push_str(&format!("\n\n{reference}"));
        }
    }
    r.check_work(name, &message)?;
    Ok(message)
}

pub fn commit(r: &Rules, msg: String, dry_run: bool) -> Result<Value> {
    let branch = current()?;
    let ticket = check_branch(r, &branch)?;
    let message = message(r, &branch, &msg)?;
    let files = git(&["diff", "--cached", "--name-only"])?;
    ensure!(!files.is_empty(), "stage your intended changes first");
    if !dry_run {
        ensure!(current()? == branch, "branch changed during validation");
        git(&["commit", "-m", &message])?;
    }
    Ok(
        json!({"branch":branch,"ticket":ticket,"message":message,"files":files.lines().collect::<Vec<_>>(),"committed":!dry_run}),
    )
}

pub fn finish(r: &Rules, base: Option<String>, create: bool) -> Result<Value> {
    let settings = config(r)?;
    let name = current()?;
    let id = number(r, &name)?;
    let route = workflow::route(r, name.clone(), base, None)?;
    let dest = route["base"].as_str().context("missing target")?;
    let info = links(id)?;
    let single = route["required_bases"]
        .as_array()
        .is_none_or(|a| a.len() == 1);
    let close = single
        && info["default_branch"] == dest
        && match settings.close_on {
            Close::DevelopMerge => dest == workflow::target(r),
            Close::MainMerge => dest == r.policy.branch.main,
            _ => false,
        };
    let keyword = if close { "Closes" } else { "Refs" };
    let body = format!("{keyword} #{id}\n\nSource branch: `{name}`");
    let title = route["ticket"]["title"]
        .as_str()
        .context("missing ticket title")?;
    let mut result = json!({"route":route,"title":title,"body":body,"issue_url":info["url"],"link_method":if close{"default_branch_keyword"}else{"manual_development_sidebar"},"created":false});
    if create {
        ensure!(
            git(&["status", "--porcelain"])?.is_empty(),
            "clean working tree required"
        );
        ensure!(
            current()? == name
                && api(&format!("git/ref/heads/{name}"))?["object"]["sha"]
                    == git(&["rev-parse", "HEAD"])?,
            "publish this branch at the reviewed commit before creating a PR"
        );
        let url = gh(&[
            "pr", "create", "--head", &name, "--base", dest, "--title", title, "--body", &body,
        ])?;
        result["created"] = json!(true);
        result["url"] = json!(url);
    }
    Ok(result)
}

#[derive(clap::Args)]
pub struct Sync {
    pub pr: u64,
    /// Verify that the merged change shipped in this published GitHub release
    #[arg(long)]
    pub release: Option<String>,
    /// Close the verified issue if all conditions are met
    #[arg(long)]
    pub apply: bool,
}

fn contains(commit: &str, target: &str) -> Result<()> {
    ensure!(
        commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()),
        "expected merge commit SHA"
    );
    let compare = api(&format!("compare/{commit}...{target}"))?;
    ensure!(
        matches!(compare["status"].as_str(), Some("ahead" | "identical")),
        "{target} does not contain {commit}"
    );
    Ok(())
}
impl Sync {
    pub fn run(self, r: &Rules) -> Result<Value> {
        let settings = config(r)?;
        ensure!(
            settings.close_on != Close::Manual,
            "issue closure is manual"
        );
        let repo = repo()?;
        let pr = api(&format!("pulls/{}", self.pr))?;
        ensure!(
            pr["merged"] == true
                && pr["head"]["repo"]["full_name"] == repo["nameWithOwner"]
                && pr["base"]["repo"]["full_name"] == repo["nameWithOwner"],
            "expected a merged, same-repository PR"
        );
        let name = pr["head"]["ref"].as_str().context("missing source")?;
        let id = number(r, name)?;
        let dest = pr["base"]["ref"].as_str().context("missing base")?;
        let description = pr["body"].as_str().unwrap_or_default();
        let references = [format!("Refs #{id}"), format!("Closes #{id}")];
        let info = links(id)?;
        ensure!(
            description
                .lines()
                .any(|l| references.iter().any(|reference| l.trim() == reference))
                || info["linked_prs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v["url"] == pr["html_url"] && v["number"] == self.pr),
            "PR must reference the branch issue explicitly"
        );
        if info["state"] == "CLOSED" {
            return Ok(json!({"issue":id,"already_closed":true}));
        }
        let route = workflow::route(r, name.into(), Some(dest.to_owned()), None)?;
        let merge = pr["merge_commit_sha"]
            .as_str()
            .context("missing merge SHA")?;
        let dual = route["required_bases"]
            .as_array()
            .is_some_and(|a| a.len() > 1);
        if dual {
            let sha = pr["head"]["sha"].as_str().context("missing PR head")?;
            contains(sha, "main")?;
            contains(sha, "develop")?;
        }
        match settings.close_on {
            Close::DevelopMerge => ensure!(
                dest == workflow::target(r) || dual,
                "expected integration merge"
            ),
            Close::MainMerge if !dual => contains(merge, &r.policy.branch.main)?,
            Close::MainMerge => {}
            Close::Release => {
                let tag = self.release.as_deref().context("supply --release TAG")?;
                published(r, tag)?;
                let shipped = if dual {
                    pr["head"]["sha"].as_str().context("missing PR head")?
                } else {
                    merge
                };
                contains(shipped, tag)?;
            }
            Close::Manual => unreachable!(),
        }
        if self.apply {
            gh(&["issue", "close", &id.to_string(), "--reason", "completed"])?;
        }
        Ok(json!({"issue":id,"pr":self.pr,"closed":self.apply,"eligible":true}))
    }
}

/// Associate an existing local branch without deleting or rewriting any work.
pub fn repair(r: &Rules, issue: u64) -> Result<Value> {
    let name = current()?;
    ensure!(
        config(r)?.link_branches && number(r, &name)? == issue,
        "check out the matching issue branch and enable branch linking"
    );
    check_branch(r, &name)?;
    let info = links(issue)?;
    let base = if r.gitflow() {
        gitflow::path(&name)?.origin
    } else {
        workflow::target(r)
    };
    let base_ref = git(&["rev-parse", &format!("refs/heads/{base}")])?;
    git(&["merge-base", "--is-ancestor", &base_ref, "HEAD"])
        .context("review diverged base before linking")?;
    let remote_ref = ensure_link(&info, &name, base, &base_ref)?;
    git(&["merge-base", "--is-ancestor", &remote_ref, "HEAD"])
        .context("linked branch has other work; no upstream changed")?;
    git(&["branch", &format!("--set-upstream-to=origin/{name}"), &name])?;
    Ok(json!({"branch":name,"issue":issue,"linked":true,"pushed_commits":false}))
}

fn ensure_link(info: &Value, name: &str, base: &str, head: &str) -> Result<String> {
    ensure!(info["state"] == "OPEN", "the issue is no longer open");
    let remote = api(&format!("git/ref/heads/{base}"))?;
    ensure!(
        remote["object"]["sha"] == head,
        "local {base} differs from GitHub; update it first"
    );
    if !info["branches"]
        .as_array()
        .unwrap()
        .iter()
        .any(|b| b == name)
    {
        ensure!(
            git(&[
                "ls-remote",
                "--heads",
                "origin",
                &format!("refs/heads/{name}")
            ])?
            .is_empty(),
            "remote branch exists without a verified issue link. Use links for manual repair."
        );
        create_link(info["id"].as_str().unwrap(), head, name)?;
    }
    let remote_ref = format!("refs/remotes/origin/{name}");
    git(&[
        "fetch",
        "--no-tags",
        "origin",
        &format!("refs/heads/{name}:{remote_ref}"),
    ])
    .context("linked branch exists on GitHub; fetch failed. Retry start after checking links")?;
    git(&["merge-base", "--is-ancestor", head, &remote_ref])
        .context("linked branch does not contain current base; inspect before checkout")?;

    Ok(remote_ref)
}

fn published(r: &Rules, tag: &str) -> Result<()> {
    ensure!(
        r.tag.is_match(tag),
        "expected a stable tag matching the release policy"
    );
    let release = api(&format!("releases/tags/{tag}"))?;
    ensure!(
        release["tag_name"] == tag
            && release["draft"] == false
            && release["prerelease"] == false
            && release["published_at"].is_string(),
        "expected a published stable release"
    );
    Ok(())
}

pub fn close_milestone(r: &Rules, tag: &str, apply: bool) -> Result<Value> {
    let repository = repo()?;
    let release = &r.policy.release;
    ensure!(
        release.strategy == policy::Strategy::Milestone,
        "choose a release milestone first"
    );
    let id = release.milestone.context("missing milestone number")?;
    published(r, tag)?;
    let tagged = api(&format!("commits/{tag}"))?;
    let commit = tagged["sha"].as_str().context("missing published commit")?;
    ensure!(
        git(&[
            "rev-parse",
            "--verify",
            &format!("refs/tags/{tag}^{{commit}}")
        ])? == commit,
        "local and published tags must match"
    );
    let tagged_policy = Rules::parse(&git(&["show", &format!("{commit}:versioner.yaml")])?)?;
    ensure!(
        tagged_policy.policy.release.strategy == policy::Strategy::Milestone
            && tagged_policy.policy.release.milestone == Some(id),
        "published policy does not select this milestone"
    );
    let mut stops = vec![];
    let milestone = readiness::milestone(id, &mut stops)?;
    ensure!(stops.is_empty(), "milestone blocked: {}", stops.join(", "));
    if apply {
        let result: Value = serde_json::from_str(&gh(&[
            "api",
            "--method",
            "PATCH",
            &format!("repos/{{owner}}/{{repo}}/milestones/{id}"),
            "-f",
            "state=closed",
        ])?)?;
        ensure!(
            result["state"] == "closed",
            "GitHub did not confirm milestone closure"
        );
    }
    Ok(
        json!({"repository":repository["nameWithOwner"],"milestone":milestone,"tag":tag,"closed":apply}),
    )
}
