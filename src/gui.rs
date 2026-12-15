mod commands;
mod integration;
mod packaging;
mod releases;
mod runner;
mod work;
use super::*;
use eframe::egui::{self, Button, Color32 as C, Frame, Panel, RichText as R, ScrollArea, Ui};
use policy::{Body, Method, Policy, Workflow};
use std::sync::mpsc::{Receiver, channel};

const MINT: C = C::from_rgb(99, 225, 192);
const DARK: C = C::from_rgb(15, 21, 31);
const CARD: C = C::from_rgb(30, 40, 55);
const PAGES: [&str; 9] = [
    "Work",
    "Releases",
    "All commands",
    "Git workflow",
    "Commit rules",
    "GitHub integration",
    "Release rules",
    "Release package",
    "Agent guide",
];
/// The first pages act on the repository. The rest edit the policy.
const SETTINGS: usize = 3;

#[derive(Default)]
struct Editor {
    page: usize,
    focus: usize,
    kind: String,
    scopes: String,
    title: String,
    goal: String,
    criteria: String,
    confirm: bool,
    save: bool,
    check_tests: bool,
    review: bool,
    integration: integration::Integration,
    dashboard: releases::Dashboard,
    packaging: packaging::Settings,
    runner: runner::Runner,
    work: work::Work,
    commands: commands::Commands,
    /// The policy on screen, and whether it differs from the saved file.
    policy_yaml: String,
    unsaved: bool,
    output: String,
    notice: String,
    pending: Option<Receiver<String>>,
}
struct App {
    path: PathBuf,
    original: String,
    saved_policy: String,
    policy: Policy,
    editor: Editor,
}
pub fn open(
    path: PathBuf,
    original: String,
    r: Rules,
    releases: bool,
    github: bool,
    package: bool,
) -> Result<Value> {
    let editor = Editor {
        page: if package {
            7
        } else if releases {
            1
        } else if github {
            5
        } else {
            0
        },
        scopes: r.policy.commit.scopes.join(", "),
        review: true,
        dashboard: releases::Dashboard::new(&r.policy),
        check_tests: true,
        ..Default::default()
    };
    let app = App {
        path,
        original,
        saved_policy: serde_yaml::to_string(&r.policy)?,
        policy: r.policy,
        editor,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180., 790.])
            .with_min_inner_size([1000., 640.]),
        ..Default::default()
    };
    eframe::run_native("Versioner", options, Box::new(move |_| Ok(Box::new(app))))
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(json!({"closed":true}))
}
fn panel() -> Frame {
    Frame::new().fill(CARD).inner_margin(16).corner_radius(10)
}
fn field(ui: &mut Ui, label: &str, value: &mut String) {
    ui.label(R::new(label).strong());
    ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(f32::INFINITY)
            .margin(8),
    );
}
fn primary(label: &str) -> Button<'_> {
    Button::new(R::new(label).color(DARK).strong())
        .fill(MINT)
        .min_size(egui::vec2(125., 34.))
}
fn validate(yaml: &str) -> Result<Rules> {
    let rules = Rules::parse(yaml)?;
    for name in [rules.policy.branch.main.as_str(), workflow::target(&rules)] {
        ensure!(
            !name.starts_with('-') && !name.is_empty(),
            "enter a branch name"
        );
        git(&["check-ref-format", &format!("refs/heads/{name}")])?;
    }
    let tag = rules
        .policy
        .release
        .tag_format
        .replace("{version}", "1.0.0");
    ensure!(!tag.starts_with('-'), "invalid tag");
    git(&["check-ref-format", &format!("refs/tags/{tag}")])?;
    Ok(rules)
}
fn save(path: &std::path::Path, original: &str, yaml: &str) -> Result<()> {
    validate(yaml)?;
    ensure!(
        fs::read_to_string(path)? == original,
        "File changed on disk. Reopen before saving."
    );
    let tmp = path.with_extension("yaml.versioner-tmp");
    let mut file = fs::File::create_new(&tmp)?;
    file.write_all(yaml.as_bytes())?;
    file.sync_all()?;
    fs::rename(tmp, path)?;
    Ok(())
}
impl Editor {
    /// Commands read the saved policy, so hold them while edits are pending.
    fn ready(&self, ui: &mut Ui) -> bool {
        if self.unsaved {
            ui.colored_label(
                C::LIGHT_YELLOW,
                "You have unsaved policy changes. Save or discard them to run commands.",
            );
        }
        !self.unsaved && self.pending.is_none()
    }
    fn run(&mut self, ctx: egui::Context, job: impl FnOnce() -> Result<String> + Send + 'static) {
        let (tx, rx) = channel();
        self.pending = Some(rx);
        self.output = "Working…".into();
        std::thread::spawn(move || {
            let _ = tx.send(job().unwrap_or_else(|e| format!("Error: {e:#}")));
            ctx.request_repaint();
        });
    }
    fn flow(&mut self, ui: &mut Ui, p: &mut Policy) {
        let mut enabled = p.workflow.is_some();
        if ui
            .checkbox(&mut enabled, "Enforce pull request routes")
            .changed()
        {
            if enabled {
                p.branch.direct_commits = false;
                p.workflow = Some(Workflow {
                    gitflow: false,
                    routes: None,
                    integration: None,
                    tickets: false,
                    merge: Method::Squash,
                })
            } else {
                p.github = None;
                p.workflow = None;
                p.branch.format = p.branch.format.replace("{issue}-", "");
            }
        }
        let Some(w) = &mut p.workflow else {
            field(ui, "Release branch", &mut p.branch.main);
            field(ui, "Branch pattern", &mut p.branch.format);
            ui.checkbox(
                &mut p.branch.direct_commits,
                "Allow direct commits on release branch",
            );
            return;
        };
        if ui
            .checkbox(&mut w.gitflow, "Gitflow  /  release branch + develop")
            .changed()
        {
            w.routes = w.gitflow.then(|| gitflow::routes(&p.branch.main));
            if w.gitflow {
                w.integration = Some("develop".into());
                w.merge = Method::Merge;
                self.focus = 0;
            }
        }
        if w.gitflow {
            field(ui, "Release branch", &mut p.branch.main);
            w.routes = Some(gitflow::routes(&p.branch.main));
            ui.checkbox(&mut w.tickets, "Require an open GitHub issue");
            if !w.tickets {
                p.github = None;
            }
            p.branch.format = if w.tickets {
                "{type}/{issue}-{description}"
            } else {
                "{type}/{description}"
            }
            .into();
            super::timeline::show(ui, &mut self.focus, &p.release.tag_format, &p.branch.main);
            let kind = ["feature", "release", "hotfix"][self.focus];
            let desc = ["history", "1.2.0", "repair-login"][self.focus];
            let name = format!("{kind}/{}{desc}", if w.tickets { "42-" } else { "" });
            let route = gitflow::path(&p.branch.main, &name).unwrap();
            ui.horizontal_wrapped(|ui| {
                ui.label(R::new(&name).monospace().color(MINT));
                if ui
                    .small_button("Copy command")
                    .on_hover_text("Copy the example branch creation command")
                    .clicked()
                {
                    let cmd = if self.focus == 1 {
                        "versioner release start --apply".into()
                    } else if w.tickets {
                        format!("versioner start 42 --kind {kind} --slug {desc} --apply")
                    } else {
                        format!("versioner start --title {desc} --kind {kind} --apply")
                    };
                    ui.ctx().copy_text(cmd);
                }
            });
            ui.label(format!(
                "Start from {}. Merge into {}.",
                route.origin,
                route.destinations.join(" and ")
            ));
            if self.focus != 0 {
                ui.label(format!(
                    "After both merges, use Releases to tag the version on {}.",
                    p.branch.main
                ));
            }
            ui.small(
                "Local checks require the commit-msg hook. Protect both long-lived branches on GitHub.",
            );
            return;
        }
        ui.add_space(6.);
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(R::new("PULL REQUEST PATH").small().color(MINT));
            let kind = if p.commit.types.contains_key("feat") {
                "feat"
            } else {
                p.commit.types.keys().next().map_or("type", String::as_str)
            };
            let sample = p
                .branch
                .format
                .replace("{type}", kind)
                .replace("{issue}", "42")
                .replace("{description}", "history");
            let mut nodes = vec![(0, "Work branch", sample.as_str())];
            if let Some(dev) = &w.integration {
                nodes.push((1, "Integration", dev))
            }
            nodes.push((2, "Release", &p.branch.main));
            for (id, label, name) in nodes {
                if id != 0 {
                    let method = if id == 2 && w.integration.is_some() {
                        "merge".to_string()
                    } else {
                        serde_json::to_value(&w.merge)
                            .unwrap()
                            .as_str()
                            .unwrap()
                            .to_string()
                    };
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 24.),
                        egui::Sense::hover(),
                    );
                    ui.painter().arrow(
                        rect.center_top(),
                        egui::vec2(0., 24.),
                        egui::Stroke::new(1.6, MINT),
                    );
                    ui.painter().text(
                        rect.center() + egui::vec2(15., 0.),
                        egui::Align2::LEFT_CENTER,
                        method,
                        egui::FontId::proportional(14.),
                        MINT,
                    );
                }
                if ui
                    .add_sized(
                        [ui.available_width(), 36.],
                        Button::new(format!("{label}     /     {name}")).selected(self.focus == id),
                    )
                    .clicked()
                {
                    self.focus = id
                }
            }
            ui.small("Select a branch to edit its rules.");
        });
        let mut dev = w.integration.is_some();
        if ui
            .checkbox(&mut dev, "Route work through an integration branch")
            .changed()
        {
            w.integration = dev.then(|| "dev".into());
            self.focus = if dev { 1 } else { 0 };
        }
        if ui
            .checkbox(&mut w.tickets, "Require an open GitHub issue")
            .changed()
        {
            if !w.tickets {
                p.github = None;
            }
            p.branch.format = if w.tickets {
                "{type}/{issue}-{description}"
            } else {
                "{type}/{description}"
            }
            .into();
        }
        match self.focus {
            1 if dev => field(ui, "Integration branch", w.integration.as_mut().unwrap()),
            2 => field(ui, "Release branch", &mut p.branch.main),
            _ => field(ui, "Work branch pattern", &mut p.branch.format),
        }
        ui.label("Work PR method");
        ui.horizontal(|ui| {
            for (m, name) in [
                (Method::Squash, "Squash"),
                (Method::Merge, "Merge"),
                (Method::Rebase, "Rebase"),
            ] {
                ui.selectable_value(&mut w.merge, m, name);
            }
        });
        ui.small("Local commit enforcement requires the commit-msg hook. Configure protected branches on GitHub separately.");
    }
    fn commits(&mut self, ui: &mut Ui, p: &mut Policy) {
        let c = &mut p.commit;
        field(ui, "Header pattern", &mut c.format);
        let example = c
            .format
            .replace(
                "{type}",
                if c.types.contains_key("feat") {
                    "feat"
                } else {
                    c.types.keys().next().map_or("type", String::as_str)
                },
            )
            .replace("{scope}", c.scopes.first().map_or("scope", String::as_str))
            .replace("{subject}", "Show release history");
        ui.label(R::new(example).monospace().color(MINT));
        field(ui, "Scopes, separated by commas", &mut self.scopes);
        c.scopes = self
            .scopes
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        ui.checkbox(
            &mut c.lowercase_subject,
            "Reject uppercase subject initials",
        );
        ui.checkbox(&mut c.no_trailing_period, "Reject trailing periods");
        ui.add(egui::Slider::new(&mut c.max_subject_length, 1..=240).text("Subject limit"));
        ui.horizontal(|ui| {
            ui.label("Body");
            for (m, name) in [
                (Body::Required, "Required"),
                (Body::Optional, "Optional"),
                (Body::Forbidden, "Forbidden"),
            ] {
                ui.selectable_value(&mut c.body, m, name);
            }
        });
        ui.separator();
        ui.strong("Version bump by type");
        c.types.retain(|name, bump| {
            ui.push_id(name, |ui| {
                ui.horizontal(|ui| {
                    ui.add_sized([85., 24.], egui::Label::new(name));
                    for (m, text) in [
                        (Bump::None, "None"),
                        (Bump::Patch, "Patch"),
                        (Bump::Minor, "Minor"),
                        (Bump::Major, "Major"),
                    ] {
                        ui.selectable_value(bump, m, text);
                    }
                    !ui.small_button("Remove").clicked()
                })
                .inner
            })
            .inner
        });
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.kind);
            if ui.button("Add type").clicked() && !self.kind.is_empty() {
                c.types
                    .entry(std::mem::take(&mut self.kind))
                    .or_insert(Bump::None);
            }
        });
    }
    fn issues(&mut self, ui: &mut Ui) {
        field(ui, "Action title", &mut self.title);
        field(ui, "Goal", &mut self.goal);
        field(ui, "Acceptance criteria", &mut self.criteria);
        field(
            ui,
            "Milestone number (optional)",
            &mut self.integration.milestone,
        );
        let milestone = if self.integration.milestone.is_empty() {
            None
        } else if let Ok(id) = self.integration.milestone.parse::<u64>() {
            Some(id)
        } else {
            ui.label("Enter a milestone number");
            return;
        };
        let ticket = workflow::Ticket {
            title: Some(self.title.clone()),
            goal: Some(self.goal.clone()),
            acceptance: Some(self.criteria.clone()),
            milestone,
            create: false,
        };
        let draft = ticket.run();
        if let Ok(d) = &draft {
            ui.monospace(d["body"].as_str().unwrap());
        } else {
            ui.small("Use at least two words for each field.");
        }
        ui.add_enabled_ui(self.pending.is_none(), |ui| {
            if ui
                .add_enabled(draft.is_ok(), primary("Create issue…"))
                .clicked()
            {
                self.confirm = true;
            }
            if self.confirm {
                ui.label("Post the displayed issue to the current gh repository?");
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(draft.is_ok(), egui::Button::new("Post to GitHub"))
                        .clicked()
                    {
                        let t = workflow::Ticket {
                            title: Some(self.title.clone()),
                            goal: Some(self.goal.clone()),
                            acceptance: Some(self.criteria.clone()),
                            milestone,
                            create: true,
                        };
                        self.run(ui.ctx().clone(), move || {
                            Ok(t.run()?["url"].as_str().unwrap().into())
                        });
                        self.confirm = false;
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm = false;
                    }
                });
            }
            if ui.button("Load open issues").clicked() {
                self.run(ui.ctx().clone(), || {
                    let list = workflow::gh(&[
                        "issue",
                        "list",
                        "--state",
                        "open",
                        "--json",
                        "number,title",
                        "--jq",
                        ".[] | \"#\\(.number)  \\(.title)\"",
                    ])?;
                    Ok(if list.is_empty() {
                        "No open issues".into()
                    } else {
                        list
                    })
                });
            }
        });
    }
}
impl App {
    /// A command may have switched branches. Follow the policy on disk unless
    /// there are edits to keep, and refresh what the pages show.
    fn reload(&mut self) {
        let e = &mut self.editor;
        e.work.finished(&e.runner);
        e.work.refresh();
        if e.pending.is_none() {
            e.output.clear();
        }
        if serde_yaml::to_string(&self.policy).unwrap() == self.saved_policy
            && let Ok(yaml) = fs::read_to_string(&self.path)
            && let Ok(rules) = Rules::parse(&yaml)
        {
            e.show_policy(&rules.policy);
            self.saved_policy = serde_yaml::to_string(&rules.policy).unwrap();
            self.original = yaml;
            self.policy = rules.policy;
        }
    }
}
impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = DARK;
        visuals.selection.bg_fill = C::from_rgb(25, 92, 91);
        visuals.widgets.inactive.bg_fill = CARD;
        visuals.widgets.inactive.weak_bg_fill = CARD;
        visuals.override_text_color = Some(C::from_rgb(226, 234, 244));
        ui.visuals_mut().clone_from(&visuals);
        ui.spacing_mut().item_spacing = egui::vec2(8., 10.);
        ui.spacing_mut().button_padding = egui::vec2(10., 7.);
        self.editor.runner.poll();
        if std::mem::take(&mut self.editor.runner.changed) {
            self.reload();
        }
        self.editor.policy_yaml = serde_yaml::to_string(&self.policy).unwrap();
        self.editor.unsaved = self.editor.policy_yaml != self.saved_policy;
        let e = &mut self.editor;
        if let Some(rx) = &e.pending
            && let Ok(result) = rx.try_recv()
        {
            e.output = result;
            e.pending = None;
        }
        Panel::left("nav")
            .exact_size(196.)
            .resizable(false)
            .frame(Frame::new().fill(DARK).inner_margin(16))
            .show(ui, |ui| {
                ui.add_space(8.);
                ui.label(R::new("Versioner").size(25.).strong().color(MINT));
                ui.small(
                    self.path
                        .parent()
                        .unwrap()
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy(),
                );
                ui.add_space(14.);
                for (i, page) in PAGES.iter().enumerate() {
                    if i == 0 || i == SETTINGS {
                        ui.add_space(6.);
                        ui.small(if i == 0 { "WORKFLOW" } else { "SETTINGS" });
                    }
                    if ui
                        .add_enabled(
                            e.pending.is_none() && !e.runner.busy(),
                            Button::new(*page)
                                .min_size(egui::vec2(ui.available_width(), 34.))
                                .selected(e.page == i),
                        )
                        .clicked()
                    {
                        e.page = i;
                        e.output.clear();
                        e.confirm = false;
                        e.work.refresh();
                        e.runner.clear();
                        e.dashboard.follow_repository();
                    }
                }
                ui.add_space(10.);
                ui.separator();
                if e.page >= SETTINGS || e.unsaved {
                    if ui.add(primary("Save policy…")).clicked() {
                        e.save = true;
                    }
                    if e.unsaved
                        && ui.button("Discard changes").clicked()
                        && let Ok(saved) = Rules::parse(&self.original)
                    {
                        e.show_policy(&saved.policy);
                        self.policy = saved.policy;
                        e.save = false;
                    }
                }
                if e.save {
                    ui.label("Replace versioner.yaml? Formatting and comments will be lost.");
                    if ui.button("Confirm save").clicked() {
                        let yaml = serde_yaml::to_string(&self.policy).unwrap();
                        e.notice = match save(&self.path, &self.original, &yaml) {
                            Ok(()) => {
                                self.saved_policy = yaml.clone();
                                self.original = yaml;
                                "Saved".into()
                            }
                            Err(err) => err.to_string(),
                        };
                        e.save = false;
                    }
                    if ui.button("Cancel").clicked() {
                        e.save = false;
                    }
                }
                ui.label(&e.notice);
            });
        if e.page >= SETTINGS {
            Panel::right("yaml")
                .default_size(335.)
                .min_size(250.)
                .frame(Frame::new().fill(C::from_rgb(18, 26, 38)).inner_margin(18))
                .show(ui, |ui| {
                    let yaml = serde_yaml::to_string(&self.policy).unwrap();
                    ui.horizontal(|ui| {
                        ui.strong("versioner.yaml");
                        if ui.small_button("Copy").clicked() {
                            ui.ctx().copy_text(yaml.clone());
                        }
                    });
                    match Rules::parse(&yaml) {
                        Ok(_) => {
                            ui.colored_label(
                                MINT,
                                if self.saved_policy == yaml {
                                    "Policy valid"
                                } else {
                                    "Policy valid   /   Unsaved changes"
                                },
                            );
                        }
                        Err(err) => {
                            ui.colored_label(C::LIGHT_RED, err.to_string());
                        }
                    }
                    ui.separator();
                    ScrollArea::both().show(ui, |ui| {
                        ui.label(R::new(yaml).monospace().color(C::from_rgb(164, 205, 232)));
                    });
                });
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(C::from_rgb(22, 30, 43)).inner_margin(26))
            .show(ui, |ui| {
                ui.label(
                    R::new(if e.page < SETTINGS {
                        "WORKFLOW"
                    } else {
                        "REPOSITORY SETTINGS"
                    })
                    .small()
                    .color(MINT),
                );
                ui.label(R::new(PAGES[e.page]).size(28.).strong());
                ui.add_space(6.);
                ScrollArea::vertical().id_salt(e.page).show(ui, |ui| {
                    let p = &mut self.policy;
                    match e.page {
                        0 => e.work(ui, p),
                        1 => e.release(ui, p),
                        2 => e.all_commands(ui),
                        3 => e.flow(ui, p),
                        4 => e.commits(ui, p),
                        5 => e.integration(ui, p),
                        6 => e.dashboard.settings(ui, p),
                        7 => e.packaging.show(ui, p),
                        _ => e.guide(ui, p),
                    }
                });
            });
    }
}

