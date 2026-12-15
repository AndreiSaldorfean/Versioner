//! Everyday work: start a branch, commit, open pull requests and sync.
use super::runner::Request;
use super::*;

#[derive(Clone, Copy, Default, PartialEq)]
enum Tab {
    #[default]
    Start,
    Commit,
    Pull,
    Sync,
    Doctor,
}

#[derive(Debug, PartialEq)]
struct Change {
    staged: char,
    unstaged: char,
    path: String,
}

#[derive(Default)]
pub(super) struct Work {
    tab: Tab,
    loaded: bool,
    branch: String,
    changes: Vec<Change>,
    error: String,
    // Start
    kind: String,
    existing: bool,
    issue: String,
    title: String,
    goal: String,
    acceptance: String,
    milestone: String,
    slug: String,
    worktree: bool,
    directory: String,
    // Commit
    commit_type: String,
    scope: String,
    subject: String,
    body: String,
    breaking: String,
    // Pull request and sync
    base: String,
    pr: String,
    tag: String,
}

fn parse_changes(status: &str) -> Vec<Change> {
    status
        .split('\0')
        .filter_map(|entry| {
            let mut chars = entry.chars();
            let (staged, unstaged) = (chars.next()?, chars.next()?);
            Some(Change {
                staged,
                unstaged,
                path: entry.get(3..)?.to_owned(),
            })
        })
        .collect()
}

fn option(args: &mut Vec<String>, name: &str, value: &str) {
    if !value.trim().is_empty() {
        args.push(format!("--{name}={}", value.trim()));
    }
}
fn number(value: &str) -> bool {
    value.trim().parse::<u64>().is_ok_and(|n| n > 0)
}
pub(super) fn optional_number(ui: &mut Ui, label: &str, value: &mut String) -> bool {
    field(ui, label, value);
    let valid = value.trim().is_empty() || number(value);
    if !valid {
        ui.colored_label(colors(ui).release, "Enter a number or leave this empty.");
    }
    valid
}
fn choose<'a>(
    ui: &mut Ui,
    label: &str,
    value: &mut String,
    options: impl Iterator<Item = &'a String>,
) {
    let options = options.collect::<Vec<_>>();
    if !options.contains(&&*value) {
        // The first type can be breaking. Never preselect a major bump.
        *value = ["feat", "fix"]
            .iter()
            .find_map(|usual| options.iter().find(|o| o == &usual))
            .or(options.first())
            .map(|s| s.to_string())
            .unwrap_or_default();
    }
    egui::ComboBox::from_label(label)
        .selected_text(value.as_str())
        .show_ui(ui, |ui| {
            for o in options {
                ui.selectable_value(value, o.clone(), o);
            }
        });
}

impl Work {
    pub fn refresh(&mut self) {
        self.loaded = false;
    }
    /// Empty a form once its work is done, so it cannot be repeated by accident.
    pub fn finished(&mut self, runner: &runner::Runner) {
        if runner.succeeded("commit") {
            for text in [&mut self.subject, &mut self.body, &mut self.breaking] {
                text.clear();
            }
        }
        if runner.succeeded("start") {
            for text in [
                &mut self.issue,
                &mut self.title,
                &mut self.goal,
                &mut self.acceptance,
                &mut self.milestone,
                &mut self.slug,
                &mut self.directory,
            ] {
                text.clear();
            }
        }
    }
    fn root() -> Result<String> {
        git(&["rev-parse", "--show-toplevel"])
    }
    fn load(&mut self) {
        self.branch = current().unwrap_or_default();
        let status = Self::root().and_then(|root| {
            git(&[
                "-C",
                &root,
                "status",
                "--porcelain=v1",
                "-z",
                "--no-renames",
                "--untracked-files=all",
            ])
        });
        match status {
            Ok(text) => self.changes = parse_changes(&text),
            Err(e) => self.error = e.to_string(),
        }
        self.loaded = true;
    }
    fn stage(&mut self, staged: bool, path: &str) {
        let action: &[&str] = if staged {
            &["add", "-A"]
        } else {
            &["reset", "-q"]
        };
        let result = Self::root().and_then(|root| {
            let mut args = vec!["-C", &root, "--literal-pathspecs"];
            args.extend(action);
            args.extend(["--", path]);
            git(&args)
        });
        self.error = result.err().map(|e| e.to_string()).unwrap_or_default();
        self.loaded = false;
    }

