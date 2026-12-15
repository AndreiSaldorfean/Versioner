use crate::gui::theme::colors;
use eframe::egui::{self, Align2, Color32 as C, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};

pub fn show(ui: &mut Ui, focus: &mut usize, format: &str, main: &str) {
    let c = colors(ui);
    let (main_color, develop, bg) = (c.main, c.develop, c.surface);
    let lanes = [c.feature, c.release, c.hotfix];
    let (muted, line) = (c.muted, c.line);
    ui.horizontal_wrapped(|ui| {
        for (i, text) in ["Feature", "Release", "Hotfix"].iter().enumerate() {
            let label = egui::RichText::new(*text).color(lanes[i]).strong();
            ui.selectable_value(focus, i, label);
        }
    });
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 263.), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 12., bg);
    let left = rect.left() + 89.;
    let width = (rect.width() - left + rect.left() - 19.).max(80.);
    let at = |x: f32, row: usize| pos2(left + width * x, rect.top() + 64. + row as f32 * 41.);
    let font = FontId::proportional(13.);
    p.text(
        rect.left_top() + vec2(14., 16.),
        Align2::LEFT_CENTER,
        "Example history",
        font.clone(),
        muted,
    );
    let end = rect.right_top() + vec2(-15., 16.);
    p.text(
        end - vec2(34., 0.),
        Align2::RIGHT_CENTER,
        "Time",
        font.clone(),
        muted,
    );
    p.arrow(end - vec2(26., 0.), vec2(26., 0.), Stroke::new(1.3, muted));
    for (row, (label, color, kind)) in [
        (main, main_color, None),
        ("hotfix", lanes[2], Some(2)),
        ("release", lanes[1], Some(1)),
        ("develop", develop, None),
        ("feature", lanes[0], Some(0)),
    ]
    .into_iter()
    .enumerate()
    {
        let start = at(0., row);
        let bounds = Rect::from_center_size(
            pos2(rect.center().x, start.y),
            vec2(rect.width() - 12., 31.),
        );
        if let Some(i) = kind {
            let response = ui
                .interact(bounds, ui.scope_id().with(("lane", i)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                *focus = i;
            }
            if *focus == i || response.hovered() {
                p.rect_filled(bounds, 7., color.gamma_multiply(0.13));
            }
        }
        p.text(
            pos2(rect.left() + 14., start.y),
            Align2::LEFT_CENTER,
            label,
            FontId::monospace(13.),
            color,
        );
        p.line_segment(
            [start, at(1., row)],
            Stroke::new(
                if kind.is_none() { 2.5 } else { 1. },
                if kind.is_none() { color } else { line },
            ),
        );
    }
    let node = |x, row, c, merge: bool| {
        let center = at(x, row);
        p.circle_filled(center, 7., bg);
        p.circle_stroke(center, 5., Stroke::new(2., c));
        if !merge {
            p.circle_filled(center, 3.8, c);
        }
    };
    // Each transition leaves its source horizontally and joins the destination tangentially.
    let curve = |a: egui::Pos2, b: egui::Pos2, i: usize| {
        let c = lanes[i];
        let mid = (a.x + b.x) * 0.5;
        let stroke = Stroke::new(if *focus == i { 3.5 } else { 2.1 }, c);
        p.add(egui::epaint::CubicBezierShape::from_points_stroke(
            [a, pos2(mid, a.y), pos2(mid, b.y), b],
            false,
            C::TRANSPARENT,
            stroke,
        ));
    };
    for (i, origin, lane, start, first, last, finish) in [
        (0, 3, 4, 0.03, 0.135, 0.235, 0.34),
        (1, 3, 2, 0.39, 0.47, 0.55, 0.66),
        (2, 0, 1, 0.72, 0.79, 0.85, 0.97),
    ] {
        let c = lanes[i];
        curve(at(start, origin), at(first, lane), i);
        p.line_segment(
            [at(first, lane), at(last, lane)],
            Stroke::new(if *focus == i { 3.5 } else { 2.1 }, c),
        );
        curve(at(last, lane), at(finish, 3), i);
        if i != 0 {
            curve(at(last, lane), at(finish, 0), i);
            node(finish, 0, c, true);
        }
        node(
            start,
            origin,
            if origin == 0 { main_color } else { develop },
            false,
        );
        node(first, lane, c, false);
        node(last, lane, c, false);
        node(finish, 3, c, true);
    }
    node(0.03, 0, main_color, false);
    for (x, version) in [(0.03, "1.1.0"), (0.66, "1.2.0"), (0.97, "1.2.1")] {
        let tag = format.replace("{version}", version);
        let label = if tag.chars().count() > 10 {
            version
        } else {
            &tag
        };
        let center = at(x, 0);
        let align = if x > 0.9 {
            Align2::RIGHT_CENTER
        } else if x < 0.1 {
            Align2::LEFT_CENTER
        } else {
            Align2::CENTER_CENTER
        };
        p.text(
            center - vec2(0., 22.),
            align,
            label,
            FontId::monospace(12.),
            main_color,
        );
    }
}
