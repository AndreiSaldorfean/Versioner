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
        .context("Configure github.link_branches and workflow.tickets in versioner.yaml or run versioner gui --github")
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

#[derive(clap::Args, Default)]
#[command(
    after_help = "Examples\n  versioner start 42 --apply     Use issue #42\n  versioner start --apply        Enter a new issue interactively"
)]
pub struct Start {
    /// Existing issue number. Omit to draft a new issue
    #[arg(conflicts_with_all=["title","goal","acceptance","milestone"])]
    pub issue: Option<u64>,
    /// New issue title
    #[arg(long)]
    pub title: Option<String>,
    /// What should change and why
    #[arg(long)]
    pub goal: Option<String>,
    /// How to verify the change
    #[arg(long)]
    pub acceptance: Option<String>,
    /// Milestone number for a new issue
    #[arg(long)]
    pub milestone: Option<u64>,
    #[arg(long)]
    /// Branch type, e.g. feature or hotfix in Gitflow
    pub kind: Option<String>,
    #[arg(long)]
    /// Override the title-derived branch name with a short kebab-case slug
    pub slug: Option<String>,
    /// Create a separate checkout in a new directory (default next to the repository)
    #[arg(long,value_name="PATH",num_args=0..=1)]
    pub worktree: Option<Option<PathBuf>>,
    /// Create the issue if needed, refresh the linked base and switch branches
    #[arg(long)]
    pub apply: bool,
}
impl Start {
    pub fn run(self, r: &Rules) -> Result<Value> {
        let tickets = r.tickets();
        let linked = r.policy.github.as_ref().is_some_and(|g| g.link_branches);
        let mut ticket = if !tickets {
            ensure!(
                self.issue.is_none()
                    && self.goal.is_none()
                    && self.acceptance.is_none()
                    && self.milestone.is_none(),
                "Tickets are disabled. Use versioner start --title 'Describe the change' --apply or --slug NAME."
            );
            Value::Null
        } else if let Some(id) = self.issue {
            workflow::issue_by_number(r, &id.to_string())?
        } else {
            ensure!(
                !r.policy
                    .github
                    .as_ref()
                    .is_some_and(|g| g.require_milestone)
                    || self.milestone.is_some(),
                "Specify --milestone NUMBER for the new issue"
            );
            workflow::Ticket {
                title: self.title.clone(),
                goal: self.goal,
                acceptance: self.acceptance,
                milestone: self.milestone,
                create: false,
            }
            .run()?
        };
        let default_kind = if r.gitflow() {
            "feature"
        } else if r.policy.commit.types.contains_key("feat") {
            "feat"
        } else {
            r.policy
                .commit
                .types
                .keys()
                .next()
                .context("Configure commit types first")?
                .as_str()
        };
        let kind = self.kind.as_deref().unwrap_or(default_kind);
        let slug = match self.slug {
            Some(slug) => slug,
            None => {
                use std::io::IsTerminal;
                let entered;
                let title = if let Some(value) = ticket["title"].as_str().or(self.title.as_deref())
                {
                    value
                } else if io::stdin().is_terminal() && io::stdout().is_terminal() {
                    entered = workflow::ask("Work title")?;
                    &entered
                } else {
                    anyhow::bail!(
                        "Supply --title 'Describe the change' or --slug NAME to start without a ticket"
                    )
                };
                let words = title
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .filter(|s| !s.is_empty())
                    .take(4)
                    .collect::<Vec<_>>()
                    .join("-")
                    .to_ascii_lowercase();
                ensure!(
                    !words.is_empty(),
                    "Cannot derive a branch name. Supply --slug NAME in lowercase kebab-case."
                );
                words
            }
        };
        let pattern = r
            .policy
            .branch
            .format
            .replace("{type}", kind)
            .replace("{description}", &slug);
        let branch_for = |id: Option<u64>| -> Result<String> {
            let name = if let Some(id) = id {
                pattern.replace("{issue}", &id.to_string())
            } else {
                pattern.clone()
            };
            r.check_branch(&name)?;
            if let Some(id) = id {
                ensure!(
                    number(r, &name)? == id,
                    "Branch pattern changed the ticket number"
                );
            }
            ensure!(
                !r.gitflow() || !name.starts_with("release/"),
                "Use versioner release start for releases"
            );
            ensure!(!name.starts_with('-'), "Invalid branch name");
            git(&["check-ref-format", &format!("refs/heads/{name}")])?;
            Ok(name)
        };
        let draft = tickets && self.issue.is_none();
        let probe = branch_for(if draft { Some(1) } else { self.issue })?;
        let base = if r.gitflow() {
            gitflow::path(&r.policy.branch.main, &probe)?.origin
        } else {
            workflow::target(r)
        };
        let name = if draft { pattern.clone() } else { probe };
        let worktree = self.worktree;
        let path_for = |branch: &str| -> Result<Option<PathBuf>> {
            let Some(path) = &worktree else {
                return Ok(None);
            };
            let root = PathBuf::from(git(&["rev-parse", "--show-toplevel"])?);
            let dir = if let Some(path) = path {
                std::env::current_dir()?.join(path)
            } else {
                root.with_file_name(format!(
                    "{}-{}",
                    root.file_name()
                        .context("Specify a worktree path")?
                        .to_string_lossy(),
                    branch.replace('/', "-")
                ))
            };
            ensure!(
                !dir.try_exists()?,
                "Worktree destination {} exists. Choose a new path with --worktree PATH.",
                dir.display()
            );
            Ok(Some(dir))
        };
        let path = path_for(&name)?;
        if self.apply {
            if worktree.is_none() {
                clean_tree(true)?;
            }
            if tickets {
                repo()?;
            }
            if !draft {
                available(&name)?;
            }
        }
        let head = diagnostics::start_base(base, self.apply, worktree.is_some(), linked)?;
        if !self.apply {
            return Ok(
                json!({"branch":name,"base":base,"head":head,"ticket":ticket,"remote":linked,"created":false,"worktree":path}),
            );
        }
        let id = if draft {
            let url = workflow::submit_ticket(
                ticket["title"].as_str().unwrap(),
                ticket["body"].as_str().unwrap(),
                self.milestone,
            )?;
            Some(
                url.trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .and_then(|n| n.parse().ok())
                    .with_context(|| format!("Check the new issue at {url} before retrying"))?,
            )
        } else {
            self.issue
        };
        let mut open = || -> Result<Value> {
            if let Some(issue) = id
                && draft
            {
                ticket = workflow::issue_by_number(r, &issue.to_string())?;
            }
            let name = branch_for(id)?;
            available(&name)?;
            let path = path_for(&name)?;
            let start = if linked {
                let info = links(id.context("Missing issue for linked branch")?)?;
                ensure_link(&info, &name, base, &head)?
            } else {
                head.clone()
            };
            let track = if linked { "--track" } else { "--no-track" };
            if let Some(dir) = &path {
                git(&[
                    "worktree",
                    "add",
                    track,
                    "-b",
                    &name,
                    dir.to_str().context("Use a UTF-8 worktree path")?,
                    &start,
                ])?;
            } else {
                git(&["switch", track, "-c", &name, &start])?;
            }
            Ok(
                json!({"branch":name,"base":base,"head":head,"ticket":ticket,"remote":linked,"created":true,"worktree":path}),
            )
        };
        if let Some(issue) = id {
            open().with_context(||format!(
                "Issue #{issue} exists. Inspect the branch before retrying versioner start {issue} --apply"
            ))
        } else {
            open()
        }
    }
}

