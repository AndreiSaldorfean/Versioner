//! The release steps: start a release, open its pull requests, tag it.
use super::map::{At, Stop};
use super::plan::{Fix, Notice, Plan, Press, bullet, markdown};
use super::runner::Request;
use super::work::{blank_or_number, facts, option, optional_number, short, text};
use super::*;
use policy::{Bump, Strategy};
use theme::{check, radio};

#[derive(Default)]
pub(super) struct Dashboard {
    checks: String,
    view: View,
    /// The readiness report, and the settings it was made for.
    report: Option<Result<Value, String>>,
    loading: Option<Receiver<Result<Value, String>>>,
    asked: String,
    /// Release notes of the tag that is about to go out, with their commit.
    notes: Option<(String, Result<String, String>)>,
    reading: Option<Receiver<(String, Result<String, String>)>>,
    description: String,
    milestone: String,
    bump_cargo: bool,
    base: String,
    allow_build: bool,
    /// Asking once more before creating a local tag.
    pub confirming: bool,
    /// A tag was just created, so the next thing to do is new work.
    pub tagged: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Guided {
    Start,
    Pull,
    Tag,
}

/// The guided step that fits the repository state in a readiness report.
fn guided_step(info: &Value, main: &str) -> Guided {
    let checkout = info["checkout"].as_str().unwrap_or_default();
    if !info["pending_release"].is_null() || (info["branch"] == main && info["tag"].is_string()) {
        Guided::Tag
    } else if checkout.starts_with("release/") {
        Guided::Pull
    } else {
        Guided::Start
    }
}
impl Dashboard {
    pub(super) fn show_policy(&mut self, p: &Policy) {
        self.checks = p.release.required_checks.join(", ");
    }
    /// Read everything again, for example after a command acted.
    pub(super) fn refresh(&mut self) {
        self.report = None;
        self.loading = None;
        self.notes = None;
        self.reading = None;
        self.confirming = false;
    }
    /// Empty the forms once their work is done.
    pub(super) fn finished(&mut self, place: &str) {
        if matches!(place, "release start" | "release pr") {
            self.description.clear();
            self.milestone.clear();
            self.base.clear();
        }
        self.tagged = matches!(place, "release tag" | "local tag");
        self.allow_build = false;
    }
    fn known(&self) -> Option<&Value> {
        self.report.as_ref()?.as_ref().ok()
    }
    /// Keep a readiness report at hand. This may contact origin and GitHub, so
    /// it runs when a step opens, not while typing. Returns true on arrival.
    pub(super) fn follow(&mut self, ctx: &egui::Context, yaml: &str) -> bool {
        let wanted = format!("{:?} {yaml}", self.view);
        if wanted != self.asked {
            self.refresh();
            self.asked = wanted;
        }
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(report) => {
                    self.report = Some(report);
                    self.loading = None;
                    return true;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.loading = None,
                Err(_) => {}
            }
        } else if self.report.is_none() {
            let (tx, rx) = channel();
            self.loading = Some(rx);
            let (ctx, yaml, view) = (ctx.clone(), yaml.to_owned(), self.view);
            std::thread::spawn(move || {
                let report = Rules::parse(&yaml).and_then(|r| inspect_dashboard(&r, view));
                let _ = tx.send(report.map_err(|e| format!("{e:#}")));
                ctx.request_repaint();
            });
        }
        false
    }
    /// Read the notes that go out with `tag` at `head`.
    fn read_notes(&mut self, ctx: &egui::Context, yaml: &str, tag: &str, head: &str) {
        if let Some(rx) = &self.reading {
            if let Ok(notes) = rx.try_recv() {
                self.notes = Some(notes);
                self.reading = None;
            }
            return;
        }
        let key = format!("{tag} {head}");
        if self.notes.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let (tx, rx) = channel();
        self.reading = Some(rx);
        let (ctx, yaml) = (ctx.clone(), yaml.to_owned());
        let (tag, head) = (tag.to_owned(), head.to_owned());
        std::thread::spawn(move || {
            let notes = notes(&yaml, &tag, &head).map_err(|e| format!("{e:#}"));
            let _ = tx.send((key, notes));
            ctx.request_repaint();
        });
    }
}