    fn start_request(&self, p: &Policy) -> Option<Request> {
        let tickets = p.workflow.as_ref().is_some_and(|w| w.tickets);
        let mut args = vec!["start".to_owned()];
        if tickets && self.existing {
            if !number(&self.issue) {
                return None;
            }
            args.push(self.issue.trim().into());
        } else {
            if self.title.trim().is_empty() {
                return None;
            }
            option(&mut args, "title", &self.title);
            if tickets {
                if self.goal.trim().is_empty() || self.acceptance.trim().is_empty() {
                    return None;
                }
                option(&mut args, "goal", &self.goal);
                option(&mut args, "acceptance", &self.acceptance);
                option(&mut args, "milestone", &self.milestone);
            }
        }
        option(&mut args, "kind", &self.kind);
        option(&mut args, "slug", &self.slug);
        if self.worktree {
            args.push(if self.directory.trim().is_empty() {
                "--worktree".into()
            } else {
                format!("--worktree={}", self.directory.trim())
            });
        }
        Some(Request::guided(args))
    }

    fn message(&self, p: &Policy) -> String {
        let mut text = p
            .commit
            .format
            .replace("{type}", &self.commit_type)
            .replace("{scope}", &self.scope)
            .replace("{subject}", self.subject.trim());
        for part in [
            self.body.trim().to_owned(),
            if self.breaking.trim().is_empty() {
                String::new()
            } else {
                format!("BREAKING CHANGE: {}", self.breaking.trim())
            },
        ] {
            if !part.is_empty() {
                text.push_str("\n\n");
                text.push_str(&part);
            }
        }
        text
    }

    fn commit_request(&self, p: &Policy) -> Option<Request> {
        if self.subject.trim().is_empty()
            || !self.changes.iter().any(|c| !matches!(c.staged, ' ' | '?'))
        {
            return None;
        }
        let message = format!("--message={}", self.message(p));
        Some(Request {
            preview: vec!["commit".into(), "--dry-run".into(), message.clone()],
            apply: vec!["commit".into(), message],
            ..Default::default()
        })
    }

    fn files(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let staged = self
                .changes
                .iter()
                .filter(|c| !matches!(c.staged, ' ' | '?'))
                .count();
            ui.strong(format!(
                "Changed files   /   {staged} of {} staged",
                self.changes.len()
            ));
            if ui.small_button("Refresh").clicked() {
                self.loaded = false;
            }
            if !self.changes.is_empty() {
                if ui.small_button("Stage all").clicked() {
                    self.stage(true, ".");
                }
                if ui.small_button("Unstage all").clicked() {
                    self.stage(false, ".");
                }
            }
        });
        if self.changes.is_empty() {
            ui.label("No changes. Edit files in your editor, then refresh.");
            return;
        }
        let mut toggle = None;
        ScrollArea::vertical()
            .id_salt("changes")
            .max_height(170.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for c in &self.changes {
                    let conflict = c.staged == 'U'
                        || c.unstaged == 'U'
                        || matches!((c.staged, c.unstaged), ('A', 'A') | ('D', 'D'));
                    let mut on = !matches!(c.staged, ' ' | '?') && c.unstaged == ' ';
                    let state = match (c.staged, c.unstaged) {
                        _ if conflict => "conflict, resolve it first",
                        ('?', _) => "new",
                        ('A', ' ') => "added",
                        (' ', 'D') | ('D', _) => "deleted",
                        (' ', _) | (_, ' ') => "modified",
                        _ => "partly staged",
                    };
                    if ui
                        .add_enabled(
                            !conflict,
                            egui::Checkbox::new(&mut on, format!("{}   ({state})", c.path)),
                        )
                        .changed()
                    {
                        toggle = Some((on, c.path.clone()));
                    }
                }
            });
        if let Some((on, path)) = toggle {
            self.stage(on, &path);
        }
    }
}