fn available(name: &str) -> Result<()> {
    ensure!(
        git(&["branch", "--list", name])?.is_empty(),
        "Branch {name} already exists. Use git switch {name} or choose another --slug."
    );
    Ok(())
}

pub fn message(r: &Rules, name: &str, msg: &str) -> Result<String> {
    let mut message = msg.trim_end().replace("\r\n", "\n");
    ensure!(!message.is_empty(), "empty commit message");
    if r.policy.github.as_ref().is_some_and(|g| g.reference_issue) {
        let reference = format!("Refs #{}", number(r, name)?);
        if !message.lines().any(|l| l.trim() == reference) {
            let trailers = message.rsplit_once("\n\n").filter(|(_, block)| {
                block.lines().all(|line| {
                    line.starts_with([' ', '\t'])
                        || line.starts_with("BREAKING CHANGE: ")
                        || line.split_once(':').is_some_and(|(key, _)| {
                            !key.is_empty()
                                && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                        })
                })
            });
            if let Some((body, block)) = trailers {
                message = format!("{body}\n\n{reference}\n\n{block}");
            } else {
                message.push_str(&format!("\n\n{reference}"));
            }
        }
    }
    r.check_work(name, &message)?;
    Ok(message)
}

pub fn commit(r: &Rules, msg: Option<String>, dry_run: bool) -> Result<Value> {
    use std::io::IsTerminal;
    let branch = current()?;
    // Reject protected branches before waiting for a pipe or contacting GitHub.
    r.check_branch(&branch)?;
    let files = git(&["diff", "--cached", "--name-only"])?;
    ensure!(!files.is_empty(), "stage your intended changes first");
    let usage = "Provide a commit message with versioner commit -m '...' or pipe a message into versioner commit";
    let msg = match msg {
        Some(text) => text,
        None => {
            ensure!(!io::stdin().is_terminal(), "{usage}");
            io::read_to_string(io::stdin())?
        }
    };
    ensure!(!msg.trim().is_empty(), "{usage}");
    let ticket = check_branch(r, &branch)?;
    let message = message(r, &branch, &msg)?;
    if !dry_run {
        ensure!(current()? == branch, "branch changed during validation");
        git(&["commit", "-m", &message])?;
    }
    Ok(
        json!({"branch":branch,"ticket":ticket,"message":message,"files":files.lines().collect::<Vec<_>>(),"committed":!dry_run}),
    )
}

