use crate::icons::{Icon, IconCache};
use egui::{
    Align2, Color32, Context, FontId, Margin, Rect, Response, RichText, Sense, Stroke, StrokeKind,
    Ui, pos2, vec2,
};

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub sidebar: Color32,
    pub card: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
    pub control: Color32,
    pub control_hover: Color32,
    pub control_active: Color32,
    pub input_bg: Color32,
    pub overlay: Color32,
}

impl Palette {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                bg: Color32::from_rgb(28, 28, 30),
                sidebar: Color32::from_rgb(36, 36, 38),
                card: Color32::from_rgb(44, 44, 46),
                border: Color32::from_rgb(58, 58, 60),
                text: Color32::from_rgb(245, 245, 247),
                muted: Color32::from_rgb(152, 152, 157),
                accent: Color32::from_rgb(10, 132, 255),
                accent_hover: Color32::from_rgb(64, 156, 255),
                success: Color32::from_rgb(48, 209, 88),
                warning: Color32::from_rgb(255, 214, 10),
                danger: Color32::from_rgb(255, 69, 58),
                control: Color32::from_rgb(58, 58, 60),
                control_hover: Color32::from_rgb(72, 72, 74),
                control_active: Color32::from_rgb(84, 84, 86),
                input_bg: Color32::from_rgb(28, 28, 30),
                overlay: Color32::from_black_alpha(140),
            }
        } else {
            Self {
                dark,
                bg: Color32::from_rgb(245, 245, 247),
                sidebar: Color32::from_rgb(236, 236, 240),
                card: Color32::from_rgb(255, 255, 255),
                border: Color32::from_rgb(217, 217, 222),
                text: Color32::from_rgb(29, 29, 31),
                muted: Color32::from_rgb(110, 110, 115),
                accent: Color32::from_rgb(0, 122, 255),
                accent_hover: Color32::from_rgb(0, 102, 214),
                success: Color32::from_rgb(52, 199, 89),
                warning: Color32::from_rgb(255, 159, 10),
                danger: Color32::from_rgb(255, 59, 48),
                control: Color32::from_rgb(255, 255, 255),
                control_hover: Color32::from_rgb(242, 242, 247),
                control_active: Color32::from_rgb(229, 229, 234),
                input_bg: Color32::from_rgb(255, 255, 255),
                overlay: Color32::from_black_alpha(90),
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonStyle {
    Primary,
    Secondary,
    Ghost,
    Danger,
    DangerGhost,
}

pub fn paint_icon(
    cache: &IconCache,
    painter: &egui::Painter,
    ctx: &Context,
    rect: Rect,
    icon: Icon,
    color: Color32,
) {
    let texture = cache.texture(ctx, icon);
    painter.image(
        texture,
        rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        color,
    );
}

pub fn icon_button(
    ui: &mut Ui,
    cache: &IconCache,
    p: Palette,
    icon: Icon,
    style: ButtonStyle,
    enabled: bool,
) -> Response {
    icon_label_button(ui, cache, p, icon, "", style, enabled)
}

pub fn icon_label_button(
    ui: &mut Ui,
    cache: &IconCache,
    p: Palette,
    icon: Icon,
    label: &str,
    style: ButtonStyle,
    enabled: bool,
) -> Response {
    let font = FontId::proportional(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::PLACEHOLDER);
    let icon_size = 15.0;
    let gap = if label.is_empty() { 0.0 } else { 6.0 };
    let pad_x = if label.is_empty() { 8.0 } else { 12.0 };
    let height = 30.0;
    let width = if label.is_empty() {
        30.0
    } else {
        pad_x * 2.0 + icon_size + gap + galley.size().x
    };
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, height),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let (bg, fg, border) = if !enabled {
        (p.control.gamma_multiply(0.55), p.muted, p.border)
    } else {
        match style {
            ButtonStyle::Primary => (
                if hovered || pressed {
                    p.accent_hover
                } else {
                    p.accent
                },
                Color32::WHITE,
                Color32::TRANSPARENT,
            ),
            ButtonStyle::Secondary => (
                if pressed {
                    p.control_active
                } else if hovered {
                    p.control_hover
                } else {
                    p.control
                },
                p.text,
                p.border,
            ),
            ButtonStyle::Ghost => (
                if pressed {
                    p.control_active
                } else if hovered {
                    p.control_hover
                } else {
                    Color32::TRANSPARENT
                },
                p.text,
                Color32::TRANSPARENT,
            ),
            ButtonStyle::Danger => (
                if hovered || pressed {
                    p.danger.gamma_multiply(0.9)
                } else {
                    p.danger
                },
                Color32::WHITE,
                Color32::TRANSPARENT,
            ),
            ButtonStyle::DangerGhost => (
                if pressed {
                    p.danger.gamma_multiply(0.22)
                } else if hovered {
                    p.danger.gamma_multiply(0.14)
                } else {
                    Color32::TRANSPARENT
                },
                p.danger,
                Color32::TRANSPARENT,
            ),
        }
    };
    let painter = ui.painter_at(rect);
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, 8.0, bg);
    }
    if border != Color32::TRANSPARENT {
        painter.rect_stroke(rect, 8.0, Stroke::new(1.0, border), StrokeKind::Inside);
    }
    if label.is_empty() {
        let icon_rect = Rect::from_center_size(rect.center(), vec2(icon_size, icon_size));
        paint_icon(cache, &painter, ui.ctx(), icon_rect, icon, fg);
    } else {
        let icon_rect = Rect::from_min_size(
            pos2(rect.left() + pad_x, rect.center().y - icon_size / 2.0),
            vec2(icon_size, icon_size),
        );
        paint_icon(cache, &painter, ui.ctx(), icon_rect, icon, fg);
        painter.galley(
            pos2(
                rect.left() + pad_x + icon_size + gap,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            fg,
        );
    }
    response
}