impl Editor {
    pub(super) fn work(&mut self, ui: &mut Ui, p: &Policy) {
        let enabled = self.ready(ui);
        let gitflow = p.workflow.as_ref().is_some_and(|w| w.gitflow);
        let tickets = p.workflow.as_ref().is_some_and(|w| w.tickets);
        let w = &mut self.work;
        let first = w.branch.is_empty() && !w.loaded;
        let focused = ui.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::WindowFocused(true)))
        });
        if !w.loaded || focused {
            w.load();
            // Open the step that fits the checkout.
            if first
                && Rules::parse(&self.policy_yaml).is_ok_and(|r| r.check_branch(&w.branch).is_ok())
                && w.branch != p.branch.main
            {
                w.tab = if w.changes.is_empty() {
                    Tab::Pull
                } else {
                    Tab::Commit
                };
            }
        }
        ui.horizontal(|ui| {
            ui.label("On branch");
            ui.label(
                R::new(if w.branch.is_empty() {
                    "none, detached checkout"
                } else {
                    &w.branch
                })
                .monospace()
                .color(if gitflow && w.branch == "develop" {
                    colors(ui).develop
                } else if w.branch == p.branch.main {
                    colors(ui).main
                } else {
                    colors(ui).feature
                }),
            );
        });
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Tab::Start, "1  Start"),
                (Tab::Commit, "2  Commit"),
                (Tab::Pull, "3  Pull request"),
                (Tab::Sync, "4  Sync"),
                (Tab::Doctor, "Doctor"),
            ] {
                ui.selectable_value(&mut w.tab, tab, label);
            }
        });
        if !w.error.is_empty() {
            ui.colored_label(colors(ui).hotfix, &w.error);
        }
        ui.separator();
        match w.tab {
            Tab::Start => {
                ui.label("Create a branch for new work from the up-to-date base branch.");
                let kinds = if gitflow {
                    vec!["feature".to_owned(), "hotfix".to_owned()]
                } else {
                    p.commit.types.keys().cloned().collect()
                };
                choose(ui, "Kind of work", &mut w.kind, kinds.iter());
                if gitflow && w.kind == "hotfix" {
                    ui.small(format!(
                        "Starts from {} and ships as a patch. Use a feature for larger changes.",
                        p.branch.main
                    ));
                }
                let mut valid = true;
                if tickets {
                    ui.horizontal(|ui| {
                        ui.selectable_value(&mut w.existing, false, "New issue");
                        ui.selectable_value(&mut w.existing, true, "Existing issue");
                    });
                }
                if tickets && w.existing {
                    field(ui, "Issue number", &mut w.issue);
                } else {
                    field(ui, "Title", &mut w.title);
                    if tickets {
                        field(ui, "Goal", &mut w.goal);
                        field(ui, "Acceptance criteria", &mut w.acceptance);
                        let label = if p.github.as_ref().is_some_and(|g| g.require_milestone) {
                            "Milestone number"
                        } else {
                            "Milestone number (optional)"
                        };
                        valid = optional_number(ui, label, &mut w.milestone);
                    }
                }
                ui.collapsing("More options", |ui| {
                    field(ui, "Short branch name (optional)", &mut w.slug);
                    ui.checkbox(
                        &mut w.worktree,
                        "Use a separate checkout in a new directory",
                    );
                    if w.worktree {
                        field(ui, "Directory (optional)", &mut w.directory);
                    }
                });
                let action = if tickets && !w.existing {
                    "Create issue and branch"
                } else {
                    "Start work"
                };
                let request = w.start_request(p).filter(|_| valid);
                self.runner.show(ui, "start", request, action, enabled);
            }
            Tab::Commit => {
                let idle = enabled && !self.runner.busy();
                ui.add_enabled_ui(idle, |ui| w.files(ui));
                ui.separator();
                ui.horizontal(|ui| {
                    choose(ui, "Type", &mut w.commit_type, p.commit.types.keys());
                    if !p.commit.scopes.is_empty() {
                        choose(ui, "Scope", &mut w.scope, p.commit.scopes.iter());
                    }
                });
                field(ui, "Subject", &mut w.subject);
                let length = w.subject.trim().chars().count();
                let limit = p.commit.max_subject_length;
                ui.colored_label(
                    if length > limit {
                        colors(ui).release
                    } else {
                        colors(ui).muted
                    },
                    format!("{length} of {limit} characters"),
                );
                if p.commit.body != Body::Forbidden {
                    ui.strong(if p.commit.body == Body::Required {
                        "Body"
                    } else {
                        "Body (optional)"
                    });
                    ui.add(
                        egui::TextEdit::multiline(&mut w.body)
                            .desired_rows(3)
                            .desired_width(f32::INFINITY)
                            .margin(8),
                    );
                    field(
                        ui,
                        "What breaks for users (optional, makes this a major release)",
                        &mut w.breaking,
                    );
                }
                let request = w.commit_request(p);
                if request.is_none() {
                    ui.small("Stage at least one file and enter a subject.");
                }
                self.runner.show(ui, "commit", request, "Commit", enabled);
            }
            Tab::Pull => {
                ui.label("Push this branch and open every pull request it needs.");
                field(ui, "Only this target branch (optional)", &mut w.base);
                let mut args = vec!["finish".to_owned()];
                option(&mut args, "base", &w.base);
                let request = Request::guided(args);
                self.runner
                    .show(ui, "finish", Some(request), "Push and open", enabled);
                ui.small("Merge on GitHub with a merge commit in Gitflow, then use Sync.");
            }
            Tab::Sync => {
                ui.strong("Local branches");
                ui.label("Compare your base branches with GitHub and fast-forward them.");
                let request = Request::guided(vec!["sync".into()]);
                self.runner
                    .show(ui, "sync", Some(request), "Update branches", enabled);
                if let Some(g) = p
                    .github
                    .as_ref()
                    .filter(|g| g.close_on != github::Close::Manual)
                {
                    ui.separator();
                    ui.strong("Close an issue after its pull request merged");
                    field(ui, "Pull request number", &mut w.pr);
                    let mut args = vec!["sync".to_owned(), w.pr.trim().to_owned()];
                    let mut valid = number(&w.pr);
                    if g.close_on == github::Close::Release {
                        field(ui, "Published release tag", &mut w.tag);
                        valid &= !w.tag.trim().is_empty();
                        option(&mut args, "release", &w.tag);
                    }
                    let request = valid.then(|| Request::guided(args));
                    self.runner
                        .show(ui, "close", request, "Close issue", enabled);
                }
            }
            Tab::Doctor => {
                ui.label("Check branches, policy and GitHub settings.");
                let request = Request {
                    preview: vec!["doctor".into()],
                    ..Default::default()
                };
                self.runner
                    .show(ui, "doctor", Some(request), "Run checks", enabled);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parses(request: &Request) {
        for args in [&request.preview, &request.apply] {
            if !args.is_empty() {
                let args = std::iter::once("versioner").chain(args.iter().map(String::as_str));
                Cli::try_parse_from(args).map(|_| ()).unwrap();
            }
        }
    }

    #[test]
    fn forms_build_valid_commands() -> Result<()> {
        let mut p = Rules::parse(include_str!("../default.yaml"))?.policy;
        let mut w = Work {
            kind: "feature".into(),
            worktree: true,
            commit_type: "feat".into(),
            scope: "core".into(),
            ..Default::default()
        };
        assert!(w.start_request(&p).is_none());
        w.title = "--odd title".into();
        let request = w.start_request(&p).unwrap();
        parses(&request);
        assert_eq!(request.apply.last().unwrap(), "--apply");
        p.workflow.as_mut().unwrap().tickets = true;
        assert!(w.start_request(&p).is_none());
        w.existing = true;
        w.issue = "42".into();
        w.directory = "../copy".into();
        parses(&w.start_request(&p).unwrap());

        w.subject = "Add export".into();
        w.body = "Why".into();
        w.breaking = "Call open() first".into();
        assert!(w.commit_request(&p).is_none());
        w.changes = parse_changes("?? new file.txt\0");
        assert!(w.commit_request(&p).is_none());
        w.changes = parse_changes("M  a.txt\0");
        let request = w.commit_request(&p).unwrap();
        parses(&request);
        assert!(request.preview.contains(&"--dry-run".to_owned()));
        assert_eq!(
            w.message(&p),
            "feat(core): Add export\n\nWhy\n\nBREAKING CHANGE: Call open() first"
        );
        Ok(())
    }

    #[test]
    fn breaking_is_never_preselected() {
        let types = ["breaking", "chore", "feat", "fix"].map(String::from);
        let mut value = String::new();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            choose(ui, "Type", &mut value, types.iter());
        });
        output.textures_delta.clear();
        assert_eq!(value, "feat");
    }

    #[test]
    fn status_entries_keep_their_paths() {
        let changes = parse_changes(" M a b.txt\0MM src/é.rs\0?? new\0");
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[0].path, "a b.txt");
        assert_eq!((changes[1].staged, changes[1].unstaged), ('M', 'M'));
        assert_eq!(changes[1].path, "src/é.rs");
        assert!(parse_changes("").is_empty());
    }
}