// A worktree may have started from a newer fetched tip without moving
// the local base in a dirty checkout.
pub(crate) fn target_tip(base: &str) -> Option<String> {
    let local = git(&["rev-parse", "--verify", &format!("refs/heads/{base}")]).ok();
    let remote = git(&[
        "rev-parse",
        "--verify",
        &format!("refs/remotes/origin/{base}"),
    ])
    .ok();
    match (local, remote) {
        (Some(a), Some(b)) if git(&["merge-base", "--is-ancestor", &a, &b]).is_ok() => Some(b),
        (local, remote) => local.or(remote),
    }
}

fn pr_title(r: &Rules, name: &str, base: &str, ticket: &str) -> Result<String> {
    let c = &r.policy.commit;
    let sample = if c.body == policy::Body::Required {
        "\n\nPull request"
    } else {
        ""
    };
    if !name.starts_with("release/")
        && let Some(target) = target_tip(base)
    {
        let range = format!("{target}..HEAD");
        let log = git(&["log", "--no-merges", "--format=%B%x00", &range])?;
        if let Some((_, title)) = log
            .split('\0')
            .filter_map(|msg| {
                let msg = msg.trim_start_matches('\n');
                Some((r.check_work(name, msg).ok()?, msg.lines().next()?))
            })
            .max_by_key(|(bump, _)| *bump)
        {
            return Ok(title.into());
        }
    }
    let kind = if name.starts_with("hotfix/") {
        "fix"
    } else if name.starts_with("release/") {
        "chore"
    } else {
        "feat"
    };
    let kind = c
        .types
        .get_key_value(kind)
        .or_else(|| c.types.iter().find(|(_, b)| **b == Bump::None))
        .or_else(|| c.types.first_key_value())
        .context("missing commit type")?
        .0;
    let scope = c.scopes.first().map(String::as_str).unwrap_or_default();
    let release_title;
    let subject = if r.gitflow() && name.starts_with("release/") {
        let version = &r.branch.captures(name).context("Invalid release branch")?["description"];
        release_title = format!(
            "Release {}",
            r.policy.release.tag_format.replace("{version}", version)
        );
        &release_title
    } else {
        ticket
    };
    let subject = subject
        .chars()
        .take(c.max_subject_length)
        .collect::<String>();
    let mut subject = subject.trim().to_owned();
    if c.no_trailing_period {
        subject = subject.trim_end_matches('.').to_owned();
    }
    if c.lowercase_subject
        && let Some(first) = subject.chars().next()
    {
        subject.replace_range(..first.len_utf8(), &first.to_lowercase().to_string());
    }
    let title = c
        .format
        .replace("{type}", kind)
        .replace("{scope}", scope)
        .replace("{subject}", subject.trim());
    r.check_work(name, &format!("{title}{sample}"))
        .context("Unable to generate a valid PR title")?;
    Ok(title)
}

