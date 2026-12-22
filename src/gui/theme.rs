use eframe::egui::{self, Color32, FontFamily, FontId, Stroke, TextStyle};

pub(super) const ACCENT: Color32 = Color32::from_rgb(69, 211, 188);
pub(super) fn install_click_cursor(ctx: &egui::Context) {
    ctx.on_end_pass(
        "gamepkg_click_cursor",
        std::sync::Arc::new(|ctx| {
            // Respect text, resize and drag cursors chosen by individual widgets.
            if ctx.output(|output| output.cursor_icon) != egui::CursorIcon::Default {
                return;
            }
            let hovered = ctx.interaction_snapshot(|interaction| interaction.hovered.clone());
            if hovered.iter().any(|id| {
                ctx.read_response(*id).is_some_and(|response| {
                    response.enabled() && response.hovered() && response.sense.senses_click()
                })
            }) {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
        }),
    );
}
pub(super) fn apply(ctx: &egui::Context, dark: bool, scale: u16) {
    let mut style = egui::Style::default();
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let (background, surface, raised, text, muted, border) = if dark {
        (
            Color32::from_rgb(18, 20, 22),
            Color32::from_rgb(25, 28, 30),
            Color32::from_rgb(38, 42, 45),
            Color32::from_rgb(238, 241, 241),
            Color32::from_rgb(159, 171, 174),
            Color32::from_rgb(57, 64, 66),
        )
    } else {
        (
            Color32::from_rgb(243, 245, 245),
            Color32::WHITE,
            Color32::from_rgb(228, 233, 232),
            Color32::from_rgb(22, 33, 34),
            Color32::from_rgb(65, 82, 82),
            Color32::from_rgb(179, 192, 191),
        )
    };
    visuals.panel_fill = background;
    visuals.window_fill = surface;
    visuals.extreme_bg_color = surface;
    visuals.faint_bg_color = surface;
    visuals.override_text_color = Some(text);
    visuals.hyperlink_color = if dark {
        ACCENT
    } else {
        Color32::from_rgb(0, 103, 88)
    };
    visuals.selection.bg_fill = if dark {
        Color32::from_rgb(30, 76, 70)
    } else {
        Color32::from_rgb(190, 229, 219)
    };
    visuals.selection.stroke = Stroke::new(1.0_f32, text);
    visuals.widgets.noninteractive.bg_fill = surface;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, muted);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, border);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.bg_fill = raised;
        widget.weak_bg_fill = raised;
        widget.fg_stroke = Stroke::new(1.0_f32, text);
        widget.bg_stroke = Stroke::new(1.0_f32, border);
        widget.corner_radius = 6.into();
    }
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.5_f32, visuals.hyperlink_color);
    visuals.widgets.active.bg_fill = if dark {
        Color32::from_rgb(30, 76, 70)
    } else {
        Color32::from_rgb(190, 229, 219)
    };
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, text);
    style.visuals = visuals;
    style.wrap_mode = Some(egui::TextWrapMode::Wrap);
    style.spacing.item_spacing = egui::vec2(10.0, 7.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.interact_size = egui::vec2(40.0, 32.0);
    style.spacing.window_margin = egui::Margin::same(20);
    for (kind, size) in [
        (TextStyle::Heading, 30.0),
        (TextStyle::Body, 15.0),
        (TextStyle::Button, 15.0),
        (TextStyle::Small, 12.5),
        (TextStyle::Monospace, 15.0),
    ] {
        style.text_styles.insert(
            kind.clone(),
            FontId::new(
                size,
                if kind == TextStyle::Monospace {
                    FontFamily::Monospace
                } else {
                    FontFamily::Proportional
                },
            ),
        );
    }
    ctx.set_style(style);
    ctx.set_zoom_factor(f32::from(scale) / 100.0);
}

pub(super) fn primary(label: &str) -> egui::Button<'_> {
    egui::Button::new(
        egui::RichText::new(label)
            .strong()
            .color(Color32::from_rgb(5, 35, 35)),
    )
    .fill(ACCENT)
    .min_size(egui::vec2(96.0, 34.0))
}

pub(super) fn muted(ui: &egui::Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(159, 171, 174)
    } else {
        Color32::from_rgb(65, 82, 82)
    }
}

pub(super) fn status(ui: &mut egui::Ui, text: &str, ready: bool, available: bool) {
    let color = if ready {
        if ui.visuals().dark_mode {
            ACCENT
        } else {
            Color32::from_rgb(0, 100, 79)
        }
    } else if available {
        muted(ui)
    } else if ui.visuals().dark_mode {
        Color32::from_rgb(232, 184, 112)
    } else {
        Color32::from_rgb(125, 74, 0)
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, _) = ui.allocate_exact_size(egui::vec2(7.0, 7.0), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 3.5, color);
        ui.label(egui::RichText::new(text).color(color).size(13.0));
    });
}

pub(super) fn cover(ui: &mut egui::Ui, id: &str, size: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let palette = [
        ACCENT,
        Color32::from_rgb(143, 184, 255),
        Color32::from_rgb(255, 201, 122),
        Color32::from_rgb(210, 170, 255),
    ];
    let index = id
        .bytes()
        .fold(0usize, |sum, b| sum.wrapping_add(b as usize))
        % palette.len();
    let accent = palette[index];
    let painter = ui.painter();
    painter.rect_filled(rect, 12, Color32::from_rgb(39, 47, 47));
    let body = egui::Rect::from_center_size(rect.center(), egui::vec2(size * 0.70, size * 0.40));
    painter.rect_filled(body, 8, accent);
    let dark = Color32::from_rgb(18, 30, 30);
    let left = body.center() - egui::vec2(size * 0.18, 0.0);
    painter.line_segment(
        [
            left - egui::vec2(size * 0.07, 0.0),
            left + egui::vec2(size * 0.07, 0.0),
        ],
        Stroke::new(3.0_f32, dark),
    );
    painter.line_segment(
        [
            left - egui::vec2(0.0, size * 0.07),
            left + egui::vec2(0.0, size * 0.07),
        ],
        Stroke::new(3.0_f32, dark),
    );
    for offset in [
        egui::vec2(size * 0.14, size * 0.04),
        egui::vec2(size * 0.23, -size * 0.04),
    ] {
        painter.circle_filled(body.center() + offset, size * 0.035, dark);
    }
    if response.hovered() {
        painter.rect_stroke(
            rect,
            12,
            Stroke::new(2.0_f32, accent),
            egui::StrokeKind::Inside,
        );
    }
    response
}
