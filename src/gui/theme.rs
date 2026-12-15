//! Colours, fonts and shared controls. Use no other colours in the window.
use eframe::egui::{
    self, Button, Color32 as C, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame,
    RichText, Stroke, TextStyle, Theme, Ui, Visuals, WidgetInfo, vec2,
};
use std::sync::Arc;

pub struct Palette {
    pub ground: C,
    pub surface: C,
    pub field: C,
    pub ink: C,
    pub muted: C,
    pub line: C,
    pub edge: C,
    pub main: C,
    pub develop: C,
    pub feature: C,
    pub release: C,
    pub hotfix: C,
    /// Text on a lane colour.
    pub on: C,
}
const fn hex(rgb: u32) -> C {
    C::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}
const LIGHT: Palette = Palette {
    ground: hex(0xEEF2F5),
    surface: hex(0xFFFFFF),
    field: hex(0xFFFFFF),
    ink: hex(0x17212E),
    muted: hex(0x506070),
    line: hex(0xCFD8E0),
    edge: hex(0x7A8896),
    main: hex(0x1F5FBF),
    develop: hex(0x6B4BB8),
    feature: hex(0x0B7355),
    release: hex(0x8F5200),
    hotfix: hex(0xBE2F3D),
    on: hex(0xFFFFFF),
};
const DARK: Palette = Palette {
    ground: hex(0x141B24),
    surface: hex(0x1C2530),
    field: hex(0x141B24),
    ink: hex(0xE9EEF4),
    muted: hex(0xA6B3C1),
    line: hex(0x364352),
    edge: hex(0x75869A),
    main: hex(0x7CB8F5),
    develop: hex(0xBBA5F5),
    feature: hex(0x62D3A9),
    release: hex(0xF0BC5E),
    hotfix: hex(0xFF9299),
    on: hex(0x111820),
};
pub fn colors(ui: &Ui) -> &'static Palette {
    palette(ui.visuals().dark_mode)
}
const fn palette(dark: bool) -> &'static Palette {
    if dark { &DARK } else { &LIGHT }
}

// egui's strong text changes colour, not weight, so each weight is a family.
fn named(name: &'static str) -> FontFamily {
    FontFamily::Name(name.into())
}
pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, named("semibold"))
}
pub fn extrabold(size: f32) -> FontId {
    FontId::new(size, named("extrabold"))
}
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}
pub fn mono_semibold(size: f32) -> FontId {
    FontId::new(size, named("mono-semibold"))
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    for (name, family, like, bytes) in [
        (
            "Overpass-Regular",
            FontFamily::Proportional,
            FontFamily::Proportional,
            &include_bytes!("fonts/Overpass-Regular.ttf")[..],
        ),
        (
            "Overpass-SemiBold",
            named("semibold"),
            FontFamily::Proportional,
            include_bytes!("fonts/Overpass-SemiBold.ttf"),
        ),
        (
            "Overpass-ExtraBold",
            named("extrabold"),
            FontFamily::Proportional,
            include_bytes!("fonts/Overpass-ExtraBold.ttf"),
        ),
        (
            "OverpassMono-Regular",
            FontFamily::Monospace,
            FontFamily::Monospace,
            include_bytes!("fonts/OverpassMono-Regular.ttf"),
        ),
        (
            "OverpassMono-SemiBold",
            named("mono-semibold"),
            FontFamily::Monospace,
            include_bytes!("fonts/OverpassMono-SemiBold.ttf"),
        ),
    ] {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
        // egui's own fonts stay behind ours for other scripts and symbols.
        let defaults = FontDefinitions::default().families[&like].clone();
        fonts.families.insert(
            family,
            std::iter::once(name.to_owned()).chain(defaults).collect(),
        );
    }
    fonts
}

pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    for theme in [Theme::Light, Theme::Dark] {
        ctx.style_mut_of(theme, |style| {
            let dark = theme == Theme::Dark;
            let c = palette(dark);
            let mut v = if dark {
                Visuals::dark()
            } else {
                Visuals::light()
            };
            v.panel_fill = c.ground;
            v.window_fill = c.surface;
            v.window_stroke = Stroke::new(1., c.edge);
            v.window_shadow = egui::Shadow::NONE;
            v.popup_shadow = egui::Shadow::NONE;
            v.window_corner_radius = CornerRadius::same(4);
            v.menu_corner_radius = CornerRadius::same(4);
            v.extreme_bg_color = c.field;
            v.text_edit_bg_color = Some(c.field);
            v.faint_bg_color = c.ground;
            v.weak_text_color = Some(c.muted);
            v.hyperlink_color = c.main;
            v.warn_fg_color = c.release;
            v.error_fg_color = c.hotfix;
            v.selection.bg_fill = c.main.gamma_multiply(0.3);
            v.selection.stroke = Stroke::new(1., c.ink);
            v.override_text_color = None;
            for (state, fill, edge) in [
                (&mut v.widgets.noninteractive, c.surface, c.line),
                (&mut v.widgets.inactive, c.surface, c.edge),
                (&mut v.widgets.hovered, c.surface, c.ink),
                (&mut v.widgets.active, c.line, c.ink),
                (&mut v.widgets.open, c.surface, c.ink),
            ] {
                state.bg_fill = fill;
                state.weak_bg_fill = fill;
                state.bg_stroke = Stroke::new(1., edge);
                state.fg_stroke = Stroke::new(1., c.ink);
                state.corner_radius = CornerRadius::same(4);
                state.expansion = 0.;
            }
            style.visuals = v;
            style.text_styles = [
                (TextStyle::Small, regular(15.)),
                (TextStyle::Body, regular(16.)),
                (TextStyle::Button, regular(16.)),
                (TextStyle::Heading, extrabold(28.)),
                (TextStyle::Monospace, mono(15.)),
            ]
            .into();
            style.spacing.item_spacing = vec2(12., 4.);
            style.spacing.button_padding = vec2(14., 8.);
            style.spacing.icon_width = 20.;
            style.spacing.icon_width_inner = 12.;
            style.spacing.icon_spacing = 10.;
            style.spacing.combo_height = 320.;
            style.animation_time = 0.;
        });
    }
}

/// The desktop's preference, for windowing systems that do not report it.
pub fn system() -> Theme {
    let dark = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("dark"));
    if dark { Theme::Dark } else { Theme::Light }
}

/// The space between groups of controls, on top of the spacing between items.
pub fn gap(ui: &mut Ui) {
    ui.add_space(14.);
}
pub fn label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(semibold(16.)));
}
pub fn help(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(regular(15.))
            .color(colors(ui).muted),
    );
}
/// A single-line field that fills the width.
pub fn edit<'a>(value: &'a mut String) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(value)
        .desired_width(f32::INFINITY)
        .min_size(vec2(0., 44.))
        .align(egui::Align2::LEFT_CENTER)
        .margin(egui::Margin::symmetric(12, 10))
}
pub fn field(ui: &mut Ui, text: &str, value: &mut String) {
    label(ui, text);
    let response = ui.add(edit(value));
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(egui::Role::TextInput, enabled, text));
}
pub fn secondary(text: &str) -> Button<'_> {
    Button::new(text).min_size(vec2(0., 44.))
}
/// A main button in the neutral colour. Lane colours are for branches only.
pub fn primary<'a>(ui: &Ui, text: &'a str) -> Button<'a> {
    let c = colors(ui);
    Button::new(RichText::new(text).font(extrabold(17.)).color(c.on))
        .fill(c.ink)
        .min_size(vec2(125., 48.))
}
/// A card for results and examples.
pub fn card(ui: &Ui) -> Frame {
    let c = colors(ui);
    Frame::new()
        .fill(c.surface)
        .stroke(Stroke::new(1., c.line))
        .inner_margin(14)
        .corner_radius(4)
}

