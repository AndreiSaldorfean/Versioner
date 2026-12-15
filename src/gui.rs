mod breaking;
mod commands;
mod integration;
mod map;
mod packaging;
mod plan;
mod releases;
mod rules;
mod runner;
pub mod theme;
mod work;
use super::*;
use eframe::egui::{self, Button, Frame, RichText as R, ScrollArea, Ui};
use policy::{Body, Method, Policy, Workflow};
use rules::Rule;
use std::sync::mpsc::{Receiver, channel};
use theme::{card, colors, field, gap, help, label, primary, secondary};

#[derive(Clone, Copy, Default, PartialEq)]
enum Section {
    #[default]
    Route,
    Rules,
    Commands,
}

#[derive(Default)]
struct Editor {
    section: Section,
    // Route
    map: map::Loader,
    stop: map::Stop,
    /// Show what the next release breaks instead of the stop's own form.
    breaking: bool,
    /// Follow the map to the next stop once it is read again.
    advance: bool,
    /// What the last command did, with links and its full output.
    result: Option<(String, Vec<String>, String)>,
    /// Height of the part of the plan panel that does not scroll.
    pinned: f32,
    // Rules
    rule: Rule,
    kind: String,
    picked: String,
    scopes: String,
    limit: String,
    title: String,
    goal: String,
    criteria: String,
    confirm: bool,
    check_tests: bool,
    review: bool,
    show_yaml: bool,
    integration: integration::Integration,
    packaging: packaging::Settings,
    /// The latest released version, once known.
    version: String,
    // Route and Commands
    dashboard: releases::Dashboard,
    runner: runner::Runner,
    work: work::Work,
    commands: commands::Commands,
    /// The policy on screen, parsed, and whether it differs from the saved file.
    policy_yaml: String,
    rules: Option<Result<Rules, String>>,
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
    let mut editor = Editor {
        section: if package || github {
            Section::Rules
        } else {
            Section::Route
        },
        // The map opens its own stop unless a flag asked for another one.
        advance: !releases,
        stop: if releases {
            map::Stop::Release
        } else {
            map::Stop::Start
        },
        rule: if package {
            Rule::Files
        } else if github {
            Rule::Issues
        } else {
            Rule::Branches
        },
        review: true,
        check_tests: true,
        ..Default::default()
    };
    editor.map.refresh();
    editor.show_policy(&r.policy);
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
    eframe::run_native(
        "Versioner",
        options,
        Box::new(move |cc| {
            theme::install(&cc.egui_ctx);
            let system = theme::system();
            cc.egui_ctx.options_mut(|o| o.fallback_theme = system);
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(json!({"closed":true}))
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
    /// The saved policy changed.
    fn saved(&mut self) {
        self.map.refresh();
        self.runner.clear();
        self.dashboard.refresh();
    }
    fn open(&mut self, stop: map::Stop) {
        self.section = Section::Route;
        self.stop = stop;
        self.breaking = false;
        self.advance = false;
        self.result = None;
        self.dashboard.tagged = false;
        self.dashboard.refresh();
        self.runner.clear();
    }
    /// A command is acting. Navigation and forms wait for it.
    fn busy(&self) -> bool {
        self.pending.is_some() || self.runner.busy()
    }
    fn go(&mut self, section: Section) {
        self.section = section;
        self.output.clear();
        self.notice.clear();
        self.confirm = false;
        self.map.refresh();
        self.runner.clear();
    }
    fn refresh(&mut self) {
        self.map.refresh();
        self.runner.refresh();
        self.dashboard.refresh();
    }
    /// A new look at the repository arrived.
    fn arrived(&mut self, before: &str) {
        let s = &self.map.shown;
        self.version = s.current.as_ref().map_or(String::new(), |v| v.to_string());
        if !self.map.staging() {
            self.work.changes = s.changes.clone();
        }
        let (here, changed) = (s.here, !s.changes.is_empty());
        // The staged files are part of the plan, so check it again. Other
        // previews may use the network and wait for the user.
        if s.state != before && self.stop == map::Stop::Commit {
            self.runner.refresh();
        }
        let gitflow = s.facts.gitflow;
        if std::mem::take(&mut self.advance) && !(self.stop == map::Stop::Commit && changed) {
            let result = self.result.take();
            self.open(here);
            self.result = result;
        }
        if !gitflow && matches!(self.stop, map::Stop::Release | map::Stop::ReleasePrs) {
            self.stop = map::Stop::Tag;
        }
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
}
impl App {
    /// A command may have switched branches. Follow the policy on disk unless
    /// there are edits to keep, and refresh what the pages show.
    fn reload(&mut self) {
        let e = &mut self.editor;
        e.map.refresh();
        e.dashboard.refresh();
        if e.section == Section::Route
            && let Some(done) = e.runner.finished()
        {
            let (line, links) = work::result(&done);
            let details = runner::report(&done.text)
                .and_then(|report| plan::prose(&done.request, &report))
                .unwrap_or_else(|| done.text.clone());
            e.result = Some((line, links, details));
            e.work.finished(&done.place);
            e.dashboard.finished(&done.place);
            // A new tag stays on screen until the next work starts.
            e.advance = !e.dashboard.tagged;
            e.runner.refresh();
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

    fn poll(&mut self, ctx: &egui::Context) {
        self.editor.runner.poll();
        if std::mem::take(&mut self.editor.runner.changed) {
            self.reload();
        }
        let e = &mut self.editor;
        let yaml = serde_yaml::to_string(&self.policy).unwrap();
        if yaml != e.policy_yaml || e.rules.is_none() {
            e.rules = Some(Rules::parse(&yaml).map_err(|e| format!("{e:#}")));
            e.policy_yaml = yaml;
        }
        e.unsaved = e.policy_yaml != self.saved_policy;
        let focused = ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::WindowFocused(true)))
        });
        if focused {
            e.map.refresh();
        }
        let before = e.map.shown.state.clone();
        if e.map.poll(ctx, &self.saved_policy) {
            e.arrived(&before);
        }
        e.work.prepare(&self.policy, &e.map.shown);
        if let Some(rx) = &e.pending
            && let Ok(result) = rx.try_recv()
        {
            e.output = result;
            e.pending = None;
        }
    }

    fn header(&mut self, ui: &mut Ui, rect: egui::Rect) {
        let c = colors(ui);
        let e = &mut self.editor;
        let margin = egui::Margin::symmetric(28, 0);
        theme::region(ui, "header", rect, c.surface, margin, |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(R::new("Versioner").font(theme::extrabold(20.)));
                let name = self
                    .path
                    .parent()
                    .and_then(|p| p.file_name())
                    .unwrap_or_default()
                    .to_string_lossy();
                let text = if name.chars().count() > 24 {
                    format!("{}…", name.chars().take(23).collect::<String>())
                } else {
                    name.to_string()
                };
                ui.label(R::new(text).color(c.muted)).on_hover_text(name);
                let idle = !e.busy();
                if ui
                    .add_enabled_ui(idle, |ui| theme::link(ui, "Check setup"))
                    .inner
                    .clicked()
                {
                    e.go(Section::Commands);
                    e.commands.open("doctor");
                }
                ui.add_space(12.);
                ui.spacing_mut().item_spacing.x = 0.;
                for (section, name) in [
                    (Section::Route, "Route"),
                    (Section::Rules, "Rules"),
                    (Section::Commands, "Commands"),
                ] {
                    let here = e.section == section;
                    if tab(ui, name, here, idle, rect.bottom()).clicked() && idle && !here {
                        e.go(section);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let dark = ui.visuals().dark_mode;
                    let (text, other) = if dark {
                        ("Use light theme", egui::Theme::Light)
                    } else {
                        ("Use dark theme", egui::Theme::Dark)
                    };
                    if ui.add(secondary(text)).clicked() {
                        ui.ctx().set_theme(other);
                    }
                });
            });
        });
        let line = egui::Stroke::new(1., c.line);
        ui.painter().hline(rect.x_range(), rect.bottom(), line);
    }
}