impl Editor {
    /// Text fields that mirror lists in the policy.
    fn show_policy(&mut self, p: &Policy) {
        self.scopes = p.commit.scopes.join(", ");
        self.dashboard.show_policy(p);
    }
    fn guide(&mut self, ui: &mut Ui, p: &Policy) {
        ui.label(
            "Generate instructions for AGENTS.md. These options apply to the copied text only.",
        );
        ui.checkbox(&mut self.check_tests, "Require tests before a release");
        ui.checkbox(&mut self.review, "Ask before publishing");
        let mut guide = String::from("Read `versioner policy --json` before editing.\n");
        if p.workflow.as_ref().is_some_and(|w| w.tickets) {
            guide += "Verify the open issue and its acceptance criteria before working.\n";
        }
        let start = if p.workflow.as_ref().is_some_and(|w| w.tickets) {
            "versioner start ISSUE"
        } else {
            "versioner start --title TITLE"
        };
        guide += &format!(
            "Commands preview by default. After approval add --apply. Start with `{start}`. Check staged work with `versioner commit --dry-run -m MESSAGE` before committing. Open pull requests with `versioner finish` and update local branches with `versioner sync` after merging.\n"
        );
        guide += "Mark breaking changes with a `BREAKING CHANGE: description` footer. Release notes show the description.\n";
        if p.github.is_some() {
            guide += "Inspect `versioner links ISSUE` and run `versioner sync PR` after merging. Obtain permission before --apply.\n";
        }
        if p.workflow.as_ref().is_some_and(|w| w.gitflow) {
            guide += &format!(
                "Gitflow: feature and release start from develop, hotfix from {0}. Use X.Y.Z for release descriptions. Merge features into develop. Merge release and hotfix branches into {0} and develop before tagging {0}. Use merge commits.\n",
                p.branch.main
            );
        }
        if p.workflow.is_some() {
            guide += "Check `versioner route --json` before opening a PR.\n";
        }
        if p.workflow.as_ref().is_some_and(|w| w.gitflow) {
            guide += "Release with `versioner release start`, `versioner release pr`, then after merging `versioner release tag`. Hotfixes are patch-only and also use release tag.\n";
        }
        guide += "Use `versioner readiness --json` to review the next release. Obtain approval for the exact tag and commit before preparation. Run `versioner readiness --current --json` on the release target before tagging.\n";
        if p.release.assets.is_some() {
            guide += "Preview tagged assets with `versioner assets --tag TAG --json`. Review the commands and scripts before executing trusted code. After approval, repeat with `--build --head SHA --output NEW_DIRECTORY`. Only attach the returned outputs after all checks pass and the user approves upload.\n";
        }
        if self.check_tests {
            guide += "Run the repository test suite before release.\n";
        }
        if self.review {
            guide += "Get user approval before creating tags, pushing or publishing.\n";
        }
        panel().show(ui, |ui| {
            ui.label(&guide);
        });
        if ui.add(primary("Copy instructions")).clicked() {
            ui.ctx().copy_text(guide);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_save() -> Result<()> {
        let path = std::env::temp_dir().join(format!("versioner-test-{}.yaml", std::process::id()));
        let initial = include_str!("default.yaml");
        fs::File::create_new(&path)?.write_all(initial.as_bytes())?;
        let updated = initial.replace("changelog: true", "changelog: false");
        assert!(
            save(
                &path,
                initial,
                &initial.replace("main: main", "main: bad..branch")
            )
            .is_err()
        );
        assert!(save(&path, initial, "schema: 3").is_err());
        save(&path, initial, &updated)?;
        assert!(save(&path, initial, initial).is_err());
        assert_eq!(fs::read_to_string(&path)?, updated);
        fs::remove_file(path)?;
        Ok(())
    }
}
