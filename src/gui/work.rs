//! Everyday work: start a branch, commit, open pull requests and sync.
use super::map::{At, Change, Snapshot, Stop};
use super::plan::{Fix, Notice, Plan};
use super::runner::{Finished, Request};
use super::*;
use policy::Bump;
use theme::{check, choice, radio};

#[derive(Default)]
pub(super) struct Work {
    /// Changed files in the checkout, from the map's last look at it.
    pub changes: Vec<Change>,
    // Start
    pub kind: String,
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
    closing: bool,
    pr: String,
    tag: String,
}

pub(super) fn option(args: &mut Vec<String>, name: &str, value: &str) {
    if !value.trim().is_empty() {
        args.push(format!("--{name}={}", value.trim()));
    }
}
fn number(value: &str) -> bool {
    value.trim().parse::<u64>().is_ok_and(|n| n > 0)
}
pub(super) fn blank_or_number(value: &str) -> bool {
    value.trim().is_empty() || number(value)
}
pub(super) fn optional_number(ui: &mut Ui, label: &str, value: &mut String) -> bool {
    field(ui, label, value);
    let valid = blank_or_number(value);
    if !valid {
        help(ui, "Enter a number or leave this empty.");
    }
    valid
}
/// Pick a usual type, never one that forces a major release.
fn preselect(value: &mut String, options: &[(String, bool)]) {
    if options.iter().any(|(o, allowed)| o == value && *allowed) {
        return;
    }
    let mut allowed = options.iter().filter(|(_, ok)| *ok).map(|(o, _)| o);
    *value = ["feat", "feature", "fix"]
        .iter()
        .find_map(|usual| options.iter().find(|(o, ok)| o == usual && *ok))
        .map(|(o, _)| o)
        .or_else(|| allowed.find(|o| *o != "breaking"))
        .cloned()
        .unwrap_or_default();
}
fn choose(ui: &mut Ui, label: &str, width: f32, value: &mut String, options: &[(String, bool)]) {
    preselect(value, options);
    let options: Vec<_> = options
        .iter()
        .map(|(o, allowed)| (o.clone(), o.clone(), *allowed))
        .collect();
    choice(ui, label, width, value, &options);
}

/// The largest bump a branch may carry, and why.
fn limit(s: &Snapshot) -> Option<&'static str> {
    if s.facts.hotfix && s.facts.at == At::Work {
        Some("A hotfix can only ship a patch.")
    } else if s.facts.at == At::Release {
        Some("A release branch can only take patch changes.")
    } else {
        None
    }
}
fn types(p: &Policy, s: &Snapshot) -> Vec<(String, bool)> {
    let patch = limit(s).is_some();
    let mut types: Vec<_> = p.commit.types.iter().collect();
    // A major type is the last resort for a preselection.
    types.sort_by_key(|(_, bump)| **bump == Bump::Major);
    types
        .into_iter()
        .map(|(name, bump)| {
            let named = matches!(name.as_str(), "feat" | "breaking");
            (name.clone(), !patch || (*bump <= Bump::Patch && !named))
        })
        .collect()
}
fn kinds(p: &Policy) -> Vec<(String, bool)> {
    if p.workflow.as_ref().is_some_and(|w| w.gitflow) {
        ["feature", "hotfix"].map(|k| (k.to_owned(), true)).into()
    } else {
        p.commit.types.keys().map(|k| (k.clone(), true)).collect()
    }
}
fn tickets(p: &Policy) -> bool {
    p.workflow.as_ref().is_some_and(|w| w.tickets)
}
pub(super) fn files(count: usize) -> String {
    format!("{count} {}", if count == 1 { "file" } else { "files" })
}
fn word(bump: Bump) -> &'static str {
    match bump {
        Bump::Major => "major",
        Bump::Minor => "minor",
        _ => "patch",
    }
}
/// Label and value pairs.
pub(super) fn facts(ui: &mut Ui, rows: &[(&str, String)]) {
    for (name, value) in rows {
        ui.horizontal_top(|ui| {
            ui.allocate_ui(egui::vec2(120., 22.), |ui| {
                ui.set_min_width(120.);
                label(ui, name);
            });
            ui.add(egui::Label::new(value).wrap());
        });
    }
}
pub(super) fn names(list: &Value) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(String::from))
        .collect()
}
pub(super) fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}
/// The short form of a commit ID.
pub(super) fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