fn tab(ui: &mut Ui, name: &str, here: bool, enabled: bool, bottom: f32) -> egui::Response {
    let c = colors(ui);
    let font = if here {
        theme::semibold(16.)
    } else {
        theme::regular(16.)
    };
    let color = if here { c.ink } else { c.muted };
    let text = ui.painter().layout_no_wrap(name.into(), font, color);
    let size = egui::vec2(text.size().x + 28., 48.);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, enabled, here, name));
    let at = rect.center() - text.size() / 2.;
    ui.painter().galley(at, text, color);
    if here {
        let line = egui::Rect::from_min_max(
            egui::pos2(rect.left(), bottom - 4.),
            egui::pos2(rect.right(), bottom),
        );
        ui.painter().rect_filled(line, 0, c.ink);
    }
    response
}

impl App {
    fn route(&mut self, ui: &mut Ui, rect: egui::Rect) {
        use map::Stop;
        let c = colors(ui);
        let e = &mut self.editor;
        let p = &self.policy;
        let (top, rest) = rect.split_top_bottom_at_y(rect.top() + 218.);
        let facts = &e.map.shown.facts;
        // Before a hotfix exists, Start shows the route it will take.
        let planned = e.stop == Stop::Start
            && !e.breaking
            && facts.gitflow
            && e.map.shown.here == Stop::Start
            && e.work.kind == "hotfix";
        let view = map::View {
            snapshot: &e.map.shown,
            viewed: (!e.breaking).then_some(e.stop),
            hotfix: facts.hotfix || planned,
            enabled: !e.busy(),
        };
        match map::show(ui, top, &view) {
            Some(map::Click::Stop(stop)) => e.open(stop),
            Some(map::Click::Breaking) => {
                e.open(e.stop);
                e.breaking = true;
            }
            None => {}
        }
        e.follow_report(ui.ctx());
        let mut plan = if e.breaking {
            e.breaking_plan(ui, p)
        } else {
            match e.stop {
                Stop::Start => e.start_plan(ui, p),
                Stop::Commit => e.commit_plan(ui, p),
                Stop::Pull => e.pull_plan(ui, p),
                Stop::Sync => e.sync_plan(ui, p),
                Stop::Release => e.release_plan(ui, p),
                Stop::ReleasePrs => e.prs_plan(ui, p),
                Stop::Tag => e.tag_plan(ui, p),
            }
        };
        if e.unsaved && !matches!(plan.press, plan::Press::Go(_)) {
            plan.check = false;
            plan.notice = Some(
                plan::Notice::blocked("Save or discard your rule changes first.")
                    .fix("Go to Rules", plan::Fix::Rules),
            );
        }
        let wait = !e.map.loaded || plan.waiting;
        plan.waiting = wait;
        let request = plan.request.as_ref().filter(|_| plan.check && !wait);
        if plan.check && !wait {
            e.runner.follow(ui.ctx(), plan.place, request, plan.live);
        }
        let width = if rect.width() < 1100. { 340. } else { 380. };
        let (left, right) = rest.split_left_right_at_x(rest.right() - width);
        let margin = egui::Margin {
            left: 24,
            right: 12,
            top: 0,
            bottom: 0,
        };
        theme::region(ui, "form", left, c.ground, margin, |ui| {
            ScrollArea::vertical()
                .id_salt((e.stop as u8, e.breaking))
                .auto_shrink(false)
                .show(ui, |ui| {
                    let margin = egui::Margin {
                        left: 4,
                        right: 16,
                        top: 18,
                        bottom: 24,
                    };
                    let inside = Frame::new().inner_margin(margin);
                    inside.show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add_enabled_ui(!e.busy(), |ui| e.form(ui, p, &plan));
                    });
                });
        });
        e.plan_panel(ui, right, &plan);
        theme::focus_ring(ui, &[top, left, right]);
    }
}

