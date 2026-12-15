mod commands;
mod integration;
mod map;
mod packaging;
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
    releases: bool,
    map: map::Loader,
    stop: map::Stop,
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
        releases,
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
    /// Commands read the saved policy, so hold them while edits are pending.
    fn ready(&self, ui: &mut Ui) -> bool {
        if self.unsaved {
            let text = "Save or discard your rule changes first.";
            theme::notice(ui, colors(ui).release, "Not yet.", text, |_| {});
        }
        !self.unsaved && self.pending.is_none()
    }
    /// The saved policy changed.
    fn saved(&mut self) {
        self.work.refresh();
        self.map.refresh();
        self.runner.clear();
    }
    fn open(&mut self, stop: map::Stop) {
        self.stop = stop;
        self.releases = stop >= map::Stop::Release;
        self.work.open(stop);
        self.dashboard.open(stop);
        self.runner.clear();
    }
    fn busy(&self) -> bool {
        self.pending.is_some() || self.runner.busy()
    }
    fn go(&mut self, section: Section) {
        self.section = section;
        self.output.clear();
        self.notice.clear();
        self.confirm = false;
        self.work.refresh();
        self.runner.clear();
        self.dashboard.follow_repository();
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
        e.work.finished(&e.runner);
        e.work.refresh();
        e.map.refresh();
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

    fn poll(&mut self, ctx: &egui::Context) {
        self.editor.runner.poll();
        if std::mem::take(&mut self.editor.runner.changed) {
            self.reload();
        }
        let e = &mut self.editor;
        let focused = ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::WindowFocused(true)))
        });
        if focused {
            e.map.refresh();
        }
        let first = !e.map.loaded;
        if e.map.poll(ctx, &self.saved_policy) {
            e.version = e
                .map
                .shown
                .current
                .as_ref()
                .map_or(String::new(), |v| v.to_string());
            if first && !e.releases {
                e.open(e.map.shown.here);
            }
        }
        let yaml = serde_yaml::to_string(&self.policy).unwrap();
        if yaml != e.policy_yaml || e.rules.is_none() {
            e.rules = Some(Rules::parse(&yaml).map_err(|e| format!("{e:#}")));
            e.policy_yaml = yaml;
        }
        e.unsaved = e.policy_yaml != self.saved_policy;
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

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.poll(&ui.ctx().clone());
        let all = ui.max_rect();
        let c = colors(ui);
        let (header, body) = all.split_top_bottom_at_y(all.top() + 56.);
        self.header(ui, header);
        match self.editor.section {
            Section::Rules => self.rules(ui, body),
            section => {
                let mut body = body;
                if section == Section::Route {
                    let (top, rest) = body.split_top_bottom_at_y(body.top() + 218.);
                    body = rest;
                    let e = &mut self.editor;
                    let view = map::View {
                        snapshot: &e.map.shown,
                        viewed: Some(e.stop),
                        hotfix: e.map.shown.facts.hotfix,
                        enabled: !e.busy(),
                    };
                    match map::show(ui, top, &view) {
                        Some(map::Click::Stop(stop)) => e.open(stop),
                        Some(map::Click::Breaking) => e.open(map::Stop::Release),
                        None => {}
                    }
                }
                let margin = egui::Margin::symmetric(28, 24);
                theme::region(ui, "page", body, c.ground, margin, |ui| {
                    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                        let e = &mut self.editor;
                        let p = &mut self.policy;
                        if section == Section::Commands {
                            return e.all_commands(ui);
                        }
                        if e.releases {
                            e.release(ui, p);
                        } else {
                            e.work(ui, p);
                        }
                    });
                });
            }
        }
        theme::focus_ring(ui, &[header, body]);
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