impl Work {
    pub fn separate(&mut self) {
        self.worktree = true;
    }
    /// Fill in a title for work that another view proposes.
    pub fn suggest(&mut self, title: &str) {
        self.title = title.into();
        self.existing = false;
    }
    /// Choose values the forms show before anyone picks one.
    pub fn prepare(&mut self, p: &Policy, s: &Snapshot) {
        preselect(&mut self.kind, &kinds(p));
        preselect(&mut self.commit_type, &types(p, s));
        if !p.commit.scopes.contains(&self.scope) {
            self.scope = p.commit.scopes.first().cloned().unwrap_or_default();
        }
    }
    /// Empty a form once its work is done, so it cannot be repeated by accident.
    pub fn finished(&mut self, place: &str) {
        match place {
            "commit" => {
                for text in [&mut self.subject, &mut self.body, &mut self.breaking] {
                    text.clear();
                }
            }
            "start" => {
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
                self.worktree = false;
            }
            "close" => {
                self.pr.clear();
                self.tag.clear();
            }
            _ => {}
        }
    }
    fn included(&self) -> usize {
        let staged = |c: &&Change| c.included() && !c.conflict();
        self.changes.iter().filter(staged).count()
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
        if self.subject.trim().is_empty() || self.included() == 0 {
            return None;
        }
        let message = format!("--message={}", self.message(p));
        Some(Request {
            preview: vec!["commit".into(), "--dry-run".into(), message.clone()],
            apply: vec!["commit".into(), message],
            ..Default::default()
        })
    }
}

impl Editor {
    fn lane(&self, ui: &Ui) -> egui::Color32 {
        let c = colors(ui);
        let f = &self.map.shown.facts;
        match f.at {
            At::Release => c.release,
            _ if f.hotfix => c.hotfix,
            _ => c.feature,
        }
    }

    pub(super) fn start_plan(&self, ui: &Ui, p: &Policy) -> Plan {
        let c = colors(ui);
        let (w, s) = (&self.work, &self.map.shown);
        let tickets = tickets(p);
        let new_issue = tickets && !w.existing;
        let hotfix = s.facts.gitflow && w.kind == "hotfix";
        let color = if hotfix { c.hotfix } else { c.feature };
        let action = if new_issue {
            "Create issue and branch"
        } else {
            "Start work"
        };
        let mut plan = Plan::new("start", color, action);
        plan.live = !tickets;
        let milestone = p.github.as_ref().is_some_and(|g| g.require_milestone);
        let filled = !new_issue
            || (blank_or_number(&w.milestone) && !(milestone && w.milestone.trim().is_empty()));
        plan.request = w.start_request(p).filter(|_| filled).map(Request::json);
        let Some(request) = &plan.request else {
            let missing = if tickets && w.existing {
                "Enter the issue number."
            } else if new_issue && milestone {
                "Fill in the title, goal, acceptance criteria and milestone."
            } else if new_issue {
                "Fill in the title, goal and acceptance criteria."
            } else {
                "Enter a title."
            };
            plan.block(Notice::blocked(missing));
            return plan;
        };
        if let Some(report) = self.runner.plan(request) {
            let branch = text(&report, "branch").replace("{issue}", "NUMBER");
            let base = text(&report, "base");
            let mut local = vec![format!("Create {branch} from {base}")];
            local.push(match report["worktree"].as_str() {
                Some(folder) => format!("Check it out in {folder}"),
                None => "Switch this folder to it".into(),
            });
            plan.group("On this computer", local);
            let mut remote = vec![];
            let ticket = &report["ticket"];
            if new_issue {
                remote.push(format!("Create the issue “{}”", text(ticket, "title")));
            }
            if report["remote"] == true {
                remote.push(format!("Create {branch}, linked to the issue"));
            }
            plan.group("On GitHub", remote);
        }
        // Versioner ignores its own new files when it needs a clean checkout.
        let dirty = w
            .changes
            .iter()
            .filter(|c| c.staged != '?' || !matches!(&*c.path, "versioner.yaml" | "AGENTS.md"))
            .count();
        if dirty > 0 && !w.worktree {
            let count = files(dirty);
            plan.block(if matches!(s.facts.at, At::Work | At::Release) {
                Notice::blocked(format!(
                    "You have {count} with uncommitted changes. Commit first, or use a separate folder."
                ))
                .fix("Go to Commit", Fix::Go(Stop::Commit))
            } else {
                Notice::blocked(format!(
                    "You have {count} with uncommitted changes. Stash them first, or use a separate folder."
                ))
                .fix("Use a separate folder", Fix::Folder)
            });
        }
        plan
    }

