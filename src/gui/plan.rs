//! The plan panel: what a step will do, why it cannot yet, and its button.
use super::map::Stop;
use super::runner::{Request, Status};
use super::*;

/// A way out of a blocked step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Fix {
    Go(Stop),
    Rules,
    /// Start in a separate folder and leave this checkout alone.
    Folder,
    /// Give up a confirmation.
    Cancel,
}

#[derive(Debug)]
pub(super) struct Notice {
    pub lead: &'static str,
    pub text: String,
    pub fix: Option<(&'static str, Fix)>,
}
impl Notice {
    pub fn blocked(text: impl Into<String>) -> Self {
        Self {
            lead: "Not yet.",
            text: text.into(),
            fix: None,
        }
    }
    pub fn fix(mut self, label: &'static str, fix: Fix) -> Self {
        self.fix = Some((label, fix));
        self
    }
}

/// What the main button does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Press {
    /// Run the reviewed request.
    #[default]
    Apply,
    /// Ask once more first.
    Confirm,
    Go(Stop),
}

pub(super) struct Plan {
    pub place: &'static str,
    pub heading: &'static str,
    /// The command behind the button. None while the form is incomplete.
    pub request: Option<Request>,
    /// Whether a preview may run now.
    pub check: bool,
    /// The preview is local, so it may run while typing.
    pub live: bool,
    /// Something else is still loading.
    pub waiting: bool,
    /// Text shown as it will be saved or sent.
    pub exact: String,
    pub groups: Vec<(&'static str, Vec<String>)>,
    pub notes: String,
    pub notice: Option<Notice>,
    pub action: String,
    pub press: Press,
    pub color: egui::Color32,
}
impl Plan {
    pub fn new(place: &'static str, color: egui::Color32, action: impl Into<String>) -> Self {
        Self {
            place,
            heading: "What this will do",
            request: None,
            check: true,
            live: false,
            waiting: false,
            exact: String::new(),
            groups: vec![],
            notes: String::new(),
            notice: None,
            action: action.into(),
            press: Press::Apply,
            color,
        }
    }
    pub fn group(&mut self, name: &'static str, lines: Vec<String>) {
        if !lines.is_empty() {
            self.groups.push((name, lines));
        }
    }
    /// The first reason to wait is the one shown.
    pub fn block(&mut self, notice: Notice) {
        self.notice.get_or_insert(notice);
    }
}

pub(super) fn bullet(ui: &mut Ui, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(8., 22.), egui::Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 2.5, colors(ui).ink);
        ui.add(egui::Label::new(text).wrap());
    });
}

/// Release notes, with headings, lists and the text below a list item.
pub(super) fn markdown(ui: &mut Ui, text: &str, title: bool) {
    let c = colors(ui);
    ui.spacing_mut().item_spacing.y = 4.;
    for line in text.lines() {
        if let Some(heading) = line.strip_prefix("### ") {
            ui.add_space(8.);
            label(ui, heading);
        } else if let Some(heading) = line.strip_prefix("## ").or(line.strip_prefix("# ")) {
            if title {
                label(ui, heading);
            }
        } else if let Some(item) = line.strip_prefix("- ").or(line.strip_prefix("* ")) {
            bullet(ui, &item.replace("**", ""));
        } else if !line.trim().is_empty() {
            let indent = if line.starts_with(' ') { 18. } else { 0. };
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.;
                ui.add_space(indent);
                let line = line.trim();
                let text = R::new(line.strip_prefix("- ").unwrap_or(line)).color(c.muted);
                ui.add(egui::Label::new(text).wrap());
            });
        }
    }
}

/// A preview in the CLI's own words.
pub(super) fn prose(request: &Request, report: &Value) -> Option<String> {
    use clap::Parser;
    let args = std::iter::once("versioner").chain(request.preview.iter().map(String::as_str));
    let cli = Cli::try_parse_from(args).ok()?;
    Some(display::formatter(&cli.command)(report))
}