pub fn sidebar_item(
    ui: &mut Ui,
    cache: &IconCache,
    p: Palette,
    icon: Icon,
    label: &str,
    selected: bool,
    enabled: bool,
) -> Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, 34.0),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hovered = enabled && response.hovered();
    let painter = ui.painter_at(rect);
    if selected {
        painter.rect_filled(rect, 8.0, p.accent);
    } else if hovered {
        painter.rect_filled(rect, 8.0, p.control_hover);
    }
    let fg = if !enabled {
        p.muted
    } else if selected {
        Color32::WHITE
    } else {
        p.text
    };
    let icon_rect = Rect::from_min_size(
        pos2(rect.left() + 10.0, rect.center().y - 8.0),
        vec2(16.0, 16.0),
    );
    paint_icon(cache, &painter, ui.ctx(), icon_rect, icon, fg);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(13.5), fg);
    painter.galley(
        pos2(rect.left() + 36.0, rect.center().y - galley.size().y / 2.0),
        galley,
        fg,
    );
    response
}

pub fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    p: Palette,
    options: &[(T, &str)],
    current: &mut T,
) -> bool {
    let mut changed = false;
    egui::Frame::NONE
        .fill(p.control)
        .corner_radius(8)
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (value, label) in options {
                    let selected = *current == *value;
                    let galley = ui.painter().layout_no_wrap(
                        (*label).to_string(),
                        FontId::proportional(12.0),
                        Color32::PLACEHOLDER,
                    );
                    let width = galley.size().x + 16.0;
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(width, 24.0), Sense::click());
                    let hovered = response.hovered();
                    let painter = ui.painter_at(rect);
                    if selected {
                        painter.rect_filled(rect, 6.0, p.accent);
                    } else if hovered {
                        painter.rect_filled(rect, 6.0, p.control_hover);
                    }
                    let fg = if selected { Color32::WHITE } else { p.text };
                    painter.galley(
                        pos2(
                            rect.center().x - galley.size().x / 2.0,
                            rect.center().y - galley.size().y / 2.0,
                        ),
                        galley,
                        fg,
                    );
                    if response.clicked() && !selected {
                        *current = *value;
                        changed = true;
                    }
                }
            });
        });
    changed
}

pub fn badge(ui: &mut Ui, p: Palette, text: &str, color: Color32) {
    let _ = p;
    egui::Frame::NONE
        .fill(color.gamma_multiply(0.16))
        .corner_radius(6)
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.5).strong().color(color));
        });
}

pub fn card_frame(p: Palette) -> egui::Frame {
    egui::Frame::NONE
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(12)
        .inner_margin(Margin::same(16))
}

pub fn card<R>(ui: &mut Ui, p: Palette, add_contents: impl FnOnce(&mut Ui) -> R) -> R {
    card_frame(p)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui)
        })
        .inner
}

pub fn section_title(ui: &mut Ui, p: Palette, text: &str) {
    ui.label(RichText::new(text).size(12.0).strong().color(p.muted));
}

pub fn empty_state_icon(ui: &mut Ui, cache: &IconCache, p: Palette, icon: Icon, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    paint_icon(cache, ui.painter(), ui.ctx(), rect, icon, p.muted);
}

#[allow(dead_code)]
fn _align_hint(_: Align2) {}