    pub(super) fn start_form(&mut self, ui: &mut Ui, p: &Policy) {
        let w = &mut self.work;
        let gitflow = p.workflow.as_ref().is_some_and(|w| w.gitflow);
        if gitflow {
            label(ui, "What kind of work is it?");
            ui.add_space(4.);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 28.;
                let feature = "Feature, starts from develop";
                radio(ui, &mut w.kind, "feature".to_owned(), feature);
                let hotfix = format!("Hotfix, starts from {} and ships as a patch", p.branch.main);
                radio(ui, &mut w.kind, "hotfix".to_owned(), &hotfix);
            });
        } else {
            choose(ui, "Kind of work", 220., &mut w.kind, &kinds(p));
        }
        gap(ui);
        let tickets = tickets(p);
        if tickets {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 28.;
                radio(ui, &mut w.existing, false, "New issue");
                radio(ui, &mut w.existing, true, "Existing issue");
            });
            gap(ui);
        }
        if tickets && w.existing {
            field(ui, "Issue number", &mut w.issue);
        } else {
            field(ui, "Title", &mut w.title);
            if tickets {
                gap(ui);
                field(ui, "Goal", &mut w.goal);
                gap(ui);
                field(ui, "Acceptance criteria", &mut w.acceptance);
                gap(ui);
                if p.github.as_ref().is_some_and(|g| g.require_milestone) {
                    field(ui, "Milestone number", &mut w.milestone);
                } else {
                    let label = "Milestone number (optional)";
                    optional_number(ui, label, &mut w.milestone);
                }
            }
        }
        gap(ui);
        let separate = "Use a separate folder and leave this checkout as it is";
        check(ui, &mut w.worktree, separate);
        if w.worktree {
            gap(ui);
            field(ui, "Folder (optional)", &mut w.directory);
            help(ui, "Left empty, it is created next to this repository.");
        }
        gap(ui);
        ui.collapsing("More options", |ui| {
            field(ui, "Short branch name (optional)", &mut w.slug);
            help(ui, "Lowercase words joined with hyphens.");
        });
    }

    pub(super) fn commit_plan(&self, ui: &Ui, p: &Policy) -> Plan {
        let (w, s) = (&self.work, &self.map.shown);
        let included = w.included();
        let action = if included == 0 {
            "Commit".to_owned()
        } else {
            format!("Commit {}", files(included))
        };
        let mut plan = Plan::new("commit", self.lane(ui), action);
        plan.live = !tickets(p);
        plan.waiting = self.map.staging();
        if w.changes.is_empty() {
            plan.block(Notice::blocked("There is nothing to commit."));
            return plan;
        }
        if !matches!(s.facts.at, At::Work | At::Release) && !p.branch.direct_commits {
            let place = if s.branch.is_empty() {
                "No branch is checked out."
            } else {
                &format!("Commits go on a work branch, not on {}.", s.branch)
            };
            plan.block(Notice::blocked(place).fix("Go to Start", Fix::Go(Stop::Start)));
        }
        if let Some(conflict) = w.changes.iter().find(|c| c.conflict()) {
            let path = &conflict.path;
            plan.block(Notice::blocked(format!(
                "Resolve the conflict in {path} first."
            )));
        }
        if included == 0 {
            plan.block(Notice::blocked("Include at least one file."));
        }
        if w.subject.trim().is_empty() {
            plan.block(Notice::blocked("Enter a subject."));
            return plan;
        }
        if p.commit.body == Body::Required
            && w.body.trim().is_empty()
            && w.breaking.trim().is_empty()
        {
            plan.block(Notice::blocked("Say why this change is needed."));
        }
        let message = w.message(p);
        plan.exact = message.clone();
        let mut paths: Vec<_> = w
            .changes
            .iter()
            .filter(|c| c.included())
            .map(|c| c.path.as_str())
            .collect();
        let more = paths.len().saturating_sub(3);
        paths.truncate(if more == 1 { 4 } else { 3 });
        let mut list = paths.join(", ");
        if more > 1 {
            list.push_str(&format!(" and {more} more"));
        }
        if included > 0 {
            plan.group(
                "On this computer",
                vec![format!("Commit {list} to {}", s.branch)],
            );
        }
        if let Some(Ok(rules)) = &self.rules {
            match rules.check(&message) {
                Err(e) => plan.block(Notice::blocked(sentence(&format!("{e:#}")))),
                Ok(bump) => {
                    if let Some(why) = limit(s)
                        && bump > Bump::Patch
                    {
                        plan.block(Notice::blocked(why));
                    }
                    let line = next_release(s, bump, &w.commit_type);
                    plan.group("Next release", line.into_iter().collect());
                }
            }
        }
        plan.request = w.commit_request(p).map(Request::json);
        plan.check = plan.notice.is_none();
        plan
    }

    pub(super) fn commit_form(&mut self, ui: &mut Ui, p: &Policy) {
        self.changed_files(ui);
        if self.work.changes.is_empty() && self.work.subject.is_empty() {
            return;
        }
        gap(ui);
        let s = &self.map.shown;
        let w = &mut self.work;
        let c = colors(ui);
        ui.horizontal_top(|ui| {
            choose(ui, "Type", 132., &mut w.commit_type, &types(p, s));
            if !p.commit.scopes.is_empty() {
                let scopes: Vec<_> = p.commit.scopes.iter().map(|s| (s.clone(), true)).collect();
                choose(ui, "Scope", 112., &mut w.scope, &scopes);
            }
            ui.vertical(|ui| {
                let length = w.subject.trim().chars().count();
                let limit = p.commit.max_subject_length;
                let width = ui.available_width();
                ui.horizontal(|ui| {
                    ui.set_width(width);
                    label(ui, "Subject");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let color = if length > limit { c.hotfix } else { c.muted };
                        ui.label(R::new(format!("{length} of {limit}")).color(color));
                    });
                });
                ui.add(theme::edit(&mut w.subject)).widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Subject")
                });
            });
        });
        if let Some(why) = limit(s) {
            help(ui, why);
        }
        if p.commit.body == Body::Forbidden {
            return;
        }
        gap(ui);
        let why = if p.commit.body == Body::Required {
            "Why this change?"
        } else {
            "Why this change? (optional)"
        };
        label(ui, why);
        ui.add(
            egui::TextEdit::multiline(&mut w.body)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .margin(12),
        )
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::MultilineTextInput, true, why));
        gap(ui);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            label(ui, "What breaks for users?");
            help(
                ui,
                "Leave empty if nothing does. Filling it in makes the next release a major one.",
            );
        });
        ui.add(theme::edit(&mut w.breaking)).widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::TextInput, true, "What breaks for users?")
        });
    }

    fn changed_files(&mut self, ui: &mut Ui) {
        let c = colors(ui);
        let w = &self.work;
        if w.changes.is_empty() {
            ui.label("There is nothing to commit. Files you edit show up here.");
            return;
        }
        let total = w.changes.len();
        let included = w.included();
        let all = included > 0
            && w.changes
                .iter()
                .all(|c| c.conflict() || (c.included() && c.unstaged == ' '));
        let mut toggles = vec![];
        let mut everything = false;
        ui.horizontal(|ui| {
            let s = if total == 1 { "" } else { "s" };
            label(
                ui,
                &format!("{included} of {total} changed file{s} included"),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let text = if all { "Leave all out" } else { "Include all" };
                if ui.add(secondary(text)).clicked() {
                    everything = !w.changes.iter().any(|c| c.conflict());
                    toggles = w
                        .changes
                        .iter()
                        .filter(|c| !c.conflict())
                        .map(|c| (!all, c.path.clone()))
                        .collect();
                }
            });
        });
        const ROW: f32 = 40.;
        ScrollArea::vertical()
            .id_salt("changes")
            .max_height(ROW * 6.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.;
                for change in &w.changes {
                    let conflict = change.conflict();
                    let mut on = change.included() && change.unstaged == ' ';
                    let state = match (change.staged, change.unstaged) {
                        _ if conflict => "Conflict, resolve it first",
                        ('?', _) => "New",
                        ('A', ' ') => "Added",
                        (' ', 'D') | ('D', _) => "Deleted",
                        (' ', _) | (_, ' ') => "Modified",
                        _ => "Partly staged",
                    };
                    let size = egui::vec2(ui.available_width(), ROW);
                    let (_, rect) = ui.allocate_space(size);
                    let status = ui.painter().text(
                        egui::pos2(rect.right() - 6., rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        state,
                        theme::regular(16.),
                        c.muted,
                    );
                    let mut area = rect;
                    area.set_right(status.left() - 12.);
                    let layout = egui::Layout::left_to_right(egui::Align::Center);
                    let builder = egui::UiBuilder::new().max_rect(area).layout(layout);
                    ui.scope_builder(builder, |ui| {
                        ui.add_enabled_ui(!conflict, |ui| {
                            let response = theme::check_path(ui, &mut on, &change.path);
                            if response.changed() {
                                toggles.push((on, change.path.clone()));
                            }
                        });
                    });
                    let line = egui::Stroke::new(1., c.line);
                    ui.painter().hline(rect.x_range(), rect.bottom(), line);
                }
            });
        for (on, path) in toggles {
            // Show the choice now. The map reads the real state back.
            if let Some(change) = self.work.changes.iter_mut().find(|c| c.path == path) {
                (change.staged, change.unstaged) = match (on, change.staged) {
                    (true, '?') => ('A', ' '),
                    (true, _) => ('M', ' '),
                    (false, 'A') => ('?', '?'),
                    (false, _) => (' ', 'M'),
                };
            }
            if !everything {
                self.map.stage(on, &path);
            }
        }
        if everything {
            self.map.stage(!all, ".");
        }
    }

    pub(super) fn pull_plan(&self, ui: &Ui, _: &Policy) -> Plan {
        let (w, s) = (&self.work, &self.map.shown);
        let mut plan = Plan::new("finish", self.lane(ui), "Push and open");
        let f = &s.facts;
        let promoted = !f.gitflow && s.branch == s.target && s.target != s.main;
        if s.branch.is_empty() || (f.at != At::Work && f.at != At::Release && !promoted) {
            let text = if s.branch.is_empty() {
                "No branch is checked out.".into()
            } else {
                format!("{} is not a work branch.", s.branch)
            };
            plan.check = false;
            plan.block(Notice::blocked(text).fix("Go to Start", Fix::Go(Stop::Start)));
            return plan;
        }
        if f.at == At::Release {
            plan.check = false;
            plan.block(
                Notice::blocked("This is a release branch.")
                    .fix("Go to Release PRs", Fix::Go(Stop::ReleasePrs)),
            );
            return plan;
        }
        if f.at == At::Work && f.unstarted {
            plan.check = false;
            let text = format!("Nothing is committed on {} yet.", s.branch);
            plan.block(Notice::blocked(text).fix("Go to Commit", Fix::Go(Stop::Commit)));
            return plan;
        }
        let mut args = vec!["finish".to_owned()];
        option(&mut args, "base", &w.base);
        let request = Request::guided(args).json();
        if let Some(report) = self.runner.plan(&request) {
            let (open, skipped) = targets(&report);
            let mut lines = vec![];
            if !open.is_empty() {
                lines.push(format!("Push {}", s.branch));
            }
            lines.extend(open.iter().map(|b| format!("Open a pull request into {b}")));
            lines.extend(
                skipped
                    .iter()
                    .map(|b| format!("Skip {b}, which already contains this branch")),
            );
            if open.len() > 1 {
                plan.action = format!("Push and open {} pull requests", open.len());
            }
            if open.is_empty() {
                let text = "Every target already contains this branch.";
                plan.block(Notice::blocked(text).fix("Go to Sync", Fix::Go(Stop::Sync)));
            }
            plan.group("On this computer", vec!["Nothing changes".into()]);
            plan.group("On GitHub", lines);
        }
        plan.request = Some(request);
        plan
    }

    pub(super) fn pull_form(&mut self, ui: &mut Ui, plan: &Plan) {
        let s = &self.map.shown;
        let report = plan.request.as_ref().and_then(|r| self.runner.plan(r));
        if let Some(report) = report {
            let (open, skipped) = targets(&report);
            let method = match text(&report["route"], "method") {
                "squash" => "Squash",
                "rebase" => "Rebase",
                "merge" => "Merge commit",
                _ => "Any",
            };
            let all: Vec<_> = open.into_iter().chain(skipped).collect();
            facts(
                ui,
                &[
                    ("Title", text(&report, "title").into()),
                    ("From", s.branch.clone()),
                    ("Into", all.join(" and ")),
                    ("Merge with", method.into()),
                ],
            );
            gap(ui);
        } else if !s.branch.is_empty() {
            facts(ui, &[("From", s.branch.clone())]);
            gap(ui);
        }
        if s.facts.changed && !s.facts.unstarted && s.facts.at == At::Work {
            let count = files(s.changes.len());
            help(
                ui,
                &format!("{count} with uncommitted changes will not be part of it."),
            );
            gap(ui);
        }
        if s.facts.pushed {
            help(
                ui,
                "This branch is already on GitHub. An open pull request is found and kept.",
            );
            gap(ui);
        }
        help(ui, "Merge on GitHub when the checks pass, then use Sync.");
        gap(ui);
        ui.collapsing("More options", |ui| {
            let label = "Only this target branch (optional)";
            field(ui, label, &mut self.work.base);
        });
    }

    pub(super) fn sync_plan(&self, ui: &Ui, p: &Policy) -> Plan {
        let c = colors(ui);
        let (w, s) = (&self.work, &self.map.shown);
        let color = if s.target == s.main {
            c.main
        } else {
            c.develop
        };
        let settings = p.github.as_ref();
        if let Some(g) = settings.filter(|g| w.closing && g.close_on != github::Close::Manual) {
            let mut plan = Plan::new("close", color, "Close issue");
            let mut args = vec!["sync".to_owned(), w.pr.trim().to_owned()];
            let mut valid = number(&w.pr);
            if g.close_on == github::Close::Release {
                valid &= !w.tag.trim().is_empty();
                option(&mut args, "release", &w.tag);
            }
            if valid {
                let pr = w.pr.trim();
                plan.group("On this computer", vec!["Nothing changes".into()]);
                plan.group(
                    "On GitHub",
                    vec![
                        format!("Check that pull request #{pr} shipped its work"),
                        "Close the issue its branch belongs to".into(),
                    ],
                );
                plan.request = Some(Request::guided(args).json());
            } else {
                plan.block(Notice::blocked("Fill in every field."));
            }
            return plan;
        }
        let mut plan = Plan::new("sync", color, "Update branches");
        let request = Request::guided(vec!["sync".into()]).json();
        if let Some(report) = self.runner.plan(&request) {
            let mut lines = vec![];
            let mut moves = false;
            for row in report["branches"].as_array().into_iter().flatten() {
                let name = text(row, "branch");
                let ahead = s.bases.iter().any(|b| b.name == name && b.ahead);
                let (before, origin) = (row["before"].as_str(), row["origin"].as_str());
                lines.push(match (before, origin) {
                    (_, None) => format!("Leave {name} alone. It is not on origin"),
                    (None, _) => format!("Leave {name} alone. There is no local copy"),
                    (Some(a), Some(b)) if a == b => format!("{name} is up to date"),
                    _ if ahead => {
                        format!("Leave {name} alone. It has commits that are not on origin")
                    }
                    (_, Some(b)) => {
                        moves = true;
                        format!("Move {name} forward to {}", short(b))
                    }
                });
            }
            plan.group("On this computer", lines);
            plan.group("On GitHub", vec!["Nothing changes".into()]);
            if !moves {
                plan.block(Notice {
                    lead: "Not yet.",
                    text: if s.waiting {
                        "There is nothing to update. Merge the pull request on GitHub, then refresh."
                            .into()
                    } else {
                        "There is nothing to update.".into()
                    },
                    fix: None,
                });
            }
        }
        plan.request = Some(request);
        plan
    }

    pub(super) fn sync_form(&mut self, ui: &mut Ui, p: &Policy, plan: &Plan) {
        let s = &self.map.shown;
        // The preview fetched, so it may know of the merge before the map does.
        if s.waiting && plan.notice.is_some() {
            label(ui, "Waiting for the merge on GitHub");
            ui.label(format!(
                "{} is pushed. Merge its pull request, then refresh. If it has none yet, open it first.",
                s.branch
            ));
            gap(ui);
            if ui.add(secondary("Go to Pull request")).clicked() {
                return self.open(Stop::Pull);
            }
            gap(ui);
        }
        let w = &mut self.work;
        let settings = p.github.as_ref();
        let closes = settings
            .map(|g| &g.close_on)
            .filter(|c| **c != github::Close::Manual);
        if let Some(close_on) = closes {
            radio(ui, &mut w.closing, false, "Update local branches");
            radio(
                ui,
                &mut w.closing,
                true,
                "Close an issue after its pull request merged",
            );
            gap(ui);
            if w.closing {
                field(ui, "Pull request number", &mut w.pr);
                if *close_on == github::Close::Release {
                    gap(ui);
                    field(ui, "Published release tag", &mut w.tag);
                }
                return;
            }
        }
        ui.label("Bring your local copies of the shared branches up to date with GitHub. Branches with their own commits are left alone.");
    }
}