/// The main button. A disabled one keeps readable text.
fn main_button(ui: &mut Ui, plan: &Plan, enabled: bool, working: bool) -> bool {
    let c = colors(ui);
    let size = egui::vec2(ui.available_width(), 48.);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &plan.action));
    let (mut fill, color) = if enabled {
        (plan.color, c.on)
    } else {
        (c.line, c.ink)
    };
    if response.is_pointer_button_down_on() {
        fill = fill.gamma_multiply(0.85);
    }
    ui.painter().rect_filled(rect, 4, fill);
    let room = rect.width() - if working { 90. } else { 24. };
    let layout = |size| {
        let font = theme::extrabold(size);
        ui.painter()
            .layout_no_wrap(plan.action.clone(), font, color)
    };
    let mut text = layout(17.);
    if text.size().x > room {
        text = layout((17. * room / text.size().x).max(13.));
    }
    let at = rect.center() - text.size() / 2.;
    ui.painter().galley(at, text, color);
    if working {
        let spot = egui::pos2(rect.left() + 24., rect.center().y);
        let area = egui::Rect::from_center_size(spot, egui::vec2(20., 20.));
        egui::Spinner::new().color(color).paint_at(ui, area);
    }
    if enabled {
        response
            .clone()
            .on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    response.clicked()
}

impl Editor {
    /// Draw the panel. The scrolling part comes first, then the pinned part.
    pub(super) fn plan_panel(&mut self, ui: &mut Ui, rect: egui::Rect, plan: &Plan) {
        let c = colors(ui);
        let request = plan.request.as_ref();
        let status = self.runner.status(request, plan.live && plan.check);
        let split = rect.bottom() - self.pinned.clamp(90., rect.height() - 60.);
        let (top, bottom) = rect.split_top_bottom_at_y(split);
        let margin = egui::Margin {
            left: 28,
            right: 8,
            top: 24,
            bottom: 0,
        };
        theme::region(ui, "plan", top, c.surface, margin, |ui| {
            ScrollArea::vertical()
                .id_salt(plan.place)
                .auto_shrink(false)
                .show(ui, |ui| {
                    Frame::new()
                        .inner_margin(egui::Margin {
                            left: 0,
                            right: 20,
                            top: 0,
                            bottom: 12,
                        })
                        .show(ui, |ui| self.plan_text(ui, plan));
                });
        });
        let margin = egui::Margin {
            left: 28,
            right: 28,
            top: 10,
            bottom: 18,
        };
        theme::region(ui, "plan action", bottom, c.surface, margin, |ui| {
            let start = ui.cursor().top();
            self.plan_action(ui, plan, status);
            let used = ui.min_rect().bottom() - start + 28.;
            if (used - self.pinned).abs() > 0.5 {
                self.pinned = used;
                ui.ctx().request_repaint();
            }
        });
        ui.painter()
            .vline(rect.left(), rect.y_range(), egui::Stroke::new(1., c.line));
    }

