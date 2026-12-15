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