fn notes(yaml: &str, tag: &str, head: &str) -> Result<String> {
    let r = Rules::parse(yaml)?;
    let reference = format!("refs/tags/{tag}");
    if git(&["rev-parse", "--verify", "--quiet", &reference]).is_ok() {
        // The notes are in the tag's message, below its title.
        let message = git(&["for-each-ref", "--format=%(contents)", &reference])?;
        return Ok(message.lines().skip(1).collect::<Vec<_>>().join("\n"));
    }
    let report = preview_with_main(&r, None, head.into(), head)?;
    Ok(text(&report, "changelog").into())
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum View {
    #[default]
    Auto,
    Develop,
    Current,
}

#[derive(Debug, PartialEq)]
enum Step {
    Prepare,
    Tag,
    Guide(String),
}

fn next_step(flow: bool, main: &str, branch: &str, checkout: &str, ready: bool) -> Step {
    if !ready {
        return Step::Guide(String::new());
    }
    if branch == main {
        return Step::Tag;
    }
    if flow && branch == "develop" && !checkout.starts_with("release/") {
        return Step::Prepare;
    }
    let hint = if !flow {
        format!("Merge your changes into {main}, check it out and refresh to create the tag.")
    } else if branch.starts_with("release/")
        || branch.starts_with("hotfix/")
        || checkout.starts_with("release/")
    {
        format!(
            "Merge the release or hotfix into {main} and develop using merge commits. Then use Tag."
        )
    } else {
        "Merge this work into develop first. Review develop to see what can ship.".into()
    };
    Step::Guide(hint)
}

fn inspect_dashboard(r: &Rules, view: View) -> Result<Value> {
    let checkout = current().context("Check out a branch before releasing.")?;
    let main = &r.policy.branch.main;
    let here = match view {
        View::Current => true,
        View::Develop => false,
        View::Auto => {
            checkout == *main || checkout.starts_with("release/") || checkout.starts_with("hotfix/")
        }
    };
    let mut report = readiness::inspect(r, here)?;
    if view == View::Auto && r.gitflow() && checkout == *main && report["tag"].is_null() {
        report = readiness::inspect(r, false).context(
            "No release pending on the production branch. Check that local develop exists.",
        )?;
    }
    report["checkout"] = json!(checkout);
    if r.gitflow() && report["branch"] == "develop" && report["ready"] == true {
        let version = report["next"].as_str().unwrap();
        let main_ref = format!("refs/heads/{main}");
        if let Ok(tip) = git(&["rev-parse", "--verify", &main_ref])
            && gitflow::before_tag(&tip).is_ok()
            && let Ok(preview) = crate::preview_at(r, None, tip)
            && preview["tag"].is_string()
        {
            report["guide"] = json!(format!(
                "{} is waiting on {main}. Use Tag first.",
                preview["tag"].as_str().unwrap()
            ));
        } else if let Some(existing) = git(&[
            "for-each-ref",
            "--format=%(refname:strip=2)",
            "refs/heads/release/",
        ])?
        .lines()
        .find(|branch| {
            r.branch
                .captures(branch)
                .is_some_and(|c| &c["description"] == version)
        }) {
            report["guide"] = json!(format!(
                "Branch {existing} already exists. Check it out and open its pull requests, or merge them and use Tag."
            ));
        }
    }
    if report["ready"] == true && report["guide"].is_null() {
        let tagging = report["branch"] == *main;
        let preparing = r.gitflow() && report["branch"] == "develop";
        if tagging || preparing {
            let check = clean_tree(!tagging).and_then(|_| {
                if tagging {
                    diagnostics::policy_at(r, report["head"].as_str().unwrap(), main)?;
                }
                Ok(())
            });
            if let Err(e) = check {
                report["ready"] = json!(false);
                let reason = if clean_tree(!tagging).is_err() {
                    "You have uncommitted changes. Commit or stash them first.".into()
                } else {
                    e.to_string()
                };
                report["blockers"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(reason));
            }
        }
    }
    Ok(report)
}

impl Dashboard {
    pub(super) fn settings(&mut self, ui: &mut Ui, p: &mut Policy) {
        let config = &mut p.release;
        label(ui, "When to release");
        let before = config.strategy == Strategy::Milestone;
        let mut planned = before;
        radio(ui, &mut planned, false, "When you decide");
        radio(
            ui,
            &mut planned,
            true,
            "When every issue in a GitHub milestone is done",
        );
        if planned != before {
            config.strategy = if planned {
                Strategy::Milestone
            } else {
                Strategy::Manual
            };
            config.milestone = planned.then_some(1);
        }
        if planned {
            gap(ui);
            label(ui, "Milestone number");
            let number = config.milestone.get_or_insert(1);
            ui.add_sized(
                [120., 44.],
                egui::DragValue::new(number).range(1..=u64::MAX),
            );
            help(ui, "Keep the release ticket outside this milestone.");
        }
        gap(ui);
        field(ui, "Required GitHub checks", &mut self.checks);
        help(
            ui,
            "Optional. Separate the names with commas. All must pass on the released commit.",
        );
        config.required_checks = self
            .checks
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        gap(ui);
        field(ui, "First version", &mut config.initial);
        help(ui, "Used until the first release tag exists.");
        gap(ui);
        field(ui, "Tag pattern", &mut config.tag_format);
        let example = config.tag_format.replace("{version}", "1.2.0");
        help(ui, &format!("Example: {example}"));
        gap(ui);
        check(
            ui,
            &mut config.changelog,
            "Write release notes and CHANGELOG.md with git-cliff",
        );
    }
}

/// Commits by impact, so the reason for the version comes first.
fn by_impact(report: &Value) -> Vec<(&Value, Bump)> {
    let mut all: Vec<_> = report["commits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| Some((c, serde_json::from_value(c["bump"].clone()).ok()?)))
        .collect();
    all.sort_by_key(|(_, bump): &(_, Bump)| std::cmp::Reverse(*bump));
    all
}
fn heading(bump: Bump) -> &'static str {
    match bump {
        Bump::Major => "Major",
        Bump::Minor => "Minor",
        Bump::Patch => "Patch",
        Bump::None => "No change",
    }
}
fn idle(report: &Value) -> bool {
    report["tag"].is_null()
        && report["pending_release"].is_null()
        && report["blockers"] == json!(["No version bump pending"])
}

/// The version, and the one it follows.
fn version(ui: &mut Ui, tag: &str, after: &str) {
    ui.horizontal(|ui| {
        ui.label(R::new(tag).font(theme::extrabold(44.)));
        if !after.is_empty() {
            let text = R::new(format!("follows {after}")).color(colors(ui).muted);
            ui.label(text);
        }
    });
}

impl Editor {
    fn tag_name(&self, p: &Policy, version: &str) -> String {
        p.release.tag_format.replace("{version}", version)
    }

    /// The button that resolves what blocks a report, if one step does.
    fn way_out(&self, notice: Notice, report: &Value, p: &Policy) -> Notice {
        let s = &self.map.shown;
        let next = guided_step(report, &p.branch.main);
        if next == Guided::Tag {
            notice.fix("Go to Tag", Fix::Go(Stop::Tag))
        } else if next == Guided::Pull {
            notice.fix("Go to Release PRs", Fix::Go(Stop::ReleasePrs))
        } else if s.facts.changed && matches!(s.facts.at, At::Work | At::Release) {
            notice.fix("Go to Commit", Fix::Go(Stop::Commit))
        } else if s.facts.behind {
            notice.fix("Go to Sync", Fix::Go(Stop::Sync))
        } else {
            notice
        }
    }

    pub(super) fn release_plan(&self, ui: &Ui, p: &Policy) -> Plan {
        let d = &self.dashboard;
        let mut plan = Plan::new("release start", colors(ui).release, "Start release");
        let tickets = p.workflow.as_ref().is_some_and(|w| w.tickets);
        let mut args = vec!["release".to_owned(), "start".into()];
        option(&mut args, "description", &d.description);
        if tickets {
            option(&mut args, "milestone", &d.milestone);
        }
        if d.bump_cargo && self.map.shown.cargo {
            args.push("--bump-cargo".into());
        }
        let request = Request::guided(args).json();
        plan.check = false;
        let report = match &d.report {
            None => {
                plan.waiting = true;
                return plan;
            }
            Some(Err(error)) => {
                plan.block(Notice::blocked(error));
                return plan;
            }
            Some(Ok(report)) => report,
        };
        if let Some(tag) = report["tag"].as_str() {
            plan.action = format!("Start {tag}");
        }
        if idle(report) {
            let current = self.tag_name(p, text(report, "current"));
            plan.block(Notice::blocked(format!(
                "Nothing merged since {current} moves the version."
            )));
            return plan;
        }
        let blockers: Vec<_> = report["blockers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !blockers.is_empty() {
            let notice = Notice::blocked(blockers.join("\n"));
            plan.block(self.way_out(notice, report, p));
        }
        let branch = text(report, "branch");
        let step = report["guide"]
            .as_str()
            .map(|text| Step::Guide(text.into()))
            .unwrap_or_else(|| {
                let checkout = text(report, "checkout");
                next_step(true, &p.branch.main, branch, checkout, true)
            });
        if let Step::Guide(hint) = &step {
            let notice = Notice::blocked(hint.as_str());
            plan.block(self.way_out(notice, report, p));
        } else if step == Step::Tag {
            let notice = Notice::blocked(format!("You are reviewing {branch}."));
            plan.block(self.way_out(notice, report, p));
        }
        let milestone = p.github.as_ref().is_some_and(|g| g.require_milestone);
        if tickets && (!blank_or_number(&d.milestone) || milestone && d.milestone.trim().is_empty())
        {
            plan.block(Notice::blocked(
                "Enter the milestone number for the release issue.",
            ));
        }
        plan.check = plan.notice.is_none();
        if let Some(report) = self.runner.plan(&request) {
            let head = short(text(&report, "head"));
            let release = match report["branch"].as_str() {
                Some(name) => name.to_owned(),
                None => format!("the release branch for {}", text(&report, "tag")),
            };
            let mut local = vec![format!("Create {release} from develop at {head}")];
            let cargo = &report["cargo"];
            if let Some(files) = cargo["files"].as_array().filter(|f| !f.is_empty()) {
                let files: Vec<_> = files.iter().filter_map(Value::as_str).collect();
                local.push(format!(
                    "Set the version in {} to {}",
                    files.join(" and "),
                    text(cargo, "to")
                ));
            }
            if let Some(file) = report["changelog_file"].as_str() {
                local.push(format!("Write the release notes to {file}"));
            }
            plan.group("On this computer", local);
            let remote = if tickets {
                let title = text(&report, "title");
                let mut lines = vec![format!("Create or reuse the issue “{title}”")];
                if p.github.as_ref().is_some_and(|g| g.link_branches) {
                    lines.push("Create the release branch, linked to the issue".into());
                }
                lines
            } else {
                vec!["Nothing yet".into()]
            };
            plan.group("On GitHub", remote);
        }
        plan.request = Some(request);
        plan
    }

    pub(super) fn release_form(&mut self, ui: &mut Ui, p: &Policy) {
        self.report_view(ui, p);
        gap(ui);
        let d = &mut self.dashboard;
        label(ui, "Description");
        help(ui, "Optional, appears at the top of the pull request.");
        ui.add(theme::edit(&mut d.description))
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Description"));
        if p.workflow.as_ref().is_some_and(|w| w.tickets) {
            gap(ui);
            optional_number(ui, "Milestone for the release issue", &mut d.milestone);
        }
        if self.map.shown.cargo {
            gap(ui);
            let text = "Also set the version in Cargo.toml and Cargo.lock";
            check(ui, &mut d.bump_cargo, text);
        }
        gap(ui);
        ui.collapsing("More options", |ui| {
            label(ui, "Branch to review");
            for (view, text) in [
                (View::Auto, "Whichever comes next"),
                (View::Develop, "develop"),
                (View::Current, "The current branch"),
            ] {
                radio(ui, &mut d.view, view, text);
            }
        });
    }

    /// The readiness report in readable form.
    fn report_view(&mut self, ui: &mut Ui, p: &Policy) {
        let c = colors(ui);
        let report = match &self.dashboard.report {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Reading what is ready to ship…");
                });
                return;
            }
            // The plan panel shows the error.
            Some(Err(_)) => return,
            Some(Ok(report)) => report.clone(),
        };
        if let Some(message) = report["pending_release"]["message"].as_str() {
            // This report has no version plan. The merged release comes first.
            label(ui, "A merged release is waiting for its tag");
            ui.label(message);
            return;
        }
        let branch = text(&report, "branch");
        if branch != "develop" && p.workflow.as_ref().is_some_and(|w| w.gitflow) {
            help(ui, &format!("Reviewing {branch}."));
        }
        let current = self.tag_name(p, text(&report, "current"));
        if let Some(tag) = report["tag"].as_str() {
            version(ui, tag, &current);
        } else {
            version(ui, &current, "");
            ui.label(format!("Nothing merged since {current} moves the version."));
        }
        let commits = by_impact(&report);
        let breaking = commits.iter().filter(|(_, b)| *b == Bump::Major);
        let count = breaking.clone().count();
        if count > 0 {
            let bare = breaking.filter(|(c, _)| !breaking::noted(c)).count();
            ui.horizontal(|ui| {
                let s = if count == 1 { "" } else { "s" };
                let mut line = format!("{count} breaking change{s}.");
                if bare > 0 {
                    line.push_str(&format!(" {bare} without an upgrade note."));
                }
                ui.label(line);
                if theme::link(ui, "Review what breaks").clicked() {
                    self.breaking = true;
                }
            });
        }
        if !commits.is_empty() {
            gap(ui);
            label(ui, "Why this version");
        }
        let top = commits.first().map(|(_, b)| *b);
        for (i, (commit, bump)) in commits.iter().enumerate() {
            let quiet = *bump == Bump::None;
            let color = if quiet { c.muted } else { c.ink };
            let font = if Some(*bump) == top && !quiet {
                theme::semibold(16.)
            } else {
                theme::regular(16.)
            };
            let size = egui::vec2(ui.available_width(), 40.);
            let (_, rect) = ui.allocate_space(size);
            let y = rect.center().y;
            let painter = ui.painter();
            let left = egui::Align2::LEFT_CENTER;
            painter.text(
                egui::pos2(rect.left(), y),
                left,
                heading(*bump),
                font,
                color,
            );
            let mut right = rect.right();
            if i == 0 && !quiet {
                let at = egui::pos2(right, y);
                let align = egui::Align2::RIGHT_CENTER;
                let font = theme::regular(16.);
                right = painter
                    .text(at, align, "sets the version", font, c.ink)
                    .left()
                    - 12.;
            }
            let title = text(commit, "title");
            let area = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 108., rect.top()),
                egui::pos2(right, rect.bottom()),
            );
            let layout = egui::Layout::left_to_right(egui::Align::Center);
            ui.scope_builder(egui::UiBuilder::new().max_rect(area).layout(layout), |ui| {
                let text = R::new(title).font(theme::mono(15.)).color(color);
                ui.add(egui::Label::new(text).truncate())
                    .on_hover_text(format!("{title}\n{}", text_id(commit)));
            });
            let line = egui::Stroke::new(1., c.line);
            ui.painter().hline(rect.x_range(), rect.bottom(), line);
        }
        if let Some(title) = report["milestone"]["title"].as_str() {
            let m = &report["milestone"];
            let total = m["total"].as_u64().unwrap_or(0);
            let done = m["completed"].as_u64().unwrap_or(0);
            gap(ui);
            label(ui, &format!("Milestone {title}"));
            ui.add(
                egui::ProgressBar::new(done as f32 / total.max(1) as f32)
                    .fill(c.line)
                    .text(format!("{done} of {total} issues done")),
            );
            for item in m["issues"].as_array().into_iter().flatten() {
                if item["done"] != true {
                    bullet(
                        ui,
                        &format!("Open: #{} {}", item["number"], text(item, "title")),
                    );
                }
            }
        }
        let checks = report["checks"].as_array().cloned().unwrap_or_default();
        if !checks.is_empty() {
            gap(ui);
            label(ui, "Required checks");
            for check in &checks {
                let state = if check["passed"] == true {
                    "Passed"
                } else {
                    "Missing or failed"
                };
                bullet(ui, &format!("{state}: {}", text(check, "name")));
            }
        }
        let warnings = work::names(&report["warnings"]);
        if !warnings.is_empty() {
            gap(ui);
            label(ui, "Workflow notes");
            for warning in warnings {
                bullet(ui, &warning);
            }
        }
    }

    pub(super) fn prs_plan(&self, ui: &Ui, _: &Policy) -> Plan {
        let (d, s) = (&self.dashboard, &self.map.shown);
        let mut plan = Plan::new("release pr", colors(ui).release, "Push and open");
        if s.facts.at != At::Release {
            plan.check = false;
            plan.block(
                Notice::blocked(
                    "No release branch is checked out. Start a release, or switch to its branch.",
                )
                .fix("Go to Start release", Fix::Go(Stop::Release)),
            );
            return plan;
        }
        let mut args = vec!["release".to_owned(), "pr".into()];
        option(&mut args, "description", &d.description);
        option(&mut args, "base", &d.base);
        let request = Request::guided(args).json();
        if let Some(report) = self.runner.plan(&request) {
            let into = work::names(&report["targets"]);
            let mut lines = vec![format!("Push {}", s.branch)];
            lines.extend(into.iter().map(|b| format!("Open a pull request into {b}")));
            if into.len() > 1 {
                plan.action = format!("Push and open {} pull requests", into.len());
            }
            plan.group("On this computer", vec!["Nothing changes".into()]);
            plan.group("On GitHub", lines);
        }
        plan.request = Some(request);
        plan
    }

    pub(super) fn prs_form(&mut self, ui: &mut Ui, plan: &Plan) {
        let s = &self.map.shown;
        let report = plan.request.as_ref().and_then(|r| self.runner.plan(r));
        if let Some(report) = &report {
            facts(
                ui,
                &[
                    ("Title", text(report, "title").into()),
                    ("From", s.branch.clone()),
                    ("Into", work::names(&report["targets"]).join(" and ")),
                ],
            );
            gap(ui);
        }
        ui.label("Merge every release pull request on GitHub with a merge commit. Keep the release branch until the tag exists.");
        gap(ui);
        let d = &mut self.dashboard;
        field(ui, "Replace the description (optional)", &mut d.description);
        gap(ui);
        ui.collapsing("More options", |ui| {
            field(ui, "Only this target branch (optional)", &mut d.base);
        });
        if let Some(report) = &report {
            gap(ui);
            label(ui, "What the pull requests say");
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                markdown(ui, text(report, "body"), true);
            });
        }
    }

    pub(super) fn tag_plan(&self, ui: &Ui, p: &Policy) -> Plan {
        let d = &self.dashboard;
        let c = colors(ui);
        if d.tagged {
            let mut plan = Plan::new("tagged", c.main, "Start new work");
            plan.heading = "What happens next";
            plan.group(
                "On this computer",
                vec!["Nothing changes until you start new work".into()],
            );
            plan.press = Press::Go(Stop::Start);
            plan.check = false;
            return plan;
        }
        if !self.map.shown.facts.gitflow {
            return self.local_tag_plan(ui, p);
        }
        let mut plan = Plan::new("release tag", c.main, "Tag and publish");
        let mut request = Request::guided(vec!["release".into(), "tag".into()]);
        let commands = p
            .release
            .assets
            .as_ref()
            .is_some_and(|a| !a.build.is_empty() || !a.check.is_empty());
        if commands && d.allow_build {
            request.apply.push("--allow-build".into());
        }
        let request = request.json();
        if let Some(report) = self.runner.plan(&request) {
            match (report["tag"].as_str(), report["head"].as_str()) {
                (Some(tag), Some(_)) => {
                    plan.action = format!("Tag and publish {tag}");
                    let main = &p.branch.main;
                    plan.group(
                        "On this computer",
                        vec![format!("Tag the merge commit on {main} as {tag}")],
                    );
                    let notes = if p.release.changelog {
                        "with its notes"
                    } else {
                        "without notes"
                    };
                    let mut remote = vec![
                        "Push the tag".to_owned(),
                        format!("Publish the {tag} release {notes}"),
                    ];
                    if p.release.assets.is_some() || p.release.package.is_some() {
                        remote.push("Attach the release files".into());
                    }
                    plan.group("On GitHub", remote);
                }
                _ => plan.block(Notice::blocked(
                    text(&report, "summary").lines().next().unwrap_or_default(),
                )),
            }
        }
        if commands && !d.allow_build {
            plan.block(Notice::blocked(
                "Review the build and check commands, then tick the box.",
            ));
        }
        plan.request = Some(request);
        plan
    }

    /// Without Gitflow the tag stays local and asks for a confirmation.
    fn local_tag_plan(&self, ui: &Ui, p: &Policy) -> Plan {
        let d = &self.dashboard;
        let mut plan = Plan::new("local tag", colors(ui).main, "Create local tag");
        plan.check = false;
        let report = match &d.report {
            None => {
                plan.waiting = true;
                return plan;
            }
            Some(Err(error)) => {
                plan.block(Notice::blocked(error));
                return plan;
            }
            Some(Ok(report)) => report,
        };
        let main = &p.branch.main;
        let (branch, head) = (text(report, "branch"), text(report, "head"));
        let Some(tag) = report["tag"].as_str() else {
            let current = self.tag_name(p, text(report, "current"));
            plan.block(Notice::blocked(format!(
                "Nothing merged since {current} moves the version."
            )));
            return plan;
        };
        if report["ready"] != true {
            let notice = Notice::blocked(work::names(&report["blockers"]).join("\n"));
            plan.block(notice);
        }
        let checkout = text(report, "checkout");
        if let Step::Guide(hint) = next_step(false, main, branch, checkout, true) {
            plan.block(Notice::blocked(hint));
        }
        plan.check = plan.notice.is_none();
        let mut request = Request::guided(vec![
            "release".into(),
            format!("--tag={tag}"),
            format!("--head={head}"),
        ]);
        request = request.json();
        plan.action = format!("Create the local tag {tag}…");
        plan.group(
            "On this computer",
            vec![format!("Tag {main} at {head} as {tag}")],
        );
        plan.group("On GitHub", vec!["Nothing yet".into()]);
        if plan.notice.is_none() {
            if d.confirming {
                plan.action = format!("Confirm {tag}");
                plan.notice = Some(
                    Notice {
                        lead: "Please confirm.",
                        text: format!("Create the local tag {tag} on {main} at {head}?"),
                        fix: None,
                    }
                    .fix("Cancel", Fix::Cancel),
                );
            } else {
                plan.press = Press::Confirm;
            }
        }
        plan.request = Some(request);
        plan
    }

    pub(super) fn tag_form(&mut self, ui: &mut Ui, p: &Policy, plan: &Plan) {
        let c = colors(ui);
        if self.dashboard.tagged {
            ui.label(
                "The release is tagged. Update your local branches with Sync, or start new work.",
            );
            return;
        }
        let gitflow = self.map.shown.facts.gitflow;
        let report = if gitflow {
            plan.request.as_ref().and_then(|r| self.runner.plan(r))
        } else {
            self.dashboard.known().cloned()
        };
        let Some(report) = report else {
            if !gitflow && self.dashboard.report.is_none() {
                ui.spinner();
            }
            ui.label("Versioner looks for a merged release or hotfix that has no tag yet.");
            return;
        };
        let (Some(tag), Some(head)) = (report["tag"].as_str(), report["head"].as_str()) else {
            ui.label("Nothing is waiting for a tag. Merge a release or hotfix on GitHub first, then refresh.");
            return;
        };
        version(ui, tag, "");
        let main = &p.branch.main;
        let text = if gitflow {
            format!(
                "This is the step other people see. The tag goes on the merge commit on {main}, and the GitHub release is public as soon as it is published."
            )
        } else {
            format!(
                "This creates the tag on {main} in this repository only. Pushing and publishing are separate commands."
            )
        };
        ui.scope(|ui| {
            ui.set_max_width(620.);
            ui.label(R::new(text).color(c.muted));
        });
        gap(ui);
        label(ui, "Commit");
        ui.add(
            egui::Label::new(R::new(head).font(theme::mono(15.)))
                .wrap()
                .selectable(true),
        );
        if let Some(recipe) = &p.release.assets
            && gitflow
            && !(recipe.build.is_empty() && recipe.check.is_empty())
        {
            gap(ui);
            label(ui, "Commands that run on this computer");
            for line in recipe.build.iter().chain(&recipe.check) {
                let text = R::new(line).font(theme::mono(14.));
                ui.add(egui::Label::new(text).wrap());
            }
            ui.add_space(6.);
            check(
                ui,
                &mut self.dashboard.allow_build,
                "I reviewed the tagged build and check commands and trust them",
            );
        }
        gap(ui);
        label(ui, "Release notes that go out with it");
        if !p.release.changelog {
            ui.label("None. The changelog is turned off under Rules.");
            return;
        }
        let yaml = self.policy_yaml.clone();
        self.dashboard.read_notes(ui.ctx(), &yaml, tag, head);
        let key = format!("{tag} {head}");
        match &self.dashboard.notes {
            Some((k, Ok(notes))) if *k == key => markdown(ui, notes, false),
            Some((k, Err(error))) if *k == key => {
                ui.label(error);
            }
            _ => {
                ui.spinner();
            }
        }
    }

    /// Load the report the visible step needs. The map follows what it fetched.
    pub(super) fn follow_report(&mut self, ctx: &egui::Context) {
        let gitflow = self.map.shown.facts.gitflow;
        let needed = self.breaking
            || (self.stop == Stop::Release && gitflow)
            || (self.stop == Stop::Tag && !gitflow && !self.dashboard.tagged);
        let yaml = self.policy_yaml.clone();
        if needed && !self.unsaved && self.map.loaded && self.dashboard.follow(ctx, &yaml) {
            self.map.refresh();
        }
    }
    pub(super) fn report(&self) -> Option<&Value> {
        self.dashboard.known()
    }
}

