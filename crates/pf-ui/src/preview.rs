use egui::{
    Align2, Color32, ColorImage, Context, FontId, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use pf_core::{RgbaImage, RoleId, Variant};
use std::collections::HashMap;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewBackground {
    Checker,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct TextureKey {
    theme_id: String,
    role: RoleId,
    variant: usize,
    frame: usize,
}

pub struct PreviewState {
    pub background: PreviewBackground,
    pub zoom: f32,
    pub show_hotspot: bool,
    pub playing: bool,
    textures: HashMap<TextureKey, TextureHandle>,
}

impl Default for PreviewState {
    fn default() -> Self {
        Self::new()
    }
}

impl PreviewState {
    pub fn new() -> Self {
        Self {
            background: PreviewBackground::Checker,
            zoom: 2.0,
            show_hotspot: true,
            playing: true,
            textures: HashMap::new(),
        }
    }

    pub fn clear(&mut self) {
        self.textures.clear();
    }

    /// Return the current frame index and, for animated variants, the delay until the next frame.
    pub fn current_frame(variant: &Variant, playing: bool, time: f64) -> (usize, Option<Duration>) {
        if !playing || variant.frames.len() <= 1 {
            return (0, None);
        }
        let total: u64 = variant
            .frames
            .iter()
            .map(|frame| frame.delay_ms.max(1) as u64)
            .sum();
        if total == 0 {
            return (0, None);
        }
        let elapsed = ((time.max(0.0) * 1000.0) as u64) % total;
        let mut cursor = 0u64;
        for (index, frame) in variant.frames.iter().enumerate() {
            let delay = frame.delay_ms.max(1) as u64;
            if elapsed < cursor + delay {
                return (index, Some(Duration::from_millis(delay)));
            }
            cursor += delay;
        }
        (
            0,
            Some(Duration::from_millis(
                variant.frames[0].delay_ms.max(1) as u64
            )),
        )
    }

    /// Draw the preview canvas. Returns a new hotspot if the user clicked or dragged on the canvas.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        theme_id: &str,
        role: RoleId,
        variant_idx: usize,
        variant: &Variant,
        frame_idx: usize,
    ) -> Option<(u16, u16)> {
        let frame = variant
            .frames
            .get(frame_idx)
            .or_else(|| variant.frames.first())?;
        let image = &frame.image;
        let canvas_width = ui.available_width().clamp(280.0, 460.0);
        let (canvas_rect, response) =
            ui.allocate_exact_size(vec2(canvas_width, 360.0), Sense::click_and_drag());
        let painter = ui.painter_at(canvas_rect);
        let dark = ui.visuals().dark_mode;

        match self.background {
            PreviewBackground::Checker => {
                let light = if dark {
                    Color32::from_rgb(44, 44, 46)
                } else {
                    Color32::from_rgb(242, 242, 247)
                };
                let shade = if dark {
                    Color32::from_rgb(36, 36, 38)
                } else {
                    Color32::from_rgb(229, 229, 234)
                };
                painter.rect_filled(canvas_rect, 12, light);
                let cell = 18.0;
                let cols = (canvas_rect.width() / cell).ceil() as i32;
                let rows = (canvas_rect.height() / cell).ceil() as i32;
                for row in 0..rows {
                    for col in 0..cols {
                        if (row + col) % 2 == 0 {
                            continue;
                        }
                        let min = canvas_rect.min + vec2(col as f32 * cell, row as f32 * cell);
                        let max = pos2(
                            (min.x + cell).min(canvas_rect.max.x),
                            (min.y + cell).min(canvas_rect.max.y),
                        );
                        painter.rect_filled(Rect::from_min_max(min, max), 0, shade);
                    }
                }
            }
            PreviewBackground::Light => {
                painter.rect_filled(canvas_rect, 12, Color32::from_rgb(245, 245, 247));
            }
            PreviewBackground::Dark => {
                painter.rect_filled(canvas_rect, 12, Color32::from_rgb(28, 28, 30));
            }
        }
        painter.rect_stroke(
            canvas_rect,
            12,
            Stroke::new(
                1.0,
                if dark {
                    Color32::from_rgb(58, 58, 60)
                } else {
                    Color32::from_rgb(209, 209, 214)
                },
            ),
            StrokeKind::Inside,
        );

        let max_w = canvas_rect.width() * 0.78;
        let max_h = canvas_rect.height() * 0.78;
        let fit = (max_w / image.width as f32)
            .min(max_h / image.height as f32)
            .min(1.0);
        let scale = (self.zoom * fit).max(0.25);
        let display_size = vec2(image.width as f32 * scale, image.height as f32 * scale);
        let image_rect = Rect::from_center_size(canvas_rect.center(), display_size);

        painter.rect_filled(
            image_rect.expand(3.0),
            6,
            Color32::from_black_alpha(if dark { 90 } else { 35 }),
        );
        let key = TextureKey {
            theme_id: theme_id.to_string(),
            role,
            variant: variant_idx,
            frame: frame_idx.min(variant.frames.len().saturating_sub(1)),
        };
        let texture = self.texture(ui.ctx(), key, image);
        painter.image(
            texture.id(),
            image_rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );

        if self.show_hotspot {
            let hotspot = pos2(
                image_rect.left() + (variant.hotspot.0 as f32 + 0.5) * scale,
                image_rect.top() + (variant.hotspot.1 as f32 + 0.5) * scale,
            );
            let accent = if dark {
                Color32::from_rgb(10, 132, 255)
            } else {
                Color32::from_rgb(0, 122, 255)
            };
            let stroke = Stroke::new(1.5, accent);
            painter.line_segment(
                [
                    pos2(image_rect.left(), hotspot.y),
                    pos2(image_rect.right(), hotspot.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(hotspot.x, image_rect.top()),
                    pos2(hotspot.x, image_rect.bottom()),
                ],
                stroke,
            );
            painter.circle_stroke(hotspot, 5.0, Stroke::new(2.0, Color32::WHITE));
            painter.circle_stroke(hotspot, 5.0, Stroke::new(1.0, accent));
        }

        if !self.show_hotspot {
            painter.text(
                canvas_rect.right_bottom() - vec2(10.0, 8.0),
                Align2::RIGHT_BOTTOM,
                format!("{}x{} · {:.0}%", image.width, image.height, scale * 100.0),
                FontId::proportional(11.0),
                if dark {
                    Color32::from_rgb(152, 152, 157)
                } else {
                    Color32::from_rgb(110, 110, 115)
                },
            );
        }

        if response.clicked() || response.dragged() {
            if let Some(pos) = response.interact_pointer_pos() {
                if image_rect.contains(pos) {
                    let x = ((pos.x - image_rect.left()) / scale)
                        .floor()
                        .clamp(0.0, image.width.saturating_sub(1) as f32)
                        as u16;
                    let y = ((pos.y - image_rect.top()) / scale)
                        .floor()
                        .clamp(0.0, image.height.saturating_sub(1) as f32)
                        as u16;
                    return Some((x, y));
                }
            }
        }
        None
    }

    fn texture(&mut self, ctx: &Context, key: TextureKey, image: &RgbaImage) -> &TextureHandle {
        self.textures.entry(key).or_insert_with(|| {
            let color_image = ColorImage::from_rgba_unmultiplied(
                [image.width as usize, image.height as usize],
                &image.pixels,
            );
            ctx.load_texture("cursor-preview", color_image, TextureOptions::LINEAR)
        })
    }
}

#[allow(dead_code)]
fn _pos2_type_hint(_: Pos2) {}