impl Editor {
    fn form(&mut self, ui: &mut Ui, p: &Policy, plan: &plan::Plan) {
        use map::Stop;
        let name = if self.breaking {
            match self.map.shown.tag.as_deref() {
                Some(tag) => format!("Breaking changes in {tag}"),
                None => "Breaking changes".into(),
            }
        } else {
            match self.stop {
                Stop::Start => "Start new work",
                Stop::Commit => "Commit your changes",
                Stop::Pull => "Open a pull request",
                Stop::Sync => "Update your branches",
                Stop::Release => "Start the release",
                Stop::ReleasePrs => "Open the release pull requests",
                Stop::Tag if self.map.shown.facts.gitflow => "Tag and publish",
                Stop::Tag => "Tag a release",
            }
            .into()
        };
        ui.horizontal(|ui| {
            theme::title(ui, &name);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(secondary("Refresh")).clicked() {
                    self.refresh();
                }
            });
        });
        ui.add_space(6.);
        if let Some((line, links, details)) = &self.result {
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(R::new(line).font(theme::semibold(16.))).wrap());
                for link in links {
                    ui.horizontal(|ui| {
                        let text = R::new(link).font(theme::mono(14.));
                        ui.add(egui::Label::new(text).selectable(true));
                        if theme::link(ui, "Copy").clicked() {
                            ui.ctx().copy_text(link.clone());
                        }
                    });
                }
                if !details.is_empty() {
                    ui.collapsing("Full output", |ui| {
                        runner::output(ui, "result", "From the command line", details, false);
                    });
                }
            });
            gap(ui);
        }
        if !self.map.loaded {
            ui.spinner();
            return;
        }
        let problem = &self.map.shown.problem;
        if !problem.is_empty() {
            let edge = colors(ui).release;
            theme::notice(ui, edge, "The map may be incomplete.", problem, |_| {});
            gap(ui);
        }
        if self.breaking {
            return self.breaking_form(ui);
        }
        match self.stop {
            Stop::Start => self.start_form(ui, p),
            Stop::Commit => self.commit_form(ui, p),
            Stop::Pull => self.pull_form(ui, plan),
            Stop::Sync => self.sync_form(ui, p, plan),
            Stop::Release => self.release_form(ui, p),
            Stop::ReleasePrs => self.prs_form(ui, plan),
            Stop::Tag => self.tag_form(ui, p, plan),
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.poll(&ui.ctx().clone());
        let all = ui.max_rect();
        let (header, body) = all.split_top_bottom_at_y(all.top() + 56.);
        self.header(ui, header);
        match self.editor.section {
            Section::Route => self.route(ui, body),
            Section::Rules => self.rules(ui, body),
            Section::Commands => self.editor.all_commands(ui, body),
        }
        theme::focus_ring(ui, &[header]);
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