    fn plan_text(&mut self, ui: &mut Ui, plan: &Plan) {
        let c = colors(ui);
        ui.set_width(ui.available_width());
        ui.label(R::new(plan.heading).font(theme::extrabold(20.)));
        ui.add_space(10.);
        let block = || {
            Frame::new()
                .fill(c.ground)
                .inner_margin(14)
                .corner_radius(4)
        };
        if !plan.exact.is_empty() {
            block().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let text = R::new(&plan.exact).font(theme::mono(14.));
                ui.add(egui::Label::new(text).wrap());
            });
            gap(ui);
        }
        for (name, lines) in &plan.groups {
            label(ui, name);
            for line in lines {
                bullet(ui, line);
            }
            gap(ui);
        }
        if !plan.notes.is_empty() {
            block().show(ui, |ui| {
                ui.set_width(ui.available_width());
                markdown(ui, &plan.notes, true);
            });
            gap(ui);
        }
        let Some(request) = &plan.request else { return };
        ui.horizontal(|ui| {
            label(ui, "Same as running");
            if theme::link(ui, "Copy").clicked() {
                ui.ctx().copy_text(request.command(false));
            }
        });
        let text = R::new(request.command(true))
            .font(theme::mono(14.))
            .color(c.muted);
        ui.add(egui::Label::new(text).wrap());
        if let Some(report) = self.runner.plan(request)
            && let Some(text) = prose(request, &report)
        {
            gap(ui);
            ui.collapsing("Full preview", |ui| {
                runner::output(ui, "preview", "From the command line", &text, false);
            });
        }
    }

    fn plan_action(&mut self, ui: &mut Ui, plan: &Plan, status: Status) {
        let c = colors(ui);
        let mut fix = None;
        let mut retry = false;
        let long = |text: &str, ui: &mut Ui, lead: &str, edge, add: &mut dyn FnMut(&mut Ui)| {
            // A long error scrolls, so the button below stays on screen.
            let height = (ui.ctx().content_rect().height() * 0.3).min(240.);
            ScrollArea::vertical()
                .id_salt("notice")
                .max_height(height)
                .show(ui, |ui| theme::notice(ui, edge, lead, text, |ui| add(ui)));
            ui.add_space(10.);
        };
        let spinner = |ui: &mut Ui, text: &str| {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(18.));
                ui.label(text);
            });
            ui.add_space(6.);
        };
        let mut enabled = false;
        let mut stale = false;
        if status == Status::Working {
        } else if let Some(notice) = &plan.notice {
            long(&notice.text, ui, notice.lead, c.release, &mut |ui| {
                if let Some((label, to)) = notice.fix
                    && ui.add(secondary(label)).clicked()
                {
                    fix = Some(to);
                }
            });
            // A question keeps its button. A reason to wait does not.
            enabled = notice.lead != "Not yet." && matches!(status, Status::Ready(_));
        } else if matches!(plan.press, Press::Go(_)) {
            enabled = true;
        } else if plan.waiting {
            spinner(ui, "Checking the plan…");
        } else {
            match &status {
                Status::Checking => spinner(ui, "Checking the plan…"),
                Status::Ready(note) => {
                    if !note.is_empty() {
                        long(note, ui, "Nothing was done.", c.release, &mut |_| {});
                    }
                    enabled = true;
                }
                Status::Failed(text) => {
                    long(text, ui, "Not yet.", c.release, &mut |ui| {
                        retry = ui.add(secondary("Try again")).clicked();
                    });
                }
                Status::Broke(text) => {
                    long(text, ui, "This did not work.", c.hotfix, &mut |ui| {
                        retry = ui.add(secondary("Check the plan again")).clicked();
                    });
                }
                Status::Stale => stale = plan.request.is_some(),
                Status::Working => {}
            }
        }
        if stale {
            let size = egui::vec2(ui.available_width(), 48.);
            let text = R::new("Check the plan").font(theme::extrabold(17.));
            retry = ui.add(Button::new(text).min_size(size)).clicked();
        } else if main_button(ui, plan, enabled, status == Status::Working) {
            match plan.press {
                Press::Apply => {
                    self.result = None;
                    self.dashboard.confirming = false;
                    self.runner.apply(ui.ctx());
                }
                Press::Confirm => self.dashboard.confirming = true,
                Press::Go(stop) => self.open(stop),
            }
        }
        if !matches!(plan.press, Press::Go(_)) {
            ui.add_space(6.);
            help(
                ui,
                "Versioner checks the plan again when you press this and stops if anything changed.",
            );
        }
        if retry {
            self.runner.refresh();
        }
        match fix {
            Some(Fix::Go(stop)) => self.open(stop),
            Some(Fix::Rules) => self.go(Section::Rules),
            Some(Fix::Folder) => self.work.separate(),
            Some(Fix::Cancel) => self.dashboard.confirming = false,
            None => {}
        }
    }
}