pub fn finish(
    r: &Rules,
    base: Option<String>,
    create: bool,
    all: bool,
    apply: bool,
) -> Result<Value> {
    let all = all || (base.is_none() && !create);
    let create = create || apply;
    let settings = r.policy.github.as_ref();
    let name = current()?;
    let route = workflow::route(r, name.clone(), base, None)?;
    let dest = route["base"].as_str().context("missing target")?;
    let issue = route["ticket"]["number"].as_str();
    let info = if settings.is_some() && issue.is_some() {
        links(number(r, &name)?)?
    } else {
        Value::Null
    };
    let close_on = settings.map(|g| &g.close_on).unwrap_or(&Close::Manual);
    let single = route["required_bases"]
        .as_array()
        .is_none_or(|a| a.len() == 1);
    let close = single
        && info["default_branch"] == dest
        && match close_on {
            Close::DevelopMerge => dest == workflow::target(r),
            Close::MainMerge => dest == r.policy.branch.main,
            _ => false,
        };
    let keyword = if close { "Closes" } else { "Refs" };
    let mut body = issue
        .map(|id| format!("{keyword} #{id}\n\n"))
        .unwrap_or_default();
    body.push_str(&format!("Source branch: `{name}`"));
    if r.gitflow() {
        body.push_str("\n\nUse **Create a merge commit** to preserve Gitflow ancestry.");
    }
    let fallback = r
        .branch
        .captures(&name)
        .map(|cap| cap["description"].replace('-', " "))
        .unwrap_or_else(|| name.clone());
    let title = pr_title(
        r,
        &name,
        dest,
        route["ticket"]["title"].as_str().unwrap_or(&fallback),
    )?;
    let head = git(&["rev-parse", "HEAD"])?;
    if create {
        repo().context("Opening PRs requires gh auth login and a matching GitHub origin. Run versioner finish to preview locally.")?;
    }
    if apply {
        push_branch(&name, &head)?;
    }
    let bases: Vec<&str> = match route["required_bases"].as_array() {
        Some(items) => items.iter().filter_map(Value::as_str).collect(),
        None => vec![dest],
    };
    let mut targets = Vec::new();
    for target in bases {
        let included = if create && !single {
            let compare = api(&format!("compare/{target}...{head}"))?;
            matches!(compare["status"].as_str(), Some("identical" | "behind"))
        } else {
            target_tip(target)
                .is_some_and(|tip| git(&["merge-base", "--is-ancestor", &head, &tip]).is_ok())
        };
        targets.push(json!({"base":target,"skip":included,"selected":all || target==dest,"reason":if included{"already contains the branch tip"}else{"review PR"}}));
    }
    let linked = info["branches"]
        .as_array()
        .is_some_and(|branches| branches.iter().any(|b| b == &name));
    let link_method = if info.is_null() {
        None
    } else if close {
        Some("default_branch_keyword")
    } else if linked {
        Some("linked_branch")
    } else {
        Some("manual_development_sidebar")
    };
    let mut result = json!({"branch_linked":linked,"route":route,"title":title,"body":body,"issue_url":info["url"],"link_method":link_method,"created":false});
    result["next_step"] = json!(if issue.is_none() {
        "After merging, run versioner sync --apply to update local bases."
    } else if *close_on == Close::Manual {
        "Issue closure is manual."
    } else {
        "After merging, run versioner sync PR to check issue closure."
    });
    if !info.is_null() && !close && !linked {
        result["link_hint"] = info["repair"].clone();
    }
    if !create {
        let mut commands = Vec::new();
        for target in &targets {
            if target["selected"] != true || target["skip"] == true {
                continue;
            }
            if commands.is_empty() {
                commands.push(shlex::try_join([
                    "git",
                    "push",
                    "--no-follow-tags",
                    "origin",
                    &format!("{head}:refs/heads/{name}"),
                ])?);
            }
            commands.push(shlex::try_join([
                "gh",
                "pr",
                "create",
                "--head",
                &name,
                "--base",
                target["base"].as_str().unwrap(),
                "--title",
                &title,
                "--body",
                &body,
            ])?);
        }
        result["commands"] = json!(commands);
    }
    if create {
        clean_tree(true)?;
        ensure!(
            current()? == name
                && api(&format!("git/ref/heads/{name}"))?["object"]["sha"] == head
                && git(&["rev-parse", "HEAD"])? == head,
            "publish this branch at the reviewed commit before creating a PR"
        );
        for target in &mut targets {
            if target["skip"] == true || target["selected"] != true {
                continue;
            }
            let dest = target["base"].as_str().unwrap();
            let (url, created) = open_pr(&name, &head, dest, &title, &body).with_context(|| {
                format!("Check PRs into {dest} before retrying with --base {dest}")
            })?;
            if created {
                result["created"] = json!(true);
            }
            if result["url"].is_null() {
                result["url"] = json!(url);
            }
            target["url"] = json!(url);
        }
    }
    if let Some(id) = issue
        && *close_on != Close::Manual
        && let Some(pr) = result["url"].as_str().and_then(|url| {
            url.trim_end_matches('/')
                .rsplit('/')
                .next()?
                .parse::<u64>()
                .ok()
        })
    {
        result["next_step"] = json!(format!(
            "After merging, run versioner sync {pr} to check issue #{id}. Add --apply to close it."
        ));
    }
    result["targets"] = json!(targets);
    Ok(result)
}