/// The targets that still need a pull request, and those that do not.
pub(super) fn targets(report: &Value) -> (Vec<String>, Vec<String>) {
    let name = |t: &Value| text(t, "base").to_owned();
    let all = report["targets"].as_array().into_iter().flatten();
    let chosen: Vec<_> = all.filter(|t| t["selected"] == true).collect();
    let (skip, open): (Vec<&&Value>, Vec<_>) = chosen.iter().partition(|t| t["skip"] == true);
    (
        open.into_iter().map(|t| name(t)).collect(),
        skip.into_iter().map(|t| name(t)).collect(),
    )
}

/// An error as a sentence of its own.
fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    let end = if text.ends_with(['.', '?', '!']) {
        ""
    } else {
        "."
    };
    format!("{}{}{end}", first.unwrap_or_default(), chars.as_str())
}

/// What a commit does to the version that ships next.
fn next_release(s: &Snapshot, bump: Bump, kind: &str) -> Option<String> {
    let current = s.current.as_ref()?;
    let pending = s.bump.unwrap_or(Bump::None);
    let version = crate::next_version(current, pending.max(bump)).ok()?;
    let verb = if bump > pending {
        "Becomes"
    } else {
        "Stays at"
    };
    Some(if bump == Bump::None {
        format!("{verb} {version}. A {kind} commit does not move the version.")
    } else {
        format!("{verb} {version}. This commit is a {} change.", word(bump))
    })
}