pub fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).heading());
}
fn toggle(ui: &mut Ui, on: bool, text: &str, round: bool, font: FontId) -> egui::Response {
    let c = colors(ui);
    let width = (ui.available_width() - 30.).max(40.);
    let text_layout = ui.painter().layout(text.to_owned(), font, c.ink, width);
    let size = vec2(text_layout.size().x + 30., text_layout.size().y.max(28.));
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        let role = if round {
            egui::Role::RadioButton
        } else {
            egui::Role::CheckBox
        };
        WidgetInfo::selected(role, enabled, on, text)
    });
    let mark = egui::Rect::from_min_size(
        egui::pos2(rect.left(), rect.center().y - 10.),
        vec2(20., 20.),
    );
    let p = ui.painter();
    let edge = Stroke::new(1., if response.hovered() { c.ink } else { c.edge });
    if round {
        p.circle(mark.center(), 9.5, c.field, edge);
        if on {
            p.circle_filled(mark.center(), 6., c.ink);
        }
    } else {
        let fill = if on { c.ink } else { c.field };
        p.rect(mark, 2, fill, edge, egui::StrokeKind::Inside);
        if on {
            let at = |x, y| mark.min + vec2(x, y);
            p.line(
                vec![at(4.5, 10.5), at(8.5, 14.5), at(15.5, 5.5)],
                Stroke::new(2.5, c.on),
            );
        }
    }
    let top = rect.center().y - text_layout.size().y / 2.;
    p.galley(egui::pos2(rect.left() + 30., top), text_layout, c.ink);
    response
}
pub fn check(ui: &mut Ui, on: &mut bool, text: &str) -> egui::Response {
    check_font(ui, on, text, regular(16.))
}
pub fn check_path(ui: &mut Ui, on: &mut bool, path: &str) -> egui::Response {
    check_font(ui, on, path, mono(15.))
}
fn check_font(ui: &mut Ui, on: &mut bool, text: &str, font: FontId) -> egui::Response {
    let mut response = toggle(ui, *on, text, false, font);
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
}
pub fn radio<T: PartialEq>(ui: &mut Ui, value: &mut T, this: T, text: &str) -> egui::Response {
    let mut response = toggle(ui, *value == this, text, true, regular(16.));
    if response.clicked() && *value != this {
        *value = this;
        response.mark_changed();
    }
    response
}
/// A drop-down list of `(value, label, enabled)` with its label above it.
pub fn choice<T: PartialEq + Clone>(
    ui: &mut Ui,
    text: &str,
    width: f32,
    value: &mut T,
    options: &[(T, String, bool)],
) {
    ui.vertical(|ui| {
        ui.set_width(width);
        if !text.is_empty() {
            label(ui, text);
        }
        ui.spacing_mut().interact_size.y = 44.;
        let shown = options
            .iter()
            .find(|(v, ..)| v == value)
            .map_or("Not set", |(_, name, _)| name);
        egui::ComboBox::from_id_salt(text)
            .width(width)
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (option, name, enabled) in options {
                    ui.add_enabled_ui(*enabled, |ui| {
                        ui.selectable_value(value, option.clone(), name);
                    });
                }
            });
    });
}
/// A bordered message. `lead` is its first, heavier words.
pub fn notice(ui: &mut Ui, edge: C, lead: &str, text: &str, add: impl FnOnce(&mut Ui)) {
    let c = colors(ui);
    Frame::new()
        .fill(c.surface)
        .stroke(Stroke::new(1., edge))
        .inner_margin(14)
        .corner_radius(4)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.;
            let mut job = egui::text::LayoutJob::default();
            let format = |font| egui::TextFormat {
                font_id: font,
                color: c.ink,
                ..Default::default()
            };
            if !lead.is_empty() {
                job.append(lead, 0., format(semibold(16.)));
                job.append(" ", 0., format(regular(16.)));
            }
            job.append(text, 0., format(regular(16.)));
            ui.add(egui::Label::new(job).wrap());
            add(ui);
        });
}
/// Text that acts like a link.
pub fn link(ui: &mut Ui, text: &str) -> egui::Response {
    ui.add(egui::Link::new(RichText::new(text).font(regular(15.))))
}
/// Lay out `add` in a fixed part of the window with its own background.
pub fn region<R>(
    ui: &mut Ui,
    name: &str,
    rect: egui::Rect,
    fill: C,
    margin: egui::Margin,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.painter().rect_filled(rect, 0, fill);
    let inner = rect - margin;
    ui.scope_builder(egui::UiBuilder::new().id_salt(name).max_rect(inner), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        add(ui)
    })
    .inner
}
/// A thick outline around the focused control, kept inside `areas`.
pub fn focus_ring(ui: &Ui, areas: &[egui::Rect]) {
    let Some(response) = ui
        .ctx()
        .memory(|m| m.focused())
        .and_then(|id| ui.ctx().read_response(id))
    else {
        return;
    };
    let rect = response.rect;
    let area = areas.iter().find(|a| a.contains(rect.center()));
    if let Some(area) = area {
        ui.painter().with_clip_rect(*area).rect_stroke(
            rect.expand(2.),
            6,
            Stroke::new(3., colors(ui).main),
            egui::StrokeKind::Outside,
        );
    }
}

#[test]
fn every_weight_is_registered() {
    let ctx = egui::Context::default();
    install(&ctx);
    let mut output = ctx.run_ui(Default::default(), |ui| {
        for font in [regular(16.), semibold(16.), extrabold(44.), mono(15.)] {
            ui.label(RichText::new("é Ж v1.2.0").font(font));
        }
    });
    output.textures_delta.clear();
}
