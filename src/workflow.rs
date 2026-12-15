use super::*;
use policy::Method;

pub(crate) fn ask(label: &str) -> Result<String> {
    eprint!("{label} > ");
    let mut line = String::new();
    ensure!(io::stdin().read_line(&mut line)? > 0, "input cancelled");
    Ok(line.trim().to_owned())
}
pub(crate) fn yes(label: &str) -> Result<bool> {
    match ask(label)?.as_str() {
        "y" | "yes" => Ok(true),
        "n" | "no" | "" => Ok(false),
        _ => anyhow::bail!("enter y or n"),
    }
}

pub fn configure(path: &std::path::Path, original: String) -> Result<Value> {
    let updated = setup(original.clone())?;
    eprintln!("{updated}");
    let write = yes("Replace versioner.yaml with this preview? Comments will be lost [y/N]")?;
    if write {
        Rules::parse(&updated)?;
        ensure!(
            fs::read_to_string(path)? == original,
            "policy changed during setup"
        );
        fs::write(path, &updated)?;
    }
    Ok(json!({"saved":write,"yaml":updated}))
}

pub fn setup(mut yaml: String) -> Result<String> {
    let mut p: serde_yaml::Value = serde_yaml::from_str(&yaml)?;
    if p["workflow"]["gitflow"].as_bool() == Some(true) {
        p["workflow"]["tickets"] = yes("Require open GitHub issues via gh? [y/N]")?.into();
        if p["workflow"]["tickets"] == false {
            p["github"] = serde_yaml::Value::Null;
        }
        p["branch"]["format"] = if p["workflow"]["tickets"] == true {
            "{type}/{issue}-{description}"
        } else {
            "{type}/{description}"
        }
        .into();
        return Ok(serde_yaml::to_string(&p)?);
    }
    let main = ask(&format!(
        "Release branch [{}]",
        p["branch"]["main"].as_str().context("missing main")?
    ))?;
    let integration = ask("Integration branch [blank for direct PRs to release branch]")?;
    let tickets = yes("Require open GitHub issues via gh? [y/N]")?;
    let merge = ask("Work PR method [squash], merge or rebase")?;
    p["branch"]["direct_commits"] = false.into();
    if !main.is_empty() {
        p["branch"]["main"] = main.into()
    }
    if !tickets {
        p["github"] = serde_yaml::Value::Null;
    }
    if !tickets
        && p["branch"]["format"]
            .as_str()
            .is_some_and(|s| s.contains("{issue}"))
    {
        p["branch"]["format"] = "{type}/{description}".into();
    }
    if tickets {
        p["branch"]["format"] = "{type}/{issue}-{description}".into()
    }
    p["workflow"] = serde_yaml::to_value(
        json!({"integration":(!integration.is_empty()).then_some(integration),"tickets":tickets,"merge":if merge.is_empty(){"squash"}else{&merge}}),
    )?;
    yaml = serde_yaml::to_string(&p)?;
    let r = Rules::parse(&yaml)?;
    for name in [&r.policy.branch.main, target(&r)] {
        git(&["check-ref-format", "--branch", name])?;
    }
    Ok(yaml)
}

pub fn target(r: &Rules) -> &str {
    r.policy
        .workflow
        .as_ref()
        .and_then(|w| w.integration.as_deref())
        .unwrap_or(&r.policy.branch.main)
}

