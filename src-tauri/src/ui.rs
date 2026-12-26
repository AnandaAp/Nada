use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use egui::{
    Align, Color32, ColorImage, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout, Margin,
    Order, PointerButton, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId,
};

use crate::eq::{EqPreset, EqSettings, EQ_BAND_LABELS, EQ_MAX_GAIN_DB};
use crate::icons::{self, PackIcon};
use crate::library::{load_library, save_library, LocalLibrary};
use crate::lyrics::{active_lyric_index, fetch_lyrics, LyricsData};
use crate::media::{MediaEngine, MediaSnapshot, PlayRequest, StreamInput};
use crate::offline::{
    format_bytes, load_offline_index, offline_dir, safe_offline_filename, save_offline_index,
    OfflineEntry, OfflineIndex,
};
use crate::profile::{
    containing_folder_url, default_backup_path, format_listen_duration, profile_initials,
    read_backup, write_backup, AudioQualityPref, LocalBackup, ONBOARDING_TASTES,
};
use crate::remote::DesktopBackend;
use crate::updater::{check_for_updates, UpdateCheckResult};
use crate::{HomeItem, StreamsResponse, Track};
use nada_core::{
    format_subscriber_count, AlbumDetail, AlbumSummary, ArtistDetail, ArtistSummary, Language,
};
use tray_icon::menu::CheckMenuItem;

// ============================================================================
// iLaras v2.0 + Glisse Liquid Glass Design Tokens
// ============================================================================

const BG_STUDIO: Color32 = Color32::from_rgb(17, 17, 16); // #111110
const SURFACE_PANEL: Color32 = Color32::from_rgb(24, 24, 32); // #181820
const SURFACE_CARD: Color32 = Color32::from_rgb(34, 34, 43); // #22222b
const TEXT_MAIN: Color32 = Color32::from_rgb(245, 245, 247); // #f5f5f7
const TEXT_MUTED: Color32 = Color32::from_rgb(172, 172, 182); // #acacb6
const TEXT_DIMMED: Color32 = Color32::from_rgb(148, 148, 158); // #94949e
const ACCENT_BRASS: Color32 = Color32::from_rgb(217, 119, 6); // #d97706
const ACCENT_GOLD: Color32 = Color32::from_rgb(245, 158, 11); // #f59e0b
const GLASS_TERRACOTTA: Color32 = Color32::from_rgb(214, 90, 56); // #d65a38
const STATUS_JADE: Color32 = Color32::from_rgb(16, 185, 129); // #10b981

// Properly premultiplied RGBA (every RGB channel <= alpha, avoiding additive white bloom)
const GLASS_BASE: Color32 = Color32::from_rgba_premultiplied(28, 28, 34, 195);
const GLASS_HOVER: Color32 = Color32::from_rgba_premultiplied(48, 48, 58, 225);
const GLASS_EDGE: Color32 = Color32::from_rgba_premultiplied(22, 22, 22, 22);
const GLASS_RIM_LIGHT: Color32 = Color32::from_rgba_premultiplied(34, 33, 32, 34);

// ============================================================================
// Crisp Vector Icons & Studio Precision Controls (Zero Missing-Glyph Tofu)
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Search,
    Clear,
    Minimize,
    Home,
    Refresh,
    Back,
    Prev,
    Play,
    Pause,
    Loading,
    Next,
    Repeat,
    RepeatOne,
    Shuffle,
    Queue,
    Pip,
    Fullscreen,
    ExitFullscreen,
    Expand,
    Collapse,
    Volume,
    VolumeMuted,
    // Nada 2.0 icon pack additions
    Lyrics,
    Library,
    Video,
    Device,
    Favorite,
    AddQueue,
    AddPlaylist,
    Download,
    Share,
    More,
    Profile,
    Settings,
    Pin,
}

/// Eased 0..1 fade-in progress for a texture, measured from the first time it is painted.
/// Keeps cover/avatar changes from popping in abruptly (revisits stay fully opaque).
fn image_fade_alpha(ctx: &egui::Context, tex_id: egui::TextureId) -> f32 {
    let now = ctx.input(|i| i.time);
    let key = Id::new(("img_fade_seen", tex_id));
    let first = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(key, || now));
    let t = ((now - first) / 0.28).clamp(0.0, 1.0) as f32;
    if t < 1.0 {
        ctx.request_repaint();
    }
    1.0 - (1.0 - t).powi(3)
}

/// Eased progress (0..1) and "still flying" flag for a forward shared-element transition.
fn hero_progress(hero: &Option<SharedHero>) -> (f32, bool) {
    match hero {
        Some(h) => {
            let raw_t = (h.started_at.elapsed().as_secs_f32() / 0.34).clamp(0.0, 1.0);
            (1.0 - (1.0 - raw_t).powi(3), raw_t < 1.0)
        }
        None => (1.0, false),
    }
}

fn paint_rounded_image(
    painter: &egui::Painter,
    rect: Rect,
    tex_id: egui::TextureId,
    radius: u8,
) {
    let a = image_fade_alpha(painter.ctx(), tex_id);
    let tint = Color32::from_white_alpha((a * 255.0).round() as u8);
    paint_rounded_image_tinted(painter, rect, tex_id, radius, tint);
}

fn cover_uv(rect: Rect, tex_size: Vec2) -> Rect {
    if tex_size.x > 0.0 && tex_size.y > 0.0 && rect.height() > 0.0 {
        let rect_aspect = rect.width() / rect.height();
        let tex_aspect = tex_size.x / tex_size.y;
        if rect_aspect > tex_aspect {
            let vh = tex_aspect / rect_aspect;
            let y0 = (1.0 - vh) * 0.5;
            Rect::from_min_max(Pos2::new(0.0, y0), Pos2::new(1.0, y0 + vh))
        } else {
            let vw = rect_aspect / tex_aspect;
            let x0 = (1.0 - vw) * 0.5;
            Rect::from_min_max(Pos2::new(x0, 0.0), Pos2::new(x0 + vw, 1.0))
        }
    } else {
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))
    }
}

fn paint_rounded_image_tinted(
    painter: &egui::Painter,
    rect: Rect,
    tex_id: egui::TextureId,
    radius: u8,
    tint: Color32,
) {
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    paint_rounded_image_tinted_uv(painter, rect, tex_id, radius, uv, tint);
}

fn paint_rounded_image_tinted_uv(
    painter: &egui::Painter,
    rect: Rect,
    tex_id: egui::TextureId,
    radius: u8,
    uv: Rect,
    tint: Color32,
) {
    let shape = egui::epaint::RectShape::filled(rect, CornerRadius::same(radius), tint)
        .with_texture(tex_id, uv);
    painter.add(Shape::Rect(shape));
}

fn paint_video_skeleton(
    painter: &egui::Painter,
    ctx: &egui::Context,
    rect: Rect,
    radius: u8,
    alpha_mul: f32,
    has_frame: bool,
    show_pill: bool,
) {
    if alpha_mul <= 0.01 || rect.width() < 8.0 || rect.height() < 8.0 {
        return;
    }

    let t = ctx.input(|i| i.time) as f32;
    let veil_alpha = if has_frame {
        (128.0 * alpha_mul).round() as u8
    } else {
        (228.0 * alpha_mul).round() as u8
    };
    let base_col = if has_frame {
        Color32::from_rgba_unmultiplied(10, 10, 15, veil_alpha)
    } else {
        Color32::from_rgba_unmultiplied(20, 21, 29, veil_alpha)
    };
    painter.rect_filled(rect, CornerRadius::same(radius), base_col);

    // Sweeping diagonal shimmer band clipped to the video surface
    let period = 1.45_f32;
    let progress = (t % period) / period;
    let band_w = (rect.width() * 0.42).max(90.0);
    let skew = rect.height() * 0.28;
    let travel = rect.width() + band_w + skew;
    let band_left = rect.left() - band_w - skew + progress * travel;
    let peak_alpha = ((if has_frame { 24.0 } else { 32.0 }) * alpha_mul).round() as u8;
    let hi = Color32::from_rgba_unmultiplied(255, 255, 255, peak_alpha);

    let clipped = painter.with_clip_rect(rect);
    let mut mesh = egui::Mesh::default();
    let x0 = band_left;
    let x1 = band_left + band_w * 0.5;
    let x2 = band_left + band_w;
    let top = rect.top();
    let bot = rect.bottom();
    mesh.colored_vertex(Pos2::new(x0 + skew, top), Color32::TRANSPARENT);
    mesh.colored_vertex(Pos2::new(x1 + skew, top), hi);
    mesh.colored_vertex(Pos2::new(x2 + skew, top), Color32::TRANSPARENT);
    mesh.colored_vertex(Pos2::new(x0, bot), Color32::TRANSPARENT);
    mesh.colored_vertex(Pos2::new(x1, bot), hi);
    mesh.colored_vertex(Pos2::new(x2, bot), Color32::TRANSPARENT);
    mesh.add_triangle(0, 1, 4);
    mesh.add_triangle(0, 4, 3);
    mesh.add_triangle(1, 2, 5);
    mesh.add_triangle(1, 5, 4);
    clipped.add(Shape::mesh(mesh));

    if show_pill {
        let pill_rect = Rect::from_center_size(rect.center(), Vec2::new(144.0, 32.0));
        painter.rect_filled(
            pill_rect,
            CornerRadius::same(16),
            Color32::from_rgba_unmultiplied(18, 18, 24, (196.0 * alpha_mul).round() as u8),
        );
        painter.rect_stroke(
            pill_rect,
            CornerRadius::same(16),
            Stroke::new(
                1.0,
                Color32::from_rgba_unmultiplied(255, 255, 255, (36.0 * alpha_mul).round() as u8),
            ),
            StrokeKind::Inside,
        );
        let pulse = (t * 4.2).sin() * 0.5 + 0.5;
        let dot_a = ((135.0 + 115.0 * pulse) * alpha_mul).round() as u8;
        let dot_pos = Pos2::new(pill_rect.left() + 18.0, pill_rect.center().y);
        painter.circle_filled(
            dot_pos,
            3.5 + pulse * 0.8,
            Color32::from_rgba_unmultiplied(ACCENT_GOLD.r(), ACCENT_GOLD.g(), ACCENT_GOLD.b(), dot_a),
        );
        let label = if has_frame { "Buffering…" } else { "Memuat video…" };
        painter.text(
            Pos2::new(pill_rect.left() + 30.0, pill_rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(11.5),
            Color32::from_rgba_unmultiplied(
                TEXT_MAIN.r(),
                TEXT_MAIN.g(),
                TEXT_MAIN.b(),
                (235.0 * alpha_mul).round() as u8,
            ),
        );
    }

    ctx.request_repaint();
}

/// Pack "Segarkan" circular arrow; `rot` (radians) spins the whole glyph for hover/click motion.
fn paint_refresh_icon(painter: &egui::Painter, center: Pos2, size: f32, color: Color32, rot: f32) {
    icons::paint(painter, center, size, PackIcon::Refresh, color, rot);
}

impl IconKind {
    /// Icon from the Nada 2.0 pack, or `None` for the few app-specific glyphs
    /// (Clear, Minimize, Loading, ExitFullscreen) that the pack does not ship.
    fn pack(self) -> Option<PackIcon> {
        Some(match self {
            IconKind::Search => PackIcon::Search,
            IconKind::Home => PackIcon::Home,
            IconKind::Refresh => PackIcon::Refresh,
            IconKind::Back => PackIcon::Back,
            IconKind::Prev => PackIcon::Prev,
            IconKind::Play => PackIcon::Play,
            IconKind::Pause => PackIcon::Pause,
            IconKind::Next => PackIcon::Next,
            IconKind::Repeat => PackIcon::Repeat,
            IconKind::RepeatOne => PackIcon::RepeatOne,
            IconKind::Shuffle => PackIcon::Shuffle,
            IconKind::Queue => PackIcon::Queue,
            IconKind::Pip => PackIcon::Pip,
            IconKind::Fullscreen => PackIcon::Fullscreen,
            IconKind::Expand => PackIcon::Expand,
            IconKind::Collapse => PackIcon::Collapse,
            IconKind::Volume => PackIcon::Volume,
            IconKind::VolumeMuted => PackIcon::Muted,
            IconKind::Lyrics => PackIcon::Lyrics,
            IconKind::Library => PackIcon::Library,
            IconKind::Video => PackIcon::Video,
            IconKind::Device => PackIcon::Device,
            IconKind::Favorite => PackIcon::Favorite,
            IconKind::AddQueue => PackIcon::AddQueue,
            IconKind::AddPlaylist => PackIcon::AddPlaylist,
            IconKind::Download => PackIcon::Download,
            IconKind::Share => PackIcon::Share,
            IconKind::More => PackIcon::More,
            IconKind::Profile => PackIcon::Profile,
            IconKind::Settings => PackIcon::Settings,
            IconKind::Clear
            | IconKind::Minimize
            | IconKind::Loading
            | IconKind::ExitFullscreen
            | IconKind::Pin => {
                return None
            }
        })
    }
}

fn paint_icon(
    ui: &Ui,
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    kind: IconKind,
    color: Color32,
) {
    if let Some(pack) = kind.pack() {
        icons::paint(painter, center, size, pack, color, 0.0);
        return;
    }

    let s = size * 0.5;
    let stroke = Stroke::new((size * 0.115).clamp(1.4, 2.2), color);

    match kind {
        IconKind::Clear => {
            let d = s * 0.56;
            painter.line_segment(
                [Pos2::new(center.x - d, center.y - d), Pos2::new(center.x + d, center.y + d)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(center.x + d, center.y - d), Pos2::new(center.x - d, center.y + d)],
                stroke,
            );
        }
        IconKind::Minimize => {
            let d = s * 0.58;
            painter.line_segment(
                [Pos2::new(center.x - d, center.y), Pos2::new(center.x + d, center.y)],
                stroke,
            );
        }
        IconKind::Loading => {
            let t = ui.input(|i| i.time) as f32;
            ui.ctx().request_repaint();
            let r = s * 0.66;
            let segs = 14;
            let start = t * 5.0;
            let sweep = std::f32::consts::PI * 1.35;
            let pts: Vec<Pos2> = (0..=segs)
                .map(|i| {
                    let a = start + sweep * (i as f32 / segs as f32);
                    Pos2::new(center.x + a.cos() * r, center.y + a.sin() * r)
                })
                .collect();
            painter.add(Shape::line(pts, Stroke::new(2.0, color)));
        }
        IconKind::ExitFullscreen => {
            let d = s * 0.68;
            let m = s * 0.24;
            for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let ix = center.x + sx * m;
                let iy = center.y + sy * m;
                painter.add(Shape::line(
                    vec![
                        Pos2::new(center.x + sx * d, iy),
                        Pos2::new(ix, iy),
                        Pos2::new(ix, center.y + sy * d),
                    ],
                    stroke,
                ));
            }
        }
        IconKind::Pin => {
            // Crisp geometric pushpin (45° angled)
            let d = s * 0.62;
            // Pin head bar (top-right)
            painter.line_segment(
                [
                    Pos2::new(center.x + d * 0.05, center.y - d * 0.95),
                    Pos2::new(center.x + d * 0.95, center.y - d * 0.05),
                ],
                stroke,
            );
            // Pin collar (middle)
            painter.line_segment(
                [
                    Pos2::new(center.x - d * 0.42, center.y - d * 0.12),
                    Pos2::new(center.x + d * 0.12, center.y + d * 0.42),
                ],
                stroke,
            );
            // Body diagonals connecting head to collar
            painter.line_segment(
                [
                    Pos2::new(center.x + d * 0.22, center.y - d * 0.72),
                    Pos2::new(center.x - d * 0.22, center.y - d * 0.12),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x + d * 0.72, center.y - d * 0.22),
                    Pos2::new(center.x + d * 0.12, center.y + d * 0.22),
                ],
                stroke,
            );
            // Needle pointing bottom-left
            painter.line_segment(
                [
                    Pos2::new(center.x - d * 0.16, center.y + d * 0.16),
                    Pos2::new(center.x - d * 0.85, center.y + d * 0.85),
                ],
                stroke,
            );
        }
        _ => {}
    }
}

fn studio_slider(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    width: f32,
    accent: Color32,
) -> egui::Response {
    let height = 18.0;
    let (rect, mut response) =
        ui.allocate_exact_size(Vec2::new(width.max(40.0), height), Sense::click_and_drag());

    if response.hovered() || response.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let min_v = *range.start();
    let max_v = *range.end();
    let span = (max_v - min_v).max(1e-6);

    if response.dragged() || response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let t = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0) as f64;
            let new_val = min_v + t * span;
            if (new_val - *value).abs() > 1e-6 {
                *value = new_val;
                response.mark_changed();
            }
        }
    }

    let t = ((*value - min_v) / span).clamp(0.0, 1.0) as f32;
    let id = ui.make_persistent_id(id_salt);
    let active_t = ui.ctx().animate_bool_with_time(
        id.with("slider_act"),
        response.hovered() || response.dragged(),
        0.12,
    );

    let track_h = 3.0 + active_t * 1.5;
    let track_rect = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), track_h));
    let track_r = CornerRadius::same((track_h * 0.5).ceil() as u8);

    let painter = ui.painter();
    painter.rect_filled(
        track_rect,
        track_r,
        Color32::from_rgba_unmultiplied(255, 255, 255, 24),
    );

    let fill_w = (track_rect.width() * t).max(0.0);
    if fill_w > 0.5 {
        let fill_rect =
            Rect::from_min_size(track_rect.min, Vec2::new(fill_w, track_rect.height()));
        painter.rect_filled(fill_rect, track_r, accent);
    }

    let knob_x = track_rect.left() + fill_w;
    let knob_r = 3.6 + active_t * 2.0;
    let knob_c = Pos2::new(knob_x, track_rect.center().y);
    if active_t > 0.05 {
        painter.circle_filled(
            knob_c,
            knob_r + 3.0,
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), (48.0 * active_t) as u8),
        );
    }
    painter.circle_filled(knob_c, knob_r, TEXT_MAIN);
    painter.circle_stroke(knob_c, knob_r, Stroke::new(1.2, accent));

    response
}

/// Aesthetic 48x26 liquid-glass pill toggle switch (iLaras v2.0 / Stitch specimen).
fn glisse_toggle_switch(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    on: bool,
) -> egui::Response {
    let size = Vec2::new(48.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let id = ui.make_persistent_id(id_salt);
    let t = ui.ctx().animate_bool_with_time(id.with("tog_pos"), on, 0.16);
    let hov = ui
        .ctx()
        .animate_bool_with_time(id.with("tog_hov"), response.hovered(), 0.10);

    let lerp_u8 = |a: u8, b: u8, f: f32| -> u8 {
        (a as f32 + (b as f32 - a as f32) * f).round().clamp(0.0, 255.0) as u8
    };

    let p = ui.painter();
    let track_r = CornerRadius::same(13);

    // Subtle outer brass glow halo when ON
    if t > 0.02 {
        let glow_a = ((44.0 + hov * 20.0) * t).round() as u8;
        p.rect_filled(
            rect.expand(2.5),
            CornerRadius::same(15),
            Color32::from_rgba_unmultiplied(ACCENT_BRASS.r(), ACCENT_BRASS.g(), ACCENT_BRASS.b(), glow_a),
        );
    }

    // Recessed obsidian track (OFF) -> warm Accent Brass gradient (ON)
    let track_col = Color32::from_rgba_unmultiplied(
        lerp_u8(28, ACCENT_BRASS.r(), t),
        lerp_u8(29, ACCENT_BRASS.g(), t),
        lerp_u8(38, ACCENT_BRASS.b(), t),
        lerp_u8(220, 245, t),
    );
    p.rect_filled(rect, track_r, track_col);

    // Specular highlight shimmer on upper half when ON
    if t > 0.05 {
        let upper = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.center().y));
        p.rect_filled(
            upper.shrink2(Vec2::new(3.0, 1.5)),
            CornerRadius::same(10),
            Color32::from_rgba_unmultiplied(245, 198, 92, (46.0 * t).round() as u8),
        );
    }

    // Clean single inside rim
    let border_a = (36.0 + t * 24.0 + hov * 26.0).round() as u8;
    p.rect_stroke(
        rect,
        track_r,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, border_a)),
        StrokeKind::Inside,
    );

    // Sliding thumb (20x20 circle, scales slightly on hover)
    let thumb_x = rect.left() + 13.0 + (rect.width() - 26.0) * t;
    let thumb_c = Pos2::new(thumb_x, rect.center().y);
    let thumb_r = 9.8 + hov * 0.8;

    p.circle_filled(
        thumb_c + Vec2::new(0.0, 1.5),
        thumb_r,
        Color32::from_rgba_unmultiplied(0, 0, 0, 90),
    );
    let thumb_col = Color32::from_rgb(
        lerp_u8(168, 255, t),
        lerp_u8(170, 255, t),
        lerp_u8(180, 255, t),
    );
    p.circle_filled(thumb_c, thumb_r, thumb_col);

    response
}

fn paint_glisse_chrome(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    size: Vec2,
    variant: GlisseVariant,
) -> (Rect, Color32, egui::Response, f32, f32) {
    let id = ui.make_persistent_id(id_salt);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());

    if !ui.is_rect_visible(rect) {
        return (rect, TEXT_MAIN, response, 0.0, 0.0);
    }

    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let target_press = if response.is_pointer_button_down_on() {
        1.0f32
    } else {
        0.0f32
    };
    let press_t = ui
        .ctx()
        .animate_value_with_time(id.with("press"), target_press, 0.09);
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(id.with("hover"), response.hovered(), 0.13);

    // Subtle Apple-style tactile press-in shrink (~scale 0.96)
    let shrink_px = 1.4 * press_t;
    let draw_rect = rect.shrink(shrink_px);
    let radius = CornerRadius::same((draw_rect.height() * 0.5).round().min(255.0) as u8);

    let (fill, fg, edge_stroke, draw_shadow, draw_inner_rim) = match variant {
        GlisseVariant::Ghost => {
            let alpha = ((hover_t * 22.0) + (press_t * 14.0)).min(40.0) as u8;
            let bg = Color32::from_rgba_unmultiplied(255, 255, 255, alpha);
            let text_col = lerp_color(TEXT_MUTED, TEXT_MAIN, (hover_t + press_t).min(1.0));
            let edge_a = (hover_t * 26.0) as u8;
            (
                bg,
                text_col,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, edge_a)),
                false,
                false,
            )
        }
        GlisseVariant::Glass => {
            let bg = lerp_color(GLASS_BASE, GLASS_HOVER, (hover_t * 0.75 + press_t * 0.5).min(1.0));
            let text_col = lerp_color(TEXT_MUTED, TEXT_MAIN, hover_t);
            let edge = lerp_color(
                GLASS_EDGE,
                Color32::from_rgba_unmultiplied(255, 255, 255, 42),
                hover_t,
            );
            (bg, text_col, Stroke::new(1.0, edge), true, true)
        }
        GlisseVariant::Filled(tint) => {
            let [tr, tg, tb, _] = tint.to_srgba_unmultiplied();
            let bright = Color32::from_rgb(
                tr.saturating_add(18),
                tg.saturating_add(18),
                tb.saturating_add(12),
            );
            let dark = Color32::from_rgb(
                (tr as u16 * 88 / 100) as u8,
                (tg as u16 * 88 / 100) as u8,
                (tb as u16 * 88 / 100) as u8,
            );
            let bg = if press_t > 0.1 {
                lerp_color(tint, dark, press_t)
            } else {
                lerp_color(tint, bright, hover_t)
            };
            let fg_col = if tint == ACCENT_BRASS || tint == ACCENT_GOLD || tint == STATUS_JADE {
                BG_STUDIO
            } else {
                TEXT_MAIN
            };
            (
                bg,
                fg_col,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 38)),
                true,
                true,
            )
        }
        GlisseVariant::ActiveTint(tint) => {
            let [tr, tg, tb, _] = tint.to_srgba_unmultiplied();
            let base = Color32::from_rgba_unmultiplied(tr, tg, tb, 42);
            let hov = Color32::from_rgba_unmultiplied(tr, tg, tb, 72);
            let bg = lerp_color(base, hov, hover_t);
            let border = Color32::from_rgba_unmultiplied(tr, tg, tb, 110);
            (bg, tint, Stroke::new(1.0, border), false, false)
        }
    };

    let painter = ui.painter();
    if draw_shadow {
        let shadow_rect = draw_rect.translate(Vec2::new(0.0, 1.5));
        painter.rect_filled(
            shadow_rect,
            radius,
            Color32::from_rgba_unmultiplied(0, 0, 0, 56),
        );
    }
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(draw_rect, radius, fill);
    }
    if edge_stroke.color.a() > 0 {
        painter.rect_stroke(draw_rect, radius, edge_stroke, StrokeKind::Inside);
    }

    if draw_inner_rim {
        let inner_rim = draw_rect.shrink(1.0);
        if inner_rim.width() > 4.0 && inner_rim.height() > 4.0 {
            let rim_radius = CornerRadius::same((inner_rim.height() * 0.5).round().min(255.0) as u8);
            painter.rect_stroke(
                inner_rim,
                rim_radius,
                Stroke::new(0.6, GLASS_RIM_LIGHT),
                StrokeKind::Inside,
            );
        }
    }

    (draw_rect, fg, response, hover_t, press_t)
}

// ============================================================================
// Glisse Liquid Glass Button (Spring Physics + Bezel Rim Highlight)
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GlisseVariant {
    Ghost,
    Glass,
    Filled(Color32),
    ActiveTint(Color32),
}

pub fn glisse_button(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    label: &str,
    size: Vec2,
    variant: GlisseVariant,
) -> egui::Response {
    let (draw_rect, fg, response, _, _) = paint_glisse_chrome(ui, id_salt, size, variant);
    if ui.is_rect_visible(draw_rect) {
        ui.painter().text(
            draw_rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            FontId::proportional(12.0),
            fg,
        );
    }
    response
}

fn glisse_tab_button(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    label: &str,
    size: Vec2,
    active: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let fg = if active {
            BG_STUDIO
        } else if response.hovered() {
            TEXT_MAIN
        } else {
            TEXT_MUTED
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            FontId::proportional(12.0),
            fg,
        );
    }
    response
}

/// Applies Stitch floating obsidian glass styling to a right-click context menu.
fn style_glass_context_menu(ui: &mut Ui) {
    ui.ctx().data_mut(|d| {
        d.insert_temp(Id::unique("nada_ctx_open"), true);
    });
    ui.set_min_width(244.0);
    ui.set_max_width(276.0);
    ui.spacing_mut().item_spacing = Vec2::new(6.0, 2.0);
    let vis = ui.visuals_mut();
    vis.window_fill = Color32::from_rgba_unmultiplied(18, 18, 26, 244);
    vis.window_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 28));
    vis.window_corner_radius = CornerRadius::same(16);
}

fn context_menu_divider(ui: &mut Ui) {
    ui.add_space(3.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(
        r,
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(255, 255, 255, 18),
    );
    ui.add_space(3.0);
}

fn context_menu_header(
    ui: &mut Ui,
    title: &str,
    artist: &str,
    duration: Option<u32>,
    cover_tex: Option<egui::TextureId>,
) {
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (thumb_rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
        if let Some(tid) = cover_tex {
            paint_rounded_image_tinted_uv(
                ui.painter(),
                thumb_rect,
                tid,
                8,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            ui.painter().rect_filled(thumb_rect, CornerRadius::same(8), SURFACE_CARD);
            paint_icon(ui, ui.painter(), thumb_rect.center(), 13.0, IconKind::Play, TEXT_DIMMED);
        }
        ui.painter().rect_stroke(
            thumb_rect,
            CornerRadius::same(8),
            Stroke::new(0.75, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
            StrokeKind::Inside,
        );
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(
                egui::Label::new(RichText::new(title).strong().size(12.5).color(TEXT_MAIN))
                    .truncate(),
            );
            let mut sub = artist.to_string();
            if let Some(d) = duration.filter(|&v| v > 0) {
                if !sub.is_empty() {
                    sub.push_str(" · ");
                }
                sub.push_str(&format_time(d as f64));
            }
            if !sub.is_empty() {
                ui.add(
                    egui::Label::new(RichText::new(sub).size(10.5).color(TEXT_MUTED)).truncate(),
                );
            }
        });
    });
    context_menu_divider(ui);
}

fn context_menu_row(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    accent: Option<Color32>,
    show_chevron: bool,
) -> bool {
    let w = ui.available_width().max(180.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if show_chevron && accent.is_some() {
        let fill = if resp.hovered() {
            Color32::from_rgba_unmultiplied(217, 119, 6, 44)
        } else {
            Color32::from_rgba_unmultiplied(217, 119, 6, 22)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(9), fill);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(9),
            Stroke::new(
                1.0,
                Color32::from_rgba_unmultiplied(245, 158, 11, if resp.hovered() { 130 } else { 80 }),
            ),
            StrokeKind::Inside,
        );
    } else if resp.hovered() {
        let fill = if accent.is_some() {
            Color32::from_rgba_unmultiplied(217, 119, 6, 34)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 16)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(9), fill);
    }
    let fg = accent.unwrap_or(if resp.hovered() { Color32::WHITE } else { TEXT_MAIN });
    let icon_col = accent.unwrap_or(if resp.hovered() { ACCENT_GOLD } else { TEXT_MUTED });
    let icon_pos = Pos2::new(rect.left() + 14.0, rect.center().y);
    paint_icon(ui, ui.painter(), icon_pos, 13.5, icon, icon_col);
    ui.painter().text(
        Pos2::new(rect.left() + 30.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        fg,
    );
    if show_chevron {
        ui.painter().text(
            Pos2::new(rect.right() - 10.0, rect.center().y - 1.0),
            egui::Align2::RIGHT_CENTER,
            "›",
            FontId::proportional(15.0),
            accent.unwrap_or(TEXT_DIMMED),
        );
    }
    resp.clicked()
}

pub fn glisse_icon_text_button(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    icon: IconKind,
    label: &str,
    size: Vec2,
    variant: GlisseVariant,
) -> egui::Response {
    let (draw_rect, fg, response, _, _) = paint_glisse_chrome(ui, id_salt, size, variant);
    if ui.is_rect_visible(draw_rect) {
        let font = FontId::proportional(12.0);
        let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
        let icon_size = 11.0;
        let gap = 6.0;
        let total_w = icon_size + gap + galley.size().x;
        let start_x = draw_rect.center().x - total_w * 0.5;
        let cy = draw_rect.center().y;
        paint_icon(
            ui,
            ui.painter(),
            Pos2::new(start_x + icon_size * 0.5, cy),
            icon_size,
            icon,
            fg,
        );
        ui.painter().galley(
            Pos2::new(start_x + icon_size + gap, cy - galley.size().y * 0.5),
            galley,
            fg,
        );
    }
    response
}

pub fn glisse_icon_button(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    icon: IconKind,
    size: Vec2,
    variant: GlisseVariant,
) -> egui::Response {
    let (draw_rect, fg, response, hover_t, press_t) =
        paint_glisse_chrome(ui, id_salt, size, variant);
    if ui.is_rect_visible(draw_rect) {
        let base_sz = (size.x.min(size.y) * 0.44).clamp(11.0, 18.0);
        let center = draw_rect.center();
        match icon {
            IconKind::Refresh => {
                // Spin once on click (eased), tilt gently on hover, tuck in on press
                let now = ui.input(|i| i.time);
                let spin_id = response.id.with("refresh_spin");
                if response.clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(spin_id, now));
                }
                let mut spin = 0.0f32;
                if let Some(t0) = ui.ctx().data(|d| d.get_temp::<f64>(spin_id)) {
                    let p = ((now - t0) / 0.6).clamp(0.0, 1.0) as f32;
                    if p < 1.0 {
                        ui.ctx().request_repaint();
                    }
                    spin = (1.0 - (1.0 - p).powi(3)) * std::f32::consts::TAU;
                }
                let sz = base_sz * (1.0 + 0.10 * hover_t - 0.12 * press_t);
                paint_refresh_icon(
                    ui.painter(),
                    center,
                    sz,
                    fg,
                    spin + hover_t * 0.5 - press_t * 0.35,
                );
            }
            IconKind::Home => {
                // Lift + pop on hover, settle on press
                let sz = base_sz * (1.0 + 0.14 * hover_t - 0.14 * press_t);
                let lift = Vec2::new(0.0, -0.9 * hover_t + 0.6 * press_t);
                paint_icon(ui, ui.painter(), center + lift, sz, icon, fg);
            }
            _ => paint_icon(ui, ui.painter(), center, base_sz, icon, fg),
        }
    }
    response
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let [ar, ag, ab, aa] = a.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = b.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(
        (ar as f32 * inv + br as f32 * t).round() as u8,
        (ag as f32 * inv + bg as f32 * t).round() as u8,
        (ab as f32 * inv + bb as f32 * t).round() as u8,
        (aa as f32 * inv + ba as f32 * t).round() as u8,
    )
}

// ============================================================================
// Application View & Playback State
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum RepeatMode {
    Off,
    All,
    One,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum CloseAction {
    MinimizeToTray,
    Quit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum VideoQualityPref {
    #[default]
    Auto,
    P1080,
    P720,
    P480,
    P360,
}

impl VideoQualityPref {
    const ALL: [Self; 5] = [Self::Auto, Self::P1080, Self::P720, Self::P480, Self::P360];

    fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::P1080 => "1080p",
            Self::P720 => "720p",
            Self::P480 => "480p",
            Self::P360 => "360p",
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_profile_name() -> String {
    "Pendengar".to_string()
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct UserPrefs {
    volume: f32,
    repeat: RepeatMode,
    shuffle: bool,
    queue: Vec<Track>,
    original_queue: Vec<Track>,
    queue_index: Option<usize>,
    close_action: Option<CloseAction>,
    autoplay: bool,
    video_quality: VideoQualityPref,
    recent_searches: Vec<String>,
    #[serde(default = "default_true")]
    onboarded: bool,
    #[serde(default = "default_profile_name")]
    profile_name: String,
    taste_genres: Vec<String>,
    audio_quality: AudioQualityPref,
    total_listen_secs: u64,
    total_plays: u64,
    artist_plays: HashMap<String, u32>,
    eq: EqSettings,
    language: Language,
}

impl Default for UserPrefs {
    fn default() -> Self {
        Self {
            volume: 0.8,
            repeat: RepeatMode::Off,
            shuffle: false,
            queue: Vec::new(),
            original_queue: Vec::new(),
            queue_index: None,
            close_action: None,
            autoplay: true,
            video_quality: VideoQualityPref::Auto,
            recent_searches: Vec::new(),
            onboarded: true,
            profile_name: default_profile_name(),
            taste_genres: Vec::new(),
            audio_quality: AudioQualityPref::High,
            total_listen_secs: 0,
            total_plays: 0,
            artist_plays: HashMap::new(),
            eq: EqSettings::default(),
            language: Language::default(),
        }
    }
}

fn load_prefs(path: &Path) -> UserPrefs {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return UserPrefs {
            onboarded: false,
            ..UserPrefs::default()
        };
    };
    let mut prefs: UserPrefs = serde_json::from_str(&raw).unwrap_or_default();
    if !prefs.volume.is_finite() {
        prefs.volume = 0.8;
    } else {
        prefs.volume = prefs.volume.clamp(0.0, 1.0);
    }
    prefs.queue_index = prefs
        .queue_index
        .filter(|&i| i < prefs.queue.len())
        .or_else(|| (!prefs.queue.is_empty()).then_some(0));
    let mut seen_q: HashSet<String> = HashSet::new();
    prefs.recent_searches = prefs
        .recent_searches
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && seen_q.insert(s.to_lowercase()))
        .take(8)
        .collect();
    if prefs.profile_name.trim().is_empty() {
        prefs.profile_name = default_profile_name();
    } else {
        prefs.profile_name = prefs.profile_name.trim().chars().take(48).collect();
    }
    prefs.eq.sanitize();
    prefs
}

fn record_recent_search(list: &mut Vec<String>, query: &str) {
    let q = query.trim();
    if q.is_empty() {
        return;
    }
    list.retain(|item| !item.eq_ignore_ascii_case(q));
    list.insert(0, q.to_string());
    list.truncate(8);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchTab {
    Tracks,
    Videos,
    Albums,
    Artists,
}

#[derive(Clone, PartialEq, Eq)]
enum ActiveView {
    Onboarding,
    Home,
    Search,
    Library,
    LikedTracks,
    LocalPlaylist { id: String },
    Lyrics,
    Profile,
    Queue,
    Settings,
    Offline,
    Collection { title: String },
    Album { title: String },
    Artist { title: String },
}

#[derive(Clone, PartialEq, Eq)]
enum ProfileModal {
    None,
    EditName,
    Export,
    Import,
    StatusSuccess {
        eyebrow: String,
        title: String,
        body: String,
        path: PathBuf,
        bytes: u64,
    },
    StatusError {
        title: String,
        body: String,
        detail: String,
    },
}

#[derive(Clone)]
enum PlaylistModal {
    None,
    Create,
    Edit { playlist_id: String },
    AddTrack { track: Track },
    Status {
        ok: bool,
        title: String,
        body: String,
        playlist_id: Option<String>,
        playlist_name: Option<String>,
        track_count: usize,
        cover_url: Option<String>,
    },
}

#[derive(Clone, PartialEq, Eq)]
enum OfflineModal {
    None,
    ConfirmDelete { id: String, title: String },
    SyncStatus { ok_count: usize, removed_count: usize },
}

#[derive(Clone)]
enum DetailReload {
    Collection { id: String, kind: String },
    Album { id: String },
    Artist { id: String },
}

#[derive(Clone)]
struct NavEntry {
    view: ActiveView,
    results: Vec<Track>,
    hero: Option<SharedHero>,
    album_detail: Option<AlbumDetail>,
    artist_detail: Option<ArtistDetail>,
    reload: Option<DetailReload>,
}

/// Shared-element transition source (artist avatar / album cover) captured on click.
#[derive(Clone)]
struct SharedHero {
    source_rect: Rect,
    source_radius: f32,
    avatar_url: Option<String>,
    name: String,
    started_at: Instant,
}

impl SharedHero {
    fn new(source_rect: Rect, source_radius: f32, url: Option<String>, name: &str) -> Self {
        Self {
            source_rect,
            source_radius,
            avatar_url: url,
            name: name.to_string(),
            started_at: Instant::now(),
        }
    }
}

/// Where the hero image landed on the detail screen (used to fly back on "Kembali").
#[derive(Clone)]
struct HeroTarget {
    rect: Rect,
    radius: f32,
    url: Option<String>,
}

#[derive(Clone)]
struct BackHero {
    from: Rect,
    to: Rect,
    from_radius: f32,
    to_radius: f32,
    url: Option<String>,
    started_at: Instant,
}

#[derive(Clone)]
struct HomeShelf {
    key: &'static str,
    title: &'static str,
    subtitle: &'static str,
    loading: bool,
    error: Option<String>,
    items: Vec<HomeItem>,
}

enum AsyncEvent {
    HomeLoaded {
        view_id: u64,
        key: &'static str,
        res: Result<Vec<HomeItem>, String>,
    },
    SearchLoaded {
        view_id: u64,
        res: Result<Vec<Track>, String>,
    },
    AlbumSearchLoaded {
        view_id: u64,
        res: Result<Vec<AlbumSummary>, String>,
    },
    ArtistSearchLoaded {
        view_id: u64,
        res: Result<Vec<ArtistSummary>, String>,
    },
    CollectionLoaded {
        view_id: u64,
        res: Result<Vec<Track>, String>,
    },
    AlbumLoaded {
        view_id: u64,
        res: Result<AlbumDetail, String>,
    },
    ArtistLoaded {
        view_id: u64,
        res: Result<ArtistDetail, String>,
    },
    StreamsResolved {
        playback_id: u64,
        start_pos: f64,
        autoplay: bool,
        res: Result<StreamsResponse, String>,
    },
    RadioLoaded {
        seed_id: String,
        res: Result<Vec<Track>, String>,
    },
    CoverLoaded {
        url: String,
        image: Option<ColorImage>,
    },
    AutoAdvanceStarted {
        playback_id: u64,
        queue: Vec<Track>,
        autoplay_queue: Vec<Track>,
        queue_index: Option<usize>,
        track: Track,
    },
    AutoAdvanceError(String),
    AutoplayFetched {
        res: Result<Vec<Track>, String>,
    },
    LyricsLoaded {
        track_id: String,
        res: Result<LyricsData, String>,
    },
    UpdateChecked(Result<UpdateCheckResult, String>),
    OfflineDownloadFinished {
        track_id: String,
        res: Result<OfflineEntry, String>,
    },
}

#[derive(Clone, Copy)]
struct QueueDragState {
    surface: &'static str,
    from_idx: usize,
    to_idx: usize,
    grab_offset_y: f32,
}

fn reorder_queue_vec(
    queue: &mut Vec<Track>,
    queue_index: &mut Option<usize>,
    from: usize,
    to: usize,
) -> bool {
    let len = queue.len();
    if from >= len || to >= len || from == to {
        return false;
    }
    let item = queue.remove(from);
    queue.insert(to, item);
    if let Some(cur) = *queue_index {
        *queue_index = Some(if cur == from {
            to
        } else if from < cur && to >= cur {
            cur - 1
        } else if from > cur && to <= cur {
            cur + 1
        } else {
            cur
        });
    }
    true
}

fn paint_drag_grip(painter: &egui::Painter, center: Pos2, color: Color32) {
    for row in -1..=1 {
        for col in [-1.0_f32, 1.0_f32] {
            let p = Pos2::new(center.x + col * 2.2, center.y + row as f32 * 3.6);
            painter.circle_filled(p, 1.15, color);
        }
    }
}

/// Renders the lifted drag-and-drop ghost card on `Order::Tooltip` so it stays
/// unclipped above ScrollAreas, floating chrome, and the queue drawer with an opaque fill.
fn paint_queue_drag_ghost(
    ctx: &egui::Context,
    surface: &'static str,
    rect: Rect,
    radius: u8,
    track: &Track,
    cover_tex: Option<egui::TextureId>,
    row_num: Option<usize>,
) {
    ctx.set_cursor_icon(CursorIcon::Grabbing);
    let lifted = rect.expand(2.0);
    egui::Area::new(Id::unique(("queue_drag_ghost", surface)))
        .order(Order::Tooltip)
        .constrain(false)
        .interactable(false)
        .fixed_pos(lifted.min)
        .show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(lifted.size(), Sense::hover());
            let p = ui.painter();
            let cr = CornerRadius::same(radius);
            p.rect_filled(
                r.translate(Vec2::new(0.0, 8.0)).expand(1.0),
                CornerRadius::same(radius.saturating_add(1)),
                Color32::from_rgba_unmultiplied(0, 0, 0, 128),
            );
            p.rect_filled(r, cr, Color32::from_rgb(28, 29, 39));
            p.rect_stroke(r, cr, Stroke::new(1.2, ACCENT_GOLD), StrokeKind::Inside);

            let pad_x = 10.0;
            let cov_sz = (r.height() - 14.0).clamp(28.0, 38.0);
            let mut g_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(r.shrink2(Vec2::new(pad_x, 5.0)))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            g_ui.spacing_mut().item_spacing.x = 8.0;
            let (gr, _) = g_ui.allocate_exact_size(Vec2::new(14.0, 20.0), Sense::hover());
            paint_drag_grip(g_ui.painter(), gr.center(), ACCENT_GOLD);
            if let Some(num) = row_num {
                g_ui.add_sized(
                    Vec2::new(22.0, 16.0),
                    egui::Label::new(
                        RichText::new(format!("{:02}", num))
                            .monospace()
                            .size(11.0)
                            .color(ACCENT_GOLD),
                    ),
                );
            }
            let (cov_r, _) = g_ui.allocate_exact_size(Vec2::splat(cov_sz), Sense::hover());
            if let Some(tex_id) = cover_tex {
                paint_rounded_image(g_ui.painter(), cov_r, tex_id, 6);
            } else {
                g_ui.painter()
                    .rect_filled(cov_r, CornerRadius::same(6), SURFACE_CARD);
            }
            let text_max_w = (g_ui.available_width() - 8.0).max(40.0);
            g_ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.set_max_width(text_max_w);
                ui.add(
                    egui::Label::new(
                        RichText::new(&track.name)
                            .strong()
                            .size(12.5)
                            .color(TEXT_MAIN),
                    )
                    .truncate(),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(&track.artist).size(11.0).color(TEXT_MUTED),
                    )
                    .truncate(),
                );
            });
        });
}

/// Immediately resets stored shift animations for `0..count` so post-drop rows never jump.
fn reset_drag_shifts(ctx: &egui::Context, ui: &Ui, tag: &'static str, count: usize) {
    for idx in 0..count {
        let _ = ctx.animate_value_with_time(ui.make_persistent_id((tag, idx)), 0.0, 0.0);
    }
}

/// Draws a single clean amber drop-slot outline at the live landing position.
fn paint_drop_slot(painter: &egui::Painter, rect: Rect, radius: u8) {
    let slot = rect.shrink2(Vec2::new(2.0, 2.0));
    let cr = CornerRadius::same(radius);
    painter.rect_filled(slot, cr, Color32::from_rgba_unmultiplied(217, 119, 6, 22));
    painter.rect_stroke(
        slot,
        cr,
        Stroke::new(1.2, Color32::from_rgba_unmultiplied(245, 158, 11, 130)),
        StrokeKind::Inside,
    );
}

struct AutoAdvanceState {
    queue: Vec<Track>,
    autoplay_queue: Vec<Track>,
    queue_index: Option<usize>,
    repeat: RepeatMode,
    autoplay: bool,
    want_video: bool,
    video_quality: VideoQualityPref,
    playback_id: u64,
    last_ended_session: u64,
}

fn target_video_height(pref: VideoQualityPref, bandwidth_bps: u64) -> u32 {
    match pref {
        VideoQualityPref::P1080 => 1080,
        VideoQualityPref::P720 => 720,
        VideoQualityPref::P480 => 480,
        VideoQualityPref::P360 => 360,
        VideoQualityPref::Auto => {
            if bandwidth_bps == 0 || bandwidth_bps >= 5_000_000 {
                1080
            } else if bandwidth_bps >= 2_000_000 {
                720
            } else if bandwidth_bps >= 800_000 {
                480
            } else {
                360
            }
        }
    }
}

fn build_play_request(
    playback_id: u64,
    streams: StreamsResponse,
    want_video: bool,
    start_pos: f64,
    autoplay: bool,
    target_height: u32,
) -> PlayRequest {
    let audio_candidates = streams
        .audio
        .into_iter()
        .map(|a| StreamInput {
            url: a.url,
            mime: a.mime,
        })
        .collect();
    let muxed_candidates = streams
        .muxed
        .into_iter()
        .filter(|v| v.height <= 1080)
        .map(|v| StreamInput {
            url: v.url,
            mime: v.mime,
        })
        .collect();
    let mut video_only_sorted: Vec<_> = streams
        .video_only
        .into_iter()
        .filter(|v| v.height <= 1080)
        .collect();
    video_only_sorted.sort_by_key(|v| {
        let penalty = if v.height <= target_height { 0u32 } else { 1000u32 };
        let pref_dist = (v.height as i32 - target_height as i32).unsigned_abs();
        (penalty, pref_dist)
    });
    let video_candidates = video_only_sorted
        .into_iter()
        .map(|v| StreamInput {
            url: v.url,
            mime: v.mime,
        })
        .collect();

    PlayRequest {
        session_id: playback_id,
        audio_candidates,
        muxed_candidates,
        video_candidates,
        want_video,
        start_pos_secs: start_pos,
        autoplay,
    }
}

pub enum TrayCmd {
    ShowWindow,
    TogglePlay,
    ToggleStartup,
    ToggleCloseToTray,
    CheckUpdates,
    Quit,
}

pub struct NadaApp {
    backend: Arc<DesktopBackend>,
    rt: tokio::runtime::Handle,
    media: Arc<MediaEngine>,
    shared_pb: Arc<Mutex<AutoAdvanceState>>,
    ev_tx: mpsc::Sender<AsyncEvent>,
    ev_rx: mpsc::Receiver<AsyncEvent>,
    tray_rx: mpsc::Receiver<TrayCmd>,
    tray_tooltip_cb: Option<Box<dyn Fn(&str) + Send>>,
    startup_item: CheckMenuItem,
    tray_close_item: CheckMenuItem,
    allow_quit: Arc<AtomicBool>,
    has_tray: bool,

    // Navigation & data state
    view: ActiveView,
    nav_history: Vec<NavEntry>,
    shared_hero: Option<SharedHero>,
    hero_target: Option<HeroTarget>,
    back_hero: Option<BackHero>,
    detail_reload: Option<DetailReload>,
    view_id: u64,
    search_query: String,
    search_tab: SearchTab,
    recent_searches: Vec<String>,
    status_text: Option<String>,
    results: Vec<Track>,
    album_results: Vec<AlbumSummary>,
    artist_results: Vec<ArtistSummary>,
    album_detail: Option<AlbumDetail>,
    artist_detail: Option<ArtistDetail>,
    shelves: Vec<HomeShelf>,

    // Playback queue & modes
    queue: Vec<Track>,
    original_queue: Vec<Track>,
    autoplay_queue: Vec<Track>,
    queue_index: Option<usize>,
    repeat: RepeatMode,
    shuffle: bool,
    autoplay: bool,
    want_video: bool,
    video_quality: VideoQualityPref,
    pip_open: bool,
    fullscreen_open: bool,
    queue_open: bool,
    queue_drag: Option<QueueDragState>,
    volume: f32,
    seeking_val: Option<f64>,
    playback_id: u64,
    radio_fetching: bool,
    autoplay_fetching: bool,
    autoplay_seed: Option<String>,
    autoplay_error: Option<String>,
    last_ended_session: u64,

    // Cached GPU textures
    covers: HashMap<String, TextureHandle>,
    cover_lru: VecDeque<String>,
    pending_covers: HashSet<String>,
    cover_http: reqwest::Client,
    cover_sem: Arc<tokio::sync::Semaphore>,
    video_tex: Option<TextureHandle>,
    video_blur_tex: Option<TextureHandle>,
    app_icon_tex: Option<TextureHandle>,
    last_video_pts: f64,
    toast: Option<(String, Instant)>,
    last_toast_msg: String,
    view_anim_at: Instant,
    view_anim_dir: f32,
    view_fade_out_at: Option<Instant>,
    pending_view: Option<ActiveView>,
    pending_back: bool,
    prefs_path: PathBuf,
    prefs_dirty_at: Option<Instant>,
    header_height: f32,
    last_scroll_y: f32,
    header_collapsed: bool,
    window_hidden: bool,
    close_action: Option<CloseAction>,
    close_dialog_open: bool,
    close_dont_ask: bool,
    // Local profile, onboarding & backup modals (Batch 2)
    onboarded: bool,
    profile_name: String,
    taste_genres: Vec<String>,
    audio_quality: AudioQualityPref,
    total_listen_secs: u64,
    total_plays: u64,
    artist_plays: HashMap<String, u32>,
    last_listen_tick: Option<Instant>,
    profile_modal: ProfileModal,
    edit_name_buf: String,
    export_inc_playlists: bool,
    export_inc_history: bool,
    export_inc_settings: bool,
    import_path_buf: String,
    import_merge: bool,
    // Synced lyrics state (Batch 3, LRCLIB)
    lyrics_track_id: Option<String>,
    lyrics_loading: bool,
    lyrics_data: Option<LyricsData>,
    lyrics_error: Option<String>,
    lyrics_auto_scroll: bool,
    lyrics_font_step: u8,
    // Local library & playlists (Batch 4)
    library: LocalLibrary,
    library_path: PathBuf,
    playlist_modal: PlaylistModal,
    pl_modal_open_at: Option<Instant>,
    pl_modal_swap_at: Instant,
    pl_modal_closing_at: Option<Instant>,
    pl_modal_last_key: u8,
    pl_modal_anim_w: f32,
    pl_form_col_h: f32,
    new_pl_name: String,
    new_pl_desc: String,
    new_pl_cover_path: Option<String>,
    new_pl_seed_tracks: Vec<Track>,
    swipe_open_key: Option<String>,
    swipe_drag_key: Option<String>,
    swipe_drag_dx: f32,
    swipe_menu_key: Option<String>,
    swipe_offsets: HashMap<String, f32>,
    pinned_queue_ids: Vec<String>,
    add_pl_query: String,
    // Equalizer 5-band & Offline manager (Batch 5)
    eq: EqSettings,
    language: Language,
    offline_dir: PathBuf,
    offline_index: OfflineIndex,
    offline_modal: OfflineModal,
    offline_filter: u8,
    offline_downloading: HashSet<String>,
    // Update checker (GitHub Releases)
    update_checking: bool,
    update_status: Option<Result<UpdateCheckResult, String>>,
    fs_last_pointer_move: Instant,
    fs_last_pointer_pos: Option<Pos2>,
    fs_quality_menu_open: bool,
    fs_pre_mute_volume: f32,
}

impl NadaApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        backend: Arc<DesktopBackend>,
        rt: tokio::runtime::Handle,
        tray_rx: mpsc::Receiver<TrayCmd>,
        tray_tooltip_cb: Option<Box<dyn Fn(&str) + Send>>,
        startup_item: CheckMenuItem,
        tray_close_item: CheckMenuItem,
        allow_quit: Arc<AtomicBool>,
        has_tray: bool,
    ) -> Self {
        configure_visuals(&cc.egui_ctx);

        let ctx_repaint = cc.egui_ctx.clone();
        let repaint_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            ctx_repaint.request_repaint();
        });
        let prefs_path = crate::resolve_storage_dir().join("prefs.json");
        let prefs = load_prefs(&prefs_path);
        let library_path = crate::resolve_storage_dir().join("library.json");
        let library = load_library(&library_path);
        let offline_path = offline_dir();
        let offline_index = load_offline_index(&offline_path);
        tray_close_item.set_checked(prefs.close_action == Some(CloseAction::MinimizeToTray));
        let (ev_tx, ev_rx) = mpsc::channel();
        let shared_pb = Arc::new(Mutex::new(AutoAdvanceState {
            queue: prefs.queue.clone(),
            autoplay_queue: Vec::new(),
            queue_index: prefs.queue_index,
            repeat: prefs.repeat,
            autoplay: prefs.autoplay,
            want_video: false,
            video_quality: prefs.video_quality,
            playback_id: 0,
            last_ended_session: 0,
        }));
        let media_slot: Arc<OnceLock<Arc<MediaEngine>>> = Arc::new(OnceLock::new());
        let on_ended_cb: Arc<dyn Fn(u64) + Send + Sync> = {
            let rt_bg = rt.clone();
            let backend_bg = backend.clone();
            let shared_bg = shared_pb.clone();
            let media_bg = media_slot.clone();
            let ev_tx_bg = ev_tx.clone();
            let ctx_bg = cc.egui_ctx.clone();
            Arc::new(move |ended_session_id| {
                let backend = backend_bg.clone();
                let shared_pb = shared_bg.clone();
                let media_slot = media_bg.clone();
                let ev_tx = ev_tx_bg.clone();
                let ctx = ctx_bg.clone();
                rt_bg.spawn(async move {
                    let (target_idx, need_radio_seed) = {
                        let mut pb = shared_pb.lock().unwrap();
                        if pb.playback_id != ended_session_id
                            || pb.last_ended_session == ended_session_id
                            || pb.queue.is_empty()
                        {
                            return;
                        }
                        pb.last_ended_session = ended_session_id;
                        let Some(idx) = pb.queue_index else {
                            return;
                        };
                        if pb.repeat == RepeatMode::One {
                            (Some(idx), None)
                        } else if idx + 1 < pb.queue.len() {
                            (Some(idx + 1), None)
                        } else if pb.repeat == RepeatMode::All {
                            (Some(0), None)
                        } else if !pb.autoplay {
                            (None, None)
                        } else if !pb.autoplay_queue.is_empty() {
                            let next_track = pb.autoplay_queue.remove(0);
                            pb.queue.push(next_track);
                            (Some(pb.queue.len() - 1), None)
                        } else {
                            (None, pb.queue.get(idx).map(|t| (idx, t.id.clone())))
                        }
                    };

                    let resolved_idx = match (target_idx, need_radio_seed) {
                        (Some(i), _) => Some(i),
                        (None, Some((idx, seed))) => {
                            let Ok(new_tracks) = backend.radio(&seed).await else {
                                return;
                            };
                            let mut pb = shared_pb.lock().unwrap();
                            if pb.playback_id != ended_session_id {
                                return;
                            }
                            let existing: HashSet<String> =
                                pb.queue.iter().map(|t| t.id.clone()).collect();
                            for t in new_tracks {
                                if !existing.contains(&t.id) {
                                    pb.queue.push(t);
                                }
                            }
                            let next_idx = idx + 1;
                            (next_idx < pb.queue.len()).then_some(next_idx)
                        }
                        (None, None) => None,
                    };

                    let Some(next_idx) = resolved_idx else {
                        return;
                    };

                    let (pid, track, want_video, video_quality, queue_snapshot, autoplay_snapshot) = {
                        let mut pb = shared_pb.lock().unwrap();
                        if pb.playback_id != ended_session_id {
                            return;
                        }
                        pb.queue_index = Some(next_idx);
                        pb.playback_id = pb.playback_id.wrapping_add(1);
                        let Some(track) = pb.queue.get(next_idx).cloned() else {
                            return;
                        };
                        (
                            pb.playback_id,
                            track,
                            pb.want_video,
                            pb.video_quality,
                            pb.queue.clone(),
                            pb.autoplay_queue.clone(),
                        )
                    };

                    let Some(media) = media_slot.get() else {
                        return;
                    };
                    media.stop();
                    let _ = ev_tx.send(AsyncEvent::AutoAdvanceStarted {
                        playback_id: pid,
                        queue: queue_snapshot,
                        autoplay_queue: autoplay_snapshot,
                        queue_index: Some(next_idx),
                        track: track.clone(),
                    });
                    ctx.request_repaint();

                    match backend.streams(&track.id).await {
                        Ok(streams) => {
                            if shared_pb.lock().unwrap().playback_id != pid {
                                return;
                            }
                            let target_h = target_video_height(
                                video_quality,
                                backend.estimated_bandwidth_bps(),
                            );
                            media.play(build_play_request(
                                pid,
                                streams,
                                want_video,
                                0.0,
                                true,
                                target_h,
                            ));
                        }
                        Err(e) => {
                            let _ = ev_tx.send(AsyncEvent::AutoAdvanceError(format!(
                                "Stream gagal dimuat: {e}"
                            )));
                        }
                    }
                    ctx.request_repaint();
                });
            })
        };
        let media = Arc::new(MediaEngine::start(
            Some(repaint_cb),
            Some(on_ended_cb),
            backend.proxy_auth_token(),
        ));
        let _ = media_slot.set(media.clone());
        media.set_volume(prefs.volume);
        media.set_eq(prefs.eq.clone());
        let app_icon_tex = image::load_from_memory(include_bytes!("../icons/32x32.png"))
            .ok()
            .map(|img| {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let color_img =
                    ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
                cc.egui_ctx
                    .load_texture("nada_title_icon", color_img, TextureOptions::LINEAR)
            });

        let shelves = vec![
            HomeShelf {
                key: "indonesia",
                title: "Lagi Hits di Indonesia",
                subtitle: "Chart musik harian terpopuler",
                loading: true,
                error: None,
                items: Vec::new(),
            },
            HomeShelf {
                key: "international",
                title: "Top Global",
                subtitle: "Lagu populer mancanegara",
                loading: true,
                error: None,
                items: Vec::new(),
            },
            HomeShelf {
                key: "releases",
                title: "Rilisan Baru",
                subtitle: "Album terbaru pilihan",
                loading: true,
                error: None,
                items: Vec::new(),
            },
            HomeShelf {
                key: "community",
                title: "Playlist Komunitas",
                subtitle: "Kurasi populer pendengar",
                loading: true,
                error: None,
                items: Vec::new(),
            },
        ];

        let mut app = Self {
            backend,
            rt,
            media,
            shared_pb,
            ev_tx,
            ev_rx,
            tray_rx,
            tray_tooltip_cb,
            startup_item,
            tray_close_item,
            allow_quit,
            has_tray,
            view: if prefs.onboarded {
                ActiveView::Home
            } else {
                ActiveView::Onboarding
            },
            nav_history: Vec::new(),
            shared_hero: None,
            hero_target: None,
            back_hero: None,
            detail_reload: None,
            view_id: 1,
            search_query: String::new(),
            search_tab: SearchTab::Tracks,
            recent_searches: prefs.recent_searches,
            status_text: None,
            results: Vec::new(),
            album_results: Vec::new(),
            artist_results: Vec::new(),
            album_detail: None,
            artist_detail: None,
            shelves,
            queue: prefs.queue,
            original_queue: prefs.original_queue,
            autoplay_queue: Vec::new(),
            queue_index: prefs.queue_index,
            repeat: prefs.repeat,
            shuffle: prefs.shuffle,
            autoplay: prefs.autoplay,
            want_video: false,
            video_quality: prefs.video_quality,
            pip_open: false,
            fullscreen_open: false,
            queue_open: false,
            queue_drag: None,
            volume: prefs.volume,
            seeking_val: None,
            playback_id: 0,
            radio_fetching: false,
            autoplay_fetching: false,
            autoplay_seed: None,
            autoplay_error: None,
            last_ended_session: 0,
            covers: HashMap::new(),
            cover_lru: VecDeque::new(),
            pending_covers: HashSet::new(),
            cover_http: build_cover_http_client(),
            cover_sem: Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_COVER_FETCHES)),
            video_tex: None,
            video_blur_tex: None,
            app_icon_tex,
            last_video_pts: -1.0,
            toast: None,
            last_toast_msg: String::new(),
            view_anim_at: Instant::now(),
            view_anim_dir: 1.0,
            view_fade_out_at: None,
            pending_view: None,
            pending_back: false,
            prefs_path,
            prefs_dirty_at: None,
            header_height: 140.0,
            last_scroll_y: 0.0,
            header_collapsed: false,
            window_hidden: false,
            close_action: prefs.close_action,
            close_dialog_open: false,
            close_dont_ask: false,
            onboarded: prefs.onboarded,
            profile_name: prefs.profile_name.clone(),
            taste_genres: prefs.taste_genres,
            audio_quality: prefs.audio_quality,
            total_listen_secs: prefs.total_listen_secs,
            total_plays: prefs.total_plays,
            artist_plays: prefs.artist_plays,
            last_listen_tick: None,
            profile_modal: ProfileModal::None,
            edit_name_buf: prefs.profile_name,
            export_inc_playlists: true,
            export_inc_history: true,
            export_inc_settings: true,
            import_path_buf: default_backup_path().to_string_lossy().to_string(),
            import_merge: true,
            lyrics_track_id: None,
            lyrics_loading: false,
            lyrics_data: None,
            lyrics_error: None,
            lyrics_auto_scroll: true,
            lyrics_font_step: 1,
            library,
            library_path,
            playlist_modal: PlaylistModal::None,
            pl_modal_open_at: None,
            pl_modal_swap_at: Instant::now(),
            pl_modal_closing_at: None,
            pl_modal_last_key: 0,
            pl_modal_anim_w: 0.0,
            pl_form_col_h: 116.0,
            new_pl_name: String::new(),
            new_pl_desc: String::new(),
            new_pl_cover_path: None,
            new_pl_seed_tracks: Vec::new(),
            swipe_open_key: None,
            swipe_drag_key: None,
            swipe_drag_dx: 0.0,
            swipe_menu_key: None,
            swipe_offsets: HashMap::new(),
            pinned_queue_ids: Vec::new(),
            add_pl_query: String::new(),
            eq: prefs.eq,
            language: prefs.language,
            offline_dir: offline_path,
            offline_index,
            offline_modal: OfflineModal::None,
            offline_filter: 0,
            offline_downloading: HashSet::new(),
            update_checking: false,
            update_status: None,
            fs_last_pointer_move: Instant::now(),
            fs_last_pointer_pos: None,
            fs_quality_menu_open: false,
            fs_pre_mute_volume: if prefs.volume > 0.01 { prefs.volume } else { 0.8 },
        };

        if let Some(cover) = app.current_track().and_then(|t| t.cover.clone()) {
            app.request_cover(&Some(cover), &cc.egui_ctx);
        }
        app.maybe_fetch_autoplay(&cc.egui_ctx);
        if app.onboarded {
            app.load_home(cc.egui_ctx.clone());
        }
        app
    }

    fn save_prefs(&mut self) {
        self.prefs_dirty_at = None;
        let (queue, queue_index) = if self.queue.len() > 50 {
            let cur = self.queue_index.unwrap_or(0);
            let start = cur.saturating_sub(10).min(self.queue.len() - 50);
            (
                self.queue[start..start + 50].to_vec(),
                self.queue_index.map(|i| i.saturating_sub(start).min(49)),
            )
        } else {
            (self.queue.clone(), self.queue_index)
        };
        let original_queue = if self.original_queue.len() > 50 {
            self.original_queue[..50].to_vec()
        } else {
            self.original_queue.clone()
        };
        let prefs = UserPrefs {
            volume: self.volume.clamp(0.0, 1.0),
            repeat: self.repeat,
            shuffle: self.shuffle,
            queue,
            original_queue,
            queue_index,
            close_action: self.close_action,
            autoplay: self.autoplay,
            video_quality: self.video_quality,
            recent_searches: self.recent_searches.clone(),
            onboarded: self.onboarded,
            profile_name: self.profile_name.clone(),
            taste_genres: self.taste_genres.clone(),
            audio_quality: self.audio_quality,
            total_listen_secs: self.total_listen_secs,
            total_plays: self.total_plays,
            artist_plays: self.artist_plays.clone(),
            eq: self.eq.clone(),
            language: self.language,
        };
        if let Some(parent) = self.prefs_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&prefs) {
            let _ = write_prefs_atomic(&self.prefs_path, json.as_bytes());
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
        let m = msg.into();
        self.last_toast_msg = m.clone();
        self.toast = Some((m, Instant::now() + Duration::from_secs(3)));
    }

    fn enqueue_track(&mut self, track: Track, play_next: bool, ctx: &egui::Context) {
        if self.queue.is_empty() {
            self.queue.push(track.clone());
            self.original_queue.push(track.clone());
            self.queue_index = Some(0);
            self.request_cover(&track.cover, ctx);
        } else if play_next {
            let insert_at = self
                .queue_index
                .map(|i| (i + 1).min(self.queue.len()))
                .unwrap_or(self.queue.len());
            self.queue.insert(insert_at, track.clone());
            self.original_queue.push(track);
        } else {
            self.queue.push(track.clone());
            self.original_queue.push(track);
        }
        self.save_prefs();
        self.sync_auto_advance();
        self.show_toast(if play_next {
            "Diputar selanjutnya"
        } else {
            "Ditambahkan ke antrean"
        });
    }

    fn move_queue_item_next(&mut self, idx: usize) {
        let Some(cur) = self.queue_index else {
            return;
        };
        if idx >= self.queue.len() || idx == cur {
            return;
        }
        let item = self.queue.remove(idx);
        let new_cur = if idx < cur { cur - 1 } else { cur };
        let insert_at = (new_cur + 1).min(self.queue.len());
        self.queue.insert(insert_at, item);
        self.queue_index = Some(new_cur);
        self.save_prefs();
        self.sync_auto_advance();
        self.show_toast("Diputar selanjutnya");
    }

    fn remove_queue_item(&mut self, idx: usize, ctx: &egui::Context) {
        if idx >= self.queue.len() {
            return;
        }
        let removed = self.queue.remove(idx);
        if let Some(pos) = self.original_queue.iter().position(|t| t.id == removed.id) {
            self.original_queue.remove(pos);
        }
        if self.queue.is_empty() {
            self.queue_index = None;
            self.media.stop();
            self.save_prefs();
            self.sync_auto_advance();
        } else if self.queue_index == Some(idx) {
            let next_idx = idx.min(self.queue.len() - 1);
            self.queue_index = Some(next_idx);
            self.start_current_track(0.0, true, ctx.clone());
        } else {
            if let Some(cur) = self.queue_index {
                if idx < cur {
                    self.queue_index = Some(cur - 1);
                }
            }
            self.save_prefs();
            self.sync_auto_advance();
        }
        self.show_toast("Dihapus dari antrean");
    }

    fn request_close_or_confirm(&mut self, ctx: &egui::Context) {
        if !self.has_tray {
            self.allow_quit.store(true, Ordering::Release);
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        match self.close_action {
            Some(CloseAction::MinimizeToTray) => {
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                self.window_hidden = true;
                if self.prefs_dirty_at.is_some() {
                    self.save_prefs();
                }
            }
            Some(CloseAction::Quit) => {
                self.allow_quit.store(true, Ordering::Release);
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            None => {
                self.close_dont_ask = false;
                self.close_dialog_open = true;
            }
        }
    }

    fn push_nav_history(&mut self) {
        if self.nav_history.len() >= 16 {
            self.nav_history.remove(0);
        }
        self.nav_history.push(NavEntry {
            view: self.view.clone(),
            results: self.results.clone(),
            hero: self.shared_hero.clone(),
            album_detail: self.album_detail.clone(),
            artist_detail: self.artist_detail.clone(),
            reload: self.detail_reload.clone(),
        });
    }

    fn navigate_to(&mut self, view: ActiveView) {
        if self.view != view && self.pending_view.as_ref() != Some(&view) {
            self.pending_view = Some(view);
            self.pending_back = false;
            self.view_fade_out_at = Some(Instant::now());
            self.view_anim_dir = 1.0;
        }
    }

    fn apply_pending_view_swap(&mut self, ctx: &egui::Context) {
        if self.pending_back {
            self.pending_back = false;
            self.pending_view = None;
            self.perform_go_back(ctx);
        } else if let Some(next) = self.pending_view.take() {
            if self.view != next {
                self.push_nav_history();
                self.view = next;
                self.status_text = None;
                self.header_collapsed = false;
            }
        }
        self.view_fade_out_at = None;
        self.view_anim_at = Instant::now();
    }

    /// Drives a true 2-phase Fade-Out (120ms) -> Swap -> Fade-In (280ms Quintic Expo-Out).
    /// Returns `(opacity, slide_x)`.
    fn step_view_transition(&mut self, ctx: &egui::Context) -> (f32, f32) {
        if let Some(out_at) = self.view_fade_out_at {
            let t = (out_at.elapsed().as_secs_f32() / 0.12).clamp(0.0, 1.0);
            ctx.request_repaint();
            if t < 1.0 {
                let op = (1.0 - t).powi(2);
                let drift = -self.view_anim_dir * t * 12.0;
                return (op, drift);
            }
            self.apply_pending_view_swap(ctx);
            return (0.0, self.view_anim_dir * 16.0);
        }
        let t = (self.view_anim_at.elapsed().as_secs_f32() / 0.28).clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - t).powi(5);
        if t < 1.0 {
            ctx.request_repaint();
        }
        (ease, self.view_anim_dir * (1.0 - ease) * 16.0)
    }

    fn go_back(&mut self, _ctx: &egui::Context) {
        if !self.pending_back {
            self.pending_back = true;
            self.pending_view = None;
            self.view_fade_out_at = Some(Instant::now());
            self.view_anim_dir = -1.0;
        }
    }

    fn perform_go_back(&mut self, ctx: &egui::Context) {
        // Reverse shared-element flight: detail hero image -> its origin in the previous screen
        if matches!(self.view, ActiveView::Album { .. } | ActiveView::Artist { .. }) {
            if let (Some(hero), Some(t)) = (self.shared_hero.as_ref(), self.hero_target.as_ref()) {
                self.back_hero = Some(BackHero {
                    from: t.rect,
                    to: hero.source_rect,
                    from_radius: t.radius,
                    to_radius: hero.source_radius,
                    url: t.url.clone().or_else(|| hero.avatar_url.clone()),
                    started_at: Instant::now(),
                });
            }
        }
        self.shared_hero = None;
        self.hero_target = None;
        self.status_text = None;
        self.header_collapsed = false;
        self.view_anim_at = Instant::now();
        self.view_anim_dir = -1.0;
        self.view_id = self.view_id.wrapping_add(1);
        if let Some(prev) = self.nav_history.pop() {
            self.view = prev.view;
            self.results = prev.results;
            self.shared_hero = prev.hero;
            self.album_detail = prev.album_detail;
            self.artist_detail = prev.artist_detail;
            self.detail_reload = prev.reload;
        } else {
            self.load_home(ctx.clone());
        }
    }

    /// Re-fetch the currently open Album / Artist / Collection screen in place (no navigation).
    fn reload_detail(&mut self, ctx: &egui::Context) {
        let Some(reload) = self.detail_reload.clone() else {
            return;
        };
        self.view_id = self.view_id.wrapping_add(1);
        let vid = self.view_id;
        self.status_text = Some("Memuat ulang…".to_string());
        let backend = self.backend.clone();
        let tx = self.ev_tx.clone();
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            match reload {
                DetailReload::Collection { id, kind } => {
                    let res = backend.collection_tracks(&id, &kind).await;
                    let _ = tx.send(AsyncEvent::CollectionLoaded { view_id: vid, res });
                }
                DetailReload::Album { id } => {
                    let res = backend.album_detail(&id).await;
                    let _ = tx.send(AsyncEvent::AlbumLoaded { view_id: vid, res });
                }
                DetailReload::Artist { id } => {
                    let res = backend.artist_detail(&id).await;
                    let _ = tx.send(AsyncEvent::ArtistLoaded { view_id: vid, res });
                }
            }
            ctx.request_repaint();
        });
    }

    fn load_home(&mut self, ctx: egui::Context) {
        self.view = ActiveView::Home;
        self.nav_history.clear();
        self.shared_hero = None;
        self.detail_reload = None;
        self.view_id = self.view_id.wrapping_add(1);
        self.header_collapsed = false;
        self.view_anim_at = Instant::now();
        self.status_text = None;
        let vid = self.view_id;

        for shelf in &mut self.shelves {
            shelf.loading = true;
            shelf.error = None;
            let key = shelf.key;
            let backend = self.backend.clone();
            let tx = self.ev_tx.clone();
            let ctx_cl = ctx.clone();
            self.rt.spawn(async move {
                let res = backend.home_section(key).await.map(|s| s.items);
                let _ = tx.send(AsyncEvent::HomeLoaded {
                    view_id: vid,
                    key,
                    res,
                });
                ctx_cl.request_repaint();
            });
        }
    }

    fn trigger_search(&mut self, ctx: egui::Context) {
        let q = self.search_query.trim().to_string();
        if q.is_empty() {
            return;
        }
        record_recent_search(&mut self.recent_searches, &q);
        self.prefs_dirty_at = Some(Instant::now());
        self.view = ActiveView::Search;
        self.nav_history.clear();
        self.shared_hero = None;
        self.detail_reload = None;
        self.view_id = self.view_id.wrapping_add(1);
        self.header_collapsed = false;
        self.view_anim_at = Instant::now();
        let vid = self.view_id;
        self.results.clear();
        self.album_results.clear();
        self.artist_results.clear();
        self.status_text = Some("Mencari…".to_string());

        let tab = self.search_tab;
        let backend = self.backend.clone();
        let tx = self.ev_tx.clone();
        self.rt.spawn(async move {
            match tab {
                SearchTab::Tracks => {
                    let res = backend.search(&q, "tracks").await;
                    let _ = tx.send(AsyncEvent::SearchLoaded { view_id: vid, res });
                }
                SearchTab::Videos => {
                    let res = backend.search(&q, "videos").await;
                    let _ = tx.send(AsyncEvent::SearchLoaded { view_id: vid, res });
                }
                SearchTab::Albums => {
                    let res = backend.search_albums(&q).await;
                    let _ = tx.send(AsyncEvent::AlbumSearchLoaded { view_id: vid, res });
                }
                SearchTab::Artists => {
                    let res = backend.search_artists(&q).await;
                    let _ = tx.send(AsyncEvent::ArtistSearchLoaded { view_id: vid, res });
                }
            }
            ctx.request_repaint();
        });
    }

    fn open_collection(
        &mut self,
        item: &HomeItem,
        hero: Option<SharedHero>,
        ctx: egui::Context,
    ) {
        if item.kind == "album" {
            self.open_album(&item.id, &item.name, hero, ctx);
            return;
        }
        self.push_nav_history();
        self.shared_hero = None;
        let title = item.name.clone();
        let id = item.id.clone();
        let kind = item.kind.clone();
        self.view = ActiveView::Collection {
            title: title.clone(),
        };
        self.detail_reload = Some(DetailReload::Collection {
            id: id.clone(),
            kind: kind.clone(),
        });
        self.view_id = self.view_id.wrapping_add(1);
        self.header_collapsed = false;
        self.view_anim_at = Instant::now();
        let vid = self.view_id;
        self.results.clear();
        self.status_text = Some("Memuat koleksi…".to_string());

        let backend = self.backend.clone();
        let tx = self.ev_tx.clone();
        self.rt.spawn(async move {
            let res = backend.collection_tracks(&id, &kind).await;
            let _ = tx.send(AsyncEvent::CollectionLoaded { view_id: vid, res });
            ctx.request_repaint();
        });
    }

    fn open_album(
        &mut self,
        id: &str,
        title: &str,
        hero: Option<SharedHero>,
        ctx: egui::Context,
    ) {
        self.push_nav_history();
        self.shared_hero = hero;
        let id = id.to_string();
        self.detail_reload = Some(DetailReload::Album { id: id.clone() });
        self.view = ActiveView::Album {
            title: title.to_string(),
        };
        self.view_id = self.view_id.wrapping_add(1);
        self.header_collapsed = false;
        self.view_anim_at = Instant::now();
        let vid = self.view_id;
        self.album_detail = None;
        self.results.clear();
        self.status_text = Some("Memuat album…".to_string());

        let backend = self.backend.clone();
        let tx = self.ev_tx.clone();
        self.rt.spawn(async move {
            let res = backend.album_detail(&id).await;
            let _ = tx.send(AsyncEvent::AlbumLoaded { view_id: vid, res });
            ctx.request_repaint();
        });
    }

    fn open_artist(
        &mut self,
        id: &str,
        title: &str,
        hero: Option<SharedHero>,
        ctx: egui::Context,
    ) {
        self.push_nav_history();
        self.shared_hero = hero;
        let id = id.to_string();
        self.detail_reload = Some(DetailReload::Artist { id: id.clone() });
        self.view = ActiveView::Artist {
            title: title.to_string(),
        };
        self.view_id = self.view_id.wrapping_add(1);
        self.header_collapsed = false;
        self.view_anim_at = Instant::now();
        let vid = self.view_id;
        self.artist_detail = None;
        self.results.clear();
        self.status_text = Some("Memuat artis…".to_string());

        let backend = self.backend.clone();
        let tx = self.ev_tx.clone();
        self.rt.spawn(async move {
            let res = backend.artist_detail(&id).await;
            let _ = tx.send(AsyncEvent::ArtistLoaded { view_id: vid, res });
            ctx.request_repaint();
        });
    }

    fn set_queue(&mut self, tracks: Vec<Track>, start_idx: usize) {
        self.pinned_queue_ids.clear();
        self.original_queue = tracks.clone();
        if self.shuffle && tracks.len() > 1 {
            let mut next_q = Vec::with_capacity(tracks.len());
            if let Some(chosen) = tracks.get(start_idx).cloned() {
                next_q.push(chosen);
            }
            let mut rest: Vec<Track> = tracks
                .into_iter()
                .enumerate()
                .filter_map(|(i, t)| if i == start_idx { None } else { Some(t) })
                .collect();
            simple_shuffle(&mut rest);
            next_q.extend(rest);
            self.queue = next_q;
            self.queue_index = Some(0);
        } else {
            self.queue = tracks;
            self.queue_index = if self.queue.is_empty() {
                None
            } else {
                Some(start_idx.min(self.queue.len() - 1))
            };
        }
        self.sync_auto_advance();
    }

    fn sync_auto_advance(&self) {
        let mut pb = self.shared_pb.lock().unwrap();
        pb.queue = self.queue.clone();
        pb.autoplay_queue = self.autoplay_queue.clone();
        pb.queue_index = self.queue_index;
        pb.repeat = self.repeat;
        pb.autoplay = self.autoplay;
        pb.want_video = self.want_video;
        pb.video_quality = self.video_quality;
        pb.playback_id = self.playback_id;
        pb.last_ended_session = self.last_ended_session;
    }

    fn maybe_fetch_autoplay(&mut self, ctx: &egui::Context) {
        if self.repeat != RepeatMode::Off
            || !self.autoplay
            || !self.autoplay_queue.is_empty()
            || self.autoplay_fetching
        {
            return;
        }
        let Some(seed) = self
            .queue
            .last()
            .or_else(|| self.current_track())
            .map(|t| t.id.clone())
        else {
            return;
        };
        if self.autoplay_seed.as_deref() == Some(seed.as_str()) {
            return;
        }
        self.autoplay_fetching = true;
        self.autoplay_seed = Some(seed.clone());
        self.autoplay_error = None;
        let backend = self.backend.clone();
        let tx = self.ev_tx.clone();
        let ctx_cl = ctx.clone();
        self.rt.spawn(async move {
            let res = backend.radio(&seed).await;
            let _ = tx.send(AsyncEvent::AutoplayFetched { res });
            ctx_cl.request_repaint();
        });
    }

    fn play_single_from_list(
        &mut self,
        tracks: Vec<Track>,
        idx: usize,
        is_video: bool,
        ctx: &egui::Context,
    ) {
        let Some(chosen) = tracks.get(idx).cloned() else {
            return;
        };
        self.want_video = is_video;
        let mut upcoming: Vec<Track> = tracks
            .iter()
            .skip(idx + 1)
            .chain(tracks.iter().take(idx))
            .filter(|t| t.id != chosen.id)
            .cloned()
            .collect();
        if self.shuffle && upcoming.len() > 1 {
            simple_shuffle(&mut upcoming);
        }
        self.autoplay_queue = upcoming;
        self.set_queue(vec![chosen], 0);
        self.start_current_track(0.0, true, ctx.clone());
    }

    fn current_track(&self) -> Option<&Track> {
        self.queue_index.and_then(|i| self.queue.get(i))
    }

    fn start_current_track(&mut self, start_pos: f64, autoplay: bool, ctx: egui::Context) {
        let Some(track) = self.current_track().cloned() else {
            return;
        };

        if autoplay {
            self.total_plays = self.total_plays.saturating_add(1);
            let artist_key = track.artist.trim();
            if !artist_key.is_empty() {
                *self.artist_plays.entry(artist_key.to_string()).or_insert(0) += 1;
            }
            self.prefs_dirty_at = Some(Instant::now());
        }

        self.playback_id = self.playback_id.wrapping_add(1);
        let pid = self.playback_id;
        self.last_video_pts = -1.0;
        if !self.want_video {
            self.pip_open = false;
            self.fullscreen_open = false;
            self.video_tex = None;
            self.video_blur_tex = None;
        }

        if let Some(cb) = &self.tray_tooltip_cb {
            let tip = if track.artist.is_empty() {
                track.name.clone()
            } else {
                format!("{} — {}", track.name, track.artist)
            };
            cb(&tip);
        }

        self.request_cover(&track.cover, &ctx);
        self.status_text = Some("Mengambil stream…".to_string());
        self.save_prefs();
        self.sync_auto_advance();
        self.maybe_fetch_autoplay(&ctx);

        // Inform media engine immediately so loading state reflects right away
        self.media.stop();

        // Prefer local offline file when audio-only mode is active and the file exists on disk.
        if !self.want_video {
            if let Some(entry_path) = self.offline_index.entry_path(&self.offline_dir, &track.id) {
                if let Ok(meta) = std::fs::metadata(&entry_path) {
                    if meta.is_file() && meta.len() > 0 {
                        let mime = if entry_path
                            .extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("m4a"))
                        {
                            "audio/mp4"
                        } else {
                            "audio/webm; codecs=opus"
                        };
                        self.status_text = None;
                        self.media.play(PlayRequest {
                            session_id: pid,
                            audio_candidates: vec![StreamInput {
                                url: format!("local://{}", entry_path.display()),
                                mime: mime.to_string(),
                            }],
                            muxed_candidates: Vec::new(),
                            video_candidates: Vec::new(),
                            want_video: false,
                            start_pos_secs: start_pos,
                            autoplay,
                        });
                        return;
                    }
                }
            }
        }

        let backend = self.backend.clone();
        let tx = self.ev_tx.clone();
        let vid_id = track.id.clone();
        self.rt.spawn(async move {
            let res = backend.streams(&vid_id).await;
            let _ = tx.send(AsyncEvent::StreamsResolved {
                playback_id: pid,
                start_pos,
                autoplay,
                res,
            });
            ctx.request_repaint();
        });
    }

    fn start_offline_download(&mut self, track: Track, ctx: egui::Context) {
        if self.offline_index.entries.iter().any(|e| e.id == track.id) {
            self.show_toast("Lagu sudah tersimpan luring");
            return;
        }
        if !self.offline_downloading.insert(track.id.clone()) {
            self.show_toast("Sedang mengunduh lagu ini…");
            return;
        }
        self.show_toast(format!("Mengunduh luring: {}", track.name));

        let backend = self.backend.clone();
        let tx = self.ev_tx.clone();
        let dir = self.offline_dir.clone();
        let quality = self.audio_quality;
        let proxy_token = backend.proxy_auth_token();
        let track_id = track.id.clone();
        self.rt.spawn(async move {
            let res = async {
                let streams = backend.streams(&track.id).await?;
                let target_bps: u32 = match quality {
                    AudioQualityPref::High => 160_000,
                    AudioQualityPref::Normal => 128_000,
                    AudioQualityPref::DataSaver => 64_000,
                };
                let cand = streams
                    .audio
                    .iter()
                    .min_by_key(|a| (a.bitrate as i64 - target_bps as i64).unsigned_abs())
                    .or_else(|| streams.audio.first())
                    .ok_or_else(|| "Stream audio tidak tersedia".to_string())?
                    .clone();

                tokio::fs::create_dir_all(&dir)
                    .await
                    .map_err(|e| format!("Gagal membuat folder: {e}"))?;
                let (file_name, format_label) = safe_offline_filename(&track.id, &cand.mime);
                let final_path = dir.join(&file_name);
                let part_path = dir.join(format!("{file_name}.part"));

                let mut headers = reqwest::header::HeaderMap::new();
                if !proxy_token.is_empty() {
                    if let Ok(mut val) = reqwest::header::HeaderValue::from_str(&proxy_token) {
                        val.set_sensitive(true);
                        headers.insert(
                            reqwest::header::HeaderName::from_static("x-nada-proxy-token"),
                            val,
                        );
                    }
                }
                let client = reqwest::Client::builder()
                    .default_headers(headers)
                    .connect_timeout(Duration::from_secs(10))
                    .timeout(Duration::from_secs(120))
                    .build()
                    .map_err(|e| format!("Gagal membuat HTTP client: {e}"))?;
                let resp = client
                    .get(&cand.url)
                    .send()
                    .await
                    .map_err(|e| format!("Gagal mengunduh: {e}"))?;
                if !resp.status().is_success() {
                    return Err(format!("Server mengembalikan HTTP {}", resp.status()));
                }
                let bytes = resp
                    .bytes()
                    .await
                    .map_err(|e| format!("Gagal membaca data audio: {e}"))?;
                if bytes.is_empty() {
                    return Err("File audio kosong".to_string());
                }
                let size_bytes = bytes.len() as u64;
                tokio::fs::write(&part_path, &bytes)
                    .await
                    .map_err(|e| format!("Gagal menulis file: {e}"))?;
                if final_path.exists() {
                    let _ = tokio::fs::remove_file(&final_path).await;
                }
                tokio::fs::rename(&part_path, &final_path)
                    .await
                    .map_err(|e| format!("Gagal menyimpan file: {e}"))?;

                let now_unix = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                Ok(OfflineEntry {
                    id: track.id,
                    title: track.name,
                    artist: track.artist,
                    duration: track.duration,
                    file_name,
                    size_bytes,
                    format: format_label,
                    downloaded_at_unix: now_unix,
                })
            }
            .await;

            let _ = tx.send(AsyncEvent::OfflineDownloadFinished { track_id, res });
            ctx.request_repaint();
        });
    }

    fn toggle_play(&mut self, snap: &MediaSnapshot, ctx: &egui::Context) {
        if self.current_track().is_none() {
            return;
        }
        if snap.session_id == 0 && !snap.loading {
            self.start_current_track(0.0, true, ctx.clone());
            return;
        }
        self.media.set_paused(snap.playing);
    }

    fn next_track(&mut self, auto_ended: bool, ctx: &egui::Context) {
        let Some(idx) = self.queue_index else {
            return;
        };
        if self.queue.is_empty() {
            return;
        }

        if auto_ended && self.repeat == RepeatMode::One {
            self.start_current_track(0.0, true, ctx.clone());
            return;
        }

        if idx + 1 < self.queue.len() {
            self.queue_index = Some(idx + 1);
            self.start_current_track(0.0, true, ctx.clone());
            return;
        }

        if self.repeat == RepeatMode::All {
            self.queue_index = Some(0);
            self.start_current_track(0.0, true, ctx.clone());
            return;
        }

        if !self.autoplay {
            return;
        }

        if !self.autoplay_queue.is_empty() {
            let next_track = self.autoplay_queue.remove(0);
            self.original_queue.push(next_track.clone());
            self.queue.push(next_track);
            self.queue_index = Some(self.queue.len() - 1);
            self.start_current_track(0.0, true, ctx.clone());
            return;
        }

        // Queue exhausted -> fetch infinite YouTube Music radio continuation
        if !self.radio_fetching {
            if let Some(seed) = self.current_track().map(|t| t.id.clone()) {
                self.radio_fetching = true;
                self.status_text = Some("Memuat radio lanjutan…".to_string());
                let backend = self.backend.clone();
                let tx = self.ev_tx.clone();
                let ctx_cl = ctx.clone();
                self.rt.spawn(async move {
                    let res = backend.radio(&seed).await;
                    let _ = tx.send(AsyncEvent::RadioLoaded {
                        seed_id: seed,
                        res,
                    });
                    ctx_cl.request_repaint();
                });
            }
        }
    }

    fn prev_track(&mut self, snap: &MediaSnapshot, ctx: &egui::Context) {
        if snap.position_secs > 3.0 {
            self.media.seek(0.0);
            return;
        }
        if let Some(idx) = self.queue_index {
            if idx > 0 {
                self.queue_index = Some(idx - 1);
                self.start_current_track(0.0, true, ctx.clone());
            } else {
                self.media.seek(0.0);
            }
        }
    }

    fn toggle_repeat(&mut self) {
        self.repeat = match self.repeat {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        };
        if self.repeat == RepeatMode::Off && self.autoplay_queue.is_empty() && !self.autoplay_fetching {
            self.autoplay_seed = None;
        }
        self.save_prefs();
        self.sync_auto_advance();
    }

    fn toggle_shuffle(&mut self) {
        self.shuffle = !self.shuffle;
        let Some(cur_id) = self.current_track().map(|t| t.id.clone()) else {
            self.save_prefs();
            self.sync_auto_advance();
            return;
        };
        if self.shuffle {
            if self.original_queue.is_empty() {
                self.original_queue = self.queue.clone();
            }
            let cur_track = self.current_track().cloned();
            let mut rest: Vec<Track> = self
                .queue
                .iter()
                .filter(|t| t.id != cur_id)
                .cloned()
                .collect();
            simple_shuffle(&mut rest);
            let mut next_q = Vec::with_capacity(rest.len() + 1);
            if let Some(c) = cur_track {
                next_q.push(c);
            }
            next_q.extend(rest);
            self.queue = next_q;
            self.queue_index = Some(0);
        } else if !self.original_queue.is_empty() {
            self.queue = self.original_queue.clone();
            self.queue_index = self.queue.iter().position(|t| t.id == cur_id).or(Some(0));
        }
        self.save_prefs();
        self.sync_auto_advance();
    }

    fn toggle_video_mode(&mut self, snap: &MediaSnapshot, ctx: &egui::Context) {
        self.want_video = !self.want_video;
        self.sync_auto_advance();
        if !self.want_video {
            // Hide the video player without interrupting or resetting active playback
            self.pip_open = false;
            self.fullscreen_open = false;
            return;
        }
        // Only start the video stream if the current session wasn't already decoding video
        if self.current_track().is_some() && !snap.video_active && !snap.loading {
            let pos = snap.position_secs;
            let playing = snap.playing;
            self.start_current_track(pos, playing, ctx.clone());
        }
    }

    fn request_cover(&mut self, cover_opt: &Option<String>, ctx: &egui::Context) {
        let Some(url) = cover_opt.as_ref().filter(|s| !s.is_empty()) else {
            return;
        };
        if !is_allowed_cover_url(url) {
            return;
        }
        if self.covers.contains_key(url) {
            touch_cover_lru(&mut self.cover_lru, url);
            return;
        }
        if self.pending_covers.contains(url) {
            return;
        }
        self.pending_covers.insert(url.clone());
        let url_cl = url.clone();
        let http = self.cover_http.clone();
        let sem = Arc::clone(&self.cover_sem);
        let tx = self.ev_tx.clone();
        let ctx_cl = ctx.clone();
        self.rt.spawn(async move {
            let img_opt = match sem.acquire_owned().await {
                Ok(_permit) => match http.get(&url_cl).send().await {
                    Ok(mut resp)
                        if resp.status().is_success()
                            && is_allowed_cover_url(resp.url().as_str()) =>
                    {
                        let within_header_limit = resp
                            .content_length()
                            .is_none_or(|len| len <= MAX_COVER_BYTES as u64);
                        if within_header_limit {
                            let mut buf = Vec::new();
                            let mut read_ok = true;
                            loop {
                                match resp.chunk().await {
                                    Ok(Some(chunk)) => {
                                        if buf.len().saturating_add(chunk.len()) > MAX_COVER_BYTES {
                                            read_ok = false;
                                            break;
                                        }
                                        buf.extend_from_slice(&chunk);
                                    }
                                    Ok(None) => break,
                                    Err(_) => {
                                        read_ok = false;
                                        break;
                                    }
                                }
                            }
                            if read_ok && !buf.is_empty() {
                                tokio::task::spawn_blocking(move || {
                                    image::load_from_memory(&buf).ok().map(|dyn_img| {
                                        let thumb = dyn_img.thumbnail(256, 256).to_rgba8();
                                        let (w, h) = thumb.dimensions();
                                        ColorImage::from_rgba_unmultiplied(
                                            [w as usize, h as usize],
                                            &thumb,
                                        )
                                    })
                                })
                                .await
                                .ok()
                                .flatten()
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    _ => None,
                },
                Err(_) => None,
            };
            let _ = tx.send(AsyncEvent::CoverLoaded {
                url: url_cl,
                image: img_opt,
            });
            ctx_cl.request_repaint();
        });
    }

    fn process_events(&mut self, ctx: &egui::Context, snap: &MediaSnapshot) {
        // Tray events
        while let Ok(tcmd) = self.tray_rx.try_recv() {
            match tcmd {
                TrayCmd::ShowWindow => {
                    self.window_hidden = false;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                TrayCmd::TogglePlay => {
                    self.toggle_play(snap, ctx);
                }
                TrayCmd::ToggleStartup => {
                    // muda toggles the check state before dispatching the menu event.
                    let enabled = self.startup_item.is_checked();
                    if !crate::run_at_startup::set_enabled(enabled) {
                        self.startup_item.set_checked(!enabled);
                    }
                }
                TrayCmd::ToggleCloseToTray => {
                    let enabled = self.tray_close_item.is_checked();
                    self.close_action = if enabled {
                        Some(CloseAction::MinimizeToTray)
                    } else {
                        None
                    };
                    self.save_prefs();
                }
                TrayCmd::CheckUpdates => {
                    self.window_hidden = false;
                    self.view = ActiveView::Settings;
                    self.check_updates(ctx);
                }
                TrayCmd::Quit => {
                    self.allow_quit.store(true, Ordering::Release);
                    self.media.stop();
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }

        // Async backend events
        while let Ok(ev) = self.ev_rx.try_recv() {
            match ev {
                AsyncEvent::HomeLoaded { view_id, key, res } => {
                    if view_id != self.view_id {
                        continue;
                    }
                    if let Some(shelf) = self.shelves.iter_mut().find(|s| s.key == key) {
                        shelf.loading = false;
                        match res {
                            Ok(items) => {
                                for it in &items {
                                    // Preload visible covers lazily during render
                                    let _ = it;
                                }
                                shelf.items = items;
                                shelf.error = None;
                            }
                            Err(e) => {
                                shelf.error = Some(e);
                            }
                        }
                    }
                }
                AsyncEvent::SearchLoaded { view_id, res } => {
                    if view_id != self.view_id {
                        continue;
                    }
                    self.status_text = None;
                    match res {
                        Ok(tracks) => self.results = tracks,
                        Err(e) => self.show_toast(format!("Gagal mencari: {e}")),
                    }
                }
                AsyncEvent::AlbumSearchLoaded { view_id, res } => {
                    if view_id != self.view_id {
                        continue;
                    }
                    self.status_text = None;
                    match res {
                        Ok(albums) => self.album_results = albums,
                        Err(e) => self.show_toast(format!("Gagal mencari album: {e}")),
                    }
                }
                AsyncEvent::ArtistSearchLoaded { view_id, res } => {
                    if view_id != self.view_id {
                        continue;
                    }
                    self.status_text = None;
                    match res {
                        Ok(artists) => self.artist_results = artists,
                        Err(e) => self.show_toast(format!("Gagal mencari artis: {e}")),
                    }
                }
                AsyncEvent::CollectionLoaded { view_id, res } => {
                    if view_id != self.view_id {
                        continue;
                    }
                    self.status_text = None;
                    match res {
                        Ok(tracks) => self.results = tracks,
                        Err(e) => self.show_toast(format!("Gagal memuat koleksi: {e}")),
                    }
                }
                AsyncEvent::AlbumLoaded { view_id, res } => {
                    if view_id != self.view_id {
                        continue;
                    }
                    self.status_text = None;
                    match res {
                        Ok(detail) => {
                            self.results = detail.tracks.clone();
                            self.album_detail = Some(detail);
                        }
                        Err(e) => self.show_toast(format!("Gagal memuat album: {e}")),
                    }
                }
                AsyncEvent::ArtistLoaded { view_id, res } => {
                    if view_id != self.view_id {
                        continue;
                    }
                    self.status_text = None;
                    match res {
                        Ok(detail) => {
                            self.results = detail.tracks.clone();
                            self.artist_detail = Some(detail);
                        }
                        Err(e) => self.show_toast(format!("Gagal memuat artis: {e}")),
                    }
                }
                AsyncEvent::StreamsResolved {
                    playback_id,
                    start_pos,
                    autoplay,
                    res,
                } => {
                    if playback_id != self.playback_id {
                        continue;
                    }
                    self.status_text = None;
                    match res {
                        Ok(streams) => {
                            let target_h = target_video_height(
                                self.video_quality,
                                self.backend.estimated_bandwidth_bps(),
                            );
                            self.media.play(build_play_request(
                                playback_id,
                                streams,
                                self.want_video,
                                start_pos,
                                autoplay,
                                target_h,
                            ));
                        }
                        Err(e) => {
                            self.show_toast(format!("Stream gagal dimuat: {e}"));
                        }
                    }
                }
                AsyncEvent::RadioLoaded { seed_id, res } => {
                    self.radio_fetching = false;
                    self.status_text = None;
                    if self.current_track().map(|t| t.id.as_str()) != Some(seed_id.as_str()) {
                        continue;
                    }
                    if let Ok(radio_tracks) = res {
                        let existing: HashSet<String> =
                            self.queue.iter().map(|t| t.id.clone()).collect();
                        let fresh: Vec<Track> = radio_tracks
                            .into_iter()
                            .filter(|t| !existing.contains(&t.id))
                            .collect();
                        if !fresh.is_empty() {
                            let next_idx = self.queue.len();
                            self.queue.extend(fresh.clone());
                            self.original_queue.extend(fresh);
                            self.queue_index = Some(next_idx);
                            self.start_current_track(0.0, true, ctx.clone());
                        }
                    }
                }
                AsyncEvent::CoverLoaded { url, image } => {
                    self.pending_covers.remove(&url);
                    if let Some(img) = image {
                        let tex =
                            ctx.load_texture(format!("cover:{url}"), img, TextureOptions::LINEAR);
                        insert_cover_lru(
                            &mut self.covers,
                            &mut self.cover_lru,
                            url,
                            tex,
                            MAX_CACHED_COVERS,
                        );
                    }
                }
                AsyncEvent::AutoAdvanceStarted {
                    playback_id,
                    queue,
                    autoplay_queue,
                    queue_index,
                    track,
                } => {
                    let latest_pid = self.shared_pb.lock().unwrap().playback_id;
                    if playback_id != latest_pid {
                        continue;
                    }
                    self.playback_id = playback_id;
                    self.last_ended_session = playback_id.saturating_sub(1);
                    self.queue = queue;
                    self.autoplay_queue = autoplay_queue;
                    self.queue_index = queue_index;
                    self.last_video_pts = -1.0;
                    self.status_text = None;
                    if !self.want_video {
                        self.pip_open = false;
                        self.fullscreen_open = false;
                        self.video_tex = None;
                        self.video_blur_tex = None;
                    }
                    self.request_cover(&track.cover, ctx);
                    self.save_prefs();
                    self.maybe_fetch_autoplay(ctx);
                }
                AsyncEvent::AutoAdvanceError(msg) => {
                    self.show_toast(msg);
                }
                AsyncEvent::AutoplayFetched { res } => {
                    self.autoplay_fetching = false;
                    if self.autoplay_queue.is_empty() {
                        match res {
                            Ok(tracks) => {
                                self.autoplay_error = None;
                                let existing: HashSet<String> =
                                    self.queue.iter().map(|t| t.id.clone()).collect();
                                self.autoplay_queue = tracks
                                    .into_iter()
                                    .filter(|t| !existing.contains(&t.id))
                                    .collect();
                                self.sync_auto_advance();
                            }
                            Err(e) => {
                                self.autoplay_error = Some(e);
                            }
                        }
                    }
                }
                AsyncEvent::LyricsLoaded { track_id, res } => {
                    if self.lyrics_track_id.as_deref() == Some(track_id.as_str()) {
                        self.lyrics_loading = false;
                        match res {
                            Ok(data) => {
                                self.lyrics_data = Some(data);
                                self.lyrics_error = None;
                            }
                            Err(e) => {
                                self.lyrics_data = None;
                                self.lyrics_error = Some(e);
                            }
                        }
                    }
                }
                AsyncEvent::UpdateChecked(res) => {
                    self.update_checking = false;
                    match &res {
                        Ok(info) if info.is_newer => {
                            self.show_toast(format!("Pembaruan tersedia: {}", info.latest_tag));
                        }
                        Ok(_) => {
                            self.show_toast("Sudah versi terbaru");
                        }
                        Err(e) => {
                            self.show_toast(e.clone());
                        }
                    }
                    self.update_status = Some(res);
                }
                AsyncEvent::OfflineDownloadFinished { track_id, res } => {
                    self.offline_downloading.remove(&track_id);
                    match res {
                        Ok(entry) => {
                            let title = entry.title.clone();
                            self.offline_index.entries.retain(|e| e.id != entry.id);
                            self.offline_index.entries.insert(0, entry);
                            if let Err(e) =
                                save_offline_index(&self.offline_dir, &self.offline_index)
                            {
                                self.show_toast(format!("Indeks gagal disimpan: {e}"));
                            } else {
                                self.show_toast(format!("Tersimpan luring: {title}"));
                            }
                        }
                        Err(e) => {
                            self.show_toast(format!("Gagal unduh luring: {e}"));
                        }
                    }
                }
            }
        }

        // Upload latest video frame + tiny 20x12 GPU-blurred ambient backdrop texture
        if let Some(vf) = &snap.latest_frame {
            if (vf.pts_secs - self.last_video_pts).abs() > 0.001 {
                self.last_video_pts = vf.pts_secs;
                let color_img = ColorImage::from_rgba_unmultiplied(
                    [vf.width as usize, vf.height as usize],
                    &vf.rgba,
                );
                if let Some(tex) = &mut self.video_tex {
                    tex.set(color_img, TextureOptions::LINEAR);
                } else {
                    self.video_tex =
                        Some(ctx.load_texture("video_stage", color_img, TextureOptions::LINEAR));
                }

                let blur_img = make_ambient_blur_image(vf.width as usize, vf.height as usize, &vf.rgba);
                if let Some(btex) = &mut self.video_blur_tex {
                    btex.set(blur_img, TextureOptions::LINEAR);
                } else {
                    self.video_blur_tex =
                        Some(ctx.load_texture("video_blur", blur_img, TextureOptions::LINEAR));
                }
            }
        }

        if let Some(err) = &snap.error {
            if snap.session_id == self.playback_id && self.toast.is_none() {
                self.show_toast(err.clone());
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context, snap: &MediaSnapshot) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let mut do_toggle = false;
        let mut seek_delta: Option<f64> = None;
        let mut do_repeat = false;
        let mut do_shuffle = false;

        ctx.input(|i| {
            if i.key_pressed(Key::Space) {
                do_toggle = true;
            }
            if i.key_pressed(Key::ArrowRight) {
                seek_delta = Some(5.0);
            }
            if i.key_pressed(Key::ArrowLeft) {
                seek_delta = Some(-5.0);
            }
            if i.key_pressed(Key::R) {
                do_repeat = true;
            }
            if i.key_pressed(Key::S) {
                do_shuffle = true;
            }
        });

        if do_toggle {
            self.toggle_play(snap, ctx);
        }
        if let Some(d) = seek_delta {
            let max_dur = self.effective_duration(snap);
            let target = (snap.position_secs + d).clamp(0.0, max_dur.max(0.0));
            self.media.seek(target);
        }
        if do_repeat {
            self.toggle_repeat();
        }
        if do_shuffle {
            self.toggle_shuffle();
        }
    }

    fn effective_duration(&self, snap: &MediaSnapshot) -> f64 {
        if snap.duration_secs > 0.5 {
            snap.duration_secs
        } else {
            self.current_track()
                .and_then(|t| t.duration)
                .map(|d| d as f64)
                .unwrap_or(0.0)
        }
    }

    fn render_header(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let bg_shape_idx = ui.painter().add(Shape::Noop);
        let inner = Frame::new()
            .fill(Color32::TRANSPARENT)
            .corner_radius(CornerRadius::same(18))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                // Brand row: "nada." + Glisse "Beranda" button (no STUDIO pill)
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label(
                        RichText::new("nada")
                            .size(21.0)
                            .strong()
                            .color(TEXT_MAIN),
                    );
                    ui.label(
                        RichText::new(".")
                            .size(21.0)
                            .strong()
                            .color(ACCENT_BRASS),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let set_var = if self.view == ActiveView::Settings {
                            GlisseVariant::ActiveTint(ACCENT_BRASS)
                        } else {
                            GlisseVariant::Ghost
                        };
                        if glisse_icon_button(
                            ui,
                            "compact_settings_btn",
                            IconKind::Settings,
                            Vec2::new(28.0, 28.0),
                            set_var,
                        )
                        .on_hover_text("Pengaturan")
                        .clicked()
                        {
                            self.navigate_to(ActiveView::Settings);
                        }
                        let lib_var = if matches!(
                            self.view,
                            ActiveView::Library
                                | ActiveView::LikedTracks
                                | ActiveView::LocalPlaylist { .. }
                        ) {
                            GlisseVariant::ActiveTint(ACCENT_BRASS)
                        } else {
                            GlisseVariant::Ghost
                        };
                        if glisse_icon_button(
                            ui,
                            "compact_library_btn",
                            IconKind::Library,
                            Vec2::new(28.0, 28.0),
                            lib_var,
                        )
                        .on_hover_text("Pustaka & Playlist")
                        .clicked()
                        {
                            self.navigate_to(ActiveView::Library);
                        }
                        let prof_var = if self.view == ActiveView::Profile {
                            GlisseVariant::ActiveTint(ACCENT_BRASS)
                        } else {
                            GlisseVariant::Ghost
                        };
                        if glisse_icon_button(
                            ui,
                            "compact_profile_btn",
                            IconKind::Profile,
                            Vec2::new(28.0, 28.0),
                            prof_var,
                        )
                        .on_hover_text("Profil")
                        .clicked()
                        {
                            self.navigate_to(ActiveView::Profile);
                        }
                        let home_var = if self.view == ActiveView::Home {
                            GlisseVariant::ActiveTint(ACCENT_BRASS)
                        } else {
                            GlisseVariant::Ghost
                        };
                        if glisse_icon_button(
                            ui,
                            "home_btn",
                            IconKind::Home,
                            Vec2::new(28.0, 28.0),
                            home_var,
                        )
                        .on_hover_text("Beranda")
                        .clicked()
                        {
                            self.load_home(ctx.clone());
                        }
                    });
                });

                ui.add_space(8.0);

                // Search bar container
                Frame::new()
                    .fill(SURFACE_PANEL)
                    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 22)))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(12, 4))
                    .show(ui, |ui| {
                        let row_h = 26.0;
                        ui.allocate_ui_with_layout(
                            Vec2::new(ui.available_width(), row_h),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let buttons_w = if self.search_query.is_empty() {
                                    30.0
                                } else {
                                    60.0
                                };
                                let avail_w = (ui.available_width() - buttons_w).max(120.0);
                                let edit = egui::TextEdit::singleline(&mut self.search_query)
                                    .hint_text(
                                        RichText::new("Cari lagu atau video…").color(TEXT_DIMMED),
                                    )
                                    .frame(Frame::NONE)
                                    .margin(Margin::ZERO)
                                    .align(egui::Align2::LEFT_CENTER)
                                    .desired_width(avail_w)
                                    .text_color(TEXT_MAIN);
                                let resp = ui.add_sized(Vec2::new(avail_w, row_h), edit);
                                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                    self.trigger_search(ctx.clone());
                                }

                                if !self.search_query.is_empty()
                                    && glisse_icon_button(
                                        ui,
                                        "clear_search",
                                        IconKind::Clear,
                                        Vec2::new(26.0, 26.0),
                                        GlisseVariant::Ghost,
                                    )
                                    .on_hover_text("Hapus pencarian")
                                    .clicked()
                                {
                                    self.search_query.clear();
                                }

                                if glisse_icon_button(
                                    ui,
                                    "search_btn",
                                    IconKind::Search,
                                    Vec2::new(26.0, 26.0),
                                    GlisseVariant::Ghost,
                                )
                                .on_hover_text("Cari")
                                .clicked()
                                {
                                    self.trigger_search(ctx.clone());
                                }
                            },
                        );
                    });

                ui.add_space(8.0);

                // Unified Apple-style segmented Lagu / Video / Album / Artis capsule
                // (morphs into a contextual Back button on detail screens) + sticky Refresh button
                ui.horizontal(|ui| {
                    let in_detail = matches!(
                        self.view,
                        ActiveView::Collection { .. }
                            | ActiveView::Album { .. }
                            | ActiveView::Artist { .. }
                    );
                    let back_t = ui.ctx().animate_bool_with_time(
                        Id::unique("header_back_morph"),
                        in_detail,
                        0.20,
                    );
                    let back_ease = 1.0 - (1.0 - back_t).powi(3);

                    if in_detail {
                        let back_label = match self.nav_history.last().map(|n| &n.view) {
                            Some(ActiveView::Onboarding) => "Kembali",
                            Some(ActiveView::Home) | None => "Kembali ke Beranda",
                            Some(ActiveView::Search) => "Kembali ke Pencarian",
                            Some(ActiveView::Library) => "Kembali ke Pustaka",
                            Some(ActiveView::LikedTracks) => "Kembali ke Lagu Disukai",
                            Some(ActiveView::LocalPlaylist { .. }) => "Kembali ke Playlist",
                            Some(ActiveView::Lyrics) => "Kembali ke Lirik",
                            Some(ActiveView::Profile) => "Kembali ke Profil",
                            Some(ActiveView::Queue) => "Kembali ke Antrean",
                            Some(ActiveView::Settings) => "Kembali ke Pengaturan",
                            Some(ActiveView::Offline) => "Kembali ke Unduhan",
                            Some(ActiveView::Album { .. }) => "Kembali ke Album",
                            Some(ActiveView::Artist { .. }) => "Kembali ke Artis",
                            Some(ActiveView::Collection { .. }) => "Kembali ke Koleksi",
                        };
                        let back_w = back_label.chars().count() as f32 * 6.4 + 48.0;
                        let mut do_back = false;
                        ui.scope(|ui| {
                            ui.set_opacity(back_ease.max(0.05));
                            ui.add_space((1.0 - back_ease) * 8.0);
                            if glisse_icon_text_button(
                                ui,
                                "header_back_btn",
                                IconKind::Back,
                                back_label,
                                Vec2::new(back_w, 30.0),
                                GlisseVariant::Glass,
                            )
                            .on_hover_text("Kembali ke layar sebelumnya")
                            .clicked()
                            {
                                do_back = true;
                            }
                        });
                        if do_back {
                            self.go_back(&ctx);
                        }
                    } else {
                        ui.scope(|ui| {
                            ui.set_opacity((1.0 - back_ease).max(0.05));
                            Frame::new()
                                .fill(SURFACE_PANEL)
                                .stroke(Stroke::new(
                                    1.0,
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                                ))
                                .corner_radius(CornerRadius::same(15))
                                .inner_margin(Margin::same(3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 2.0;
                                        let pill_bg_idx = ui.painter().add(Shape::Noop);
                                        let st_tr = self.language.strings();
                                        let tabs = [
                                            (SearchTab::Tracks, "tab_tracks", st_tr.tab_songs, 54.0),
                                            (SearchTab::Videos, "tab_videos", st_tr.tab_videos, 56.0),
                                            (SearchTab::Albums, "tab_albums", st_tr.tab_albums, 58.0),
                                            (SearchTab::Artists, "tab_artists", st_tr.tab_artists, 54.0),
                                        ];
                                        let target_idx = tabs
                                            .iter()
                                            .position(|(t, _, _, _)| *t == self.search_tab)
                                            .unwrap_or(0) as f32;
                                        let tab_pos = ui.ctx().animate_value_with_time(
                                            Id::unique("search_tab_pill_anim"),
                                            target_idx,
                                            0.18,
                                        );

                                        let mut tab_rects = [Rect::NOTHING; 4];
                                        for (i, (tab, id_str, label, w)) in tabs.iter().enumerate()
                                        {
                                            let resp = glisse_tab_button(
                                                ui,
                                                id_str,
                                                label,
                                                Vec2::new(*w, 24.0),
                                                self.search_tab == *tab,
                                            );
                                            tab_rects[i] = resp.rect;
                                            if resp.clicked() && self.search_tab != *tab {
                                                self.search_tab = *tab;
                                                if !self.search_query.trim().is_empty() {
                                                    self.trigger_search(ctx.clone());
                                                } else {
                                                    self.load_home(ctx.clone());
                                                }
                                            }
                                        }

                                        let clamped =
                                            tab_pos.clamp(0.0, (tabs.len() - 1) as f32);
                                        let lo = (clamped.floor() as usize).min(tabs.len() - 1);
                                        let hi = (clamped.ceil() as usize).min(tabs.len() - 1);
                                        let frac = clamped - lo as f32;
                                        let r0 = tab_rects[lo];
                                        let r1 = tab_rects[hi];
                                        let pill_rect = Rect::from_min_max(
                                            Pos2::new(
                                                r0.left() + (r1.left() - r0.left()) * frac,
                                                r0.top(),
                                            ),
                                            Pos2::new(
                                                r0.right() + (r1.right() - r0.right()) * frac,
                                                r0.bottom(),
                                            ),
                                        );
                                        ui.painter().set(
                                            pill_bg_idx,
                                            Shape::rect_filled(
                                                pill_rect,
                                                CornerRadius::same(12),
                                                ACCENT_BRASS,
                                            ),
                                        );
                                    });
                                });
                        });
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if glisse_icon_button(
                            ui,
                            "refresh_header",
                            IconKind::Refresh,
                            Vec2::new(28.0, 28.0),
                            GlisseVariant::Ghost,
                        )
                        .on_hover_text("Muat ulang")
                        .clicked()
                        {
                            if matches!(
                                self.view,
                                ActiveView::Collection { .. }
                                    | ActiveView::Album { .. }
                                    | ActiveView::Artist { .. }
                            ) {
                                self.reload_detail(&ctx);
                            } else if self.view == ActiveView::Search
                                && !self.search_query.trim().is_empty()
                            {
                                self.trigger_search(ctx.clone());
                            } else {
                                self.load_home(ctx.clone());
                            }
                        }
                    });
                });
            });
        ui.painter()
            .set(bg_shape_idx, paint_floating_glass(inner.response.rect, 18, 238));
    }

    fn render_video_stage(&mut self, ui: &mut Ui, ease: f32, is_loading: bool) {
        self.render_video_stage_sized(ui, ease, is_loading, 242.0);
    }

    fn render_video_stage_sized(
        &mut self,
        ui: &mut Ui,
        ease: f32,
        is_loading: bool,
        max_h: f32,
    ) {
        if ease <= 0.005 {
            return;
        }
        let avail_w = ui.available_width();
        let full_h = (avail_w * 9.0 / 16.0).min(max_h);
        // Match container width strictly to 16:9 height so there are never black pillarboxes
        // or detached 720p / PiP / Fullscreen overlays floating in empty space.
        let w = (full_h * 16.0 / 9.0).min(avail_w);
        let stage_h = (full_h * ease).max(1.0);
        let (stage_rect, stage_resp) =
            ui.allocate_exact_size(Vec2::new(w, stage_h), Sense::click());

        let painter = ui.painter_at(stage_rect);
        let stage_r = CornerRadius::same(12);
        let bg_a = (235.0 * ease).round() as u8;
        painter.rect_filled(stage_rect, stage_r, Color32::from_rgba_unmultiplied(8, 8, 12, bg_a));

        let img_tint = Color32::from_rgba_unmultiplied(255, 255, 255, (255.0 * ease).round() as u8);
        let has_frame = self.video_tex.is_some();
        if let Some(tex) = &self.video_tex {
            let tex_size = tex.size_vec2();
            if tex_size.x > 0.0 && tex_size.y > 0.0 {
                // Keep 16:9 proportions un-squished while the clipped stage smoothly expands/collapses
                let full_rect = Rect::from_center_size(stage_rect.center(), Vec2::new(w, full_h));
                let scale = (full_rect.width() / tex_size.x).min(full_rect.height() / tex_size.y);
                let draw_size = tex_size * scale;
                let draw_rect = Rect::from_center_size(stage_rect.center(), draw_size);
                paint_rounded_image_tinted(&painter, draw_rect, tex.id(), 12, img_tint);
            }
        }
        let skel_want = is_loading || !has_frame;
        let skel_t = ui.ctx().animate_bool_with_time(
            egui::Id::unique("inline_video_skel"),
            skel_want,
            if skel_want { 0.16 } else { 0.22 },
        );
        if skel_t > 0.01 && ease > 0.35 {
            paint_video_skeleton(
                &painter,
                ui.ctx(),
                stage_rect,
                12,
                skel_t * ease,
                has_frame,
                ease > 0.65,
            );
        }
        painter.rect_stroke(
            stage_rect,
            stage_r,
            Stroke::new(
                1.0,
                Color32::from_rgba_unmultiplied(255, 255, 255, (30.0 * ease).round() as u8),
            ),
            StrokeKind::Inside,
        );

        let mut chosen_quality: Option<VideoQualityPref> = None;

        // Right-click context menu on video stage for PiP, Fullscreen & video quality
        stage_resp.context_menu(|ui| {
            if ui.button("Layar penuh").clicked() {
                self.fullscreen_open = true;
                self.pip_open = false;
                self.fs_last_pointer_move = Instant::now();
                ui.close();
            }
            if ui.button("Picture in Picture").clicked() {
                self.pip_open = true;
                self.fullscreen_open = false;
                ui.close();
            }
            ui.menu_button("Kualitas Video", |ui| {
                for pref in VideoQualityPref::ALL {
                    if ui
                        .selectable_label(self.video_quality == pref, pref.label())
                        .clicked()
                    {
                        chosen_quality = Some(pref);
                        ui.close();
                    }
                }
            });
        });

        // Floating Glisse overlays (visible once stage is mostly open)
        if ease > 0.65 {
            let active_res = self
                .video_tex
                .as_ref()
                .map(|t| t.size_vec2().y.round() as u32)
                .filter(|&h| h > 0);
            let badge_text = match (self.video_quality, active_res) {
                (VideoQualityPref::Auto, Some(h)) => format!("Auto · {h}p"),
                (VideoQualityPref::Auto, None) => "Auto".to_string(),
                (pref, _) => pref.label().to_string(),
            };
            let badge_rect = Rect::from_min_size(
                Pos2::new(stage_rect.left() + 10.0, stage_rect.top() + 8.0),
                Vec2::new(116.0, 26.0),
            );
            let mut badge_child = ui.new_child(egui::UiBuilder::new().max_rect(badge_rect));
            badge_child.visuals_mut().widgets.inactive.weak_bg_fill =
                Color32::from_rgba_unmultiplied(24, 24, 32, 195);
            badge_child.visuals_mut().widgets.hovered.weak_bg_fill =
                Color32::from_rgba_unmultiplied(34, 34, 43, 225);
            badge_child.visuals_mut().widgets.active.weak_bg_fill =
                Color32::from_rgba_unmultiplied(44, 44, 54, 235);
            badge_child.menu_button(
                RichText::new(badge_text).size(11.0).color(TEXT_MAIN),
                |ui| {
                    for pref in VideoQualityPref::ALL {
                        if ui
                            .selectable_label(self.video_quality == pref, pref.label())
                            .clicked()
                        {
                            chosen_quality = Some(pref);
                            ui.close();
                        }
                    }
                },
            );

            let pip_rect = Rect::from_min_size(
                Pos2::new(stage_rect.right() - 80.0, stage_rect.top() + 8.0),
                Vec2::new(32.0, 32.0),
            );
            let mut pip_child = ui.new_child(egui::UiBuilder::new().max_rect(pip_rect));
            let pip_variant = if self.pip_open {
                GlisseVariant::ActiveTint(ACCENT_BRASS)
            } else {
                GlisseVariant::Glass
            };
            if glisse_icon_button(
                &mut pip_child,
                "stage_pip_btn",
                IconKind::Pip,
                Vec2::new(32.0, 32.0),
                pip_variant,
            )
            .on_hover_text("Picture in Picture")
            .clicked()
            {
                self.pip_open = !self.pip_open;
            }

            let fs_rect = Rect::from_min_size(
                Pos2::new(stage_rect.right() - 42.0, stage_rect.top() + 8.0),
                Vec2::new(32.0, 32.0),
            );
            let mut fs_child = ui.new_child(egui::UiBuilder::new().max_rect(fs_rect));
            if glisse_icon_button(
                &mut fs_child,
                "stage_fs_btn",
                IconKind::Fullscreen,
                Vec2::new(32.0, 32.0),
                GlisseVariant::Glass,
            )
            .on_hover_text("Layar penuh")
            .clicked()
            {
                self.fullscreen_open = true;
                self.pip_open = false;
                self.fs_last_pointer_move = Instant::now();
            }
        }

        if let Some(new_pref) = chosen_quality {
            if new_pref != self.video_quality {
                self.video_quality = new_pref;
                self.save_prefs();
                self.sync_auto_advance();
                if self.current_track().is_some() && self.want_video {
                    let snap = self.media.snapshot();
                    self.start_current_track(snap.position_secs, snap.playing, ui.ctx().clone());
                }
            }
        }
    }

    fn render_pip_viewport(&mut self, ctx: &egui::Context, snap: &MediaSnapshot) {
        if !self.pip_open || !self.want_video {
            return;
        }

        let pip_id = ViewportId::from_hash_of("nada_pip_viewport");
        let title = self
            .current_track()
            .map(|t| format!("Nada PiP — {}", t.name))
            .unwrap_or_else(|| "Nada PiP".to_string());

        let builder = ViewportBuilder::default()
            .with_title(title)
            .with_inner_size([360.0, 202.5])
            .with_min_inner_size([240.0, 135.0])
            .with_always_on_top();

        let tex_opt = self.video_tex.clone();
        let is_playing = snap.playing;
        let is_loading = snap.loading;
        let close_pip = Arc::new(AtomicBool::new(false));
        let open_fs = Arc::new(AtomicBool::new(false));
        let toggle_play = Arc::new(AtomicBool::new(false));
        let close_cl = close_pip.clone();
        let open_fs_cl = open_fs.clone();
        let toggle_cl = toggle_play.clone();

        ctx.show_viewport_immediate(pip_id, builder, |ui, _class| {
            let pip_ctx = ui.ctx().clone();
            if pip_ctx.input(|i| i.viewport().close_requested()) {
                close_cl.store(true, Ordering::Release);
            }

            egui::CentralPanel::default()
                .frame(Frame::new().fill(Color32::BLACK))
                .show(ui, |ui| {
                    let rect = ui.max_rect();
                    let video_resp = ui.allocate_rect(rect, Sense::click());
                    let painter = ui.painter_at(rect);

                    if let Some(tex) = &tex_opt {
                        let ts = tex.size_vec2();
                        if ts.x > 0.0 && ts.y > 0.0 {
                            let scale = (rect.width() / ts.x).min(rect.height() / ts.y);
                            let dst = Rect::from_center_size(rect.center(), ts * scale);
                            painter.image(
                                tex.id(),
                                dst,
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                    }
                    let pip_skel_want = is_loading || tex_opt.is_none();
                    let pip_skel_t = pip_ctx.animate_bool_with_time(
                        egui::Id::unique("pip_video_skel"),
                        pip_skel_want,
                        if pip_skel_want { 0.16 } else { 0.22 },
                    );
                    if pip_skel_t > 0.01 {
                        paint_video_skeleton(
                            &painter,
                            &pip_ctx,
                            rect,
                            0,
                            pip_skel_t,
                            tex_opt.is_some(),
                            false,
                        );
                    }

                    let hud_hovered = ui.rect_contains_pointer(rect);
                    let pill_hit = Rect::from_center_size(
                        Pos2::new(rect.center().x, rect.bottom() - 32.0),
                        Vec2::new(140.0, 52.0),
                    );
                    let pointer_in_pill =
                        pip_ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| pill_hit.contains(p));
                    if video_resp.double_clicked() && !pointer_in_pill {
                        open_fs_cl.store(true, Ordering::Release);
                    } else if video_resp.clicked() && !pointer_in_pill {
                        toggle_cl.store(true, Ordering::Release);
                    }

                    let hud_want_visible = hud_hovered || !is_playing;
                    let hud_t = pip_ctx.animate_bool_with_time(
                        egui::Id::unique("pip_hud_vis"),
                        hud_want_visible,
                        if hud_want_visible { 0.16 } else { 0.24 },
                    );
                    if hud_t > 0.0 && hud_t < 1.0 {
                        pip_ctx.request_repaint();
                    }

                    // Overlay PiP controls in a centered floating pill with Play/Pause at the center
                    if hud_t > 0.01 {
                        let hud_ease = 1.0 - (1.0 - hud_t).powi(3);
                        let slide_y = (1.0 - hud_ease) * 8.0;
                        let ctrl_rect = Rect::from_center_size(
                            Pos2::new(rect.center().x, rect.bottom() - 32.0 + slide_y),
                            Vec2::new(132.0, 48.0),
                        );

                        painter.rect_filled(
                            ctrl_rect.translate(Vec2::new(0.0, 4.0)).expand(1.5),
                            CornerRadius::same(24),
                            Color32::from_rgba_unmultiplied(0, 0, 0, (72.0 * hud_ease) as u8),
                        );
                        painter.rect_filled(
                            ctrl_rect,
                            CornerRadius::same(24),
                            Color32::from_rgba_unmultiplied(18, 18, 23, (206.0 * hud_ease) as u8),
                        );
                        painter.rect_stroke(
                            ctrl_rect,
                            CornerRadius::same(24),
                            Stroke::new(
                                1.0,
                                Color32::from_rgba_unmultiplied(255, 255, 255, (38.0 * hud_ease) as u8),
                            ),
                            StrokeKind::Inside,
                        );

                        let inner_rect = ctrl_rect.shrink2(Vec2::new(10.0, 5.0));
                        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner_rect));
                        child.set_opacity(hud_ease);
                        child.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if glisse_icon_button(
                                ui,
                                "pip_fullscreen_btn",
                                IconKind::Fullscreen,
                                Vec2::new(32.0, 32.0),
                                GlisseVariant::Glass,
                            )
                            .on_hover_text("Layar penuh")
                            .clicked()
                            {
                                open_fs_cl.store(true, Ordering::Release);
                            }

                            let icon = if is_playing {
                                IconKind::Pause
                            } else {
                                IconKind::Play
                            };
                            if glisse_icon_button(
                                ui,
                                "pip_play_toggle",
                                icon,
                                Vec2::new(36.0, 36.0),
                                GlisseVariant::Filled(ACCENT_BRASS),
                            )
                            .on_hover_text("Play / Pause")
                            .clicked()
                            {
                                toggle_cl.store(true, Ordering::Release);
                            }

                            if glisse_icon_button(
                                ui,
                                "pip_exit_btn",
                                IconKind::Clear,
                                Vec2::new(32.0, 32.0),
                                GlisseVariant::Glass,
                            )
                            .on_hover_text("Tutup PiP")
                            .clicked()
                            {
                                close_cl.store(true, Ordering::Release);
                            }
                        });
                    }
                });
        });

        if toggle_play.load(Ordering::Acquire) {
            self.toggle_play(snap, ctx);
        }
        if open_fs.load(Ordering::Acquire) {
            self.pip_open = false;
            self.fullscreen_open = true;
            self.fs_last_pointer_move = Instant::now();
        } else if close_pip.load(Ordering::Acquire) {
            self.pip_open = false;
        }
    }

    fn render_fullscreen_viewport(&mut self, ctx: &egui::Context, snap: &MediaSnapshot) {
        if !self.fullscreen_open || !self.want_video {
            return;
        }

        let fs_id = ViewportId::from_hash_of("nada_fullscreen_viewport");
        let track_info = self
            .current_track()
            .map(|t| (t.name.clone(), t.artist.clone()));
        let title = track_info
            .as_ref()
            .map(|(n, _)| format!("Nada — {n}"))
            .unwrap_or_else(|| "Nada".to_string());

        let builder = ViewportBuilder::default()
            .with_title(title)
            .with_fullscreen(true)
            .with_decorations(false);

        let tex_opt = self.video_tex.clone();
        let is_playing = snap.playing;
        let is_loading = snap.loading;
        let dur = self.effective_duration(snap);
        let cur = self.seeking_val.unwrap_or(snap.position_secs).clamp(0.0, dur.max(0.0));
        let is_seeking = self.seeking_val.is_some();
        let cur_volume = self.volume;
        let is_shuffle = self.shuffle;
        let cur_repeat = self.repeat;
        let cur_quality = self.video_quality;
        let active_res = self
            .video_tex
            .as_ref()
            .map(|t| t.size_vec2().y.round() as u32)
            .filter(|&h| h > 0);
        let quality_label = match (cur_quality, active_res) {
            (VideoQualityPref::Auto, Some(h)) => format!("Auto · {h}p"),
            (VideoQualityPref::Auto, None) => "Auto".to_string(),
            (pref, _) => pref.label().to_string(),
        };
        let prev_pointer_pos = self.fs_last_pointer_pos;
        let since_move = self.fs_last_pointer_move.elapsed();
        let prev_quality_menu_open = self.fs_quality_menu_open;

        let exit_fs = Arc::new(AtomicBool::new(false));
        let open_pip = Arc::new(AtomicBool::new(false));
        let toggle_play = Arc::new(AtomicBool::new(false));
        let prev_req = Arc::new(AtomicBool::new(false));
        let next_req = Arc::new(AtomicBool::new(false));
        let toggle_shuffle = Arc::new(AtomicBool::new(false));
        let toggle_repeat = Arc::new(AtomicBool::new(false));
        let toggle_mute = Arc::new(AtomicBool::new(false));
        let moved_now = Arc::new(AtomicBool::new(false));
        let quality_menu_open_now = Arc::new(AtomicBool::new(false));
        let seek_delta = Arc::new(std::sync::atomic::AtomicI32::new(0));
        let latest_pointer_pos = Arc::new(Mutex::new(None::<Pos2>));
        let pending_seek_val = Arc::new(Mutex::new(None::<f64>));
        let commit_seek = Arc::new(Mutex::new(None::<f64>));
        let clear_seeking = Arc::new(AtomicBool::new(false));
        let new_volume = Arc::new(Mutex::new(None::<f32>));
        let chosen_quality = Arc::new(Mutex::new(None::<VideoQualityPref>));

        let exit_cl = exit_fs.clone();
        let open_pip_cl = open_pip.clone();
        let toggle_cl = toggle_play.clone();
        let prev_cl = prev_req.clone();
        let next_cl = next_req.clone();
        let shuf_cl = toggle_shuffle.clone();
        let rep_cl = toggle_repeat.clone();
        let mute_cl = toggle_mute.clone();
        let moved_cl = moved_now.clone();
        let qmenu_cl = quality_menu_open_now.clone();
        let seek_delta_cl = seek_delta.clone();
        let ptr_pos_cl = latest_pointer_pos.clone();
        let pending_cl = pending_seek_val.clone();
        let commit_cl = commit_seek.clone();
        let clear_cl = clear_seeking.clone();
        let vol_cl = new_volume.clone();
        let qual_cl = chosen_quality.clone();

        ctx.show_viewport_immediate(fs_id, builder, |ui, _class| {
            let fs_ctx = ui.ctx().clone();
            fs_ctx.input(|i| {
                if i.viewport().close_requested()
                    || i.key_pressed(Key::Escape)
                    || i.key_pressed(Key::F)
                {
                    exit_cl.store(true, Ordering::Release);
                }
                if i.key_pressed(Key::Space) {
                    toggle_cl.store(true, Ordering::Release);
                }
                if i.key_pressed(Key::ArrowRight) {
                    seek_delta_cl.store(5, Ordering::Release);
                }
                if i.key_pressed(Key::ArrowLeft) {
                    seek_delta_cl.store(-5, Ordering::Release);
                }
                if i.key_pressed(Key::M) {
                    mute_cl.store(true, Ordering::Release);
                }
            });

            let cur_pointer_pos = fs_ctx.input(|i| i.pointer.hover_pos());
            let pointer_down = fs_ctx.input(|i| i.pointer.any_down());
            let pointer_moved = match (cur_pointer_pos, prev_pointer_pos) {
                (Some(a), Some(b)) => a.distance(b) > 1.5,
                (Some(_), None) => true,
                _ => false,
            };
            if let Ok(mut guard) = ptr_pos_cl.lock() {
                *guard = cur_pointer_pos;
            }
            if pointer_moved || pointer_down {
                moved_cl.store(true, Ordering::Release);
            }

            egui::CentralPanel::default()
                .frame(Frame::new().fill(Color32::BLACK))
                .show(ui, |ui| {
                    let rect = ui.max_rect();
                    let video_resp = ui.allocate_rect(rect, Sense::click());
                    let painter = ui.painter_at(rect);

                    if let Some(tex) = &tex_opt {
                        let ts = tex.size_vec2();
                        if ts.x > 0.0 && ts.y > 0.0 {
                            let scale = (rect.width() / ts.x).min(rect.height() / ts.y);
                            let dst = Rect::from_center_size(rect.center(), ts * scale);
                            painter.image(
                                tex.id(),
                                dst,
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
                            );
                        }
                    }
                    let fs_skel_want = is_loading || tex_opt.is_none();
                    let fs_skel_t = fs_ctx.animate_bool_with_time(
                        egui::Id::unique("fs_video_skel"),
                        fs_skel_want,
                        if fs_skel_want { 0.16 } else { 0.22 },
                    );
                    if fs_skel_t > 0.01 {
                        paint_video_skeleton(
                            &painter,
                            &fs_ctx,
                            rect,
                            0,
                            fs_skel_t,
                            tex_opt.is_some(),
                            true,
                        );
                    }

                    // Right-click context menu on fullscreen video
                    video_resp.context_menu(|ui| {
                        if ui.button("Picture in Picture").clicked() {
                            open_pip_cl.store(true, Ordering::Release);
                            ui.close();
                        }
                        if ui.button("Keluar layar penuh").clicked() {
                            exit_cl.store(true, Ordering::Release);
                            ui.close();
                        }
                        ui.menu_button("Kualitas Video", |ui| {
                            for pref in VideoQualityPref::ALL {
                                if ui
                                    .selectable_label(cur_quality == pref, pref.label())
                                    .clicked()
                                {
                                    if let Ok(mut g) = qual_cl.lock() {
                                        *g = Some(pref);
                                    }
                                    ui.close();
                                }
                            }
                        });
                    });

                    let bar_w = (rect.width() - 64.0).clamp(520.0, 820.0);
                    let bar_h = 86.0;
                    let base_center = Pos2::new(rect.center().x, rect.bottom() - 58.0);
                    let hit_rect =
                        Rect::from_center_size(base_center, Vec2::new(bar_w + 24.0, bar_h + 24.0));
                    let pointer_in_hud = cur_pointer_pos.is_some_and(|p| hit_rect.contains(p));

                    if video_resp.double_clicked() && !pointer_in_hud {
                        exit_cl.store(true, Ordering::Release);
                    } else if video_resp.clicked() && !pointer_in_hud && !prev_quality_menu_open {
                        toggle_cl.store(true, Ordering::Release);
                    }

                    let hud_want_visible = !is_playing
                        || is_loading
                        || is_seeking
                        || pointer_in_hud
                        || prev_quality_menu_open
                        || pointer_moved
                        || pointer_down
                        || since_move < Duration::from_millis(2600);

                    let anim_dur = if hud_want_visible { 0.18 } else { 0.28 };
                    let hud_t = fs_ctx.animate_bool_with_time(
                        egui::Id::unique("fs_hud_vis"),
                        hud_want_visible,
                        anim_dur,
                    );
                    if hud_t > 0.0 && hud_t < 1.0 {
                        fs_ctx.request_repaint();
                    } else if hud_want_visible && is_playing && !pointer_in_hud {
                        let rem = Duration::from_millis(2600).saturating_sub(since_move);
                        if rem.is_zero() {
                            fs_ctx.request_repaint();
                        } else {
                            fs_ctx.request_repaint_after(rem);
                        }
                    }

                    if hud_t > 0.01 {
                        let hud_ease = 1.0 - (1.0 - hud_t).powi(3);
                        let slide_y = (1.0 - hud_ease) * 14.0;

                        // Subtle bottom scrim for vibrancy without a hard edge
                        let scrim_rect = Rect::from_min_max(
                            Pos2::new(rect.left(), (rect.bottom() - 150.0).max(rect.top())),
                            rect.max,
                        );
                        let mut scrim_mesh = egui::Mesh::default();
                        let scrim_bot =
                            Color32::from_rgba_unmultiplied(0, 0, 0, (135.0 * hud_ease) as u8);
                        scrim_mesh.colored_vertex(scrim_rect.left_top(), Color32::TRANSPARENT);
                        scrim_mesh.colored_vertex(scrim_rect.right_top(), Color32::TRANSPARENT);
                        scrim_mesh.colored_vertex(scrim_rect.right_bottom(), scrim_bot);
                        scrim_mesh.colored_vertex(scrim_rect.left_bottom(), scrim_bot);
                        scrim_mesh.add_triangle(0, 1, 2);
                        scrim_mesh.add_triangle(0, 2, 3);
                        painter.add(Shape::mesh(scrim_mesh));

                        let ctrl_rect = Rect::from_center_size(
                            Pos2::new(rect.center().x, rect.bottom() - 58.0 + slide_y),
                            Vec2::new(bar_w, bar_h),
                        );

                        // Soft drop shadow + translucent obsidian glass capsule + specular top rim
                        painter.rect_filled(
                            ctrl_rect.translate(Vec2::new(0.0, 8.0)).expand(2.0),
                            CornerRadius::same(24),
                            Color32::from_rgba_unmultiplied(0, 0, 0, (70.0 * hud_ease) as u8),
                        );
                        painter.rect_filled(
                            ctrl_rect,
                            CornerRadius::same(22),
                            Color32::from_rgba_unmultiplied(18, 18, 23, (214.0 * hud_ease) as u8),
                        );
                        painter.rect_stroke(
                            ctrl_rect,
                            CornerRadius::same(22),
                            Stroke::new(
                                1.0,
                                Color32::from_rgba_unmultiplied(255, 255, 255, (40.0 * hud_ease) as u8),
                            ),
                            StrokeKind::Inside,
                        );
                        painter.line_segment(
                            [
                                Pos2::new(ctrl_rect.left() + 20.0, ctrl_rect.top() + 1.0),
                                Pos2::new(ctrl_rect.right() - 20.0, ctrl_rect.top() + 1.0),
                            ],
                            Stroke::new(
                                1.0,
                                Color32::from_rgba_unmultiplied(255, 255, 255, (36.0 * hud_ease) as u8),
                            ),
                        );

                        let inner_rect = ctrl_rect.shrink2(Vec2::new(16.0, 10.0));
                        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner_rect));
                        child.set_opacity(hud_ease);
                        child.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;

                            // Row 1: Full-width scrubber
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.add_sized(
                                    Vec2::new(40.0, 18.0),
                                    egui::Label::new(
                                        RichText::new(format_time(cur))
                                            .monospace()
                                            .size(11.0)
                                            .color(TEXT_MAIN),
                                    ),
                                );

                                let slider_w = (ui.available_width() - 48.0).max(120.0);
                                let mut slider_pos = cur;
                                let max_r = if dur > 0.5 { dur } else { 1.0 };
                                let s_resp = studio_slider(
                                    ui,
                                    "fs_progress_slider",
                                    &mut slider_pos,
                                    0.0..=max_r,
                                    slider_w,
                                    ACCENT_BRASS,
                                );
                                if s_resp.dragged() || s_resp.changed() {
                                    if let Ok(mut guard) = pending_cl.lock() {
                                        *guard = Some(slider_pos);
                                    }
                                }
                                if s_resp.drag_stopped()
                                    || (s_resp.changed() && !ui.input(|i| i.pointer.any_down()))
                                {
                                    clear_cl.store(true, Ordering::Release);
                                    if let Ok(mut guard) = commit_cl.lock() {
                                        *guard = Some(slider_pos);
                                    }
                                }

                                ui.add_sized(
                                    Vec2::new(40.0, 18.0),
                                    egui::Label::new(
                                        RichText::new(format_time(dur))
                                            .monospace()
                                            .size(11.0)
                                            .color(TEXT_DIMMED),
                                    ),
                                );
                            });

                            // Row 2: 3-zone Transport & Utilities (Info | Shuffle·Prev·Play·Next·Repeat | Vol + Quality + PiP + Exit)
                            let row_rect = Rect::from_min_size(
                                ui.cursor().min,
                                Vec2::new(inner_rect.width(), 38.0),
                            );
                            let _ = ui.allocate_rect(row_rect, Sense::hover());

                            let center_w = 184.0;
                            let side_w = ((row_rect.width() - center_w) * 0.5 - 10.0).max(100.0);

                            // Left: Track title & artist
                            let left_rect = Rect::from_min_size(
                                row_rect.min,
                                Vec2::new(side_w, row_rect.height()),
                            );
                            let mut left_ui =
                                ui.new_child(egui::UiBuilder::new().max_rect(left_rect));
                            left_ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                if let Some((name, artist)) = &track_info {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(name)
                                                .strong()
                                                .size(12.5)
                                                .color(TEXT_MAIN),
                                        )
                                        .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(artist)
                                                .size(11.0)
                                                .color(TEXT_DIMMED),
                                        )
                                        .truncate(),
                                    );
                                }
                            });

                            // Center: Shuffle · Prev · Play/Pause · Next · Repeat
                            let center_rect = Rect::from_center_size(
                                row_rect.center(),
                                Vec2::new(center_w, row_rect.height()),
                            );
                            let mut center_ui =
                                ui.new_child(egui::UiBuilder::new().max_rect(center_rect));
                            center_ui.horizontal_centered(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let shuf_var = if is_shuffle {
                                    GlisseVariant::ActiveTint(ACCENT_BRASS)
                                } else {
                                    GlisseVariant::Ghost
                                };
                                let shuf_tip = if is_shuffle {
                                    "Acak: Aktif"
                                } else {
                                    "Acak: Mati"
                                };
                                if glisse_icon_button(
                                    ui,
                                    "fs_shuf_btn",
                                    IconKind::Shuffle,
                                    Vec2::new(30.0, 30.0),
                                    shuf_var,
                                )
                                .on_hover_text(shuf_tip)
                                .clicked()
                                {
                                    shuf_cl.store(true, Ordering::Release);
                                }

                                if glisse_icon_button(
                                    ui,
                                    "fs_prev_btn",
                                    IconKind::Prev,
                                    Vec2::new(30.0, 30.0),
                                    GlisseVariant::Ghost,
                                )
                                .on_hover_text("Sebelumnya")
                                .clicked()
                                {
                                    prev_cl.store(true, Ordering::Release);
                                }

                                let play_icon = if is_loading {
                                    IconKind::Loading
                                } else if is_playing {
                                    IconKind::Pause
                                } else {
                                    IconKind::Play
                                };
                                if glisse_icon_button(
                                    ui,
                                    "fs_play_toggle",
                                    play_icon,
                                    Vec2::new(36.0, 36.0),
                                    GlisseVariant::Filled(ACCENT_BRASS),
                                )
                                .on_hover_text("Play / Pause (Space)")
                                .clicked()
                                {
                                    toggle_cl.store(true, Ordering::Release);
                                }

                                if glisse_icon_button(
                                    ui,
                                    "fs_next_btn",
                                    IconKind::Next,
                                    Vec2::new(30.0, 30.0),
                                    GlisseVariant::Ghost,
                                )
                                .on_hover_text("Berikutnya")
                                .clicked()
                                {
                                    next_cl.store(true, Ordering::Release);
                                }

                                let (rep_icon, rep_var, rep_tip) = match cur_repeat {
                                    RepeatMode::Off => (
                                        IconKind::Repeat,
                                        GlisseVariant::Ghost,
                                        "Ulangi: Mati",
                                    ),
                                    RepeatMode::All => (
                                        IconKind::Repeat,
                                        GlisseVariant::ActiveTint(ACCENT_BRASS),
                                        "Ulangi: Semua",
                                    ),
                                    RepeatMode::One => (
                                        IconKind::RepeatOne,
                                        GlisseVariant::ActiveTint(ACCENT_BRASS),
                                        "Ulangi: Satu lagu",
                                    ),
                                };
                                if glisse_icon_button(
                                    ui,
                                    "fs_rep_btn",
                                    rep_icon,
                                    Vec2::new(30.0, 30.0),
                                    rep_var,
                                )
                                .on_hover_text(rep_tip)
                                .clicked()
                                {
                                    rep_cl.store(true, Ordering::Release);
                                }
                            });

                            // Right: Exit Fullscreen, PiP, Quality selector, Volume
                            let right_rect = Rect::from_min_max(
                                Pos2::new(row_rect.right() - side_w, row_rect.top()),
                                row_rect.right_bottom(),
                            );
                            let mut right_ui =
                                ui.new_child(egui::UiBuilder::new().max_rect(right_rect));
                            right_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;

                                if glisse_icon_button(
                                    ui,
                                    "fs_exit_btn",
                                    IconKind::ExitFullscreen,
                                    Vec2::new(30.0, 30.0),
                                    GlisseVariant::Glass,
                                )
                                .on_hover_text("Keluar layar penuh (Esc / F)")
                                .clicked()
                                {
                                    exit_cl.store(true, Ordering::Release);
                                }

                                if glisse_icon_button(
                                    ui,
                                    "fs_pip_btn",
                                    IconKind::Pip,
                                    Vec2::new(30.0, 30.0),
                                    GlisseVariant::Glass,
                                )
                                .on_hover_text("Picture in Picture")
                                .clicked()
                                {
                                    open_pip_cl.store(true, Ordering::Release);
                                }

                                ui.visuals_mut().widgets.inactive.weak_bg_fill =
                                    Color32::from_rgba_unmultiplied(32, 32, 42, 210);
                                ui.visuals_mut().widgets.hovered.weak_bg_fill =
                                    Color32::from_rgba_unmultiplied(46, 46, 58, 235);
                                ui.visuals_mut().widgets.active.weak_bg_fill =
                                    Color32::from_rgba_unmultiplied(56, 56, 70, 245);
                                ui.menu_button(
                                    RichText::new(&quality_label).size(11.0).color(TEXT_MAIN),
                                    |ui| {
                                        qmenu_cl.store(true, Ordering::Release);
                                        for pref in VideoQualityPref::ALL {
                                            if ui
                                                .selectable_label(cur_quality == pref, pref.label())
                                                .clicked()
                                            {
                                                if let Ok(mut g) = qual_cl.lock() {
                                                    *g = Some(pref);
                                                }
                                                ui.close();
                                            }
                                        }
                                    },
                                );

                                if bar_w >= 540.0 {
                                    let mut vol_f64 = cur_volume as f64;
                                    if studio_slider(
                                        ui,
                                        "fs_volume_slider",
                                        &mut vol_f64,
                                        0.0..=1.0,
                                        56.0,
                                        ACCENT_BRASS,
                                    )
                                    .changed()
                                    {
                                        if let Ok(mut g) = vol_cl.lock() {
                                            *g = Some(vol_f64 as f32);
                                        }
                                    }

                                    let vol_icon = if cur_volume <= 0.001 {
                                        IconKind::VolumeMuted
                                    } else {
                                        IconKind::Volume
                                    };
                                    if glisse_icon_button(
                                        ui,
                                        "fs_mute_btn",
                                        vol_icon,
                                        Vec2::new(28.0, 28.0),
                                        GlisseVariant::Ghost,
                                    )
                                    .on_hover_text("Mute / Unmute (M)")
                                    .clicked()
                                    {
                                        mute_cl.store(true, Ordering::Release);
                                    }
                                }
                            });
                        });
                    }
                });
        });

        if let Ok(guard) = latest_pointer_pos.lock() {
            self.fs_last_pointer_pos = *guard;
        }
        if moved_now.load(Ordering::Acquire) {
            self.fs_last_pointer_move = Instant::now();
        }
        self.fs_quality_menu_open = quality_menu_open_now.load(Ordering::Acquire);

        if toggle_play.load(Ordering::Acquire) {
            self.toggle_play(snap, ctx);
        }
        if prev_req.load(Ordering::Acquire) {
            self.prev_track(snap, ctx);
        }
        if next_req.load(Ordering::Acquire) {
            self.next_track(false, ctx);
        }
        if toggle_shuffle.load(Ordering::Acquire) {
            self.toggle_shuffle();
        }
        if toggle_repeat.load(Ordering::Acquire) {
            self.toggle_repeat();
        }
        if toggle_mute.load(Ordering::Acquire) {
            if self.volume > 0.001 {
                self.fs_pre_mute_volume = self.volume;
                self.volume = 0.0;
            } else {
                self.volume = if self.fs_pre_mute_volume > 0.05 {
                    self.fs_pre_mute_volume
                } else {
                    0.8
                };
            }
            self.media.set_volume(self.volume);
            self.prefs_dirty_at = Some(Instant::now() + Duration::from_millis(250));
        }
        if let Ok(guard) = new_volume.lock() {
            if let Some(v) = *guard {
                self.volume = v;
                if v > 0.01 {
                    self.fs_pre_mute_volume = v;
                }
                self.media.set_volume(self.volume);
                self.prefs_dirty_at = Some(Instant::now() + Duration::from_millis(250));
            }
        }
        let delta = seek_delta.load(Ordering::Acquire);
        if delta != 0 {
            let target = (snap.position_secs + delta as f64).clamp(0.0, dur.max(0.0));
            self.media.seek(target);
        }
        if clear_seeking.load(Ordering::Acquire) {
            self.seeking_val = None;
        } else if let Ok(guard) = pending_seek_val.lock() {
            if let Some(v) = *guard {
                self.seeking_val = Some(v);
            }
        }
        if let Ok(guard) = commit_seek.lock() {
            if let Some(target) = *guard {
                self.media.seek(target);
            }
        }
        if let Ok(guard) = chosen_quality.lock() {
            if let Some(new_pref) = *guard {
                if new_pref != self.video_quality {
                    self.video_quality = new_pref;
                    self.save_prefs();
                    self.sync_auto_advance();
                    if self.current_track().is_some() && self.want_video {
                        let cur_snap = self.media.snapshot();
                        self.start_current_track(
                            cur_snap.position_secs,
                            cur_snap.playing,
                            ctx.clone(),
                        );
                    }
                }
            }
        }
        if open_pip.load(Ordering::Acquire) {
            self.fullscreen_open = false;
            self.pip_open = true;
        } else if exit_fs.load(Ordering::Acquire) {
            self.fullscreen_open = false;
        }
    }

    fn render_player_dock(&mut self, ui: &mut Ui, snap: &MediaSnapshot, video_ease: f32) {
        let ctx = ui.ctx().clone();
        let dur = self.effective_duration(snap);
        let cur = self.seeking_val.unwrap_or(snap.position_secs).clamp(0.0, dur.max(0.0));

        // Reserve background layer index so the Liquid Glass card paints cleanly behind
        // the controls with fully transparent outer margins showing scrolled content behind.
        let bg_shape_idx = ui.painter().add(Shape::Noop);
        let inner = Frame::new()
            .fill(Color32::TRANSPARENT)
            .corner_radius(CornerRadius::same(18))
            .inner_margin(Margin::symmetric(14, 11))
            .show(ui, |ui| {
                // Row 1: Progress bar
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format_time(cur))
                            .monospace()
                            .size(11.0)
                            .color(TEXT_DIMMED),
                    );
                    let slider_w = (ui.available_width() - 46.0).max(80.0);
                    let mut slider_pos = cur;
                    let max_r = if dur > 0.5 { dur } else { 1.0 };
                    let s_resp = studio_slider(
                        ui,
                        "progress_slider",
                        &mut slider_pos,
                        0.0..=max_r,
                        slider_w,
                        ACCENT_BRASS,
                    );
                    if s_resp.dragged() || s_resp.changed() {
                        self.seeking_val = Some(slider_pos);
                    }
                    if s_resp.drag_stopped()
                        || (s_resp.changed() && !ui.input(|i| i.pointer.any_down()))
                    {
                        if let Some(target) = self.seeking_val.take() {
                            self.media.seek(target);
                        }
                    }

                    ui.label(
                        RichText::new(format_time(dur))
                            .monospace()
                            .size(11.0)
                            .color(TEXT_DIMMED),
                    );
                });

                ui.add_space(7.0);

                // Row 2: Cover + Track Meta + Prev / Play / Next Glisse Buttons
                ui.horizontal(|ui| {
                    let cur_track = self.current_track().cloned();
                    if let Some(t) = &cur_track {
                        self.request_cover(&t.cover, &ctx);
                        let (cov_rect, _) =
                            ui.allocate_exact_size(Vec2::new(44.0, 44.0), Sense::hover());
                        if let Some(url) = &t.cover {
                            if let Some(tex) = self.covers.get(url) {
                                paint_rounded_image(ui.painter(), cov_rect, tex.id(), 8);
                                touch_cover_lru(&mut self.cover_lru, url);
                            } else {
                                ui.painter().rect_filled(
                                    cov_rect,
                                    CornerRadius::same(8),
                                    SURFACE_CARD,
                                );
                            }
                        } else {
                            ui.painter()
                                .rect_filled(cov_rect, CornerRadius::same(8), SURFACE_CARD);
                        }
                        // Crisp glass catchlight rim around album art
                        ui.painter().rect_stroke(
                            cov_rect,
                            CornerRadius::same(8),
                            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 42)),
                            StrokeKind::Inside,
                        );
                    }

                    let meta_w = (ui.available_width() - 128.0).max(80.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(meta_w, 44.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            if snap.loading {
                                ui.label(
                                    RichText::new("Memuat stream…")
                                        .strong()
                                        .size(13.0)
                                        .color(ACCENT_GOLD),
                                );
                                if let Some(t) = &cur_track {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&t.name).size(11.5).color(TEXT_MUTED),
                                        )
                                        .truncate(),
                                    );
                                }
                            } else if let Some(t) = &cur_track {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&t.name)
                                            .strong()
                                            .size(13.0)
                                            .color(TEXT_MAIN),
                                    )
                                    .truncate(),
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&t.artist).size(11.5).color(TEXT_MUTED),
                                    )
                                    .truncate(),
                                );
                            } else {
                                ui.label(
                                    RichText::new("Belum muter apa-apa")
                                        .strong()
                                        .size(13.0)
                                        .color(TEXT_MAIN),
                                );
                                ui.label(
                                    RichText::new("Pilih lagu untuk mulai")
                                        .size(11.5)
                                        .color(TEXT_MUTED),
                                );
                            }
                        },
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if glisse_icon_button(
                            ui,
                            "next_btn",
                            IconKind::Next,
                            Vec2::new(34.0, 34.0),
                            GlisseVariant::Ghost,
                        )
                        .on_hover_text("Berikutnya")
                        .clicked()
                        {
                            self.next_track(false, &ctx);
                        }

                        let play_icon = if snap.loading {
                            IconKind::Loading
                        } else if snap.playing {
                            IconKind::Pause
                        } else {
                            IconKind::Play
                        };
                        if glisse_icon_button(
                            ui,
                            "play_btn",
                            play_icon,
                            Vec2::new(40.0, 40.0),
                            GlisseVariant::Filled(ACCENT_BRASS),
                        )
                        .on_hover_text("Play / Pause (Space)")
                        .clicked()
                        {
                            self.toggle_play(snap, &ctx);
                        }

                        if glisse_icon_button(
                            ui,
                            "prev_btn",
                            IconKind::Prev,
                            Vec2::new(34.0, 34.0),
                            GlisseVariant::Ghost,
                        )
                        .on_hover_text("Sebelumnya")
                        .clicked()
                        {
                            self.prev_track(snap, &ctx);
                        }
                    });
                });

                ui.add_space(6.0);

                // Row 3: Repeat, Shuffle, Video Toggle, Volume Slider, Queue Button
                ui.horizontal(|ui| {
                    let rep_variant = if self.repeat != RepeatMode::Off {
                        GlisseVariant::ActiveTint(GLASS_TERRACOTTA)
                    } else {
                        GlisseVariant::Ghost
                    };
                    let rep_icon = match self.repeat {
                        RepeatMode::One => IconKind::RepeatOne,
                        _ => IconKind::Repeat,
                    };
                    if glisse_icon_button(
                        ui,
                        "repeat_btn",
                        rep_icon,
                        Vec2::new(30.0, 28.0),
                        rep_variant,
                    )
                    .on_hover_text("Ulangi (R)")
                    .clicked()
                    {
                        self.toggle_repeat();
                    }

                    let shuf_variant = if self.shuffle {
                        GlisseVariant::ActiveTint(GLASS_TERRACOTTA)
                    } else {
                        GlisseVariant::Ghost
                    };
                    if glisse_icon_button(
                        ui,
                        "shuffle_btn",
                        IconKind::Shuffle,
                        Vec2::new(30.0, 28.0),
                        shuf_variant,
                    )
                    .on_hover_text("Acak antrean (S)")
                    .clicked()
                    {
                        self.toggle_shuffle();
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let q_variant = if self.queue_open {
                            GlisseVariant::ActiveTint(ACCENT_BRASS)
                        } else {
                            GlisseVariant::Ghost
                        };
                        if glisse_icon_button(
                            ui,
                            "queue_btn",
                            IconKind::Queue,
                            Vec2::new(30.0, 28.0),
                            q_variant,
                        )
                        .on_hover_text("Antrean")
                        .clicked()
                        {
                            self.queue_open = !self.queue_open;
                            if self.queue_open && self.autoplay_queue.is_empty() && !self.autoplay_fetching {
                                self.autoplay_seed = None;
                                self.maybe_fetch_autoplay(&ctx);
                            }
                        }
                        let lyr_var = if self.view == ActiveView::Lyrics {
                            GlisseVariant::ActiveTint(ACCENT_BRASS)
                        } else {
                            GlisseVariant::Ghost
                        };
                        if glisse_icon_button(
                            ui,
                            "compact_lyrics_btn",
                            IconKind::Lyrics,
                            Vec2::new(28.0, 28.0),
                            lyr_var,
                        )
                        .on_hover_text("Lirik")
                        .clicked()
                        {
                            if self.view == ActiveView::Lyrics {
                                self.view = ActiveView::Home;
                            } else {
                                self.open_lyrics_view(&ctx);
                            }
                        }

                        let mut vol_f64 = self.volume as f64;
                        if studio_slider(
                            ui,
                            "volume_slider",
                            &mut vol_f64,
                            0.0..=1.0,
                            72.0,
                            ACCENT_BRASS,
                        )
                        .changed()
                        {
                            self.volume = vol_f64 as f32;
                            self.media.set_volume(self.volume);
                            self.prefs_dirty_at = Some(Instant::now() + Duration::from_millis(250));
                        }

                        let vol_icon = if self.volume <= 0.001 {
                            IconKind::VolumeMuted
                        } else {
                            IconKind::Volume
                        };
                        if glisse_icon_button(
                            ui,
                            "mute_btn",
                            vol_icon,
                            Vec2::new(26.0, 26.0),
                            GlisseVariant::Ghost,
                        )
                        .on_hover_text(if self.volume <= 0.001 { "Unmute" } else { "Mute" })
                        .clicked()
                        {
                            if self.volume <= 0.001 {
                                self.volume = 0.8;
                            } else {
                                self.volume = 0.0;
                            }
                            self.media.set_volume(self.volume);
                            self.save_prefs();
                        }

                        if self.current_track().is_some()
                            && (snap.has_video || self.want_video)
                        {
                            let vid_v = if self.want_video {
                                GlisseVariant::ActiveTint(STATUS_JADE)
                            } else {
                                GlisseVariant::Glass
                            };
                            if glisse_button(
                                ui,
                                "video_mode_btn",
                                "Video",
                                Vec2::new(52.0, 26.0),
                                vid_v,
                            )
                            .on_hover_text("Mode Video")
                            .clicked()
                            {
                                self.toggle_video_mode(snap, &ctx);
                            }
                        }
                    });
                });
                    });

                let dock_rect = inner.response.rect;
                let dock_alpha = (242.0 - 24.0 * video_ease).round().clamp(216.0, 242.0) as u8;
                ui.painter()
                    .set(bg_shape_idx, paint_floating_glass(dock_rect, 18, dock_alpha));
    }

    fn render_active_view(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        match self.view.clone() {
            ActiveView::Onboarding => self.render_onboarding_view(ui, ctx),
            ActiveView::Home => self.render_home_view(ui, ctx),
            ActiveView::Search => self.render_search_view(ui, ctx),
            ActiveView::Library => self.render_library_view(ui, ctx),
            ActiveView::LikedTracks => self.render_liked_view(ui, ctx),
            ActiveView::LocalPlaylist { id } => self.render_local_playlist_view(ui, ctx, &id),
            ActiveView::Lyrics => self.render_lyrics_view(ui, ctx),
            ActiveView::Profile => self.render_profile_view(ui, ctx),
            ActiveView::Queue => self.render_queue_view(ui, ctx),
            ActiveView::Settings => self.render_settings_view(ui, ctx),
            ActiveView::Offline => self.render_offline_view(ui, ctx),
            ActiveView::Collection { title } => self.render_tracks_list(ui, ctx, Some(&title)),
            ActiveView::Album { title } => self.render_album_view(ui, ctx, &title),
            ActiveView::Artist { title } => self.render_artist_view(ui, ctx, &title),
        }
    }

    fn render_onboarding_view(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let wide = ui.available_width() >= 680.0;
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new("nada").size(22.0).strong().color(TEXT_MAIN));
                ui.label(RichText::new(".").size(22.0).strong().color(ACCENT_GOLD));
                Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(16, 185, 129, 36))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(8, 2))
                    .show(ui, |ui| {
                        ui.label(RichText::new(if self.language == Language::En { "No Login" } else { "Tanpa Login" }).size(10.5).strong().color(STATUS_JADE));
                    });
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(if self.language == Language::En { "YouTube Music & Video, No Login." } else { "Musik & Video YouTube, Bebas Login." })
                    .strong()
                    .size(20.0)
                    .color(TEXT_MAIN),
            );
            ui.label(
                RichText::new(if self.language == Language::En { "Crisp audio & data stored locally on your device." } else { "Audio jernih & data tersimpan lokal di perangkat." })
                    .size(12.0)
                    .color(TEXT_MUTED),
            );
        });

        ui.add_space(12.0);

        let mut finish_onboarding = false;
        let mut open_import = false;

        let render_form = |ui: &mut Ui,
                           profile_name: &mut String,
                           taste_genres: &mut Vec<String>,
                           audio_quality: &mut AudioQualityPref,
                           finish_onboarding: &mut bool,
                           open_import: &mut bool| {
            Frame::new()
                .fill(SURFACE_PANEL)
                .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18)))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.label(RichText::new(if self.language == Language::En { "Display Name (Optional)" } else { "Nama Tampilan (Opsional)" }).size(12.0).strong().color(TEXT_MAIN));
                    ui.add_space(4.0);
                    Frame::new()
                        .fill(SURFACE_CARD)
                        .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(profile_name)
                                    .hint_text("Nama kamu")
                                    .frame(Frame::NONE)
                                    .desired_width(ui.available_width())
                                    .text_color(TEXT_MAIN),
                            );
                        });

                    ui.add_space(12.0);
                    ui.label(RichText::new(if self.language == Language::En { "Initial Music Taste" } else { "Selera Musik Awal" }).size(12.0).strong().color(TEXT_MAIN));
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        for (i, genre) in ONBOARDING_TASTES.iter().enumerate() {
                            let active = taste_genres.iter().any(|g| g == genre);
                            let var = if active {
                                GlisseVariant::ActiveTint(ACCENT_BRASS)
                            } else {
                                GlisseVariant::Glass
                            };
                            let w = (genre.len() as f32 * 6.8 + 22.0).max(80.0);
                            if glisse_button(ui, ("ob_taste", i), genre, Vec2::new(w, 26.0), var)
                                .clicked()
                            {
                                if active {
                                    taste_genres.retain(|g| g != genre);
                                } else {
                                    taste_genres.push((*genre).to_string());
                                }
                            }
                        }
                    });

                    ui.add_space(12.0);
                    ui.label(RichText::new(if self.language == Language::En { "Default Audio Quality" } else { "Kualitas Audio Bawaan" }).size(12.0).strong().color(TEXT_MAIN));
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        for (i, q) in AudioQualityPref::ALL.iter().enumerate() {
                            let active = *audio_quality == *q;
                            let var = if active {
                                GlisseVariant::ActiveTint(ACCENT_BRASS)
                            } else {
                                GlisseVariant::Glass
                            };
                            let label = format!("{} · {}", q.label(), q.detail());
                            let w = (label.len() as f32 * 6.4 + 22.0).max(110.0);
                            if glisse_button(ui, ("ob_qual", i), &label, Vec2::new(w, 28.0), var)
                                .clicked()
                            {
                                *audio_quality = *q;
                            }
                        }
                    });

                    ui.add_space(16.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                        if glisse_icon_text_button(
                            ui,
                            "ob_start_btn",
                            IconKind::Play,
                            "Mulai Mendengarkan",
                            Vec2::new(178.0, 34.0),
                            GlisseVariant::Filled(ACCENT_BRASS),
                        )
                        .clicked()
                        {
                            *finish_onboarding = true;
                        }
                        if glisse_button(
                            ui,
                            "ob_import_btn",
                            "Impor Data (.json)",
                            Vec2::new(148.0, 34.0),
                            GlisseVariant::Glass,
                        )
                        .clicked()
                        {
                            *open_import = true;
                        }
                    });
                });
        };

        if wide {
            let total_w = ui.available_width();
            let left_w = (total_w * 0.60).clamp(360.0, 560.0);
            let right_w = (total_w - left_w - 14.0).max(200.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.allocate_ui(Vec2::new(left_w, 0.0), |ui| {
                    render_form(
                        ui,
                        &mut self.profile_name,
                        &mut self.taste_genres,
                        &mut self.audio_quality,
                        &mut finish_onboarding,
                        &mut open_import,
                    );
                });
                ui.allocate_ui(Vec2::new(right_w, 0.0), |ui| {
                    Frame::new()
                        .fill(SURFACE_PANEL)
                        .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 16)))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::same(16))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(if self.language == Language::En { "WHY NADA 2.0?" } else { "KENAPA NADA 2.0?" })
                                    .monospace()
                                    .size(10.0)
                                    .color(ACCENT_GOLD),
                            );
                            ui.add_space(8.0);
                            for (title, body) in [
                                ("Tanpa Login Akun Google", "Langsung putar musik dan kelola data lokal tanpa pelacakan akun."),
                                ("Audio Jernih & Video", "Streaming Opus/AAC hingga 160 kbps dan transisi mulus ke video."),
                                ("Mode Mini-Player 430×640", "Jendela ringkas mengambang untuk menemani kerja atau belajar."),
                                ("Cadangkan Lokal (.json)", "Ekspor dan impor ulang data lokal kapan saja."),
                            ] {
                                ui.label(RichText::new(title).strong().size(12.5).color(TEXT_MAIN));
                                ui.label(RichText::new(body).size(11.5).color(TEXT_MUTED));
                                ui.add_space(8.0);
                            }
                        });
                });
            });
        } else {
            render_form(
                ui,
                &mut self.profile_name,
                &mut self.taste_genres,
                &mut self.audio_quality,
                &mut finish_onboarding,
                &mut open_import,
            );
        }

        if finish_onboarding {
            if self.profile_name.trim().is_empty() {
                self.profile_name = default_profile_name();
            } else {
                self.profile_name = self.profile_name.trim().chars().take(48).collect();
            }
            self.onboarded = true;
            self.save_prefs();
            self.load_home(ctx.clone());
        }
        if open_import {
            self.import_path_buf = default_backup_path().to_string_lossy().to_string();
            self.profile_modal = ProfileModal::Import;
        }
    }

    fn render_profile_view(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let wide = ui.available_width() >= 660.0;
        let initials = profile_initials(&self.profile_name);
        let unique_artists = self.artist_plays.len();
        let listen_str = format_listen_duration(self.total_listen_secs);
        let top_genre = self
            .taste_genres
            .first()
            .cloned()
            .unwrap_or_else(|| self.audio_quality.label().to_string());

        // Hero profile card
        let mut open_edit = false;
        let mut open_export = false;
        let mut open_import = false;
        let avail_w = ui.available_width();
        Frame::new()
            .fill(SURFACE_PANEL)
            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18)))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                let inner_w = (avail_w - 32.0).max(160.0);
                ui.set_width(inner_w);
                if wide {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(14.0, 10.0);
                        let av_sz = 68.0;
                        let (av_rect, _) = ui.allocate_exact_size(Vec2::splat(av_sz), Sense::hover());
                        let p = ui.painter();
                        p.circle_filled(
                            av_rect.center(),
                            av_sz * 0.5,
                            Color32::from_rgba_unmultiplied(217, 119, 6, 46),
                        );
                        p.circle_stroke(av_rect.center(), av_sz * 0.5, Stroke::new(1.8, ACCENT_GOLD));
                        p.text(
                            av_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            &initials,
                            FontId::proportional(22.0),
                            ACCENT_GOLD,
                        );

                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 3.0;
                            Frame::new()
                                .fill(Color32::from_rgba_unmultiplied(16, 185, 129, 36))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(if self.language == Language::En { "Local" } else { "Lokal" }).size(10.5).strong().color(STATUS_JADE));
                                });
                            ui.label(
                                RichText::new(&self.profile_name)
                                    .strong()
                                    .size(21.0)
                                    .color(TEXT_MAIN),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} lagu diputar · {} artis",
                                    self.total_plays, unique_artists
                                ))
                                .size(11.5)
                                .color(TEXT_MUTED),
                            );
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if glisse_button(
                                ui,
                                "prof_export_btn",
                                "Ekspor Data",
                                Vec2::new(98.0, 30.0),
                                GlisseVariant::Filled(ACCENT_BRASS),
                            )
                            .clicked()
                            {
                                open_export = true;
                            }
                            if glisse_button(
                                ui,
                                "prof_import_btn",
                                "Impor",
                                Vec2::new(66.0, 30.0),
                                GlisseVariant::Glass,
                            )
                            .clicked()
                            {
                                open_import = true;
                            }
                            if glisse_button(
                                ui,
                                "prof_edit_name_btn",
                                "Edit Nama",
                                Vec2::new(86.0, 30.0),
                                GlisseVariant::Glass,
                            )
                            .clicked()
                            {
                                open_edit = true;
                            }
                        });
                    });
                } else {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 12.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            let av_sz = 52.0;
                            let (av_rect, _) = ui.allocate_exact_size(Vec2::splat(av_sz), Sense::hover());
                            let p = ui.painter();
                            p.circle_filled(
                                av_rect.center(),
                                av_sz * 0.5,
                                Color32::from_rgba_unmultiplied(217, 119, 6, 46),
                            );
                            p.circle_stroke(av_rect.center(), av_sz * 0.5, Stroke::new(1.8, ACCENT_GOLD));
                            p.text(
                                av_rect.center(),
                                egui::Align2::CENTER_CENTER,
                                &initials,
                                FontId::proportional(18.0),
                                ACCENT_GOLD,
                            );

                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                Frame::new()
                                    .fill(Color32::from_rgba_unmultiplied(16, 185, 129, 36))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(Margin::symmetric(8, 2))
                                    .show(ui, |ui| {
                                        ui.label(RichText::new(if self.language == Language::En { "Local" } else { "Lokal" }).size(10.0).strong().color(STATUS_JADE));
                                    });
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&self.profile_name)
                                            .strong()
                                            .size(17.5)
                                            .color(TEXT_MAIN),
                                    )
                                    .truncate(),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{} lagu diputar · {} artis",
                                        self.total_plays, unique_artists
                                    ))
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                                );
                            });
                        });

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let btn_w = ((inner_w - 16.0) / 3.0).max(76.0);
                            if glisse_button(
                                ui,
                                "prof_edit_name_btn",
                                "Edit Nama",
                                Vec2::new(btn_w, 30.0),
                                GlisseVariant::Glass,
                            )
                            .clicked()
                            {
                                open_edit = true;
                            }
                            if glisse_button(
                                ui,
                                "prof_import_btn",
                                "Impor",
                                Vec2::new(btn_w, 30.0),
                                GlisseVariant::Glass,
                            )
                            .clicked()
                            {
                                open_import = true;
                            }
                            if glisse_button(
                                ui,
                                "prof_export_btn",
                                "Ekspor Data",
                                Vec2::new(btn_w, 30.0),
                                GlisseVariant::Filled(ACCENT_BRASS),
                            )
                            .clicked()
                            {
                                open_export = true;
                            }
                        });
                    });
                }
            });

        if open_edit {
            self.edit_name_buf = self.profile_name.clone();
            self.profile_modal = ProfileModal::EditName;
        }
        if open_export {
            self.profile_modal = ProfileModal::Export;
        }
        if open_import {
            self.import_path_buf = default_backup_path().to_string_lossy().to_string();
            self.profile_modal = ProfileModal::Import;
        }

        ui.add_space(12.0);
        ui.label(RichText::new(if self.language == Language::En { "Statistics" } else { "Statistik" }).strong().size(14.5).color(TEXT_MAIN));
        ui.add_space(6.0);

        // Stats cards
        let avail_w = ui.available_width();
        let cols = if wide { 3 } else { 2 };
        let card_w = ((avail_w - (cols as f32 - 1.0) * 10.0) / cols as f32).max(140.0);
        let cards = [
            ("WAKTU DENGAR", listen_str, "Total di perangkat".to_string(), TEXT_MAIN),
            (
                "LAGU DIPUTAR",
                self.total_plays.to_string(),
                format!("{unique_artists} artis"),
                TEXT_MAIN,
            ),
            (
                "KUALITAS & SELERA",
                top_genre,
                format!("{} · {}", self.audio_quality.label(), self.audio_quality.detail()),
                ACCENT_GOLD,
            ),
        ];
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
            for (idx, (label, val, sub, val_col)) in cards.into_iter().enumerate() {
                let this_w = if !wide && idx == 2 {
                    avail_w
                } else {
                    card_w
                };
                Frame::new()
                    .fill(SURFACE_CARD)
                    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 16)))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width((this_w - 24.0).max(110.0));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.label(RichText::new(label).monospace().size(9.5).color(TEXT_DIMMED));
                            ui.add(
                                egui::Label::new(RichText::new(val).strong().size(17.0).color(val_col))
                                    .truncate(),
                            );
                            ui.add(
                                egui::Label::new(RichText::new(sub).size(11.0).color(TEXT_MUTED))
                                    .truncate(),
                            );
                        });
                    });
            }
        });

        ui.add_space(14.0);
        ui.label(RichText::new(if self.language == Language::En { "Top Artists" } else { "Artis Teratas" }).strong().size(14.5).color(TEXT_MAIN));
        ui.add_space(6.0);

        let mut top_artists: Vec<(String, u32)> = self
            .artist_plays
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        top_artists.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        top_artists.truncate(5);

        let mut search_artist: Option<String> = None;
        Frame::new()
            .fill(SURFACE_PANEL)
            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 16)))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width((avail_w - 24.0).max(120.0));
                if top_artists.is_empty() {
                    ui.label(
                        RichText::new(if self.language == Language::En { "No play stats yet. Play tracks to start tracking top artists." } else { "Belum ada statistik putar. Putar lagu untuk mulai mencatat artis teratas." })
                            .size(12.0)
                            .color(TEXT_DIMMED),
                    );
                } else {
                    for (idx, (artist, count)) in top_artists.iter().enumerate() {
                        let resp = ui
                            .horizontal(|ui| {
                                let num_col = if idx == 0 { ACCENT_GOLD } else { TEXT_DIMMED };
                                ui.label(
                                    RichText::new(format!("{}", idx + 1))
                                        .monospace()
                                        .size(12.0)
                                        .color(num_col),
                                );
                                ui.add_space(6.0);
                                let name_resp = ui.add(
                                    egui::Label::new(
                                        RichText::new(artist).strong().size(13.0).color(TEXT_MAIN),
                                    )
                                    .truncate()
                                    .sense(Sense::click()),
                                );
                                if name_resp.hovered() {
                                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                }
                                if name_resp.clicked() {
                                    search_artist = Some(artist.clone());
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!("{count}×"))
                                            .monospace()
                                            .size(11.5)
                                            .color(TEXT_DIMMED),
                                    );
                                });
                            })
                            .response;
                        let _ = resp;
                        if idx + 1 < top_artists.len() {
                            ui.separator();
                        }
                    }
                }
            });

        if let Some(artist) = search_artist {
            self.search_query = artist;
            self.search_tab = SearchTab::Artists;
            self.trigger_search(ctx.clone());
        }
    }

    fn render_profile_modal(&mut self, ctx: &egui::Context) -> bool {
        if self.profile_modal == ProfileModal::None {
            return false;
        }
        let screen = ctx.content_rect();
        egui::Area::new(Id::unique("nada_profile_modal_scrim"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(6, 7, 11, 175),
                );
                if resp.clicked() {
                    self.profile_modal = ProfileModal::None;
                }
            });

        let modal_w = (screen.width() - 32.0).clamp(280.0, 420.0);
        let modal_state = self.profile_modal.clone();
        egui::Area::new(Id::unique("nada_profile_modal_card"))
            .order(Order::Tooltip)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .constrain_to(screen)
            .show(ctx, |ui| {
                ui.set_width(modal_w);
                let bg_idx = ui.painter().add(Shape::Noop);
                let inner = Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| match modal_state {
                        ProfileModal::None => {}
                        ProfileModal::EditName => {
                            let preview_init = profile_initials(&self.edit_name_buf);
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
                                ui.painter().circle_filled(
                                    r.center(),
                                    19.0,
                                    Color32::from_rgba_unmultiplied(217, 119, 6, 46),
                                );
                                ui.painter().circle_stroke(r.center(), 19.0, Stroke::new(1.5, ACCENT_GOLD));
                                ui.painter().text(
                                    r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    &preview_init,
                                    FontId::proportional(14.0),
                                    ACCENT_GOLD,
                                );
                                ui.add_space(6.0);
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(if self.language == Language::En { "PROFILE" } else { "PROFIL" }).monospace().size(9.5).color(STATUS_JADE));
                                    ui.label(RichText::new(if self.language == Language::En { "Edit Name" } else { "Edit Nama" }).strong().size(16.0).color(TEXT_MAIN));
                                });
                            });
                            ui.add_space(12.0);
                            ui.label(RichText::new(if self.language == Language::En { "Name" } else { "Nama" }).size(12.0).strong().color(TEXT_MAIN));
                            ui.add_space(4.0);
                            Frame::new()
                                .fill(SURFACE_PANEL)
                                .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 22)))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.edit_name_buf)
                                            .hint_text("Nama kamu")
                                            .frame(Frame::NONE)
                                            .desired_width(ui.available_width())
                                            .text_color(TEXT_MAIN),
                                    );
                                });
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(if self.language == Language::En { "Avatar initials follow this name." } else { "Inisial avatar mengikuti nama ini." })
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(if self.language == Language::En { "Saved on this device." } else { "Tersimpan di perangkat ini." })
                                    .size(11.0)
                                    .color(STATUS_JADE),
                            );
                            ui.add_space(14.0);
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if glisse_button(
                                        ui,
                                        "modal_save_name_btn",
                                        "Simpan",
                                        Vec2::new(82.0, 30.0),
                                        GlisseVariant::Filled(ACCENT_BRASS),
                                    )
                                    .clicked()
                                    {
                                        let trimmed = self.edit_name_buf.trim();
                                        self.profile_name = if trimmed.is_empty() {
                                            default_profile_name()
                                        } else {
                                            trimmed.chars().take(48).collect()
                                        };
                                        self.save_prefs();
                                        self.profile_modal = ProfileModal::None;
                                        self.show_toast("Nama diperbarui");
                                    }
                                    ui.add_space(6.0);
                                    if glisse_button(
                                        ui,
                                        "modal_cancel_name_btn",
                                        "Batal",
                                        Vec2::new(72.0, 30.0),
                                        GlisseVariant::Glass,
                                    )
                                    .clicked()
                                    {
                                        self.profile_modal = ProfileModal::None;
                                    }
                                });
                            });
                        }
                        ProfileModal::Export => {
                            ui.label(RichText::new(if self.language == Language::En { "EXPORT" } else { "EKSPOR" }).monospace().size(9.5).color(ACCENT_GOLD));
                            ui.label(RichText::new(if self.language == Language::En { "Export Data" } else { "Ekspor Data" }).strong().size(16.0).color(TEXT_MAIN));
                            ui.add_space(10.0);
                            ui.checkbox(&mut self.export_inc_playlists, "Playlist & Antrean");
                            ui.checkbox(
                                &mut self.export_inc_history,
                                format!("Riwayat Putar ({} lagu)", self.total_plays),
                            );
                            ui.checkbox(&mut self.export_inc_settings, "Pengaturan aplikasi");
                            ui.add_space(10.0);
                            let dest = default_backup_path();
                            Frame::new()
                                .fill(SURFACE_CARD)
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(
                                                dest.file_name()
                                                    .and_then(|n| n.to_str())
                                                    .unwrap_or("nada-backup-lokal.json"),
                                            )
                                            .monospace()
                                            .size(11.0)
                                            .color(TEXT_MUTED),
                                        )
                                        .truncate(),
                                    );
                                });
                            ui.add_space(14.0);
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if glisse_button(
                                        ui,
                                        "modal_do_export_btn",
                                        "Ekspor",
                                        Vec2::new(82.0, 30.0),
                                        GlisseVariant::Filled(ACCENT_BRASS),
                                    )
                                    .clicked()
                                    {
                                        let payload = LocalBackup {
                                            version: 2,
                                            profile_name: self.profile_name.clone(),
                                            taste_genres: self.taste_genres.clone(),
                                            audio_quality: self
                                                .export_inc_settings
                                                .then_some(self.audio_quality),
                                            total_listen_secs: self
                                                .export_inc_history
                                                .then_some(self.total_listen_secs),
                                            total_plays: self
                                                .export_inc_history
                                                .then_some(self.total_plays),
                                            artist_plays: self
                                                .export_inc_history
                                                .then(|| self.artist_plays.clone()),
                                            recent_searches: self
                                                .export_inc_history
                                                .then(|| self.recent_searches.clone()),
                                            queue: self
                                                .export_inc_playlists
                                                .then(|| self.queue.clone()),
                                            volume: self
                                                .export_inc_settings
                                                .then_some(self.volume),
                                            autoplay: self
                                                .export_inc_settings
                                                .then_some(self.autoplay),
                                        };
                                        match write_backup(&dest, &payload) {
                                            Ok(bytes) => {
                                                self.profile_modal = ProfileModal::StatusSuccess {
                                                    eyebrow: "SELESAI".to_string(),
                                                    title: "Data tersimpan".to_string(),
                                                    body: "Disimpan ke folder Unduhan.".to_string(),
                                                    path: dest,
                                                    bytes,
                                                };
                                            }
                                            Err(detail) => {
                                                self.profile_modal = ProfileModal::StatusError {
                                                    title: "Ekspor gagal".to_string(),
                                                    body: "Tidak dapat menyimpan file cadangan.".to_string(),
                                                    detail,
                                                };
                                            }
                                        }
                                    }
                                    ui.add_space(6.0);
                                    if glisse_button(
                                        ui,
                                        "modal_cancel_export_btn",
                                        "Batal",
                                        Vec2::new(72.0, 30.0),
                                        GlisseVariant::Glass,
                                    )
                                    .clicked()
                                    {
                                        self.profile_modal = ProfileModal::None;
                                    }
                                });
                            });
                        }
                        ProfileModal::Import => {
                            ui.label(RichText::new(if self.language == Language::En { "IMPORT" } else { "IMPOR" }).monospace().size(9.5).color(ACCENT_GOLD));
                            ui.label(RichText::new(if self.language == Language::En { "Import Data" } else { "Impor Data" }).strong().size(16.0).color(TEXT_MAIN));
                            ui.add_space(10.0);
                            ui.label(RichText::new(if self.language == Language::En { "File path (.json)" } else { "Lokasi file (.json)" }).size(11.5).color(TEXT_MUTED));
                            ui.add_space(4.0);
                            Frame::new()
                                .fill(SURFACE_PANEL)
                                .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(245, 158, 11, 70)))
                                .corner_radius(CornerRadius::same(10))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.import_path_buf)
                                            .frame(Frame::NONE)
                                            .desired_width(ui.available_width())
                                            .text_color(TEXT_MAIN),
                                    );
                                });
                            ui.add_space(8.0);
                            ui.checkbox(&mut self.import_merge, "Gabungkan dengan data yang ada");
                            ui.add_space(14.0);
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if glisse_button(
                                        ui,
                                        "modal_do_import_btn",
                                        "Impor",
                                        Vec2::new(82.0, 30.0),
                                        GlisseVariant::Filled(ACCENT_BRASS),
                                    )
                                    .clicked()
                                    {
                                        let path = PathBuf::from(self.import_path_buf.trim());
                                        match read_backup(&path) {
                                            Ok(data) => {
                                                if !data.profile_name.trim().is_empty() {
                                                    self.profile_name =
                                                        data.profile_name.trim().chars().take(48).collect();
                                                }
                                                if !data.taste_genres.is_empty() {
                                                    self.taste_genres = data.taste_genres;
                                                }
                                                if let Some(q) = data.audio_quality {
                                                    self.audio_quality = q;
                                                }
                                                if let Some(secs) = data.total_listen_secs {
                                                    self.total_listen_secs = if self.import_merge {
                                                        self.total_listen_secs.max(secs)
                                                    } else {
                                                        secs
                                                    };
                                                }
                                                if let Some(plays) = data.total_plays {
                                                    self.total_plays = if self.import_merge {
                                                        self.total_plays.max(plays)
                                                    } else {
                                                        plays
                                                    };
                                                }
                                                if let Some(map) = data.artist_plays {
                                                    if self.import_merge {
                                                        for (k, v) in map {
                                                            let entry = self.artist_plays.entry(k).or_insert(0);
                                                            *entry = (*entry).max(v);
                                                        }
                                                    } else {
                                                        self.artist_plays = map;
                                                    }
                                                }
                                                if let Some(rec) = data.recent_searches {
                                                    for q in rec.into_iter().rev() {
                                                        record_recent_search(&mut self.recent_searches, &q);
                                                    }
                                                }
                                                if let Some(imported_q) = data.queue {
                                                    if self.import_merge {
                                                        for tr in imported_q {
                                                            if !self.queue.iter().any(|x| x.id == tr.id) {
                                                                self.original_queue.push(tr.clone());
                                                                self.queue.push(tr);
                                                            }
                                                        }
                                                        if self.queue_index.is_none() && !self.queue.is_empty() {
                                                            self.queue_index = Some(0);
                                                        }
                                                    } else {
                                                        self.original_queue = imported_q.clone();
                                                        self.queue = imported_q;
                                                        self.pinned_queue_ids.clear();
                                                        self.queue_index = (!self.queue.is_empty()).then_some(0);
                                                    }
                                                }
                                                if let Some(vol) = data.volume {
                                                    if vol.is_finite() {
                                                        self.volume = vol.clamp(0.0, 1.0);
                                                        self.media.set_volume(self.volume);
                                                    }
                                                }
                                                if let Some(ap) = data.autoplay {
                                                    self.autoplay = ap;
                                                }
                                                self.onboarded = true;
                                                self.save_prefs();
                                                self.profile_modal = ProfileModal::None;
                                                if self.view == ActiveView::Onboarding {
                                                    self.load_home(ctx.clone());
                                                }
                                                self.show_toast("Data berhasil diimpor");
                                            }
                                            Err(detail) => {
                                                self.profile_modal = ProfileModal::StatusError {
                                                    title: "File tidak valid".to_string(),
                                                    body: "Isi file .json tidak terbaca atau rusak. Pilih file ekspor dari Nada.".to_string(),
                                                    detail,
                                                };
                                            }
                                        }
                                    }
                                    ui.add_space(6.0);
                                    if glisse_button(
                                        ui,
                                        "modal_cancel_import_btn",
                                        "Batal",
                                        Vec2::new(72.0, 30.0),
                                        GlisseVariant::Glass,
                                    )
                                    .clicked()
                                    {
                                        self.profile_modal = ProfileModal::None;
                                    }
                                });
                            });
                        }
                        ProfileModal::StatusSuccess {
                            eyebrow,
                            title,
                            body,
                            path,
                            bytes,
                        } => {
                            ui.label(RichText::new(eyebrow).monospace().size(9.5).color(STATUS_JADE));
                            ui.label(RichText::new(title).strong().size(16.0).color(TEXT_MAIN));
                            ui.add_space(4.0);
                            ui.label(RichText::new(body).size(12.0).color(TEXT_MUTED));
                            ui.add_space(10.0);
                            Frame::new()
                                .fill(SURFACE_PANEL)
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(
                                                    path.file_name()
                                                        .and_then(|n| n.to_str())
                                                        .unwrap_or("nada-backup-lokal.json"),
                                                )
                                                .monospace()
                                                .size(11.0)
                                                .color(TEXT_MAIN),
                                            )
                                            .truncate(),
                                        );
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            let kb = ((bytes + 1023) / 1024).max(1);
                                            ui.label(
                                                RichText::new(format!("{kb} KB"))
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(STATUS_JADE),
                                            );
                                        });
                                    });
                                });
                            ui.add_space(14.0);
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if glisse_button(
                                        ui,
                                        "modal_open_folder_btn",
                                        "Buka Folder",
                                        Vec2::new(102.0, 30.0),
                                        GlisseVariant::Filled(ACCENT_BRASS),
                                    )
                                    .clicked()
                                    {
                                        if let Some(url) = containing_folder_url(&path) {
                                            ctx.open_url(egui::OpenUrl::new_tab(url));
                                        }
                                    }
                                    ui.add_space(6.0);
                                    if glisse_button(
                                        ui,
                                        "modal_close_ok_btn",
                                        "Tutup",
                                        Vec2::new(72.0, 30.0),
                                        GlisseVariant::Glass,
                                    )
                                    .clicked()
                                    {
                                        self.profile_modal = ProfileModal::None;
                                    }
                                });
                            });
                        }
                        ProfileModal::StatusError {
                            title,
                            body,
                            detail,
                        } => {
                            ui.label(RichText::new(if self.language == Language::En { "FAILED" } else { "GAGAL" }).monospace().size(9.5).color(GLASS_TERRACOTTA));
                            ui.label(RichText::new(title).strong().size(16.0).color(TEXT_MAIN));
                            ui.add_space(4.0);
                            ui.label(RichText::new(body).size(12.0).color(TEXT_MUTED));
                            ui.add_space(8.0);
                            Frame::new()
                                .fill(Color32::from_rgba_unmultiplied(214, 90, 56, 30))
                                .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(214, 90, 56, 90)))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(detail).size(11.5).color(GLASS_TERRACOTTA));
                                });
                            ui.add_space(14.0);
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if glisse_button(
                                        ui,
                                        "modal_retry_import_btn",
                                        "Pilih File Lain",
                                        Vec2::new(112.0, 30.0),
                                        GlisseVariant::Filled(GLASS_TERRACOTTA),
                                    )
                                    .clicked()
                                    {
                                        self.profile_modal = ProfileModal::Import;
                                    }
                                    ui.add_space(6.0);
                                    if glisse_button(
                                        ui,
                                        "modal_close_err_btn",
                                        "Batal",
                                        Vec2::new(72.0, 30.0),
                                        GlisseVariant::Glass,
                                    )
                                    .clicked()
                                    {
                                        self.profile_modal = ProfileModal::None;
                                    }
                                });
                            });
                        }
                    });
                ui.painter()
                    .set(bg_idx, paint_floating_glass(inner.response.rect, 16, 244));
            });
        true
    }

    fn open_lyrics_view(&mut self, ctx: &egui::Context) {
        self.view = ActiveView::Lyrics;
        self.header_collapsed = false;
        self.view_anim_at = Instant::now();
        self.ensure_lyrics_for_current(ctx, false);
    }

    fn ensure_lyrics_for_current(&mut self, ctx: &egui::Context, force: bool) {
        let Some(track) = self.current_track().cloned() else {
            self.lyrics_track_id = None;
            self.lyrics_data = None;
            self.lyrics_error = None;
            self.lyrics_loading = false;
            return;
        };
        if !force && self.lyrics_track_id.as_deref() == Some(track.id.as_str()) {
            return;
        }
        self.lyrics_track_id = Some(track.id.clone());
        self.lyrics_loading = true;
        self.lyrics_data = None;
        self.lyrics_error = None;
        let client = self.cover_http.clone();
        let tx = self.ev_tx.clone();
        let ctx_cl = ctx.clone();
        self.rt.spawn(async move {
            let res = fetch_lyrics(&client, &track.name, &track.artist, track.duration).await;
            let _ = tx.send(AsyncEvent::LyricsLoaded {
                track_id: track.id,
                res,
            });
            ctx_cl.request_repaint();
        });
    }

    fn render_library_view(&mut self, ui: &mut Ui, _ctx: &egui::Context) {
        let mut open_create = false;
        let mut open_liked = false;
        let mut open_settings = false;
        let mut open_pl_id: Option<String> = None;

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(if self.language == Language::En { "LIBRARY" } else { "PUSTAKA" }).monospace().size(10.0).color(ACCENT_GOLD));
                ui.label(RichText::new(if self.language == Language::En { "Local Library" } else { "Pustaka Lokal" }).strong().size(19.0).color(TEXT_MAIN));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if glisse_icon_text_button(
                    ui,
                    "lib_new_pl_btn",
                    IconKind::AddPlaylist,
                    "Buat Playlist",
                    Vec2::new(124.0, 32.0),
                    GlisseVariant::Filled(ACCENT_BRASS),
                )
                .clicked()
                {
                    open_create = true;
                }
            });
        });

        ui.add_space(14.0);
        let wide = ui.available_width() >= 560.0;
        let liked_count = self.library.liked_tracks.len();
        let off_count = self.offline_index.entries.len();

        let render_shortcut = |ui: &mut Ui,
                               icon: IconKind,
                               tint: Color32,
                               bg_tint: Color32,
                               stroke_tint: Color32,
                               title: &str,
                               subtitle: &str|
         -> bool {
            let resp = Frame::new()
                .fill(SURFACE_PANEL)
                .stroke(Stroke::new(1.0, stroke_tint))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.set_min_height(44.0);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                        ui.painter().rect_filled(r, CornerRadius::same(10), bg_tint);
                        paint_icon(ui, ui.painter(), r.center(), 18.0, icon, tint);
                        ui.add_space(10.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new(title).strong().size(14.0).color(TEXT_MAIN));
                            ui.label(RichText::new(subtitle).size(11.5).color(TEXT_MUTED));
                        });
                    });
                })
                .response
                .interact(Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            resp.clicked()
        };

        let liked_sub = format!("{liked_count} lagu");
        let off_sub = format!("{off_count} lagu · Opus / M4A");
        if wide {
            ui.columns(2, |cols| {
                if render_shortcut(
                    &mut cols[0],
                    IconKind::Favorite,
                    GLASS_TERRACOTTA,
                    Color32::from_rgba_unmultiplied(214, 90, 56, 48),
                    Color32::from_rgba_unmultiplied(214, 90, 56, 70),
                    "Lagu Disukai",
                    &liked_sub,
                ) {
                    open_liked = true;
                }
                if render_shortcut(
                    &mut cols[1],
                    IconKind::Download,
                    STATUS_JADE,
                    Color32::from_rgba_unmultiplied(16, 185, 129, 42),
                    Color32::from_rgba_unmultiplied(16, 185, 129, 60),
                    "Unduhan Luring",
                    &off_sub,
                ) {
                    open_settings = true;
                }
            });
        } else {
            if render_shortcut(
                ui,
                IconKind::Favorite,
                GLASS_TERRACOTTA,
                Color32::from_rgba_unmultiplied(214, 90, 56, 48),
                Color32::from_rgba_unmultiplied(214, 90, 56, 70),
                "Lagu Disukai",
                &liked_sub,
            ) {
                open_liked = true;
            }
            ui.add_space(10.0);
            if render_shortcut(
                ui,
                IconKind::Download,
                STATUS_JADE,
                Color32::from_rgba_unmultiplied(16, 185, 129, 42),
                Color32::from_rgba_unmultiplied(16, 185, 129, 60),
                "Unduhan Luring",
                &off_sub,
            ) {
                open_settings = true;
            }
        }

        ui.add_space(18.0);
        ui.label(RichText::new(if self.language == Language::En { "Local Playlists" } else { "Playlist Lokal" }).strong().size(14.5).color(TEXT_MAIN));
        ui.add_space(8.0);

        let avail_w = ui.available_width();
        let cols = if wide { 2 } else { 1 };
        let card_w = ((avail_w - (cols as f32 - 1.0) * 10.0) / cols as f32).max(200.0);

        if self.library.playlists.is_empty() {
            Frame::new()
                .fill(SURFACE_PANEL)
                .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 16)))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(if self.language == Language::En { "No local playlists yet. Click \"Create Playlist\" to start organizing your collection." } else { "Belum ada playlist lokal. Klik \"Buat Playlist\" untuk mulai menyusun koleksi." })
                            .size(12.5)
                            .color(TEXT_DIMMED),
                    );
                });
        } else {
            let pls = self.library.playlists.clone();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
                for pl in pls {
                    let resp = Frame::new()
                        .fill(SURFACE_CARD)
                        .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 16)))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_width(card_w - 24.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 3.0;
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&pl.name).strong().size(13.5).color(TEXT_MAIN),
                                    )
                                    .truncate(),
                                );
                                if !pl.description.is_empty() {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&pl.description).size(11.0).color(TEXT_DIMMED),
                                        )
                                        .truncate(),
                                    );
                                }
                                ui.label(
                                    RichText::new(format!("{} lagu", pl.tracks.len()))
                                        .size(11.0)
                                        .color(STATUS_JADE),
                                );
                            });
                        })
                        .response
                        .interact(Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        open_pl_id = Some(pl.id);
                    }
                }
            });
        }

        if open_create {
            self.new_pl_name.clear();
            self.new_pl_desc.clear();
            self.playlist_modal = PlaylistModal::Create;
        }
        if open_liked {
            self.navigate_to(ActiveView::LikedTracks);
        }
        if open_settings {
            self.navigate_to(ActiveView::Offline);
        }
        if let Some(id) = open_pl_id {
            self.navigate_to(ActiveView::LocalPlaylist { id });
        }
    }

    fn render_liked_view(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let tracks = self.library.liked_tracks.clone();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 6.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(if self.language == Language::En { "LIBRARY" } else { "PUSTAKA" }).monospace().size(10.0).color(GLASS_TERRACOTTA));
                ui.label(RichText::new(if self.language == Language::En { "Liked Songs" } else { "Lagu Disukai" }).strong().size(19.0).color(TEXT_MAIN));
                ui.label(
                    RichText::new(format!("{} lagu tersimpan lokal", tracks.len()))
                        .size(11.5)
                        .color(TEXT_MUTED),
                );
            });
            if !tracks.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if glisse_icon_text_button(
                        ui,
                        "liked_play_all_btn",
                        IconKind::Play,
                        "Putar Semua",
                        Vec2::new(118.0, 30.0),
                        GlisseVariant::Filled(ACCENT_BRASS),
                    )
                    .clicked()
                    {
                        self.set_queue(tracks.clone(), 0);
                        self.start_current_track(0.0, true, ctx.clone());
                    }
                });
            }
        });
        ui.add_space(10.0);

        if tracks.is_empty() {
            ui.label(
                RichText::new(if self.language == Language::En { "No liked songs yet. Click the heart icon on the player to save your favorites." } else { "Belum ada lagu disukai. Klik ikon hati pada pemutar untuk menyimpan lagu favorit." })
                    .size(12.5)
                    .color(TEXT_DIMMED),
            );
            return;
        }

        let mut play_idx: Option<usize> = None;
        let mut unlike_track: Option<Track> = None;
        Frame::new()
            .fill(SURFACE_PANEL)
            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 16)))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                for (idx, t) in tracks.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let resp = ui.add(
                            egui::Label::new(RichText::new(&t.name).strong().size(13.0).color(TEXT_MAIN))
                                .truncate()
                                .sense(Sense::click()),
                        );
                        if resp.hovered() {
                            ctx.set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if resp.clicked() {
                            play_idx = Some(idx);
                        }
                        ui.label(RichText::new(format!("— {}", t.artist)).size(11.5).color(TEXT_MUTED));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if glisse_icon_button(
                                ui,
                                ("liked_rm", idx),
                                IconKind::Clear,
                                Vec2::new(24.0, 24.0),
                                GlisseVariant::Ghost,
                            )
                            .on_hover_text("Hapus dari Disukai")
                            .clicked()
                            {
                                unlike_track = Some(t.clone());
                            }
                            if let Some(d) = t.duration {
                                ui.label(RichText::new(format_time(d as f64)).monospace().size(10.5).color(TEXT_DIMMED));
                            }
                        });
                    });
                    if idx + 1 < tracks.len() {
                        ui.separator();
                    }
                }
            });
        if let Some(i) = play_idx {
            self.set_queue(tracks, i);
            self.start_current_track(0.0, true, ctx.clone());
        } else if let Some(t) = unlike_track {
            self.library.toggle_like(t);
            let _ = save_library(&self.library_path, &self.library);
        }
    }

    fn ensure_local_cover_tex(&mut self, path: &str, ctx: &egui::Context) -> Option<egui::TextureId> {
        let key = format!("local_cover:{path}");
        if let Some(tex) = self.covers.get(&key) {
            return Some(tex.id());
        }
        let img = image::open(path).ok()?;
        let rgba = img.thumbnail(512, 512).to_rgba8();
        let (w, h) = rgba.dimensions();
        let ci = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
        let tex = ctx.load_texture(key.clone(), ci, TextureOptions::LINEAR);
        let id = tex.id();
        self.covers.insert(key, tex);
        Some(id)
    }

    fn pick_playlist_cover_file(&mut self, ctx: &egui::Context) -> Option<String> {
        let picked = rfd::FileDialog::new()
            .add_filter("Gambar", &["png", "jpg", "jpeg", "webp"])
            .pick_file()?;
        let ext = picked
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .filter(|e| matches!(e.as_str(), "png" | "jpg" | "jpeg" | "webp"))
            .unwrap_or_else(|| "png".to_string());
        let dir = crate::resolve_storage_dir().join("playlist_covers");
        let _ = std::fs::create_dir_all(&dir);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dest = dir.join(format!("cover_{nanos:x}.{ext}"));
        std::fs::copy(&picked, &dest).ok()?;
        let dest_str = dest.to_string_lossy().to_string();
        let _ = self.ensure_local_cover_tex(&dest_str, ctx);
        Some(dest_str)
    }

    fn render_local_playlist_view(&mut self, ui: &mut Ui, ctx: &egui::Context, pl_id: &str) {
        let Some(pl) = self.library.playlist(pl_id).cloned() else {
            self.view = ActiveView::Library;
            return;
        };
        let mut play_idx: Option<usize> = None;
        let mut play_shuffled = false;
        let mut enqueue_all = false;
        let mut remove_idx: Option<usize> = None;
        let mut delete_pl = false;
        let mut open_edit = false;
        let mut ctx_play_next: Option<Track> = None;
        let mut ctx_enqueue: Option<Track> = None;
        let mut ctx_like: Option<Track> = None;
        let mut ctx_add_pl: Option<Track> = None;

        let total_secs: u64 = pl
            .tracks
            .iter()
            .filter_map(|t| t.duration.map(|d| d as u64))
            .sum();
        let hero_tex_id = if let Some(ref cp) = pl.cover_path {
            self.ensure_local_cover_tex(cp, ctx)
        } else {
            None
        }
        .or_else(|| {
            let url = pl.tracks.iter().find_map(|t| t.cover.clone())?;
            self.request_cover(&Some(url.clone()), ctx);
            self.covers.get(&url).map(|t| t.id())
        });
        let cur_track_id = self.current_track().map(|t| t.id.clone());

        // ── Wide Playlist Hero Header (concentric Liquid Glass R_outer=18, pad=16 → R_inner=12) ──
        let hero_w = ui.available_width().max(260.0);
        let compact_hero = hero_w < 540.0;
        let hero_bg_idx = ui.painter().add(Shape::Noop);
        let hero_inner = Frame::new()
            .fill(SURFACE_PANEL)
            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)))
            .corner_radius(CornerRadius::same(18))
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_width((hero_w - 32.0).max(200.0));
                let draw_cover = |ui: &mut Ui, size: f32| {
                    let (cr, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
                    if let Some(tid) = hero_tex_id {
                        paint_rounded_image(ui.painter(), cr, tid, 12);
                    } else {
                        ui.painter().rect_filled(cr, CornerRadius::same(12), SURFACE_CARD);
                        paint_icon(ui, ui.painter(), cr.center(), size * 0.32, IconKind::Library, ACCENT_GOLD);
                    }
                    ui.painter().rect_stroke(
                        cr,
                        CornerRadius::same(12),
                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 26)),
                        StrokeKind::Inside,
                    );
                };
                let draw_meta = |ui: &mut Ui,
                                 play_idx: &mut Option<usize>,
                                 play_shuffled: &mut bool,
                                 enqueue_all: &mut bool,
                                 open_edit: &mut bool,
                                 delete_pl: &mut bool| {
                    let dur_label = if total_secs >= 3600 {
                        format!("{} jam {} mnt", total_secs / 3600, (total_secs % 3600) / 60)
                    } else if total_secs >= 60 {
                        format!("{} mnt", total_secs / 60)
                    } else {
                        String::new()
                    };
                    let eyebrow = if dur_label.is_empty() {
                        format!("PLAYLIST LOKAL · {} LAGU", pl.tracks.len())
                    } else {
                        format!("PLAYLIST LOKAL · {} LAGU · {}", pl.tracks.len(), dur_label.to_uppercase())
                    };
                    ui.label(RichText::new(eyebrow).monospace().size(10.0).color(ACCENT_GOLD));
                    ui.add_space(2.0);
                    ui.label(RichText::new(&pl.name).strong().size(if compact_hero { 20.0 } else { 26.0 }).color(TEXT_MAIN));
                    if !pl.description.is_empty() {
                        ui.add_space(2.0);
                        ui.label(RichText::new(&pl.description).size(12.0).color(TEXT_MUTED));
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        Frame::new()
                            .fill(SURFACE_CARD)
                            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.label(RichText::new(if self.language == Language::En { "Local" } else { "Lokal" }).size(10.5).color(STATUS_JADE));
                            });
                        ui.label(
                            RichText::new(format!("{} lagu tersimpan di perangkat", pl.tracks.len()))
                                .size(11.0)
                                .color(TEXT_DIMMED),
                        );
                    });
                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                        if !pl.tracks.is_empty() {
                            if glisse_icon_text_button(
                                ui,
                                "pl_play_all_btn",
                                IconKind::Play,
                                "Putar",
                                Vec2::new(82.0, 32.0),
                                GlisseVariant::Filled(ACCENT_BRASS),
                            )
                            .clicked()
                            {
                                *play_idx = Some(0);
                            }
                            if glisse_icon_text_button(
                                ui,
                                "pl_shuffle_btn",
                                IconKind::Shuffle,
                                "Acak",
                                Vec2::new(74.0, 32.0),
                                GlisseVariant::Glass,
                            )
                            .clicked()
                            {
                                *play_shuffled = true;
                            }
                            if glisse_icon_text_button(
                                ui,
                                "pl_enqueue_all_btn",
                                IconKind::AddQueue,
                                "Antrean",
                                Vec2::new(92.0, 32.0),
                                GlisseVariant::Glass,
                            )
                            .on_hover_text("Tambahkan semua ke antrean")
                            .clicked()
                            {
                                *enqueue_all = true;
                            }
                        }
                        if glisse_button(
                            ui,
                            "pl_edit_btn",
                            "Edit",
                            Vec2::new(58.0, 32.0),
                            GlisseVariant::Glass,
                        )
                        .clicked()
                        {
                            *open_edit = true;
                        }
                        if glisse_button(
                            ui,
                            "pl_delete_btn",
                            "Hapus",
                            Vec2::new(66.0, 32.0),
                            GlisseVariant::Ghost,
                        )
                        .clicked()
                        {
                            *delete_pl = true;
                        }
                    });
                };

                if compact_hero {
                    ui.vertical(|ui| {
                        draw_cover(ui, 92.0);
                        ui.add_space(10.0);
                        draw_meta(
                            ui,
                            &mut play_idx,
                            &mut play_shuffled,
                            &mut enqueue_all,
                            &mut open_edit,
                            &mut delete_pl,
                        );
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 18.0;
                        draw_cover(ui, 132.0);
                        ui.vertical(|ui| {
                            draw_meta(
                                ui,
                                &mut play_idx,
                                &mut play_shuffled,
                                &mut enqueue_all,
                                &mut open_edit,
                                &mut delete_pl,
                            );
                        });
                    });
                }
            });

        // Subtle ambient cover tint behind hero card
        if let Some(tid) = hero_tex_id {
            let mut mesh = egui::Mesh::with_texture(tid);
            mesh.add_rect_with_uv(
                hero_inner.response.rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::from_rgba_unmultiplied(255, 255, 255, 22),
            );
            ui.painter().set(hero_bg_idx, Shape::mesh(mesh));
        }

        ui.add_space(14.0);

        if pl.tracks.is_empty() {
            Frame::new()
                .fill(SURFACE_PANEL)
                .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 16)))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(22))
                .show(ui, |ui| {
                    ui.set_width((ui.available_width()).max(200.0));
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Playlist ini masih kosong").strong().size(14.0).color(TEXT_MAIN));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Tambahkan lagu dari halaman Beranda, Cari, atau klik kanan item.")
                                .size(12.0)
                                .color(TEXT_MUTED),
                        );
                    });
                });
        } else {
            // ── Full-Width Playlist Tracklist Table ──
            let table_w = ui.available_width().max(260.0);
            ui.horizontal(|ui| {
                ui.set_width(table_w);
                ui.add_space(10.0);
                ui.label(RichText::new("#").monospace().size(10.0).color(TEXT_DIMMED));
                ui.add_space(20.0);
                ui.label(RichText::new("JUDUL").monospace().size(10.0).color(TEXT_DIMMED));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(34.0);
                    ui.label(RichText::new("DURASI").monospace().size(10.0).color(TEXT_DIMMED));
                });
            });
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(6.0);

            for (idx, t) in pl.tracks.iter().enumerate() {
                if let Some(u) = &t.cover {
                    self.request_cover(&Some(u.clone()), ctx);
                }
                let is_active = cur_track_id.as_deref() == Some(t.id.as_str());
                let (row_rect, row_resp) =
                    ui.allocate_exact_size(Vec2::new(table_w, 54.0), Sense::click());
                if row_resp.hovered() {
                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                }
                let bg = if is_active {
                    Color32::from_rgba_unmultiplied(217, 119, 6, 26)
                } else if row_resp.hovered() {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 14)
                } else {
                    Color32::TRANSPARENT
                };
                let p = ui.painter();
                p.rect_filled(row_rect, CornerRadius::same(10), bg);
                if is_active {
                    p.rect_stroke(
                        row_rect,
                        CornerRadius::same(10),
                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(245, 158, 11, 90)),
                        StrokeKind::Inside,
                    );
                }
                // # index
                p.text(
                    Pos2::new(row_rect.left() + 18.0, row_rect.center().y),
                    egui::Align2::CENTER_CENTER,
                    format!("{:02}", idx + 1),
                    FontId::monospace(11.0),
                    if is_active { ACCENT_GOLD } else { TEXT_DIMMED },
                );
                // 40×40 cover
                let cov_rect = Rect::from_min_size(
                    Pos2::new(row_rect.left() + 36.0, row_rect.top() + 7.0),
                    Vec2::splat(40.0),
                );
                if let Some(tid) = t.cover.as_ref().and_then(|u| self.covers.get(u)).map(|tx| tx.id()) {
                    paint_rounded_image(p, cov_rect, tid, 8);
                } else {
                    p.rect_filled(cov_rect, CornerRadius::same(8), SURFACE_CARD);
                    paint_icon(ui, p, cov_rect.center(), 13.0, IconKind::Play, TEXT_DIMMED);
                }
                // Duration right
                let dur_str = t.duration.map(|d| format_time(d as f64)).unwrap_or_default();
                p.text(
                    Pos2::new(row_rect.right() - 40.0, row_rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    dur_str,
                    FontId::monospace(11.0),
                    if is_active { ACCENT_GOLD } else { TEXT_MUTED },
                );
                // Title & artist
                let text_rect = Rect::from_min_max(
                    Pos2::new(cov_rect.right() + 12.0, row_rect.top() + 8.0),
                    Pos2::new(row_rect.right() - 96.0, row_rect.bottom() - 8.0),
                );
                let mut t_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(text_rect)
                        .layout(Layout::top_down(Align::Min)),
                );
                t_ui.add(
                    egui::Label::new(
                        RichText::new(&t.name)
                            .strong()
                            .size(13.0)
                            .color(if is_active { ACCENT_GOLD } else { TEXT_MAIN }),
                    )
                    .truncate(),
                );
                t_ui.add(
                    egui::Label::new(RichText::new(&t.artist).size(11.5).color(TEXT_MUTED))
                        .truncate(),
                );
                // Swipe/reveal More & Hapus actions (Req 6)
                let swipe_key = format!("pl:{pl_id}:{idx}");
                let is_swiped = self.swipe_open_key.as_deref() == Some(swipe_key.as_str());
                let more_rect = Rect::from_center_size(
                    Pos2::new(row_rect.right() - if is_swiped { 52.0 } else { 18.0 }, row_rect.center().y),
                    Vec2::splat(24.0),
                );
                let mut act_clicked = false;
                let mut more_ui = ui.new_child(egui::UiBuilder::new().max_rect(more_rect));
                let more_resp = glisse_icon_button(
                    &mut more_ui,
                    ("pl_more_track", idx),
                    IconKind::More,
                    Vec2::splat(24.0),
                    GlisseVariant::Ghost,
                )
                .on_hover_text("Opsi lainnya");
                if more_resp.clicked() {
                    act_clicked = true;
                    self.swipe_open_key = if is_swiped { None } else { Some(swipe_key.clone()) };
                }
                let liked_now = self.library.is_liked(&t.id);
                let menu_cov = t.cover.as_ref().and_then(|u| self.covers.get(u)).map(|tx| tx.id());
                let mut show_menu = |ui: &mut Ui| {
                    style_glass_context_menu(ui);
                    context_menu_header(ui, &t.name, &t.artist, t.duration, menu_cov);
                    if !is_active {
                        if context_menu_row(ui, IconKind::Play, "Putar sekarang", None, false) {
                            play_idx = Some(idx);
                            ui.close();
                        }
                    }
                    if context_menu_row(ui, IconKind::Next, "Putar selanjutnya", None, false) {
                        ctx_play_next = Some(t.clone());
                        ui.close();
                    }
                    if context_menu_row(ui, IconKind::AddQueue, "Tambahkan ke antrean", None, false) {
                        ctx_enqueue = Some(t.clone());
                        ui.close();
                    }
                    context_menu_divider(ui);
                    if context_menu_row(
                        ui,
                        IconKind::Favorite,
                        if liked_now { "Disukai (Hapus)" } else { "Suka lagu" },
                        liked_now.then_some(GLASS_TERRACOTTA),
                        false,
                    ) {
                        ctx_like = Some(t.clone());
                        ui.close();
                    }
                    if context_menu_row(
                        ui,
                        IconKind::AddPlaylist,
                        "Tambahkan ke playlist",
                        Some(ACCENT_GOLD),
                        true,
                    ) {
                        ctx_add_pl = Some(t.clone());
                        ui.close();
                    }
                };
                row_resp.context_menu(&mut show_menu);
                more_resp.context_menu(&mut show_menu);

                if is_swiped {
                    let rm_rect = Rect::from_center_size(
                        Pos2::new(row_rect.right() - 20.0, row_rect.center().y),
                        Vec2::splat(26.0),
                    );
                    let mut rm_ui = ui.new_child(egui::UiBuilder::new().max_rect(rm_rect));
                    if glisse_icon_button(
                        &mut rm_ui,
                        ("pl_rm_track", idx),
                        IconKind::Clear,
                        Vec2::splat(26.0),
                        GlisseVariant::Filled(GLASS_TERRACOTTA),
                    )
                    .on_hover_text("Hapus dari playlist")
                    .clicked()
                    {
                        act_clicked = true;
                        remove_idx = Some(idx);
                        self.swipe_open_key = None;
                    }
                }
                if row_resp.clicked() && !act_clicked {
                    play_idx = Some(idx);
                }
                ui.add_space(2.0);
            }
        }

        if open_edit {
            self.new_pl_name = pl.name.clone();
            self.new_pl_desc = pl.description.clone();
            self.new_pl_cover_path = pl.cover_path.clone();
            self.new_pl_seed_tracks.clear();
            self.playlist_modal = PlaylistModal::Edit {
                playlist_id: pl_id.to_string(),
            };
        } else if delete_pl {
            self.library.delete_playlist(pl_id);
            let _ = save_library(&self.library_path, &self.library);
            self.view = ActiveView::Library;
            self.show_toast("Playlist dihapus");
        } else if enqueue_all {
            let count = pl.tracks.len();
            self.queue.extend(pl.tracks);
            self.original_queue = self.queue.clone();
            if self.queue_index.is_none() && !self.queue.is_empty() {
                self.queue_index = Some(0);
            }
            self.save_prefs();
            self.sync_auto_advance();
            self.show_toast(format!("{count} lagu ditambahkan ke antrean"));
        } else if play_shuffled {
            let mut list = pl.tracks;
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos() as usize)
                .unwrap_or(17);
            for i in (1..list.len()).rev() {
                let j = (seed.wrapping_mul(i + 31) ^ i) % (i + 1);
                list.swap(i, j);
            }
            self.set_queue(list, 0);
            self.start_current_track(0.0, true, ctx.clone());
        } else if let Some(i) = remove_idx {
            self.library.remove_track_from_playlist(pl_id, i);
            let _ = save_library(&self.library_path, &self.library);
        } else if let Some(i) = play_idx {
            // Req 7: Toggle if already playing; jump if Queue already contains the full playlist; otherwise sync Queue to pl.tracks
            if let Some(clicked_track) = pl.tracks.get(i) {
                let queue_has_all_pl_tracks = !pl.tracks.is_empty()
                    && self.queue.len() == pl.tracks.len()
                    && pl
                        .tracks
                        .iter()
                        .all(|pt| self.queue.iter().any(|qt| qt.id == pt.id));
                if cur_track_id.as_deref() == Some(clicked_track.id.as_str())
                    && queue_has_all_pl_tracks
                {
                    let snap = self.media.snapshot();
                    self.toggle_play(&snap, ctx);
                } else if queue_has_all_pl_tracks {
                    if let Some(qi) = self.queue.iter().position(|q| q.id == clicked_track.id) {
                        self.queue_index = Some(qi);
                        self.save_prefs();
                        self.start_current_track(0.0, true, ctx.clone());
                    } else {
                        self.set_queue(pl.tracks, i);
                        self.start_current_track(0.0, true, ctx.clone());
                    }
                } else {
                    self.set_queue(pl.tracks, i);
                    self.start_current_track(0.0, true, ctx.clone());
                }
            }
        }
        if let Some(t) = ctx_play_next {
            self.enqueue_track(t, true, ctx);
        }
        if let Some(t) = ctx_enqueue {
            self.enqueue_track(t, false, ctx);
        }
        if let Some(t) = ctx_like {
            let liked = self.library.toggle_like(t);
            let _ = save_library(&self.library_path, &self.library);
            self.show_toast(if liked {
                "Ditambahkan ke Lagu Disukai"
            } else {
                "Dihapus dari Lagu Disukai"
            });
        }
        if let Some(t) = ctx_add_pl {
            self.playlist_modal = PlaylistModal::AddTrack { track: t };
        }
    }

    fn render_playlist_modal(&mut self, ctx: &egui::Context) -> bool {
        let modal_key: u8 = match self.playlist_modal {
            PlaylistModal::None => {
                self.pl_modal_last_key = 0;
                self.pl_modal_open_at = None;
                self.pl_modal_closing_at = None;
                self.pl_modal_anim_w = 0.0;
                return false;
            }
            PlaylistModal::Create => 1,
            PlaylistModal::Edit { .. } => 2,
            PlaylistModal::AddTrack { .. } => 3,
            PlaylistModal::Status { .. } => 4,
        };
        let now = Instant::now();
        if modal_key != self.pl_modal_last_key {
            if self.pl_modal_last_key == 0 {
                self.pl_modal_open_at = Some(now);
            }
            self.pl_modal_closing_at = None;
            self.pl_modal_swap_at = now;
            self.pl_modal_last_key = modal_key;
        }
        let mut close_factor = 1.0_f32;
        let mut close_drop = 0.0_f32;
        let mut closing_active = false;
        if let Some(closing_at) = self.pl_modal_closing_at {
            let ct = (closing_at.elapsed().as_secs_f32() / 0.16).clamp(0.0, 1.0);
            if ct >= 1.0 {
                self.playlist_modal = PlaylistModal::None;
                self.pl_modal_closing_at = None;
                self.pl_modal_last_key = 0;
                self.pl_modal_open_at = None;
                self.pl_modal_anim_w = 0.0;
                self.add_pl_query.clear();
                return false;
            }
            close_factor = 1.0 - ct.powi(2);
            close_drop = ct.powi(2) * 14.0;
            closing_active = true;
        }
        let open_elapsed = self.pl_modal_open_at.map(|t| t.elapsed().as_secs_f32()).unwrap_or(1.0);
        let scrim_t = (open_elapsed / 0.18).clamp(0.0, 1.0);
        let scrim_ease = (1.0 - (1.0 - scrim_t).powi(3)) * close_factor;
        let swap_t = (self.pl_modal_swap_at.elapsed().as_secs_f32() / 0.26).clamp(0.0, 1.0);
        let swap_ease = (1.0 - (1.0 - swap_t).powi(5)) * close_factor;
        let y_off = (1.0 - (1.0 - (1.0 - swap_t).powi(5))) * 14.0 + close_drop;
        let mut request_dismiss = false;

        let screen = ctx.content_rect();
        egui::Area::new(Id::unique("nada_pl_modal_scrim"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(6, 7, 11, (175.0 * scrim_ease) as u8),
                );
                if !closing_active && (resp.clicked() || ctx.input(|i| i.key_pressed(egui::Key::Escape))) {
                    request_dismiss = true;
                }
            });

        let target_modal_w = match self.playlist_modal {
            PlaylistModal::Create | PlaylistModal::Edit { .. } => {
                (screen.width() - 32.0).clamp(320.0, 540.0)
            }
            PlaylistModal::AddTrack { .. } => (screen.width() - 32.0).clamp(310.0, 400.0),
            _ => (screen.width() - 32.0).clamp(290.0, 420.0),
        };
        let modal_w = if self.pl_modal_anim_w <= 1.0 {
            self.pl_modal_anim_w = target_modal_w;
            target_modal_w
        } else {
            let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
            let diff = target_modal_w - self.pl_modal_anim_w;
            if diff.abs() > 0.5 {
                let alpha = 1.0 - (-18.0 * dt).exp();
                self.pl_modal_anim_w += diff * alpha;
                ctx.request_repaint();
                self.pl_modal_anim_w
            } else {
                self.pl_modal_anim_w = target_modal_w;
                target_modal_w
            }
        };
        if scrim_t < 1.0 || swap_t < 1.0 || closing_active {
            ctx.request_repaint();
        }
        let state = self.playlist_modal.clone();
        egui::Area::new(Id::unique("nada_pl_modal_card"))
            .order(Order::Tooltip)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::new(0.0, y_off))
            .constrain_to(screen)
            .show(ctx, |ui| {
                ui.set_width(modal_w);
                let bg_idx = ui.painter().add(Shape::Noop);
                let inner = Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .corner_radius(CornerRadius::same(20))
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.multiply_opacity(swap_ease);
                        match state {
                        PlaylistModal::None => {}
                        PlaylistModal::Create | PlaylistModal::Edit { .. } => {
                            let edit_id = match &state {
                                PlaylistModal::Edit { playlist_id } => Some(playlist_id.clone()),
                                _ => None,
                            };
                            let is_edit = edit_id.is_some();
                            // ── Header with eyebrow + circular close button ──
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.label(
                                        RichText::new("PUSTAKA NADA")
                                            .monospace()
                                            .size(9.5)
                                            .color(ACCENT_GOLD),
                                    );
                                    ui.label(
                                        RichText::new(if is_edit {
                                            self.language.strings().modal_edit_pl_title
                                        } else {
                                            self.language.strings().modal_create_pl_title
                                        })
                                        .strong()
                                        .size(18.0)
                                        .color(TEXT_MAIN),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if glisse_icon_button(
                                        ui,
                                        "pl_create_x_btn",
                                        IconKind::Clear,
                                        Vec2::splat(28.0),
                                        GlisseVariant::Glass,
                                    )
                                    .on_hover_text("Tutup")
                                    .clicked()
                                    {
                                        request_dismiss = true;
                                    }
                                });
                            });
                            ui.add_space(6.0);
                            context_menu_divider(ui);
                            ui.add_space(10.0);

                            // ── Dynamic Cover Upload Tile (matches Name/Description form height) + Form ──
                            let custom_tex_id = self
                                .new_pl_cover_path
                                .clone()
                                .and_then(|p| self.ensure_local_cover_tex(&p, ctx));
                            let seed_cov_url = self
                                .new_pl_seed_tracks
                                .iter()
                                .find_map(|t| t.cover.clone());
                            let preview_tex_id = custom_tex_id.or_else(|| {
                                seed_cov_url
                                    .as_ref()
                                    .and_then(|u| self.covers.get(u))
                                    .map(|tx| tx.id())
                            });
                            let wide_modal = modal_w >= 430.0;
                            let mut pick_cover = false;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 14.0;
                                let max_cov = if wide_modal { 148.0 } else { 126.0 };
                                let cov_sz = self.pl_form_col_h.clamp(88.0, max_cov);
                                let (cov_r, cov_resp) =
                                    ui.allocate_exact_size(Vec2::splat(cov_sz), Sense::click());
                                if cov_resp.hovered() {
                                    ctx.set_cursor_icon(CursorIcon::PointingHand);
                                }
                                if let Some(tid) = preview_tex_id {
                                    paint_rounded_image(ui.painter(), cov_r, tid, 12);
                                } else {
                                    ui.painter().rect_filled(
                                        cov_r,
                                        CornerRadius::same(12),
                                        SURFACE_PANEL,
                                    );
                                    paint_icon(
                                        ui,
                                        ui.painter(),
                                        cov_r.center() - Vec2::new(0.0, 13.0),
                                        24.0,
                                        IconKind::Library,
                                        ACCENT_GOLD,
                                    );
                                }
                                // Upload overlay pill at bottom of cover tile
                                let overlay_alpha = if cov_resp.hovered() { 185 } else { 145 };
                                let band = Rect::from_min_max(
                                    Pos2::new(cov_r.left(), cov_r.bottom() - 26.0),
                                    cov_r.max,
                                );
                                ui.painter().rect_filled(
                                    band,
                                    CornerRadius {
                                        nw: 0,
                                        ne: 0,
                                        sw: 12,
                                        se: 12,
                                    },
                                    Color32::from_rgba_unmultiplied(10, 11, 16, overlay_alpha),
                                );
                                ui.painter().text(
                                    band.center(),
                                    egui::Align2::CENTER_CENTER,
                                    if custom_tex_id.is_some() {
                                        if cov_sz < 100.0 { "Ganti" } else { "Ganti Sampul" }
                                    } else {
                                        if cov_sz < 100.0 { "Unggah" } else { "Unggah Sampul" }
                                    },
                                    FontId::proportional(if cov_sz < 100.0 { 9.5 } else { 10.0 }),
                                    if cov_resp.hovered() {
                                        ACCENT_GOLD
                                    } else {
                                        TEXT_MAIN
                                    },
                                );
                                ui.painter().rect_stroke(
                                    cov_r,
                                    CornerRadius::same(12),
                                    Stroke::new(
                                        1.0,
                                        if cov_resp.hovered() {
                                            ACCENT_GOLD
                                        } else {
                                            Color32::from_rgba_unmultiplied(255, 255, 255, 28)
                                        },
                                    ),
                                    StrokeKind::Inside,
                                );
                                if cov_resp.on_hover_text("Pilih gambar sampul (PNG, JPG, WEBP)").clicked() {
                                    pick_cover = true;
                                }

                                let form_resp = ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    ui.label(
                                        RichText::new("Nama Playlist")
                                            .size(11.5)
                                            .strong()
                                            .color(TEXT_MAIN),
                                    );
                                    Frame::new()
                                        .fill(SURFACE_PANEL)
                                        .stroke(Stroke::new(
                                            1.0,
                                            if self.new_pl_name.trim().is_empty() {
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 26)
                                            } else {
                                                ACCENT_GOLD
                                            },
                                        ))
                                        .corner_radius(CornerRadius::same(12))
                                        .inner_margin(Margin::symmetric(12, 7))
                                        .show(ui, |ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut self.new_pl_name)
                                                    .hint_text("Contoh: Senja di Jakarta")
                                                    .margin(Vec2::ZERO)
                                                    .frame(Frame::NONE)
                                                    .desired_width(ui.available_width())
                                                    .text_color(TEXT_MAIN),
                                            );
                                        });
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new("Deskripsi (opsional)")
                                            .size(11.5)
                                            .color(TEXT_MUTED),
                                    );
                                    Frame::new()
                                        .fill(SURFACE_PANEL)
                                        .stroke(Stroke::new(
                                            1.0,
                                            Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                                        ))
                                        .corner_radius(CornerRadius::same(12))
                                        .inner_margin(Margin::symmetric(12, 7))
                                        .show(ui, |ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut self.new_pl_desc)
                                                    .hint_text("Suasana atau tema playlist…")
                                                    .margin(Vec2::ZERO)
                                                    .frame(Frame::NONE)
                                                    .desired_width(ui.available_width())
                                                    .text_color(TEXT_MAIN),
                                            );
                                        });
                                });
                                let measured_h = form_resp.response.rect.height();
                                if measured_h > 40.0 && (measured_h - self.pl_form_col_h).abs() > 0.5 {
                                    self.pl_form_col_h = measured_h;
                                    ctx.request_repaint();
                                }
                            });
                            if pick_cover {
                                if let Some(path) = self.pick_playlist_cover_file(ctx) {
                                    self.new_pl_cover_path = Some(path);
                                }
                            }

                            // ── Tambahkan Lagu Cepat (Seed tracks from queue / liked / home) ──
                            let mut quick_pool: Vec<Track> = Vec::new();
                            for t in self.queue.iter().chain(self.library.liked_tracks.iter()) {
                                if !quick_pool.iter().any(|x| x.id == t.id) {
                                    quick_pool.push(t.clone());
                                }
                                if quick_pool.len() >= 4 {
                                    break;
                                }
                            }
                            if !quick_pool.is_empty() {
                                ui.add_space(16.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Tambahkan Lagu Cepat")
                                            .size(11.5)
                                            .strong()
                                            .color(TEXT_MUTED),
                                    );
                                    if !self.new_pl_seed_tracks.is_empty() {
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} dipilih",
                                                    self.new_pl_seed_tracks.len()
                                                ))
                                                .size(10.5)
                                                .color(STATUS_JADE),
                                            );
                                        });
                                    }
                                });
                                ui.add_space(6.0);
                                Frame::new()
                                    .fill(SURFACE_PANEL)
                                    .stroke(Stroke::new(
                                        1.0,
                                        Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                                    ))
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(Margin::same(6))
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 0.0;
                                        for (qi, qt) in quick_pool.iter().enumerate() {
                                            let selected = self
                                                .new_pl_seed_tracks
                                                .iter()
                                                .any(|x| x.id == qt.id);
                                            if let Some(u) = &qt.cover {
                                                self.request_cover(&Some(u.clone()), ctx);
                                            }
                                            let q_cov = qt
                                                .cover
                                                .as_ref()
                                                .and_then(|u| self.covers.get(u))
                                                .map(|tx| tx.id());
                                            let (rr, rresp) = ui.allocate_exact_size(
                                                Vec2::new(ui.available_width(), 48.0),
                                                Sense::click(),
                                            );
                                            if rresp.hovered() {
                                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                                            }
                                            {
                                                let p = ui.painter();
                                                if rresp.hovered() {
                                                    p.rect_filled(
                                                        rr,
                                                        CornerRadius::same(8),
                                                        Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                                                    );
                                                }
                                                let c_rect = Rect::from_min_size(
                                                    Pos2::new(rr.left() + 6.0, rr.center().y - 18.0),
                                                    Vec2::splat(36.0),
                                                );
                                                if let Some(tid) = q_cov {
                                                    paint_rounded_image(p, c_rect, tid, 7);
                                                } else {
                                                    p.rect_filled(
                                                        c_rect,
                                                        CornerRadius::same(7),
                                                        SURFACE_CARD,
                                                    );
                                                }
                                            }
                                            let tx_rect = Rect::from_min_max(
                                                Pos2::new(rr.left() + 52.0, rr.center().y - 16.0),
                                                Pos2::new(rr.right() - 42.0, rr.center().y + 16.0),
                                            );
                                            let mut tui = ui.new_child(
                                                egui::UiBuilder::new()
                                                    .max_rect(tx_rect)
                                                    .layout(Layout::top_down(Align::Min)),
                                            );
                                            tui.spacing_mut().item_spacing.y = 1.0;
                                            tui.add(
                                                egui::Label::new(
                                                    RichText::new(&qt.name)
                                                        .strong()
                                                        .size(12.0)
                                                        .color(TEXT_MAIN),
                                                )
                                                .truncate(),
                                            );
                                            tui.add(
                                                egui::Label::new(
                                                    RichText::new(&qt.artist)
                                                        .size(10.5)
                                                        .color(TEXT_MUTED),
                                                )
                                                .truncate(),
                                            );
                                            // Crisp centered geometric vector circle toggle (exact 6px right inset)
                                            let c = Pos2::new(rr.right() - 18.0, rr.center().y);
                                            let p = ui.painter();
                                            p.circle_filled(
                                                c,
                                                12.0,
                                                if selected {
                                                    ACCENT_BRASS
                                                } else if rresp.hovered() {
                                                    Color32::from_rgba_unmultiplied(255, 255, 255, 24)
                                                } else {
                                                    SURFACE_CARD
                                                },
                                            );
                                            if !selected {
                                                p.circle_stroke(
                                                    c,
                                                    12.0,
                                                    Stroke::new(
                                                        1.0,
                                                        Color32::from_rgba_unmultiplied(
                                                            255, 255, 255,
                                                            if rresp.hovered() { 42 } else { 22 },
                                                        ),
                                                    ),
                                                );
                                            }
                                            if selected {
                                                // Centered geometric vector checkmark
                                                let ck_stroke = Stroke::new(2.0, BG_STUDIO);
                                                p.line_segment(
                                                    [
                                                        Pos2::new(c.x - 4.5, c.y + 0.3),
                                                        Pos2::new(c.x - 1.2, c.y + 3.6),
                                                    ],
                                                    ck_stroke,
                                                );
                                                p.line_segment(
                                                    [
                                                        Pos2::new(c.x - 1.2, c.y + 3.6),
                                                        Pos2::new(c.x + 4.8, c.y - 3.4),
                                                    ],
                                                    ck_stroke,
                                                );
                                            } else {
                                                // Centered geometric vector '+'
                                                let pl_col = if rresp.hovered() { TEXT_MAIN } else { TEXT_MUTED };
                                                let pl_stroke = Stroke::new(1.75, pl_col);
                                                p.line_segment(
                                                    [Pos2::new(c.x - 4.5, c.y), Pos2::new(c.x + 4.5, c.y)],
                                                    pl_stroke,
                                                );
                                                p.line_segment(
                                                    [Pos2::new(c.x, c.y - 4.5), Pos2::new(c.x, c.y + 4.5)],
                                                    pl_stroke,
                                                );
                                            }
                                            if rresp.clicked() {
                                                if selected {
                                                    self.new_pl_seed_tracks
                                                        .retain(|x| x.id != qt.id);
                                                } else {
                                                    self.new_pl_seed_tracks.push(qt.clone());
                                                }
                                            }
                                            if qi + 1 < quick_pool.len() {
                                                p.line_segment(
                                                    [
                                                        Pos2::new(rr.left() + 52.0, rr.bottom()),
                                                        Pos2::new(rr.right() - 6.0, rr.bottom()),
                                                    ],
                                                    Stroke::new(
                                                        1.0,
                                                        Color32::from_rgba_unmultiplied(255, 255, 255, 14),
                                                    ),
                                                );
                                            }
                                        }
                                    });
                            }

                            ui.add_space(14.0);
                            context_menu_divider(ui);
                            ui.add_space(10.0);
                            let btn_label = if is_edit {
                                self.language.strings().modal_save_changes
                            } else {
                                self.language.strings().modal_create_pl_cta
                            };
                            if glisse_button(
                                ui,
                                "pl_create_save_btn",
                                btn_label,
                                Vec2::new(ui.available_width(), 40.0),
                                GlisseVariant::Filled(ACCENT_BRASS),
                            )
                            .clicked()
                            {
                                if let Some(eid) = edit_id.clone() {
                                    let cp = self.new_pl_cover_path.clone();
                                    match self.library.update_playlist(
                                        &eid,
                                        &self.new_pl_name,
                                        &self.new_pl_desc,
                                        cp,
                                    ) {
                                        Ok(()) => {
                                            let _ = save_library(
                                                &self.library_path,
                                                &self.library,
                                            );
                                            self.new_pl_cover_path = None;
                                            self.playlist_modal = PlaylistModal::None;
                                            self.show_toast("Perubahan playlist disimpan");
                                        }
                                        Err(err) => {
                                            self.show_toast(err);
                                        }
                                    }
                                } else {
                                    match self.library.create_playlist(
                                        &self.new_pl_name,
                                        &self.new_pl_desc,
                                    ) {
                                        Ok(new_id) => {
                                            if let Some(cp) = self.new_pl_cover_path.take() {
                                                if let Some(pl) = self
                                                    .library
                                                    .playlists
                                                    .iter_mut()
                                                    .find(|p| p.id == new_id)
                                                {
                                                    pl.cover_path = Some(cp);
                                                }
                                            }
                                            let seeds =
                                                std::mem::take(&mut self.new_pl_seed_tracks);
                                            let cov = seeds
                                                .iter()
                                                .find_map(|t| t.cover.clone());
                                            let count = seeds.len();
                                            for s in seeds {
                                                let _ = self
                                                    .library
                                                    .add_track_to_playlist(&new_id, s);
                                            }
                                            let _ = save_library(
                                                &self.library_path,
                                                &self.library,
                                            );
                                            let created_name =
                                                self.new_pl_name.trim().to_string();
                                            self.playlist_modal = PlaylistModal::Status {
                                                ok: true,
                                                title: "Playlist Berhasil Dibuat".to_string(),
                                                body: format!(
                                                    "Playlist \"{created_name}\" sudah ditambahkan ke Pustaka Anda dan siap diputar."
                                                ),
                                                playlist_id: Some(new_id),
                                                playlist_name: Some(created_name),
                                                track_count: count,
                                                cover_url: cov,
                                            };
                                        }
                                        Err(err) => {
                                            self.playlist_modal = PlaylistModal::Status {
                                                ok: false,
                                                title: "Gagal Membuat Playlist".to_string(),
                                                body: err,
                                                playlist_id: None,
                                                playlist_name: None,
                                                track_count: 0,
                                                cover_url: None,
                                            };
                                        }
                                    }
                                }
                            }
                        }
                        PlaylistModal::AddTrack { track } => {
                            let cov_url = track.cover.clone();
                            let cov_tex = cov_url.as_ref().and_then(|u| self.covers.get(u));
                            let in_count = self
                                .library
                                .playlists
                                .iter()
                                .filter(|p| p.tracks.iter().any(|t| t.id == track.id))
                                .count();

                            // ── Header (28px): Title + 28×28 circular glass close button ──
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(self.language.strings().modal_add_pl_title)
                                        .strong()
                                        .size(16.0)
                                        .color(TEXT_MAIN),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if glisse_icon_button(
                                        ui,
                                        "add_pl_x_btn",
                                        IconKind::Clear,
                                        Vec2::splat(28.0),
                                        GlisseVariant::Glass,
                                    )
                                    .on_hover_text("Tutup")
                                    .clicked()
                                    {
                                        request_dismiss = true;
                                    }
                                });
                            });
                            ui.add_space(10.0);

                            // ── Lightweight Track Context Strip (compact 22px pill painted at exact vertical center) ──
                            let strip_resp = Frame::new()
                                .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 10))
                                .corner_radius(CornerRadius::same(12))
                                .inner_margin(Margin::symmetric(10, 9))
                                .show(ui, |ui| {
                                    ui.set_width((ui.available_width()).max(160.0));
                                    ui.horizontal(|ui| {
                                        ui.set_height(36.0);
                                        ui.spacing_mut().item_spacing.x = 10.0;
                                        let (cov_r, _) =
                                            ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                                        if let Some(tex) = cov_tex {
                                            paint_rounded_image(ui.painter(), cov_r, tex.id(), 7);
                                        } else {
                                            ui.painter().rect_filled(
                                                cov_r,
                                                CornerRadius::same(7),
                                                SURFACE_CARD,
                                            );
                                            paint_icon(
                                                ui,
                                                ui.painter(),
                                                cov_r.center(),
                                                13.0,
                                                IconKind::Play,
                                                TEXT_DIMMED,
                                            );
                                        }
                                        let chip_reserve = if in_count > 0 { 92.0 } else { 4.0 };
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 1.0;
                                            ui.set_max_width(
                                                (ui.available_width() - chip_reserve).max(80.0),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&track.name)
                                                        .strong()
                                                        .size(13.0)
                                                        .color(TEXT_MAIN),
                                                )
                                                .truncate(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&track.artist)
                                                        .size(11.5)
                                                        .color(TEXT_MUTED),
                                                )
                                                .truncate(),
                                            );
                                        });
                                    });
                                });
                            if in_count > 0 {
                                let sr = strip_resp.response.rect;
                                let chip_txt = format!("Di {} playlist", in_count);
                                let chip_w = (chip_txt.len() as f32 * 5.8 + 18.0).clamp(74.0, 108.0);
                                let chip_r = Rect::from_center_size(
                                    Pos2::new(sr.right() - 10.0 - chip_w * 0.5, sr.center().y),
                                    Vec2::new(chip_w, 22.0),
                                );
                                let p = ui.painter();
                                p.rect_filled(
                                    chip_r,
                                    CornerRadius::same(11),
                                    Color32::from_rgba_unmultiplied(16, 185, 129, 34),
                                );
                                p.rect_stroke(
                                    chip_r,
                                    CornerRadius::same(11),
                                    Stroke::new(
                                        1.0,
                                        Color32::from_rgba_unmultiplied(16, 185, 129, 68),
                                    ),
                                    StrokeKind::Inside,
                                );
                                p.text(
                                    chip_r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    chip_txt,
                                    FontId::proportional(10.5),
                                    STATUS_JADE,
                                );
                            }

                            ui.add_space(16.0);
                            if self.library.playlists.is_empty() {
                                // ── Empty state (Stitch Panel 03): centered icon + text + single solid brass CTA ──
                                Frame::new()
                                    .fill(Color32::from_rgba_unmultiplied(16, 17, 24, 195))
                                    .stroke(Stroke::new(
                                        1.0,
                                        Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                                    ))
                                    .corner_radius(CornerRadius::same(14))
                                    .inner_margin(Margin::symmetric(18, 22))
                                    .show(ui, |ui| {
                                        ui.set_width((ui.available_width()).max(160.0));
                                        ui.vertical_centered(|ui| {
                                            let (icon_r, _) = ui.allocate_exact_size(
                                                Vec2::splat(44.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().circle_filled(
                                                icon_r.center(),
                                                22.0,
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 14),
                                            );
                                            paint_icon(
                                                ui,
                                                ui.painter(),
                                                icon_r.center(),
                                                18.0,
                                                IconKind::AddPlaylist,
                                                TEXT_MUTED,
                                            );
                                            ui.add_space(10.0);
                                            ui.label(
                                                RichText::new(
                                                    "Belum ada playlist lokal. Buat playlist baru untuk menyimpan lagu ini.",
                                                )
                                                .size(12.0)
                                                .color(TEXT_MUTED),
                                            );
                                            ui.add_space(14.0);
                                            if glisse_icon_text_button(
                                                ui,
                                                "add_pl_empty_new_btn",
                                                IconKind::AddPlaylist,
                                                "Buat Playlist Baru",
                                                Vec2::new(172.0, 34.0),
                                                GlisseVariant::Filled(ACCENT_BRASS),
                                            )
                                            .clicked()
                                            {
                                                self.new_pl_name.clear();
                                                self.new_pl_desc.clear();
                                                self.new_pl_cover_path = None;
                                                self.new_pl_seed_tracks = vec![track.clone()];
                                                self.add_pl_query.clear();
                                                self.playlist_modal = PlaylistModal::Create;
                                            }
                                        });
                                    });
                            } else {
                                // ── Conditional Quick Filter (only when >4 playlists) ──
                                let total_pls = self.library.playlists.len();
                                if total_pls > 4 {
                                    Frame::new()
                                        .fill(SURFACE_PANEL)
                                        .stroke(Stroke::new(
                                            1.0,
                                            Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                                        ))
                                        .corner_radius(CornerRadius::same(10))
                                        .inner_margin(Margin::symmetric(10, 6))
                                        .show(ui, |ui| {
                                            ui.set_width((ui.available_width()).max(140.0));
                                            ui.horizontal(|ui| {
                                                ui.set_height(22.0);
                                                let (ir, _) = ui.allocate_exact_size(
                                                    Vec2::splat(14.0),
                                                    Sense::hover(),
                                                );
                                                paint_icon(
                                                    ui,
                                                    ui.painter(),
                                                    ir.center(),
                                                    13.0,
                                                    IconKind::Search,
                                                    TEXT_DIMMED,
                                                );
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.add_pl_query,
                                                    )
                                                    .frame(Frame::NONE)
                                                    .margin(Vec2::ZERO)
                                                    .desired_width(ui.available_width())
                                                    .hint_text("Cari playlist...")
                                                    .font(FontId::proportional(12.0))
                                                    .text_color(TEXT_MAIN),
                                                );
                                            });
                                        });
                                    ui.add_space(10.0);
                                }

                                let q_lower = self.add_pl_query.trim().to_lowercase();
                                let filtered_indices: Vec<usize> = self
                                    .library
                                    .playlists
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, pl)| {
                                        q_lower.is_empty()
                                            || pl.name.to_lowercase().contains(&q_lower)
                                    })
                                    .map(|(i, _)| i)
                                    .collect();

                                // ── Section Header: clean sans-serif uppercase + live count ──
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("PLAYLIST LOKAL")
                                            .strong()
                                            .size(10.5)
                                            .color(Color32::from_rgb(139, 139, 150)),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let count_txt = if q_lower.is_empty() {
                                            format!("{} playlist", total_pls)
                                        } else {
                                            format!("{} dari {}", filtered_indices.len(), total_pls)
                                        };
                                        ui.label(
                                            RichText::new(count_txt)
                                                .size(11.0)
                                                .color(TEXT_DIMMED),
                                        );
                                    });
                                });
                                ui.add_space(8.0);

                                // ── Uniform 52px Multi-Select Toggle Rows (Stitch Panel 02) ──
                                let local_covs: Vec<String> = filtered_indices
                                    .iter()
                                    .filter_map(|&i| self.library.playlists[i].cover_path.clone())
                                    .collect();
                                for cp in local_covs {
                                    let _ = self.ensure_local_cover_tex(&cp, ctx);
                                }
                                let mut toggle_target: Option<(String, String, bool)> = None;
                                let mut covers_to_fetch: Vec<String> = Vec::new();
                                let list_max_h = (screen.height() - 300.0).clamp(140.0, 264.0);
                                egui::ScrollArea::vertical()
                                    .id_salt("add_pl_list_scroll")
                                    .max_height(list_max_h)
                                    .show(ui, |ui| {
                                        if filtered_indices.is_empty() {
                                            ui.add_space(16.0);
                                            ui.vertical_centered(|ui| {
                                                ui.label(
                                                    RichText::new(
                                                        "Tidak ada playlist yang cocok",
                                                    )
                                                    .size(12.0)
                                                    .color(TEXT_DIMMED),
                                                );
                                            });
                                            ui.add_space(16.0);
                                            return;
                                        }
                                        for pl_idx in &filtered_indices {
                                            let pl = &self.library.playlists[*pl_idx];
                                            let already_in =
                                                pl.tracks.iter().any(|t| t.id == track.id);
                                            let pl_track_cov =
                                                pl.tracks.iter().find_map(|t| t.cover.clone());
                                            if pl.cover_path.is_none() {
                                                if let Some(u) = &pl_track_cov {
                                                    if !self.covers.contains_key(u)
                                                        && !self.pending_covers.contains(u)
                                                    {
                                                        covers_to_fetch.push(u.clone());
                                                    }
                                                }
                                            }
                                            let pl_cov_tex = pl
                                                .cover_path
                                                .as_ref()
                                                .and_then(|cp| {
                                                    self.covers.get(&format!("local_cover:{cp}"))
                                                })
                                                .or_else(|| {
                                                    pl_track_cov
                                                        .as_ref()
                                                        .and_then(|u| self.covers.get(u))
                                                })
                                                .map(|tx| tx.id());
                                            let row_w = ui.available_width();
                                            let (r, resp) = ui.allocate_exact_size(
                                                Vec2::new(row_w, 56.0),
                                                Sense::click(),
                                            );
                                            if resp.hovered() {
                                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                            }
                                            let bg = if already_in {
                                                if resp.hovered() {
                                                    Color32::from_rgba_unmultiplied(16, 185, 129, 24)
                                                } else {
                                                    Color32::from_rgba_unmultiplied(16, 185, 129, 15)
                                                }
                                            } else if resp.hovered() {
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 16)
                                            } else {
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 7)
                                            };
                                            let stroke_col = if already_in {
                                                Color32::from_rgba_unmultiplied(16, 185, 129, 72)
                                            } else if resp.hovered() {
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 34)
                                            } else {
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 14)
                                            };
                                            let cov_r = Rect::from_min_size(
                                                Pos2::new(r.left() + 10.0, r.top() + 8.0),
                                                Vec2::splat(40.0),
                                            );
                                            {
                                                let p = ui.painter();
                                                p.rect_filled(r, CornerRadius::same(12), bg);
                                                p.rect_stroke(
                                                    r,
                                                    CornerRadius::same(12),
                                                    Stroke::new(1.0, stroke_col),
                                                    StrokeKind::Inside,
                                                );
                                                if let Some(tid) = pl_cov_tex {
                                                    paint_rounded_image(p, cov_r, tid, 8);
                                                } else {
                                                    p.rect_filled(
                                                        cov_r,
                                                        CornerRadius::same(8),
                                                        SURFACE_CARD,
                                                    );
                                                    paint_icon(
                                                        ui,
                                                        p,
                                                        cov_r.center(),
                                                        15.0,
                                                        IconKind::Library,
                                                        TEXT_DIMMED,
                                                    );
                                                }
                                            }
                                            // Title & track count (only 46px reserved on right for 24×24 toggle!)
                                            let tx_rect = Rect::from_min_max(
                                                Pos2::new(cov_r.right() + 12.0, r.top() + 10.0),
                                                Pos2::new(r.right() - 46.0, r.bottom() - 10.0),
                                            );
                                            let mut row_ui = ui.new_child(
                                                egui::UiBuilder::new()
                                                    .max_rect(tx_rect)
                                                    .layout(Layout::top_down(Align::Min)),
                                            );
                                            row_ui.spacing_mut().item_spacing.y = 2.0;
                                            row_ui.add(
                                                egui::Label::new(
                                                    RichText::new(&pl.name)
                                                        .strong()
                                                        .size(13.0)
                                                        .color(TEXT_MAIN),
                                                )
                                                .truncate(),
                                            );
                                            row_ui.label(
                                                RichText::new(format!("{} lagu", pl.tracks.len()))
                                                    .size(11.0)
                                                    .color(TEXT_MUTED),
                                            );

                                            // Unified 24×24 Circular Vector Toggle (zero Unicode glyph baseline drift!)
                                            let p = ui.painter();
                                            let c = Pos2::new(r.right() - 24.0, r.center().y);
                                            if already_in {
                                                if resp.hovered() {
                                                    p.circle_filled(
                                                        c,
                                                        15.0,
                                                        Color32::from_rgba_unmultiplied(16, 185, 129, 36),
                                                    );
                                                }
                                                p.circle_filled(c, 12.0, STATUS_JADE);
                                                // Crisp centered geometric vector checkmark
                                                let ck_stroke = Stroke::new(2.0, BG_STUDIO);
                                                p.line_segment(
                                                    [
                                                        Pos2::new(c.x - 4.5, c.y + 0.3),
                                                        Pos2::new(c.x - 1.2, c.y + 3.6),
                                                    ],
                                                    ck_stroke,
                                                );
                                                p.line_segment(
                                                    [
                                                        Pos2::new(c.x - 1.2, c.y + 3.6),
                                                        Pos2::new(c.x + 4.8, c.y - 3.4),
                                                    ],
                                                    ck_stroke,
                                                );
                                            } else {
                                                p.circle_filled(
                                                    c,
                                                    12.0,
                                                    if resp.hovered() {
                                                        Color32::from_rgba_unmultiplied(
                                                            217, 119, 6, 46,
                                                        )
                                                    } else {
                                                        Color32::from_rgba_unmultiplied(
                                                            255, 255, 255, 12,
                                                        )
                                                    },
                                                );
                                                p.circle_stroke(
                                                    c,
                                                    12.0,
                                                    Stroke::new(
                                                        1.5,
                                                        if resp.hovered() {
                                                            ACCENT_BRASS
                                                        } else {
                                                            Color32::from_rgba_unmultiplied(
                                                                255, 255, 255, 52,
                                                            )
                                                        },
                                                    ),
                                                );
                                                // Crisp centered geometric vector '+'
                                                let plus_col = if resp.hovered() {
                                                    ACCENT_GOLD
                                                } else {
                                                    TEXT_MUTED
                                                };
                                                let pl_stroke = Stroke::new(1.8, plus_col);
                                                p.line_segment(
                                                    [
                                                        Pos2::new(c.x - 4.5, c.y),
                                                        Pos2::new(c.x + 4.5, c.y),
                                                    ],
                                                    pl_stroke,
                                                );
                                                p.line_segment(
                                                    [
                                                        Pos2::new(c.x, c.y - 4.5),
                                                        Pos2::new(c.x, c.y + 4.5),
                                                    ],
                                                    pl_stroke,
                                                );
                                            }
                                            if resp
                                                .on_hover_text(if already_in {
                                                    "Klik untuk hapus dari playlist"
                                                } else {
                                                    "Klik untuk tambahkan ke playlist"
                                                })
                                                .clicked()
                                            {
                                                toggle_target =
                                                    Some((pl.id.clone(), pl.name.clone(), already_in));
                                            }
                                            ui.add_space(6.0);
                                        }
                                    });
                                for u in covers_to_fetch {
                                    self.request_cover(&Some(u), ctx);
                                }
                                if let Some((pl_id, pl_name, was_in)) = toggle_target {
                                    if was_in {
                                        if self.library.remove_track_by_id(&pl_id, &track.id) {
                                            let _ = save_library(&self.library_path, &self.library);
                                            self.show_toast(format!("Dihapus dari {pl_name}"));
                                        }
                                    } else {
                                        match self.library.add_track_to_playlist(&pl_id, track.clone()) {
                                            Ok(true) => {
                                                let _ =
                                                    save_library(&self.library_path, &self.library);
                                                self.show_toast(format!("Ditambahkan ke {pl_name}"));
                                            }
                                            Ok(false) => {}
                                            Err(e) => {
                                                self.playlist_modal = PlaylistModal::Status {
                                                    ok: false,
                                                    title: "Gagal menambahkan".to_string(),
                                                    body: e,
                                                    playlist_id: None,
                                                    playlist_name: None,
                                                    track_count: 0,
                                                    cover_url: None,
                                                };
                                            }
                                        }
                                    }
                                }

                                // ── Single Full-Width Primary Footer CTA (STATUS_JADE #10b981, no duplicate Selesai button) ──
                                ui.add_space(12.0);
                                let div_y = ui.cursor().top();
                                ui.painter().line_segment(
                                    [
                                        Pos2::new(ui.min_rect().left(), div_y),
                                        Pos2::new(
                                            ui.min_rect().left() + ui.available_width(),
                                            div_y,
                                        ),
                                    ],
                                    Stroke::new(
                                        1.0,
                                        Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                                    ),
                                );
                                ui.add_space(14.0);
                                if glisse_button(
                                    ui,
                                    "add_pl_new_btn",
                                    self.language.strings().modal_new_pl_cta,
                                    Vec2::new(ui.available_width(), 38.0),
                                    GlisseVariant::Filled(STATUS_JADE),
                                )
                                .clicked()
                                {
                                    self.new_pl_name.clear();
                                    self.new_pl_desc.clear();
                                    self.new_pl_cover_path = None;
                                    self.new_pl_seed_tracks = vec![track.clone()];
                                    self.add_pl_query.clear();
                                    self.playlist_modal = PlaylistModal::Create;
                                }
                            }
                        }
                        PlaylistModal::Status {
                            ok,
                            title,
                            body,
                            playlist_id,
                            playlist_name,
                            track_count,
                            cover_url,
                        } => {
                            let (eyebrow, col, glyph) = if ok {
                                ("BERHASIL DISIMPAN", STATUS_JADE, "✓")
                            } else {
                                ("GAGAL MENYIMPAN", GLASS_TERRACOTTA, "!")
                            };
                            ui.horizontal(|ui| {
                                let (badge_r, _) =
                                    ui.allocate_exact_size(Vec2::splat(42.0), Sense::hover());
                                let p = ui.painter();
                                p.circle_filled(
                                    badge_r.center(),
                                    21.0,
                                    Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 36),
                                );
                                p.circle_stroke(
                                    badge_r.center(),
                                    21.0,
                                    Stroke::new(
                                        1.2,
                                        Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 120),
                                    ),
                                );
                                p.text(
                                    badge_r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    glyph,
                                    FontId::proportional(19.0),
                                    col,
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if glisse_icon_button(
                                        ui,
                                        "pl_status_x_btn",
                                        IconKind::Clear,
                                        Vec2::splat(26.0),
                                        GlisseVariant::Glass,
                                    )
                                    .clicked()
                                    {
                                        self.playlist_modal = PlaylistModal::None;
                                    }
                                });
                            });
                            ui.add_space(10.0);
                            ui.label(RichText::new(eyebrow).monospace().size(9.5).color(col));
                            ui.label(RichText::new(title).strong().size(17.0).color(TEXT_MAIN));
                            ui.add_space(4.0);
                            ui.label(RichText::new(body).size(12.0).color(TEXT_MUTED));
                            ui.add_space(12.0);
                            if ok {
                                if let Some(pname) = playlist_name {
                                    let cov_tex = cover_url
                                        .as_ref()
                                        .and_then(|u| self.covers.get(u))
                                        .map(|tx| tx.id());
                                    Frame::new()
                                        .fill(SURFACE_PANEL)
                                        .stroke(Stroke::new(
                                            1.0,
                                            Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                                        ))
                                        .corner_radius(CornerRadius::same(12))
                                        .inner_margin(Margin::same(10))
                                        .show(ui, |ui| {
                                            ui.set_width((ui.available_width()).max(160.0));
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 10.0;
                                                let (cr, _) = ui.allocate_exact_size(
                                                    Vec2::splat(40.0),
                                                    Sense::hover(),
                                                );
                                                if let Some(tid) = cov_tex {
                                                    paint_rounded_image(ui.painter(), cr, tid, 8);
                                                } else {
                                                    ui.painter().rect_filled(
                                                        cr,
                                                        CornerRadius::same(8),
                                                        SURFACE_CARD,
                                                    );
                                                    paint_icon(
                                                        ui,
                                                        ui.painter(),
                                                        cr.center(),
                                                        14.0,
                                                        IconKind::Library,
                                                        ACCENT_GOLD,
                                                    );
                                                }
                                                ui.vertical(|ui| {
                                                    ui.spacing_mut().item_spacing.y = 1.0;
                                                    ui.label(
                                                        RichText::new(pname)
                                                            .strong()
                                                            .size(12.5)
                                                            .color(TEXT_MAIN),
                                                    );
                                                    ui.label(
                                                        RichText::new(format!(
                                                            "{track_count} lagu · Lokal"
                                                        ))
                                                        .size(11.0)
                                                        .color(TEXT_DIMMED),
                                                    );
                                                });
                                            });
                                        });
                                }
                            } else {
                                Frame::new()
                                    .fill(Color32::from_rgba_unmultiplied(214, 90, 56, 26))
                                    .stroke(Stroke::new(
                                        1.0,
                                        Color32::from_rgba_unmultiplied(214, 90, 56, 85),
                                    ))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        ui.set_width((ui.available_width()).max(160.0));
                                        ui.label(
                                            RichText::new("ERR_PLAYLIST_LOCAL · Periksa nama lalu coba lagi")
                                                .monospace()
                                                .size(10.5)
                                                .color(GLASS_TERRACOTTA),
                                        );
                                    });
                            }
                            ui.add_space(12.0);
                            context_menu_divider(ui);
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ok {
                                        if let Some(pid) = playlist_id {
                                            if glisse_button(
                                                ui,
                                                "pl_status_open_btn",
                                                "Buka Playlist",
                                                Vec2::new(112.0, 32.0),
                                                GlisseVariant::Filled(ACCENT_BRASS),
                                            )
                                            .clicked()
                                            {
                                                self.navigate_to(ActiveView::LocalPlaylist {
                                                    id: pid,
                                                });
                                                self.playlist_modal = PlaylistModal::None;
                                            }
                                            ui.add_space(8.0);
                                        }
                                        if glisse_button(
                                            ui,
                                            "pl_status_ok_btn",
                                            "Tutup",
                                            Vec2::new(72.0, 32.0),
                                            GlisseVariant::Glass,
                                        )
                                        .clicked()
                                        {
                                            self.playlist_modal = PlaylistModal::None;
                                        }
                                    } else {
                                        if glisse_icon_text_button(
                                            ui,
                                            "pl_status_retry_btn",
                                            IconKind::Refresh,
                                            "Coba Lagi",
                                            Vec2::new(104.0, 32.0),
                                            GlisseVariant::Filled(GLASS_TERRACOTTA),
                                        )
                                        .clicked()
                                        {
                                            self.playlist_modal = PlaylistModal::Create;
                                        }
                                        ui.add_space(8.0);
                                        if glisse_button(
                                            ui,
                                            "pl_status_cancel_btn",
                                            "Batal",
                                            Vec2::new(72.0, 32.0),
                                            GlisseVariant::Glass,
                                        )
                                        .clicked()
                                        {
                                            self.playlist_modal = PlaylistModal::None;
                                        }
                                    }
                                });
                            });
                        }
                    }
                    });
                ui.painter().set(
                    bg_idx,
                    paint_floating_glass(inner.response.rect, 20, (244.0 * scrim_ease) as u8),
                );
            });
        if request_dismiss && self.pl_modal_closing_at.is_none() {
            self.pl_modal_closing_at = Some(Instant::now());
            ctx.request_repaint();
        }
        true
    }

    fn render_lyrics_view(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        self.ensure_lyrics_for_current(ctx, false);
        let snap = self.media.snapshot();
        let pos = self.seeking_val.unwrap_or(snap.position_secs);
        let dur = self.effective_duration(&snap);

        let cur_track = self.current_track().cloned();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(if self.language == Language::En { "SYNCED LYRICS" } else { "LIRIK TERSINKRON" })
                        .monospace()
                        .size(10.0)
                        .color(ACCENT_GOLD),
                );
                let title = cur_track
                    .as_ref()
                    .map(|t| format!("{} — {}", t.name, t.artist))
                    .unwrap_or_else(|| "Belum ada lagu diputar".to_string());
                ui.add(
                    egui::Label::new(RichText::new(title).strong().size(17.5).color(TEXT_MAIN))
                        .truncate(),
                );
                if let Some(data) = &self.lyrics_data {
                    let meta = format!(
                        "{} · {} · {} / {}",
                        data.source,
                        if data.synced { "Tersinkron" } else { "Teks polos" },
                        format_time(pos),
                        format_time(dur)
                    );
                    ui.label(RichText::new(meta).monospace().size(10.5).color(TEXT_DIMMED));
                }
            });
        });

        ui.add_space(8.0);
        // Compact control bar: auto-scroll, font size, copy, Equalizer shortcut
        let mut copy_plain: Option<String> = None;
        let mut open_settings = false;
        let mut retry_lyrics = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            let sync_var = if self.lyrics_auto_scroll {
                GlisseVariant::ActiveTint(STATUS_JADE)
            } else {
                GlisseVariant::Glass
            };
            if glisse_button(
                ui,
                "lyr_autosync_btn",
                if self.lyrics_auto_scroll {
                    "Sinkron Otomatis"
                } else {
                    "Manual"
                },
                Vec2::new(118.0, 26.0),
                sync_var,
            )
            .clicked()
            {
                self.lyrics_auto_scroll = !self.lyrics_auto_scroll;
            }
            let size_label = match self.lyrics_font_step {
                0 => "Teks: Kecil",
                2 => "Teks: Besar",
                _ => "Teks: Sedang",
            };
            if glisse_button(
                ui,
                "lyr_size_btn",
                size_label,
                Vec2::new(98.0, 26.0),
                GlisseVariant::Glass,
            )
            .clicked()
            {
                self.lyrics_font_step = (self.lyrics_font_step + 1) % 3;
            }
            if let Some(data) = &self.lyrics_data {
                if glisse_button(
                    ui,
                    "lyr_copy_btn",
                    "Salin Lirik",
                    Vec2::new(84.0, 26.0),
                    GlisseVariant::Glass,
                )
                .clicked()
                {
                    copy_plain = Some(data.plain.clone());
                }
            }
            if glisse_icon_text_button(
                ui,
                "lyr_eq_btn",
                IconKind::Settings,
                "Equalizer",
                Vec2::new(94.0, 26.0),
                GlisseVariant::Glass,
            )
            .on_hover_text("Buka Pengaturan → Equalizer")
            .clicked()
            {
                open_settings = true;
            }
        });

        if let Some(text) = copy_plain {
            ctx.copy_text(text);
            self.show_toast("Lirik disalin");
        }
        if open_settings {
            self.view = ActiveView::Settings;
            return;
        }

        ui.add_space(10.0);

        let body_sz = match self.lyrics_font_step {
            0 => 13.5,
            2 => 19.0,
            _ => 16.0,
        };
        let active_sz = body_sz + 3.0;

        Frame::new()
            .fill(SURFACE_PANEL)
            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 16)))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if cur_track.is_none() {
                    ui.label(
                        RichText::new(if self.language == Language::En { "Play a track first to view lyrics." } else { "Putar lagu terlebih dahulu untuk melihat lirik." })
                            .size(12.5)
                            .color(TEXT_DIMMED),
                    );
                } else if self.lyrics_loading {
                    ui.label(
                        RichText::new(if self.language == Language::En { "Fetching lyrics from LRCLIB…" } else { "Mengambil lirik dari LRCLIB…" })
                            .size(12.5)
                            .color(TEXT_MUTED),
                    );
                } else if let Some(err) = &self.lyrics_error {
                    ui.label(RichText::new(err).size(12.5).color(TEXT_MUTED));
                    ui.add_space(8.0);
                    if glisse_button(
                        ui,
                        "lyr_retry_btn",
                        "Coba Lagi",
                        Vec2::new(88.0, 28.0),
                        GlisseVariant::Glass,
                    )
                    .clicked()
                    {
                        retry_lyrics = true;
                    }
                } else if let Some(data) = &self.lyrics_data {
                    let active_idx = if data.synced {
                        active_lyric_index(&data.lines, pos)
                    } else {
                        None
                    };
                    if data.synced && snap.playing {
                        ctx.request_repaint_after(Duration::from_millis(200));
                    }
                    let mut seek_to: Option<f64> = None;
                    for (idx, line) in data.lines.iter().enumerate() {
                        let text = if line.text.is_empty() { "♪" } else { line.text.as_str() };
                        let is_active = active_idx == Some(idx);
                        let is_past = active_idx.is_some_and(|a| idx < a);
                        let (color, size) = if is_active {
                            (ACCENT_GOLD, active_sz)
                        } else if is_past {
                            (TEXT_MUTED, body_sz)
                        } else {
                            (TEXT_DIMMED, body_sz)
                        };
                        let resp = ui
                            .horizontal(|ui| {
                                if let Some(ts) = line.time_secs {
                                    ui.label(
                                        RichText::new(format_time(ts))
                                            .monospace()
                                            .size(10.0)
                                            .color(if is_active { ACCENT_GOLD } else { TEXT_DIMMED }),
                                    );
                                    ui.add_space(6.0);
                                }
                                let mut rt = RichText::new(text).size(size).color(color);
                                if is_active {
                                    rt = rt.strong();
                                }
                                ui.add(egui::Label::new(rt).wrap().sense(Sense::click()))
                            })
                            .inner;
                        if line.time_secs.is_some() && resp.hovered() {
                            ctx.set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if is_active && self.lyrics_auto_scroll && snap.playing {
                            resp.scroll_to_me(Some(Align::Center));
                        }
                        if resp.clicked() {
                            if let Some(ts) = line.time_secs {
                                seek_to = Some(ts);
                            }
                        }
                        ui.add_space(if is_active { 8.0 } else { 5.0 });
                    }
                    if let Some(ts) = seek_to {
                        self.media.seek(ts);
                    }
                }
            });

        if retry_lyrics {
            self.ensure_lyrics_for_current(ctx, true);
        }
    }

    fn render_queue_view(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let content_w = ui.available_width();
        let wide = content_w >= 620.0;
        let card_inner_w = (content_w - 32.0).max(160.0);

        // Commit any finished drag BEFORE snapshotting lists so reordered rows render immediately
        // with zero 1-frame jump or stale shift offset.
        let primary_down = ctx.input(|i| i.pointer.primary_down());
        if !primary_down {
            if let Some(drag) = self.queue_drag.filter(|d| d.surface == "qv" || d.surface == "qva") {
                if drag.surface == "qv" {
                    if reorder_queue_vec(&mut self.queue, &mut self.queue_index, drag.from_idx, drag.to_idx) {
                        self.sync_auto_advance();
                        self.save_prefs();
                    }
                    reset_drag_shifts(ctx, ui, "qv_shift", self.queue.len());
                } else {
                    if reorder_queue_vec(&mut self.autoplay_queue, &mut None, drag.from_idx, drag.to_idx) {
                        self.sync_auto_advance();
                    }
                    reset_drag_shifts(ctx, ui, "qva_shift", self.autoplay_queue.len());
                }
                self.queue_drag = None;
            }
        }
        if let Some(drag) = self.queue_drag {
            let invalid = (drag.surface == "qv" && drag.from_idx >= self.queue.len())
                || (drag.surface == "qva" && drag.from_idx >= self.autoplay_queue.len());
            if invalid {
                self.queue_drag = None;
            }
        }

        let cur_idx = self.queue_index;
        let current_track = cur_idx.and_then(|i| self.queue.get(i).cloned());
        // Show the full queue so clicking a track never hides earlier tracks.
        let upcoming: Vec<(usize, Track)> = self
            .queue
            .iter()
            .enumerate()
            .map(|(i, t)| (i, t.clone()))
            .collect();
        let ap_items: Vec<(usize, Track)> = if self.autoplay {
            self.autoplay_queue
                .iter()
                .enumerate()
                .map(|(i, t)| (i, t.clone()))
                .collect()
        } else {
            Vec::new()
        };

        let mut toggle_autoplay = false;
        let mut toggle_shuf = false;
        let mut clear_upcoming = false;
        let mut play_queue_idx: Option<usize> = None;
        let mut remove_queue_idx: Option<usize> = None;
        let mut pin_queue_idx: Option<usize> = None;
        let mut play_next_track: Option<Track> = None;
        let mut enqueue_track: Option<Track> = None;
        let mut like_track: Option<Track> = None;
        let mut add_pl_track: Option<Track> = None;
        let mut play_ap_idx: Option<usize> = None;
        let mut toggle_play_now = false;
        let mut covers_needed: Vec<Option<String>> = Vec::new();

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width(content_w);

                // Header (matches Stitch 7. Expanded Queue / Antrean)
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(self.language.strings().queue_eyebrow)
                                .monospace()
                                .size(10.0)
                                .color(ACCENT_GOLD),
                        );
                        ui.label(RichText::new(self.language.strings().queue_title).strong().size(20.0).color(TEXT_MAIN));
                    });
                    if wide {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if glisse_button(
                                ui,
                                "qv_clear_btn",
                                "Bersihkan",
                                Vec2::new(82.0, 28.0),
                                GlisseVariant::Glass,
                            )
                            .clicked()
                            {
                                clear_upcoming = true;
                            }
                            let shuf_var = if self.shuffle {
                                GlisseVariant::ActiveTint(ACCENT_BRASS)
                            } else {
                                GlisseVariant::Glass
                            };
                            if glisse_icon_text_button(
                                ui,
                                "qv_shuf_btn",
                                IconKind::Shuffle,
                                "Acak Antrean",
                                Vec2::new(118.0, 28.0),
                                shuf_var,
                            )
                            .clicked()
                            {
                                toggle_shuf = true;
                            }
                            if glisse_toggle_switch(ui, "qv_autoplay_tog", self.autoplay)
                                .on_hover_text(if self.autoplay {
                                    "Autoplay: Aktif"
                                } else {
                                    "Autoplay: Mati"
                                })
                                .clicked()
                            {
                                toggle_autoplay = true;
                            }
                            ui.label(RichText::new("Autoplay").size(12.0).color(TEXT_MUTED));
                        });
                    }
                });

                if !wide {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(RichText::new("Autoplay").size(12.0).color(TEXT_MUTED));
                        if glisse_toggle_switch(ui, "qv_autoplay_tog", self.autoplay).clicked() {
                            toggle_autoplay = true;
                        }
                        if glisse_icon_text_button(
                            ui,
                            "qv_shuf_btn",
                            IconKind::Shuffle,
                            "Acak",
                            Vec2::new(72.0, 28.0),
                            if self.shuffle {
                                GlisseVariant::ActiveTint(ACCENT_BRASS)
                            } else {
                                GlisseVariant::Glass
                            },
                        )
                        .clicked()
                        {
                            toggle_shuf = true;
                        }
                        if glisse_button(
                            ui,
                            "qv_clear_btn",
                            "Bersihkan",
                            Vec2::new(78.0, 28.0),
                            GlisseVariant::Glass,
                        )
                        .clicked()
                        {
                            clear_upcoming = true;
                        }
                    });
                }

                ui.add_space(14.0);

                // Section 1: Sedang Diputar
                ui.label(
                    RichText::new(self.language.strings().queue_now_playing)
                        .strong()
                        .size(13.5)
                        .color(TEXT_MAIN),
                );
                ui.add_space(6.0);

                if let Some(track) = &current_track {
                    covers_needed.push(track.cover.clone());
                    let is_liked = self.library.is_liked(&track.id);
                    Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(36, 30, 24, 210))
                        .stroke(Stroke::new(
                            1.0,
                            Color32::from_rgba_unmultiplied(217, 119, 6, 110),
                        ))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_width((content_w - 24.0).max(160.0));
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                let (cov_r, _) =
                                    ui.allocate_exact_size(Vec2::splat(52.0), Sense::hover());
                                if let Some(tex) =
                                    track.cover.as_ref().and_then(|u| self.covers.get(u))
                                {
                                    paint_rounded_image(ui.painter(), cov_r, tex.id(), 10);
                                } else {
                                    ui.painter().rect_filled(
                                        cov_r,
                                        CornerRadius::same(10),
                                        SURFACE_CARD,
                                    );
                                }
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    ui.set_max_width((content_w - 220.0).max(90.0));
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&track.name)
                                                .strong()
                                                .size(14.0)
                                                .color(ACCENT_GOLD),
                                        )
                                        .truncate(),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&track.artist)
                                                .size(12.0)
                                                .color(TEXT_MUTED),
                                        )
                                        .truncate(),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let snap = self.media.snapshot();
                                    let p_icon = if snap.loading {
                                        IconKind::Loading
                                    } else if snap.playing {
                                        IconKind::Pause
                                    } else {
                                        IconKind::Play
                                    };
                                    if glisse_icon_button(
                                        ui,
                                        "qv_cur_play_btn",
                                        p_icon,
                                        Vec2::splat(34.0),
                                        GlisseVariant::Filled(ACCENT_BRASS),
                                    )
                                    .clicked()
                                    {
                                        toggle_play_now = true;
                                    }
                                    if glisse_icon_button(
                                        ui,
                                        "qv_cur_like_btn",
                                        IconKind::Favorite,
                                        Vec2::splat(28.0),
                                        if is_liked {
                                            GlisseVariant::ActiveTint(GLASS_TERRACOTTA)
                                        } else {
                                            GlisseVariant::Ghost
                                        },
                                    )
                                    .on_hover_text(if is_liked { "Disukai" } else { "Suka lagu" })
                                    .clicked()
                                    {
                                        like_track = Some(track.clone());
                                    }
                                    if glisse_icon_button(
                                        ui,
                                        "qv_cur_pl_btn",
                                        IconKind::AddPlaylist,
                                        Vec2::splat(28.0),
                                        GlisseVariant::Ghost,
                                    )
                                    .on_hover_text("Tambahkan ke playlist")
                                    .clicked()
                                    {
                                        add_pl_track = Some(track.clone());
                                    }
                                    if let Some(d) = track.duration.filter(|&v| v > 0) {
                                        ui.label(
                                            RichText::new(format_time(d as f64))
                                                .monospace()
                                                .size(11.5)
                                                .color(TEXT_DIMMED),
                                        );
                                    }
                                });
                            });
                        });
                } else {
                    Frame::new()
                        .fill(SURFACE_PANEL)
                        .stroke(Stroke::new(
                            1.0,
                            Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                        ))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::same(16))
                        .show(ui, |ui| {
                            ui.set_width(card_inner_w);
                            ui.label(
                                RichText::new(
                                    "Antrean masih kosong. Putar lagu dari Beranda atau Cari untuk mulai mengisi antrean.",
                                )
                                .size(12.5)
                                .color(TEXT_DIMMED),
                            );
                        });
                }

                ui.add_space(16.0);

                // Section 2: Daftar Antrean (full queue; active track stays highlighted)
                ui.label(
                    RichText::new(format!("Daftar Antrean ({} lagu)", upcoming.len()))
                        .strong()
                        .size(13.5)
                        .color(TEXT_MAIN),
                );
                ui.add_space(6.0);

                Frame::new()
                    .fill(SURFACE_PANEL)
                    .stroke(Stroke::new(
                        1.0,
                        Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                    ))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width((content_w - 20.0).max(160.0));
                        if upcoming.is_empty() {
                            Frame::new()
                                .inner_margin(Margin::same(8))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(if self.language == Language::En { "No upcoming tracks in queue." } else { "Tidak ada lagu berikutnya di antrean." })
                                            .size(12.0)
                                            .color(TEXT_DIMMED),
                                    );
                                });
                        } else {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            let row_h = 50.0_f32;
                            let drag_active = self.queue_drag.filter(|d| d.surface == "qv");
                            let pointer_y = ctx.input(|i| i.pointer.latest_pos().map(|p| p.y));
                            let mut ghost_draw: Option<(Rect, Track, usize)> = None;
                            let mut cur_target = drag_active.map(|d| d.to_idx);
                            let mut drop_slot_rect: Option<Rect> = None;

                            let first_row_top = ui.cursor().min.y;
                            let row_full_w = ui.available_width();
                            if let (Some(drag), Some(py)) = (drag_active, pointer_y) {
                                let ghost_cy = py - drag.grab_offset_y + row_h * 0.5;
                                let local_len = upcoming.len() as i32;
                                let local_to = ((ghost_cy - first_row_top) / row_h)
                                    .floor()
                                    .clamp(0.0, (local_len - 1).max(0) as f32) as usize;
                                let new_to = upcoming[local_to].0;
                                if let Some(d) = self.queue_drag.as_mut() {
                                    d.to_idx = new_to;
                                }
                                cur_target = Some(new_to);
                                drop_slot_rect = Some(Rect::from_min_size(
                                    Pos2::new(ui.cursor().min.x, first_row_top + local_to as f32 * row_h),
                                    Vec2::new(row_full_w, row_h),
                                ));
                            }

                            for (row_no, (q_idx, t)) in upcoming.iter().enumerate() {
                                covers_needed.push(t.cover.clone());
                                let row_w = ui.available_width();
                                let (base_r, resp) = ui.allocate_exact_size(
                                    Vec2::new(row_w, row_h),
                                    Sense::click_and_drag(),
                                );

                                let is_dragged = drag_active.is_some_and(|d| d.from_idx == *q_idx);
                                let swipe_key = format!("qv:{}", *q_idx);
                                if resp.drag_started_by(PointerButton::Primary) {
                                    let px = ctx.input(|i| i.pointer.press_origin().map(|p| p.x)).unwrap_or(base_r.left());
                                    let delta = resp.drag_delta();
                                    let horizontal = delta.x.abs() > delta.y.abs() * 1.15 && px > base_r.left() + 34.0;
                                    if horizontal {
                                        if self.swipe_open_key.as_deref() != Some(swipe_key.as_str()) {
                                            self.swipe_open_key = None;
                                            self.swipe_menu_key = None;
                                        }
                                        let start_x = *self.swipe_offsets.get(&swipe_key).unwrap_or(&0.0);
                                        let next_dx = start_x + delta.x;
                                        self.swipe_drag_key = Some(swipe_key.clone());
                                        self.swipe_drag_dx = if next_dx < -148.0 {
                                            -148.0 + (next_dx + 148.0) * 0.25
                                        } else {
                                            next_dx.min(18.0)
                                        };
                                    } else {
                                        self.swipe_open_key = None;
                                        self.swipe_menu_key = None;
                                        let grab = pointer_y
                                            .map(|py| (py - base_r.top()).clamp(0.0, row_h))
                                            .unwrap_or(row_h * 0.5);
                                        self.queue_drag = Some(QueueDragState {
                                            surface: "qv",
                                            from_idx: *q_idx,
                                            to_idx: *q_idx,
                                            grab_offset_y: grab,
                                        });
                                    }
                                } else if self.swipe_drag_key.as_deref() == Some(swipe_key.as_str()) && resp.dragged() {
                                    self.swipe_drag_dx += resp.drag_delta().x;
                                    self.swipe_drag_dx = if self.swipe_drag_dx < -148.0 {
                                        -148.0 + (self.swipe_drag_dx + 148.0) * 0.25
                                    } else {
                                        self.swipe_drag_dx.min(18.0)
                                    };
                                    ctx.request_repaint();
                                }
                                if self.swipe_drag_key.as_deref() == Some(swipe_key.as_str()) && resp.drag_stopped() {
                                    // Preserve exact release position before clearing drag state so spring settles smoothly from here
                                    let release_x = self.swipe_drag_dx;
                                    self.swipe_offsets.insert(swipe_key.clone(), release_x);
                                    if release_x < -56.0 {
                                        self.swipe_open_key = Some(swipe_key.clone());
                                    } else {
                                        self.swipe_open_key = None;
                                        self.swipe_menu_key = None;
                                    }
                                    self.swipe_drag_key = None;
                                    self.swipe_drag_dx = 0.0;
                                    ctx.request_repaint();
                                }
                                // Recompute post-event state so release frame never sees stale is_swiping=true with dx=0.0
                                let is_swiping_now = self.swipe_drag_key.as_deref() == Some(swipe_key.as_str());
                                let is_open_now = self.swipe_open_key.as_deref() == Some(swipe_key.as_str());
                                let target_swipe_x = if is_swiping_now {
                                    self.swipe_drag_dx
                                } else if is_open_now {
                                    -148.0
                                } else {
                                    0.0
                                };
                                let swipe_x = if is_swiping_now {
                                    self.swipe_offsets.insert(swipe_key.clone(), target_swipe_x);
                                    target_swipe_x
                                } else {
                                    let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
                                    let cur = *self.swipe_offsets.get(&swipe_key).unwrap_or(&0.0);
                                    let diff = target_swipe_x - cur;
                                    if diff.abs() > 0.35 {
                                        let alpha = 1.0 - (-20.0 * dt).exp();
                                        let next = cur + diff * alpha;
                                        self.swipe_offsets.insert(swipe_key.clone(), next);
                                        ctx.request_repaint();
                                        next
                                    } else {
                                        if target_swipe_x == 0.0 {
                                            self.swipe_offsets.remove(&swipe_key);
                                        } else {
                                            self.swipe_offsets.insert(swipe_key.clone(), target_swipe_x);
                                        }
                                        target_swipe_x
                                    }
                                };

                                // Smooth neighbor displacement animation during drag; zero immediately when idle
                                let target_shift = match (drag_active, cur_target) {
                                    (Some(drag), Some(to)) if !is_dragged => {
                                        if drag.from_idx < to && *q_idx > drag.from_idx && *q_idx <= to {
                                            -row_h
                                        } else if drag.from_idx > to && *q_idx >= to && *q_idx < drag.from_idx {
                                            row_h
                                        } else {
                                            0.0
                                        }
                                    }
                                    _ => 0.0,
                                };
                                let anim_shift = if drag_active.is_some() {
                                    ctx.animate_value_with_time(
                                        ui.make_persistent_id(("qv_shift", *q_idx)),
                                        target_shift,
                                        0.14,
                                    )
                                } else {
                                    0.0
                                };
                                let visual_idx = match (drag_active, cur_target) {
                                    (Some(drag), Some(to)) => {
                                        if *q_idx == drag.from_idx {
                                            to
                                        } else if drag.from_idx < to && *q_idx > drag.from_idx && *q_idx <= to {
                                            row_no.saturating_sub(1)
                                        } else if drag.from_idx > to && *q_idx >= to && *q_idx < drag.from_idx {
                                            row_no + 1
                                        } else {
                                            row_no
                                        }
                                    }
                                    _ => row_no,
                                };
                                let r = base_r.translate(Vec2::new(swipe_x, anim_shift));

                                // WhatsApp iOS-style swipe action tiles with premium reveal animation & hover polish
                                let mut swipe_more_rect: Option<Rect> = None;
                                let mut hovering_swipe_tray = false;
                                if swipe_x < -1.0 && !is_dragged {
                                    let revealed = (-swipe_x).clamp(0.0, 148.0);
                                    let reveal_t = (revealed / 148.0).clamp(0.0, 1.0);
                                    let ease = 1.0 - (1.0 - reveal_t).powi(3);
                                    let content_alpha = (reveal_t * 1.45).clamp(0.0, 1.0);
                                    let parallax_x = (1.0 - ease) * 14.0;
                                    let base_icon_scale = 0.68 + 0.32 * ease;

                                    let tray_r = Rect::from_min_max(
                                        Pos2::new(base_r.right() - revealed, base_r.top() + 2.0),
                                        Pos2::new(base_r.right(), base_r.bottom() - 2.0),
                                    );
                                    let more_r = Rect::from_min_max(
                                        Pos2::new(base_r.right() - 148.0, base_r.top() + 2.0),
                                        Pos2::new(base_r.right() - 74.0, base_r.bottom() - 2.0),
                                    );
                                    let del_r = Rect::from_min_max(
                                        Pos2::new(base_r.right() - 74.0, base_r.top() + 2.0),
                                        Pos2::new(base_r.right(), base_r.bottom() - 2.0),
                                    );
                                    let ptr_pos = ctx.input(|i| i.pointer.hover_pos());
                                    if let Some(p) = ptr_pos {
                                        if tray_r.contains(p) {
                                            hovering_swipe_tray = true;
                                        }
                                    }

                                    let hover_more_t = ctx.animate_bool_with_time(
                                        ui.make_persistent_id(("qv_sw_more_hov", *q_idx)),
                                        revealed > 100.0 && ptr_pos.is_some_and(|p| more_r.contains(p)),
                                        0.14,
                                    );
                                    let hover_del_t = ctx.animate_bool_with_time(
                                        ui.make_persistent_id(("qv_sw_del_hov", *q_idx)),
                                        revealed > 100.0 && ptr_pos.is_some_and(|p| del_r.contains(p)),
                                        0.14,
                                    );

                                    let tray_clip = tray_r.intersect(ui.clip_rect());
                                    let tp = ui.painter().with_clip_rect(tray_clip);
                                    let more_bg = Color32::from_rgb(
                                        (44.0 + 16.0 * hover_more_t) as u8,
                                        (48.0 + 17.0 * hover_more_t) as u8,
                                        (66.0 + 22.0 * hover_more_t) as u8,
                                    );
                                    let del_bg = Color32::from_rgb(
                                        (214.0 + 18.0 * hover_del_t) as u8,
                                        (90.0 + 16.0 * hover_del_t) as u8,
                                        (56.0 + 14.0 * hover_del_t) as u8,
                                    );
                                    tp.rect_filled(
                                        more_r,
                                        CornerRadius { nw: 10, sw: 10, ne: 0, se: 0 },
                                        more_bg,
                                    );
                                    tp.rect_filled(
                                        del_r,
                                        CornerRadius { nw: 0, sw: 0, ne: 10, se: 10 },
                                        del_bg,
                                    );
                                    // Subtle Liquid Glass top-edge specular highlight & divider between tiles
                                    let spec_a = (38.0 * content_alpha) as u8;
                                    tp.line_segment(
                                        [
                                            Pos2::new(more_r.left() + 8.0, more_r.top() + 0.5),
                                            Pos2::new(del_r.right() - 8.0, del_r.top() + 0.5),
                                        ],
                                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, spec_a)),
                                    );
                                    tp.line_segment(
                                        [
                                            Pos2::new(more_r.right(), more_r.top() + 6.0),
                                            Pos2::new(more_r.right(), more_r.bottom() - 6.0),
                                        ],
                                        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, (28.0 * content_alpha) as u8)),
                                    );

                                    let fg_more = Color32::from_rgba_unmultiplied(
                                        TEXT_MAIN.r(),
                                        TEXT_MAIN.g(),
                                        TEXT_MAIN.b(),
                                        (255.0 * content_alpha) as u8,
                                    );
                                    let fg_del = Color32::from_rgba_unmultiplied(
                                        255,
                                        255,
                                        255,
                                        (255.0 * content_alpha) as u8,
                                    );
                                    let more_c = more_r.center() + Vec2::new(parallax_x, -1.5 * hover_more_t);
                                    let del_c = del_r.center() + Vec2::new(parallax_x * 0.65, -1.5 * hover_del_t);
                                    paint_icon(
                                        ui,
                                        &tp,
                                        more_c - Vec2::new(0.0, 6.5),
                                        15.0 * (base_icon_scale + 0.08 * hover_more_t),
                                        IconKind::More,
                                        fg_more,
                                    );
                                    tp.text(
                                        more_c + Vec2::new(0.0, 10.5),
                                        egui::Align2::CENTER_CENTER,
                                        self.language.strings().queue_more,
                                        FontId::proportional(10.5),
                                        fg_more,
                                    );
                                    paint_icon(
                                        ui,
                                        &tp,
                                        del_c - Vec2::new(0.0, 6.5),
                                        14.0 * (base_icon_scale + 0.08 * hover_del_t),
                                        IconKind::Clear,
                                        fg_del,
                                    );
                                    tp.text(
                                        del_c + Vec2::new(0.0, 10.5),
                                        egui::Align2::CENTER_CENTER,
                                        self.language.strings().queue_delete,
                                        FontId::proportional(10.5),
                                        fg_del,
                                    );

                                    if revealed > 100.0 {
                                        swipe_more_rect = Some(more_r);
                                        let mut more_ui = ui.new_child(egui::UiBuilder::new().max_rect(more_r));
                                        more_ui.set_clip_rect(tray_clip);
                                        let m_resp = more_ui.allocate_rect(more_r, Sense::click());
                                        if m_resp.hovered() {
                                            ctx.set_cursor_icon(CursorIcon::Default);
                                        }
                                        if m_resp.clicked() {
                                            if self.swipe_menu_key.as_deref() == Some(swipe_key.as_str()) {
                                                self.swipe_menu_key = None;
                                            } else {
                                                self.swipe_menu_key = Some(swipe_key.clone());
                                            }
                                        }

                                        let mut del_ui = ui.new_child(egui::UiBuilder::new().max_rect(del_r));
                                        del_ui.set_clip_rect(tray_clip);
                                        let d_resp = del_ui.allocate_rect(del_r, Sense::click());
                                        if d_resp.hovered() {
                                            ctx.set_cursor_icon(CursorIcon::Default);
                                        }
                                        if d_resp.clicked() {
                                            remove_queue_idx = Some(*q_idx);
                                            self.swipe_open_key = None;
                                            self.swipe_menu_key = None;
                                        }
                                    }
                                }

                                // Left-click Lainnya popover menu (exact Stitch Glass Popover + Queue-only Sematkan)
                                if self.swipe_menu_key.as_deref() == Some(swipe_key.as_str()) {
                                    if let Some(mr) = swipe_more_rect {
                                        let q_liked_s = self.library.is_liked(&t.id);
                                        let q_is_cur_s = Some(*q_idx) == self.queue_index;
                                        let q_is_pinned_s = self.pinned_queue_ids.contains(&t.id);
                                        let q_cov_s = t.cover.as_ref().and_then(|u| self.covers.get(u)).map(|tx| tx.id());
                                        let screen = ctx.content_rect();
                                        let pop_pos = Pos2::new(
                                            (mr.right() - 256.0).clamp(screen.left() + 8.0, (screen.right() - 264.0).max(screen.left() + 8.0)),
                                            (mr.bottom() + 4.0).min((screen.bottom() - 268.0).max(screen.top() + 8.0)),
                                        );
                                        let pop_area = egui::Area::new(Id::unique(("qv_more_pop", *q_idx)))
                                            .order(Order::Tooltip)
                                            .fixed_pos(pop_pos)
                                            .constrain_to(screen.shrink(8.0))
                                            .show(ctx, |ui| {
                                                let bg_idx = ui.painter().add(Shape::Noop);
                                                let inner = Frame::new()
                                                    .fill(Color32::TRANSPARENT)
                                                    .corner_radius(CornerRadius::same(16))
                                                    .inner_margin(Margin::same(10))
                                                    .show(ui, |ui| {
                                                        ui.set_width(244.0);
                                                        context_menu_header(ui, &t.name, &t.artist, t.duration, q_cov_s);
                                                        if !q_is_cur_s {
                                                            if context_menu_row(ui, IconKind::Play, "Putar sekarang", None, false) {
                                                                play_queue_idx = Some(*q_idx);
                                                                self.swipe_menu_key = None;
                                                                self.swipe_open_key = None;
                                                            }
                                                        }
                                                        if context_menu_row(ui, IconKind::Next, "Putar selanjutnya", None, false) {
                                                            play_next_track = Some(t.clone());
                                                            self.swipe_menu_key = None;
                                                            self.swipe_open_key = None;
                                                        }
                                                        if context_menu_row(
                                                            ui,
                                                            IconKind::Pin,
                                                            if q_is_pinned_s { "Lepas sematan" } else { "Sematkan" },
                                                            q_is_pinned_s.then_some(ACCENT_GOLD),
                                                            false,
                                                        ) {
                                                            pin_queue_idx = Some(*q_idx);
                                                            self.swipe_menu_key = None;
                                                            self.swipe_open_key = None;
                                                        }
                                                        context_menu_divider(ui);
                                                        if context_menu_row(
                                                            ui,
                                                            IconKind::Favorite,
                                                            if q_liked_s { "Disukai (Hapus)" } else { "Suka lagu" },
                                                            q_liked_s.then_some(GLASS_TERRACOTTA),
                                                            false,
                                                        ) {
                                                            like_track = Some(t.clone());
                                                            self.swipe_menu_key = None;
                                                            self.swipe_open_key = None;
                                                        }
                                                        if context_menu_row(
                                                            ui,
                                                            IconKind::AddPlaylist,
                                                            "Tambahkan ke playlist",
                                                            Some(ACCENT_GOLD),
                                                            false,
                                                        ) {
                                                            add_pl_track = Some(t.clone());
                                                            self.swipe_menu_key = None;
                                                            self.swipe_open_key = None;
                                                        }
                                                    });
                                                ui.painter().set(bg_idx, paint_floating_glass(inner.response.rect, 16, 244));
                                            });
                                        if ctx.input(|i| {
                                            i.pointer
                                                .hover_pos()
                                                .is_some_and(|p| pop_area.response.rect.contains(p))
                                        }) {
                                            ctx.set_cursor_icon(CursorIcon::Default);
                                        }
                                        if ctx.input(|i| i.pointer.any_click())
                                            && !pop_area.response.rect.contains(
                                                ctx.input(|i| i.pointer.interact_pos().unwrap_or(Pos2::ZERO)),
                                            )
                                            && !mr.contains(
                                                ctx.input(|i| i.pointer.interact_pos().unwrap_or(Pos2::ZERO)),
                                            )
                                        {
                                            self.swipe_menu_key = None;
                                        }
                                    } else {
                                        self.swipe_menu_key = None;
                                    }
                                }

                                if is_dragged {
                                    if let (Some(drag), Some(py)) = (drag_active, pointer_y) {
                                        let gy = py - drag.grab_offset_y;
                                        let ghost_r = Rect::from_min_size(
                                            Pos2::new(base_r.left(), gy),
                                            base_r.size(),
                                        );
                                        ghost_draw = Some((ghost_r, t.clone(), visual_idx + 1));
                                    }
                                } else {
                                    let row_clip = base_r.intersect(ui.clip_rect());
                                    let rp = ui.painter().with_clip_rect(row_clip);
                                    if swipe_x < -0.5 {
                                        rp.rect_filled(r, CornerRadius::same(10), SURFACE_PANEL);
                                    }
                                    let is_active = cur_idx == Some(*q_idx);
                                    if is_active || (resp.hovered() && drag_active.is_none() && !hovering_swipe_tray && self.swipe_menu_key.is_none()) {
                                        if resp.hovered() && drag_active.is_none() && !hovering_swipe_tray && self.swipe_menu_key.is_none() {
                                            ui.ctx().set_cursor_icon(CursorIcon::Grab);
                                        }
                                        let bg = if is_active {
                                            Color32::from_rgba_unmultiplied(217, 119, 6, 28)
                                        } else {
                                            Color32::from_rgba_unmultiplied(255, 255, 255, 14)
                                        };
                                        rp.rect_filled(
                                            r,
                                            CornerRadius::same(10),
                                            bg,
                                        );
                                    }
                                    if is_active {
                                        let bar = Rect::from_min_max(
                                            Pos2::new(r.left() + 3.0, r.top() + 11.0),
                                            Pos2::new(r.left() + 6.0, r.bottom() - 11.0),
                                        );
                                        rp.rect_filled(
                                            bar,
                                            CornerRadius::same(2),
                                            ACCENT_GOLD,
                                        );
                                    }
                                    let inner_r = r.shrink2(Vec2::new(8.0, 5.0));
                                    let mut row_ui = ui.new_child(
                                        egui::UiBuilder::new().max_rect(inner_r),
                                    );
                                    row_ui.set_clip_rect(inner_r.intersect(row_clip));
                                    row_ui.horizontal_centered(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        let (grip_r, _) =
                                            ui.allocate_exact_size(Vec2::new(14.0, 20.0), Sense::hover());
                                        paint_drag_grip(
                                            ui.painter(),
                                            grip_r.center(),
                                            if resp.hovered() { TEXT_MUTED } else { TEXT_DIMMED },
                                        );
                                        ui.add_sized(
                                            Vec2::new(22.0, 16.0),
                                            egui::Label::new(
                                                RichText::new(format!("{:02}", visual_idx + 1))
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(TEXT_DIMMED),
                                            ),
                                        );
                                        let (cov_r, _) =
                                            ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
                                        if let Some(tex) =
                                            t.cover.as_ref().and_then(|u| self.covers.get(u))
                                        {
                                            paint_rounded_image(ui.painter(), cov_r, tex.id(), 8);
                                        } else {
                                            ui.painter().rect_filled(
                                                cov_r,
                                                CornerRadius::same(8),
                                                SURFACE_CARD,
                                            );
                                        }
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 1.0;
                                            ui.set_max_width((row_w - 210.0).max(80.0));
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&t.name)
                                                        .strong()
                                                        .size(12.5)
                                                        .color(if is_active {
                                                            ACCENT_GOLD
                                                        } else {
                                                            TEXT_MAIN
                                                        }),
                                                )
                                                .truncate(),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&t.artist)
                                                        .size(11.0)
                                                        .color(TEXT_MUTED),
                                                )
                                                .truncate(),
                                            );
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            ui.add_space(4.0);
                                            if let Some(d) = t.duration.filter(|&v| v > 0) {
                                                ui.label(
                                                    RichText::new(format_time(d as f64))
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(TEXT_DIMMED),
                                                );
                                            }
                                            if self.pinned_queue_ids.contains(&t.id) {
                                                ui.add_space(4.0);
                                                let (pr, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                                paint_icon(ui, ui.painter(), pr.center(), 12.0, IconKind::Pin, ACCENT_GOLD);
                                            }
                                        });
                                    });
                                }

                                if resp.clicked() && drag_active.is_none() {
                                    if is_open_now {
                                        self.swipe_open_key = None;
                                        self.swipe_menu_key = None;
                                    } else {
                                        play_queue_idx = Some(*q_idx);
                                    }
                                }
                                let liked_now = self.library.is_liked(&t.id);
                                let is_cur_playing = Some(*q_idx) == self.queue_index;
                                let is_pinned_now = self.pinned_queue_ids.contains(&t.id);
                                let menu_cov = t.cover.as_ref().and_then(|u| self.covers.get(u)).map(|tex| tex.id());
                                resp.context_menu(|ui| {
                                    style_glass_context_menu(ui);
                                    context_menu_header(ui, &t.name, &t.artist, t.duration, menu_cov);
                                    if !is_cur_playing {
                                        if context_menu_row(ui, IconKind::Play, "Putar sekarang", None, false) {
                                            play_queue_idx = Some(*q_idx);
                                            ui.close();
                                        }
                                    }
                                    if context_menu_row(ui, IconKind::Next, "Putar selanjutnya", None, false) {
                                        play_next_track = Some(t.clone());
                                        ui.close();
                                    }
                                    if context_menu_row(
                                        ui,
                                        IconKind::Pin,
                                        if is_pinned_now { "Lepas sematan" } else { "Sematkan" },
                                        is_pinned_now.then_some(ACCENT_GOLD),
                                        false,
                                    ) {
                                        pin_queue_idx = Some(*q_idx);
                                        ui.close();
                                    }
                                    context_menu_divider(ui);
                                    if context_menu_row(
                                        ui,
                                        IconKind::Favorite,
                                        if liked_now { "Disukai (Hapus)" } else { "Suka lagu" },
                                        liked_now.then_some(GLASS_TERRACOTTA),
                                        false,
                                    ) {
                                        like_track = Some(t.clone());
                                        ui.close();
                                    }
                                    if context_menu_row(
                                        ui,
                                        IconKind::AddPlaylist,
                                        "Tambahkan ke playlist",
                                        Some(ACCENT_GOLD),
                                        false,
                                    ) {
                                        add_pl_track = Some(t.clone());
                                        ui.close();
                                    }
                                    context_menu_divider(ui);
                                    if context_menu_row(
                                        ui,
                                        IconKind::Clear,
                                        "Hapus dari antrean",
                                        Some(GLASS_TERRACOTTA),
                                        false,
                                    ) {
                                        remove_queue_idx = Some(*q_idx);
                                        ui.close();
                                    }
                                });
                            }

                            // Single amber drop slot at live landing position + opaque Order::Tooltip ghost card
                            if let Some(slot_r) = drop_slot_rect {
                                paint_drop_slot(ui.painter(), slot_r, 10);
                            }
                            if let Some((ghost_r, gt, g_num)) = ghost_draw {
                                let cov_id = gt.cover.as_ref().and_then(|u| self.covers.get(u)).map(|t| t.id());
                                paint_queue_drag_ghost(ctx, "qv", ghost_r, 12, &gt, cov_id, Some(g_num));
                            }
                        }
                    });

                // Section 3: Rekomendasi Autoplay
                if self.autoplay && (!ap_items.is_empty() || self.autoplay_fetching) {
                    ui.add_space(16.0);
                    ui.label(
                        RichText::new("Rekomendasi Autoplay")
                            .strong()
                            .size(13.5)
                            .color(TEXT_MAIN),
                    );
                    ui.add_space(6.0);
                    Frame::new()
                        .fill(SURFACE_PANEL)
                        .stroke(Stroke::new(
                            1.0,
                            Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                        ))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width((content_w - 20.0).max(160.0));
                            if ap_items.is_empty() {
                                ui.label(
                                    RichText::new("Memuat rekomendasi…")
                                        .size(12.0)
                                        .color(TEXT_DIMMED),
                                );
                            } else {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let row_h = 46.0_f32;
                                let drag_active = self.queue_drag.filter(|d| d.surface == "qva");
                                let pointer_y = ctx.input(|i| i.pointer.latest_pos().map(|p| p.y));
                                let first_top = ui.cursor().min.y;
                                let row_full_w = ui.available_width();
                                let mut cur_target = drag_active.map(|d| d.to_idx);
                                let mut drop_slot_rect: Option<Rect> = None;
                                let mut ghost_draw: Option<(Rect, Track)> = None;

                                if let (Some(drag), Some(py)) = (drag_active, pointer_y) {
                                    let ap_len = ap_items.len();
                                    if ap_len > 0 {
                                        let ghost_cy = py - drag.grab_offset_y + row_h * 0.5;
                                        let new_to = ((ghost_cy - first_top) / row_h)
                                            .floor()
                                            .clamp(0.0, (ap_len - 1) as f32) as usize;
                                        if let Some(d) = self.queue_drag.as_mut() {
                                            d.to_idx = new_to;
                                        }
                                        cur_target = Some(new_to);
                                        drop_slot_rect = Some(Rect::from_min_size(
                                            Pos2::new(ui.cursor().min.x, first_top + new_to as f32 * row_h),
                                            Vec2::new(row_full_w, row_h),
                                        ));
                                    }
                                }

                                for (ai, t) in &ap_items {
                                    covers_needed.push(t.cover.clone());
                                    let row_w = ui.available_width();
                                    let (base_r, resp) = ui.allocate_exact_size(
                                        Vec2::new(row_w, row_h),
                                        Sense::click_and_drag(),
                                    );
                                    let is_dragged = drag_active.is_some_and(|d| d.from_idx == *ai);
                                    if resp.drag_started_by(PointerButton::Primary) {
                                        let grab = pointer_y
                                            .map(|py| (py - base_r.top()).clamp(0.0, row_h))
                                            .unwrap_or(row_h * 0.5);
                                        self.queue_drag = Some(QueueDragState {
                                            surface: "qva",
                                            from_idx: *ai,
                                            to_idx: *ai,
                                            grab_offset_y: grab,
                                        });
                                    }

                                    let target_shift = match (drag_active, cur_target) {
                                        (Some(drag), Some(to)) if !is_dragged => {
                                            if drag.from_idx < to && *ai > drag.from_idx && *ai <= to {
                                                -row_h
                                            } else if drag.from_idx > to && *ai >= to && *ai < drag.from_idx {
                                                row_h
                                            } else {
                                                0.0
                                            }
                                        }
                                        _ => 0.0,
                                    };
                                    let anim_shift = if drag_active.is_some() {
                                        ctx.animate_value_with_time(
                                            ui.make_persistent_id(("qva_shift", *ai)),
                                            target_shift,
                                            0.14,
                                        )
                                    } else {
                                        0.0
                                    };
                                    let r = base_r.translate(Vec2::new(0.0, anim_shift));

                                    if is_dragged {
                                        if let (Some(drag), Some(py)) = (drag_active, pointer_y) {
                                            let ghost_r = Rect::from_min_size(
                                                Pos2::new(base_r.left(), py - drag.grab_offset_y),
                                                base_r.size(),
                                            );
                                            ghost_draw = Some((ghost_r, t.clone()));
                                        }
                                    } else {
                                        if resp.hovered() && drag_active.is_none() {
                                            ui.ctx().set_cursor_icon(CursorIcon::Grab);
                                            ui.painter().rect_filled(
                                                r,
                                                CornerRadius::same(10),
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 14),
                                            );
                                        }
                                        let inner_r = r.shrink2(Vec2::new(8.0, 4.0));
                                        let mut row_ui = ui.new_child(
                                            egui::UiBuilder::new().max_rect(inner_r),
                                        );
                                        row_ui.set_clip_rect(inner_r.intersect(ui.clip_rect()));
                                        row_ui.horizontal_centered(|ui| {
                                            ui.spacing_mut().item_spacing.x = 8.0;
                                            let (grip_r, _) =
                                                ui.allocate_exact_size(Vec2::new(14.0, 20.0), Sense::hover());
                                            paint_drag_grip(
                                                ui.painter(),
                                                grip_r.center(),
                                                if resp.hovered() { TEXT_MUTED } else { TEXT_DIMMED },
                                            );
                                            let (cov_r, _) =
                                                ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                                            if let Some(tex) =
                                                t.cover.as_ref().and_then(|u| self.covers.get(u))
                                            {
                                                paint_rounded_image(ui.painter(), cov_r, tex.id(), 8);
                                            } else {
                                                ui.painter().rect_filled(
                                                    cov_r,
                                                    CornerRadius::same(8),
                                                    SURFACE_CARD,
                                                );
                                            }
                                            ui.vertical(|ui| {
                                                ui.spacing_mut().item_spacing.y = 1.0;
                                                ui.set_max_width((row_w - 150.0).max(80.0));
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&t.name)
                                                            .strong()
                                                            .size(12.5)
                                                            .color(TEXT_MAIN),
                                                    )
                                                    .truncate(),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&t.artist)
                                                            .size(11.0)
                                                            .color(TEXT_MUTED),
                                                    )
                                                    .truncate(),
                                                );
                                            });
                                            if let Some(d) = t.duration.filter(|&v| v > 0) {
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(format_time(d as f64))
                                                                .monospace()
                                                                .size(11.0)
                                                                .color(TEXT_DIMMED),
                                                        );
                                                    },
                                                );
                                            }
                                        });
                                    }
                                    if resp.clicked() && drag_active.is_none() {
                                        play_ap_idx = Some(*ai);
                                    }
                                    let liked_now = self.library.is_liked(&t.id);
                                    let menu_cov = t.cover.as_ref().and_then(|u| self.covers.get(u)).map(|tex| tex.id());
                                    resp.context_menu(|ui| {
                                        style_glass_context_menu(ui);
                                        context_menu_header(ui, &t.name, &t.artist, t.duration, menu_cov);
                                        if context_menu_row(ui, IconKind::Play, "Putar sekarang", None, false) {
                                            play_ap_idx = Some(*ai);
                                            ui.close();
                                        }
                                        if context_menu_row(ui, IconKind::Next, "Putar selanjutnya", None, false) {
                                            play_next_track = Some(t.clone());
                                            ui.close();
                                        }
                                        if context_menu_row(ui, IconKind::AddQueue, "Tambahkan ke antrean", None, false) {
                                            enqueue_track = Some(t.clone());
                                            ui.close();
                                        }
                                        context_menu_divider(ui);
                                        if context_menu_row(
                                            ui,
                                            IconKind::Favorite,
                                            if liked_now { "Disukai (Hapus)" } else { "Suka lagu" },
                                            liked_now.then_some(GLASS_TERRACOTTA),
                                            false,
                                        ) {
                                            like_track = Some(t.clone());
                                            ui.close();
                                        }
                                        if context_menu_row(
                                            ui,
                                            IconKind::AddPlaylist,
                                            "Tambahkan ke playlist",
                                            Some(ACCENT_GOLD),
                                            true,
                                        ) {
                                            add_pl_track = Some(t.clone());
                                            ui.close();
                                        }
                                    });
                                }

                                if let Some(slot_r) = drop_slot_rect {
                                    paint_drop_slot(ui.painter(), slot_r, 10);
                                }
                                if let Some((ghost_r, gt)) = ghost_draw {
                                    let cov_id = gt.cover.as_ref().and_then(|u| self.covers.get(u)).map(|t| t.id());
                                    paint_queue_drag_ghost(ctx, "qva", ghost_r, 12, &gt, cov_id, None);
                                }
                            }
                        });
                }
            });
        });

        for cov in covers_needed {
            self.request_cover(&cov, ctx);
        }
        if toggle_play_now {
            let snap = self.media.snapshot();
            self.toggle_play(&snap, ctx);
        }
        if toggle_autoplay {
            self.autoplay = !self.autoplay;
            self.sync_auto_advance();
            self.save_prefs();
            if self.autoplay && self.autoplay_queue.is_empty() {
                self.maybe_fetch_autoplay(ctx);
            }
        }
        if toggle_shuf {
            self.toggle_shuffle();
        }
        if clear_upcoming {
            if let Some(ci) = self.queue_index {
                self.queue.truncate(ci + 1);
            } else {
                self.queue.clear();
            }
            self.sync_auto_advance();
            self.save_prefs();
            self.show_toast("Antrean berikutnya dibersihkan");
        }
        if let Some(idx) = pin_queue_idx {
            if idx < self.queue.len() {
                let tid = self.queue[idx].id.clone();
                if let Some(pos) = self.pinned_queue_ids.iter().position(|id| id == &tid) {
                    self.pinned_queue_ids.remove(pos);
                    self.show_toast("Sematan dilepas");
                } else {
                    self.pinned_queue_ids.insert(0, tid);
                    if idx > 0 {
                        let pinned_track = self.queue.remove(idx);
                        self.queue.insert(0, pinned_track);
                        if let Some(ci) = self.queue_index {
                            self.queue_index = Some(if ci == idx {
                                0
                            } else if ci < idx {
                                ci + 1
                            } else {
                                ci
                            });
                        }
                    }
                    self.sync_auto_advance();
                    self.save_prefs();
                    self.show_toast("Lagu disematkan ke posisi pertama");
                }
            }
        }
        if let Some(idx) = remove_queue_idx {
            if idx < self.queue.len() {
                let removed = self.queue.remove(idx);
                self.pinned_queue_ids.retain(|id| id != &removed.id);
                if let Some(ci) = self.queue_index {
                    if idx < ci && ci > 0 {
                        self.queue_index = Some(ci - 1);
                    }
                }
                self.sync_auto_advance();
                self.save_prefs();
            }
        }
        if let Some(idx) = play_queue_idx {
            if idx < self.queue.len() {
                self.queue_index = Some(idx);
                self.start_current_track(0.0, true, ctx.clone());
            }
        }
        if let Some(ai) = play_ap_idx {
            if ai < self.autoplay_queue.len() {
                let picked = self.autoplay_queue.remove(ai);
                self.queue.push(picked);
                self.queue_index = Some(self.queue.len() - 1);
                self.start_current_track(0.0, true, ctx.clone());
            }
        }
        if let Some(t) = play_next_track {
            self.enqueue_track(t, true, ctx);
        }
        if let Some(t) = enqueue_track {
            self.enqueue_track(t, false, ctx);
        }
        if let Some(t) = like_track {
            let liked = self.library.toggle_like(t);
            let _ = save_library(&self.library_path, &self.library);
            self.show_toast(if liked {
                "Ditambahkan ke Lagu Disukai"
            } else {
                "Dihapus dari Lagu Disukai"
            });
        }
        if let Some(t) = add_pl_track {
            self.playlist_modal = PlaylistModal::AddTrack { track: t };
        }
    }

    fn render_settings_view(&mut self, ui: &mut Ui, _ctx: &egui::Context) {
        let content_w = ui.available_width();
        let wide = content_w >= 620.0;
        let card_inner_w = (content_w - 32.0).max(160.0);

        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width(content_w);

                // Screen Header
                let st_tr = self.language.strings();
                ui.label(RichText::new(st_tr.settings_eyebrow).monospace().size(10.0).color(ACCENT_GOLD));
                ui.label(RichText::new(st_tr.settings_title).strong().size(20.0).color(TEXT_MAIN));
                ui.label(
                    RichText::new(st_tr.settings_subtitle)
                        .size(12.0)
                        .color(TEXT_MUTED),
                );
                ui.add_space(16.0);

                // ── Grup 1: Audio & Pemutaran ──
                ui.label(
                    RichText::new(st_tr.settings_group_audio)
                        .monospace()
                        .size(10.0)
                        .color(TEXT_DIMMED),
                );
                ui.add_space(6.0);

                let mut eq_changed = false;
                let mut toggle_autoplay = false;
                let mut toggle_eq = false;
                Frame::new()
                    .fill(SURFACE_PANEL)
                    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18)))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::same(if wide { 16 } else { 14 }))
                    .show(ui, |ui| {
                        ui.set_width(card_inner_w);

                        // Row 1: Kualitas Audio (always a crisp horizontal 3-column segmented control)
                        ui.label(RichText::new(st_tr.settings_audio_quality_title).strong().size(13.5).color(TEXT_MAIN));
                        ui.label(
                            RichText::new(st_tr.settings_audio_quality_sub)
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(8.0);
                        Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(12, 12, 18, 200))
                            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 16)))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(3))
                            .show(ui, |ui| {
                                let seg_inner = (card_inner_w - 6.0).max(120.0);
                                let seg_h = if wide { 32.0 } else { 44.0 };
                                let seg_w = ((seg_inner - 6.0) / 3.0).max(80.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 3.0;
                                    for q in AudioQualityPref::ALL.iter() {
                                        let active = self.audio_quality == *q;
                                        let (r, resp) = ui.allocate_exact_size(
                                            Vec2::new(seg_w, seg_h),
                                            Sense::click(),
                                        );
                                        if resp.hovered() {
                                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                        }
                                        if active {
                                            ui.painter().rect_filled(
                                                r,
                                                CornerRadius::same(9),
                                                ACCENT_BRASS,
                                            );
                                        } else if resp.hovered() {
                                            ui.painter().rect_filled(
                                                r,
                                                CornerRadius::same(9),
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 14),
                                            );
                                        }
                                        let q_label = match *q {
                                            AudioQualityPref::High => st_tr.settings_quality_high,
                                            AudioQualityPref::Normal => st_tr.settings_quality_normal,
                                            AudioQualityPref::DataSaver => st_tr.settings_quality_saver,
                                        };
                                        if wide {
                                            let label = format!("{} · {}", q_label, q.detail());
                                            ui.painter().text(
                                                r.center(),
                                                egui::Align2::CENTER_CENTER,
                                                label,
                                                FontId::proportional(11.5),
                                                if active { BG_STUDIO } else { TEXT_MUTED },
                                            );
                                        } else {
                                            ui.painter().text(
                                                r.center() - Vec2::new(0.0, 7.0),
                                                egui::Align2::CENTER_CENTER,
                                                q_label,
                                                FontId::proportional(11.5),
                                                if active { BG_STUDIO } else { TEXT_MAIN },
                                            );
                                            ui.painter().text(
                                                r.center() + Vec2::new(0.0, 8.0),
                                                egui::Align2::CENTER_CENTER,
                                                q.detail(),
                                                FontId::monospace(9.0),
                                                if active {
                                                    Color32::from_rgba_unmultiplied(17, 17, 16, 200)
                                                } else {
                                                    TEXT_DIMMED
                                                },
                                            );
                                        }
                                        if resp.clicked() && !active {
                                            self.audio_quality = *q;
                                            self.save_prefs();
                                        }
                                    }
                                });
                            });

                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(10.0);

                        // Row 2: Putar otomatis (Glisse Toggle Switch!)
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_max_width((card_inner_w - 64.0).max(120.0));
                                ui.label(RichText::new(st_tr.settings_autoplay_title).strong().size(13.0).color(TEXT_MAIN));
                                ui.label(
                                    RichText::new(st_tr.settings_autoplay_sub)
                                        .size(11.5)
                                        .color(TEXT_MUTED),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if glisse_toggle_switch(ui, "set_autoplay_tog", self.autoplay)
                                    .on_hover_text(if self.autoplay { st_tr.settings_on } else { st_tr.settings_off })
                                    .clicked()
                                {
                                    toggle_autoplay = true;
                                }
                            });
                        });

                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(10.0);

                        // Row 3: Equalizer 5-Band (60 Hz - 14 kHz) with Glisse Toggle Switch!
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(st_tr.settings_eq_title).strong().size(13.5).color(TEXT_MAIN));
                                ui.label(
                                    RichText::new(if self.eq.enabled {
                                        format!("{}: {}", st_tr.settings_eq_active_prefix, self.eq.preset.label())
                                    } else {
                                        st_tr.settings_eq_inactive.to_string()
                                    })
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if glisse_toggle_switch(ui, "set_eq_tog", self.eq.enabled)
                                    .on_hover_text(if self.eq.enabled { "Aktif" } else { "Mati" })
                                    .clicked()
                                {
                                    toggle_eq = true;
                                }
                                if self.eq.enabled
                                    && glisse_button(
                                        ui,
                                        "eq_reset_btn",
                                        "Reset",
                                        Vec2::new(56.0, 26.0),
                                        GlisseVariant::Ghost,
                                    )
                                    .clicked()
                                {
                                    self.eq.apply_preset(EqPreset::Flat);
                                    eq_changed = true;
                                }
                            });
                        });

                        if self.eq.enabled {
                            ui.add_space(10.0);
                            if wide {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                                    for (i, preset) in EqPreset::SELECTABLE.iter().enumerate() {
                                        let active = self.eq.preset == *preset;
                                        let var = if active {
                                            GlisseVariant::ActiveTint(ACCENT_BRASS)
                                        } else {
                                            GlisseVariant::Glass
                                        };
                                        let w = (preset.label().len() as f32 * 7.2 + 22.0).max(58.0);
                                        if glisse_button(ui, ("eq_preset", i), preset.label(), Vec2::new(w, 26.0), var)
                                            .clicked()
                                        {
                                            self.eq.apply_preset(*preset);
                                            eq_changed = true;
                                        }
                                    }
                                });
                            } else {
                                // Balanced 4-column preset grid on Compact (no awkward 5+2 orphan row)
                                let col_w = ((card_inner_w - 18.0) / 4.0).max(60.0);
                                for chunk in EqPreset::SELECTABLE.chunks(4) {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        for (j, preset) in chunk.iter().enumerate() {
                                            let active = self.eq.preset == *preset;
                                            let var = if active {
                                                GlisseVariant::ActiveTint(ACCENT_BRASS)
                                            } else {
                                                GlisseVariant::Glass
                                            };
                                            if glisse_button(
                                                ui,
                                                ("eq_preset_c", preset.label(), j),
                                                preset.label(),
                                                Vec2::new(col_w, 28.0),
                                                var,
                                            )
                                            .clicked()
                                            {
                                                self.eq.apply_preset(*preset);
                                                eq_changed = true;
                                            }
                                        }
                                    });
                                    ui.add_space(5.0);
                                }
                            }

                            ui.add_space(8.0);
                            let eq_slider_w = (card_inner_w - 132.0).clamp(110.0, 640.0);
                            for (i, label) in EQ_BAND_LABELS.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        Vec2::new(50.0, 18.0),
                                        egui::Label::new(
                                            RichText::new(*label)
                                                .monospace()
                                                .size(11.0)
                                                .color(TEXT_MUTED),
                                        ),
                                    );
                                    ui.add_space(6.0);
                                    let mut val = self.eq.gains_db[i] as f64;
                                    if studio_slider(
                                        ui,
                                        ("eq_band", i),
                                        &mut val,
                                        -(EQ_MAX_GAIN_DB as f64)..=(EQ_MAX_GAIN_DB as f64),
                                        eq_slider_w,
                                        ACCENT_BRASS,
                                    )
                                    .changed()
                                    {
                                        self.eq.gains_db[i] = val as f32;
                                        self.eq.preset = EqPreset::Custom;
                                        self.eq.enabled = true;
                                        eq_changed = true;
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(format!("{:+.1} dB", self.eq.gains_db[i]))
                                                .monospace()
                                                .size(10.5)
                                                .color(ACCENT_GOLD),
                                        );
                                    });
                                });
                                ui.add_space(4.0);
                            }
                        }
                    });
                if toggle_autoplay {
                    self.autoplay = !self.autoplay;
                    self.sync_auto_advance();
                    self.save_prefs();
                }
                if toggle_eq {
                    self.eq.enabled = !self.eq.enabled;
                    eq_changed = true;
                }
                if eq_changed {
                    self.eq.sanitize();
                    self.media.set_eq(self.eq.clone());
                    self.prefs_dirty_at = Some(Instant::now());
                }

                ui.add_space(16.0);
                // ── Grup 2: Penyimpanan Lokal ──
                ui.label(
                    RichText::new(st_tr.settings_group_storage)
                        .monospace()
                        .size(10.0)
                        .color(TEXT_DIMMED),
                );
                ui.add_space(6.0);

                let mut open_offline = false;
                Frame::new()
                    .fill(SURFACE_PANEL)
                    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18)))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(card_inner_w);
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(st_tr.settings_offline_title).strong().size(13.5).color(TEXT_MAIN));
                                ui.label(
                                    RichText::new(format!(
                                        "{} {} · {} {} (Opus / M4A)",
                                        self.offline_index.entries.len(),
                                        if self.language == Language::En { "tracks" } else { "lagu" },
                                        format_bytes(self.offline_index.total_bytes()),
                                        st_tr.settings_offline_used,
                                    ))
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if glisse_icon_text_button(
                                    ui,
                                    "set_open_offline_btn",
                                    IconKind::Download,
                                    st_tr.settings_offline_manage,
                                    Vec2::new(92.0, 28.0),
                                    GlisseVariant::Glass,
                                )
                                .clicked()
                                {
                                    open_offline = true;
                                }
                            });
                        });
                    });
                if open_offline {
                    self.navigate_to(ActiveView::Offline);
                }

                ui.add_space(16.0);
                // ── Grup 3: Sistem & Aplikasi (Glisse Toggle Switch + Bahasa/Language!) ──
                let tr = self.language.strings();
                ui.label(
                    RichText::new(tr.settings_group_system)
                        .monospace()
                        .size(10.0)
                        .color(TEXT_DIMMED),
                );
                ui.add_space(6.0);

                let startup_on = self.startup_item.is_checked();
                let tray_on = self.close_action == Some(CloseAction::MinimizeToTray);
                let mut toggle_startup = false;
                let mut toggle_tray = false;
                let mut next_lang: Option<Language> = None;
                Frame::new()
                    .fill(SURFACE_PANEL)
                    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18)))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(card_inner_w);
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_max_width((card_inner_w - 64.0).max(120.0));
                                ui.label(RichText::new(tr.settings_startup_title).strong().size(13.0).color(TEXT_MAIN));
                                ui.label(
                                    RichText::new(tr.settings_startup_sub)
                                        .size(11.5)
                                        .color(TEXT_MUTED),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if glisse_toggle_switch(ui, "set_startup_tog", startup_on)
                                    .on_hover_text(if startup_on { "Aktif" } else { "Mati" })
                                    .clicked()
                                {
                                    toggle_startup = true;
                                }
                            });
                        });

                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(10.0);

                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_max_width((card_inner_w - 64.0).max(120.0));
                                ui.label(RichText::new(tr.settings_tray_title).strong().size(13.0).color(TEXT_MAIN));
                                ui.label(
                                    RichText::new(tr.settings_tray_sub)
                                        .size(11.5)
                                        .color(TEXT_MUTED),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if glisse_toggle_switch(ui, "set_tray_tog", tray_on)
                                    .on_hover_text(if tray_on { "Aktif" } else { "Mati" })
                                    .clicked()
                                {
                                    toggle_tray = true;
                                }
                            });
                        });

                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(10.0);

                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_max_width((card_inner_w - 196.0).max(110.0));
                                ui.label(RichText::new(tr.settings_language_title).strong().size(13.0).color(TEXT_MAIN));
                                ui.label(
                                    RichText::new(tr.settings_language_sub)
                                        .size(11.5)
                                        .color(TEXT_MUTED),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                for lang in [Language::En, Language::Id] {
                                    let active = self.language == lang;
                                    if glisse_button(
                                        ui,
                                        ("set_lang_btn", lang.code()),
                                        lang.label(),
                                        Vec2::new(84.0, 30.0),
                                        if active {
                                            GlisseVariant::Filled(ACCENT_BRASS)
                                        } else {
                                            GlisseVariant::Glass
                                        },
                                    )
                                    .clicked()
                                        && !active
                                    {
                                        next_lang = Some(lang);
                                    }
                                    ui.add_space(6.0);
                                }
                            });
                        });
                    });

                if let Some(lang) = next_lang {
                    self.language = lang;
                    self.save_prefs();
                    self.show_toast(format!("{} : {}", lang.strings().settings_language_title, lang.full_label()));
                }

                if toggle_startup {
                    let next = !startup_on;
                    if crate::run_at_startup::set_enabled(next) {
                        self.startup_item.set_checked(next);
                    } else {
                        self.show_toast("Gagal mengubah pengaturan startup");
                    }
                }
                if toggle_tray {
                    let next = !tray_on;
                    self.close_action = if next {
                        Some(CloseAction::MinimizeToTray)
                    } else {
                        None
                    };
                    self.tray_close_item.set_checked(next);
                    self.save_prefs();
                }

                ui.add_space(16.0);
                // ── Grup 4: Pembaruan ──
                ui.label(
                    RichText::new(st_tr.settings_group_updates)
                        .monospace()
                        .size(10.0)
                        .color(TEXT_DIMMED),
                );
                ui.add_space(6.0);

                let mut do_check_update = false;
                let mut open_release_url: Option<String> = None;
                Frame::new()
                    .fill(SURFACE_PANEL)
                    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18)))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(card_inner_w);
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!("Nada v{}", env!("CARGO_PKG_VERSION")))
                                        .strong()
                                        .size(13.5)
                                        .color(TEXT_MAIN),
                                );
                                if self.update_checking {
                                    ui.horizontal(|ui| {
                                        let (d, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                                        ui.painter().circle_filled(d.center(), 3.2, ACCENT_GOLD);
                                        ui.label(
                                            RichText::new(st_tr.settings_checking_update)
                                                .size(11.5)
                                                .color(ACCENT_GOLD),
                                        );
                                    });
                                } else if let Some(status) = &self.update_status {
                                    match status {
                                        Ok(info) if info.is_newer => {
                                            ui.horizontal(|ui| {
                                                let (d, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                                                ui.painter().circle_filled(d.center(), 3.2, ACCENT_GOLD);
                                                ui.label(
                                                    RichText::new(format!("{} {}", st_tr.settings_update_available, info.latest_tag))
                                                        .size(11.5)
                                                        .color(ACCENT_GOLD),
                                                );
                                            });
                                        }
                                        Ok(_) => {
                                            ui.horizontal(|ui| {
                                                let (d, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                                                ui.painter().circle_filled(d.center(), 3.2, STATUS_JADE);
                                                ui.label(
                                                    RichText::new(st_tr.settings_update_latest)
                                                        .size(11.5)
                                                        .color(STATUS_JADE),
                                                );
                                            });
                                        }
                                        Err(err) => {
                                            ui.horizontal(|ui| {
                                                let (d, _) = ui.allocate_exact_size(Vec2::splat(7.0), Sense::hover());
                                                ui.painter().circle_filled(d.center(), 3.2, GLASS_TERRACOTTA);
                                                ui.label(
                                                    RichText::new(err)
                                                        .size(11.5)
                                                        .color(GLASS_TERRACOTTA),
                                                );
                                            });
                                        }
                                    }
                                }
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let btn_label = if self.update_checking {
                                    st_tr.settings_checking_update
                                } else {
                                    st_tr.settings_check_update
                                };
                                if glisse_icon_text_button(
                                    ui,
                                    "set_check_update_btn",
                                    IconKind::Refresh,
                                    btn_label,
                                    Vec2::new(132.0, 28.0),
                                    GlisseVariant::Glass,
                                )
                                .clicked()
                                    && !self.update_checking
                                {
                                    do_check_update = true;
                                }
                                if let Some(Ok(info)) = &self.update_status {
                                    if info.is_newer
                                        && glisse_button(
                                            ui,
                                            "set_download_update_btn",
                                            "Unduh",
                                            Vec2::new(70.0, 28.0),
                                            GlisseVariant::Filled(ACCENT_BRASS),
                                        )
                                        .clicked()
                                    {
                                        open_release_url = Some(info.release_url.clone());
                                    }
                                }
                            });
                        });
                    });

                if do_check_update {
                    self.check_updates(_ctx);
                }
                if let Some(url) = open_release_url {
                    _ctx.open_url(egui::OpenUrl::new_tab(url));
                }
            });
        });
    }

    fn check_updates(&mut self, ctx: &egui::Context) {
        if self.update_checking {
            return;
        }
        self.update_checking = true;
        let client = self.cover_http.clone();
        let tx = self.ev_tx.clone();
        let ctx_cl = ctx.clone();
        self.rt.spawn(async move {
            let res = check_for_updates(&client).await;
            let _ = tx.send(AsyncEvent::UpdateChecked(res));
            ctx_cl.request_repaint();
        });
    }

    fn render_offline_view(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let total = self.offline_index.total_bytes();
        let count = self.offline_index.entries.len();
        let mut do_sync = false;
        let mut do_shuffle = false;
        let mut ask_delete: Option<(String, String)> = None;

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(if self.language == Language::En { "LOCAL STORAGE" } else { "PENYIMPANAN LOKAL" }).monospace().size(10.0).color(STATUS_JADE));
                ui.label(RichText::new(if self.language == Language::En { "Offline Downloads" } else { "Unduhan Luring" }).strong().size(19.0).color(TEXT_MAIN));
                ui.label(
                    RichText::new(format!(
                        "{count} lagu · {} terpakai (Opus / M4A)",
                        format_bytes(total)
                    ))
                    .size(11.5)
                    .color(TEXT_MUTED),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if glisse_icon_text_button(
                    ui,
                    "off_sync_btn",
                    IconKind::Refresh,
                    "Sinkronkan Semua",
                    Vec2::new(146.0, 30.0),
                    GlisseVariant::Glass,
                )
                .clicked()
                {
                    do_sync = true;
                }
                if count > 0
                    && glisse_icon_text_button(
                        ui,
                        "off_shuffle_btn",
                        IconKind::Shuffle,
                        "Putar Acak",
                        Vec2::new(108.0, 30.0),
                        GlisseVariant::Filled(ACCENT_BRASS),
                    )
                    .clicked()
                {
                    do_shuffle = true;
                }
            });
        });

        ui.add_space(10.0);
        // Storage bar (16 GB soft reference)
        let cap_bytes = 16.0 * 1024.0 * 1024.0 * 1024.0;
        let frac = (total as f32 / cap_bytes as f32).clamp(0.0, 1.0);
        Frame::new()
            .fill(SURFACE_PANEL)
            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 16)))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if self.language == Language::En { "Capacity" } else { "Kapasitas" }).size(11.5).color(TEXT_MUTED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{} / 16 GB", format_bytes(total)))
                                .monospace()
                                .size(11.0)
                                .color(STATUS_JADE),
                        );
                    });
                });
                ui.add_space(6.0);
                let (bar_r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
                ui.painter().rect_filled(bar_r, CornerRadius::same(3), SURFACE_CARD);
                if frac > 0.002 {
                    let fill_r = Rect::from_min_size(bar_r.min, Vec2::new((bar_r.width() * frac).max(6.0), bar_r.height()));
                    ui.painter().rect_filled(fill_r, CornerRadius::same(3), STATUS_JADE);
                }
            });

        ui.add_space(10.0);
        // Filter chips: Semua / Opus / M4A
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (idx, lbl) in [(0u8, "Semua"), (1u8, "Opus"), (2u8, "M4A")] {
                let var = if self.offline_filter == idx {
                    GlisseVariant::ActiveTint(ACCENT_BRASS)
                } else {
                    GlisseVariant::Glass
                };
                if glisse_button(ui, ("off_filter", idx), lbl, Vec2::new(66.0, 26.0), var).clicked() {
                    self.offline_filter = idx;
                }
            }
        });

        ui.add_space(10.0);
        let filtered: Vec<_> = self
            .offline_index
            .entries
            .iter()
            .filter(|e| match self.offline_filter {
                1 => e.format.eq_ignore_ascii_case("opus"),
                2 => e.format.eq_ignore_ascii_case("m4a"),
                _ => true,
            })
            .cloned()
            .collect();

        Frame::new()
            .fill(SURFACE_PANEL)
            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 16)))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if filtered.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "Belum ada file unduhan. Folder lokal: {}",
                            self.offline_dir.display()
                        ))
                        .size(12.0)
                        .color(TEXT_DIMMED),
                    );
                } else {
                    for (idx, e) in filtered.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&e.title).strong().size(13.0).color(TEXT_MAIN),
                                    )
                                    .truncate(),
                                );
                                ui.label(
                                    RichText::new(format!("{} · {} · {}", e.artist, e.format, format_bytes(e.size_bytes)))
                                        .size(11.0)
                                        .color(TEXT_MUTED),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if glisse_icon_button(
                                    ui,
                                    ("off_del", idx),
                                    IconKind::Clear,
                                    Vec2::new(26.0, 26.0),
                                    GlisseVariant::Ghost,
                                )
                                .on_hover_text("Hapus file")
                                .clicked()
                                {
                                    ask_delete = Some((e.id.clone(), e.title.clone()));
                                }
                            });
                        });
                        if idx + 1 < filtered.len() {
                            ui.separator();
                        }
                    }
                }
            });

        if do_sync {
            let (ok_count, removed_count) = self.offline_index.sync_verify(&self.offline_dir);
            let _ = save_offline_index(&self.offline_dir, &self.offline_index);
            self.offline_modal = OfflineModal::SyncStatus {
                ok_count,
                removed_count,
            };
        }
        if do_shuffle && !filtered.is_empty() {
            let mut tracks: Vec<Track> = filtered
                .into_iter()
                .map(|e| Track {
                    id: e.id,
                    name: e.title,
                    artist: e.artist,
                    duration: e.duration,
                    cover: None,
                    video: false,
                })
                .collect();
            simple_shuffle(&mut tracks);
            self.set_queue(tracks, 0);
            self.start_current_track(0.0, true, ctx.clone());
        }
        if let Some((id, title)) = ask_delete {
            self.offline_modal = OfflineModal::ConfirmDelete { id, title };
        }
    }

    fn render_offline_modal(&mut self, ctx: &egui::Context) -> bool {
        if self.offline_modal == OfflineModal::None {
            return false;
        }
        let screen = ctx.content_rect();
        egui::Area::new(Id::unique("nada_off_modal_scrim"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(6, 7, 11, 175),
                );
                if resp.clicked() {
                    self.offline_modal = OfflineModal::None;
                }
            });

        let modal_w = (screen.width() - 32.0).clamp(280.0, 390.0);
        let state = self.offline_modal.clone();
        egui::Area::new(Id::unique("nada_off_modal_card"))
            .order(Order::Tooltip)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .constrain_to(screen)
            .show(ctx, |ui| {
                ui.set_width(modal_w);
                let bg_idx = ui.painter().add(Shape::Noop);
                let inner = Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| match state {
                        OfflineModal::None => {}
                        OfflineModal::ConfirmDelete { id, title } => {
                            ui.label(RichText::new(if self.language == Language::En { "DELETE FILE" } else { "HAPUS FILE" }).monospace().size(9.5).color(GLASS_TERRACOTTA));
                            ui.label(RichText::new(if self.language == Language::En { "Delete offline download?" } else { "Hapus unduhan luring?" }).strong().size(16.0).color(TEXT_MAIN));
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("File \"{title}\" akan dihapus dari penyimpanan lokal."))
                                    .size(12.0)
                                    .color(TEXT_MUTED),
                            );
                            ui.add_space(14.0);
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if glisse_button(
                                        ui,
                                        "off_confirm_del_btn",
                                        "Hapus",
                                        Vec2::new(78.0, 30.0),
                                        GlisseVariant::Filled(GLASS_TERRACOTTA),
                                    )
                                    .clicked()
                                    {
                                        self.offline_index.remove_entry(&self.offline_dir, &id);
                                        let _ = save_offline_index(&self.offline_dir, &self.offline_index);
                                        self.offline_modal = OfflineModal::None;
                                        self.show_toast("Unduhan dihapus");
                                    }
                                    ui.add_space(6.0);
                                    if glisse_button(
                                        ui,
                                        "off_cancel_del_btn",
                                        "Batal",
                                        Vec2::new(72.0, 30.0),
                                        GlisseVariant::Glass,
                                    )
                                    .clicked()
                                    {
                                        self.offline_modal = OfflineModal::None;
                                    }
                                });
                            });
                        }
                        OfflineModal::SyncStatus {
                            ok_count,
                            removed_count,
                        } => {
                            ui.label(RichText::new(if self.language == Language::En { "SYNC" } else { "SINKRONISASI" }).monospace().size(9.5).color(STATUS_JADE));
                            ui.label(RichText::new(if self.language == Language::En { "Check complete" } else { "Pemeriksaan selesai" }).strong().size(16.0).color(TEXT_MAIN));
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "{ok_count} file siap diputar offline. {removed_count} entri tidak ditemukan dibersihkan."
                                ))
                                .size(12.0)
                                .color(TEXT_MUTED),
                            );
                            ui.add_space(14.0);
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if glisse_button(
                                        ui,
                                        "off_sync_ok_btn",
                                        "Tutup",
                                        Vec2::new(78.0, 30.0),
                                        GlisseVariant::Filled(ACCENT_BRASS),
                                    )
                                    .clicked()
                                    {
                                        self.offline_modal = OfflineModal::None;
                                    }
                                });
                            });
                        }
                    });
                ui.painter()
                    .set(bg_idx, paint_floating_glass(inner.response.rect, 16, 244));
            });
        true
    }

    fn render_search_view(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let q_trim = self.search_query.trim().to_string();
        let has_query = !q_trim.is_empty();
        ui.vertical(|ui| {
            ui.label(
                RichText::new(if has_query {
                    "HASIL PENCARIAN"
                } else {
                    "EKSPLORASI KATALOG"
                })
                .monospace()
                .size(10.0)
                .color(ACCENT_GOLD),
            );
            let heading = if has_query {
                format!("Hasil untuk \"{}\"", q_trim)
            } else {
                "Cari lagu, video, album, atau artis".to_string()
            };
            ui.label(RichText::new(heading).strong().size(18.0).color(TEXT_MAIN));
        });

        ui.add_space(10.0);

        let mut pick_query: Option<String> = None;
        let mut clear_recent = false;
        if !self.recent_searches.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                ui.label(RichText::new(if self.language == Language::En { "Recent:" } else { "Terakhir:" }).size(11.5).color(TEXT_DIMMED));
                let recent_snapshot = self.recent_searches.clone();
                for (idx, term) in recent_snapshot.iter().enumerate() {
                    let chip_w = (term.chars().count() as f32 * 6.8 + 22.0).clamp(56.0, 180.0);
                    if glisse_button(
                        ui,
                        ("recent_search_chip", idx),
                        term,
                        Vec2::new(chip_w, 24.0),
                        GlisseVariant::Glass,
                    )
                    .clicked()
                    {
                        pick_query = Some(term.clone());
                    }
                }
                if ui
                    .add(
                        egui::Label::new(RichText::new(self.language.strings().queue_clear).size(11.0).color(TEXT_DIMMED))
                            .sense(Sense::click()),
                    )
                    .clicked()
                {
                    clear_recent = true;
                }
            });
            ui.add_space(10.0);
        }

        if clear_recent {
            self.recent_searches.clear();
            self.prefs_dirty_at = Some(Instant::now());
        }
        if let Some(q) = pick_query {
            self.search_query = q;
            self.trigger_search(ctx.clone());
            return;
        }

        // Empty search prompt with quick suggestion chips
        let is_empty_results = match self.search_tab {
            SearchTab::Tracks | SearchTab::Videos => self.results.is_empty(),
            SearchTab::Albums => self.album_results.is_empty(),
            SearchTab::Artists => self.artist_results.is_empty(),
        };
        if !has_query && is_empty_results && self.status_text.is_none() {
            Frame::new()
                .fill(SURFACE_PANEL)
                .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 16)))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(
                        RichText::new(if self.language == Language::En { "Type a song, artist, or album in the search box, or try:" } else { "Ketik judul lagu, artis, atau album di kolom pencarian, atau coba:" })
                            .size(12.5)
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(10.0);
                    let mut chosen: Option<&'static str> = None;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                        for (i, sug) in ["Hindia", "Nadin Amizah", "Tulus", "Bernadya"].iter().enumerate() {
                            let cw = (sug.len() as f32 * 7.0 + 26.0).max(72.0);
                            if glisse_button(
                                ui,
                                ("search_sug_chip", i),
                                sug,
                                Vec2::new(cw, 28.0),
                                GlisseVariant::Glass,
                            )
                            .clicked()
                            {
                                chosen = Some(sug);
                            }
                        }
                    });
                    if let Some(sug) = chosen {
                        self.search_query = sug.to_string();
                        self.trigger_search(ctx.clone());
                    }
                });
            return;
        }

        // Top result highlight card for Tracks / Videos
        if matches!(self.search_tab, SearchTab::Tracks | SearchTab::Videos) {
            if let Some(top) = self.results.first().cloned() {
                self.request_cover(&top.cover, ctx);
                let mut play_top = false;
                let mut top_enqueue = false;
                let mut top_add_pl = false;
                Frame::new()
                    .fill(SURFACE_PANEL)
                    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(245, 158, 11, 55)))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(if self.language == Language::En { "TOP RESULT" } else { "HASIL TERATAS" })
                                .monospace()
                                .size(9.5)
                                .color(ACCENT_GOLD),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            let (art_r, _) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
                            if let Some(tex) = top.cover.as_ref().and_then(|u| self.covers.get(u)) {
                                paint_rounded_image(ui.painter(), art_r, tex.id(), 8);
                            } else {
                                ui.painter().rect_filled(art_r, CornerRadius::same(8), SURFACE_CARD);
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.set_max_width((ui.available_width() - 180.0).max(90.0));
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&top.name).strong().size(14.5).color(TEXT_MAIN),
                                    )
                                    .truncate(),
                                );
                                let sub = if let Some(d) = top.duration {
                                    format!("{} · {}", top.artist, format_time(d as f64))
                                } else {
                                    top.artist.clone()
                                };
                                ui.add(
                                    egui::Label::new(RichText::new(sub).size(11.5).color(TEXT_MUTED))
                                        .truncate(),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if glisse_icon_text_button(
                                    ui,
                                    "search_top_play_btn",
                                    IconKind::Play,
                                    "Putar",
                                    Vec2::new(82.0, 30.0),
                                    GlisseVariant::Filled(ACCENT_BRASS),
                                )
                                .clicked()
                                {
                                    play_top = true;
                                }
                                if glisse_icon_button(
                                    ui,
                                    "search_top_add_pl_btn",
                                    IconKind::AddPlaylist,
                                    Vec2::splat(30.0),
                                    GlisseVariant::Glass,
                                )
                                .on_hover_text("Tambahkan ke playlist")
                                .clicked()
                                {
                                    top_add_pl = true;
                                }
                                if glisse_icon_button(
                                    ui,
                                    "search_top_add_queue_btn",
                                    IconKind::AddQueue,
                                    Vec2::splat(30.0),
                                    GlisseVariant::Glass,
                                )
                                .on_hover_text("Tambahkan ke antrean")
                                .clicked()
                                {
                                    top_enqueue = true;
                                }
                            });
                        });
                    });
                if play_top {
                    let list = self.results.clone();
                    self.play_single_from_list(list, 0, self.search_tab == SearchTab::Videos, ctx);
                }
                if top_enqueue {
                    self.enqueue_track(top.clone(), false, ctx);
                }
                if top_add_pl {
                    self.playlist_modal = PlaylistModal::AddTrack { track: top.clone() };
                }
                ui.add_space(10.0);
            }
        }

        match self.search_tab {
            SearchTab::Tracks | SearchTab::Videos => self.render_tracks_list(ui, ctx, None),
            SearchTab::Albums => self.render_album_list(ui, ctx),
            SearchTab::Artists => self.render_artist_list(ui, ctx),
        }
    }

    fn sidebar_nav_item(
        ui: &mut Ui,
        id_salt: impl std::hash::Hash + std::fmt::Debug,
        icon: IconKind,
        label: &str,
        width: f32,
        active: bool,
    ) -> egui::Response {
        let h = 34.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, h), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let hover_t = ui
            .ctx()
            .animate_bool_with_time(ui.make_persistent_id(id_salt), resp.hovered(), 0.12);
        let painter = ui.painter();
        if active {
            painter.rect_filled(
                rect,
                CornerRadius::same(10),
                Color32::from_rgba_unmultiplied(38, 39, 50, 230),
            );
            painter.rect_stroke(
                rect,
                CornerRadius::same(10),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 22)),
                StrokeKind::Inside,
            );
        } else if hover_t > 0.01 {
            painter.rect_filled(
                rect,
                CornerRadius::same(10),
                Color32::from_rgba_unmultiplied(255, 255, 255, (14.0 * hover_t) as u8),
            );
        }
        let icon_col = if active {
            ACCENT_GOLD
        } else if resp.hovered() {
            TEXT_MAIN
        } else {
            TEXT_MUTED
        };
        let text_col = if active || resp.hovered() {
            TEXT_MAIN
        } else {
            TEXT_MUTED
        };
        let icon_center = Pos2::new(rect.left() + 18.0, rect.center().y);
        paint_icon(ui, painter, icon_center, 16.0, icon, icon_col);
        painter.text(
            Pos2::new(rect.left() + 36.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0),
            text_col,
        );
        resp
    }

    fn render_expanded_sidebar(&mut self, ui: &mut Ui, ctx: &egui::Context, min_h: f32) {
        let bg_idx = ui.painter().add(Shape::Noop);
        let inner = Frame::new()
            .fill(Color32::TRANSPARENT)
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin::symmetric(12, 14))
            .show(ui, |ui| {
                ui.set_min_height((min_h - 28.0).max(120.0));
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.add_space(4.0);
                        ui.label(RichText::new("nada").size(22.0).strong().color(TEXT_MAIN));
                        ui.label(RichText::new(".").size(22.0).strong().color(ACCENT_GOLD));
                    });

                    ui.add_space(16.0);
                    let w = ui.available_width();
                    let tr = self.language.strings();
                    if Self::sidebar_nav_item(ui, "sb_home_btn", IconKind::Home, tr.nav_home, w, self.view == ActiveView::Home).clicked() {
                        if self.view != ActiveView::Home {
                            self.push_nav_history();
                        }
                        self.load_home(ctx.clone());
                    }
                    ui.add_space(2.0);
                    if Self::sidebar_nav_item(ui, "sb_search_btn", IconKind::Search, tr.nav_search, w, self.view == ActiveView::Search).clicked() {
                        self.navigate_to(ActiveView::Search);
                    }
                    ui.add_space(2.0);
                    if Self::sidebar_nav_item(ui, "sb_library_btn", IconKind::Library, tr.nav_library, w, self.view == ActiveView::Library).clicked() {
                        self.navigate_to(ActiveView::Library);
                    }
                    ui.add_space(2.0);
                    if Self::sidebar_nav_item(ui, "sb_queue_btn", IconKind::Queue, tr.nav_queue, w, self.view == ActiveView::Queue).clicked() {
                        self.queue_open = false;
                        self.navigate_to(ActiveView::Queue);
                    }
                    ui.add_space(2.0);
                    if Self::sidebar_nav_item(ui, "sb_profile_btn", IconKind::Profile, tr.nav_profile, w, self.view == ActiveView::Profile).clicked() {
                        self.navigate_to(ActiveView::Profile);
                    }
                    ui.add_space(2.0);
                    if Self::sidebar_nav_item(ui, "sb_settings_btn", IconKind::Settings, tr.nav_settings, w, self.view == ActiveView::Settings).clicked() {
                        self.navigate_to(ActiveView::Settings);
                    }

                    ui.add_space(14.0);
                    ui.separator();
                    ui.add_space(10.0);

                    // User-created local playlists header + Create (+) button
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(tr.nav_playlists_header)
                                .size(10.5)
                                .strong()
                                .color(TEXT_DIMMED),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if glisse_icon_button(
                                ui,
                                "sb_add_pl_btn",
                                IconKind::AddPlaylist,
                                Vec2::new(24.0, 24.0),
                                GlisseVariant::Ghost,
                            )
                            .on_hover_text("Buat Playlist Baru")
                            .clicked()
                            {
                                self.new_pl_name.clear();
                                self.new_pl_desc.clear();
                                self.playlist_modal = PlaylistModal::Create;
                            }
                        });
                    });
                    ui.add_space(6.0);

                    let mut open_local_pl: Option<String> = None;
                    let local_pls = self.library.playlists.clone();
                    let scroll_h = (ui.available_height() - 44.0).max(48.0);
                    egui::ScrollArea::vertical()
                        .id_salt("sb_playlists_scroll")
                        .max_height(scroll_h)
                        .show(ui, |ui| {
                            if local_pls.is_empty() {
                                ui.add_space(4.0);
                                Frame::new()
                                    .inner_margin(Margin::symmetric(6, 4))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(if self.language == Language::En { "No playlists yet." } else { "Belum ada playlist." })
                                                .size(11.5)
                                                .color(TEXT_DIMMED),
                                        );
                                    });
                            } else {
                                for lpl in &local_pls {
                                    let active = matches!(&self.view, ActiveView::LocalPlaylist { id } if id == &lpl.id);
                                    if Self::sidebar_nav_item(
                                        ui,
                                        ("sb_local_pl", &lpl.id),
                                        IconKind::Queue,
                                        &lpl.name,
                                        ui.available_width(),
                                        active,
                                    )
                                    .clicked()
                                    {
                                        open_local_pl = Some(lpl.id.clone());
                                    }
                                    ui.add_space(2.0);
                                }
                            }
                        });
                    if let Some(id) = open_local_pl {
                        self.navigate_to(ActiveView::LocalPlaylist { id });
                    }

                    // Push Mini-Player toggle cleanly to bottom of sidebar
                    let spacer = (ui.available_height() - 34.0).max(6.0);
                    ui.add_space(spacer);
                    if glisse_icon_text_button(
                        ui,
                        "sb_mini_footer_btn",
                        IconKind::Collapse,
                        "Mini-Player",
                        Vec2::new(w, 32.0),
                        GlisseVariant::Glass,
                    )
                    .on_hover_text("Kembali ke Mini-Player (430×640)")
                    .clicked()
                    {
                        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
                        ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(430.0, 640.0)));
                    }
                });
            });
        ui.painter()
            .set(bg_idx, paint_floating_glass(inner.response.rect, 16, 206));
    }

    fn render_expanded_topbar(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let bg_idx = ui.painter().add(Shape::Noop);
        let inner = Frame::new()
            .fill(Color32::TRANSPARENT)
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                let total_w = ui.available_width();
                let in_detail = matches!(
                    self.view,
                    ActiveView::Collection { .. }
                        | ActiveView::Album { .. }
                        | ActiveView::Artist { .. }
                        | ActiveView::LocalPlaylist { .. }
                        | ActiveView::LikedTracks
                );
                let row_h = 32.0;
                let (row_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, row_h), Sense::hover());

                // Left zone: Back button (functional across all screens & detail views)
                let left_w = 34.0;
                let left_rect = Rect::from_min_size(row_rect.min, Vec2::new(left_w, row_h));
                let mut left_ui = ui.new_child(egui::UiBuilder::new().max_rect(left_rect));
                left_ui.horizontal_centered(|ui| {
                    let can_back = in_detail || !self.nav_history.is_empty() || self.view != ActiveView::Home;
                    let back_resp = ui.add_enabled_ui(can_back, |ui| {
                        glisse_icon_button(
                            ui,
                            "exp_back_btn",
                            IconKind::Back,
                            Vec2::new(28.0, 28.0),
                            GlisseVariant::Glass,
                        )
                    }).inner;
                    if back_resp.on_hover_text("Kembali").clicked() && can_back {
                        if in_detail || !self.nav_history.is_empty() {
                            self.go_back(ctx);
                        } else {
                            self.load_home(ctx.clone());
                        }
                    }
                });

                // Right zone: 4-tab capsule + Refresh button tightly paired
                let right_w = 258.0;
                let right_rect = Rect::from_min_max(
                    Pos2::new(row_rect.max.x - right_w, row_rect.top()),
                    row_rect.max,
                );
                let mut right_ui = ui.new_child(egui::UiBuilder::new().max_rect(right_rect));
                right_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if glisse_icon_button(
                        ui,
                        "exp_refresh_btn",
                        IconKind::Refresh,
                        Vec2::new(28.0, 28.0),
                        GlisseVariant::Glass,
                    )
                    .on_hover_text("Muat ulang")
                    .clicked()
                    {
                        if in_detail {
                            self.reload_detail(ctx);
                        } else if self.view == ActiveView::Search
                            && !self.search_query.trim().is_empty()
                        {
                            self.trigger_search(ctx.clone());
                        } else {
                            self.load_home(ctx.clone());
                        }
                    }

                    Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(24, 24, 32, 210))
                        .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 18)))
                        .corner_radius(CornerRadius::same(15))
                        .inner_margin(Margin::same(3))
                        .show(ui, |ui| {
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                let pill_bg_idx = ui.painter().add(Shape::Noop);
                                let st_tr = self.language.strings();
                                let tabs = [
                                    (SearchTab::Tracks, "exp_tab_tracks", st_tr.tab_songs, 50.0),
                                    (SearchTab::Videos, "exp_tab_videos", st_tr.tab_videos, 52.0),
                                    (SearchTab::Albums, "exp_tab_albums", st_tr.tab_albums, 54.0),
                                    (SearchTab::Artists, "exp_tab_artists", st_tr.tab_artists, 50.0),
                                ];
                                let target_idx = tabs
                                    .iter()
                                    .position(|(t, _, _, _)| *t == self.search_tab)
                                    .unwrap_or(0) as f32;
                                let tab_pos = ui.ctx().animate_value_with_time(
                                    Id::unique("exp_tab_pill_anim"),
                                    target_idx,
                                    0.18,
                                );
                                let mut tab_rects = [Rect::NOTHING; 4];
                                for (i, (tab, id_str, label, w)) in tabs.iter().enumerate() {
                                    let resp = glisse_tab_button(
                                        ui,
                                        id_str,
                                        label,
                                        Vec2::new(*w, 24.0),
                                        self.search_tab == *tab,
                                    );
                                    tab_rects[i] = resp.rect;
                                    if resp.clicked() && self.search_tab != *tab {
                                        self.search_tab = *tab;
                                        if !self.search_query.trim().is_empty() {
                                            self.trigger_search(ctx.clone());
                                        }
                                    }
                                }
                                let clamped = tab_pos.clamp(0.0, 3.0);
                                let lo = (clamped.floor() as usize).min(3);
                                let hi = (clamped.ceil() as usize).min(3);
                                let frac = clamped - lo as f32;
                                let r0 = tab_rects[lo];
                                let r1 = tab_rects[hi];
                                let pill = Rect::from_min_max(
                                    Pos2::new(r0.left() + (r1.left() - r0.left()) * frac, r0.top()),
                                    Pos2::new(r0.right() + (r1.right() - r0.right()) * frac, r0.bottom()),
                                );
                                ui.painter().set(
                                    pill_bg_idx,
                                    Shape::rect_filled(pill, CornerRadius::same(12), ACCENT_BRASS),
                                );
                            });
                        });
                });

                // Center zone: fluid full-width Search Pill between Back & 4-tab capsule (12px symmetric gap)
                let mid_avail = (total_w - left_w - right_w - 24.0).max(160.0);
                let search_w = mid_avail;
                let mid_x = left_rect.right() + 12.0;
                let mid_rect = Rect::from_min_size(Pos2::new(mid_x, row_rect.top()), Vec2::new(search_w, row_h));
                let mut mid_ui = ui.new_child(egui::UiBuilder::new().max_rect(mid_rect));
                mid_ui.horizontal_centered(|ui| {
                    Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(24, 24, 32, 200))
                        .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 22)))
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(Margin::symmetric(14, 5))
                        .show(ui, |ui| {
                            ui.set_width((search_w - 28.0).max(100.0));
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let (ic_r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                                paint_icon(ui, ui.painter(), ic_r.center(), 14.0, IconKind::Search, TEXT_MUTED);
                                let clear_w = if self.search_query.is_empty() { 0.0 } else { 24.0 };
                                let edit_w = (ui.available_width() - clear_w - 4.0).max(60.0);
                                let edit = egui::TextEdit::singleline(&mut self.search_query)
                                    .hint_text(self.language.strings().search_placeholder)
                                    .frame(Frame::NONE)
                                    .desired_width(edit_w)
                                    .text_color(TEXT_MAIN);
                                let resp = ui.add(edit);
                                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                    self.trigger_search(ctx.clone());
                                }
                                if !self.search_query.is_empty()
                                    && glisse_icon_button(
                                        ui,
                                        "exp_search_clear_btn",
                                        IconKind::Clear,
                                        Vec2::new(22.0, 22.0),
                                        GlisseVariant::Ghost,
                                    )
                                    .clicked()
                                {
                                    self.search_query.clear();
                                }
                            });
                        });
                });
            });
        ui.painter()
            .set(bg_idx, paint_floating_glass(inner.response.rect, 16, 178));
    }

    fn render_expanded_player_bar(
        &mut self,
        ui: &mut Ui,
        snap: &MediaSnapshot,
        ctx: &egui::Context,
    ) {
        let dur = self.effective_duration(snap);
        let cur = self.seeking_val.unwrap_or(snap.position_secs).clamp(0.0, dur.max(0.0));
        let bg_idx = ui.painter().add(Shape::Noop);
        let inner = Frame::new()
            .fill(Color32::TRANSPARENT)
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin::symmetric(16, 10))
            .show(ui, |ui| {
                let total_w = ui.available_width();
                let right_w = if self.want_video { 386.0 } else { 318.0 };
                let left_w = (total_w * 0.22)
                    .clamp(160.0, 260.0)
                    .min((total_w - right_w - 260.0).max(140.0));
                let center_w = (total_w - left_w - right_w - 40.0).max(180.0);
                let row_h = 58.0;
                let (row_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, row_h), Sense::hover());

                // Left zone: mini art + title/artist (strictly bounded to left_w)
                let left_rect = Rect::from_min_size(row_rect.min, Vec2::new(left_w, row_h));
                let mut left_ui = ui.new_child(egui::UiBuilder::new().max_rect(left_rect));
                left_ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (cov_rect, _) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::hover());
                    if let Some(track) = self.current_track().cloned() {
                        if let Some(tex) = track.cover.as_ref().and_then(|u| self.covers.get(u)) {
                            paint_rounded_image(ui.painter(), cov_rect, tex.id(), 8);
                        } else {
                            ui.painter().rect_filled(cov_rect, CornerRadius::same(8), SURFACE_CARD);
                        }
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&track.name)
                                        .strong()
                                        .size(13.0)
                                        .color(ACCENT_GOLD),
                                )
                                .truncate(),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&track.artist).size(11.5).color(TEXT_MUTED),
                                )
                                .truncate(),
                            );
                        });
                    } else {
                        ui.painter().rect_filled(cov_rect, CornerRadius::same(8), SURFACE_CARD);
                        ui.label(RichText::new(if self.language == Language::En { "No track playing" } else { "Belum ada lagu" }).size(12.5).color(TEXT_DIMMED));
                    }
                });

                // Center zone: transport row + exact-rect non-overlapping scrubber (20px gutters on both sides)
                let center_x = left_rect.right() + 20.0;
                let center_rect = Rect::from_min_size(
                    Pos2::new(center_x, row_rect.top()),
                    Vec2::new(center_w, row_h),
                );
                let mut center_ui = ui.new_child(egui::UiBuilder::new().max_rect(center_rect));
                let transport_row = Rect::from_min_size(
                    center_rect.min,
                    Vec2::new(center_w, 34.0),
                );
                let mut tr_ui = center_ui.new_child(egui::UiBuilder::new().max_rect(transport_row));
                tr_ui.horizontal_centered(|ui| {
                    let transport_w = 178.0;
                    let pad = ((center_w - transport_w) * 0.5).max(0.0);
                    ui.add_space(pad);
                    ui.spacing_mut().item_spacing.x = 7.0;
                    let shuf_var = if self.shuffle {
                        GlisseVariant::ActiveTint(ACCENT_BRASS)
                    } else {
                        GlisseVariant::Ghost
                    };
                    if glisse_icon_button(ui, "exp_shuf_btn", IconKind::Shuffle, Vec2::new(28.0, 28.0), shuf_var).clicked() {
                        self.toggle_shuffle();
                    }
                    if glisse_icon_button(ui, "exp_prev_btn", IconKind::Prev, Vec2::new(28.0, 28.0), GlisseVariant::Ghost).clicked() {
                        self.prev_track(snap, ctx);
                    }
                    let play_icon = if snap.loading {
                        IconKind::Loading
                    } else if snap.playing {
                        IconKind::Pause
                    } else {
                        IconKind::Play
                    };
                    if glisse_icon_button(ui, "exp_play_btn", play_icon, Vec2::new(34.0, 34.0), GlisseVariant::Filled(ACCENT_BRASS)).clicked() {
                        self.toggle_play(snap, ctx);
                    }
                    if glisse_icon_button(ui, "exp_next_btn", IconKind::Next, Vec2::new(28.0, 28.0), GlisseVariant::Ghost).clicked() {
                        self.next_track(false, ctx);
                    }
                    let (rep_icon, rep_var) = match self.repeat {
                        RepeatMode::Off => (IconKind::Repeat, GlisseVariant::Ghost),
                        RepeatMode::All => (IconKind::Repeat, GlisseVariant::ActiveTint(ACCENT_BRASS)),
                        RepeatMode::One => (IconKind::RepeatOne, GlisseVariant::ActiveTint(ACCENT_BRASS)),
                    };
                    if glisse_icon_button(ui, "exp_rep_btn", rep_icon, Vec2::new(28.0, 28.0), rep_var).clicked() {
                        self.toggle_repeat();
                    }
                });

                // Exact-rect scrubber row so timestamps can never overlap the orange track
                let time_w = 40.0;
                let time_gap = 10.0;
                let scrub_row = Rect::from_min_size(
                    Pos2::new(center_rect.left(), center_rect.top() + 38.0),
                    Vec2::new(center_w, 18.0),
                );
                let time_l_rect = Rect::from_min_size(scrub_row.min, Vec2::new(time_w, 18.0));
                let time_r_rect = Rect::from_min_max(
                    Pos2::new(scrub_row.right() - time_w, scrub_row.top()),
                    scrub_row.right_bottom(),
                );
                let slider_rect = Rect::from_min_max(
                    Pos2::new(time_l_rect.right() + time_gap, scrub_row.top()),
                    Pos2::new((time_r_rect.left() - time_gap).max(time_l_rect.right() + time_gap + 40.0), scrub_row.bottom()),
                );
                center_ui.painter().text(
                    Pos2::new(time_l_rect.right(), time_l_rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    format_time(cur),
                    egui::FontId::monospace(10.5),
                    TEXT_MUTED,
                );
                center_ui.painter().text(
                    Pos2::new(time_r_rect.left(), time_r_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    format_time(dur),
                    egui::FontId::monospace(10.5),
                    TEXT_DIMMED,
                );
                let mut slider_ui = center_ui.new_child(egui::UiBuilder::new().max_rect(slider_rect));
                let mut spos = cur;
                let max_r = if dur > 0.5 { dur } else { 1.0 };
                let sresp = studio_slider(
                    &mut slider_ui,
                    "exp_seek_slider",
                    &mut spos,
                    0.0..=max_r,
                    slider_rect.width(),
                    ACCENT_BRASS,
                );
                if sresp.dragged() || sresp.changed() {
                    self.seeking_val = Some(spos);
                }
                if sresp.drag_stopped()
                    || (sresp.changed() && !ui.input(|i| i.pointer.any_down()))
                {
                    self.seeking_val = None;
                    self.media.seek(spos);
                }

                // Right zone: strictly reserved width (no overlap with center scrubber!)
                let right_rect = Rect::from_min_max(
                    Pos2::new(row_rect.right() - right_w, row_rect.top()),
                    row_rect.right_bottom(),
                );
                let mut right_ui = ui.new_child(egui::UiBuilder::new().max_rect(right_rect));
                right_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if self.want_video {
                        if glisse_icon_button(ui, "exp_fs_btn", IconKind::Fullscreen, Vec2::new(28.0, 28.0), GlisseVariant::Ghost)
                            .on_hover_text("Layar penuh")
                            .clicked()
                        {
                            self.fullscreen_open = true;
                            self.pip_open = false;
                            self.fs_last_pointer_move = Instant::now();
                        }
                        if glisse_icon_button(ui, "exp_pip_btn", IconKind::Pip, Vec2::new(28.0, 28.0), GlisseVariant::Ghost)
                            .on_hover_text("Picture in Picture")
                            .clicked()
                        {
                            self.pip_open = !self.pip_open;
                        }
                    }
                    let q_var = if self.queue_open {
                        GlisseVariant::ActiveTint(ACCENT_BRASS)
                    } else {
                        GlisseVariant::Ghost
                    };
                    if glisse_icon_button(ui, "exp_queue_btn", IconKind::Queue, Vec2::new(28.0, 28.0), q_var)
                        .on_hover_text("Antrean")
                        .clicked()
                    {
                        self.queue_open = !self.queue_open;
                    }
                    let lyr_var = if self.view == ActiveView::Lyrics {
                        GlisseVariant::ActiveTint(ACCENT_BRASS)
                    } else {
                        GlisseVariant::Ghost
                    };
                    if glisse_icon_button(ui, "exp_lyrics_btn", IconKind::Lyrics, Vec2::new(28.0, 28.0), lyr_var)
                        .on_hover_text("Lirik")
                        .clicked()
                    {
                        if self.view == ActiveView::Lyrics {
                            self.view = ActiveView::Home;
                        } else {
                            self.open_lyrics_view(ctx);
                        }
                    }
                    if let Some(cur_t) = self.current_track().cloned() {
                        let liked = self.library.is_liked(&cur_t.id);
                        let fav_var = if liked {
                            GlisseVariant::ActiveTint(GLASS_TERRACOTTA)
                        } else {
                            GlisseVariant::Ghost
                        };
                        if glisse_icon_button(ui, "exp_fav_btn", IconKind::Favorite, Vec2::new(26.0, 26.0), fav_var)
                            .on_hover_text(if liked { "Hapus dari Disukai" } else { "Sukai lagu" })
                            .clicked()
                        {
                            let now_liked = self.library.toggle_like(cur_t.clone());
                            let _ = save_library(&self.library_path, &self.library);
                            self.show_toast(if now_liked { "Ditambahkan ke Disukai" } else { "Dihapus dari Disukai" });
                        }
                        if glisse_icon_button(ui, "exp_add_pl_btn", IconKind::AddPlaylist, Vec2::new(26.0, 26.0), GlisseVariant::Ghost)
                            .on_hover_text("Tambah ke Playlist")
                            .clicked()
                        {
                            self.playlist_modal = PlaylistModal::AddTrack { track: cur_t };
                        }
                    }
                    let mut vol = self.volume as f64;
                    if studio_slider(ui, "exp_vol_slider", &mut vol, 0.0..=1.0, 62.0, ACCENT_BRASS).changed() {
                        self.volume = vol as f32;
                        self.media.set_volume(self.volume);
                        self.prefs_dirty_at = Some(Instant::now() + Duration::from_millis(250));
                    }
                    let vol_icon = if self.volume <= 0.001 { IconKind::VolumeMuted } else { IconKind::Volume };
                    if glisse_icon_button(ui, "exp_mute_btn", vol_icon, Vec2::new(26.0, 26.0), GlisseVariant::Ghost).clicked() {
                        if self.volume > 0.001 {
                            self.fs_pre_mute_volume = self.volume;
                            self.volume = 0.0;
                        } else {
                            self.volume = self.fs_pre_mute_volume.max(0.8);
                        }
                        self.media.set_volume(self.volume);
                        self.prefs_dirty_at = Some(Instant::now() + Duration::from_millis(250));
                    }
                    let vid_var = if self.want_video {
                        GlisseVariant::ActiveTint(STATUS_JADE)
                    } else {
                        GlisseVariant::Glass
                    };
                    if glisse_button(ui, "exp_video_toggle", "Video", Vec2::new(56.0, 26.0), vid_var).clicked() {
                        self.toggle_video_mode(snap, ctx);
                    }
                });
            });
        ui.painter()
            .set(bg_idx, paint_floating_glass(inner.response.rect, 16, 174));
    }

    fn render_main_body(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();

        let scroll_out = egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Top scroll clearance + true 2-phase Fade-Out -> Fade-In transition (Compact)
                let (view_op, slide_x) = self.step_view_transition(&ctx);
                let inv = 1.0 - view_op;
                ui.add_space(self.header_height + inv * 12.0);
                ui.multiply_opacity(view_op);
                if let Some(st) = &self.status_text {
                    Frame::new()
                        .inner_margin(Margin::symmetric(14, 4))
                        .show(ui, |ui| {
                            ui.label(RichText::new(st).size(12.0).color(ACCENT_GOLD));
                        });
                }
                let left_pad = (14.0 + slide_x).max(2.0) as i8;
                let right_pad = (14.0 - slide_x).max(2.0) as i8;
                Frame::new()
                    .inner_margin(Margin {
                        left: left_pad,
                        right: right_pad,
                        top: 10,
                        bottom: 10,
                    })
                    .show(ui, |ui| self.render_active_view(ui, &ctx));
                // Bottom scroll clearance so the last item can scroll clear of the floating dock
                ui.add_space(146.0);
            });

        let scroll_y = scroll_out.state.clamped_offset().y;
        let max_scroll = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
        let delta = scroll_y - self.last_scroll_y;
        if scroll_y <= 24.0
            || max_scroll <= 260.0
            || (self.want_video && !self.pip_open)
            || ctx.egui_wants_keyboard_input()
        {
            self.header_collapsed = false;
        } else if delta > 8.0 && scroll_y > 140.0 {
            self.header_collapsed = true;
        } else if delta < -6.0 {
            self.header_collapsed = false;
        }
        self.last_scroll_y = scroll_y;
    }

    fn render_home_view(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        ui.vertical(|ui| {
            ui.label(
                RichText::new(if self.language == Language::En { "EXPLORE" } else { "JELAJAH" })
                    .monospace()
                    .size(10.0)
                    .color(ACCENT_GOLD),
            );
            ui.label(
                RichText::new(if self.language == Language::En { "What do you want to hear?" } else { "Mau dengerin apa?" })
                    .strong()
                    .size(19.0)
                    .color(TEXT_MAIN),
            );
        });

        ui.add_space(12.0);

        let mut clicked_track_action: Option<(Vec<Track>, usize, bool)> = None;
        let mut clicked_collection: Option<(HomeItem, Rect)> = None;
        let mut clicked_artist: Option<(Option<String>, String, Rect, Option<String>)> = None;
        let mut ctx_play_next: Option<Track> = None;
        let mut ctx_enqueue: Option<Track> = None;
        let mut ctx_like_track: Option<Track> = None;
        let mut ctx_add_pl_track: Option<Track> = None;
        let mut ctx_download_track: Option<Track> = None;
        let mut covers_to_load: Vec<Option<String>> = Vec::new();

        for shelf in &self.shelves {
            ui.label(
                RichText::new(shelf.title)
                    .strong()
                    .size(14.5)
                    .color(TEXT_MAIN),
            );
            ui.label(RichText::new(shelf.subtitle).size(11.5).color(TEXT_MUTED));
            ui.add_space(6.0);

            if shelf.loading {
                let t = ui.input(|i| i.time) as f32;
                ui.ctx().request_repaint();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    for i in 0..3 {
                        let phase = (t * 3.2 - i as f32 * 0.65).sin() * 0.5 + 0.5;
                        let card_bg = lerp_color(
                            Color32::from_rgb(24, 25, 33),
                            Color32::from_rgb(33, 35, 46),
                            phase,
                        );
                        let bone = lerp_color(
                            Color32::from_rgb(34, 36, 48),
                            Color32::from_rgb(54, 57, 74),
                            phase,
                        );
                        let (r, _) =
                            ui.allocate_exact_size(Vec2::new(122.0, 162.0), Sense::hover());
                        let p = ui.painter();
                        p.rect_filled(r, CornerRadius::same(12), card_bg);
                        p.rect_stroke(
                            r,
                            CornerRadius::same(12),
                            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 14)),
                            StrokeKind::Inside,
                        );
                        let img_r = Rect::from_min_size(r.min + Vec2::splat(8.0), Vec2::splat(106.0));
                        p.rect_filled(img_r, CornerRadius::same(8), bone);
                        let title_r = Rect::from_min_size(
                            Pos2::new(r.left() + 8.0, img_r.bottom() + 9.0),
                            Vec2::new(86.0, 10.0),
                        );
                        p.rect_filled(title_r, CornerRadius::same(4), bone);
                        let sub_r = Rect::from_min_size(
                            Pos2::new(r.left() + 8.0, title_r.bottom() + 6.0),
                            Vec2::new(58.0, 8.0),
                        );
                        p.rect_filled(sub_r, CornerRadius::same(4), bone);
                    }
                });
            } else if shelf.error.is_some() {
                ui.label(
                    RichText::new(if self.language == Language::En { "Failed to load. Try Refresh." } else { "Belum bisa dimuat. Coba Refresh." })
                        .size(12.0)
                        .color(TEXT_DIMMED),
                );
            } else if shelf.items.is_empty() {
                ui.label(
                    RichText::new(if self.language == Language::En { "No recommendations available." } else { "Belum ada rekomendasi tersedia." })
                        .size(12.0)
                        .color(TEXT_DIMMED),
                );
            } else {
                egui::ScrollArea::horizontal()
                    .id_salt(format!("shelf_{}", shelf.key))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            for (idx, item) in shelf.items.iter().enumerate() {
                                covers_to_load.push(item.cover.clone());
                                let (card_rect, resp) = ui.allocate_exact_size(
                                    Vec2::new(122.0, 162.0),
                                    Sense::click(),
                                );
                                if resp.hovered() {
                                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                }
                                let hover_t = ui.ctx().animate_bool_with_time(
                                    resp.id.with("card_hover"),
                                    resp.hovered(),
                                    0.12,
                                );
                                let bg = lerp_color(
                                    Color32::from_rgb(24, 25, 33),
                                    Color32::from_rgb(38, 39, 50),
                                    hover_t,
                                );
                                let border = lerp_color(
                                    Color32::from_rgba_unmultiplied(255, 255, 255, 14),
                                    Color32::from_rgba_unmultiplied(245, 158, 11, 95),
                                    hover_t,
                                );
                                let painter = ui.painter();
                                painter.rect_filled(card_rect, CornerRadius::same(12), bg);
                                painter.rect_stroke(
                                    card_rect,
                                    CornerRadius::same(12),
                                    Stroke::new(1.0, border),
                                    StrokeKind::Inside,
                                );

                                let img_rect = Rect::from_min_size(
                                    card_rect.min + Vec2::splat(8.0),
                                    Vec2::splat(106.0),
                                );
                                if let Some(url) = &item.cover {
                                    if let Some(tex) = self.covers.get(url) {
                                        paint_rounded_image(painter, img_rect, tex.id(), 8);
                                        touch_cover_lru(&mut self.cover_lru, url);
                                    } else {
                                        painter.rect_filled(
                                            img_rect,
                                            CornerRadius::same(8),
                                            SURFACE_PANEL,
                                        );
                                    }
                                } else {
                                    painter.rect_filled(
                                        img_rect,
                                        CornerRadius::same(8),
                                        SURFACE_PANEL,
                                    );
                                }

                                // Hover play affordance on card cover
                                if resp.hovered() {
                                    painter.rect_filled(
                                        img_rect,
                                        CornerRadius::same(8),
                                        Color32::from_rgba_unmultiplied(0, 0, 0, 72),
                                    );
                                    let badge_c = Pos2::new(
                                        img_rect.right() - 18.0,
                                        img_rect.bottom() - 18.0,
                                    );
                                    painter.circle_filled(badge_c, 13.0, ACCENT_BRASS);
                                    paint_icon(ui, painter, badge_c, 12.0, IconKind::Play, BG_STUDIO);
                                }

                                let text_rect = Rect::from_min_max(
                                    Pos2::new(card_rect.left() + 8.0, img_rect.bottom() + 6.0),
                                    Pos2::new(card_rect.right() - 8.0, card_rect.bottom() - 6.0),
                                );
                                let mut text_ui = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(text_rect)
                                        .layout(Layout::top_down(Align::Min)),
                                );
                                text_ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
                                text_ui.spacing_mut().item_spacing.y = 1.0;
                                text_ui.add(
                                    egui::Label::new(
                                        RichText::new(&item.name)
                                            .strong()
                                            .size(12.0)
                                            .color(TEXT_MAIN),
                                    )
                                    .truncate(),
                                );
                                let sub = if item.artist.is_empty() {
                                    item.kind.as_str()
                                } else {
                                    item.artist.as_str()
                                };
                                let artist_clickable =
                                    !item.artist.is_empty() && item.kind != "playlist";
                                let mut artist_clicked = false;
                                if artist_clickable {
                                    let artist_resp = text_ui.add(
                                        egui::Label::new(
                                            RichText::new(sub).size(10.5).color(TEXT_MUTED),
                                        )
                                        .truncate()
                                        .sense(Sense::click()),
                                    );
                                    if artist_resp.hovered() {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                        let r = artist_resp.rect;
                                        text_ui.painter().line_segment(
                                            [
                                                Pos2::new(r.left(), r.bottom() - 1.0),
                                                Pos2::new(r.right(), r.bottom() - 1.0),
                                            ],
                                            Stroke::new(1.0, TEXT_MUTED),
                                        );
                                    }
                                    if artist_resp.clicked() {
                                        artist_clicked = true;
                                    }
                                } else {
                                    text_ui.add(
                                        egui::Label::new(
                                            RichText::new(sub).size(10.5).color(TEXT_MUTED),
                                        )
                                        .truncate(),
                                    );
                                }

                                if artist_clicked {
                                    clicked_artist = Some((
                                        item.artist_id.clone(),
                                        item.artist.clone(),
                                        img_rect,
                                        item.cover.clone(),
                                    ));
                                } else if resp.clicked() {
                                    if item.kind == "track" {
                                        let tracks: Vec<Track> = shelf
                                            .items
                                            .iter()
                                            .filter(|i| i.kind == "track")
                                            .map(|i| Track {
                                                id: i.id.clone(),
                                                name: i.name.clone(),
                                                artist: i.artist.clone(),
                                                duration: i.duration,
                                                cover: i.cover.clone(),
                                                video: i.video,
                                            })
                                            .collect();
                                        let pos = tracks
                                            .iter()
                                            .position(|t| t.id == item.id)
                                            .unwrap_or(idx);
                                        clicked_track_action = Some((tracks, pos, item.video));
                                    } else {
                                        clicked_collection = Some((item.clone(), img_rect));
                                    }
                                }
                                if item.kind == "track" {
                                    let liked_now = self.library.is_liked(&item.id);
                                    let menu_cov = item.cover.as_ref().and_then(|u| self.covers.get(u)).map(|tex| tex.id());
                                    resp.context_menu(|ui| {
                                        style_glass_context_menu(ui);
                                        context_menu_header(ui, &item.name, &item.artist, item.duration, menu_cov);
                                        let mk_track = || Track {
                                            id: item.id.clone(),
                                            name: item.name.clone(),
                                            artist: item.artist.clone(),
                                            duration: item.duration,
                                            cover: item.cover.clone(),
                                            video: item.video,
                                        };
                                        if context_menu_row(ui, IconKind::Play, "Putar sekarang", None, false) {
                                            let tracks: Vec<Track> = shelf
                                                .items
                                                .iter()
                                                .filter(|i| i.kind == "track")
                                                .map(|i| Track {
                                                    id: i.id.clone(),
                                                    name: i.name.clone(),
                                                    artist: i.artist.clone(),
                                                    duration: i.duration,
                                                    cover: i.cover.clone(),
                                                    video: i.video,
                                                })
                                                .collect();
                                            let pos = tracks
                                                .iter()
                                                .position(|t| t.id == item.id)
                                                .unwrap_or(idx);
                                            clicked_track_action = Some((tracks, pos, item.video));
                                            ui.close();
                                        }
                                        if context_menu_row(ui, IconKind::Next, "Putar selanjutnya", None, false) {
                                            ctx_play_next = Some(mk_track());
                                            ui.close();
                                        }
                                        if context_menu_row(ui, IconKind::AddQueue, "Tambahkan ke antrean", None, false) {
                                            ctx_enqueue = Some(mk_track());
                                            ui.close();
                                        }
                                        context_menu_divider(ui);
                                        if context_menu_row(
                                            ui,
                                            IconKind::Favorite,
                                            if liked_now { "Disukai (Hapus)" } else { "Suka lagu" },
                                            liked_now.then_some(GLASS_TERRACOTTA),
                                            false,
                                        ) {
                                            ctx_like_track = Some(mk_track());
                                            ui.close();
                                        }
                                        if context_menu_row(
                                            ui,
                                            IconKind::AddPlaylist,
                                            "Tambahkan ke playlist",
                                            Some(ACCENT_GOLD),
                                            true,
                                        ) {
                                            ctx_add_pl_track = Some(mk_track());
                                            ui.close();
                                        }
                                        let is_saved = self
                                            .offline_index
                                            .entries
                                            .iter()
                                            .any(|e| e.id == item.id);
                                        let is_dl = self.offline_downloading.contains(&item.id);
                                        if context_menu_row(
                                            ui,
                                            IconKind::Download,
                                            if is_saved {
                                                "Tersimpan luring"
                                            } else if is_dl {
                                                "Mengunduh…"
                                            } else {
                                                "Unduh luring"
                                            },
                                            is_saved.then_some(STATUS_JADE),
                                            false,
                                        ) {
                                            if !is_saved && !is_dl {
                                                ctx_download_track = Some(mk_track());
                                            }
                                            ui.close();
                                        }
                                    });
                                }
                            }
                        });
                    });
            }

            ui.add_space(16.0);
        }

        for cov in covers_to_load {
            self.request_cover(&cov, ctx);
        }
        if let Some((artist_id, artist_name, src_rect, cov_url)) = clicked_artist {
            if let Some(id) = artist_id {
                let hero = Some(SharedHero {
                    source_rect: src_rect,
                    source_radius: 8.0,
                    avatar_url: cov_url,
                    name: artist_name.clone(),
                    started_at: Instant::now(),
                });
                self.open_artist(&id, &artist_name, hero, ctx.clone());
            } else {
                self.search_query = artist_name;
                self.search_tab = SearchTab::Artists;
                self.trigger_search(ctx.clone());
            }
        } else if let Some((tracks, idx, is_video)) = clicked_track_action {
            let is_vid = is_video || self.search_tab == SearchTab::Videos;
            self.play_single_from_list(tracks, idx, is_vid, ctx);
        } else if let Some((col, src_rect)) = clicked_collection {
            let hero = Some(SharedHero::new(src_rect, 8.0, col.cover.clone(), &col.name));
            self.open_collection(&col, hero, ctx.clone());
        }
        if let Some(t) = ctx_play_next {
            self.enqueue_track(t, true, ctx);
        }
        if let Some(t) = ctx_enqueue {
            self.enqueue_track(t, false, ctx);
        }
        if let Some(t) = ctx_like_track {
            let liked = self.library.toggle_like(t);
            let _ = save_library(&self.library_path, &self.library);
            self.show_toast(if liked {
                "Ditambahkan ke Lagu Disukai"
            } else {
                "Dihapus dari Lagu Disukai"
            });
        }
        if let Some(t) = ctx_add_pl_track {
            self.playlist_modal = PlaylistModal::AddTrack { track: t };
        }
        if let Some(t) = ctx_download_track {
            self.start_offline_download(t, ctx.clone());
        }
    }

    fn render_album_list(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if self.album_results.is_empty() && self.status_text.is_none() {
            ui.add_space(28.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(if self.language == Language::En { "No albums found." } else { "Belum ada album ditemukan." })
                        .size(13.0)
                        .color(TEXT_DIMMED),
                );
            });
            return;
        }

        let mut covers_needed: Vec<String> = Vec::new();
        let mut clicked_album: Option<(String, String, Rect, Option<String>)> = None;
        let albums = self.album_results.clone();

        for (idx, album) in albums.iter().enumerate() {
            if let Some(url) = album.cover.as_ref().filter(|s| !s.is_empty()) {
                if !self.covers.contains_key(url) && !self.pending_covers.contains(url) {
                    covers_needed.push(url.clone());
                }
            }
            let row_w = ui.available_width();
            let (row_rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 60.0), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let hover_t = ui.ctx().animate_bool_with_time(
                resp.id.with(("album_row", idx)),
                resp.hovered(),
                0.12,
            );
            let row_bg = Color32::from_rgba_unmultiplied(40, 42, 54, (hover_t * 210.0).round() as u8);
            if row_bg.a() > 0 {
                ui.painter().rect_filled(row_rect, CornerRadius::same(10), row_bg);
            }

            let thumb_rect = Rect::from_min_size(row_rect.min + Vec2::new(8.0, 6.0), Vec2::splat(48.0));
            if let Some(tex) = album.cover.as_ref().and_then(|u| self.covers.get(u)) {
                paint_rounded_image(ui.painter(), thumb_rect, tex.id(), 8);
                if let Some(u) = &album.cover {
                    touch_cover_lru(&mut self.cover_lru, u);
                }
            } else {
                ui.painter().rect_filled(thumb_rect, CornerRadius::same(8), SURFACE_CARD);
            }

            let text_rect = Rect::from_min_max(
                Pos2::new(thumb_rect.right() + 10.0, row_rect.top() + 8.0),
                Pos2::new(row_rect.right() - 10.0, row_rect.bottom() - 8.0),
            );
            let mut text_ui = ui.new_child(egui::UiBuilder::new().max_rect(text_rect));
            text_ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(
                    egui::Label::new(RichText::new(&album.name).strong().size(13.0).color(TEXT_MAIN))
                        .truncate(),
                );
                let meta = match (album.artist.is_empty(), album.year) {
                    (false, Some(y)) => format!("{} • {} • {}", album.album_type, album.artist, y),
                    (false, None) => format!("{} • {}", album.album_type, album.artist),
                    (true, Some(y)) => format!("{} • {}", album.album_type, y),
                    (true, None) => album.album_type.clone(),
                };
                ui.add(
                    egui::Label::new(RichText::new(meta).size(11.5).color(TEXT_MUTED)).truncate(),
                );
            });

            if resp.clicked() {
                clicked_album = Some((
                    album.id.clone(),
                    album.name.clone(),
                    thumb_rect,
                    album.cover.clone(),
                ));
            }
        }

        for url in covers_needed {
            self.request_cover(&Some(url), ctx);
        }
        if let Some((id, name, rect, cover)) = clicked_album {
            let hero = Some(SharedHero::new(rect, 8.0, cover, &name));
            self.open_album(&id, &name, hero, ctx.clone());
        }
    }

    fn render_artist_list(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        if self.artist_results.is_empty() && self.status_text.is_none() {
            ui.add_space(28.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(if self.language == Language::En { "No artists found." } else { "Belum ada artis ditemukan." })
                        .size(13.0)
                        .color(TEXT_DIMMED),
                );
            });
            return;
        }

        let mut covers_needed: Vec<String> = Vec::new();
        let mut clicked_artist: Option<(String, String, SharedHero)> = None;
        let artists = self.artist_results.clone();

        for (idx, artist) in artists.iter().enumerate() {
            if let Some(url) = artist.avatar.as_ref().filter(|s| !s.is_empty()) {
                if !self.covers.contains_key(url) && !self.pending_covers.contains(url) {
                    covers_needed.push(url.clone());
                }
            }
            let row_w = ui.available_width();
            let (row_rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 60.0), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let hover_t = ui.ctx().animate_bool_with_time(
                resp.id.with(("artist_row", idx)),
                resp.hovered(),
                0.12,
            );
            let row_bg = Color32::from_rgba_unmultiplied(40, 42, 54, (hover_t * 210.0).round() as u8);
            if row_bg.a() > 0 {
                ui.painter().rect_filled(row_rect, CornerRadius::same(10), row_bg);
            }

            let thumb_rect = Rect::from_min_size(row_rect.min + Vec2::new(8.0, 6.0), Vec2::splat(48.0));
            if let Some(tex) = artist.avatar.as_ref().and_then(|u| self.covers.get(u)) {
                paint_rounded_image(ui.painter(), thumb_rect, tex.id(), 24);
                if let Some(u) = &artist.avatar {
                    touch_cover_lru(&mut self.cover_lru, u);
                }
            } else {
                ui.painter().rect_filled(thumb_rect, CornerRadius::same(24), SURFACE_CARD);
            }

            let text_rect = Rect::from_min_max(
                Pos2::new(thumb_rect.right() + 10.0, row_rect.top() + 8.0),
                Pos2::new(row_rect.right() - 10.0, row_rect.bottom() - 8.0),
            );
            let mut text_ui = ui.new_child(egui::UiBuilder::new().max_rect(text_rect));
            text_ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(
                    egui::Label::new(RichText::new(&artist.name).strong().size(13.0).color(TEXT_MAIN))
                        .truncate(),
                );
                let sub = artist
                    .subscriber_count
                    .map(format_subscriber_count)
                    .unwrap_or_else(|| "Artis".to_string());
                ui.add(
                    egui::Label::new(RichText::new(sub).size(11.5).color(TEXT_MUTED)).truncate(),
                );
            });

            if resp.clicked() {
                clicked_artist = Some((
                    artist.id.clone(),
                    artist.name.clone(),
                    SharedHero {
                        source_rect: thumb_rect,
                        source_radius: 24.0,
                        avatar_url: artist.avatar.clone(),
                        name: artist.name.clone(),
                        started_at: Instant::now(),
                    },
                ));
            }
        }

        for url in covers_needed {
            self.request_cover(&Some(url), ctx);
        }
        if let Some((id, name, hero)) = clicked_artist {
            self.open_artist(&id, &name, Some(hero), ctx.clone());
        }
    }

    fn render_album_view(&mut self, ui: &mut Ui, ctx: &egui::Context, title: &str) {
        let hero_info = self.shared_hero.clone();
        let (hero_ease, animating_hero) = hero_progress(&hero_info);
        if let Some(album) = self.album_detail.clone() {
            if let Some(url) = album.cover.as_ref().filter(|s| !s.is_empty()) {
                self.request_cover(&Some(url.clone()), ctx);
            }
            let mut open_artist_target: Option<(String, String, SharedHero)> = None;
            let mut play_all = false;
            let mut target_cover_rect = Rect::NOTHING;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (cover_rect, _) = ui.allocate_exact_size(Vec2::splat(88.0), Sense::hover());
                target_cover_rect = cover_rect;
                if !animating_hero {
                    if let Some(tex) = album.cover.as_ref().and_then(|u| self.covers.get(u)) {
                        paint_rounded_image(ui.painter(), cover_rect, tex.id(), 12);
                        if let Some(u) = &album.cover {
                            touch_cover_lru(&mut self.cover_lru, u);
                        }
                    } else {
                        ui.painter().rect_filled(cover_rect, CornerRadius::same(12), SURFACE_CARD);
                    }
                }

                ui.scope(|ui| {
                ui.set_opacity(hero_ease);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.add_space((1.0 - hero_ease) * 8.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&album.name).strong().size(16.5).color(TEXT_MAIN),
                        )
                        .wrap(),
                    );
                    if !album.artist.is_empty() {
                        if let Some(aid) = &album.artist_id {
                            let resp = ui.add(
                                egui::Label::new(
                                    RichText::new(&album.artist)
                                        .strong()
                                        .size(12.5)
                                        .color(ACCENT_GOLD),
                                )
                                .sense(Sense::click()),
                            );
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if resp.clicked() {
                                open_artist_target = Some((
                                    aid.clone(),
                                    album.artist.clone(),
                                    SharedHero {
                                        source_rect: cover_rect,
                                        source_radius: 12.0,
                                        avatar_url: album.cover.clone(),
                                        name: album.artist.clone(),
                                        started_at: Instant::now(),
                                    },
                                ));
                            }
                        } else {
                            ui.label(RichText::new(&album.artist).size(12.5).color(TEXT_MUTED));
                        }
                    }
                    let meta = match album.year {
                        Some(y) => format!("{} • {} • {} lagu", album.album_type, y, album.tracks.len()),
                        None => format!("{} • {} lagu", album.album_type, album.tracks.len()),
                    };
                    ui.label(RichText::new(meta).size(11.5).color(TEXT_DIMMED));
                    if !album.tracks.is_empty()
                        && glisse_icon_text_button(
                            ui,
                            "album_play_all",
                            IconKind::Play,
                            "Putar Semua",
                            Vec2::new(124.0, 30.0),
                            GlisseVariant::Filled(ACCENT_BRASS),
                        )
                        .clicked()
                    {
                        play_all = true;
                    }
                });
                });
            });

            self.hero_target = Some(HeroTarget {
                rect: target_cover_rect,
                radius: 12.0,
                url: album.cover.clone(),
            });
            if animating_hero {
                if let Some(hero) = &hero_info {
                    self.paint_hero_fly(ctx, hero, target_cover_rect, 12.0, hero_ease, album.cover.as_ref());
                }
            }

            if let Some((aid, aname, hero)) = open_artist_target {
                self.open_artist(&aid, &aname, Some(hero), ctx.clone());
                return;
            }
            if play_all && !self.results.is_empty() {
                self.play_single_from_list(self.results.clone(), 0, false, ctx);
            }
            ui.add_space(12.0);
        } else {
            if let Some(url) = hero_info
                .as_ref()
                .and_then(|h| h.avatar_url.clone())
                .filter(|s| !s.is_empty())
            {
                self.request_cover(&Some(url), ctx);
            }
            let name = hero_info
                .as_ref()
                .map(|h| h.name.clone())
                .unwrap_or_else(|| title.to_string());
            let mut target = Rect::NOTHING;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (cover_rect, _) = ui.allocate_exact_size(Vec2::splat(88.0), Sense::hover());
                target = cover_rect;
                if !animating_hero {
                    let tex = hero_info
                        .as_ref()
                        .and_then(|h| h.avatar_url.as_ref())
                        .and_then(|u| self.covers.get(u));
                    if let Some(tex) = tex {
                        paint_rounded_image(ui.painter(), cover_rect, tex.id(), 12);
                    } else {
                        ui.painter().rect_filled(cover_rect, CornerRadius::same(12), SURFACE_CARD);
                    }
                }
                ui.scope(|ui| {
                    ui.set_opacity(hero_ease);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.add(
                            egui::Label::new(
                                RichText::new(&name).strong().size(16.5).color(TEXT_MAIN),
                            )
                            .wrap(),
                        );
                        ui.label(RichText::new(if self.language == Language::En { "Loading album…" } else { "Memuat album…" }).size(12.0).color(TEXT_DIMMED));
                    });
                });
            });
            if let Some(hero) = &hero_info {
                self.hero_target = Some(HeroTarget {
                    rect: target,
                    radius: 12.0,
                    url: hero.avatar_url.clone(),
                });
                if animating_hero {
                    self.paint_hero_fly(ctx, hero, target, 12.0, hero_ease, None);
                }
            }
            ui.add_space(12.0);
        }

        self.render_tracks_list(ui, ctx, None);
    }

    fn paint_hero_fly(
        &self,
        ctx: &egui::Context,
        hero: &SharedHero,
        target: Rect,
        target_radius: f32,
        ease: f32,
        fallback_url: Option<&String>,
    ) {
        let rect = Rect::from_min_max(
            hero.source_rect.min.lerp(target.min, ease),
            hero.source_rect.max.lerp(target.max, ease),
        );
        let r = (hero.source_radius + (target_radius - hero.source_radius) * ease)
            .round()
            .clamp(0.0, 255.0) as u8;
        let painter = ctx.layer_painter(egui::LayerId::new(
            Order::Foreground,
            Id::new("shared_hero_fly"),
        ));
        let url = hero.avatar_url.as_ref().or(fallback_url);
        if let Some(tex) = url.and_then(|u| self.covers.get(u)) {
            paint_rounded_image(&painter, rect, tex.id(), r);
        } else {
            painter.rect_filled(rect, CornerRadius::same(r), SURFACE_CARD);
        }
    }

    /// Paints the reverse shared-element flight (detail hero -> origin) after tapping "Kembali".
    /// Returns true while the flight is still animating.
    fn render_back_hero(&mut self, ctx: &egui::Context) -> bool {
        let Some(b) = self.back_hero.clone() else {
            return false;
        };
        let raw_t = (b.started_at.elapsed().as_secs_f32() / 0.34).clamp(0.0, 1.0);
        if raw_t >= 1.0 {
            self.back_hero = None;
            return false;
        }
        let ease = 1.0 - (1.0 - raw_t).powi(3);
        let rect = Rect::from_min_max(
            b.from.min.lerp(b.to.min, ease),
            b.from.max.lerp(b.to.max, ease),
        );
        let r = (b.from_radius + (b.to_radius - b.from_radius) * ease)
            .round()
            .clamp(0.0, 255.0) as u8;
        let painter = ctx.layer_painter(egui::LayerId::new(
            Order::Foreground,
            Id::new("shared_hero_back"),
        ));
        if let Some(tex) = b.url.as_ref().and_then(|u| self.covers.get(u)) {
            paint_rounded_image(&painter, rect, tex.id(), r);
        } else {
            painter.rect_filled(rect, CornerRadius::same(r), SURFACE_CARD);
        }
        true
    }

    fn render_artist_view(&mut self, ui: &mut Ui, ctx: &egui::Context, title: &str) {
        let hero_info = self.shared_hero.clone();
        let (hero_ease, animating_hero) = if let Some(hero) = &hero_info {
            let raw_t = (hero.started_at.elapsed().as_secs_f32() / 0.34).clamp(0.0, 1.0);
            let ease_t = 1.0 - (1.0 - raw_t).powi(3);
            (ease_t, raw_t < 1.0)
        } else {
            (1.0, false)
        };

        let artist_opt = self.artist_detail.clone();
        if let Some(artist) = &artist_opt {
            if let Some(url) = artist.header_image.as_ref().filter(|s| !s.is_empty()) {
                self.request_cover(&Some(url.clone()), ctx);
            }
        } else if let Some(hero) = &hero_info {
            if let Some(url) = hero.avatar_url.as_ref().filter(|s| !s.is_empty()) {
                self.request_cover(&Some(url.clone()), ctx);
            }
        }

        let display_name = artist_opt
            .as_ref()
            .map(|a| a.name.clone())
            .or_else(|| hero_info.as_ref().map(|h| h.name.clone()))
            .unwrap_or_else(|| title.to_string());
        let display_img = artist_opt
            .as_ref()
            .and_then(|a| a.header_image.clone())
            .or_else(|| hero_info.as_ref().and_then(|h| h.avatar_url.clone()));

        let mut play_all = false;
        let mut target_avatar_rect = Rect::NOTHING;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (avatar_rect, _) = ui.allocate_exact_size(Vec2::splat(76.0), Sense::hover());
            target_avatar_rect = avatar_rect;
            if !animating_hero {
                if let Some(tex) = display_img.as_ref().and_then(|u| self.covers.get(u)) {
                    paint_rounded_image(ui.painter(), avatar_rect, tex.id(), 38);
                    if let Some(u) = &display_img {
                        touch_cover_lru(&mut self.cover_lru, u);
                    }
                } else {
                    ui.painter()
                        .rect_filled(avatar_rect, CornerRadius::same(38), SURFACE_CARD);
                }
            }

            ui.scope(|ui| {
                ui.set_opacity(hero_ease);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.add_space((1.0 - hero_ease) * 8.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&display_name)
                                .strong()
                                .size(18.0)
                                .color(TEXT_MAIN),
                        )
                        .wrap(),
                    );
                    if let Some(artist) = &artist_opt {
                        if let Some(subs) = artist.subscriber_count {
                            ui.label(
                                RichText::new(format_subscriber_count(subs))
                                    .size(12.0)
                                    .color(ACCENT_GOLD),
                            );
                        }
                        if !artist.tracks.is_empty()
                            && glisse_icon_text_button(
                                ui,
                                "artist_play_all",
                                IconKind::Play,
                                "Putar Populer",
                                Vec2::new(134.0, 30.0),
                                GlisseVariant::Filled(ACCENT_BRASS),
                            )
                            .clicked()
                        {
                            play_all = true;
                        }
                    } else {
                        ui.label(
                            RichText::new(if self.language == Language::En { "Loading artist profile…" } else { "Memuat profil artis…" })
                                .size(12.0)
                                .color(TEXT_DIMMED),
                        );
                    }
                });
            });
        });

        self.hero_target = Some(HeroTarget {
            rect: target_avatar_rect,
            radius: 38.0,
            url: display_img.clone(),
        });

        if animating_hero {
            if let Some(hero) = &hero_info {
                let cur_min = hero.source_rect.min.lerp(target_avatar_rect.min, hero_ease);
                let cur_max = hero.source_rect.max.lerp(target_avatar_rect.max, hero_ease);
                let cur_rect = Rect::from_min_max(cur_min, cur_max);
                let cur_r = (hero.source_radius + (38.0 - hero.source_radius) * hero_ease)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let fly_painter = ctx.layer_painter(egui::LayerId::new(
                    Order::Foreground,
                    Id::new("shared_hero_fly"),
                ));
                let fly_url = hero.avatar_url.as_ref().or(display_img.as_ref());
                if let Some(tex) = fly_url.and_then(|u| self.covers.get(u)) {
                    paint_rounded_image(&fly_painter, cur_rect, tex.id(), cur_r);
                } else {
                    fly_painter.rect_filled(cur_rect, CornerRadius::same(cur_r), SURFACE_CARD);
                }
            }
        }

        let Some(artist) = artist_opt else {
            return;
        };

        if play_all && !self.results.is_empty() {
            self.play_single_from_list(self.results.clone(), 0, false, ctx);
        }

        if let Some(desc) = artist.description.as_ref().filter(|d| !d.trim().is_empty()) {
            ui.add_space(6.0);
            let short = if desc.chars().count() > 180 {
                let s: String = desc.chars().take(180).collect();
                format!("{s}…")
            } else {
                desc.clone()
            };
            ui.add(egui::Label::new(RichText::new(short).size(11.5).color(TEXT_DIMMED)).wrap());
        }

        if !self.results.is_empty() {
            ui.add_space(12.0);
            ui.label(RichText::new(if self.language == Language::En { "Popular Songs" } else { "Lagu Populer" }).strong().size(14.5).color(TEXT_MAIN));
            ui.add_space(6.0);
            self.render_tracks_list(ui, ctx, None);
        }

        let mut covers_needed: Vec<String> = Vec::new();
        let mut clicked_album: Option<(String, String, Rect, Option<String>)> = None;
        if !artist.albums.is_empty() {
            ui.add_space(14.0);
            ui.label(RichText::new(if self.language == Language::En { "Albums & Singles" } else { "Album & Single" }).strong().size(14.5).color(TEXT_MAIN));
            ui.add_space(6.0);
            egui::ScrollArea::horizontal()
                .id_salt(("artist_albums", &artist.id))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        for album in &artist.albums {
                            if let Some(u) = &album.cover {
                                if !self.covers.contains_key(u) && !self.pending_covers.contains(u) {
                                    covers_needed.push(u.clone());
                                }
                            }
                            let (card_rect, resp) =
                                ui.allocate_exact_size(Vec2::new(118.0, 156.0), Sense::click());
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let hover_t = ui.ctx().animate_bool_with_time(
                                resp.id.with("artist_album_hover"),
                                resp.hovered(),
                                0.12,
                            );
                            let bg = lerp_color(
                                Color32::from_rgb(24, 25, 33),
                                Color32::from_rgb(38, 39, 50),
                                hover_t,
                            );
                            ui.painter().rect_filled(card_rect, CornerRadius::same(12), bg);
                            let img_rect = Rect::from_min_size(
                                card_rect.min + Vec2::splat(8.0),
                                Vec2::splat(102.0),
                            );
                            if let Some(tex) = album.cover.as_ref().and_then(|u| self.covers.get(u)) {
                                paint_rounded_image(ui.painter(), img_rect, tex.id(), 8);
                            } else {
                                ui.painter().rect_filled(img_rect, CornerRadius::same(8), SURFACE_PANEL);
                            }
                            let lbl_rect = Rect::from_min_max(
                                Pos2::new(card_rect.left() + 8.0, img_rect.bottom() + 6.0),
                                Pos2::new(card_rect.right() - 8.0, card_rect.bottom() - 6.0),
                            );
                            let mut lbl_ui = ui.new_child(egui::UiBuilder::new().max_rect(lbl_rect));
                            lbl_ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&album.name).strong().size(11.5).color(TEXT_MAIN),
                                    )
                                    .truncate(),
                                );
                                let sub = match album.year {
                                    Some(y) => format!("{} • {}", album.album_type, y),
                                    None => album.album_type.clone(),
                                };
                                ui.add(
                                    egui::Label::new(RichText::new(sub).size(10.5).color(TEXT_DIMMED))
                                        .truncate(),
                                );
                            });
                            if resp.clicked() {
                                clicked_album = Some((
                                    album.id.clone(),
                                    album.name.clone(),
                                    img_rect,
                                    album.cover.clone(),
                                ));
                            }
                        }
                    });
                });
        }

        let mut clicked_similar: Option<(String, String, SharedHero)> = None;
        if !artist.similar_artists.is_empty() {
            ui.add_space(14.0);
            ui.label(RichText::new(if self.language == Language::En { "Similar Artists" } else { "Artis Serupa" }).strong().size(14.5).color(TEXT_MAIN));
            ui.add_space(6.0);
            egui::ScrollArea::horizontal()
                .id_salt(("artist_similar", &artist.id))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        for sim in &artist.similar_artists {
                            if let Some(u) = &sim.avatar {
                                if !self.covers.contains_key(u) && !self.pending_covers.contains(u) {
                                    covers_needed.push(u.clone());
                                }
                            }
                            let (card_rect, resp) =
                                ui.allocate_exact_size(Vec2::new(100.0, 128.0), Sense::click());
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let hover_t = ui.ctx().animate_bool_with_time(
                                resp.id.with("sim_artist_hover"),
                                resp.hovered(),
                                0.12,
                            );
                            let bg = lerp_color(
                                Color32::from_rgb(24, 25, 33),
                                Color32::from_rgb(38, 39, 50),
                                hover_t,
                            );
                            ui.painter().rect_filled(card_rect, CornerRadius::same(12), bg);
                            let img_rect = Rect::from_min_size(
                                card_rect.min + Vec2::new(12.0, 8.0),
                                Vec2::splat(76.0),
                            );
                            if let Some(tex) = sim.avatar.as_ref().and_then(|u| self.covers.get(u)) {
                                paint_rounded_image(ui.painter(), img_rect, tex.id(), 38);
                            } else {
                                ui.painter().rect_filled(img_rect, CornerRadius::same(38), SURFACE_PANEL);
                            }
                            let lbl_rect = Rect::from_min_max(
                                Pos2::new(card_rect.left() + 6.0, img_rect.bottom() + 6.0),
                                Pos2::new(card_rect.right() - 6.0, card_rect.bottom() - 6.0),
                            );
                            let mut lbl_ui = ui.new_child(egui::UiBuilder::new().max_rect(lbl_rect));
                            lbl_ui.vertical_centered(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&sim.name).strong().size(11.5).color(TEXT_MAIN),
                                    )
                                    .truncate(),
                                );
                            });
                            if resp.clicked() {
                                clicked_similar = Some((
                                    sim.id.clone(),
                                    sim.name.clone(),
                                    SharedHero {
                                        source_rect: img_rect,
                                        source_radius: 38.0,
                                        avatar_url: sim.avatar.clone(),
                                        name: sim.name.clone(),
                                        started_at: Instant::now(),
                                    },
                                ));
                            }
                        }
                    });
                });
        }

        for url in covers_needed {
            self.request_cover(&Some(url), ctx);
        }
        if let Some((aid, aname, rect, cover)) = clicked_album {
            let hero = Some(SharedHero::new(rect, 8.0, cover, &aname));
            self.open_album(&aid, &aname, hero, ctx.clone());
        } else if let Some((sid, sname, hero)) = clicked_similar {
            self.open_artist(&sid, &sname, Some(hero), ctx.clone());
        }
    }

    fn render_tracks_list(
        &mut self,
        ui: &mut Ui,
        ctx: &egui::Context,
        collection_title: Option<&str>,
    ) {
        if let Some(title) = collection_title {
            ui.label(RichText::new(title).strong().size(18.0).color(TEXT_MAIN));
            ui.add_space(10.0);
        }

        if self.results.is_empty() && self.status_text.is_none() {
            ui.add_space(28.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(if self.language == Language::En { "No songs here yet." } else { "Belum ada lagu di sini." })
                        .size(13.0)
                        .color(TEXT_DIMMED),
                );
            });
            return;
        }

        let cur_id = self
            .queue_index
            .and_then(|i| self.queue.get(i))
            .map(|t| t.id.as_str());
        let mut covers_needed: Vec<String> = Vec::new();
        let mut clicked_idx: Option<usize> = None;
        enum TrackListAction {
            PlayNow(usize),
            PlayNext(usize),
            AddToQueue(usize),
            ToggleLike(usize),
            AddToPlaylist(usize),
            Download(usize),
        }
        let mut ctx_action: Option<TrackListAction> = None;

        for (idx, track) in self.results.iter().enumerate() {
            if let Some(url) = track.cover.as_ref().filter(|s| !s.is_empty()) {
                if !self.covers.contains_key(url) && !self.pending_covers.contains(url) {
                    covers_needed.push(url.clone());
                }
            }
            let is_playing = cur_id == Some(track.id.as_str());

            let row_w = ui.available_width();
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 56.0), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }

            let row_hover_t = ui.ctx().animate_bool_with_time(
                Id::unique(("track_row_hover", &track.id)),
                resp.hovered(),
                0.12,
            );
            let fill = if is_playing {
                Color32::from_rgba_unmultiplied(217, 119, 6, 22)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, (12.0 * row_hover_t).round() as u8)
            };
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(10), fill);
            if is_playing {
                let bar = Rect::from_min_max(
                    Pos2::new(rect.left() + 2.0, rect.top() + 12.0),
                    Pos2::new(rect.left() + 5.0, rect.bottom() - 12.0),
                );
                painter.rect_filled(bar, CornerRadius::same(2), ACCENT_GOLD);
            }

            let cov_rect =
                Rect::from_min_size(Pos2::new(rect.left() + 10.0, rect.top() + 7.0), Vec2::splat(42.0));
            if let Some(url) = &track.cover {
                if let Some(tex) = self.covers.get(url) {
                    paint_rounded_image(painter, cov_rect, tex.id(), 7);
                    touch_cover_lru(&mut self.cover_lru, url);
                } else {
                    painter.rect_filled(cov_rect, CornerRadius::same(7), SURFACE_CARD);
                }
            } else {
                painter.rect_filled(cov_rect, CornerRadius::same(7), SURFACE_CARD);
            }
            if resp.hovered() {
                painter.rect_filled(
                    cov_rect,
                    CornerRadius::same(7),
                    Color32::from_rgba_unmultiplied(0, 0, 0, 110),
                );
                paint_icon(ui, painter, cov_rect.center(), 14.0, IconKind::Play, TEXT_MAIN);
            }

            let dur_str = track.duration.map(|d| format_time(d as f64)).unwrap_or_default();
            painter.text(
                Pos2::new(rect.right() - 10.0, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                dur_str,
                FontId::monospace(11.5),
                TEXT_DIMMED,
            );

            // Quick-action buttons: Tambahkan ke antrean & Tambahkan ke playlist
            let mut action_clicked = false;
            let actions_rect = Rect::from_min_max(
                Pos2::new(rect.right() - 114.0, rect.top() + 12.0),
                Pos2::new(rect.right() - 54.0, rect.bottom() - 12.0),
            );
            let mut act_ui = ui.new_child(egui::UiBuilder::new().max_rect(actions_rect));
            act_ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if glisse_icon_button(
                    ui,
                    ("tl_add_q", idx),
                    IconKind::AddQueue,
                    Vec2::splat(26.0),
                    GlisseVariant::Ghost,
                )
                .on_hover_text("Tambahkan ke antrean")
                .clicked()
                {
                    ctx_action = Some(TrackListAction::AddToQueue(idx));
                    action_clicked = true;
                }
                if glisse_icon_button(
                    ui,
                    ("tl_add_pl", idx),
                    IconKind::AddPlaylist,
                    Vec2::splat(26.0),
                    GlisseVariant::Ghost,
                )
                .on_hover_text("Tambahkan ke playlist")
                .clicked()
                {
                    ctx_action = Some(TrackListAction::AddToPlaylist(idx));
                    action_clicked = true;
                }
            });

            let text_rect = Rect::from_min_max(
                Pos2::new(cov_rect.right() + 10.0, rect.top() + 9.0),
                Pos2::new(rect.right() - 122.0, rect.bottom() - 7.0),
            );
            let mut text_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(text_rect)
                    .layout(Layout::top_down(Align::Min)),
            );
            text_ui.set_clip_rect(text_rect.intersect(ui.clip_rect()));
            let title_col = if is_playing { ACCENT_GOLD } else { TEXT_MAIN };
            text_ui.add(
                egui::Label::new(RichText::new(&track.name).strong().size(13.0).color(title_col))
                    .truncate(),
            );
            text_ui.add(
                egui::Label::new(RichText::new(&track.artist).size(11.5).color(TEXT_MUTED))
                    .truncate(),
            );

            if resp.clicked() && !action_clicked {
                clicked_idx = Some(idx);
            }
            let liked_now = self.library.is_liked(&track.id);
            let menu_cov = track.cover.as_ref().and_then(|u| self.covers.get(u)).map(|tex| tex.id());
            resp.context_menu(|ui| {
                style_glass_context_menu(ui);
                context_menu_header(ui, &track.name, &track.artist, track.duration, menu_cov);
                if context_menu_row(ui, IconKind::Play, "Putar sekarang", None, false) {
                    ctx_action = Some(TrackListAction::PlayNow(idx));
                    ui.close();
                }
                if context_menu_row(ui, IconKind::Next, "Putar selanjutnya", None, false) {
                    ctx_action = Some(TrackListAction::PlayNext(idx));
                    ui.close();
                }
                if context_menu_row(ui, IconKind::AddQueue, "Tambahkan ke antrean", None, false) {
                    ctx_action = Some(TrackListAction::AddToQueue(idx));
                    ui.close();
                }
                context_menu_divider(ui);
                if context_menu_row(
                    ui,
                    IconKind::Favorite,
                    if liked_now { "Disukai (Hapus)" } else { "Suka lagu" },
                    liked_now.then_some(GLASS_TERRACOTTA),
                    false,
                ) {
                    ctx_action = Some(TrackListAction::ToggleLike(idx));
                    ui.close();
                }
                if context_menu_row(
                    ui,
                    IconKind::AddPlaylist,
                    "Tambahkan ke playlist",
                    Some(ACCENT_GOLD),
                    true,
                ) {
                    ctx_action = Some(TrackListAction::AddToPlaylist(idx));
                    ui.close();
                }
                let is_saved = self
                    .offline_index
                    .entries
                    .iter()
                    .any(|e| e.id == track.id);
                let is_dl = self.offline_downloading.contains(&track.id);
                if context_menu_row(
                    ui,
                    IconKind::Download,
                    if is_saved {
                        "Tersimpan luring"
                    } else if is_dl {
                        "Mengunduh…"
                    } else {
                        "Unduh luring"
                    },
                    is_saved.then_some(STATUS_JADE),
                    false,
                ) {
                    if !is_saved && !is_dl {
                        ctx_action = Some(TrackListAction::Download(idx));
                    }
                    ui.close();
                }
            });
            ui.add_space(2.0);
        }

        for cov in covers_needed {
            self.request_cover(&Some(cov), ctx);
        }
        if let Some(action) = ctx_action {
            match action {
                TrackListAction::PlayNow(idx) => clicked_idx = Some(idx),
                TrackListAction::PlayNext(idx) => {
                    if let Some(t) = self.results.get(idx).cloned() {
                        self.enqueue_track(t, true, ctx);
                    }
                }
                TrackListAction::AddToQueue(idx) => {
                    if let Some(t) = self.results.get(idx).cloned() {
                        self.enqueue_track(t, false, ctx);
                    }
                }
                TrackListAction::ToggleLike(idx) => {
                    if let Some(t) = self.results.get(idx).cloned() {
                        let liked = self.library.toggle_like(t);
                        let _ = save_library(&self.library_path, &self.library);
                        self.show_toast(if liked {
                            "Ditambahkan ke Lagu Disukai"
                        } else {
                            "Dihapus dari Lagu Disukai"
                        });
                    }
                }
                TrackListAction::AddToPlaylist(idx) => {
                    if let Some(t) = self.results.get(idx).cloned() {
                        self.playlist_modal = PlaylistModal::AddTrack { track: t };
                    }
                }
                TrackListAction::Download(idx) => {
                    if let Some(t) = self.results.get(idx).cloned() {
                        self.start_offline_download(t, ctx.clone());
                    }
                }
            }
        }
        if let Some(idx) = clicked_idx {
            let tracks = self.results.clone();
            let is_vid = tracks.get(idx).map(|t| t.video).unwrap_or(false);
            if collection_title.is_some() {
                self.autoplay_queue.clear();
                self.want_video = is_vid;
                self.set_queue(tracks, idx);
                self.start_current_track(0.0, true, ctx.clone());
            } else {
                self.play_single_from_list(tracks, idx, is_vid, ctx);
            }
        }
    }

    fn render_queue_drawer(&mut self, ctx: &egui::Context) -> bool {
        let queue_t = ctx.animate_bool_with_time(
            Id::unique("queue_drawer_anim"),
            self.queue_open,
            0.22,
        );
        let ease = 1.0 - (1.0 - queue_t).powi(3);
        let animating = queue_t > 0.001 && queue_t < 0.999;
        if ease <= 0.005 {
            return false;
        }
        if self.queue_open && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.queue_open = false;
            self.queue_drag = None;
            return true;
        }

        let screen = ctx.content_rect();
        let drawer_w = 300.0f32.min(screen.width() - 24.0).max(220.0);
        let target_x = screen.right() - drawer_w - 8.0;
        let slide_x = target_x + (1.0 - ease) * (drawer_w + 20.0);
        let drawer_rect = Rect::from_min_max(
            Pos2::new(slide_x, screen.top() + 8.0),
            Pos2::new(slide_x + drawer_w, screen.bottom() - 8.0),
        );

        // Translucent dark scrim behind the sheet: click outside to dismiss
        egui::Area::new(Id::unique("queue_scrim"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    r,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(8, 8, 12, (168.0 * ease).round() as u8),
                );
                if self.queue_open && resp.clicked() {
                    self.queue_open = false;
                }
            });

        let mut close_clicked = false;
        let mut covers_needed: Vec<String> = Vec::new();
        let mut jump_to: Option<usize> = None;
        enum QueueAction {
            Remove(usize),
            PlayNow(usize),
            PlayNext(usize),
        }
        let mut q_action: Option<QueueAction> = None;
        let mut q_menu_open = false;
        let mut toggle_autoplay = false;
        enum AutoplayAction {
            PlayNow(usize),
            PlayNext(usize),
            AddToQueue(usize),
        }
        let mut ap_action: Option<AutoplayAction> = None;

        let drawer_area = egui::Area::new(Id::unique("queue_drawer"))
            .order(Order::Foreground)
            .constrain(false)
            .fixed_pos(drawer_rect.min)
            .show(ctx, |ui| {
                ui.set_min_size(drawer_rect.size());
                ui.set_max_size(drawer_rect.size());
                Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(24, 25, 34, 250))
                    .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 32)))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_min_size(drawer_rect.size() - Vec2::splat(28.0));
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.label(RichText::new(self.language.strings().queue_title).strong().size(15.0).color(TEXT_MAIN));
                                ui.label(
                                    RichText::new(format!("{} lagu", self.queue.len()))
                                        .size(11.0)
                                        .color(TEXT_DIMMED),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if glisse_icon_button(
                                    ui,
                                    "queue_close_btn",
                                    IconKind::Clear,
                                    Vec2::new(28.0, 28.0),
                                    GlisseVariant::Ghost,
                                )
                                .on_hover_text("Tutup antrean (Esc)")
                                .clicked()
                                {
                                    close_clicked = true;
                                }
                            });
                        });
                        ui.add_space(8.0);
                        ui.separator();
                        ui.add_space(6.0);

                        let primary_down = ctx.input(|i| i.pointer.primary_down());
                        if !primary_down {
                            if let Some(drag) = self.queue_drag.filter(|d| d.surface == "qd" || d.surface == "qda") {
                                if drag.surface == "qd" {
                                    if reorder_queue_vec(&mut self.queue, &mut self.queue_index, drag.from_idx, drag.to_idx) {
                                        self.sync_auto_advance();
                                        self.save_prefs();
                                    }
                                    reset_drag_shifts(ctx, ui, "qd_shift", self.queue.len());
                                } else {
                                    if reorder_queue_vec(&mut self.autoplay_queue, &mut None, drag.from_idx, drag.to_idx) {
                                        self.sync_auto_advance();
                                    }
                                    reset_drag_shifts(ctx, ui, "qda_shift", self.autoplay_queue.len());
                                }
                                self.queue_drag = None;
                            }
                        }
                        if let Some(drag) = self.queue_drag {
                            let invalid = (drag.surface == "qd" && drag.from_idx >= self.queue.len())
                                || (drag.surface == "qda" && drag.from_idx >= self.autoplay_queue.len());
                            if invalid || !self.queue_open {
                                self.queue_drag = None;
                            }
                        }

                        let cur_idx = self.queue_index;
                        egui::ScrollArea::vertical()
                            .id_salt("queue_scroll")
                            .max_height((drawer_rect.height() - 88.0).max(120.0))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let row_h = 48.0_f32;
                                let row_step = 50.0_f32;
                                let drag_active = self.queue_drag.filter(|d| d.surface == "qd");
                                let pointer_y = ctx.input(|i| i.pointer.latest_pos().map(|p| p.y));
                                let first_top = ui.cursor().min.y;
                                let row_full_w = ui.available_width();
                                let mut cur_target = drag_active.map(|d| d.to_idx);
                                let mut drop_slot_rect: Option<Rect> = None;
                                let mut ghost_draw: Option<(Rect, Track)> = None;

                                if let (Some(drag), Some(py)) = (drag_active, pointer_y) {
                                    let q_len = self.queue.len();
                                    if q_len > 0 {
                                        let ghost_cy = py - drag.grab_offset_y + row_h * 0.5;
                                        let new_to = ((ghost_cy - first_top) / row_step)
                                            .floor()
                                            .clamp(0.0, (q_len - 1) as f32) as usize;
                                        if let Some(d) = self.queue_drag.as_mut() {
                                            d.to_idx = new_to;
                                        }
                                        cur_target = Some(new_to);
                                        drop_slot_rect = Some(Rect::from_min_size(
                                            Pos2::new(ui.cursor().min.x, first_top + new_to as f32 * row_step),
                                            Vec2::new(row_full_w, row_h),
                                        ));
                                    }
                                }

                                for (i, t) in self.queue.iter().enumerate() {
                                    if let Some(url) = t.cover.as_ref().filter(|s| !s.is_empty()) {
                                        if !self.covers.contains_key(url)
                                            && !self.pending_covers.contains(url)
                                        {
                                            covers_needed.push(url.clone());
                                        }
                                    }
                                    let active = cur_idx == Some(i);
                                    let (base_r, resp) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), row_h),
                                        Sense::click_and_drag(),
                                    );
                                    let is_dragged = drag_active.is_some_and(|d| d.from_idx == i);
                                    if resp.drag_started_by(PointerButton::Primary) {
                                        let grab = pointer_y
                                            .map(|py| (py - base_r.top()).clamp(0.0, row_h))
                                            .unwrap_or(row_h * 0.5);
                                        self.queue_drag = Some(QueueDragState {
                                            surface: "qd",
                                            from_idx: i,
                                            to_idx: i,
                                            grab_offset_y: grab,
                                        });
                                    }

                                    let target_shift = match (drag_active, cur_target) {
                                        (Some(drag), Some(to)) if !is_dragged => {
                                            if drag.from_idx < to && i > drag.from_idx && i <= to {
                                                -row_step
                                            } else if drag.from_idx > to && i >= to && i < drag.from_idx {
                                                row_step
                                            } else {
                                                0.0
                                            }
                                        }
                                        _ => 0.0,
                                    };
                                    let anim_shift = if drag_active.is_some() {
                                        ctx.animate_value_with_time(
                                            ui.make_persistent_id(("qd_shift", i)),
                                            target_shift,
                                            0.14,
                                        )
                                    } else {
                                        0.0
                                    };
                                    let r = base_r.translate(Vec2::new(0.0, anim_shift));

                                    if is_dragged {
                                        if let (Some(drag), Some(py)) = (drag_active, pointer_y) {
                                            let ghost_r = Rect::from_min_size(
                                                Pos2::new(base_r.left(), py - drag.grab_offset_y),
                                                base_r.size(),
                                            );
                                            ghost_draw = Some((ghost_r, t.clone()));
                                        }
                                    } else {
                                        if resp.hovered() && drag_active.is_none() {
                                            ui.ctx().set_cursor_icon(CursorIcon::Grab);
                                        }
                                        if active || (resp.hovered() && drag_active.is_none()) {
                                            let c = if active {
                                                Color32::from_rgba_unmultiplied(217, 119, 6, 28)
                                            } else {
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 14)
                                            };
                                            ui.painter().rect_filled(r, CornerRadius::same(8), c);
                                        }
                                        if active {
                                            let bar = Rect::from_min_max(
                                                Pos2::new(r.left() + 2.0, r.top() + 10.0),
                                                Pos2::new(r.left() + 5.0, r.bottom() - 10.0),
                                            );
                                            ui.painter().rect_filled(bar, CornerRadius::same(2), ACCENT_GOLD);
                                        }

                                        paint_drag_grip(
                                            ui.painter(),
                                            Pos2::new(r.left() + 12.0, r.center().y),
                                            if resp.hovered() { TEXT_MUTED } else { TEXT_DIMMED },
                                        );

                                        let cov_rect = Rect::from_min_size(
                                            Pos2::new(r.left() + 22.0, r.top() + 8.0),
                                            Vec2::splat(32.0),
                                        );
                                        if let Some(url) = &t.cover {
                                            if let Some(tex) = self.covers.get(url) {
                                                paint_rounded_image(ui.painter(), cov_rect, tex.id(), 6);
                                                touch_cover_lru(&mut self.cover_lru, url);
                                            } else {
                                                ui.painter().rect_filled(
                                                    cov_rect,
                                                    CornerRadius::same(6),
                                                    SURFACE_CARD,
                                                );
                                            }
                                        } else {
                                            ui.painter().rect_filled(
                                                cov_rect,
                                                CornerRadius::same(6),
                                                SURFACE_CARD,
                                            );
                                        }

                                        let row_rect = Rect::from_min_max(
                                            Pos2::new(cov_rect.right() + 9.0, r.top() + 6.0),
                                            Pos2::new(r.right() - 8.0, r.bottom() - 6.0),
                                        );
                                        let mut row_ui = ui.new_child(
                                            egui::UiBuilder::new()
                                                .max_rect(row_rect)
                                                .layout(Layout::top_down(Align::Min)),
                                        );
                                        row_ui.set_clip_rect(row_rect.intersect(ui.clip_rect()));
                                        row_ui.add(
                                            egui::Label::new(
                                                RichText::new(&t.name)
                                                    .strong()
                                                    .size(12.5)
                                                    .color(if active { ACCENT_GOLD } else { TEXT_MAIN }),
                                            )
                                            .truncate(),
                                        );
                                        row_ui.add(
                                            egui::Label::new(
                                                RichText::new(&t.artist).size(11.0).color(TEXT_MUTED),
                                            )
                                            .truncate(),
                                        );
                                    }
                                    if resp.clicked() && drag_active.is_none() {
                                        jump_to = Some(i);
                                    }
                                    let menu_cov = t.cover.as_ref().and_then(|u| self.covers.get(u)).map(|tex| tex.id());
                                    resp.context_menu(|ui| {
                                        q_menu_open = true;
                                        style_glass_context_menu(ui);
                                        context_menu_header(ui, &t.name, &t.artist, t.duration, menu_cov);
                                        if !active {
                                            if context_menu_row(ui, IconKind::Play, "Putar sekarang", None, false) {
                                                q_action = Some(QueueAction::PlayNow(i));
                                                ui.close();
                                            }
                                        }
                                        if context_menu_row(ui, IconKind::Next, "Putar selanjutnya", None, false) {
                                            q_action = Some(QueueAction::PlayNext(i));
                                            ui.close();
                                        }
                                        context_menu_divider(ui);
                                        if context_menu_row(ui, IconKind::Clear, "Hapus dari antrean", Some(GLASS_TERRACOTTA), false) {
                                            q_action = Some(QueueAction::Remove(i));
                                            ui.close();
                                        }
                                    });
                                    ui.add_space(2.0);
                                }

                                if let Some(slot_r) = drop_slot_rect {
                                    paint_drop_slot(ui.painter(), slot_r, 8);
                                }
                                if let Some((ghost_r, gt)) = ghost_draw {
                                    let cov_id = gt.cover.as_ref().and_then(|u| self.covers.get(u)).map(|t| t.id());
                                    paint_queue_drag_ghost(ctx, "qd", ghost_r, 10, &gt, cov_id, None);
                                }

                                // Autoplay section below queue (YouTube Music style)
                                ui.add_space(10.0);
                                ui.separator();
                                ui.add_space(8.0);
                                let repeat_off = self.repeat == RepeatMode::Off;
                                let ap_on = self.autoplay && repeat_off;
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.label(
                                            RichText::new("Autoplay")
                                                .strong()
                                                .size(13.0)
                                                .color(if repeat_off { TEXT_MAIN } else { TEXT_DIMMED }),
                                        );
                                        ui.label(
                                            RichText::new(if !repeat_off {
                                                "Nonaktif saat mode Repeat aktif"
                                            } else if ap_on {
                                                "Putar lagu serupa berikutnya"
                                            } else {
                                                "Berhenti di akhir antrean"
                                            })
                                            .size(10.5)
                                            .color(TEXT_DIMMED),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let (sw_rect, sw_resp) = ui.allocate_exact_size(
                                            Vec2::new(36.0, 20.0),
                                            if repeat_off { Sense::click() } else { Sense::hover() },
                                        );
                                        if repeat_off && sw_resp.hovered() {
                                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                        }
                                        let sw_t = ui.ctx().animate_bool_with_time(
                                            Id::unique("autoplay_switch_anim"),
                                            ap_on,
                                            0.16,
                                        );
                                        let track_col = if !repeat_off {
                                            Color32::from_rgba_unmultiplied(60, 60, 72, 120)
                                        } else {
                                            lerp_color(SURFACE_CARD, STATUS_JADE, sw_t)
                                        };
                                        ui.painter().rect_filled(sw_rect, CornerRadius::same(10), track_col);
                                        let knob_x = sw_rect.left()
                                            + 10.0
                                            + sw_t * (sw_rect.width() - 20.0);
                                        ui.painter().circle_filled(
                                            Pos2::new(knob_x, sw_rect.center().y),
                                            7.5,
                                            if repeat_off { TEXT_MAIN } else { TEXT_DIMMED },
                                        );
                                        if repeat_off && sw_resp.clicked() {
                                            toggle_autoplay = true;
                                        }
                                    });
                                });

                                if ap_on && self.autoplay_queue.is_empty() && self.autoplay_fetching {
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new("Memuat rekomendasi…")
                                            .size(11.5)
                                            .color(TEXT_DIMMED),
                                    );
                                } else if ap_on && self.autoplay_queue.is_empty() {
                                    if let Some(err) = &self.autoplay_error {
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(format!("Gagal memuat rekomendasi: {err}"))
                                                .size(11.0)
                                                .color(TEXT_DIMMED),
                                        );
                                    }
                                }
                                if ap_on && !self.autoplay_queue.is_empty() {
                                    ui.add_space(6.0);
                                    let row_h = 44.0_f32;
                                    let row_step = 46.0_f32;
                                    let drag_active = self.queue_drag.filter(|d| d.surface == "qda");
                                    let pointer_y = ctx.input(|i| i.pointer.latest_pos().map(|p| p.y));
                                    let first_top = ui.cursor().min.y;
                                    let row_full_w = ui.available_width();
                                    let mut cur_target = drag_active.map(|d| d.to_idx);
                                    let mut drop_slot_rect: Option<Rect> = None;
                                    let mut ghost_draw: Option<(Rect, Track)> = None;

                                    if let (Some(drag), Some(py)) = (drag_active, pointer_y) {
                                        let ap_len = self.autoplay_queue.len();
                                        if ap_len > 0 {
                                            let ghost_cy = py - drag.grab_offset_y + row_h * 0.5;
                                            let new_to = ((ghost_cy - first_top) / row_step)
                                                .floor()
                                                .clamp(0.0, (ap_len - 1) as f32) as usize;
                                            if let Some(d) = self.queue_drag.as_mut() {
                                                d.to_idx = new_to;
                                            }
                                            cur_target = Some(new_to);
                                            drop_slot_rect = Some(Rect::from_min_size(
                                                Pos2::new(ui.cursor().min.x, first_top + new_to as f32 * row_step),
                                                Vec2::new(row_full_w, row_h),
                                            ));
                                        }
                                    }

                                    let mut q_like_track: Option<Track> = None;
                                    let mut q_add_pl_track: Option<Track> = None;
                                    for (ai, at) in self.autoplay_queue.iter().enumerate() {
                                        if let Some(url) = at.cover.as_ref().filter(|s| !s.is_empty()) {
                                            if !self.covers.contains_key(url)
                                                && !self.pending_covers.contains(url)
                                            {
                                                covers_needed.push(url.clone());
                                            }
                                        }
                                        let (base_r, resp) = ui.allocate_exact_size(
                                            Vec2::new(ui.available_width(), row_h),
                                            Sense::click_and_drag(),
                                        );
                                        let is_dragged = drag_active.is_some_and(|d| d.from_idx == ai);
                                        if resp.drag_started_by(PointerButton::Primary) {
                                            let grab = pointer_y
                                                .map(|py| (py - base_r.top()).clamp(0.0, row_h))
                                                .unwrap_or(row_h * 0.5);
                                            self.queue_drag = Some(QueueDragState {
                                                surface: "qda",
                                                from_idx: ai,
                                                to_idx: ai,
                                                grab_offset_y: grab,
                                            });
                                        }
                                        let target_shift = match (drag_active, cur_target) {
                                            (Some(drag), Some(to)) if !is_dragged => {
                                                if drag.from_idx < to && ai > drag.from_idx && ai <= to {
                                                    -row_step
                                                } else if drag.from_idx > to && ai >= to && ai < drag.from_idx {
                                                    row_step
                                                } else {
                                                    0.0
                                                }
                                            }
                                            _ => 0.0,
                                        };
                                        let anim_shift = if drag_active.is_some() {
                                            ctx.animate_value_with_time(
                                                ui.make_persistent_id(("qda_shift", ai)),
                                                target_shift,
                                                0.14,
                                            )
                                        } else {
                                            0.0
                                        };
                                        let r = base_r.translate(Vec2::new(0.0, anim_shift));

                                        if is_dragged {
                                            if let (Some(drag), Some(py)) = (drag_active, pointer_y) {
                                                let ghost_r = Rect::from_min_size(
                                                    Pos2::new(base_r.left(), py - drag.grab_offset_y),
                                                    base_r.size(),
                                                );
                                                ghost_draw = Some((ghost_r, at.clone()));
                                            }
                                        } else {
                                            if resp.hovered() && drag_active.is_none() {
                                                ui.ctx().set_cursor_icon(CursorIcon::Grab);
                                                ui.painter().rect_filled(
                                                    r,
                                                    CornerRadius::same(8),
                                                    Color32::from_rgba_unmultiplied(255, 255, 255, 14),
                                                );
                                            }
                                            paint_drag_grip(
                                                ui.painter(),
                                                Pos2::new(r.left() + 10.0, r.center().y),
                                                if resp.hovered() { TEXT_MUTED } else { TEXT_DIMMED },
                                            );
                                            let cov_rect = Rect::from_min_size(
                                                Pos2::new(r.left() + 20.0, r.top() + 7.0),
                                                Vec2::splat(30.0),
                                            );
                                            if let Some(url) = &at.cover {
                                                if let Some(tex) = self.covers.get(url) {
                                                    paint_rounded_image(ui.painter(), cov_rect, tex.id(), 5);
                                                    touch_cover_lru(&mut self.cover_lru, url);
                                                } else {
                                                    ui.painter().rect_filled(
                                                        cov_rect,
                                                        CornerRadius::same(5),
                                                        SURFACE_CARD,
                                                    );
                                                }
                                            } else {
                                                ui.painter().rect_filled(
                                                    cov_rect,
                                                    CornerRadius::same(5),
                                                    SURFACE_CARD,
                                                );
                                            }
                                            let row_rect = Rect::from_min_max(
                                                Pos2::new(cov_rect.right() + 9.0, r.top() + 5.0),
                                                Pos2::new(r.right() - 8.0, r.bottom() - 5.0),
                                            );
                                            let mut row_ui = ui.new_child(
                                                egui::UiBuilder::new()
                                                    .max_rect(row_rect)
                                                    .layout(Layout::top_down(Align::Min)),
                                            );
                                            row_ui.set_clip_rect(row_rect.intersect(ui.clip_rect()));
                                            row_ui.add(
                                                egui::Label::new(
                                                    RichText::new(&at.name).size(12.0).color(TEXT_MAIN),
                                                )
                                                .truncate(),
                                            );
                                            row_ui.add(
                                                egui::Label::new(
                                                    RichText::new(&at.artist)
                                                        .size(10.5)
                                                        .color(TEXT_DIMMED),
                                                )
                                                .truncate(),
                                            );
                                        }
                                        if resp.clicked() && drag_active.is_none() {
                                            ap_action = Some(AutoplayAction::PlayNow(ai));
                                        }
                                        let liked_now = self.library.is_liked(&at.id);
                                        let menu_cov = at.cover.as_ref().and_then(|u| self.covers.get(u)).map(|tex| tex.id());
                                        resp.context_menu(|ui| {
                                            q_menu_open = true;
                                            style_glass_context_menu(ui);
                                            context_menu_header(ui, &at.name, &at.artist, at.duration, menu_cov);
                                            if context_menu_row(ui, IconKind::Play, "Putar sekarang", None, false) {
                                                ap_action = Some(AutoplayAction::PlayNow(ai));
                                                ui.close();
                                            }
                                            if context_menu_row(ui, IconKind::Next, "Putar selanjutnya", None, false) {
                                                ap_action = Some(AutoplayAction::PlayNext(ai));
                                                ui.close();
                                            }
                                            if context_menu_row(ui, IconKind::AddQueue, "Tambahkan ke antrean", None, false) {
                                                ap_action = Some(AutoplayAction::AddToQueue(ai));
                                                ui.close();
                                            }
                                            context_menu_divider(ui);
                                            if context_menu_row(
                                                ui,
                                                IconKind::Favorite,
                                                if liked_now { "Disukai (Hapus)" } else { "Suka lagu" },
                                                liked_now.then_some(GLASS_TERRACOTTA),
                                                false,
                                            ) {
                                                q_like_track = Some(at.clone());
                                                ui.close();
                                            }
                                            if context_menu_row(
                                                ui,
                                                IconKind::AddPlaylist,
                                                "Tambahkan ke playlist",
                                                Some(ACCENT_GOLD),
                                                true,
                                            ) {
                                                q_add_pl_track = Some(at.clone());
                                                ui.close();
                                            }
                                        });
                                        ui.add_space(2.0);
                                    }
                                    if let Some(slot_r) = drop_slot_rect {
                                        paint_drop_slot(ui.painter(), slot_r, 8);
                                    }
                                    if let Some((ghost_r, gt)) = ghost_draw {
                                        let cov_id = gt.cover.as_ref().and_then(|u| self.covers.get(u)).map(|t| t.id());
                                        paint_queue_drag_ghost(ctx, "qda", ghost_r, 10, &gt, cov_id, None);
                                    }
                                    if let Some(t) = q_like_track {
                                        let liked = self.library.toggle_like(t);
                                        let _ = save_library(&self.library_path, &self.library);
                                        self.show_toast(if liked {
                                            "Ditambahkan ke Lagu Disukai"
                                        } else {
                                            "Dihapus dari Lagu Disukai"
                                        });
                                    }
                                    if let Some(t) = q_add_pl_track {
                                        self.playlist_modal = PlaylistModal::AddTrack { track: t };
                                    }
                                }
                            });
                    });
            });
        // Keep the queue sheet above the scrim, without covering an open right-click menu
        if !q_menu_open {
            ctx.move_to_top(drawer_area.response.layer_id);
        }

        if close_clicked {
            self.queue_open = false;
            self.queue_drag = None;
        }
        for c in covers_needed {
            self.request_cover(&Some(c), ctx);
        }
        if toggle_autoplay {
            self.autoplay = !self.autoplay;
            self.save_prefs();
            self.sync_auto_advance();
            if self.autoplay {
                self.autoplay_seed = None;
                self.maybe_fetch_autoplay(ctx);
            }
        }
        self.maybe_fetch_autoplay(ctx);
        if let Some(action) = ap_action {
            match action {
                AutoplayAction::PlayNow(ai) => {
                    if ai < self.autoplay_queue.len() {
                        let track = self.autoplay_queue.remove(ai);
                        self.want_video = track.video;
                        self.original_queue.push(track.clone());
                        self.queue.push(track);
                        self.queue_index = Some(self.queue.len() - 1);
                        self.start_current_track(0.0, true, ctx.clone());
                    }
                }
                AutoplayAction::PlayNext(ai) => {
                    if ai < self.autoplay_queue.len() {
                        let track = self.autoplay_queue.remove(ai);
                        self.enqueue_track(track, true, ctx);
                    }
                }
                AutoplayAction::AddToQueue(ai) => {
                    if ai < self.autoplay_queue.len() {
                        let track = self.autoplay_queue.remove(ai);
                        self.enqueue_track(track, false, ctx);
                    }
                }
            }
        }
        if let Some(action) = q_action {
            match action {
                QueueAction::Remove(idx) => self.remove_queue_item(idx, ctx),
                QueueAction::PlayNow(idx) => jump_to = Some(idx),
                QueueAction::PlayNext(idx) => self.move_queue_item_next(idx),
            }
        }
        if let Some(idx) = jump_to {
            self.queue_index = Some(idx);
            self.start_current_track(0.0, true, ctx.clone());
        }
        animating
    }

    fn render_close_dialog(&mut self, ctx: &egui::Context) -> bool {
        let close_t = ctx.animate_bool_with_time(
            Id::unique("close_dialog_anim"),
            self.close_dialog_open,
            0.18,
        );
        let ease = 1.0 - (1.0 - close_t).powi(3);
        let animating = close_t > 0.001 && close_t < 0.999;
        if ease <= 0.005 {
            return false;
        }
        if self.close_dialog_open && ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.close_dialog_open = false;
            return true;
        }

        let screen = ctx.content_rect();
        egui::Area::new(Id::unique("close_confirm_scrim"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    r,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(8, 8, 12, (176.0 * ease).round() as u8),
                );
                if self.close_dialog_open && resp.clicked() {
                    self.close_dialog_open = false;
                }
            });

        let mut action: Option<Option<CloseAction>> = None;
        let dialog_w = 344.0f32.min(screen.width() - 28.0).max(260.0);
        let dialog_area = egui::Area::new(Id::unique("close_confirm_dialog"))
            .order(Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::new(0.0, (1.0 - ease) * 14.0))
            .constrain_to(screen)
            .show(ctx, |ui| {
                ui.set_width(dialog_w);
                let bg_shape_idx = ui.painter().add(Shape::Noop);
                let inner = Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .corner_radius(CornerRadius::same(18))
                    .inner_margin(Margin::same(20))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Tutup jendela Nada?")
                                .strong()
                                .size(16.0)
                                .color(TEXT_MAIN),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(
                                "Minimize ke tray menjaga pemutaran lagu tetap berjalan di latar belakang. Keluar akan menghentikan pemutaran.",
                            )
                            .size(12.5)
                            .color(TEXT_MUTED),
                        );
                        ui.add_space(12.0);
                        ui.scope(|ui| {
                            let w = &mut ui.visuals_mut().widgets;
                            w.inactive.bg_fill = Color32::from_rgba_unmultiplied(255, 255, 255, 10);
                            w.inactive.bg_stroke =
                                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 76));
                            w.hovered.bg_stroke = Stroke::new(1.0, ACCENT_GOLD);
                            ui.checkbox(
                                &mut self.close_dont_ask,
                                RichText::new("Jangan tanya lagi").size(12.5).color(TEXT_MAIN),
                            );
                        });
                        ui.add_space(16.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let avail_w = ui.available_width();
                            let cancel_w = 68.0;
                            let quit_w = 82.0;
                            let tray_w = (avail_w - cancel_w - quit_w - 16.0).max(120.0);
                            if glisse_button(
                                ui,
                                "close_cancel_btn",
                                "Batal",
                                Vec2::new(cancel_w, 32.0),
                                GlisseVariant::Glass,
                            )
                            .clicked()
                            {
                                action = Some(None);
                            }
                            if glisse_button(
                                ui,
                                "close_quit_btn",
                                "Keluar",
                                Vec2::new(quit_w, 32.0),
                                GlisseVariant::ActiveTint(Color32::from_rgb(225, 82, 82)),
                            )
                            .clicked()
                            {
                                action = Some(Some(CloseAction::Quit));
                            }
                            if glisse_button(
                                ui,
                                "close_tray_btn",
                                "Minimize ke tray",
                                Vec2::new(tray_w, 32.0),
                                GlisseVariant::Filled(Color32::from_rgb(15, 145, 102)),
                            )
                            .clicked()
                            {
                                action = Some(Some(CloseAction::MinimizeToTray));
                            }
                        });
                    });
                ui.painter().set(
                    bg_shape_idx,
                    paint_floating_glass(inner.response.rect, 18, (246.0 * ease).round() as u8),
                );
            });
        ctx.move_to_top(dialog_area.response.layer_id);

        if let Some(choice) = action {
            self.close_dialog_open = false;
            match choice {
                None => {}
                Some(CloseAction::Quit) => {
                    if self.close_dont_ask {
                        self.close_action = Some(CloseAction::Quit);
                        self.tray_close_item.set_checked(false);
                    }
                    self.save_prefs();
                    self.allow_quit.store(true, Ordering::Release);
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                Some(CloseAction::MinimizeToTray) => {
                    if self.close_dont_ask {
                        self.close_action = Some(CloseAction::MinimizeToTray);
                        self.tray_close_item.set_checked(true);
                    }
                    self.save_prefs();
                    self.window_hidden = true;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                }
            }
        }
        animating
    }

    fn render_toast(&mut self, ctx: &egui::Context) -> bool {
        let visible = self
            .toast
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() < *until);
        if !visible {
            self.toast = None;
        }
        let toast_t = ctx.animate_bool_with_time(Id::unique("toast_anim"), visible, 0.18);
        let ease = 1.0 - (1.0 - toast_t).powi(3);
        let animating = toast_t > 0.001 && toast_t < 0.999;
        if ease <= 0.005 || self.last_toast_msg.is_empty() {
            return false;
        }
        let screen = ctx.content_rect();
        egui::Area::new(Id::unique("toast_overlay"))
            .order(Order::Tooltip)
            .anchor(
                egui::Align2::CENTER_BOTTOM,
                Vec2::new(0.0, -154.0 + (1.0 - ease) * 14.0),
            )
            .constrain_to(screen)
            .show(ctx, |ui| {
                let a = (240.0 * ease).round() as u8;
                let ta = (255.0 * ease).round() as u8;
                Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(34, 34, 43, a))
                    .stroke(Stroke::new(
                        1.0,
                        Color32::from_rgba_unmultiplied(
                            ACCENT_BRASS.r(),
                            ACCENT_BRASS.g(),
                            ACCENT_BRASS.b(),
                            ta,
                        ),
                    ))
                    .corner_radius(CornerRadius::same(99))
                    .inner_margin(Margin::symmetric(14, 7))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(&self.last_toast_msg)
                                .size(12.0)
                                .color(Color32::from_rgba_unmultiplied(
                                    TEXT_MAIN.r(),
                                    TEXT_MAIN.g(),
                                    TEXT_MAIN.b(),
                                    ta,
                                )),
                        );
                    });
            });
        animating
    }
}

fn paint_floating_glass(rect: Rect, radius_u8: u8, alpha: u8) -> Shape {
    let radius = CornerRadius::same(radius_u8);
    Shape::Vec(vec![
        Shape::rect_filled(
            rect.expand(2.0).translate(Vec2::new(0.0, 4.0)),
            CornerRadius::same(radius_u8.saturating_add(2)),
            Color32::from_rgba_unmultiplied(0, 0, 0, 62),
        ),
        Shape::rect_filled(
            rect,
            radius,
            Color32::from_rgba_unmultiplied(20, 21, 30, alpha),
        ),
        Shape::rect_stroke(
            rect,
            radius,
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 34)),
            StrokeKind::Inside,
        ),
    ])
}

impl eframe::App for NadaApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Global click-shield & Esc handler while any right-click context menu or Lainnya popover is open
        let ctx_menu_was_open = ctx.data(|d| d.get_temp::<bool>(Id::unique("nada_ctx_open")).unwrap_or(false));
        ctx.data_mut(|d| d.insert_temp(Id::unique("nada_ctx_open"), false));
        if ctx_menu_was_open || self.swipe_menu_key.is_some() {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.swipe_menu_key = None;
            }
            let shield_rect = ctx.content_rect();
            egui::Area::new(Id::unique("nada_ctx_click_shield"))
                .order(Order::Middle)
                .fixed_pos(shield_rect.min)
                .show(&ctx, |ui| {
                    let (_, resp) = ui.allocate_exact_size(shield_rect.size(), Sense::click());
                    if resp.clicked() {
                        self.swipe_menu_key = None;
                    }
                });
        }

        // Intercept close button -> ask user or follow saved close preference
        if ctx.input(|i| i.viewport().close_requested())
            && self.has_tray
            && !self.allow_quit.load(Ordering::Acquire)
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.request_close_or_confirm(&ctx);
        }

        let snap = self.media.snapshot();
        self.process_events(&ctx, &snap);
        self.handle_shortcuts(&ctx, &snap);
        if self.prefs_dirty_at.is_some_and(|t| Instant::now() >= t) {
            self.save_prefs();
        }

        let video_inline = self.want_video && !self.pip_open && !self.fullscreen_open;
        // Smooth cubic ease-out motion for video stage & ambient blur hide/show
        let video_t = ctx.animate_bool_with_time(Id::unique("video_stage_anim"), video_inline, 0.24);
        let video_ease = 1.0 - (1.0 - video_t).powi(3);
        let screen = ctx.content_rect();
        let expanded = screen.width() >= 760.0;
        let mut header_t = 1.0_f32;
        let titlebar_layer;
        let mut header_layer = None;
        let mut dock_layer = None;

        if expanded {
            let sb_w = 228.0;
            let gap = 10.0;
            let top_pad = 32.0;
            let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            let win_r: u8 = if is_maximized { 0 } else { 14 };
            egui::CentralPanel::default()
                .frame(
                    Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(17, 17, 16, 232))
                        .corner_radius(CornerRadius::same(win_r))
                        .stroke(if is_maximized {
                            Stroke::NONE
                        } else {
                            Stroke::new(
                                1.0,
                                Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                            )
                        })
                        .inner_margin(Margin {
                            left: 10,
                            right: 10,
                            top: top_pad as i8,
                            bottom: 10,
                        }),
                )
                .show(ui, |ui| {
                    // Ambient blurred video backdrop spanning the full Expanded window (matches Compact Mode!)
                    if video_ease > 0.005 {
                        if let Some(blur_tex) = &self.video_blur_tex {
                            let bg_painter = ui.painter_at(screen);
                            let uv = cover_uv(screen, blur_tex.size_vec2());
                            paint_rounded_image_tinted_uv(
                                &bg_painter,
                                screen,
                                blur_tex.id(),
                                win_r,
                                uv,
                                Color32::from_white_alpha((195.0 * video_ease).round() as u8),
                            );
                            bg_painter.rect_filled(
                                screen,
                                CornerRadius::same(win_r),
                                Color32::from_rgba_unmultiplied(
                                    10,
                                    11,
                                    16,
                                    (138.0 * video_ease).round() as u8,
                                ),
                            );
                        }
                    }
                    let avail = ui.available_size();
                    let main_w = (avail.x - sb_w - gap).max(260.0);

                    // Full-height scrolling content sits UNDER the floating glass topbar & player bar
                    ui.allocate_ui_with_layout(
                        avail,
                        Layout::left_to_right(Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            // Leave exact space for the sidebar (drawn above)
                            ui.allocate_exact_size(Vec2::new(sb_w, avail.y), Sense::hover());

                            ui.allocate_ui_with_layout(
                                Vec2::new(main_w, avail.y),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    egui::ScrollArea::vertical()
                                        .id_salt("exp_main_scroll")
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            // Clearance for floating topbar + true 2-phase Fade-Out -> Fade-In transition (Expanded)
                                            let (view_op, slide_x) = self.step_view_transition(&ctx);
                                            let inv = 1.0 - view_op;
                                            ui.add_space(60.0 + inv * 14.0);
                                            ui.multiply_opacity(view_op);
                                            if let Some(st) = &self.status_text {
                                                ui.label(
                                                    RichText::new(st)
                                                        .size(12.0)
                                                        .color(ACCENT_GOLD),
                                                );
                                                ui.add_space(4.0);
                                            }
                                            let left_pad = (6.0 + slide_x).max(0.0) as i8;
                                            let right_pad = (6.0 - slide_x).max(0.0) as i8;
                                            Frame::new()
                                                .inner_margin(Margin {
                                                    left: left_pad,
                                                    right: right_pad,
                                                    top: 4,
                                                    bottom: 4,
                                                })
                                                .show(ui, |ui| self.render_active_view(ui, &ctx));
                                            // Clearance so bottom items scroll past translucent player bar
                                            ui.add_space(104.0);
                                        });
                                },
                            );
                        },
                    );
                });

            // Expanded Mode theater video stage + ambient blurred backdrop (matches Compact Mode!)
            let bar_x = screen.left() + 10.0 + sb_w + gap;
            let main_area_w = (screen.width() - 20.0 - sb_w - gap).max(260.0);
            if video_ease > 0.005 {
                let stage_top = screen.top() + top_pad + 58.0;
                let stage_bottom = screen.bottom() - 96.0;
                let main_rect = Rect::from_min_max(
                    Pos2::new(bar_x, stage_top),
                    Pos2::new(bar_x + main_area_w, stage_bottom.max(stage_top + 120.0)),
                );
                egui::Area::new(Id::unique("exp_video_blur_scrim"))
                    .order(Order::Middle)
                    .fixed_pos(main_rect.min)
                    .show(&ctx, |ui| {
                        let (scrim_rect, _) =
                            ui.allocate_exact_size(main_rect.size(), Sense::click());
                        let painter = ui.painter_at(scrim_rect);
                        if let Some(blur_tex) = &self.video_blur_tex {
                            let uv = cover_uv(scrim_rect, blur_tex.size_vec2());
                            paint_rounded_image_tinted_uv(
                                &painter,
                                scrim_rect,
                                blur_tex.id(),
                                16,
                                uv,
                                Color32::from_white_alpha((150.0 * video_ease).round() as u8),
                            );
                        }
                        painter.rect_filled(
                            scrim_rect,
                            CornerRadius::same(16),
                            Color32::from_rgba_unmultiplied(
                                10,
                                11,
                                16,
                                (120.0 * video_ease).round() as u8,
                            ),
                        );
                        painter.rect_stroke(
                            scrim_rect,
                            CornerRadius::same(16),
                            Stroke::new(
                                1.0,
                                Color32::from_rgba_unmultiplied(
                                    255,
                                    255,
                                    255,
                                    (24.0 * video_ease).round() as u8,
                                ),
                            ),
                            StrokeKind::Inside,
                        );

                        // Render the 16:9 theater video strictly centered inside scrim_rect
                        let max_h = (scrim_rect.height() - 36.0).clamp(220.0, 620.0);
                        let max_w = (scrim_rect.width() - 40.0).max(240.0);
                        let full_h = (max_w * 9.0 / 16.0).min(max_h);
                        let vid_w = (full_h * 16.0 / 9.0).min(max_w);
                        let vid_h = (full_h * video_ease).max(1.0);
                        let vid_rect = Rect::from_center_size(
                            scrim_rect.center(),
                            Vec2::new(vid_w, vid_h),
                        );
                        let mut vid_ui = ui.new_child(egui::UiBuilder::new().max_rect(vid_rect));
                        self.render_video_stage_sized(&mut vid_ui, video_ease, snap.loading, full_h);
                    });
            }

            // Floating translucent glass Sidebar (full height minus player bar)
            let sb_h = (screen.height() - top_pad - 10.0 - 88.0).max(200.0);
            egui::Area::new(Id::unique("exp_floating_sidebar"))
                .order(Order::Middle)
                .fixed_pos(Pos2::new(screen.left() + 10.0, screen.top() + top_pad))
                .show(&ctx, |ui| {
                    ui.set_width(sb_w);
                    self.render_expanded_sidebar(ui, &ctx, sb_h);
                });

            // Floating translucent glass Topbar spanning main area
            let topbar_w = main_area_w;
            let tb_area = egui::Area::new(Id::unique("exp_floating_topbar"))
                .order(Order::Middle)
                .fixed_pos(Pos2::new(bar_x, screen.top() + top_pad))
                .show(&ctx, |ui| {
                    ui.set_width(topbar_w);
                    self.render_expanded_topbar(ui, &ctx);
                });
            header_layer = Some(tb_area.response.layer_id);

            // Floating translucent glass Bottom Now Playing bar spanning full width
            let dock_w = (screen.width() - 20.0).max(260.0);
            let dock_area = egui::Area::new(Id::unique("exp_floating_player_bar"))
                .order(Order::Middle)
                .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -10.0))
                .constrain_to(screen)
                .show(&ctx, |ui| {
                    ui.set_width(dock_w);
                    self.render_expanded_player_bar(ui, &snap, &ctx);
                });
            dock_layer = Some(dock_area.response.layer_id);
        } else {
            egui::CentralPanel::default()
                .frame(
                    Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(17, 17, 16, 236))
                        .corner_radius(CornerRadius::same(12))
                        .stroke(Stroke::new(
                            1.0,
                            Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                        )),
                )
                .show(ui, |ui| {
                    self.render_main_body(ui);
                });

            // Smoothly fade the ambient blurred video backdrop and swallow pointer events over the background list
            if video_ease > 0.005 {
                egui::Area::new(Id::unique("video_blur_scrim"))
                    .order(Order::Middle)
                    .fixed_pos(screen.min)
                    .show(&ctx, |ui| {
                        let (scrim_rect, _) =
                            ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                        let painter = ui.painter_at(scrim_rect);
                        if let Some(blur_tex) = &self.video_blur_tex {
                            let uv = cover_uv(scrim_rect, blur_tex.size_vec2());
                            paint_rounded_image_tinted_uv(
                                &painter,
                                scrim_rect,
                                blur_tex.id(),
                                12,
                                uv,
                                Color32::from_rgba_unmultiplied(
                                    255,
                                    255,
                                    255,
                                    (195.0 * video_ease).round() as u8,
                                ),
                            );
                            painter.rect_filled(
                                scrim_rect,
                                CornerRadius::same(12),
                                Color32::from_rgba_unmultiplied(
                                    10,
                                    11,
                                    16,
                                    (138.0 * video_ease).round() as u8,
                                ),
                            );
                        } else {
                            painter.rect_filled(
                                scrim_rect,
                                CornerRadius::same(12),
                                Color32::from_rgba_unmultiplied(
                                    10,
                                    11,
                                    16,
                                    (170.0 * video_ease).round() as u8,
                                ),
                            );
                        }
                    });
            }

            let dock_w = (screen.width() - 20.0).max(260.0);
            header_t = ctx.animate_bool_with_time(
                Id::unique("header_collapse_anim"),
                !self.header_collapsed,
                0.22,
            );
            let header_ease = 1.0 - (1.0 - header_t).powi(3);
            let header_y = 34.0 - (1.0 - header_ease) * (self.header_height + 10.0);
            if header_ease > 0.01 {
                let header_clip = Rect::from_min_max(
                    Pos2::new(screen.left(), screen.top() + 30.0),
                    screen.max,
                );
                let header_area = egui::Area::new(Id::unique("nada_floating_header"))
                    .order(Order::Middle)
                    .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, header_y))
                    .constrain(false)
                    .show(&ctx, |ui| {
                        ui.set_clip_rect(ui.clip_rect().intersect(header_clip));
                        ui.set_width(dock_w);
                        self.render_header(ui);
                    });
                if header_ease > 0.98 {
                    self.header_height = header_area.response.rect.bottom() + 6.0;
                }
                header_layer = Some(header_area.response.layer_id);
            }

            let dock_area = egui::Area::new(Id::unique("nada_floating_dock"))
                .order(Order::Middle)
                .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -10.0))
                .constrain_to(screen)
                .show(&ctx, |ui| {
                    ui.set_width(dock_w);
                    if video_ease > 0.005 {
                        self.render_video_stage(ui, video_ease, snap.loading);
                        ui.add_space(10.0 * video_ease);
                    }
                    self.render_player_dock(ui, &snap, video_ease);
                });
            dock_layer = Some(dock_area.response.layer_id);
        }

        let titlebar_area = egui::Area::new(Id::unique("nada_titlebar"))
            .order(Order::Middle)
            .anchor(egui::Align2::CENTER_TOP, Vec2::ZERO)
            .constrain_to(screen)
            .show(&ctx, |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(screen.width(), 30.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        let title_rect = ui.max_rect();
                        // Subtle translucent scrim so scrolled text never bleeds behind window buttons
                        ui.painter().rect_filled(
                            title_rect,
                            CornerRadius::ZERO,
                            Color32::from_rgba_unmultiplied(15, 15, 20, 215),
                        );
                        let drag_rect = Rect::from_min_max(
                            title_rect.min,
                            Pos2::new(
                                (title_rect.max.x - 96.0).max(title_rect.min.x),
                                title_rect.max.y,
                            ),
                        );
                        let drag_resp = ui.interact(
                            drag_rect,
                            Id::unique("titlebar_drag"),
                            Sense::click_and_drag(),
                        );
                        if drag_resp.drag_started_by(PointerButton::Primary) {
                            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                        }
                        if drag_resp.double_clicked() {
                            if expanded {
                                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                                ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
                                ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(
                                    430.0, 640.0,
                                )));
                            } else {
                                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                                ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
                            }
                        }

                        ui.add_space(12.0);
                        if let Some(tex) = &self.app_icon_tex {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                            paint_rounded_image(ui.painter(), icon_rect, tex.id(), 4);
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(8.0);
                            if glisse_icon_button(
                                ui,
                                "title_close_btn",
                                IconKind::Clear,
                                Vec2::new(26.0, 22.0),
                                GlisseVariant::Ghost,
                            )
                            .on_hover_text("Tutup")
                            .clicked()
                            {
                                self.request_close_or_confirm(&ctx);
                            }
                            let (exp_icon, exp_tip) = if expanded {
                                (IconKind::Collapse, "Kembali ke Mini-Player")
                            } else {
                                (IconKind::Expand, "Perbesar")
                            };
                            if glisse_icon_button(
                                ui,
                                "title_expand_btn",
                                exp_icon,
                                Vec2::new(26.0, 22.0),
                                GlisseVariant::Ghost,
                            )
                            .on_hover_text(exp_tip)
                            .clicked()
                            {
                                if expanded {
                                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                                    ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
                                    ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(
                                        430.0, 640.0,
                                    )));
                                } else {
                                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                                    ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
                                }
                            }
                            if glisse_icon_button(
                                ui,
                                "title_min_btn",
                                IconKind::Minimize,
                                Vec2::new(26.0, 22.0),
                                GlisseVariant::Ghost,
                            )
                            .on_hover_text("Minimize")
                            .clicked()
                            {
                                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                            }
                        });
                    },
                );
            });
        titlebar_layer = Some(titlebar_area.response.layer_id);

        if !expanded && video_ease > 0.005 && !self.queue_open && !self.close_dialog_open {
            if let Some(tb) = titlebar_layer {
                ctx.move_to_top(tb);
            }
            if let Some(hl) = header_layer {
                ctx.move_to_top(hl);
            }
            if let Some(dl) = dock_layer {
                ctx.move_to_top(dl);
            }
        }

        let queue_anim = self.render_queue_drawer(&ctx);
        let close_anim = self.render_close_dialog(&ctx);
        let _modal_open = self.render_profile_modal(&ctx);
        let _pl_modal_open = self.render_playlist_modal(&ctx);
        let _off_modal_open = self.render_offline_modal(&ctx);
        let toast_anim = self.render_toast(&ctx);

        // Accumulate real listening seconds while audio is actively playing
        if snap.playing && !snap.loading {
            let now = Instant::now();
            if let Some(prev) = self.last_listen_tick {
                let dt = now.saturating_duration_since(prev).as_secs();
                if dt >= 1 {
                    self.total_listen_secs = self.total_listen_secs.saturating_add(dt);
                    self.last_listen_tick = Some(now);
                    if self.total_listen_secs % 30 == 0 {
                        self.prefs_dirty_at = Some(now);
                    }
                }
            } else {
                self.last_listen_tick = Some(now);
            }
        } else {
            self.last_listen_tick = None;
        }
        let view_anim = self.view_fade_out_at.is_some()
            || Instant::now().saturating_duration_since(self.view_anim_at) < Duration::from_millis(320);
        let back_anim = self.render_back_hero(&ctx);
        let hero_anim = self
            .shared_hero
            .as_ref()
            .is_some_and(|h| h.started_at.elapsed() < Duration::from_millis(360));
        self.render_pip_viewport(&ctx, &snap);
        self.render_fullscreen_viewport(&ctx, &snap);

        // Borderless window resize handles (bottom, left, right, bottom-right corner)
        egui::Area::new(Id::unique("nada_bottom_resize"))
            .order(Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, Vec2::ZERO)
            .constrain_to(screen)
            .show(&ctx, |ui| {
                let (_, resp) =
                    ui.allocate_exact_size(Vec2::new((screen.width() - 24.0).max(120.0), 5.0), Sense::drag());
                if resp.hovered() {
                    ctx.set_cursor_icon(CursorIcon::ResizeVertical);
                }
                if resp.drag_started_by(PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(egui::ResizeDirection::South));
                }
            });
        egui::Area::new(Id::unique("nada_right_resize"))
            .order(Order::Foreground)
            .anchor(egui::Align2::RIGHT_CENTER, Vec2::ZERO)
            .constrain_to(screen)
            .show(&ctx, |ui| {
                let (_, resp) =
                    ui.allocate_exact_size(Vec2::new(5.0, (screen.height() - 48.0).max(120.0)), Sense::drag());
                if resp.hovered() {
                    ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
                }
                if resp.drag_started_by(PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(egui::ResizeDirection::East));
                }
            });
        egui::Area::new(Id::unique("nada_left_resize"))
            .order(Order::Foreground)
            .anchor(egui::Align2::LEFT_CENTER, Vec2::ZERO)
            .constrain_to(screen)
            .show(&ctx, |ui| {
                let (_, resp) =
                    ui.allocate_exact_size(Vec2::new(5.0, (screen.height() - 48.0).max(120.0)), Sense::drag());
                if resp.hovered() {
                    ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
                }
                if resp.drag_started_by(PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(egui::ResizeDirection::West));
                }
            });
        egui::Area::new(Id::unique("nada_corner_resize"))
            .order(Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::ZERO)
            .constrain_to(screen)
            .show(&ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::drag());
                if resp.hovered() {
                    ctx.set_cursor_icon(CursorIcon::ResizeNwSe);
                }
                if resp.drag_started_by(PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(
                        egui::ResizeDirection::SouthEast,
                    ));
                }
            });

        if !self.window_hidden {
            if (video_t > 0.001 && video_t < 0.999)
                || (header_t > 0.001 && header_t < 0.999)
                || queue_anim
                || close_anim
                || toast_anim
                || view_anim
                || hero_anim
                || back_anim
            {
                // Native monitor VSync cadence (60 / 120 / 144 / 165 / 240 Hz) — zero hardcoded 60fps cap
                ctx.request_repaint();
            } else if snap.loading {
                ctx.request_repaint();
            } else if snap.playing && !snap.video_active {
                ctx.request_repaint_after(Duration::from_millis(250));
            } else {
                let now = Instant::now();
                let mut wait: Option<Duration> = None;
                if let Some((_, until)) = &self.toast {
                    wait = Some(until.saturating_duration_since(now));
                }
                if let Some(dirty_at) = self.prefs_dirty_at {
                    let rem = dirty_at.saturating_duration_since(now);
                    wait = Some(wait.map_or(rem, |w| w.min(rem)));
                }
                if let Some(d) = wait {
                    ctx.request_repaint_after(d);
                }
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.prefs_dirty_at.is_some() {
            self.save_prefs();
        }
    }
}

fn configure_visuals(ctx: &egui::Context) {
    // Load crisp native Windows Segoe UI + Arabic/Japanese/Chinese fallback fonts
    #[cfg(windows)]
    {
        let mut fonts = egui::FontDefinitions::default();
        let mut registered: Vec<String> = Vec::new();
        let candidates: [(&str, &[&str]); 4] = [
            ("segoe_ui", &[r"C:\Windows\Fonts\segoeui.ttf"]),
            ("tahoma_arabic", &[r"C:\Windows\Fonts\tahoma.ttf", r"C:\Windows\Fonts\arial.ttf"]),
            ("yu_gothic", &[r"C:\Windows\Fonts\YuGothR.ttc", r"C:\Windows\Fonts\msgothic.ttc"]),
            ("ms_yahei", &[r"C:\Windows\Fonts\msyh.ttc", r"C:\Windows\Fonts\msjh.ttc"]),
        ];
        for (name, paths) in candidates {
            for path in paths {
                if let Ok(bytes) = std::fs::read(path) {
                    fonts.font_data.insert(
                        name.to_owned(),
                        std::sync::Arc::new(egui::FontData::from_owned(bytes)),
                    );
                    registered.push(name.to_owned());
                    break;
                }
            }
        }
        if !registered.is_empty() {
            let prop = fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default();
            for (idx, name) in registered.iter().enumerate() {
                prop.insert(idx.min(prop.len()), name.clone());
            }
            let mono = fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default();
            for name in registered.iter().skip(1) {
                mono.push(name.clone());
            }
            ctx.set_fonts(fonts);
        }
    }

    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG_STUDIO;
    visuals.window_fill = SURFACE_PANEL;
    visuals.override_text_color = Some(TEXT_MAIN);
    visuals.selection.bg_fill = ACCENT_BRASS;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT_GOLD);
    visuals.widgets.inactive.bg_fill = SURFACE_CARD;
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(52, 52, 64);
    visuals.widgets.active.bg_fill = ACCENT_BRASS;
    ctx.set_visuals(visuals);
    // Prevent accidental text drag/selection on track rows, cards, and queue labels
    ctx.all_styles_mut(|s| s.interaction.selectable_labels = false);
}

fn make_ambient_blur_image(src_w: usize, src_h: usize, rgba: &[u8]) -> ColorImage {
    const BW: usize = 20;
    const BH: usize = 12;
    if src_w == 0 || src_h == 0 || rgba.len() < src_w * src_h * 4 {
        return ColorImage::new([BW, BH], vec![Color32::from_rgb(18, 19, 26); BW * BH]);
    }
    let mut grid = vec![[0f32; 3]; BW * BH];
    for by in 0..BH {
        let y0 = by * src_h / BH;
        let y1 = ((by + 1) * src_h / BH).max(y0 + 1).min(src_h);
        for bx in 0..BW {
            let x0 = bx * src_w / BW;
            let x1 = ((bx + 1) * src_w / BW).max(x0 + 1).min(src_w);
            let mut r = 0u64;
            let mut g = 0u64;
            let mut b = 0u64;
            let mut n = 0u64;
            // Sample every 4th pixel for <0.05ms CPU overhead
            let step_y = ((y1 - y0) / 4).max(1);
            let step_x = ((x1 - x0) / 4).max(1);
            let mut y = y0;
            while y < y1 {
                let mut x = x0;
                while x < x1 {
                    let idx = (y * src_w + x) * 4;
                    r += rgba[idx] as u64;
                    g += rgba[idx + 1] as u64;
                    b += rgba[idx + 2] as u64;
                    n += 1;
                    x += step_x;
                }
                y += step_y;
            }
            let denom = n.max(1) as f32;
            grid[by * BW + bx] = [r as f32 / denom, g as f32 / denom, b as f32 / denom];
        }
    }
    // Single 3x3 box blur pass over the 20x12 grid for ultra-smooth GPU bilinear ambient glow
    let mut pixels = Vec::with_capacity(BW * BH);
    for y in 0..BH {
        for x in 0..BW {
            let mut acc = [0f32; 3];
            let mut cnt = 0f32;
            for dy in -1i32..=1 {
                let ny = (y as i32 + dy).clamp(0, (BH - 1) as i32) as usize;
                for dx in -1i32..=1 {
                    let nx = (x as i32 + dx).clamp(0, (BW - 1) as i32) as usize;
                    let c = grid[ny * BW + nx];
                    acc[0] += c[0];
                    acc[1] += c[1];
                    acc[2] += c[2];
                    cnt += 1.0;
                }
            }
            pixels.push(Color32::from_rgb(
                (acc[0] / cnt).clamp(0.0, 255.0) as u8,
                (acc[1] / cnt).clamp(0.0, 255.0) as u8,
                (acc[2] / cnt).clamp(0.0, 255.0) as u8,
            ));
        }
    }
    ColorImage::new([BW, BH], pixels)
}

pub fn format_time(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "0:00".to_string();
    }
    let total = secs.floor() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}")
}

const MAX_COVER_BYTES: usize = 5 * 1024 * 1024;
const MAX_CACHED_COVERS: usize = 120;
const MAX_CONCURRENT_COVER_FETCHES: usize = 6;

fn build_cover_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                attempt.stop()
            } else {
                let prev_is_https = attempt
                    .previous()
                    .last()
                    .is_some_and(|u| u.scheme() == "https");
                if (prev_is_https && attempt.url().scheme() != "https")
                    || !is_allowed_cover_url(attempt.url().as_str())
                {
                    attempt.error("blocked redirect URL")
                } else {
                    attempt.follow()
                }
            }
        }))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

fn write_prefs_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp_path = path.with_extension("json.tmp");
    std::fs::write(&tmp_path, bytes)?;
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(path);
        if let Err(err2) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err2.kind().eq(&std::io::ErrorKind::NotFound).then_some(err).unwrap_or(err2));
        }
    }
    Ok(())
}

fn touch_cover_lru(lru: &mut VecDeque<String>, url: &str) {
    if lru.back().map(String::as_str) == Some(url) {
        return;
    }
    if let Some(pos) = lru.iter().position(|entry| entry == url) {
        if let Some(item) = lru.remove(pos) {
            lru.push_back(item);
        }
    }
}

fn insert_cover_lru<V>(
    covers: &mut HashMap<String, V>,
    lru: &mut VecDeque<String>,
    url: String,
    val: V,
    max_entries: usize,
) {
    if covers.contains_key(&url) {
        touch_cover_lru(lru, &url);
        covers.insert(url, val);
        return;
    }
    covers.insert(url.clone(), val);
    lru.push_back(url);
    while covers.len() > max_entries {
        let Some(oldest) = lru.pop_front() else {
            break;
        };
        covers.remove(&oldest);
    }
}

fn is_allowed_cover_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    if parsed.scheme() != "https" {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host = host.trim_end_matches('.');
    if host.is_empty() || host.starts_with('[') || host.parse::<std::net::IpAddr>().is_ok() {
        return false;
    }
    const ALLOWED_DOMAINS: [&str; 4] = [
        "ytimg.com",
        "googleusercontent.com",
        "ggpht.com",
        "youtube.com",
    ];
    ALLOWED_DOMAINS.iter().any(|domain| {
        host.eq_ignore_ascii_case(domain)
            || (host.len() > domain.len()
                && host[host.len() - domain.len()..].eq_ignore_ascii_case(domain)
                && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
    })
}

fn simple_shuffle<T>(slice: &mut [T]) {
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9e3779b97f4a7c15);
    for i in (1..slice.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let j = (seed as usize) % (i + 1);
        slice.swap(i, j);
    }
}

// Keep unused shape/button imports warning-free
#[allow(dead_code)]
fn _touch_types(_: Shape, _: PointerButton) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_time_renders_mm_ss() {
        assert_eq!(format_time(0.0), "0:00");
        assert_eq!(format_time(64.9), "1:04");
        assert_eq!(format_time(233.0), "3:53");
    }

    #[test]
    fn user_prefs_roundtrip_and_sanitize() {
        let dir = std::env::temp_dir().join(format!(
            "nada_prefs_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");

        let prefs = UserPrefs {
            volume: 0.42,
            repeat: RepeatMode::One,
            shuffle: true,
            queue: vec![Track {
                id: "abc".to_string(),
                name: "Test Song".to_string(),
                artist: "Artist".to_string(),
                duration: Some(180),
                cover: None,
                video: false,
            }],
            original_queue: vec![],
            queue_index: Some(0),
            close_action: Some(CloseAction::MinimizeToTray),
            autoplay: true,
            video_quality: VideoQualityPref::P720,
            recent_searches: vec!["Hindia".to_string()],
            ..UserPrefs::default()
        };
        std::fs::write(&path, serde_json::to_string(&prefs).unwrap()).unwrap();
        let loaded = load_prefs(&path);
        assert!((loaded.volume - 0.42).abs() < 1e-6);
        assert_eq!(loaded.repeat, RepeatMode::One);
        assert!(loaded.shuffle);
        assert_eq!(loaded.queue.len(), 1);
        assert_eq!(loaded.queue_index, Some(0));
        assert_eq!(loaded.close_action, Some(CloseAction::MinimizeToTray));
        assert_eq!(loaded.video_quality, VideoQualityPref::P720);
        assert_eq!(loaded.recent_searches, vec!["Hindia".to_string()]);

        // Out-of-bounds volume & queue_index get sanitized; missing video_quality defaults to Auto
        std::fs::write(
            &path,
            r#"{"volume": 2.5, "repeat": "All", "shuffle": false, "queue": [], "queue_index": 5}"#,
        )
        .unwrap();
        let sanitized = load_prefs(&path);
        assert_eq!(sanitized.volume, 1.0);
        assert_eq!(sanitized.repeat, RepeatMode::All);
        assert_eq!(sanitized.queue_index, None);
        assert_eq!(sanitized.video_quality, VideoQualityPref::Auto);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn target_video_height_respects_pref_and_bandwidth() {
        assert_eq!(target_video_height(VideoQualityPref::P1080, 100_000), 1080);
        assert_eq!(target_video_height(VideoQualityPref::P720, 10_000_000), 720);
        assert_eq!(target_video_height(VideoQualityPref::P480, 0), 480);
        assert_eq!(target_video_height(VideoQualityPref::P360, 0), 360);

        assert_eq!(target_video_height(VideoQualityPref::Auto, 0), 1080);
        assert_eq!(target_video_height(VideoQualityPref::Auto, 5_000_000), 1080);
        assert_eq!(target_video_height(VideoQualityPref::Auto, 4_999_999), 720);
        assert_eq!(target_video_height(VideoQualityPref::Auto, 2_000_000), 720);
        assert_eq!(target_video_height(VideoQualityPref::Auto, 1_999_999), 480);
        assert_eq!(target_video_height(VideoQualityPref::Auto, 800_000), 480);
        assert_eq!(target_video_height(VideoQualityPref::Auto, 799_999), 360);
        assert_eq!(target_video_height(VideoQualityPref::Auto, 1), 360);
    }

    #[test]
    fn cover_url_allowlist_blocks_ssrf_targets() {
        for bad in [
            "http://i.ytimg.com/vi/abc/hqdefault.jpg",
            "https://127.0.0.1/cover.jpg",
            "https://169.254.169.254/latest/meta-data/",
            "https://10.0.0.1/cover.jpg",
            "https://[::1]/cover.jpg",
            "https://evil.com/cover.jpg",
            "https://notytimg.com/cover.jpg",
            "https://ytimg.com.evil.com/cover.jpg",
            "https://user:pass@i.ytimg.com/vi/abc/hqdefault.jpg",
            "https://user@yt3.ggpht.com/avatar.jpg",
            "file:///C:/Windows/win.ini",
        ] {
            assert!(
                !is_allowed_cover_url(bad),
                "expected cover URL rejection for {bad}"
            );
        }

        for good in [
            "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
            "https://lh3.googleusercontent.com/abc=w544-h544-l90-rj",
            "https://yt3.ggpht.com/ytc/abc=s88-c-k-c0x00ffffff-no-rj",
            "https://www.youtube.com/img/desktop/yt_1200.png",
            "https://ytimg.com/logo.png",
        ] {
            assert!(
                is_allowed_cover_url(good),
                "expected cover URL allow for {good}"
            );
        }
    }

    #[test]
    fn write_prefs_atomic_overwrites_without_leaving_tmp() {
        let dir = std::env::temp_dir().join(format!(
            "nada_atomic_prefs_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("prefs.json");
        let tmp_path = path.with_extension("json.tmp");

        write_prefs_atomic(&path, br#"{"volume":0.5}"#).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), r#"{"volume":0.5}"#);
        assert!(!tmp_path.exists());

        write_prefs_atomic(&path, br#"{"volume":0.8}"#).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), r#"{"volume":0.8}"#);
        assert!(!tmp_path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cover_lru_evicts_least_recently_used_entry() {
        let mut covers: HashMap<String, usize> = HashMap::new();
        let mut lru: VecDeque<String> = VecDeque::new();

        insert_cover_lru(&mut covers, &mut lru, "a".to_string(), 1, 3);
        insert_cover_lru(&mut covers, &mut lru, "b".to_string(), 2, 3);
        insert_cover_lru(&mut covers, &mut lru, "c".to_string(), 3, 3);
        touch_cover_lru(&mut lru, "a");
        insert_cover_lru(&mut covers, &mut lru, "d".to_string(), 4, 3);

        assert_eq!(covers.len(), 3);
        assert!(covers.contains_key("a"));
        assert!(!covers.contains_key("b"));
        assert!(covers.contains_key("c"));
        assert!(covers.contains_key("d"));
    }

    #[test]
    fn record_recent_search_dedups_and_caps_at_eight() {
        let mut recent = Vec::new();
        for i in 1..=10 {
            record_recent_search(&mut recent, &format!("  Artis {i}  "));
        }
        assert_eq!(recent.len(), 8);
        assert_eq!(recent[0], "Artis 10");
        assert_eq!(recent[7], "Artis 3");

        record_recent_search(&mut recent, "artis 5");
        assert_eq!(recent.len(), 8);
        assert_eq!(recent[0], "artis 5");
        assert_eq!(recent.iter().filter(|s| s.eq_ignore_ascii_case("artis 5")).count(), 1);

        record_recent_search(&mut recent, "   ");
        assert_eq!(recent.len(), 8);
    }

    #[test]
    fn reorder_queue_vec_preserves_current_track() {
        let mk = |id: &str| Track {
            id: id.to_string(),
            name: id.to_string(),
            artist: "a".to_string(),
            duration: Some(120),
            cover: None,
            video: false,
        };
        let mut q = vec![mk("0"), mk("1"), mk("2"), mk("3")];
        let mut cur = Some(2);

        // Move item before current to after current
        assert!(reorder_queue_vec(&mut q, &mut cur, 0, 3));
        assert_eq!(q.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["1", "2", "3", "0"]);
        assert_eq!(cur, Some(1));
        assert_eq!(q[cur.unwrap()].id, "2");

        // Move currently playing track itself
        assert!(reorder_queue_vec(&mut q, &mut cur, 1, 3));
        assert_eq!(q.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), vec!["1", "3", "0", "2"]);
        assert_eq!(cur, Some(3));
        assert_eq!(q[cur.unwrap()].id, "2");

        // Move item after current to before current
        assert!(reorder_queue_vec(&mut q, &mut cur, 2, 0));
        assert_eq!(q[cur.unwrap()].id, "2");

        // Same index and out-of-bounds are no-ops
        assert!(!reorder_queue_vec(&mut q, &mut cur, 1, 1));
        assert!(!reorder_queue_vec(&mut q, &mut cur, 0, 99));
    }
}