/// One line about a command that acted, in the words of its button.
pub(super) fn result(done: &Finished) -> (String, Vec<String>) {
    let report = runner::report(&done.text).unwrap_or_default();
    let mut links = vec![];
    for url in [&report["url"], &report["urls"]] {
        links.extend(url.as_str().map(String::from));
        links.extend(names(url));
    }
    for target in report["targets"].as_array().into_iter().flatten() {
        links.extend(target["url"].as_str().map(String::from));
    }
    links.sort();
    links.dedup();
    let line = match &*done.place {
        "start" => match report["worktree"].as_str() {
            Some(folder) => format!("Started {} in {folder}.", text(&report, "branch")),
            None => format!("Started {}.", text(&report, "branch")),
        },
        "commit" => {
            let title = text(&report, "message").lines().next().unwrap_or_default();
            format!("Committed “{title}”.")
        }
        "finish" | "release pr" => {
            let branch = report["route"]["source"].as_str().unwrap_or("the branch");
            let many = links.len() != 1;
            let what = match (report["created"] == true, many) {
                (true, true) => "opened its pull requests",
                (true, false) => "opened its pull request",
                (false, true) => "found its open pull requests",
                (false, false) => "found its open pull request",
            };
            if done.place == "finish" {
                format!("Pushed {branch} and {what}.")
            } else {
                format!("Pushed the release branch and {what}.")
            }
        }
        "sync" => {
            let rows = report["branches"].as_array().into_iter().flatten();
            let (moved, left): (Vec<_>, Vec<_>) = rows
                .filter(|r| r["status"] != "current")
                .partition(|r| r["status"] == "updated");
            let list = |rows: &[&Value]| {
                let all: Vec<_> = rows.iter().map(|r| text(r, "branch")).collect();
                all.join(" and ")
            };
            match (moved.is_empty(), left.is_empty()) {
                (false, true) => format!("Updated {}.", list(&moved)),
                (false, false) => {
                    format!("Updated {}. Left {} alone.", list(&moved), list(&left))
                }
                (true, false) => format!("Nothing was updated. Left {} alone.", list(&left)),
                (true, true) => "Everything was already up to date.".into(),
            }
        }
        "close" => "Checked the pull request and closed its issue.".into(),
        "release start" => format!("Started {}.", text(&report, "branch")),
        "release tag" if report["published"] == true => {
            format!("Tagged and published {}.", text(&report, "tag"))
        }
        "local tag" => format!("Created the local tag {}.", text(&report, "tag")),
        _ => {
            let summary = text(&report, "summary").lines().next();
            summary.unwrap_or("Done.").to_owned()
        }
    };
    (line, links)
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
        w.changes = map::parse_changes("?? new file.txt\0");
        assert!(w.commit_request(&p).is_none());
        w.changes = map::parse_changes("M  a.txt\0");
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
        let types = ["breaking", "chore", "feat", "fix"].map(|t| (t.to_owned(), true));
        let mut value = String::new();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            choose(ui, "Type", 100., &mut value, &types);
        });
        output.textures_delta.clear();
        assert_eq!(value, "feat");
        let mut value = String::new();
        preselect(&mut value, &types[..2]);
        assert_eq!(value, "chore");
        preselect(&mut value, &types[..1]);
        assert_eq!(value, "");
    }

    #[test]
    fn hotfixes_offer_patch_types_only() -> Result<()> {
        let p = Rules::parse(include_str!("../default.yaml"))?.policy;
        let mut s = Snapshot::default();
        assert!(types(&p, &s).iter().all(|(_, allowed)| *allowed));
        s.facts.hotfix = true;
        s.facts.at = At::Work;
        let mut w = Work {
            commit_type: "feat".into(),
            ..Default::default()
        };
        w.prepare(&p, &s);
        assert_eq!(w.commit_type, "fix");
        Ok(())
    }

    #[test]
    fn drafts_show_the_next_version() {
        let s = Snapshot {
            current: Some(semver::Version::new(1, 2, 0)),
            bump: Some(Bump::Minor),
            ..Default::default()
        };
        let line = |bump| next_release(&s, bump, "docs").unwrap();
        assert!(line(Bump::Patch).starts_with("Stays at 1.3.0."));
        assert!(line(Bump::Minor).starts_with("Stays at 1.3.0."));
        assert!(line(Bump::Major).starts_with("Becomes 2.0.0."));
        assert!(line(Bump::None).contains("docs commit does not move"));
    }
}
