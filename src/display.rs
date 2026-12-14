use super::*;
use clap::{CommandFactory, FromArgMatches};

pub const EXAMPLES: &str =
    "Run versioner start --help for branch options and versioner --help-all for the full list.";
const LOCAL: &str = r#"Work without tickets
  versioner start --title "Add CSV export" --apply
  versioner start --title "Add CSV export" --worktree --apply   Separate checkout"#;
const TICKETS: &str = r#"Work with GitHub issues
  versioner start --apply                       New issue and branch
  versioner start 42 --apply                    Existing issue
  versioner start 42 --worktree --apply         Separate checkout"#;

pub fn parse() -> Cli {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() > 1
        && !args
            .iter()
            .any(|a| a == "help" || a == "--help" || a == "-h" || a == "release")
    {
        return Cli::parse_from(args);
    }
    let rules = git(&["rev-parse", "--show-toplevel"])
        .ok()
        .and_then(|root| fs::read_to_string(PathBuf::from(root).join("versioner.yaml")).ok())
        .and_then(|yaml| Rules::parse(&yaml).ok());
    let examples = match rules.as_ref() {
        Some(r) if r.tickets() => TICKETS,
        Some(_) => LOCAL,
        None => {
            "For a new repository run versioner init, or versioner init --github for linked issues."
        }
    };
    let release = if rules.as_ref().is_none_or(Rules::gitflow) {
        "\n\nReleases\n  versioner release start --apply\n  versioner release pr --apply\n  versioner release tag --apply         Push and publish after merging"
    } else {
        ""
    };
    let commit = if rules
        .as_ref()
        .is_some_and(|r| r.policy.commit.body == policy::Body::Required)
    {
        "versioner commit < message.txt        Include a subject, blank line and body"
    } else {
        "versioner commit -m MESSAGE           Commit staged changes"
    };
    let mut cmd=Cli::command().after_help(format!(
        "{examples}\n  {commit}\n  versioner finish --apply              Push and open PRs{release}\n\n\
        Omit --apply to preview start, finish, sync or guided releases.\n\
        Run versioner policy for the rules or versioner --help-all for all commands."
    ));
    if let Some(r) = rules {
        cmd = cmd.mut_subcommand("start", |c| {
            let c = c.after_help(examples);
            if r.tickets() {
                return c;
            }
            let mut c = c
                .about("Start a local branch from the configured base")
                .mut_arg("title", |a| a.help("Title used to derive the branch name"))
                .mut_arg("apply", |a| {
                    a.help("Refresh the base and create the branch")
                });
            for arg in ["issue", "goal", "acceptance", "milestone"] {
                c = c.mut_arg(arg, |a| a.hide(true));
            }
            c
        });
        if !r.tickets() {
            cmd = cmd
                .mut_subcommand("sync", |c| {
                    c.about("Compare base branches with origin")
                        .mut_arg("pr", |a| a.hide(true))
                        .mut_arg("release", |a| a.hide(true))
                        .mut_arg("apply", |a| a.help("Fast-forward local bases"))
                })
                .mut_subcommand("release", |c| {
                    c.mut_subcommand("start", |s| {
                        s.about("Review develop and create a release branch without an issue")
                            .mut_arg("milestone", |a| a.hide(true))
                    })
                });
        }
        if !r.gitflow() {
            cmd = cmd.mut_subcommand("release", |c| {
                c.about("Tag a reviewed local release. Guided steps require Gitflow")
                    .mut_subcommands(|s| s.hide(true))
                    .mut_arg("tag", |a| a.hide(false))
                    .mut_arg("head", |a| a.hide(false))
                    .override_usage("versioner release --tag TAG --head SHA")
                    .after_help("Use versioner preview to review the next tag and commit.")
            });
        }
    }
    Cli::from_arg_matches(&cmd.get_matches_from(args)).unwrap_or_else(|e| e.exit())
}

pub fn commands() -> Value {
    let cli = Cli::command();
    let mut groups = Vec::new();
    for (name, items) in [
        ("Setup", "init configure doctor policy gui"),
        (
            "Branches and pull requests",
            "start commit finish sync ticket branch route links sync-branches",
        ),
        (
            "Releases",
            "release readiness preview prepare candidate publish assets close-milestone",
        ),
        ("Validation and hooks", "validate plan hook"),
    ] {
        let mut rows = Vec::new();
        for item in items.split_whitespace() {
            let cmd = cli.find_subcommand(item).expect("registered command");
            rows.push(json!({"name":item,"about":cmd.get_about().unwrap().to_string()}));
        }
        groups.push(json!({"group":name,"commands":rows}));
    }
    json!(groups)
}

fn list(v: &Value) -> String {
    let mut lines = Vec::new();
    for group in v.as_array().unwrap() {
        lines.push(group["group"].as_str().unwrap().to_owned());
        for cmd in group["commands"].as_array().unwrap() {
            lines.push(format!(
                "  {:18} {}",
                cmd["name"].as_str().unwrap(),
                cmd["about"].as_str().unwrap()
            ));
        }
        lines.push(String::new());
    }
    lines.push("Run versioner <command> --help for options.".into());
    lines.join("\n")
}

fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

pub fn formatter(action: &Action) -> fn(&Value) -> String {
    match action {
        Action::Commands => list,
        Action::Policy => |v| {
            serde_json::from_value::<policy::Policy>(v.clone())
                .map(|p| p.summary())
                .unwrap_or_else(|_| format!("{v:#}"))
        },
        Action::Release { step: Some(_), .. } => |v| field(v, "summary").into(),
        Action::Validate { .. } => |v| match v["bump"].as_str() {
            Some(bump) => format!("Valid commit (version bump: {bump})"),
            None => "Valid merge commit".into(),
        },
        Action::Init { .. } => |v| format!("Created {}\n{}", field(v, "created"), field(v, "next")),
        Action::Start(_) => |v| {
            let ticket = &v["ticket"];
            let mut lines = vec![format!("{} → {}", field(v, "base"), field(v, "branch"))];
            if let Some(id) = ticket["number"].as_str() {
                lines.push(format!("#{id}  {}", field(ticket, "title")));
            } else if !ticket.is_null() {
                lines.push(format!(
                    "{}\n{}",
                    field(ticket, "title"),
                    field(ticket, "body")
                ));
            }
            if let Some(path) = v["worktree"].as_str() {
                lines.push(format!("Worktree  {path}"));
                if v["created"] == true {
                    return lines.join("\n");
                }
            }
            lines.push(
                if v["created"] == true {
                    "Switched to the work branch."
                } else {
                    "Preview only. Add --apply to start."
                }
                .into(),
            );
            lines.join("\n")
        },
        Action::Commit { .. } => |v| {
            let status = if v["committed"] == true {
                "Committed"
            } else {
                "Preview only"
            };
            let files = v["files"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n  ");
            format!(
                "{status} on {}\n{}\n  {files}",
                field(v, "branch"),
                field(v, "message")
            )
        },
        Action::Finish { .. } => {
            |v| {
                if let Some(summary) = v["summary"].as_str() {
                    return summary.into();
                }
                let mut lines = vec![field(v, "title").to_owned(), field(v, "body").to_owned()];
                for target in v["targets"].as_array().unwrap() {
                    if target["selected"] == true {
                        lines.push(format!(
                            "{} → {}  {}",
                            field(&v["route"], "source"),
                            field(target, "base"),
                            target["url"].as_str().unwrap_or(field(target, "reason"))
                        ));
                    }
                }
                if let Some(hint) = v["link_hint"].as_str() {
                    lines.push(hint.into());
                }
                if v["url"].is_string() {
                    lines.push(field(v, "next_step").into())
                } else if v["targets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|t| t["selected"] == true && t["skip"] == false)
                {
                    lines.push("Preview only. Run versioner finish --apply to push and open the selected PRs.".into());
                    if v["route"]["ticket"].is_null()
                        && let Some(commands) = v["commands"].as_array()
                    {
                        lines.push("Manual commands".into());
                        lines.extend(commands.iter().filter_map(Value::as_str).map(str::to_owned));
                    }
                }
                lines.join("\n")
            }
        }
        Action::Doctor => |v| {
            let mut lines = Vec::new();
            for row in v["branches"].as_array().unwrap() {
                let status = if row["in_sync"] == true {
                    "up to date"
                } else if let Some(e) = row["remote_error"].as_str() {
                    e
                } else if row["local"].is_null() {
                    "missing locally"
                } else if row["origin"].is_null() {
                    "missing on origin"
                } else {
                    "differs from origin. Check versioner sync"
                };
                lines.push(format!("{}  {status}", field(row, "branch")));
                if let Some(e) = row["policy_error"].as_str() {
                    lines.push(e.into());
                }
            }
            lines.push(format!(
                "GitHub CLI  {}",
                if v["gh_authenticated"] == true {
                    "signed in"
                } else {
                    "check gh auth status"
                }
            ));
            let github = &v["github"];
            if let Some(error) = github["error"].as_str() {
                lines.push(error.into());
            }
            if let Some(warnings) = github["warnings"].as_array() {
                lines.extend(warnings.iter().filter_map(Value::as_str).map(str::to_owned));
            }
            lines.join("\n")
        },
        Action::Sync(_) => |v| {
            if let Some(branches) = v["branches"].as_array() {
                return branches
                    .iter()
                    .map(|b| format!("{}  {}", field(b, "branch"), field(b, "status")))
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            let status = if v["closed"] == true || v["already_closed"] == true {
                "closed"
            } else {
                "eligible for closure. Add --apply to close it"
            };
            format!("Issue #{} is {status}", v["issue"])
        },
        _ => |v| format!("{v:#}"),
    }
}

#[test]
fn full_help_lists_each_command_once() {
    let cli = Cli::command();
    cli.clone().debug_assert();
    let mut expected = cli
        .get_subcommands()
        .map(|cmd| cmd.get_name())
        .filter(|name| *name != "commands")
        .collect::<Vec<_>>();
    let groups = commands();
    let mut actual = groups
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["commands"].as_array().unwrap())
        .map(|cmd| field(cmd, "name"))
        .collect::<Vec<_>>();
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected);
}