#[derive(clap::Args)]
pub struct Sync {
    /// Merged PR number. Omit to compare base branches with origin
    pub pr: Option<u64>,
    /// Verify that the merged change shipped in this published GitHub release
    #[arg(long, requires = "pr")]
    pub release: Option<String>,
    /// Fast-forward local bases, or close the verified issue when PR is given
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
        let Some(pr_number) = self.pr else {
            return diagnostics::sync(r, self.apply);
        };
        ensure!(
            r.tickets(),
            "Tickets are disabled. Run versioner sync --apply without a PR number to update your branches."
        );
        let settings = config(r)?;
        ensure!(
            settings.close_on != Close::Manual,
            "issue closure is manual"
        );
        let repo = repo()?;
        let pr = api(&format!("pulls/{pr_number}"))?;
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
                    .any(|v| v["url"] == pr["html_url"] && v["number"] == pr_number),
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
            contains(sha, &r.policy.branch.main)?;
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
        Ok(json!({"issue":id,"pr":pr_number,"closed":self.apply,"eligible":true}))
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
        gitflow::path(&r.policy.branch.main, &name)?.origin
    } else {
        workflow::target(r)
    };
    if !info["branches"]
        .as_array()
        .unwrap()
        .iter()
        .any(|b| b == &name)
        && !git(&[
            "ls-remote",
            "--heads",
            "origin",
            &format!("refs/heads/{name}"),
        ])?
        .is_empty()
    {
        return Ok(
            json!({"linked":false,"branch":name,"issue":issue,"url":info["url"],"next_step":info["repair"],"pushed_commits":false}),
        );
    }
    let base_ref = git(&["rev-parse", &format!("refs/heads/{base}")])?;
    git(&["merge-base", "--is-ancestor", &base_ref, "HEAD"])
        .context("review diverged base before linking")?;
    let remote_ref = ensure_link(&info, &name, base, &base_ref)?;
    git(&["merge-base", "--is-ancestor", &remote_ref, "HEAD"])
        .context("linked branch has other work; no upstream changed")?;
    git(&["branch", &format!("--set-upstream-to=origin/{name}"), &name])?;
    Ok(json!({"branch":name,"issue":issue,"linked":true,"pushed_commits":false}))
}