pub(crate) fn gh(args: &[&str]) -> Result<String> {
    let output = Command::new("gh")
        .env("GH_PROMPT_DISABLED", "1")
        .args(args)
        .output()
        .context("install gh and run gh auth login")?;
    ensure!(
        output.status.success(),
        "gh failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn clear(text: &str) -> bool {
    let s = text.trim();
    s.split_whitespace().count() >= 2
        && !s.to_lowercase().starts_with("todo")
        && !s.starts_with("<!--")
}

pub fn issue(r: &Rules, name: &str) -> Result<Value> {
    if !r.policy.workflow.as_ref().is_some_and(|w| w.tickets) {
        return Ok(Value::Null);
    }
    let caps = r.branch.captures(name).context("expected ticket branch")?;
    let id = &caps["issue"];
    issue_by_number(r, id)
}

pub fn issue_by_number(r: &Rules, id: &str) -> Result<Value> {
    let data: Value = serde_json::from_str(&gh(&[
        "api",
        &format!("repos/{{owner}}/{{repo}}/issues/{id}"),
    ])?)?;
    ensure!(
        data["state"] == "open" && data.get("pull_request").is_none(),
        "#{id} must be an open issue"
    );
    if r.policy
        .github
        .as_ref()
        .is_some_and(|g| g.require_milestone)
    {
        ensure!(
            data["milestone"]["number"].is_u64(),
            "#{id} needs a milestone"
        );
    }
    let title = data["title"].as_str().unwrap_or_default();
    let body = data["body"]
        .as_str()
        .unwrap_or_default()
        .replace("\r\n", "\n")
        .replace("### Goal\n", "## Goal\n")
        .replace("### Acceptance criteria\n", "## Acceptance criteria\n");
    let (goal, criteria) = body
        .split_once("\n## Acceptance criteria\n")
        .with_context(|| format!("Issue #{id} needs a ## Acceptance criteria section"))?;
    ensure!(
        clear(title)
            && clear(
                goal.trim()
                    .strip_prefix("## Goal\n")
                    .with_context(|| format!("Issue #{id} needs a ## Goal section"))?
            )
            && clear(criteria.trim().trim_start_matches("- [ ] ")),
        "Issue #{id} needs a descriptive title, goal and acceptance criteria"
    );
    Ok(
        json!({"number":id,"title":title,"body":body,"milestone":data["milestone"]["number"],"url":data["html_url"]}),
    )
}

#[derive(clap::Args)]
pub struct Ticket {
    #[arg(long)]
    pub(crate) title: Option<String>,
    #[arg(long)]
    pub(crate) goal: Option<String>,
    #[arg(long)]
    pub(crate) acceptance: Option<String>,
    #[arg(long)]
    pub(crate) milestone: Option<u64>,
    /// Submit to the current GitHub repository
    #[arg(long)]
    pub(crate) create: bool,
}
impl Ticket {
    pub fn run(self) -> Result<Value> {
        fn field(value: Option<String>, label: &str) -> Result<String> {
            let s = match value {
                Some(s) => s,
                None => ask(label)?,
            };
            ensure!(
                clear(&s) && !s.contains(['\n', '\r']),
                "provide a descriptive single line for {label}"
            );
            Ok(s)
        }
        let title = field(self.title, "Title (verb + outcome)")?;
        let goal = field(self.goal, "What should change and why?")?;
        let acceptance = field(self.acceptance, "How can we verify it?")?;
        let body = format!("## Goal\n{goal}\n\n## Acceptance criteria\n- [ ] {acceptance}");
        let url = if self.create {
            Some(submit_ticket(&title, &body, self.milestone)?)
        } else {
            None
        };
        Ok(json!({"title":title,"body":body,"url":url,"milestone":self.milestone}))
    }
}

pub fn route(
    r: &Rules,
    source: String,
    base: Option<String>,
    method: Option<Method>,
) -> Result<Value> {
    let Some(w) = &r.policy.workflow else {
        let dest = &r.policy.branch.main;
        ensure!(
            &source != dest && base.as_ref().is_none_or(|b| b == dest),
            "Expected a work branch targeting {dest}"
        );
        check_branch(r, &source)?;
        return Ok(json!({"source":source,"base":dest,"method":method,"ticket":null}));
    };
    if w.gitflow {
        return gitflow::route(r, source, base, method);
    }
    let promotion = w.integration.as_ref() == Some(&source);
    let (dest, expected) = if promotion {
        (r.policy.branch.main.as_str(), &Method::Merge)
    } else {
        (target(r), &w.merge)
    };
    ensure!(
        source != dest && base.as_deref().is_none_or(|b| b == dest),
        "expected PR into {dest}"
    );
    ensure!(
        method.as_ref().is_none_or(|m| m == expected),
        "expected {} method",
        serde_json::to_value(expected)?
    );
    let ticket = if promotion {
        Value::Null
    } else {
        check_branch(r, &source)?
    };
    Ok(json!({"source":source,"base":dest,"method":expected,"ticket":ticket}))
}

pub(crate) fn submit_ticket(title: &str, body: &str, milestone: Option<u64>) -> Result<String> {
    let mut args = vec!["issue", "create", "--title", title, "--body", body];
    let label;
    if let Some(id) = milestone {
        let info: Value = serde_json::from_str(&gh(&[
            "api",
            &format!("repos/{{owner}}/{{repo}}/milestones/{id}"),
        ])?)?;
        ensure!(info["state"] == "open", "select an open milestone");
        label = info["title"]
            .as_str()
            .context("missing milestone title")?
            .to_owned();
        args.extend(["--milestone", &label]);
    }
    gh(&args)
}