fn text_id(commit: &Value) -> &str {
    short(text(commit, "id"))
}

#[test]
fn release_step_does_not_change_reviewed_policy() -> Result<()> {
    let mut p = Rules::parse(include_str!("../default.yaml"))?.policy;
    for strategy in [Strategy::Manual, Strategy::Milestone] {
        p.release.strategy = strategy;
        if p.release.strategy == Strategy::Milestone {
            p.release.milestone = Some(7);
        }
        let yaml = serde_yaml::to_string(&p)?;
        let mut editor = Editor::default();
        editor.show_policy(&p);
        editor.dashboard.report = Some(Ok(
            json!({"head":"a".repeat(40),"branch":"develop","current":"1.0.0","tag":"v1.1.0","commits":[],"checks":[],"blockers":[],"ready":true,"milestone":{"title":"First milestone","total":2,"completed":2,"issues":[]}}),
        ));
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let plan = editor.release_plan(ui, &p);
            assert!(plan.notice.is_none() && plan.check);
            assert_eq!(plan.action, "Start v1.1.0");
            editor.release_form(ui, &p);
            editor.dashboard.settings(ui, &mut p);
        });
        output.textures_delta.clear();
        assert_eq!(yaml, serde_yaml::to_string(&p)?);
        assert!(editor.dashboard.loading.is_none() && !editor.runner.busy());
    }
    Ok(())
}