pub(crate) fn ensure_link(info: &Value, name: &str, base: &str, head: &str) -> Result<String> {
    ensure!(info["state"] == "OPEN", "the issue is no longer open");
    let remote = api(&format!("git/ref/heads/{base}"))?;
    ensure!(
        remote["object"]["sha"] == head,
        "local {base} differs from GitHub; review versioner sync first"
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

pub fn publish(r: &Rules, tag: &str, approved: Option<String>, apply: bool) -> Result<Value> {
    let repo = repo()?;
    ensure!(
        r.tag.is_match(tag) && !tag.starts_with('-'),
        "Expected a stable tag matching release.tag_format"
    );
    let reference = format!("refs/tags/{tag}");
    git(&["check-ref-format", &reference])?;
    ensure!(
        git(&["cat-file", "-t", &reference])? == "tag",
        "Expected an annotated release tag"
    );
    let object = git(&["rev-parse", &reference])?;
    let head = git(&["rev-parse", &format!("{object}^{{commit}}")])?;
    let notes = git(&["for-each-ref", "--format=%(contents)", &reference])?;
    ensure!(
        notes.lines().next() == Some(&format!("Release {tag}")),
        "Expected Versioner release notes"
    );
    let main = &r.policy.branch.main;
    git(&[
        "merge-base",
        "--is-ancestor",
        &head,
        &format!("refs/heads/{main}"),
    ])
    .context("Tag must be on the release branch")?;
    if r.gitflow() {
        if git(&["show", "-s", "--format=%P", &head])?
            .split_whitespace()
            .count()
            == 1
        {
            release::verify_published_squash(
                r,
                repo["nameWithOwner"]
                    .as_str()
                    .context("missing repository")?,
                tag,
                &head,
            )?;
        } else {
            gitflow::before_tag(&head)?;
        }
    }
    contains(&head, main)?;
    let mut result = json!({"repository":repo["nameWithOwner"],"tag":tag,"head":head,"notes":notes,"published":false,"assets_included":false});
    if let Some(approved) = &approved {
        ensure!(*approved == head, "Review the current tag commit first");
    }
    if !apply {
        result["next_step"] = json!(format!(
            "Preview only. Run versioner publish {tag} --head {head} --apply to push the tag and publish."
        ));
    }
    if let Some(approved) = approved.filter(|_| apply) {
        ensure!(approved == head, "Review the current tag commit first");
        push_tag(tag, &head, &object)?;
        let url = create_release(tag, &head, &notes, &[])?;
        result["published"] = json!(true);
        result["url"] = json!(url);
    }
    Ok(result)
}

pub(crate) fn push_tag(tag: &str, head: &str, object: &str) -> Result<()> {
    ensure!(
        git(&["remote", "get-url", "--push", "origin"])? == git(&["remote", "get-url", "origin"])?,
        "Check origin push URL before publishing"
    );
    ensure!(
        git(&["rev-parse", &format!("{object}^{{commit}}")])? == head,
        "Tag changed during review"
    );
    git(&[
        "push",
        "--no-follow-tags",
        "origin",
        &format!("{object}:refs/tags/{tag}"),
    ])?;
    Ok(())
}

pub(crate) fn create_release(
    tag: &str,
    head: &str,
    notes: &str,
    files: &[PathBuf],
) -> Result<String> {
    ensure!(
        api(&format!("commits/{tag}"))?["sha"] == head,
        "Remote tag mismatch"
    );
    let mut args = vec![
        "release",
        "create",
        tag,
        "--verify-tag",
        "--title",
        tag,
        "--notes",
        notes,
    ];
    for path in files {
        args.push(path.to_str().context("Expected UTF-8 release file path")?);
    }
    gh(&args).context("The tag exists. Check GitHub Releases before retrying publication.")
}

pub(crate) fn push_branch(name: &str, head: &str) -> Result<()> {
    clean_tree(true)?;
    ensure!(
        current()? == name && git(&["rev-parse", "HEAD"])? == head,
        "Branch changed during review"
    );
    ensure!(
        git(&["remote", "get-url", "--push", "origin"])? == git(&["remote", "get-url", "origin"])?,
        "Verify origin push URL before publishing"
    );
    git(&[
        "push",
        "--no-follow-tags",
        "origin",
        &format!("{head}:refs/heads/{name}"),
    ])?;
    Ok(())
}

pub(crate) fn open_pr(
    name: &str,
    head: &str,
    base: &str,
    title: &str,
    body: &str,
) -> Result<(String, bool)> {
    let open: Vec<Value> = serde_json::from_str(&gh(&[
        "pr",
        "list",
        "--base",
        base,
        "--head",
        name,
        "--json",
        "url,headRefOid,isCrossRepository",
    ])?)?;
    let url = if let Some(pr) = open.first() {
        ensure!(
            open.len() == 1 && pr["headRefOid"] == head && pr["isCrossRepository"] == false,
            "Review existing PRs for {name}"
        );
        pr["url"].as_str().context("missing PR URL")?.to_owned()
    } else {
        gh(&[
            "pr", "create", "--head", name, "--base", base, "--title", title, "--body", body,
        ])?
    };
    Ok((url, open.is_empty()))
}