#[test]
fn release_action_follows_the_reviewed_branch() {
    assert_eq!(
        next_step(true, "master", "master", "master", true),
        Step::Tag
    );
    assert_eq!(
        next_step(true, "main", "develop", "develop", true),
        Step::Prepare
    );
    assert_eq!(
        next_step(true, "main", "develop", "main", true),
        Step::Prepare
    );
    for (branch, checkout, ready) in [
        ("develop", "release/0.1.0", true),
        ("feature/test", "feature/test", true),
        ("main", "main", false),
        ("hotfix/test", "hotfix/test", true),
    ] {
        assert!(matches!(
            next_step(true, "main", branch, checkout, ready),
            Step::Guide(_)
        ));
    }
}

#[test]
fn guided_step_follows_the_repository() {
    let step = |info: Value| guided_step(&info, "main");
    let develop = json!({"branch":"develop","checkout":"develop","tag":"v1.0.0"});
    assert_eq!(step(develop), Guided::Start);
    let release = json!({"branch":"release/1.0.0","checkout":"release/1.0.0","tag":"v1.0.0"});
    assert_eq!(step(release), Guided::Pull);
    let merged = json!({"branch":"main","checkout":"main","tag":"v1.0.0"});
    assert_eq!(step(merged), Guided::Tag);
    let pending = json!({"branch":"develop","checkout":"release/1.0.0","tag":null,"pending_release":{"message":"Untagged"}});
    assert_eq!(step(pending), Guided::Tag);
}

// readiness leaves out the version plan while a merged release has no tag.
#[test]
fn pending_release_report_is_shown() -> Result<()> {
    let p = Rules::parse(include_str!("../default.yaml"))?.policy;
    let mut editor = Editor::default();
    editor.show_policy(&p);
    editor.dashboard.report = Some(Ok(
        json!({"branch":"develop","head":"a".repeat(40),"ready":false,"pending_release":{"tag":"v1.0.0","message":"Release v1.0.0 is untagged"},
        "blockers":["Release v1.0.0 is untagged"],"warnings":[],"tag":null,"next":null,"commits":[],"changelog":"","created":false,"checkout":"develop"}),
    ));
    let ctx = egui::Context::default();
    theme::install(&ctx);
    let mut output = ctx.run_ui(Default::default(), |ui| {
        let plan = editor.release_plan(ui, &p);
        let notice = plan.notice.unwrap();
        assert_eq!(notice.text, "Release v1.0.0 is untagged");
        assert_eq!(notice.fix, Some(("Go to Tag", Fix::Go(Stop::Tag))));
        assert!(!plan.check);
        editor.release_form(ui, &p);
    });
    output.textures_delta.clear();
    assert!(editor.dashboard.loading.is_none());
    Ok(())
}
