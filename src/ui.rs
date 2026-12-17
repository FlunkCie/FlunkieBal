//! Every screen and sheet, drawn with egui on top of the 3D scene.

use crate::net::{self, Link};
use crate::app::{anton, fade, CtlKind, FlunkiApp, MatchMenu, PlayStep, Screen, Sheet, View};
use crate::arenas::{ArenaKey, PITCHES};
use crate::icons::*;
use crate::game::{self, Ctrl, Drill, Foot, Mode, State, Tut};
use crate::save::{self, Unlock, XpResult};
use crate::voice;
use crate::cine::SpecMode;
use crate::audio::{self, Cue};
use egui::{pos2, vec2, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui};
use std::sync::Arc;

#[path = "shop.rs"]
pub(crate) mod shop;

pub const GOLD: Color32 = Color32::from_rgb(0xf2, 0xb6, 0x32);
pub const INK: Color32 = Color32::from_rgb(0x12, 0x20, 0x1a);
pub const PANEL: Color32 = Color32::from_rgba_premultiplied(12, 22, 17, 236);
pub const CARD: Color32 = Color32::from_rgba_premultiplied(30, 44, 36, 230);
pub const MUTED: Color32 = Color32::from_rgb(0xb8, 0xc8, 0xbc);
pub const GOOD: Color32 = Color32::from_rgb(0x6f, 0xdc, 0x6f);
pub const WARN: Color32 = Color32::from_rgb(0xff, 0xd2, 0x3f);
pub const BAD: Color32 = Color32::from_rgb(0xff, 0x5a, 0x4a);
pub const BLUE: Color32 = Color32::from_rgb(0x55, 0xb9, 0xd9);
pub const PURPLE: Color32 = Color32::from_rgb(0x8a, 0x5a, 0xd0);

pub fn setup_style(ctx: &egui::Context) {
    // Barlow Condensed for text (as in the JavaScript version), Anton for headlines, then our icons
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("anton".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/anton.ttf"))));
    fonts.font_data.insert("barlow".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/BarlowCondensed-Medium.ttf"))));
    fonts.font_data.insert("barlow-b".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/BarlowCondensed-Bold.ttf"))));
    fonts.font_data.insert("icons".into(), Arc::new(egui::FontData::from_static(include_bytes!("../assets/Phosphor-Fill.ttf"))));
    let mut fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fallback.insert(0, "icons".to_string());
    let with = |first: &str| {
        let mut v = vec![first.to_string()];
        v.extend(fallback.iter().cloned());
        v
    };
    fonts.families.insert(FontFamily::Proportional, with("barlow"));
    fonts.families.insert(FontFamily::Name("anton".into()), with("anton"));
    fonts.families.insert(FontFamily::Name("bold".into()), with("barlow-b"));
    ctx.set_fonts(fonts);

    let mut vis = egui::Visuals::dark();
    vis.panel_fill = Color32::TRANSPARENT;
    vis.window_fill = PANEL;
    vis.override_text_color = Some(Color32::from_rgb(0xf2, 0xee, 0xe2));
    vis.extreme_bg_color = Color32::from_rgb(0x0a, 0x13, 0x0f);
    vis.text_edit_bg_color = Some(Color32::from_rgb(0x0a, 0x13, 0x0f));
    vis.selection.bg_fill = Color32::from_rgba_unmultiplied(0xf2, 0xb6, 0x32, 90);
    vis.selection.stroke = Stroke::new(1.5, GOLD);
    vis.text_cursor.stroke = Stroke::new(2.0, GOLD);
    let r = CornerRadius::same(12);
    let w = &mut vis.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(22));
    w.noninteractive.corner_radius = r;
    w.inactive.weak_bg_fill = Color32::from_white_alpha(14);
    w.inactive.bg_fill = Color32::from_white_alpha(22);
    w.inactive.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(26));
    w.inactive.fg_stroke = Stroke::new(1.5, Color32::from_rgb(0xf2, 0xee, 0xe2));
    w.inactive.corner_radius = r;
    w.hovered.weak_bg_fill = Color32::from_white_alpha(26);
    w.hovered.bg_fill = Color32::from_white_alpha(34);
    w.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xf2, 0xb6, 0x32, 140));
    w.hovered.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    w.hovered.corner_radius = r;
    w.hovered.expansion = 0.0;
    w.active.weak_bg_fill = Color32::from_rgba_unmultiplied(0xf2, 0xb6, 0x32, 70);
    w.active.bg_fill = GOLD;
    w.active.bg_stroke = Stroke::new(1.5, GOLD);
    w.active.fg_stroke = Stroke::new(1.5, Color32::WHITE);
    w.active.corner_radius = r;
    w.active.expansion = 0.0;
    w.open = w.active;
    vis.window_shadow = egui::Shadow::NONE;
    vis.popup_shadow = egui::Shadow::NONE;
    // always this look: a phone or browser in light mode would otherwise switch egui to its own light
    // style (white text fields), which none of this is made for
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| s.visuals = vis.clone());
    ctx.all_styles_mut(|s| {
        s.spacing.button_padding = vec2(14.0, 9.0);
        s.spacing.item_spacing = vec2(10.0, 10.0);
        s.spacing.interact_size = vec2(44.0, 40.0);
        s.spacing.slider_width = 220.0;
        s.spacing.slider_rail_height = 6.0;
        s.spacing.scroll = egui::style::ScrollStyle::floating();
        s.spacing.scroll.bar_width = 5.0;
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(18.0));
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(17.0));
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Monospace, FontId::proportional(16.0));
        s.interaction.selectable_labels = false;
    });
}

/// The size of the big banner title on a screen this wide.
pub(crate) fn banner_size(w: f32) -> f32 {
    crate::app::anton_size((w * 0.12).clamp(34.0, 64.0))
}

/// Lay out every font and size the game uses, once, while it starts. Each size seen for the first
/// time puts its glyphs in egui's atlas, and a full atlas grows by doubling and goes to the GPU whole:
/// that was the hitch on opening a page, on the first throw and on the first HIT!.
pub fn warm_fonts(ctx: &egui::Context, w: f32) {
    let mut text: String = (32u8..127).map(|c| c as char).collect();
    text.push_str("…·×–—’éëüöï€");
    let icons: String = crate::icons::ALL.concat();
    let prop = [11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0, 20.0, 22.0, 26.0, 29.0];
    let bolds = [11.0, 12.0, 13.0, 14.0, 15.0, 16.0, 17.0, 18.0];
    let antons = crate::app::ANTON_SIZES;
    let _ = w;
    ctx.fonts_mut(|f| {
        let mut go = |id: FontId, icons_too: bool| {
            // a few offsets, so the glyphs land on more than one sub-pixel position
            for pre in [""] {
                let _ = f.layout_no_wrap(format!("{pre}{text}"), id.clone(), Color32::WHITE);
            }
            if icons_too {
                let _ = f.layout_no_wrap(icons.clone(), id, Color32::WHITE);
            }
        };
        for s in prop {
            go(FontId::proportional(s), true);
        }
        for s in bolds {
            go(bold(s), false);
        }
        for s in antons {
            go(anton(s), false);
        }
        go(FontId::monospace(10.0), false);
    });
}

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// A sheet's title row with a close button. Returns true when closed.
fn sheet_head(ui: &mut Ui, title: &str) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).font(anton(28.0)).color(GOLD));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (r, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
            let p = ui.painter();
            p.circle_filled(r.center(), 18.0, if resp.hovered() { Color32::from_white_alpha(40) } else { Color32::from_white_alpha(20) });
            let c = r.center();
            for (a, b) in [(vec2(-6.0, -6.0), vec2(6.0, 6.0)), (vec2(-6.0, 6.0), vec2(6.0, -6.0))] {
                p.line_segment([c + a, c + b], Stroke::new(2.0, Color32::WHITE));
            }
            close = resp.clicked();
            if close {
                audio::ui(Cue::Back);
            }
        });
    });
    close
}
/// A labelled on/off switch.
fn toggle(ui: &mut Ui, on: &mut bool, label: &str, w: f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 44.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        audio::ui(if *on { Cue::ToggleOn } else { Cue::ToggleOff });
    }
    let p = ui.painter();
    p.text(r.left_center(), Align2::LEFT_CENTER, label, FontId::proportional(17.0), Color32::WHITE);
    let sw = Rect::from_center_size(r.right_center() - vec2(26.0, 0.0), vec2(48.0, 28.0));
    let t = ui.ctx().animate_bool(resp.id, *on);
    let col = Color32::from_white_alpha(30).lerp_to_gamma(GOLD, t);
    p.rect_filled(sw, 14.0, col);
    p.circle_filled(pos2(sw.left() + 14.0 + t * 20.0, sw.center().y), 11.0, Color32::WHITE);
    resp.clicked()
}
/// A labelled slider with its value on the right.
fn slider_row(ui: &mut Ui, label: &str, v: &mut f32, lo: f32, hi: f32, fmt: impl Fn(f32) -> String, w: f32) -> bool {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(17.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(fmt(*v)).font(bold(17.0)).color(GOLD));
        });
    });
    ui.spacing_mut().slider_width = w;
    ui.add(egui::Slider::new(v, lo..=hi).show_value(false)).changed()
}

// ---------- small building blocks ----------
fn shadow_text(p: &egui::Painter, pos: Pos2, al: Align2, s: &str, f: FontId, c: Color32) {
    p.text(pos + vec2(0.0, 2.5), al, s, f.clone(), Color32::from_black_alpha((150.0 * (c.a() as f32 / 255.0)) as u8));
    p.text(pos, al, s, f, c);
}
fn vgrad(p: &egui::Painter, r: Rect, top: u8, bottom: u8) {
    let mut m = egui::Mesh::default();
    let (a, b) = (Color32::from_black_alpha(top), Color32::from_black_alpha(bottom));
    m.colored_vertex(r.left_top(), a);
    m.colored_vertex(r.right_top(), a);
    m.colored_vertex(r.right_bottom(), b);
    m.colored_vertex(r.left_bottom(), b);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(egui::Shape::mesh(m));
}
fn panel() -> egui::Frame {
    egui::Frame::NONE.fill(PANEL).corner_radius(CornerRadius::same(20)).inner_margin(egui::Margin::same(16)).stroke(Stroke::new(1.0, Color32::from_white_alpha(26)))
}
fn big(ui: &mut Ui, text: &str, primary: bool, width: f32) -> egui::Response {
    let rt = RichText::new(text).font(anton(21.0)).color(if primary { INK } else { Color32::WHITE });
    let r = ui.add(egui::Button::new(rt).fill(if primary { GOLD } else { Color32::from_white_alpha(22) }).corner_radius(CornerRadius::same(14)).min_size(vec2(width, 52.0)));
    if r.clicked() {
        audio::ui(if primary { Cue::TapBig } else { Cue::Tap });
    }
    r
}
fn small_btn(ui: &mut Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).size(15.0)).fill(Color32::from_white_alpha(18)).corner_radius(CornerRadius::same(10)))
}
fn seg(ui: &mut Ui, text: &str, sel: bool, locked: bool, w: f32) -> egui::Response {
    let label = if locked && !sel { format!("{LOCK} {text}") } else { text.to_string() };
    let rt = RichText::new(label).size(15.0).color(if sel { INK } else if locked { Color32::from_white_alpha(110) } else { Color32::WHITE });
    let r = ui.add(egui::Button::new(rt).fill(if sel { Color32::from_rgb(0xff, 0xe0, 0x8a) } else { Color32::from_white_alpha(16) }).corner_radius(CornerRadius::same(10)).min_size(vec2(w, 36.0)));
    if r.clicked() {
        audio::ui(if locked && !sel { Cue::Denied } else { Cue::Tick });
    }
    r
}
/// A card-style button with a title and a line under it.
fn card_btn(ui: &mut Ui, title: &str, sub: &str, w: f32, accent: Color32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 64.0), Sense::click());
    let p = ui.painter();
    let fill = if resp.hovered() { Color32::from_rgba_premultiplied(44, 62, 50, 240) } else { CARD };
    p.rect_filled(r, 14.0, fill);
    p.rect_filled(Rect::from_min_size(r.min + vec2(0.0, 12.0), vec2(4.0, r.height() - 24.0)), 2.0, accent);
    p.text(r.left_top() + vec2(16.0, 12.0), Align2::LEFT_TOP, title, anton(20.0), Color32::WHITE);
    p.text(r.left_top() + vec2(16.0, 40.0), Align2::LEFT_TOP, sub, FontId::proportional(13.0), MUTED);
    p.text(r.right_center() - vec2(16.0, 0.0), Align2::RIGHT_CENTER, "›", FontId::proportional(26.0), MUTED);
    resp
}
fn heading(ui: &mut Ui, t: &str) {
    ui.label(RichText::new(t).font(anton(28.0)).color(GOLD));
}
fn label_caps(ui: &mut Ui, t: &str) {
    ui.label(RichText::new(t.to_uppercase()).size(12.0).color(MUTED).font(bold(16.0)));
}
fn swatch(ui: &mut Ui, c: u32, sel: bool, locked: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::click());
    let p = ui.painter();
    let col = Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
    p.circle_filled(r.center(), 15.0, if locked && !sel { col.gamma_multiply(0.35) } else { col });
    if sel {
        p.circle_stroke(r.center(), 18.0, Stroke::new(2.5, Color32::WHITE));
    }
    if locked && !sel {
        p.text(r.center(), Align2::CENTER_CENTER, LOCK, FontId::proportional(13.0), Color32::WHITE);
    }
    if resp.clicked() {
        audio::ui(if locked && !sel { Cue::Denied } else { Cue::Tick });
    }
    resp
}

/// The XP card on the results screens.
fn xp_box(ui: &mut Ui, x: &XpResult, w: f32) {
    egui::Frame::NONE.fill(Color32::from_white_alpha(10)).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
        ui.set_width(w - 24.0);
        let up = x.after.lv > x.before.lv;
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("+{} XP", x.gain)).font(anton(22.0)).color(GOLD));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(if up { format!("Level up! Level {}", x.after.lv) } else { format!("Level {}", x.after.lv) }).color(if up { GOOD } else { Color32::WHITE }).font(bold(16.0)));
            });
        });
        let (r, _) = ui.allocate_exact_size(vec2(w - 24.0, 8.0), Sense::hover());
        ui.painter().rect_filled(r, 4.0, Color32::from_white_alpha(25));
        let f = if x.after.need > 0 { x.after.into as f32 / x.after.need as f32 } else { 1.0 };
        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * f, r.height())), 4.0, GOLD);
        if !x.parts.is_empty() {
            ui.label(RichText::new(x.parts.join(" · ")).size(13.0).color(MUTED));
        }
        if !x.unlocked.is_empty() {
            label_caps(ui, "Unlocked");
            ui.horizontal_wrapped(|ui| {
                for u in &x.unlocked {
                    egui::Frame::NONE.fill(Color32::from_rgba_premultiplied(60, 50, 10, 220)).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
                        // whole chips go to the next line: a chip that wraps itself ends up a letter wide
                        ui.add(egui::Label::new(RichText::new(format!("{LOCK_OPEN} {u}")).size(13.0).color(Color32::WHITE)).wrap_mode(egui::TextWrapMode::Extend));
                    });
                }
            });
        }
    });
}

/// Who you are, as the chip and the clubhouse card show it: name, a line under it, and whether there's anyone.
fn who_am_i(app: &FlunkiApp) -> (String, bool) {
    if app.save.locked() {
        ("Guest".into(), false)
    } else {
        (app.save.profile.name.clone(), true)
    }
}
/// A ring round the avatar: the track, and how far into this level you are, clockwise from the top.
fn xp_ring(p: &egui::Painter, c: Pos2, r: f32, width: f32, f: f32) {
    p.circle_stroke(c, r, Stroke::new(width, Color32::from_white_alpha(28)));
    if f > 0.005 {
        let n = (64.0 * f).ceil().max(2.0) as usize;
        let pts: Vec<Pos2> = (0..=n).map(|k| {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * f * k as f32 / n as f32;
            c + vec2(a.cos(), a.sin()) * r
        }).collect();
        p.add(egui::Shape::line(pts, Stroke::new(width, GOLD)));
    }
}
/// Someone's profile picture as a texture, made from its PNG the first time it's drawn.
pub(crate) fn pic_tex(pics: &mut std::collections::HashMap<String, crate::social::Pic>, ctx: &egui::Context, code: &str) -> Option<egui::TextureId> {
    let p = pics.get_mut(code)?;
    if p.tex.is_none() {
        if p.png.is_empty() {
            return None;
        }
        let Some((w, h, px)) = crate::model::decode_png(&p.png) else {
            p.png.clear();
            return None;
        };
        let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
        p.tex = Some(ctx.load_texture(format!("pic-{code}-{}", p.rev), img, egui::TextureOptions::LINEAR));
    }
    p.tex.as_ref().map(|t| t.id())
}
/// A picture in a circle.
fn pic_circle(p: &egui::Painter, c: Pos2, r: f32, tex: egui::TextureId) {
    let mut m = egui::Mesh::with_texture(tex);
    let n = 40;
    m.vertices.push(egui::epaint::Vertex { pos: c, uv: pos2(0.5, 0.5), color: Color32::WHITE });
    for k in 0..=n {
        let a = std::f32::consts::TAU * k as f32 / n as f32;
        let d = vec2(a.cos(), a.sin());
        m.vertices.push(egui::epaint::Vertex { pos: c + d * r, uv: pos2(0.5 + 0.5 * d.x, 0.5 + 0.5 * d.y), color: Color32::WHITE });
    }
    for k in 0..n as u32 {
        m.add_triangle(0, 1 + k, 2 + k);
    }
    p.add(egui::Shape::mesh(m));
}
/// Someone's picture in a circle, or the first letter of their name on a plain disc.
fn face(p: &egui::Painter, pics: &mut std::collections::HashMap<String, crate::social::Pic>, code: &str, name: &str, c: Pos2, r: f32) {
    if let Some(t) = pic_tex(pics, p.ctx(), code) {
        pic_circle(p, c, r, t);
        return;
    }
    p.circle_filled(c, r, Color32::from_white_alpha(30));
    let initial: String = name.chars().next().map_or("?".into(), |c| c.to_uppercase().collect());
    p.text(c + vec2(0.0, 1.0), Align2::CENTER_CENTER, initial, bold(r.round().max(10.0)), Color32::WHITE);
}
/// Your picture, or your shirt's colour with your initial, or an empty seat for a guest.
fn avatar(p: &egui::Painter, c: Pos2, r: f32, app: &mut FlunkiApp, someone: bool) {
    let me = app.social.code.clone();
    if let Some(t) = pic_tex(&mut app.social.pics, p.ctx(), &me).filter(|_| someone) {
        pic_circle(p, c, r, t);
        return;
    }
    if someone {
        let col = save::SWATCHES[app.save.profile.color.min(save::SWATCHES.len() - 1)];
        p.circle_filled(c, r, hex_col(col));
        p.circle_filled(c + vec2(0.0, -r * 0.35), r * 0.9, Color32::from_white_alpha(18));
        let initial: String = app.save.profile.name.chars().next().map_or("?".into(), |c| c.to_uppercase().collect());
        p.text(c + vec2(0.0, 1.0), Align2::CENTER_CENTER, initial, anton(r * 1.05), INK);
    } else {
        p.circle_filled(c, r, Color32::from_white_alpha(22));
        p.text(c, Align2::CENTER_CENTER, USER, FontId::proportional((r * 1.05).round()), MUTED);
    }
}
/// Soft gold light behind something: rings fading out.
fn glow(p: &egui::Painter, c: Pos2, r: f32, a: u8) {
    for k in 0..8 {
        let t = k as f32 / 8.0;
        p.circle_filled(c, r * (1.0 - t * 0.6), Color32::from_rgba_unmultiplied(0xf2, 0xb6, 0x32, (a as f32 * (0.12 + t * 0.1)) as u8));
    }
}
fn hex_col(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Top right on the main menu: your avatar in its XP ring, your name and level. Takes you to the clubhouse, where all of that lives.
fn level_chip(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let lv = save::level_of(app.save.xp);
    let (name, someone) = who_am_i(app);
    let f = if lv.need > 0 { lv.into as f32 / lv.need as f32 } else { 1.0 };
    let name_f = bold(16.0);
    let name_g = ctx.fonts_mut(|fo| fo.layout_no_wrap(name.clone(), name_f.clone(), Color32::WHITE));
    let sub = if !(someone || !save::needs_login()) {
        format!("{SIGN_IN}  LOG IN")
    } else if app.social.ready && app.save.online() {
        format!("LEVEL {}  ·  {COIN} {}", lv.lv, app.save.coins)
    } else {
        format!("LEVEL {}", lv.lv)
    };
    let sub_g = ctx.fonts_mut(|fo| fo.layout_no_wrap(sub.clone(), bold(12.0), GOLD));
    let w = (52.0 + name_g.size().x.max(sub_g.size().x) + 18.0).clamp(120.0, 230.0);
    egui::Area::new(egui::Id::new("lvchip")).fixed_pos(pos2(sr.right() - 12.0 - w, sr.top() + 12.0)).show(ctx, |ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(w, 46.0), Sense::click());
        let p = ui.painter();
        let hot = resp.hovered();
        p.rect_filled(r, 23.0, PANEL);
        p.rect_stroke(r, 23.0, Stroke::new(1.0, if someone { Color32::from_rgba_unmultiplied(0xf2, 0xb6, 0x32, if hot { 150 } else { 90 }) } else { Color32::from_white_alpha(if hot { 70 } else { 40 }) }), StrokeKind::Inside);
        let c = r.left_center() + vec2(23.0, 0.0);
        if someone {
            glow(p, c, 26.0, if hot { 46 } else { 30 });
        }
        avatar(p, c, 14.5, app, someone);
        xp_ring(p, c, 18.5, 2.5, if someone || !save::needs_login() { f } else { 0.0 });
        let tx = r.left() + 50.0;
        // clipped to the chip, should a name be long
        let pc = p.with_clip_rect(r.shrink2(vec2(10.0, 0.0)));
        pc.galley(pos2(tx, r.top() + 7.0), name_g, Color32::WHITE);
        pc.galley(pos2(tx, r.top() + 27.0), sub_g, GOLD);
        if resp.clicked() {
            app.audio.unlock();
            app.view = View::Club;
        }
    });
}

/// Your card in the clubhouse: avatar in its ring, name, account, level and XP. Tap to dress up.
fn profile_card(app: &mut FlunkiApp, ui: &mut Ui, w: f32) -> egui::Response {
    let lv = save::level_of(app.save.xp);
    let (name, someone) = who_am_i(app);
    let locked = app.save.locked();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 104.0), Sense::click());
    let hot = resp.hovered();
    let p = ui.painter();
    p.rect_filled(r, 16.0, if hot { Color32::from_white_alpha(20) } else { CARD });
    p.rect_stroke(r, 16.0, Stroke::new(1.0, if someone { Color32::from_rgba_unmultiplied(0xf2, 0xb6, 0x32, if hot { 120 } else { 60 }) } else { Color32::from_white_alpha(30) }), StrokeKind::Inside);
    let c = r.left_center() + vec2(52.0, -6.0);
    if someone {
        glow(p, c, 50.0, if hot { 44 } else { 32 });
    }
    avatar(p, c, 28.0, app, someone);
    let f = if lv.need > 0 { lv.into as f32 / lv.need as f32 } else { 1.0 };
    xp_ring(p, c, 35.0, 4.0, if someone || !save::needs_login() { f } else { 0.0 });
    // the level, on a badge under the avatar
    let g = p.layout_no_wrap(format!("LV {}", lv.lv), anton(13.5), INK);
    let badge = Rect::from_center_size(c + vec2(0.0, 37.0), g.size() + vec2(16.0, 4.0));
    p.rect_filled(badge, badge.height() / 2.0, GOLD);
    p.rect_stroke(badge, badge.height() / 2.0, Stroke::new(2.0, CARD), StrokeKind::Outside);
    p.galley(badge.center() - g.size() / 2.0, g, INK);
    let tx = r.left() + 106.0;
    let hint = if locked { format!("{SIGN_IN} LOG IN") } else { format!("{TSHIRT} CUSTOMIZE") };
    let hg = p.layout_no_wrap(hint, bold(12.0), GOLD);
    let hx = r.right() - 14.0 - hg.size().x;
    p.galley(pos2(hx, r.top() + 14.0), hg, GOLD);
    // clipped short of the hint, should a name be long
    let pc = p.with_clip_rect(Rect::from_min_max(r.min, pos2(hx - 8.0, r.bottom())));
    pc.text(pos2(tx, r.top() + 11.0), Align2::LEFT_TOP, &name, anton(24.0), Color32::WHITE);
    let (status, col) = if app.save.logged_in() && !locked {
        (format!("{CHECK}  Logged in as {}", app.save.user), GOOD)
    } else if locked {
        (format!("{LOCK}  Guest: nothing is kept"), WARN)
    } else {
        ("This device's player".to_string(), MUTED)
    };
    let pc = p.with_clip_rect(r.shrink(8.0));
    pc.text(pos2(tx, r.top() + 45.0), Align2::LEFT_TOP, status, FontId::proportional(14.0), col);
    let bar = Rect::from_min_size(pos2(tx, r.top() + 70.0), vec2(r.right() - tx - 16.0, 8.0));
    p.rect_filled(bar, 4.0, Color32::from_white_alpha(25));
    p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * f, 8.0)), 4.0, GOLD);
    pc.text(pos2(tx, bar.bottom() + 5.0), Align2::LEFT_TOP, format!("{} / {} XP to level {}", lv.into, lv.need, lv.lv + 1), FontId::proportional(12.0), MUTED);
    resp
}

// ---------- the whole UI ----------
thread_local! {
    /// the safe rect and the full screen, for placing windows
    static UR: std::cell::Cell<(Rect, Rect)> = const { std::cell::Cell::new((Rect::NOTHING, Rect::NOTHING)) };
    /// where text fields are, so a tap can open the phone's keyboard straight away
    pub static TEXT_RECTS: std::cell::RefCell<Vec<Rect>> = const { std::cell::RefCell::new(Vec::new()) };
    /// where the switches that turn notifications on are, so a tap can ask the browser straight away
    pub static NOTIFY_RECTS: std::cell::RefCell<Vec<Rect>> = const { std::cell::RefCell::new(Vec::new()) };
    /// where the button that picks a profile picture is, so a tap can open the browser's file picker
    pub static PIC_RECTS: std::cell::RefCell<Vec<Rect>> = const { std::cell::RefCell::new(Vec::new()) };
}
/// The point of the safe rect a window is pinned to.
fn anc(al: Align2, off: egui::Vec2) -> Pos2 {
    let r = UR.with(|u| u.get().0);
    let x = match al.x() {
        Align::Min => r.left(),
        Align::Center => r.center().x,
        Align::Max => r.right(),
    };
    let y = match al.y() {
        Align::Min => r.top(),
        Align::Center => r.center().y,
        Align::Max => r.bottom(),
    };
    pos2(x, y) + off
}
fn full_rect() -> Rect {
    UR.with(|u| u.get().1)
}
/// A field being typed in with the phone's keyboard (Android): what it has, and where it is.
#[cfg(target_os = "android")]
struct Typing {
    field: String,
    text: String,
    /// 0 typing, 1 finished, 2 finished with the keyboard's enter, 3 a chat message sent with it (still typing)
    end: u8,
    /// what the egui field has been given
    given: String,
    /// the field, in its own layer: the screen moves up to it, the field stays where it is there
    rect: Rect,
    /// drawn this frame: a field that's gone (its sheet closed, the screen changed) is done with
    seen: bool,
    t0: f64,
}
#[cfg(target_os = "android")]
thread_local! {
    static TYPING: std::cell::RefCell<Option<Typing>> = const { std::cell::RefCell::new(None) };
    /// how far everything is moved up, so the field is above the keyboard
    static SHIFT: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    /// a button that goes with the field (its SEND) was tapped this frame: that tap doesn't end the typing
    static KEEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
thread_local! {
    /// a field finished with enter this frame (Android), for `submitted`
    static ENTERED: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}
/// Typing with the phone's keyboard: keys it sends as key presses go back to the field (see `MainActivity.textKey`).
#[cfg(target_os = "android")]
pub(crate) fn typing() -> bool {
    TYPING.with(|t| t.borrow().as_ref().is_some_and(|t| t.end == 0))
}
/// The field was finished with enter: a computer's enter key, or the phone keyboard's send/done.
fn submitted(ui: &Ui, r: &egui::Response, name: &str) -> bool {
    (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) || ENTERED.with(|e| e.borrow().as_deref() == Some(name))
}
/// Where a rect of a window is on the screen: everything moves up while typing on a phone.
pub(crate) fn on_screen(r: Rect) -> Rect {
    #[cfg(target_os = "android")]
    return r.translate(vec2(0.0, -SHIFT.with(|s| s.get())));
    #[cfg(not(target_os = "android"))]
    r
}
/// A tap on what goes with the field being typed in (a chat's SEND): the phone's keyboard stays up, and with
/// `sent` the field starts again empty.
fn keep_typing(sent: bool) {
    #[cfg(target_os = "android")]
    if typing() {
        KEEP.with(|k| k.set(true));
        if sent {
            crate::android::text_clear();
            TYPING.with(|t| {
                if let Some(ty) = t.borrow_mut().as_mut() {
                    ty.text.clear();
                    ty.given.clear();
                }
            });
        }
    }
    let _ = sent;
}

/// `name` keeps the field's identity, which the phone's keyboard (`Typing`) comes back to.
fn text_field(ui: &mut Ui, name: &str, te: egui::TextEdit) -> egui::Response {
    let id = egui::Id::new(("textfield", name));
    // what the phone's keyboard typed, to give the field; and whether it's still being typed in
    #[cfg(target_os = "android")]
    let (typed, mine) = TYPING.with(|t| {
        let mut t = t.borrow_mut();
        let Some(ty) = t.as_mut().filter(|t| t.field == name) else { return (None, false) };
        let fresh = (ty.text != ty.given).then(|| ty.text.clone());
        ty.given = ty.text.clone();
        ty.seen = true;
        match ty.end {
            0 => (fresh, true),
            3 => {
                // a chat message, sent with the keyboard: it goes (`submitted`), the field starts again
                ENTERED.with(|e| *e.borrow_mut() = Some(name.to_string()));
                ty.end = 0;
                ty.text.clear();
                ty.given.clear();
                (fresh, true)
            }
            end => {
                if end == 2 {
                    ENTERED.with(|e| *e.borrow_mut() = Some(name.to_string()));
                }
                *t = None;
                (fresh, false)
            }
        }
    });
    #[cfg(target_os = "android")]
    if mine || typed.is_some() {
        ui.memory_mut(|m| m.request_focus(id));
    }
    #[cfg(target_os = "android")]
    if let Some(t) = typed.as_ref() {
        // as if selected all and typed it, so limits and `changed()` work as ever
        let key = |k| egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
        ui.input_mut(|i| {
            i.events.push(key(egui::Key::A));
            if t.is_empty() {
                i.events.push(egui::Event::Key { key: egui::Key::Backspace, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
            } else {
                i.events.push(egui::Event::Text(t.clone()));
            }
        });
    }
    let out = te.id(id).show(ui);
    let r = out.response.response;
    TEXT_RECTS.with(|t| t.borrow_mut().push(r.rect));
    #[cfg(target_os = "android")]
    {
        // a phone's keyboard belongs to the system: it types into MainActivity's field, and the game shows
        // that here, in the field itself (focused, so it has its caret), with the screen moved up to it
        let tapped = r.clicked() || r.long_touched() || (r.drag_stopped() && ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| r.rect.expand(6.0).contains(p)));
        if mine {
            TYPING.with(|t| {
                if let Some(ty) = t.borrow_mut().as_mut() {
                    ty.rect = r.rect;
                }
            });
        } else if tapped {
            // any tap that ends on the field opens the keyboard: a finger that moved a little (egui calls that
            // a drag) or stayed down a while (not a click either). From another field it goes straight over
            let password = name.contains("pass");
            // a password field shows dots: it starts again empty
            let current = if password { String::new() } else { out.galley.text().to_string() };
            crate::android::text_start(name, &current);
            let t0 = ui.input(|i| i.time);
            // a password's old dots go at once (the first frame gives the field its empty text)
            let given = if password { "\u{0}".to_string() } else { current.clone() };
            TYPING.with(|t| *t.borrow_mut() = Some(Typing { field: name.into(), text: current, end: 0, given, rect: r.rect, seen: true, t0 }));
            r.request_focus();
        } else if typed.is_some() {
            r.surrender_focus();
        }
        // focused, egui would ask for the keyboard itself (egui-winit's `set_ime_allowed`), which on Android
        // takes it from MainActivity's field and then hides it: never
        ui.ctx().output_mut(|o| o.ime = None);
    }
    #[cfg(not(target_os = "android"))]
    let _ = &out.galley;
    r
}

/// Typing on a phone, first thing in a frame: what the keyboard has typed so far, and everything moved up
/// (all but the 3D picture and what's drawn straight on it) until the field is just above the keyboard.
#[cfg(target_os = "android")]
fn typing_sync(ctx: &egui::Context, sr: Rect) {
    let st = crate::android::text_state();
    let now = ctx.input(|i| i.time);
    let rect = TYPING.with(|t| {
        let mut t = t.borrow_mut();
        let ty = t.as_mut()?;
        if !ty.seen && now - ty.t0 > 0.2 {
            // its field went away: done with it
            crate::android::text_end();
            *t = None;
            return None;
        }
        ty.seen = false;
        match st {
            Some((f, text, _, end)) if f == ty.field => {
                ty.text = text;
                // a sent message waits for its field to take it
                if ty.end != 3 {
                    ty.end = end;
                }
            }
            // the keyboard's field is gone (or another one): finished, keeping what's there
            _ if now - ty.t0 > 0.5 => ty.end = ty.end.max(1),
            _ => {}
        }
        (ty.end != 1 && ty.end != 2).then_some(ty.rect)
    });
    let full = full_rect();
    let target = rect.map_or(0.0, |r| {
        // the keyboard's top (Android 11 and up says how tall it is; before that, a guess)
        let ime = crate::android::ime_height().map_or(full.height() * 0.42, |h| h / ctx.pixels_per_point());
        (r.bottom() + 14.0 - (full.bottom() - ime)).clamp(0.0, (r.top() - sr.top() - 8.0).max(0.0))
    });
    let dy = ctx.animate_value_with_time(egui::Id::new("typing_shift"), target, 0.18).round();
    if dy != SHIFT.with(|s| s.replace(dy)) || dy != 0.0 {
        let tr = egui::emath::TSTransform::from_translation(vec2(0.0, -dy));
        let layers: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().collect());
        for l in layers.into_iter().filter(|l| l.order != egui::Order::Background) {
            ctx.set_transform_layer(l, tr);
        }
    }
    if rect.is_some() || dy != 0.0 {
        ctx.request_repaint();
    }
}
/// Typing on a phone, last thing in a frame: a tap anywhere but the field (and what goes with it) is done.
/// The tap itself still counts, so a button tapped from the keyboard works at once.
#[cfg(target_os = "android")]
fn typing_after(ctx: &egui::Context) {
    let keep = KEEP.with(|k| k.replace(false));
    let Some(rect) = TYPING.with(|t| t.borrow().as_ref().filter(|t| t.end == 0).map(|t| t.rect)) else { return };
    let at = ctx.input(|i| if i.pointer.any_released() { i.pointer.interact_pos() } else { None });
    let on_screen = rect.translate(vec2(0.0, -SHIFT.with(|s| s.get()))).expand(8.0);
    if at.is_some_and(|p| !on_screen.contains(p)) && !keep {
        audio::ui(Cue::Tick);
        crate::android::text_end();
    }
}

pub fn draw(app: &mut FlunkiApp, ctx: &egui::Context, p: &egui::Painter, sr: Rect, full: Rect) {
    UR.with(|u| u.set((sr, full)));
    TEXT_RECTS.with(|t| t.borrow_mut().clear());
    NOTIFY_RECTS.with(|t| t.borrow_mut().clear());
    PIC_RECTS.with(|t| t.borrow_mut().clear());
    ENTERED.with(|e| *e.borrow_mut() = None);
    #[cfg(target_os = "android")]
    typing_sync(ctx, sr);
    invite_prompt(app, ctx);
    match app.screen {
        Screen::Home => {
            if app.view == View::Menu {
                main_menu(app, ctx, p, sr)
            } else {
                clubhouse(app, ctx, p, sr)
            }
        }
        Screen::Play => play_panel(app, ctx, p, sr),
        Screen::Playing => hud(app, ctx, p, sr),
        // a sheet opened from these (settings, stats) takes their place, rather than sharing the screen
        Screen::Paused => {
            hud(app, ctx, p, sr);
            if app.sheet == Sheet::None {
                pause(app, ctx, p, sr);
            }
        }
        Screen::Over => {
            hud(app, ctx, p, sr);
            if app.sheet == Sheet::None {
                over(app, ctx, p, sr);
            }
        }
        Screen::TrainOver => {
            if app.sheet == Sheet::None {
                train_over(app, ctx, p, sr);
            }
        }
    }
    if app.sheet != Sheet::None {
        p.rect_filled(full, 0.0, Color32::from_black_alpha(if app.sheet == Sheet::Profile { 30 } else { 110 }));
        match app.sheet {
            Sheet::Profile => profile_sheet(app, ctx, sr),
            Sheet::Stats => stats_sheet(app, ctx, sr),
            Sheet::Progress => progress_sheet(app, ctx, sr),
            Sheet::Train => train_sheet(app, ctx, sr),
            Sheet::Settings => settings_sheet(app, ctx, sr),
            Sheet::Friends => friends_sheet(app, ctx, sr),
            Sheet::Account => account_sheet(app, ctx, sr),
            Sheet::Bug => bug_sheet(app, ctx, sr),
            Sheet::Shop => shop::shop(app, ctx, sr),
            Sheet::Board => board_sheet(app, ctx, sr),
            Sheet::None => {}
        }
    }
    patch_notes(app, ctx, sr);
    rewards(app, ctx, sr);
    if let Some((t, life)) = &app.lock_note {
        let gal = p.layout_no_wrap(t.clone(), FontId::proportional(15.0), Color32::WHITE);
        let r = Rect::from_center_size(pos2(sr.center().x, sr.top() + 70.0), gal.size() + vec2(24.0, 14.0));
        let a = (life / 0.3).min(1.0);
        ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("locknote"))).rect_filled(r, 12.0, fade(Color32::from_rgb(0x3a, 0x2a, 0x0a), a));
        ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("locknote"))).galley(r.min + vec2(12.0, 7.0), gal, Color32::WHITE);
    }
    news_card(app, ctx, sr);
    #[cfg(target_os = "android")]
    typing_after(ctx);
}

/// News from the FlunkCie that came while the game is on screen: a card at the top for a few seconds,
/// gone sooner with a tap.
fn news_card(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let Some((title, text, life)) = app.news.clone() else { return };
    let w = (sr.width() - 32.0).min(440.0);
    let a = (life / 0.3).min(1.0);
    let resp = egui::Area::new(egui::Id::new("news")).order(egui::Order::Tooltip).pivot(Align2::CENTER_TOP).fixed_pos(pos2(sr.center().x, sr.top() + 64.0)).show(ctx, |ui| {
        ui.set_opacity(a);
        egui::Frame::NONE.fill(Color32::from_rgb(0x3a, 0x2a, 0x0a)).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
            ui.set_width(w - 24.0);
            if !title.is_empty() {
                ui.label(RichText::new(format!("{BELL} {title}")).font(bold(16.0)).color(GOLD));
            }
            if !text.is_empty() {
                ui.label(RichText::new(text).color(Color32::WHITE).size(14.0));
            }
        });
    });
    if resp.response.interact(Sense::click()).clicked() {
        app.news = None;
    }
}

/// The brand pill in the top-left corner, as in the JavaScript version.
/// The FlunkCie's site, where the game comes from.
pub const FLUNKCIE_URL: &str = "https://flunkcie.nl";

/// Open the FlunkCie's site in the browser.
pub fn open_flunkcie(ctx: &egui::Context) {
    audio::ui(Cue::Tap);
    #[cfg(target_os = "android")]
    {
        let _ = ctx;
        crate::android::open_url(FLUNKCIE_URL);
    }
    #[cfg(not(target_os = "android"))]
    ctx.open_url(egui::OpenUrl::new_tab(FLUNKCIE_URL));
}

/// The top left: the game's name (by the FlunkCie, a tap to their site) or, with `back`, a way back.
fn brand_pill(ctx: &egui::Context, sr: Rect, text: &str, back: bool) -> bool {
    let mut clicked = false;
    egui::Area::new(egui::Id::new("brand")).fixed_pos(sr.min + vec2(12.0, 12.0)).show(ctx, |ui| {
        let gal = ui.painter().layout_no_wrap(text.into(), anton(19.0), GOLD);
        let by = (!back).then(|| ui.painter().layout_no_wrap("by FlunkCie".into(), bold(11.0), Color32::from_white_alpha(200)));
        let w = gal.size().x.max(by.as_ref().map_or(0.0, |b| b.size().x)) + 62.0;
        let (r, resp) = ui.allocate_exact_size(vec2(w, if by.is_some() { 48.0 } else { 42.0 }), Sense::click());
        let p = ui.painter();
        p.rect_filled(r, 21.0, PANEL);
        p.rect_stroke(r, 21.0, Stroke::new(1.0, Color32::from_white_alpha(30)), StrokeKind::Inside);
        let c = r.left_center() + vec2(21.0, 0.0);
        if back {
            p.text(c, Align2::CENTER_CENTER, ARROW_LEFT, FontId::proportional(20.0), Color32::WHITE);
        } else {
            p.circle_stroke(c, 13.0, Stroke::new(1.5, GOLD));
            p.text(c, Align2::CENTER_CENTER, "FB", anton(12.0), GOLD);
        }
        if let Some(by) = by {
            let top = r.center().y - (gal.size().y + by.size().y - 4.0) / 2.0;
            let gh = gal.size().y;
            p.galley(pos2(r.left() + 44.0, top), gal, GOLD);
            let at = pos2(r.left() + 45.0, top + gh - 4.0);
            let line = Rect::from_min_size(at, by.size());
            p.galley(at, by, Color32::from_white_alpha(200));
            if resp.hovered() {
                p.line_segment([line.left_bottom(), line.right_bottom()], Stroke::new(1.0, Color32::from_white_alpha(140)));
            }
            if resp.clicked() {
                open_flunkcie(ui.ctx());
            }
            return;
        }
        p.galley(pos2(r.left() + 44.0, r.center().y - gal.size().y / 2.0), gal, GOLD);
        clicked = resp.clicked();
        if clicked {
            audio::ui(Cue::Back);
        }
    });
    clicked
}
/// A wide row inside the menu panel: icon, title, a line under it.
fn row_btn(ui: &mut Ui, icon: &str, title: &str, sub: &str, w: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(w, 58.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(r, 12.0, if resp.hovered() { Color32::from_white_alpha(18) } else { Color32::from_white_alpha(9) });
    p.rect_stroke(r, 12.0, Stroke::new(1.0, Color32::from_white_alpha(22)), StrokeKind::Inside);
    p.text(r.left_center() + vec2(22.0, 0.0), Align2::CENTER_CENTER, icon, FontId::proportional(20.0), Color32::WHITE);
    if sub.is_empty() {
        p.text(r.left_center() + vec2(44.0, 0.0), Align2::LEFT_CENTER, title, anton(17.0), Color32::WHITE);
    } else {
        p.text(r.left_top() + vec2(44.0, 11.0), Align2::LEFT_TOP, title, anton(17.0), Color32::WHITE);
        p.text(r.left_top() + vec2(44.0, 34.0), Align2::LEFT_TOP, sub, FontId::proportional(12.0), MUTED);
    }
    resp
}

/// The sweep to the main menu's next arena: the new place slides in over the old across a slanted seam
/// (drawn in `gfx`'s final pass), and a broadcast's bars ride the seam: a broad gold one, a white one
/// after it, a thin gold line before, and a soft shadow on the new side.
fn menu_whip(app: &FlunkiApp, p: &egui::Painter) {
    let full = full_rect();
    let Some((at, lean)) = app.seam(full.width(), full.height()) else { return };
    // the seam, in points: x at the top and at the bottom
    let x = |y_frac: f32| full.left() + (at - lean * (y_frac - 0.5)) * full.width();
    let band = |off: f32, w: f32, col: Color32| {
        let (t, b) = (full.top() - 2.0, full.bottom() + 2.0);
        let (xt, xb) = (x(0.0) + off, x(1.0) + off);
        p.add(egui::Shape::convex_polygon(vec![pos2(xt - w, t), pos2(xt, t), pos2(xb, b), pos2(xb - w, b)], col, Stroke::NONE));
    };
    // a shadow falling on the new picture, the bars, a line out in front on the old
    for k in 0..6 {
        band(-20.0 - k as f32 * 10.0, 10.0, Color32::from_black_alpha(36 - k * 6));
    }
    band(0.0, 22.0, GOLD);
    band(-22.0, 7.0, Color32::WHITE);
    band(10.0, 3.0, fade(GOLD, 0.85));
    p.ctx().request_repaint();
}

/// The arena that's just come up behind the main menu, as a broadcast's lower third: a gold tag and a dark
/// bar with the name, sliding in on the slant from the left and back out.
fn menu_place(app: &FlunkiApp, p: &egui::Painter, sr: Rect) {
    let Some(age) = app.menu_place_age() else { return };
    let out = ((age - 1.7) / 0.3).clamp(0.0, 1.0);
    if out >= 1.0 {
        return;
    }
    let ein = 1.0 - (1.0 - (age / 0.35).clamp(0.0, 1.0)).powi(3);
    let ein2 = 1.0 - (1.0 - ((age - 0.08) / 0.35).clamp(0.0, 1.0)).powi(3);
    let name = app.menu_arena.name().to_uppercase();
    let nf = anton(28.0);
    let nw = p.layout_no_wrap(name.clone(), nf.clone(), Color32::WHITE).size().x + 40.0;
    let y = sr.top() + 128.0;
    let x0 = sr.left() + 12.0;
    let bar = |x: f32, top: f32, w: f32, h: f32, col: Color32| {
        let lean = h * 0.35;
        p.add(egui::Shape::convex_polygon(vec![pos2(x + lean, top), pos2(x + w + lean, top), pos2(x + w, top + h), pos2(x, top + h)], col, Stroke::NONE));
    };
    let slide = |k: f32, w: f32| -(w + 40.0) * (1.0 - k) - (w + 40.0) * out;
    let tag = 150.0;
    bar(x0 + slide(ein, tag), y, tag, 24.0, GOLD);
    p.text(pos2(x0 + slide(ein, tag) + 14.0, y + 12.0), Align2::LEFT_CENTER, "NOW PLAYING AT", bold(13.0), INK);
    let nx = x0 + slide(ein2, nw);
    bar(nx, y + 24.0, nw, 44.0, Color32::from_rgba_unmultiplied(0x0f, 0x2a, 0x1c, 235));
    bar(nx, y + 66.0, nw * 0.6, 4.0, GOLD);
    let pc = p.with_clip_rect(Rect::from_min_max(pos2(sr.left(), y), pos2(sr.right(), y + 72.0)));
    pc.text(pos2(nx + 16.0, y + 46.0), Align2::LEFT_CENTER, name, nf, Color32::WHITE);
}

fn main_menu(app: &mut FlunkiApp, ctx: &egui::Context, p: &egui::Painter, sr: Rect) {
    menu_whip(app, p);
    menu_place(app, p, sr);
    let w = sr.width();
    vgrad(p, Rect::from_min_max(pos2(full_rect().left(), sr.bottom() - sr.height() * 0.42), full_rect().max), 0, 150);
    brand_pill(ctx, sr, "FLUNKIEBAL", false);
    if app.sheet != Sheet::None {
        return;
    }
    level_chip(app, ctx, sr);
    flash_ad(app, ctx, sr);
    let bw = (w - 24.0).min(440.0);
    let name = app.save.profile.name.clone();
    egui::Area::new(egui::Id::new("menu")).pivot(Align2::CENTER_BOTTOM).fixed_pos(anc(Align2::CENTER_BOTTOM, vec2(0.0, -14.0))).show(ctx, |ui| {
        panel().show(ui, |ui| {
            let iw = bw - 32.0;
            ui.set_width(iw);
            update_row(app, ui, iw);
            let rt = RichText::new(format!("PLAY A MATCH  {ARROW_RIGHT}")).font(anton(26.0)).color(INK);
            if ui.add(egui::Button::new(rt).fill(GOLD).corner_radius(CornerRadius::same(14)).min_size(vec2(iw, 64.0))).clicked() {
                app.audio.unlock();
                app.screen = Screen::Play;
                app.step = PlayStep::Choose;
            }
            if row_btn(ui, HOUSE, "CLUBHOUSE", &format!("{name} · training · shop · leaderboard"), iw).clicked() {
                app.audio.unlock();
                app.view = View::Club;
            }
            ui.horizontal(|ui| {
                let hw = (iw - 10.0) / 2.0;
                let sub = friends_line(app);
                let r = ui.allocate_ui(vec2(hw, 58.0), |ui| {
                    // a long line stays inside its button
                    ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                    row_btn(ui, FRIENDS, "FRIENDS", &sub, hw)
                }).inner;
                if r.clicked() {
                    app.sheet = Sheet::Friends;
                }
                if row_btn(ui, GEAR, "SETTINGS", "", hw).clicked() {
                    app.sheet = Sheet::Settings;
                }
            });
        });
    });
}

/// Now and then (two flash deals in three), the flash deal on the main menu: what, how much off, the clock
/// running down. Tap it for the shop at that item; × hides it until the next deal.
/// A rounded rectangle filled left to right from `c0` to `c1`, its corners as round as a `rect_stroke` of
/// the same radius (with a feathered edge, like egui's own shapes).
fn gradient_rrect(r: Rect, radius: f32, c0: Color32, c1: Color32) -> egui::Mesh {
    let rad = radius.min(r.width() * 0.5).min(r.height() * 0.5);
    let mut outline: Vec<Pos2> = Vec::new();
    for (c, a0) in [(pos2(r.right() - rad, r.bottom() - rad), 0.0f32), (pos2(r.left() + rad, r.bottom() - rad), 90.0), (pos2(r.left() + rad, r.top() + rad), 180.0), (pos2(r.right() - rad, r.top() + rad), 270.0)] {
        let n = arc_steps(rad, std::f32::consts::FRAC_PI_2);
        for i in 0..=n {
            let a = (a0 + 90.0 * i as f32 / n as f32).to_radians();
            outline.push(c + vec2(a.cos(), a.sin()) * rad);
        }
    }
    let col = |p: Pos2, alpha: f32| {
        let k = ((p.x - r.left()) / r.width().max(1.0)).clamp(0.0, 1.0);
        let c = c0.lerp_to_gamma(c1, k);
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (alpha * 255.0) as u8)
    };
    let mut m = egui::Mesh::default();
    let cen = r.center();
    m.colored_vertex(cen, col(cen, 1.0));
    let n = outline.len() as u32;
    // the solid inside, and a one-point fade outside it
    for &q in &outline {
        m.colored_vertex(q, col(q, 1.0));
    }
    for &q in &outline {
        // outward from the nearest corner's centre (or straight out along a side)
        let inner = pos2(q.x.clamp(r.left() + rad, r.right() - rad), q.y.clamp(r.top() + rad, r.bottom() - rad));
        let dir = (q - inner).normalized();
        let dir = if dir.is_finite() && dir.length() > 0.5 { dir } else { (q - cen).normalized() };
        m.colored_vertex(q + dir, col(q, 0.0));
    }
    for i in 0..n {
        let j = (i + 1) % n;
        m.add_triangle(0, 1 + i, 1 + j);
        m.add_triangle(1 + i, 1 + n + i, 1 + j);
        m.add_triangle(1 + j, 1 + n + i, 1 + n + j);
    }
    m
}

fn flash_ad(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let win = shop::flash_window();
    if !app.save.online() || win % 3 == 1 || app.ad_closed == win || app.patch_from.is_some() {
        return;
    }
    let Some((w, left)) = shop::flash_now() else { return };
    if app.save.has_item(w.id) || app.save.owned.contains(&w.id) {
        return;
    }
    let Some(full) = net::price_of(w.id) else { return };
    let now = net::price_at(w.id, (crate::app::now_ms() / 1000.0) as u64).unwrap_or(full);
    let t = ctx.input(|i| i.time) as f32;
    let bw = (sr.width() - 24.0).min(440.0);
    let mut open = false;
    let mut close = false;
    egui::Area::new(egui::Id::new("flashad")).pivot(Align2::CENTER_TOP).fixed_pos(pos2(sr.center().x, sr.top() + 66.0)).show(ctx, |ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(bw, 64.0), Sense::click());
        let p = ui.painter();
        let hot = Color32::from_rgb(0xff, 0x4a, 0x3a);
        // a red-to-gold card, a shine sweeping across it now and then
        let (c0, c1) = (Color32::from_rgb(0xb8, 0x1e, 0x24), Color32::from_rgb(0xe0, 0x8a, 0x18));
        p.add(egui::Shape::mesh(gradient_rrect(r, 14.0, c0, c1)));
        // the shine stays clear of the rounded corners
        let pc = p.with_clip_rect(r.shrink2(vec2(14.0, 0.0)));
        let sweep = ((t * 0.35).fract() * 2.6 - 0.8) * r.width();
        pc.add(egui::Shape::convex_polygon(vec![pos2(r.left() + sweep, r.top()), pos2(r.left() + sweep + 40.0, r.top()), pos2(r.left() + sweep + 10.0, r.bottom()), pos2(r.left() + sweep - 30.0, r.bottom())], Color32::from_white_alpha(40), Stroke::NONE));
        p.rect_stroke(r, 14.0, Stroke::new(1.5, Color32::from_rgba_unmultiplied(255, 230, 160, 160)), StrokeKind::Inside);
        p.text(r.left_top() + vec2(14.0, 9.0), Align2::LEFT_TOP, format!("{FIRE} FLASH DEAL · {}% OFF", net::FLASH_OFF), bold(13.0), Color32::WHITE);
        p.text(r.left_top() + vec2(14.0, 27.0), Align2::LEFT_TOP, fit(p, w.name, anton(24.0), bw - 150.0), anton(24.0), Color32::WHITE);
        p.text(r.right_top() + vec2(-40.0, 10.0), Align2::RIGHT_TOP, format!("{COIN} {now}"), anton(20.0), Color32::from_rgb(0xff, 0xe8, 0x9a));
        let old = p.text(r.right_top() + vec2(-40.0, 36.0), Align2::RIGHT_TOP, format!("{full}"), bold(13.0), Color32::from_white_alpha(170));
        p.line_segment([old.left_center(), old.right_center()], Stroke::new(1.5, Color32::from_white_alpha(200)));
        p.text(r.left_bottom() + vec2(bw - 150.0 + 20.0, -8.0), Align2::LEFT_BOTTOM, shop::left_text(left), bold(12.0), if left < 900 { Color32::WHITE } else { Color32::from_rgb(0xff, 0xe0, 0xc0) });
        let x = Rect::from_center_size(r.right_top() + vec2(-16.0, 16.0), vec2(26.0, 26.0));
        let xr = ui.interact(x, egui::Id::new("flashad-x"), Sense::click());
        p.text(x.center(), Align2::CENTER_CENTER, CLOSE, FontId::proportional(15.0), Color32::from_white_alpha(200));
        let _ = hot;
        if xr.clicked() {
            close = true;
        } else if resp.clicked() {
            open = true;
        }
    });
    ctx.request_repaint();
    if close {
        audio::ui(Cue::Back);
        app.ad_closed = win;
    }
    if open {
        audio::ui(Cue::TapBig);
        app.open_shop();
        app.shop_pick = Some(w.id);
    }
}

/// The clubhouse is you: your card (dress up, or log in), training, progress, your numbers, the shop
/// and the leaderboard. Friends and settings (with the account) are on the main menu.
fn clubhouse(app: &mut FlunkiApp, ctx: &egui::Context, p: &egui::Painter, sr: Rect) {
    vgrad(p, Rect::from_min_max(pos2(full_rect().left(), sr.bottom() - sr.height() * 0.45), full_rect().max), 0, 170);
    if brand_pill(ctx, sr, "THE CLUBHOUSE", true) {
        app.view = View::Menu;
    }
    if app.sheet != Sheet::None {
        return;
    }
    let bw = (sr.width() - 24.0).min(440.0);
    let locked = app.save.locked();
    let n = app.save.matches.len();
    let recs = app.save.train_pb.iter().filter(|v| v.is_some()).count();
    let mine: Vec<&save::MatchRec> = app.save.matches.iter().filter(|m| m.win.is_some()).collect();
    let wins = mine.iter().filter(|m| m.win == Some(true)).count();
    let lv = save::level_of(app.save.xp).lv;
    let mut go: Option<Sheet> = None;
    egui::Area::new(egui::Id::new("clubdock")).pivot(Align2::CENTER_BOTTOM).fixed_pos(anc(Align2::CENTER_BOTTOM, vec2(0.0, -14.0))).show(ctx, |ui| {
        panel().show(ui, |ui| {
            let iw = bw - 32.0;
            ui.set_width(iw);
            if profile_card(app, ui, iw).clicked() {
                go = Some(if locked { Sheet::Account } else { Sheet::Profile });
            }
            let hw = (iw - 8.0) / 2.0;
            let train = if !app.save.tut_done { "Start here".to_string() } else if recs > 0 { format!("{recs} of 3 records set") } else { "Throw · drink · run".into() };
            let progress = match (lv + 1..=save::TOP_UNLOCK).find(|l| save::UNLOCKS.iter().any(|u| u.0 == *l)) {
                _ if locked => format!("{LOCK} Log in to level up"),
                Some(next) => format!("Next unlock: level {next}"),
                None => format!("{CROWN} Everything unlocked"),
            };
            let stats = if n == 0 { "Your player file".to_string() } else { format!("{n} played · {wins} won") };
            if row_btn(ui, TRAINING, "TRAINING", &train, iw).clicked() {
                go = Some(Sheet::Train);
            }
            let shop = if locked || !app.social.ready { "Hats and clothes".to_string() } else { format!("{COIN} {} coins", app.save.coins) };
            let rows: [[(&str, &str, String, Sheet); 2]; 2] = [
                [(STAR, "PROGRESS", progress, Sheet::Progress), (STATS, "STATS", stats, Sheet::Stats)],
                [(SHOP, "SHOP", shop, Sheet::Shop), (MEDAL, "LEADERBOARD", "MMR · wins · coins".into(), Sheet::Board)],
            ];
            for row in rows {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (icon, title, sub, to) in row {
                        let r = ui.allocate_ui(vec2(hw, 58.0), |ui| {
                            // a long line stays inside its button
                            ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                            row_btn(ui, icon, title, &sub, hw)
                        }).inner;
                        if r.clicked() {
                            go = Some(to);
                        }
                    }
                });
            }
        });
    });
    if let Some(s) = go {
        match s {
            Sheet::Profile => app.name_edit = app.save.profile.name.clone(),
            Sheet::Shop => return app.open_shop(),
            Sheet::Board => return open_board(app),
            _ => {}
        }
        app.sheet = s;
    }
}

fn arena_picker(app: &mut FlunkiApp, ui: &mut Ui, w: f32) {
    label_caps(ui, "Arena");
    let cw = (w - 10.0) / 2.0;
    // every arena, then Random: a different one (of yours) every match
    let mut all: Vec<Option<ArenaKey>> = PITCHES.iter().map(|k| Some(*k)).collect();
    all.push(None);
    for row in all.chunks(2) {
        ui.horizontal(|ui| {
            for &slot in row {
                let Some(k) = slot else {
                    let sel = app.arena_random;
                    let (r, resp) = ui.allocate_exact_size(vec2(cw, 56.0), Sense::click());
                    let p = ui.painter();
                    p.rect_filled(r, 12.0, if sel { Color32::from_rgba_premultiplied(90, 70, 20, 235) } else { CARD });
                    if sel {
                        p.rect_stroke(r, 12.0, Stroke::new(2.0, GOLD), StrokeKind::Inside);
                    }
                    p.text(r.left_top() + vec2(12.0, 9.0), Align2::LEFT_TOP, format!("{SHUFFLE} Random"), FontId::proportional(16.0), Color32::WHITE);
                    p.text(r.left_top() + vec2(12.0, 31.0), Align2::LEFT_TOP, "A different one every match", FontId::proportional(12.0), MUTED);
                    if resp.clicked() {
                        audio::ui(Cue::Tick);
                        app.arena_random = true;
                        app.save.arena = "random".into();
                        app.save.store();
                    }
                    continue;
                };
                let need = save::unlock_lv(Unlock::Arena(k.id()));
                let locked = app.save.level() < need;
                let sel = app.arena == k && !app.arena_random;
                let (r, resp) = ui.allocate_exact_size(vec2(cw, 56.0), Sense::click());
                let p = ui.painter();
                p.rect_filled(r, 12.0, if sel { Color32::from_rgba_premultiplied(90, 70, 20, 235) } else { CARD });
                if sel {
                    p.rect_stroke(r, 12.0, Stroke::new(2.0, GOLD), StrokeKind::Inside);
                }
                let tc = if locked { Color32::from_white_alpha(110) } else { Color32::WHITE };
                p.text(r.left_top() + vec2(12.0, 9.0), Align2::LEFT_TOP, k.name(), FontId::proportional(16.0), tc);
                p.text(r.left_top() + vec2(12.0, 31.0), Align2::LEFT_TOP, if locked { format!("{LOCK} Level {need}") } else { k.blurb().chars().take(30).collect::<String>() }, FontId::proportional(12.0), if locked { WARN } else { MUTED });
                if resp.clicked() {
                    if locked {
                        audio::ui(Cue::Denied);
                        app.lock_note = Some((format!("{LOCK} {} unlocks at level {need} · you are level {}", k.name(), app.save.level()), 2.6));
                    } else {
                        app.arena = k;
                        app.arena_random = false;
                        app.save.arena = k.id().into();
                        app.save.store();
                    }
                }
            }
        });
    }
}

fn play_panel(app: &mut FlunkiApp, ctx: &egui::Context, p: &egui::Painter, sr: Rect) {
    vgrad(p, Rect::from_min_max(pos2(sr.left(), sr.bottom() - sr.height() * 0.6), sr.max), 0, 200);
    // a sheet over it (friends to invite, the account): the panel waits underneath, out of reach
    if app.sheet != Sheet::None {
        return;
    }
    let bw = (sr.width() - 24.0).min(440.0);
    let in_room = app.step == PlayStep::Online && app.save.online() && app.net.as_ref().map_or(false, |n| n.in_room);
    let title = match app.step {
        PlayStep::Choose => "Play a match",
        PlayStep::Cpu => "Vs the computer",
        PlayStep::Hot => "Pass and play",
        PlayStep::Online if in_room => "Lobby",
        PlayStep::Online => "Online",
        PlayStep::Tourney => "Tournament",
    };
    // START stays at the bottom, always in reach; what's above it scrolls when it doesn't fit.
    // (label, what it does, primary)
    let (host, my_id) = app.net.as_ref().map_or((false, 0), |n| (n.host(), n.id));
    let bet = app.net.as_ref().map(|n| n.bet.clone()).unwrap_or_default();
    let players: Vec<u32> = app.net.as_ref().map_or(Vec::new(), |n| n.members.iter().filter(|m| m.team < net::SPECTATOR).map(|m| m.id).collect());
    // a bet on the table: START waits until every player is in
    let waiting = if bet.stake > 0 { players.iter().filter(|id| !bet.agreed.contains(id)).count() } else { 0 };
    let my_yes = bet.stake == 0 || !players.contains(&my_id) || bet.agreed.contains(&my_id);
    let (mm, tsize) = app.net.as_ref().map_or((false, 0), |n| (n.mm, n.tourney_size));
    let start: Option<(String, Start, bool)> = match app.step {
        PlayStep::Cpu => Some(("START".to_string(), Start::Go(Mode::Cpu), true)),
        PlayStep::Hot => Some(("START".to_string(), Start::Go(Mode::Hot), true)),
        PlayStep::Tourney => Some(match app.otourney.as_ref().map(|o| &o.0) {
            None => (format!("{TROPHY}  START THE TOURNAMENT"), Start::Tourney, true),
            Some(t) if t.champion.is_none() && t.alive(0) => (format!("PLAY THE {}", t.round_name().to_uppercase()), Start::TourneyPlay, true),
            Some(_) => ("DONE".to_string(), Start::TourneyDone, true),
        }),
        PlayStep::Online if in_room && mm => Some(("STARTS BY ITSELF".to_string(), Start::Nothing, false)),
        PlayStep::Online if in_room && !my_yes => Some((format!("{COIN} BET ON THE TABLE · ARE YOU IN?"), Start::Bets, true)),
        PlayStep::Online if in_room && host && waiting > 0 => Some((format!("WAITING FOR {waiting} TO AGREE"), Start::Bets, false)),
        PlayStep::Online if in_room && host && tsize > 0 => Some((format!("{TROPHY}  START THE TOURNAMENT"), Start::Online, true)),
        PlayStep::Online if in_room && host => Some(("START MATCH".to_string(), Start::Online, true)),
        PlayStep::Online if in_room => Some(("WAITING FOR THE HOST TO START".to_string(), Start::Nothing, false)),
        _ => None,
    };
    // each step its own window: a new one is measured before it's shown, instead of a frame in the wrong place
    let id = egui::Id::new(("play", app.step as u8, in_room));
    egui::Area::new(id).pivot(Align2::CENTER_BOTTOM).fixed_pos(anc(Align2::CENTER_BOTTOM, vec2(0.0, -16.0))).show(ctx, |ui| {
        fill_room(ui, sr);
        panel().show(ui, |ui| {
            ui.set_width(bw - 32.0);
            let iw = bw - 32.0;
            ui.horizontal(|ui| {
                if small_btn(ui, BACK).clicked() {
                    audio::ui(Cue::Back);
                    app.back();
                }
                ui.label(RichText::new(title).font(anton(24.0)).color(Color32::WHITE));
            });
            let max_h = (sr.height() - 16.0 - 64.0 - 44.0 - 32.0 - if start.is_some() { 60.0 } else { 0.0 }).max(160.0);
            egui::ScrollArea::vertical().id_salt(("playscroll", app.step as u8, in_room)).max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
            ui.set_max_width(iw);
            match app.step {
                PlayStep::Choose => {
                    if card_btn(ui, "Vs the computer", "Your three against three of theirs", iw, GOLD).clicked() {
                        audio::ui(Cue::Tap);
                        app.step = PlayStep::Cpu;
                    }
                    if card_btn(ui, "Pass and play", "Two teams on one phone", iw, BLUE).clicked() {
                        audio::ui(Cue::Tap);
                        app.step = PlayStep::Hot;
                    }
                    if card_btn(ui, "Online", "Find a match, friends with a code, or anyone", iw, GOOD).clicked() {
                        audio::ui(Cue::Tap);
                        app.step = PlayStep::Online;
                    }
                    if card_btn(ui, "Tournament", "4, 8 or 16 teams · knock-out · the biggest rewards", iw, PURPLE).clicked() {
                        audio::ui(Cue::Tap);
                        app.step = PlayStep::Tourney;
                    }
                    if !app.save.tut_done && small_btn(ui, "New here? Play the tutorial").clicked() {
                        app.start_tutorial();
                    }
                }
                PlayStep::Cpu => {
                    label_caps(ui, "Opponent");
                    ui.horizontal(|ui| {
                        let sw = (iw - 20.0) / 3.0;
                        for (i, n) in game::DIFF_NAMES.iter().enumerate() {
                            if seg(ui, n, app.save.diff == i, false, sw).clicked() {
                                app.save.diff = i;
                                app.save.store();
                            }
                        }
                    });
                    arena_picker(app, ui, iw);
                }
                PlayStep::Hot => {
                    ui.label(RichText::new("Left side of the screen is one team, right side the other.").color(MUTED).size(14.0));
                    arena_picker(app, ui, iw);
                }
                PlayStep::Online => online_panel(app, ui, iw),
                PlayStep::Tourney => tourney_panel(app, ui, iw),
            }
            });
            if let Some((label, what, primary)) = start {
                ui.add_space(4.0);
                if big(ui, &label, primary, iw).clicked() {
                    match what {
                        Start::Go(m) => app.start(m),
                        Start::Tourney => {
                            let size = app.otourney_size;
                            app.tourney_new(size);
                        }
                        Start::TourneyPlay => app.tourney_play(),
                        Start::TourneyDone => {
                            app.tourney_done();
                            app.step = PlayStep::Choose;
                        }
                        Start::Online => app.net_start(),
                        Start::Bets => app.lobby_tab = 1,
                        Start::Nothing => {}
                    }
                }
            }
        });
    });
}
/// What the button at the bottom of the play panel does.
#[derive(Clone, Copy)]
enum Start {
    Go(Mode),
    /// a tournament on your own: begin one, play its next match, leave it
    Tourney,
    TourneyPlay,
    TourneyDone,
    Online,
    /// to the lobby's bets
    Bets,
    Nothing,
}

/// The lobby's tabs (`FlunkiApp::lobby_tab`).
const LOBBY_TABS: [&str; 3] = ["Chat", "Bets", "Match"];

fn online_panel(app: &mut FlunkiApp, ui: &mut Ui, iw: f32) {
    update_row(app, ui, iw);
    if !app.save.online() {
        login_box(app, ui, iw, "Log in to play online.");
        return;
    }
    if !app.net_err.is_empty() {
        ui.label(RichText::new(app.net_err.clone()).color(BAD).size(14.0));
    }
    if app.net.as_ref().map_or(false, |n| n.in_room) {
        lobby(app, ui, iw);
    } else {
        find_match(app, ui, iw);
    }
}

/// Not in a room yet: host one, join one by its code, or pick one of the open ones (kept fresh).
fn find_match(app: &mut FlunkiApp, ui: &mut Ui, iw: f32) {
    let state = app.net.as_ref().map(|n| n.sock.state());
    // the connection is kept in the background; say so only while it isn't there
    match state {
        Some(1) => {
            if app.time - app.list_t > 5.0 {
                app.list_t = app.time;
                app.net_list();
            }
        }
        Some(0) => {
            ui.label(RichText::new("Connecting…").color(MUTED));
        }
        _ => {
            ui.label(RichText::new("Offline · trying again in the background").color(WARN));
        }
    }
    // matchmaking: one tap, then it's all automatic
    if let Some((n, since)) = app.net.as_ref().and_then(|n| n.queued) {
        let wait = (app.time - since).max(0.0) as u32;
        let t = app.time as f32;
        egui::Frame::NONE.fill(Color32::from_rgb(0x14, 0x26, 0x1c)).stroke(Stroke::new(1.5, GOOD)).corner_radius(CornerRadius::same(16)).inner_margin(egui::Margin::same(14)).show(ui, |ui| {
            ui.set_width(iw - 30.0);
            ui.horizontal(|ui| {
                // a ball going round: we're on it
                let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                let p = ui.painter();
                p.circle_stroke(r.center(), 16.0, Stroke::new(3.0, Color32::from_white_alpha(30)));
                for k in 0..3 {
                    let a = t * 4.0 - k as f32 * 0.45;
                    p.circle_filled(r.center() + vec2(a.cos(), a.sin()) * 16.0, 4.5 - k as f32 * 1.2, fade(GOOD, 1.0 - k as f32 * 0.3));
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new("FINDING A MATCH").font(anton(20.0)).color(Color32::WHITE));
                    let who = if n <= 1 { "Only you so far".to_string() } else { format!("{n} people looking") };
                    ui.label(RichText::new(format!("{who} · {}:{:02}", wait / 60, wait % 60)).color(GOOD).size(14.0));
                });
            });
            let tip = if n <= 1 && wait > 25 { "Quiet right now: keep waiting, or play the computer meanwhile" } else { "As soon as there are enough of you, you're in: teams, arena and kick-off are picked for you" };
            ui.label(RichText::new(tip).color(MUTED).size(13.0));
            if big(ui, "CANCEL", false, iw - 30.0).clicked() {
                app.net_unqueue();
            }
        });
        ui.ctx().request_repaint();
        return;
    }
    if big(ui, &format!("{FIRE}  FIND A MATCH"), true, iw).clicked() {
        app.net_queue();
    }
    ui.label(RichText::new(format!("Play anyone who's looking, 2 to {} people, a random arena", net::MM_MAX)).color(MUTED).size(13.0));
    if big(ui, &format!("{CROWN}  HOST A MATCH"), false, iw).clicked() {
        app.net_host();
    }
    label_caps(ui, "Join with a code");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let jw = 96.0;
        let r = text_field(ui, "code", egui::TextEdit::singleline(&mut app.code_in).hint_text("ABCD").char_limit(4).desired_width(iw - jw - 8.0 - 24.0).margin(vec2(12.0, 12.0)).font(anton(20.0)));
        app.code_in = app.code_in.to_uppercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let ready = app.code_in.len() == 4;
        let enter = submitted(ui, &r, "code");
        if (big(ui, "JOIN", ready, jw).clicked() || enter) && ready {
            let c = app.code_in.clone();
            app.net_join(&c);
        }
    });
    let rooms = app.net.as_ref().map(|n| n.rooms.clone()).unwrap_or_default();
    label_caps(ui, "Open matches");
    if rooms.is_empty() {
        if state == Some(1) {
            ui.label(RichText::new("No open matches right now. Host one, or ask a friend for their code.").color(MUTED).size(13.0));
        }
        return;
    }
    for r in rooms {
        // a match that's on (or full) can be watched; you can play in the next one
        let (sub, col) = if r.playing { (format!("{VIDEO} LIVE · {} playing · tap to watch", r.n), BAD) } else { (format!("{} of 6 · tap to join", r.n), GOOD) };
        if card_btn(ui, &format!("{}'s match", r.name), &sub, iw, col).clicked() {
            audio::ui(Cue::Tap);
            if r.playing {
                app.net_watch(&r.code);
            } else {
                app.net_join(&r.code);
            }
        }
    }
}

/// In a room: the code to give out, both teams (tap one to play in it), then a tab each for the room's
/// chat, the bets and the match's settings.
fn lobby(app: &mut FlunkiApp, ui: &mut Ui, iw: f32) {
    let (code, host, members, my_id, open, arena, unread, bet, mm) = {
        let n = app.net.as_ref().unwrap();
        (n.code.clone(), n.host(), n.members.clone(), n.id, n.open, n.arena.clone(), n.unread, n.bet.clone(), n.mm)
    };
    if app.net.as_ref().map_or(false, |n| n.reconnect.is_some()) {
        ui.label(RichText::new("Connection lost. Getting you back in…").color(WARN).size(14.0));
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new("CODE").size(12.0).color(MUTED));
        ui.label(RichText::new(code.clone()).font(anton(28.0)).color(GOLD));
        ui.spacing_mut().item_spacing.x = 6.0;
        copy_btn(app, ui, &code);
        if small_btn(ui, SHARE).on_hover_text("Share a link").clicked() {
            app.share_room(ui.ctx());
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if small_btn(ui, "Leave").clicked() {
                audio::ui(Cue::Back);
                app.leave_online();
            }
        });
    });
    let status = app.net.as_ref().map(|n| n.status.clone()).unwrap_or_default();
    let my_team = members.iter().find(|m| m.id == my_id).map_or(0, |m| m.team);
    let watching = my_team >= net::SPECTATOR;
    let full = |t: u8| members.iter().filter(|m| m.team == t).count() >= net::TEAM_MAX;
    // a tournament set up: its teams of people, to join (two to a row), instead of the two sides
    let tsize = app.net.as_ref().map_or(0, |n| if n.tourney.is_none() { n.tourney_size } else { 0 });
    if tsize > 0 {
        squads(app, ui, iw, &members, my_id, tsize);
    } else {
        sides(app, ui, iw, &members, &status, my_id, my_team, mm);
    }
    // who's watching
    let watchers: Vec<&str> = members.iter().filter(|m| m.team >= net::SPECTATOR).map(|m| m.name.as_str()).collect();
    if watching && mm {
        ui.label(RichText::new(format!("{VIDEO} You're watching")).color(GOLD).size(14.0));
    } else if watching {
        ui.label(RichText::new(format!("{VIDEO} You're watching · tap a team to play")).color(GOLD).size(14.0));
    } else if !watchers.is_empty() {
        ui.label(RichText::new(format!("{VIDEO} Watching: {}", watchers.join(", "))).color(MUTED).size(13.0));
    }
    // wraps onto a second line on a narrow phone: a row too wide stretches the whole panel
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        if !watching && !mm && small_btn(ui, &format!("{VIDEO} Watch instead")).clicked() {
            app.net_set_team(net::SPECTATOR);
        }
        if small_btn(ui, &format!("{FRIENDS} Invite friends")).clicked() {
            app.sheet = Sheet::Friends;
        }
    });
    ui.add_space(2.0);
    // the tabs; each says when there's something new in it
    let playing = members.iter().any(|m| m.id == my_id && m.team < net::SPECTATOR);
    let bet_ask = bet.stake > 0 && playing && !bet.agreed.contains(&my_id);
    // matchmaking has no bets: just the chat and the match
    let tabs: &[u8] = if mm { &[0, 2] } else { &[0, 1, 2] };
    let tab = if mm && app.lobby_tab == 1 { 0 } else { app.lobby_tab.min(2) };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let sw = (iw - 6.0 * (tabs.len() - 1) as f32) / tabs.len() as f32;
        for &k in tabs {
            let name = LOBBY_TABS[k as usize];
            let label = match k {
                0 if unread > 0 && tab != 0 => format!("{CHAT} Chat · {unread}"),
                0 => format!("{CHAT} Chat"),
                1 if bet_ask => format!("{COIN} Bets · !"),
                1 if bet.stake > 0 => format!("{COIN} {} coins", bet.stake * members.iter().filter(|m| m.team < net::SPECTATOR).count() as u32),
                1 => format!("{COIN} Bets"),
                _ => format!("{GEAR} {name}"),
            };
            if seg(ui, &label, tab == k, false, sw).clicked() {
                app.lobby_tab = k;
            }
        }
    });
    match tab {
        0 => room_chat(app, ui, iw, 150.0),
        1 => {
            bet_card(app, ui, iw, host, my_id, &members);
            side_bets(app, ui, iw, my_id);
        }
        _ => {
            let (tsize, mm, tour) = app.net.as_ref().map_or((0, false, None), |n| (n.tourney_size, n.mm, n.tourney.clone()));
            if mm {
                ui.label(RichText::new(format!("{FIRE} A matchmaking room: the teams are evened out by rating before every match, which starts by itself at a random arena. Leave when you've had enough.")).color(MUTED).size(13.0));
            }
            if let Some(t) = tour {
                let mine: Vec<u8> = t.humans.iter().flatten().copied().collect();
                bracket(ui, &t, iw, &mine);
            } else if host && !mm {
                label_caps(ui, "Tournament");
                ui.horizontal(|ui| {
                    let sw = (iw - 30.0) / 4.0;
                    for n in [0u8, 4, 8, 16] {
                        if seg(ui, &if n == 0 { "Off".to_string() } else { format!("{n} teams") }, app.tourney_pick == n, false, sw).clicked() {
                            app.tourney_pick = n;
                        }
                    }
                });
                if app.tourney_pick > 0 {
                    ui.label(RichText::new(format!("Both teams in a knock-out with the computer's: a new arena every match, the other team watches yours. Every match won: {COIN} {} each, the champions {COIN} {} each", net::TOURNEY_WIN_PAY * 2, net::tourney_champion_pay(app.tourney_pick) * 2)).color(GOLD).size(13.0));
                }
            } else if tsize > 0 {
                ui.label(RichText::new(format!("{TROPHY} The host has set up a tournament of {tsize} teams")).color(GOLD).size(14.0));
            }
            if host && !mm && app.tourney_pick == 0 {
                arena_picker(app, ui, iw);
                let mut o = open;
                if toggle(ui, &mut o, "Open to anyone (shows in Open matches)", iw) {
                    app.net_open(o);
                }
            } else if host || mm {
            } else {
                label_caps(ui, "Arena");
                let a = ArenaKey::from_id(&arena);
                ui.label(RichText::new(a.name()).font(bold(18.0)).color(Color32::WHITE));
                ui.label(RichText::new(format!("{} · the host picks the arena", a.blurb())).color(MUTED).size(13.0));
            }
        }
    }
}

/// The lobby's two sides: two cards side by side, always the same size (three rows each); tap the other
/// one to switch (not in a matchmaking room: it evens the teams out itself).
#[allow(clippy::too_many_arguments)]
fn sides(app: &mut FlunkiApp, ui: &mut Ui, iw: f32, members: &[net::Member], status: &[(u32, u16, u8)], my_id: u32, my_team: u8, mm: bool) {
    let full = |t: u8| members.iter().filter(|m| m.team == t).count() >= net::TEAM_MAX;
    let cw = ((iw - 8.0) / 2.0).floor();
    let mut switch = None;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for t in 0..2u8 {
            // matchmaking picks the teams
            let joinable = !mm && t != my_team && !full(t);
            let (r, resp) = ui.allocate_exact_size(vec2(cw, LOBBY_HEAD + 3.0 * LOBBY_ROW + 8.0), if joinable { Sense::click() } else { Sense::hover() });
            if resp.clicked() {
                switch = Some(t);
            }
            team_card(ui.painter(), r, t, app.game.teams[t as usize].name, members, status, my_id, host_id(app), joinable, resp.hovered());
        }
    });
    if let Some(t) = switch {
        audio::ui(Cue::Tick);
        app.net_set_team(t);
    }
}

/// A tournament's lobby: its teams of people (`TOURNEY_SQUADS`, three each), two to a row: who's in, and a
/// tap to join one. Empty ones are left for the computer, as many as the bracket needs.
fn squads(app: &mut FlunkiApp, ui: &mut Ui, iw: f32, members: &[net::Member], my_id: u32, size: u8) {
    let n = net::TOURNEY_SQUADS.min(size as usize);
    let in_it = |sq: usize| members.iter().filter(|m| m.team < net::SPECTATOR && m.squad as usize == sq).collect::<Vec<_>>();
    let teams = (0..n).filter(|sq| !in_it(*sq).is_empty()).count();
    ui.label(RichText::new(format!("{TROPHY} {teams} team{} of people · the computer brings the other {}", if teams == 1 { "" } else { "s" }, size as usize - teams.min(size as usize))).color(GOLD).size(14.0));
    let cw = ((iw - 8.0) / 2.0).floor();
    let mut join = None;
    for row in 0..n.div_ceil(2) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for sq in [row * 2, row * 2 + 1].into_iter().filter(|q| *q < n) {
                let ps = in_it(sq);
                let mine = ps.iter().any(|m| m.id == my_id);
                let open = !mine && ps.len() < net::TEAM_MAX;
                let (r, resp) = ui.allocate_exact_size(vec2(cw, 74.0), if open { Sense::click() } else { Sense::hover() });
                let p = ui.painter();
                let accent = [GOLD, BLUE, GOOD, PURPLE, BAD, Color32::from_rgb(0xff, 0x8a, 0x2a), Color32::from_rgb(0x22, 0xc4, 0xd8), Color32::from_rgb(0xe0, 0xe0, 0xe0)][sq % 8];
                p.rect_filled(r, 12.0, if mine { Color32::from_rgba_unmultiplied(0xf2, 0xb6, 0x32, 26) } else if resp.hovered() { Color32::from_white_alpha(22) } else { CARD });
                p.rect_stroke(r, 12.0, Stroke::new(if mine { 1.5 } else { 1.0 }, if mine { accent } else { Color32::from_white_alpha(24) }), StrokeKind::Inside);
                p.circle_filled(r.left_top() + vec2(14.0, 15.0), 4.0, accent);
                p.text(r.left_top() + vec2(24.0, 15.0), Align2::LEFT_CENTER, format!("TEAM {}", sq + 1), bold(13.0), accent);
                p.text(r.right_top() + vec2(-10.0, 15.0), Align2::RIGHT_CENTER, format!("{}/{}", ps.len(), net::TEAM_MAX), bold(12.0), MUTED);
                if ps.is_empty() {
                    p.text(r.center() + vec2(0.0, 8.0), Align2::CENTER_CENTER, if open { "+ Tap to start this team" } else { "" }, FontId::proportional(12.0), MUTED);
                } else {
                    for (k, m) in ps.iter().enumerate() {
                        let you = m.id == my_id;
                        let t = fit(p, &format!("{}{}", m.name, if you { " (you)" } else { "" }), bold(13.0), cw - 20.0);
                        p.text(r.left_top() + vec2(12.0, 32.0 + k as f32 * 15.0), Align2::LEFT_TOP, t, bold(13.0), if you { GOLD } else { Color32::WHITE });
                    }
                    if open {
                        p.text(r.right_bottom() + vec2(-10.0, -8.0), Align2::RIGHT_BOTTOM, "+ join", FontId::proportional(12.0), accent);
                    }
                }
                if resp.clicked() {
                    join = Some(sq as u8);
                }
            }
        });
    }
    if let Some(q) = join {
        audio::ui(Cue::Tick);
        app.net_squad(q);
    }
}

/// A tournament on your own: its size and how hard, then (between matches) the bracket.
fn tourney_panel(app: &mut FlunkiApp, ui: &mut Ui, iw: f32) {
    if let Some((t, _)) = app.otourney.as_ref() {
        let t = t.clone();
        bracket(ui, &t, iw, &[0]);
        return;
    }
    ui.label(RichText::new("Knock-out: win and you're through, lose and you're out. Every match in a new arena, the final a notch harder.").color(MUTED).size(14.0));
    label_caps(ui, "Teams");
    ui.horizontal(|ui| {
        let sw = (iw - 20.0) / 3.0;
        for n in net::TOURNEY_SIZES {
            if seg(ui, &format!("{n} teams"), app.otourney_size == n, false, sw).clicked() {
                app.otourney_size = n;
            }
        }
    });
    label_caps(ui, "Opponents");
    ui.horizontal(|ui| {
        let sw = (iw - 20.0) / 3.0;
        for (i, n) in game::DIFF_NAMES.iter().enumerate() {
            if seg(ui, n, app.save.diff == i, false, sw).clicked() {
                app.save.diff = i;
                app.save.store();
            }
        }
    });
    // what's to win: big and gold
    let n = app.otourney_size;
    let rounds = (n as f32).log2().round() as u32;
    let d = app.save.diff as u8;
    let champ = net::skill_pay(net::tourney_champion_pay(n) + rounds * net::TOURNEY_WIN_PAY, d);
    egui::Frame::NONE.fill(Color32::from_rgb(0x22, 0x1b, 0x0a)).stroke(Stroke::new(1.5, GOLD)).corner_radius(CornerRadius::same(14)).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
        ui.set_width(iw - 26.0);
        ui.label(RichText::new("WIN IT ALL").font(bold(12.0)).color(MUTED));
        ui.label(RichText::new(format!("{COIN} {champ} coins")).font(anton(28.0)).color(GOLD));
        ui.label(RichText::new(format!("+{} coins for every match you win, and lots of XP · harder opponents pay more", net::skill_pay(net::TOURNEY_WIN_PAY, d))).color(Color32::WHITE).size(13.0));
        if !app.save.online() {
            ui.label(RichText::new(format!("{LOCK} Log in to earn coins")).color(WARN).size(13.0));
        }
    });
}

/// The bracket as a tree: a column per round, each match a box with its two teams (the winner lit, a tick
/// by it, the loser greyed and struck out), lines from each match to where its winner goes, the match on
/// now marked LIVE, the champion at the end. Your teams in gold. Scrolls sideways when it's wide.
fn bracket_tree(ui: &mut Ui, t: &net::Tourney, mine: &[u8]) {
    let rounds = t.rounds() as usize;
    let tree = t.tree();
    let first = t.size as usize / 2;
    let (bw, row, gap, colgap) = (128.0f32, 19.0f32, 10.0f32, 26.0f32);
    let bh = row * 2.0 + 2.0;
    let h = first as f32 * (bh + gap);
    let w = rounds as f32 * (bw + colgap) + 110.0;
    egui::ScrollArea::horizontal().id_salt("bracket").show(ui, |ui| {
        let (r, _) = ui.allocate_exact_size(vec2(w, h + 22.0), Sense::hover());
        let p = ui.painter();
        let top = r.top() + 20.0;
        let names = ["Last 16", "Quarters", "Semis", "Final"];
        // the middle of match i of round k (a round halves the matches, each between its two feeders)
        let mid = |k: usize, i: usize| {
            let n = first >> k;
            top + h * (i as f32 + 0.5) / n.max(1) as f32
        };
        let x0 = |k: usize| r.left() + k as f32 * (bw + colgap);
        for k in 0..rounds {
            let label = names[(4 + k).saturating_sub(rounds).min(3)];
            p.text(pos2(x0(k) + bw / 2.0, r.top() + 6.0), Align2::CENTER_CENTER, label.to_uppercase(), bold(11.0), if k == t.round as usize && t.champion.is_none() { GOLD } else { MUTED });
            let n = first >> k;
            for i in 0..n {
                let m = tree.get(k).and_then(|rd| rd.get(i)).copied();
                let c = mid(k, i);
                let bx = Rect::from_min_size(pos2(x0(k), c - bh / 2.0), vec2(bw, bh));
                let live = m.is_some_and(|m| t.playing == Some((m.0, m.1)));
                let ours = m.is_some_and(|m| mine.contains(&m.0) || mine.contains(&m.1));
                p.rect_filled(bx, 6.0, if live { Color32::from_rgb(0x3a, 0x1c, 0x18) } else { CARD });
                p.rect_stroke(bx, 6.0, Stroke::new(if live || ours { 1.5 } else { 1.0 }, if live { BAD } else if ours { fade(GOLD, 0.7) } else { Color32::from_white_alpha(22) }), StrokeKind::Inside);
                p.line_segment([pos2(bx.left() + 4.0, c), pos2(bx.right() - 4.0, c)], Stroke::new(1.0, Color32::from_white_alpha(18)));
                for (side, e) in [(0, m.map(|m| m.0)), (1, m.map(|m| m.1))] {
                    let y = bx.top() + 1.0 + row * (side as f32 + 0.5);
                    let Some(e) = e else {
                        p.text(pos2(bx.left() + 8.0, y), Align2::LEFT_CENTER, "—", FontId::proportional(12.0), Color32::from_white_alpha(60));
                        continue;
                    };
                    let won = m.and_then(|m| m.2) == Some(e);
                    let lost = m.and_then(|m| m.2).is_some() && !won;
                    let col = if lost { Color32::from_white_alpha(80) } else if mine.contains(&e) { GOLD } else if won { Color32::WHITE } else { Color32::from_white_alpha(200) };
                    let f = if won { bold(12.0) } else { FontId::proportional(12.0) };
                    let txt = fit(p, &t.names[e as usize], f.clone(), bw - 26.0);
                    let tr = p.text(pos2(bx.left() + 8.0, y), Align2::LEFT_CENTER, txt, f, col);
                    if lost {
                        p.line_segment([tr.left_center(), tr.right_center()], Stroke::new(1.0, Color32::from_white_alpha(80)));
                    }
                    if won {
                        p.text(pos2(bx.right() - 7.0, y), Align2::RIGHT_CENTER, CHECK, FontId::proportional(11.0), GOOD);
                    }
                }
                if live {
                    p.circle_filled(pos2(bx.right() - 2.0, bx.top() + 2.0), 4.0, BAD);
                }
                // the line on to where the winner goes
                let next_x = if k + 1 < rounds { x0(k + 1) } else { x0(k) + bw + colgap };
                let to_y = if k + 1 < rounds { mid(k + 1, i / 2) } else { c };
                let won = m.and_then(|m| m.2);
                let lc = if won.is_some_and(|w| mine.contains(&w)) { GOLD } else if won.is_some() { Color32::from_white_alpha(110) } else { Color32::from_white_alpha(35) };
                let xm = bx.right() + colgap * 0.5;
                p.line_segment([pos2(bx.right(), c), pos2(xm, c)], Stroke::new(1.5, lc));
                p.line_segment([pos2(xm, c), pos2(xm, to_y)], Stroke::new(1.5, lc));
                p.line_segment([pos2(xm, to_y), pos2(next_x, to_y)], Stroke::new(1.5, lc));
            }
        }
        // the champion
        let c = mid(rounds.saturating_sub(1), 0);
        let cx = x0(rounds) + 6.0;
        let won = t.champion;
        p.circle_filled(pos2(cx + 18.0, c - 14.0), 16.0, if won.is_some() { fade(GOLD, 0.25) } else { CARD });
        p.text(pos2(cx + 18.0, c - 14.0), Align2::CENTER_CENTER, TROPHY, FontId::proportional(18.0), if won.is_some() { GOLD } else { MUTED });
        if let Some(e) = won {
            p.text(pos2(cx, c + 12.0), Align2::LEFT_CENTER, fit(p, &t.names[e as usize], bold(13.0), 100.0), bold(13.0), if mine.contains(&e) { GOLD } else { Color32::WHITE });
        }
    });
}

/// A tournament's bracket: the rounds along the top, this round's matches (yours lit up, results as they
/// come), and the champion at the end. `mine`: the entrants that are you (your team, online the room's).
fn bracket(ui: &mut Ui, t: &net::Tourney, w: f32, mine: &[u8]) {
    // the rounds, the one on now lit
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let rounds = t.rounds();
        let cw = ((w - 4.0 * rounds as f32 - 30.0) / rounds as f32).floor();
        for r in 0..rounds {
            let name = match rounds - r {
                1 => "Final",
                2 => "Semis",
                3 => "Quarters",
                _ => "Last 16",
            };
            let now = r == t.round && t.champion.is_none();
            let past = r < t.round || t.champion.is_some();
            let (rr, _) = ui.allocate_exact_size(vec2(cw, 26.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(rr, 8.0, if now { GOLD } else if past { Color32::from_white_alpha(30) } else { CARD });
            p.text(rr.center(), Align2::CENTER_CENTER, name, bold(12.0), if now { INK } else if past { Color32::WHITE } else { MUTED });
        }
        let (rr, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
        ui.painter().text(rr.center(), Align2::CENTER_CENTER, TROPHY, FontId::proportional(18.0), if t.champion.is_some() { GOLD } else { MUTED });
    });
    if let Some(c) = t.champion {
        let you = mine.contains(&c);
        egui::Frame::NONE.fill(if you { Color32::from_rgb(0x3a, 0x2a, 0x0a) } else { CARD }).stroke(Stroke::new(1.5, GOLD)).corner_radius(CornerRadius::same(14)).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
            ui.set_width(w - 26.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(TROPHY).size(29.0).color(GOLD));
                ui.label(RichText::new(if you { "CHAMPIONS!".to_string() } else { format!("{} win it", t.names[c as usize]) }).font(anton(28.0)).color(if you { GOLD } else { Color32::WHITE }));
            });
        });
    }
    // where you got to
    for &e in mine {
        if t.champion.is_none() {
            let line = if t.alive(e) { format!("{CHECK} {} · still in", t.names[e as usize]) } else { format!("{} · out after {} win{}", t.names[e as usize], t.wins(e), if t.wins(e) == 1 { "" } else { "s" }) };
            ui.label(RichText::new(line).color(if t.alive(e) { GOOD } else { MUTED }).size(14.0));
        }
    }
    bracket_tree(ui, t, mine);
}

/// The match bet: the pot, big and gold; the kind of bet and the stake (the host picks them); everyone's
/// yes, one by one; and your own I'M IN.
fn bet_card(app: &mut FlunkiApp, ui: &mut Ui, iw: f32, host: bool, my_id: u32, members: &[net::Member]) {
    let Some(b) = app.net.as_ref().map(|n| n.bet.clone()) else { return };
    let my_coins = app.save.coins;
    let players: Vec<&net::Member> = members.iter().filter(|m| m.team < net::SPECTATOR).collect();
    let playing = players.iter().any(|m| m.id == my_id);
    let pot = b.stake * players.len() as u32;
    let t = ui.input(|i| i.time) as f32;
    let frame = egui::Frame::new().fill(Color32::from_rgb(0x22, 0x1b, 0x0a)).stroke(Stroke::new(1.5, if b.stake > 0 { GOLD } else { Color32::from_white_alpha(40) })).corner_radius(CornerRadius::same(16)).inner_margin(egui::Margin::same(12));
    frame.show(ui, |ui| {
        // inside the margins (12 a side) and the border (1.5 a side): no wider than the panel
        let w = iw - 28.0;
        ui.set_width(w);
        ui.set_max_width(w);
        // the pot: a heap of coins (drawn, so they can bob) and the number
        let (r, _) = ui.allocate_exact_size(vec2(w, 58.0), Sense::hover());
        let p = ui.painter();
        if b.stake > 0 {
            p.rect_filled(r, 12.0, Color32::from_rgba_unmultiplied(255, 190, 40, (18.0 + 10.0 * (t * 2.0).sin()) as u8));
        }
        // one big coin, bobbing while there's a bet on
        let cc = pos2(r.left() + 36.0, r.center().y + if b.stake > 0 { (t * 2.5).sin() * 2.0 } else { 0.0 });
        let on = b.stake > 0;
        p.circle_filled(cc, 22.0, if on { Color32::from_rgb(0xa8, 0x70, 0x10) } else { Color32::from_white_alpha(30) });
        p.circle_filled(cc - vec2(0.0, 2.0), 22.0, if on { GOLD } else { Color32::from_white_alpha(45) });
        p.circle_stroke(cc - vec2(0.0, 2.0), 16.0, Stroke::new(1.5, if on { Color32::from_rgb(0xc8, 0x8a, 0x18) } else { Color32::from_white_alpha(60) }));
        p.text(cc - vec2(0.0, 2.0), Align2::CENTER_CENTER, COIN, FontId::proportional(18.0), if on { Color32::from_rgb(0x8a, 0x58, 0x08) } else { MUTED });
        p.text(pos2(r.left() + 80.0, r.top() + 6.0), Align2::LEFT_TOP, "THE POT", bold(12.0), MUTED);
        let headline = if b.stake > 0 { format!("{pot} coins") } else { "No bet".into() };
        p.text(pos2(r.left() + 80.0, r.top() + 22.0), Align2::LEFT_TOP, headline, anton(28.0), if b.stake > 0 { GOLD } else { MUTED });
        p.text(pos2(r.right(), r.top() + 6.0), Align2::RIGHT_TOP, format!("{COIN} you have {my_coins}"), bold(12.0), if b.stake > my_coins { BAD } else { MUTED });
        // the kind of bet and the stake: the host picks, everyone sees
        let kw = (w - 12.0) / 3.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (k, name, what) in net::BET_KINDS {
                let sel = if host { app.bet_kind == k } else { b.kind == k };
                let (r, resp) = ui.allocate_exact_size(vec2(kw, 52.0), if host { Sense::click() } else { Sense::hover() });
                let p = ui.painter();
                p.rect_filled(r, 10.0, if sel { Color32::from_rgba_unmultiplied(255, 190, 40, 50) } else { CARD });
                if sel {
                    p.rect_stroke(r, 10.0, Stroke::new(1.5, GOLD), StrokeKind::Inside);
                }
                p.text(r.left_top() + vec2(8.0, 7.0), Align2::LEFT_TOP, name, bold(14.0), if sel { GOLD } else { Color32::WHITE });
                let g = p.layout(what.to_string(), FontId::proportional(11.0), MUTED, kw - 14.0);
                p.galley(r.left_top() + vec2(8.0, 26.0), g, MUTED);
                if resp.clicked() {
                    app.bet_kind = k;
                }
            }
        });
        if host {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                // narrow buttons: little padding, or "None" alone is wider than its slot
                ui.spacing_mut().button_padding.x = 4.0;
                let sw = ((w - 5.0 * 5.0) / 6.0 - 1.0).floor().max(36.0);
                for c in net::STAKES {
                    let label = if c == 0 { "None".to_string() } else { format!("{c}") };
                    // no lock on the ones you can't afford: it would make them wider than their slot
                    if seg(ui, &label, app.stake == c, false, sw).clicked() && c <= my_coins {
                        app.stake = c;
                    }
                }
            });
        }
        if b.stake == 0 {
            ui.label(RichText::new(if host { "Put a bet on the table: everyone has to say yes to it" } else { "The host can put a bet on the table" }).color(MUTED).size(13.0));
            return;
        }
        ui.label(RichText::new(format!("{} coins each · everyone has to be in", b.stake)).color(GOLD).size(13.0));
        // everyone's yes
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for m in &players {
                let yes = b.agreed.contains(&m.id);
                let txt = format!("{} {}", if yes { CHECK } else { "…" }, m.name);
                let g = ui.painter().layout_no_wrap(txt, bold(13.0), if yes { INK } else { MUTED });
                let (r, _) = ui.allocate_exact_size(g.size() + vec2(18.0, 10.0), Sense::hover());
                ui.painter().rect_filled(r, 12.0, if yes { GOOD } else { Color32::from_white_alpha(18) });
                ui.painter().galley(r.min + vec2(9.0, 5.0), g, Color32::WHITE);
            }
        });
        if playing {
            let mine = b.agreed.contains(&my_id);
            if b.stake > my_coins {
                ui.label(RichText::new(format!("You need {} coins for this bet", b.stake)).color(BAD).size(13.0));
            } else if mine {
                if big(ui, &format!("{CHECK} YOU'RE IN · TAP TO PULL OUT"), false, w).clicked() {
                    app.bet_agree(false);
                }
            } else if big(ui, &format!("{COIN} I'M IN · {} COINS", b.stake), true, w).clicked() {
                app.bet_agree(true);
                audio::ui(Cue::Chime);
            }
        }
    });
}

/// Side bets: anyone (watching too) backs a team; the pool and what it pays, live.
fn side_bets(app: &mut FlunkiApp, ui: &mut Ui, iw: f32, my_id: u32) {
    let Some(b) = app.net.as_ref().map(|n| n.bet.clone()) else { return };
    let my_coins = app.save.coins;
    let pool: u32 = b.sides.iter().map(|s| s.2).sum();
    let mine = b.sides.iter().find(|s| s.0 == my_id).copied();
    label_caps(ui, &format!("Side bets · pool {pool} coins"));
    let cw = (iw - 8.0) / 2.0;
    let mut back = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for t in 0..2u8 {
            let on: u32 = b.sides.iter().filter(|s| s.1 == t).map(|s| s.2).sum();
            let odds = net::side_odds(&b.sides, t);
            let accent = if t == 0 { GOLD } else { BLUE };
            let (r, resp) = ui.allocate_exact_size(vec2(cw, 74.0), Sense::click());
            let p = ui.painter();
            let hot = mine.is_some_and(|m| m.1 == t);
            p.rect_filled(r, 12.0, if hot { fade(accent, 0.22) } else { CARD });
            p.rect_stroke(r, 12.0, Stroke::new(if hot { 2.0 } else { 1.0 }, if hot { accent } else { Color32::from_white_alpha(30) }), StrokeKind::Inside);
            // how the pool leans: a bar along the bottom
            let share = if pool > 0 { on as f32 / pool as f32 } else { 0.5 };
            p.rect_filled(Rect::from_min_size(pos2(r.left() + 10.0, r.bottom() - 12.0), vec2((r.width() - 20.0) * share, 4.0)), 2.0, accent);
            p.text(r.left_top() + vec2(10.0, 8.0), Align2::LEFT_TOP, app.game.teams[t as usize].name, bold(14.0), accent);
            let od = odds.map_or("—".to_string(), |o| format!("×{o:.1}"));
            p.text(r.right_top() + vec2(-10.0, 6.0), Align2::RIGHT_TOP, od, anton(20.0), Color32::WHITE);
            p.text(r.left_top() + vec2(10.0, 30.0), Align2::LEFT_TOP, format!("{on} backed"), FontId::proportional(13.0), MUTED);
            if resp.clicked() {
                back = Some(t);
            }
        }
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(RichText::new("Stake").color(MUTED).size(13.0));
        let sw = ((iw - 50.0 - 4.0 * 6.0) / 4.0).clamp(36.0, 64.0);
        for c in net::SIDE_STAKES.into_iter().filter(|c| *c > 0) {
            if seg(ui, &c.to_string(), app.side_amt == c, false, sw).clicked() && c <= my_coins {
                app.side_amt = c;
            }
        }
    });
    match mine {
        Some((_, t, c)) => {
            let back_odds = net::side_odds(&b.sides, t).unwrap_or(1.0);
            ui.add(egui::Label::new(RichText::new(format!("{COIN} {c} on {} · pays about {:.0}", app.game.teams[t as usize].name, c as f32 * back_odds)).color(GOLD).size(14.0)).wrap());
            if small_btn(ui, "Take back").clicked() {
                app.side_bet(t, 0);
            }
        }
        None => {
            ui.label(RichText::new("Tap a team to back it: the winners' backers share the whole pool").color(MUTED).size(12.0));
        }
    }
    if let Some(t) = back {
        if app.save.online() {
            app.side_bet(t, app.side_amt.min(my_coins));
            audio::ui(Cue::Chime);
        }
    }
}

const LOBBY_HEAD: f32 = 34.0;
const LOBBY_ROW: f32 = 40.0;
fn host_id(app: &FlunkiApp) -> u32 {
    app.net.as_ref().map_or(0, |n| n.host_id)
}
/// `s` cut short with an ellipsis so it fits in `w`.
fn fit(p: &egui::Painter, s: &str, f: FontId, w: f32) -> String {
    if p.layout_no_wrap(s.to_string(), f.clone(), Color32::WHITE).size().x <= w {
        return s.to_string();
    }
    let cs: Vec<char> = s.chars().collect();
    for n in (1..cs.len()).rev() {
        let t: String = cs[..n].iter().collect::<String>().trim_end().to_string() + "…";
        if p.layout_no_wrap(t.clone(), f.clone(), Color32::WHITE).size().x <= w {
            return t;
        }
    }
    "…".into()
}
/// One team in the lobby: its name and how full it is, then a row per person (shirt, name, level,
/// host, connection) and what fills the empty spots. A long name is cut short, never widens the card.
#[allow(clippy::too_many_arguments)]
fn team_card(p: &egui::Painter, r: Rect, t: u8, name: &str, members: &[net::Member], status: &[(u32, u16, u8)], me: u32, host: u32, joinable: bool, hot: bool) {
    let accent = if t == 0 { GOLD } else { BLUE };
    let hs: Vec<&net::Member> = members.iter().filter(|m| m.team == t).collect();
    let mine = hs.iter().any(|m| m.id == me);
    p.rect_filled(r, 14.0, if hot { Color32::from_white_alpha(22) } else { CARD });
    p.rect_stroke(r, 14.0, Stroke::new(if mine { 1.5 } else { 1.0 }, if mine { accent } else { Color32::from_white_alpha(24) }), StrokeKind::Inside);
    // the head: team colour, name, 2/3
    let count = format!("{}/{}", hs.len(), net::TEAM_MAX);
    let cg = p.layout_no_wrap(count, bold(12.0), MUTED);
    let hx = r.left() + 12.0;
    let hy = r.top() + LOBBY_HEAD / 2.0 + 2.0;
    p.circle_filled(pos2(hx + 4.0, hy), 4.0, accent);
    let nw = r.width() - 34.0 - cg.size().x;
    p.text(pos2(hx + 14.0, hy), Align2::LEFT_CENTER, fit(p, &name.to_uppercase(), bold(13.0), nw), bold(13.0), accent);
    p.galley(pos2(r.right() - 10.0 - cg.size().x, hy - cg.size().y / 2.0), cg, MUTED);
    // people with players: a short team shares the spares, see `owner_of`
    let here: Vec<&&net::Member> = hs.iter().filter(|m| !m.away).collect();
    for k in 0..3 {
        let row = Rect::from_min_size(pos2(r.left() + 6.0, r.top() + LOBBY_HEAD + k as f32 * LOBBY_ROW), vec2(r.width() - 12.0, LOBBY_ROW - 4.0));
        let c = pos2(row.left() + 17.0, row.center().y);
        let tx = row.left() + 34.0;
        if let Some(m) = hs.get(k) {
            let you = m.id == me;
            if you {
                p.rect_filled(row, 10.0, Color32::from_rgba_unmultiplied(0xf2, 0xb6, 0x32, 22));
            }
            // their shirt, with their initial on it
            p.circle_filled(c, 12.0, hex_col(save::SWATCHES[m.look[0] as usize % 8]));
            p.circle_stroke(c, 12.0, Stroke::new(1.5, Color32::from_black_alpha(80)));
            let ini: String = m.name.chars().next().map(|ch| ch.to_uppercase().collect()).unwrap_or_default();
            p.text(c, Align2::CENTER_CENTER, ini, bold(12.0), Color32::WHITE);
            // the connection, a dot on the shirt
            let conn = status.iter().find(|s| s.0 == m.id).map_or(net::CONN_GOOD, |s| s.2);
            let dot = if m.away || conn == net::CONN_AWAY { BAD } else if conn == net::CONN_SLOW { WARN } else { GOOD };
            p.circle_filled(c + vec2(9.0, 9.0), 4.0, CARD);
            p.circle_filled(c + vec2(9.0, 9.0), 2.8, dot);
            let tw = row.right() - tx - 4.0;
            let crown = if m.id == host { format!("{CROWN} ") } else { String::new() };
            let nm = fit(p, &format!("{crown}{}", m.name), bold(14.0), tw);
            p.text(pos2(tx, row.top() + 3.0), Align2::LEFT_TOP, nm, bold(14.0), if m.away { MUTED } else { Color32::WHITE });
            let plays = if m.away { 0 } else { (0..3).filter(|i| here.get(i % here.len().max(1)).map_or(false, |x| x.id == m.id)).count() };
            let mut sub = vec![format!("LV {}", m.look[6].max(1))];
            if you {
                sub.insert(0, "You".into());
            }
            if m.away {
                sub = vec!["reconnecting…".into()];
            } else if plays > 1 {
                sub.push(format!("plays {plays}"));
            }
            let sc = if m.away { WARN } else if you { GOLD } else { MUTED };
            p.text(pos2(tx, row.top() + 20.0), Align2::LEFT_TOP, fit(p, &sub.join(" · "), FontId::proportional(11.0), tw), FontId::proportional(11.0), sc);
        } else {
            // an empty spot
            let stroke = Stroke::new(1.0, Color32::from_white_alpha(if joinable && hot { 70 } else { 28 }));
            let pts = [row.left_top(), row.right_top(), row.right_bottom(), row.left_bottom(), row.left_top()];
            for w in pts.windows(2) {
                p.extend(egui::Shape::dashed_line(&[w[0], w[1]], stroke, 4.0, 4.0));
            }
            let (txt, col) = if hs.is_empty() && k == 0 {
                ("Computer plays".to_string(), MUTED)
            } else if joinable && k == hs.len() {
                ("+ Tap to join".to_string(), if hot { Color32::WHITE } else { accent })
            } else {
                ("Open spot".to_string(), Color32::from_white_alpha(90))
            };
            p.text(row.center(), Align2::CENTER_CENTER, fit(p, &txt, FontId::proportional(12.0), row.width() - 8.0), FontId::proportional(12.0), col);
        }
    }
}

// ---------- in a match ----------
/// While aiming: how fast the ball spins, round it on the screen. A thin arc as long as the spin, the way
/// it turns, and three marks going round it at the ball's own pace; gold once it's enough for a curveball.
fn spin_meter(app: &FlunkiApp, p: &egui::Painter) {
    let Some(f) = app.flick.as_ref().filter(|_| app.game.local_aiming() && app.screen == Screen::Playing) else { return };
    let s = f.spin;
    if s.abs() < 0.03 {
        return;
    }
    let fr = full_rect();
    let to = |w: glam::Vec3| app.cam.world_to_screen(w).map(|(x, y)| pos2(fr.left() + x * fr.width(), fr.top() + y * fr.height()));
    let (Some(c), Some(e)) = (to(app.aim_ball), to(app.aim_ball + glam::Vec3::Y * game::BR)) else { return };
    let r = (c.distance(e) + 12.0).clamp(26.0, 140.0);
    let k = s.abs();
    let curve = k >= crate::app::SPIN_CURVE;
    let col = if curve { GOLD } else { Color32::WHITE };
    let a = (0.55 + 0.45 * k).min(1.0);
    // the arc: from the top, the way it spins, as far round as the spin goes
    let dir = -s.signum();
    let n = (48.0 * k).ceil().max(2.0) as usize;
    let pts: Vec<Pos2> = (0..=n).map(|i| {
        let t = -std::f32::consts::FRAC_PI_2 + dir * std::f32::consts::TAU * k * i as f32 / n as f32;
        c + vec2(t.cos(), t.sin()) * r
    }).collect();
    p.circle_stroke(c, r, Stroke::new(1.5, Color32::from_black_alpha(70)));
    // a dark edge under the arc, so it reads on grass and sky alike
    p.add(egui::Shape::line(pts.clone(), Stroke::new(5.5, Color32::from_black_alpha((90.0 * a) as u8))));
    p.add(egui::Shape::line(pts, Stroke::new(3.0, fade(col, a))));
    // the marks, going round with the spin (`spin_vis` turns with it)
    for m in 0..3 {
        let t = -f.spin_vis * 0.5 + m as f32 * std::f32::consts::TAU / 3.0;
        p.circle_filled(c + vec2(t.cos(), t.sin()) * r, 3.5, Color32::from_black_alpha((90.0 * a) as u8));
        p.circle_filled(c + vec2(t.cos(), t.sin()) * r, 2.5, fade(col, a));
    }
}

// The match's HUD has a place for everything, so nothing ever lands on anything else:
// - top left, the score bug (a drill: its count), LIVE and the clock, then what's going on (or the
//   cinematic camera's name) and what's wrong with the connection, down to `TOP_H`;
// - top right, the camera and pause buttons, the ping under them, an idle thrower's clock under that;
// - at the bottom, `controls`: DRINK or the pads in the middle, the round buttons in the corners, up to
//   `BOTTOM_H` (a spectator: their camera panel);
// - between those, stacked from the bottom up (`bottom_line`): the hints, the match's news as a lower
//   third, the chat; the connection's big warning in the middle (the chat makes way for it).
/// How far down the top of the HUD reaches.
const TOP_H: f32 = 168.0;
/// How far up the bottom of the HUD reaches (above the round buttons and DRINK's ring).
const BOTTOM_H: f32 = 200.0;
/// The top right row of buttons: its top, and each button's size.
const BTN_Y: f32 = 12.0;
const BTN: f32 = 44.0;
/// The pause button, top right.
fn pause_btn(sr: Rect) -> Rect {
    Rect::from_min_size(pos2(sr.right() - 12.0 - BTN, sr.top() + BTN_Y), vec2(BTN, BTN))
}
/// The cinematic camera's button, left of pause.
pub(crate) fn cine_btn(sr: Rect) -> Rect {
    pause_btn(sr).translate(vec2(-BTN - 8.0, 0.0))
}
/// AR on and off, left of the camera button (and the button to move the match under it); on a narrow
/// screen, where that would touch the score bug, a row lower, clear of the ping.
pub(crate) fn ar_btn(sr: Rect) -> Rect {
    let r = cine_btn(sr).translate(vec2(-BTN - 8.0, 0.0));
    if r.left() - sr.left() >= 232.0 {
        return r;
    }
    Rect::from_min_size(pos2(sr.right() - 12.0 - 80.0 - BTN, sr.top() + BTN_Y + BTN + 8.0), vec2(BTN, BTN))
}
/// AR: what to do next, or what's wrong.
fn ar_hint(app: &FlunkiApp) -> Option<(String, bool)> {
    use crate::ar::Status;
    let a = app.ar.as_ref()?;
    Some(match a.status {
        Status::Starting => ("Starting the camera…".into(), false),
        Status::Denied => ("AR needs the camera: allow it in the phone's settings".into(), true),
        Status::Installing => ("Install Google Play Services for AR, then come back".into(), false),
        Status::Unsupported => ("This phone can't do AR".into(), true),
        Status::CamError => ("The camera won't start: is another app using it?".into(), true),
        // the big card in the middle says what to do (`ar_prompt`)
        Status::Scanning => return None,
        // ARCore's reasons: insufficient light, excessive motion, insufficient features, camera unavailable
        Status::Lost(2) => ("Too dark to see the room".into(), true),
        Status::Lost(3) => ("Moving too fast: slow down".into(), true),
        Status::Lost(4) => ("Can't see enough of the room: point at something with detail".into(), true),
        Status::Lost(5) => ("The camera went away".into(), true),
        Status::Lost(_) => ("Finding the room again…".into(), true),
        Status::Tracking => return None,
    })
}
/// AR: what to do now, big, in the middle of the screen: finding the floor, putting the match down, moving it.
fn ar_prompt(app: &FlunkiApp, p: &egui::Painter, sr: Rect) {
    use crate::ar::{Mode, Status};
    let Some(a) = app.ar.as_ref() else { return };
    let (head, lines, tap): (&str, &[&str], bool) = match (a.status, a.mode) {
        (Status::Scanning, _) => ("FINDING THE FLOOR", &["Point the phone at the floor", "and move it slowly from side to side"], false),
        (Status::Tracking, Mode::Stand) => ("TAP TO START HERE", &["You stand on your player's spot", "Face where the bottle should go"], true),
        (Status::Tracking, Mode::Edit) => ("MOVE THE PITCH", &["Drag it · pinch to resize · twist to turn", "It stays on the floor or a table"], true),
        _ => return,
    };
    let pulse = 0.5 + 0.5 * (app.time as f32 * 4.0).sin();
    // under the AR buttons' column, over the middle of the screen
    let c = pos2(sr.center().x, (sr.top() + sr.height() * 0.48).max(sr.top() + 360.0));
    let w = (sr.width() - 40.0).min(340.0);
    let r = Rect::from_center_size(c, vec2(w, if tap { 150.0 } else { 112.0 }));
    p.rect_filled(r, 14.0, Color32::from_rgba_unmultiplied(0x0f, 0x2a, 0x1c, 215));
    p.rect_stroke(r, 14.0, Stroke::new(2.0, fade(GOLD, 0.5 + 0.5 * pulse)), StrokeKind::Inside);
    let f = anton(28.0);
    p.text(pos2(c.x, r.top() + 30.0), Align2::CENTER_CENTER, fit(p, head, f.clone(), w - 24.0), f, GOLD);
    for (i, l) in lines.iter().enumerate() {
        p.text(pos2(c.x, r.top() + 62.0 + i as f32 * 20.0), Align2::CENTER_CENTER, *l, FontId::proportional(15.0), Color32::WHITE);
    }
    if tap {
        // a finger tapping: a dot and a ring that grows out of it
        let tc = pos2(c.x, r.bottom() - 26.0);
        let k = (app.time as f32 * 1.2).fract();
        p.circle_stroke(tc, 8.0 + 14.0 * k, Stroke::new(2.5, fade(Color32::WHITE, 1.0 - k)));
        p.circle_filled(tc, 8.0, Color32::WHITE);
    } else {
        // searching: three dots
        for i in 0..3 {
            let on = ((app.time as f32 * 2.5) as i32).rem_euclid(3) == i;
            p.circle_filled(pos2(c.x - 16.0 + i as f32 * 16.0, r.bottom() - 20.0), 4.5, if on { GOLD } else { fade(Color32::WHITE, 0.4) });
        }
    }
}
/// The lowest the stack of hints, news and chat may come down to.
fn bottom_line(app: &FlunkiApp, ctx: &egui::Context, sr: Rect) -> f32 {
    let mut y = sr.bottom() - BOTTOM_H;
    if app.spectating() {
        // the camera panel, as tall as it was last frame
        if let Some(r) = ctx.memory(|m| m.area_rect(egui::Id::new("specbar"))) {
            y = y.min(r.top() - 10.0);
        }
    }
    y
}

fn hud(app: &mut FlunkiApp, ctx: &egui::Context, p: &egui::Painter, sr: Rect) {
    // TV graphics: the bar on a sweep between shots
    menu_whip(app, p);
    spin_meter(app, p);
    // cinematic: nothing but the score bug and the news (with TV graphics on), DRINK and the run pads (and
    // the camera button, faded, to get out)
    let clean = app.cine_clean() && app.screen == Screen::Playing;
    let tv = !clean || app.save.settings.broadcast;
    kickoff(app, p, sr);
    // the kick-off: only the match-up while the camera tours the pitch, then the rest comes in
    let k = hud_in(app);
    if k <= 0.0 {
        return;
    }
    let mut hp = p.clone();
    hp.multiply_opacity(k);
    let p = &hp;
    if tv {
        score_bug(app, p, sr, clean);
    }
    if !clean {
        nametags(app, p, sr);
        bubbles(app, p, sr);
    }
    let big = net_hud(app, p, sr);
    // the stack over the controls, from the bottom up
    let mut y = bottom_line(app, ctx, sr);
    if app.screen == Screen::Playing {
        ar_prompt(app, p, sr);
        if let Some((txt, warn)) = ar_hint(app) {
            y = hint_pill(p, sr, y, txt, warn) - 6.0;
        }
    }
    if !clean {
        let mut pills: Vec<(String, bool)> = Vec::new();
        let g = &app.game;
        if g.local_aiming() && app.screen == Screen::Playing && !app.ar_placing() {
            let spin = app.flick.as_ref().map_or(0.0, |f| f.spin);
            let curve = spin.abs() >= crate::app::SPIN_CURVE;
            let txt = if curve {
                format!("Curveball: bends {}, aim {}", if spin > 0.0 { "left" } else { "right" }, if spin > 0.0 { "right" } else { "left" })
            } else if spin.abs() > 0.08 {
                "More circles, more spin · it runs down if you wait".to_string()
            } else {
                "Flick up to throw · circle the ball for spin".to_string()
            };
            pills.push((txt, curve));
        } else if g.state == State::Aim && g.mode == Mode::Online && !g.my_players[g.turn][g.teams[g.turn].idx] {
            let who = app.net.as_ref().and_then(|n| n.owner(g.turn, g.teams[g.turn].idx)).map(|m| m.name.clone()).unwrap_or_default();
            if !who.is_empty() {
                pills.push((format!("{who} is aiming…"), false));
            }
        } else if let Some(txt) = team_hint(app) {
            pills.push((txt, false));
        }
        for c in app.controls(sr) {
            if let CtlKind::Pad(t, Foot::R) = c.kind {
                pills.push((pad_hint(app, t), false));
            }
        }
        if let Some((txt, _)) = &app.hint {
            pills.push((txt.clone(), false));
        }
        // your own player is behind the camera while you aim: what they say shows here instead
        for b in &app.bubbles {
            if app.game.my_players[b.t][b.i] && bubble_at(app, sr, b.t, b.i).is_none() {
                pills.push((format!("You: {}", b.say()), false));
            }
        }
        for (txt, warn) in pills {
            y = hint_pill(p, sr, y, txt, warn) - 6.0;
        }
    }
    if tv {
        y = lower_third(app, p, sr, y);
    }
    controls(app, p, sr);
    if !clean {
        if app.game.mode == Mode::Online || matches!(app.game.mode, Mode::Cpu | Mode::Hot) && app.game.train.is_none() && app.game.tut.is_none() {
            match_cams(app, ctx, sr);
        }
        if app.menu != MatchMenu::Chat && !big {
            chat_feed(app, p, sr, y);
        }
        if let Some(t) = app.game.tut {
            coach(app, ctx, sr, t);
        }
        match app.menu {
            MatchMenu::Chat => qm_panel(app, ctx, sr),
            MatchMenu::Emotes => emote_panel(app, ctx, sr),
            MatchMenu::None => {}
        }
        if app.screen == Screen::Playing {
            let r = pause_btn(sr);
            egui::Area::new(egui::Id::new("pausebtn")).fixed_pos(r.min).show(ctx, |ui| {
                ui.multiply_opacity(k);
                let b = egui::Button::new("").fill(PANEL).corner_radius(CornerRadius::same((BTN / 2.0) as u8)).min_size(r.size());
                let r = ui.add(b);
                // two bars, drawn: not every phone's fonts have a pause sign
                let c = r.rect.center();
                for dx in [-4.5, 4.5] {
                    ui.painter().rect_filled(Rect::from_center_size(c + vec2(dx, 0.0), vec2(5.0, 15.0)), 1.5, ui.visuals().text_color());
                }
                if r.clicked() {
                    app.screen = Screen::Paused;
                }
            });
        }
    }
}

/// Speech bubbles over heads (yours, behind the camera, is a pill in `hud`'s stack instead).
fn bubbles(app: &FlunkiApp, p: &egui::Painter, sr: Rect) {
    for b in &app.bubbles {
        let Some(pos) = bubble_at(app, sr, b.t, b.i) else { continue };
        let a = (b.life / 0.35).min(1.0);
        let gal = if b.text.is_some() { p.layout(b.say().to_string(), FontId::proportional(15.0), fade(INK, a), 220.0) } else { p.layout_no_wrap(b.say().to_string(), FontId::proportional(15.0), fade(INK, a)) };
        let r = Rect::from_center_size(pos - vec2(0.0, 22.0 + gal.size().y / 2.0), gal.size() + vec2(20.0, 12.0));
        p.rect_filled(r, 12.0, fade(Color32::from_rgb(0xfd, 0xfa, 0xf0), a));
        p.add(egui::Shape::convex_polygon(vec![pos2(pos.x - 7.0, r.bottom() - 1.0), pos2(pos.x + 7.0, r.bottom() - 1.0), pos2(pos.x, r.bottom() + 9.0)], fade(Color32::from_rgb(0xfd, 0xfa, 0xf0), a), Stroke::NONE));
        p.galley(r.min + vec2(10.0, 6.0), gal, INK);
    }
}
/// Where someone's head is on screen, if it is (and not right behind the camera).
fn bubble_at(app: &FlunkiApp, sr: Rect, t: usize, i: usize) -> Option<Pos2> {
    let head = app.heads[t][i];
    if app.cam.pos.distance(head) < 1.2 {
        return None;
    }
    let fr = full_rect();
    app.cam.world_to_screen(head).map(|(x, y)| pos2(fr.left() + x * fr.width(), fr.top() + y * fr.height())).filter(|p| sr.contains(*p))
}

/// A slanted bar (leaning right, like the broadcast's): `x`, `y` its bottom-left, `w`, `h` its size.
fn tv_bar(p: &egui::Painter, x: f32, y: f32, w: f32, h: f32, col: Color32) -> Rect {
    let lean = h * 0.3;
    p.add(egui::Shape::convex_polygon(vec![pos2(x + lean, y - h), pos2(x + w + lean, y - h), pos2(x + w, y), pos2(x, y)], col, Stroke::NONE));
    Rect::from_min_max(pos2(x, y - h), pos2(x + w + lean, y))
}
/// What a team is called in a match on this screen: yours by your name (online, the names of the people
/// on it), the other one by the team's name.
fn team_name(app: &FlunkiApp, t: usize) -> String {
    let g = &app.game;
    if g.mode == Mode::Hot || g.my_team != Some(t) {
        return g.teams[t].name.to_string();
    }
    if let Some(n) = app.net.as_ref().filter(|_| g.mode == Mode::Online) {
        let names: Vec<&str> = n.members.iter().filter(|m| m.team as usize == t).map(|m| m.name.as_str()).collect();
        if !names.is_empty() {
            return names.join(" & ");
        }
    }
    let me = app.save.profile.name.trim();
    if me.is_empty() { g.teams[t].name.to_string() } else { me.to_string() }
}
/// The short name a broadcast's score bug gives a team.
fn tv_short(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().filter(|w| !matches!(w.to_lowercase().as_str(), "de" | "die" | "fc" | "&")).collect();
    let w = words.first().copied().unwrap_or(name);
    w.chars().filter(|c| c.is_alphanumeric()).take(3).collect::<String>().to_uppercase()
}
const TV_GREEN: Color32 = Color32::from_rgba_premultiplied(0x0e, 0x27, 0x1a, 235);
/// The widest a bar in the top left may be: clear of the buttons and the clocks on the right.
fn tv_room(sr: Rect) -> f32 {
    sr.width() - 24.0 - 64.0
}

/// The top left, TV style: the score bug (each team's short name and how many beers it has left, LIVE and
/// the match's clock; a drill: what it counts), then what's going on in words, or the cinematic camera's
/// name when it's just cut.
fn score_bug(app: &FlunkiApp, p: &egui::Painter, sr: Rect, clean: bool) {
    let g = &app.game;
    let green = TV_GREEN;
    let x = sr.left() + 12.0;
    if let Some((k, v)) = g.drill_hud() {
        let r = tv_bar(p, x, sr.top() + 30.0, p.layout_no_wrap(k.to_uppercase(), bold(12.0), INK).size().x + 24.0, 18.0, GOLD);
        p.text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, k.to_uppercase(), bold(12.0), INK);
        let f = anton(22.0);
        let v = fit(p, &v, f.clone(), tv_room(sr) - 30.0);
        let gal = p.layout_no_wrap(v, f, Color32::WHITE);
        let r = tv_bar(p, x, sr.top() + 66.0, gal.size().x + 28.0, 34.0, green);
        p.galley(pos2(r.left() + 14.0, r.center().y - gal.size().y / 2.0), gal, Color32::WHITE);
    } else {
        let y = sr.top() + 46.0;
        let row = |p: &egui::Painter, t: usize, y: f32| {
            let accent = if t == 0 { GOLD } else { BLUE };
            let mine = g.my_team == Some(t) && g.mode != Mode::Hot;
            tv_bar(p, x, y, 8.0, 34.0, accent);
            // your own team's row a shade lighter
            tv_bar(p, x + 8.0, y, 178.0, 34.0, if mine { Color32::from_rgba_premultiplied(0x1d, 0x45, 0x30, 240) } else { green });
            p.text(pos2(x + 24.0, y - 17.0), Align2::LEFT_CENTER, tv_short(&team_name(app, t)), anton(24.0), Color32::WHITE);
            // three beers: full, being drunk, done
            for i in 0..3 {
                let b = g.teams[t].beers[i];
                let c = pos2(x + 96.0 + i as f32 * 21.0, y - 17.0);
                let r = Rect::from_center_size(c, vec2(12.0, 21.0));
                p.rect_stroke(r, 2.5, Stroke::new(1.2, Color32::from_white_alpha(120)), StrokeKind::Inside);
                let left = if g.teams[t].out[i] { 0.0 } else { (b - (b - 1e-6).floor()).clamp(0.0, 1.0) };
                if left > 0.0 {
                    p.rect_filled(Rect::from_min_max(pos2(r.left() + 1.5, r.bottom() - 1.5 - (r.height() - 3.0) * left), pos2(r.right() - 1.5, r.bottom() - 1.5)), 1.5, if b > 1.0 { BAD } else { accent });
                }
            }
            if g.teams[t].straf > 0 {
                p.text(pos2(x + 170.0, y - 17.0), Align2::CENTER_CENTER, format!("+{}", g.teams[t].straf), bold(15.0), BAD);
            }
            // whose turn: a small marker
            if g.turn == t && !matches!(g.state, State::Over | State::Menu) {
                p.circle_filled(pos2(x + 196.0, y - 17.0), 4.5, Color32::WHITE);
            }
        };
        row(p, 0, y);
        row(p, 1, y + 35.0);
        // LIVE and the clock under it
        let r = tv_bar(p, x, y + 65.0, 56.0, 24.0, BAD);
        p.text(r.center() + vec2(1.0, 0.0), Align2::CENTER_CENTER, "LIVE", bold(15.0), Color32::WHITE);
        let secs = g.clock.max(0.0) as u32;
        let r2 = tv_bar(p, x + 58.0, y + 65.0, 76.0, 24.0, green);
        p.text(r2.center(), Align2::CENTER_CENTER, format!("{}:{:02}", secs / 60, secs % 60), bold(17.0), Color32::WHITE);
    }
    // under it: the cinematic camera's name for a moment after a cut, or what's going on
    let by = sr.top() + 140.0;
    let cam = app.cine.as_ref().filter(|_| !app.spectating()).map(|c| (c.shot.name(), (1.0 - c.t / 2.5).clamp(0.0, 1.0))).filter(|c| c.1 > 0.0);
    if let Some((name, a)) = cam {
        let gal = p.layout_no_wrap(format!("{VIDEO}  {}", name.to_uppercase()), bold(12.0), Color32::WHITE);
        let r = tv_bar(p, x, by, gal.size().x + 24.0, 22.0, fade(green, a));
        p.galley(pos2(r.left() + 12.0, r.center().y - gal.size().y / 2.0), gal, fade(Color32::WHITE, a));
    } else if !clean {
        let st = g.status_text();
        if !st.is_empty() {
            let f = bold(13.0);
            let gal = p.layout_no_wrap(fit(p, &st, f.clone(), tv_room(sr) - 30.0), f, Color32::WHITE);
            let r = tv_bar(p, x, by, gal.size().x + 24.0, 22.0, green);
            p.galley(pos2(r.left() + 12.0, r.center().y - gal.size().y / 2.0), gal, Color32::WHITE);
        }
    }
}

/// The match's news (the game's banners) as a lower third sliding in, its bottom at `y`; returns how far
/// up it reaches (`y` when there's none).
fn lower_third(app: &FlunkiApp, p: &egui::Painter, sr: Rect, y: f32) -> f32 {
    let Some((b, age)) = &app.banner else { return y };
    let ein = 1.0 - (1.0 - (age / 0.3).clamp(0.0, 1.0)).powi(3);
    let out = ((age - b.dur) / 0.3).clamp(0.0, 1.0);
    let slide = -(320.0) * (1.0 - ein) - 320.0 * out;
    // the title's bar, and the line under it overlapping it a little
    let by = y - 26.0;
    let f = anton(24.0);
    let tg = p.layout_no_wrap(fit(p, &b.title.to_uppercase(), f.clone(), sr.width() - 60.0), f, INK);
    let tw = tg.size().x + 28.0;
    let r = tv_bar(p, sr.left() + 12.0 + slide, by, tw, 36.0, if b.straf { BAD } else { GOLD });
    p.galley(pos2(r.left() + 14.0, r.center().y - tg.size().y / 2.0), tg, INK);
    if !b.sub.is_empty() {
        let f = bold(14.0);
        let sg = p.layout_no_wrap(fit(p, &b.sub, f.clone(), sr.width() - 64.0), f, Color32::WHITE);
        let r2 = tv_bar(p, sr.left() + 12.0 + slide * 1.15, by + 26.0, sg.size().x + 30.0, 26.0, TV_GREEN);
        p.galley(pos2(r2.left() + 14.0, r2.center().y - sg.size().y / 2.0), sg, Color32::WHITE);
    }
    by - 36.0 - 8.0
}

/// How far the HUD has come in (0…1): nothing of it during the kick-off's tour, then it fades in as play starts.
fn hud_in(app: &FlunkiApp) -> f32 {
    if app.intro_t < 0.0 || app.screen != Screen::Playing {
        return 1.0;
    }
    let k = ((app.intro_t - (game::KICKOFF - 0.5)) / 0.8).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

/// TV graphics at kick-off: the match-up. Each team's name on a slanted bar coming in from its side, VS
/// between them, the arena under it; then all of it slides away.
fn kickoff(app: &FlunkiApp, p: &egui::Painter, sr: Rect) {
    let t = app.intro_t;
    if t < 0.0 || !app.save.settings.broadcast {
        return;
    }
    let g = &app.game;
    let ein = |d: f32| 1.0 - (1.0 - ((t - d) / 0.4).clamp(0.0, 1.0)).powi(3);
    let out = ((t - (game::KICKOFF - 0.8)) / 0.45).clamp(0.0, 1.0);
    let out = out * out;
    let green = Color32::from_rgba_unmultiplied(0x0f, 0x2a, 0x1c, 240);
    let w = (sr.width() * 0.78).min(360.0);
    let cy = (sr.top() + sr.height() * 0.3).max(sr.top() + TOP_H + 52.0);
    let f = anton(28.0);
    // team A from the left, team B from the right
    let xa = sr.left() - w + (sr.center().x - 20.0 - (sr.left() - w)) * ein(0.0) - (w + 60.0) * out;
    let ra = tv_bar(p, xa + 20.0 - w, cy, w, 44.0, green);
    tv_bar(p, ra.right() - 16.0, cy, 8.0, 44.0, GOLD);
    p.text(pos2(ra.right() - 26.0, cy - 22.0), Align2::RIGHT_CENTER, fit(p, &team_name(app, 0).to_uppercase(), f.clone(), w - 40.0), f.clone(), Color32::WHITE);
    let xb = sr.right() + w - (sr.right() + w - (sr.center().x + 20.0)) * ein(0.1) + (w + 60.0) * out;
    let rb = tv_bar(p, xb - 20.0, cy + 50.0, w, 44.0, green);
    tv_bar(p, rb.left() + 4.0, cy + 50.0, 8.0, 44.0, BLUE);
    p.text(pos2(rb.left() + 26.0, cy + 28.0), Align2::LEFT_CENTER, fit(p, &team_name(app, 1).to_uppercase(), f.clone(), w - 40.0), f, Color32::WHITE);
    // VS, and where
    let a = ein(0.3) * (1.0 - out);
    if a > 0.0 {
        p.circle_filled(pos2(sr.center().x, cy + 3.0), 22.0, fade(GOLD, a));
        p.text(pos2(sr.center().x, cy + 3.0), Align2::CENTER_CENTER, "VS", anton(20.0), fade(INK, a));
        let arena = app.match_arena.name().to_uppercase();
        let ga = p.layout_no_wrap(arena, bold(14.0), Color32::WHITE);
        let r = Rect::from_center_size(pos2(sr.center().x, cy + 76.0), ga.size() + vec2(24.0, 10.0));
        p.rect_filled(r, 4.0, fade(GOLD, a));
        p.galley(r.center() - ga.size() / 2.0, ga, fade(INK, a));
    }
}

/// Online, with teammates: when it's their runner or their beer and not yours, say so instead of nothing.
fn team_hint(app: &FlunkiApp) -> Option<String> {
    let g = &app.game;
    let n = app.net.as_ref().filter(|_| g.mode == Mode::Online && app.screen == Screen::Playing)?;
    let t = g.my_team?;
    let names = |is: &[usize]| {
        let mut v: Vec<String> = Vec::new();
        for &i in is {
            if let Some(m) = n.owner(t, i).filter(|m| m.id != n.id) {
                if !v.contains(&m.name) {
                    v.push(m.name.clone());
                }
            }
        }
        v.join(" & ")
    };
    if g.state == State::Run && g.hitter == Some(1 - t) && g.run_phase_active() && !app.show_pads(t) {
        let (_, a, b) = g.runners()?;
        let who = names(&[Some(a), b].into_iter().flatten().collect::<Vec<_>>());
        return (!who.is_empty()).then(|| format!("{who} {} · cheer them on!", if who.contains('&') { "run" } else { "runs" }));
    }
    if g.false_start_window(t) && !app.show_pads(t) {
        let tm = &g.teams[t];
        let who = names(&[Some(tm.runner_idx()), tm.runner2_idx()].into_iter().flatten().collect::<Vec<_>>());
        return (!who.is_empty()).then(|| format!("If they hit, {who} {}", if who.contains('&') { "run" } else { "runs" }));
    }
    if g.can_drink(t) && !app.show_drink(t) {
        return Some("Your beer is empty · your teammates drink on".into());
    }
    None
}

/// Online: a name over every player, so you can see who plays whom and which ones are yours. The name
/// goes with its person: someone who drops out is covered by a teammate (their name) or the computer.
fn nametags(app: &FlunkiApp, p: &egui::Painter, sr: Rect) {
    let g = &app.game;
    let Some(n) = app.net.as_ref().filter(|_| g.mode == Mode::Online && g.mirror && app.screen == Screen::Playing) else { return };
    let fr = full_rect();
    // where each head is on screen, first: a name is never wider than the room to its neighbours
    let mut at: Vec<(usize, usize, Pos2)> = Vec::new();
    for t in 0..2 {
        for i in 0..3 {
            let head = app.heads[t][i];
            // your own thrower is right behind the camera while you aim
            if !g.teams[t].players[i].visible || app.bubbles.iter().any(|b| b.t == t && b.i == i) || app.cam.pos.distance(head) < 1.6 {
                continue;
            }
            if let Some(q) = app.cam.world_to_screen(head).map(|(x, y)| pos2(fr.left() + x * fr.width(), fr.top() + y * fr.height())).filter(|q| sr.contains(*q)) {
                at.push((t, i, q));
            }
        }
    }
    for &(t, i, pos) in &at {
        let room = at.iter().filter(|o| (o.0, o.1) != (t, i) && (o.2.y - pos.y).abs() < 22.0).map(|o| (o.2.x - pos.x).abs() - 6.0).fold(150.0f32, f32::min).max(30.0);
        let accent = if t == 0 { GOLD } else { BLUE };
        let mine = g.my_players[t][i];
        let (txt, fill, col) = match n.owner(t, i) {
            _ if mine => ("YOU".to_string(), GOLD, INK),
            Some(m) => (m.name.clone(), PANEL, Color32::WHITE),
            None => ("CPU".to_string(), Color32::from_black_alpha(150), MUTED),
        };
        // done: off the pitch, the name stays but steps back
        let a = if g.teams[t].out[i] { 0.45 } else { 1.0 };
        let pad = if mine { 14.0 } else { 20.0 };
        let gal = p.layout_no_wrap(fit(p, &txt, bold(13.0), room - pad), bold(13.0), fade(col, a));
        let r = Rect::from_center_size(pos - vec2(0.0, 14.0 + gal.size().y / 2.0), gal.size() + vec2(pad, 6.0));
        p.rect_filled(r, r.height() / 2.0, fade(fill, a));
        if !mine {
            // the team's colour, as a dot in front of the name
            p.circle_filled(r.left_center() + vec2(7.0, 0.0), 3.0, fade(accent, a));
        }
        p.add(egui::Shape::convex_polygon(vec![pos2(pos.x - 5.0, r.bottom() - 1.0), pos2(pos.x + 5.0, r.bottom() - 1.0), pos2(pos.x, r.bottom() + 5.0)], fade(fill, a), Stroke::NONE));
        p.galley(r.min + vec2(if mine { 7.0 } else { 13.0 }, 3.0), gal, fade(col, a));
    }
}

/// Every line of advice sits in the same place above the controls.
/// A hint, centred, its bottom at `y`; returns its top.
fn hint_pill(p: &egui::Painter, sr: Rect, y: f32, txt: String, warn: bool) -> f32 {
    let f = FontId::proportional(14.0);
    let gal = p.layout_no_wrap(fit(p, &txt, f.clone(), sr.width() - 46.0), f, if warn { INK } else { Color32::WHITE });
    let r = Rect::from_center_size(pos2(sr.center().x, y - (gal.size().y + 10.0) / 2.0), gal.size() + vec2(22.0, 10.0));
    p.rect_filled(r, 12.0, if warn { WARN } else { PANEL });
    p.galley(r.min + vec2(11.0, 5.0), gal, Color32::WHITE);
    r.top()
}
/// What the run pads of team `t` say.
fn pad_hint(app: &FlunkiApp, t: usize) -> String {
    let g = &app.game;
    let Some(k) = app.lead(t) else { return String::new() };
    let rc = &g.teams[t].rc[k];
    if g.false_start_window(t) {
        "Wait for the hit…".to_string()
    } else if rc.msg_t > 0.0 {
        rc.msg.clone()
    } else if g.mode == Mode::Hot {
        format!("{}: run!", g.teams[t].name)
    } else {
        "Tap L and R in turn".to_string()
    }
}

/// The connection, always in view during an online match: a small ping chip, and in words whenever
/// something is wrong with it, whether that's your connection or someone else's. Returns whether the big
/// warning in the middle is up.
fn net_hud(app: &FlunkiApp, p: &egui::Painter, sr: Rect) -> bool {
    let g = &app.game;
    let Some(n) = app.net.as_ref().filter(|_| g.mirror) else { return false };
    let link = n.link(g.pred.snap_age, true);
    let (dot, ms) = match link {
        Link::Good => (GOOD, format!("{:.0} ms", n.rtt * 1000.0)),
        Link::Slow => (WARN, format!("{:.0} ms", n.rtt * 1000.0)),
        Link::Stalled => (WARN, "…".to_string()),
        Link::Reconnecting => (BAD, "offline".to_string()),
    };
    // under the buttons, top right
    let gal = p.layout_no_wrap(ms, FontId::proportional(11.0), Color32::WHITE);
    let s = gal.size() + vec2(26.0, 6.0);
    let r = Rect::from_min_size(pos2(sr.right() - 12.0 - s.x, sr.top() + BTN_Y + BTN + 8.0), s);
    p.rect_filled(r, 8.0, PANEL);
    p.circle_filled(r.left_center() + vec2(9.0, 0.0), 3.5, dot);
    p.galley(r.min + vec2(18.0, 3.0), gal, Color32::WHITE);
    // what's the matter, in words
    let pause = g.net_pause.map(|(who, left)| (n.name_of(who), left));
    let (title, sub, col): (String, String, Color32) = match (&link, pause) {
        (Link::Reconnecting, _) => {
            let tries = n.reconnect.as_ref().map_or(0, |r| r.tries);
            ("Connection lost".into(), format!("Reconnecting… try {tries}. The match waits a little for you."), BAD)
        }
        (_, Some((who, left))) if left > 2.0 || n.members.iter().any(|m| m.name == who && m.away) => (format!("Waiting for {who}"), format!("Their connection dropped · going on in {left:.0} s"), WARN),
        (_, Some(_)) => ("Get ready".into(), "The match goes on…".into(), GOOD),
        (Link::Stalled, None) => ("Connection trouble".into(), format!("Nothing from the server for {:.0} s", g.pred.snap_age), WARN),
        (Link::Slow, None) => (String::new(), "Slow connection: things may lag a little".into(), WARN),
        (Link::Good, None) => {
            let slow: Vec<String> = n.status.iter().filter(|(id, _, c)| *c == net::CONN_SLOW && *id != n.id).map(|(id, _, _)| n.name_of(*id)).collect();
            let away: Vec<String> = n.members.iter().filter(|m| m.away).map(|m| m.name.clone()).collect();
            if !away.is_empty() {
                (String::new(), format!("{} reconnecting…", away.join(", ")), WARN)
            } else if !slow.is_empty() {
                (String::new(), format!("{} has a slow connection", slow.join(", ")), MUTED)
            } else {
                (String::new(), String::new(), MUTED)
            }
        }
    };
    let big = !title.is_empty();
    if big {
        let tg = p.layout_no_wrap(title, anton(28.0), col);
        let sg = p.layout_no_wrap(sub, FontId::proportional(14.0), Color32::WHITE);
        let w = tg.size().x.max(sg.size().x) + 32.0;
        let box_r = Rect::from_center_size(pos2(sr.center().x, sr.top() + sr.height() * 0.40), vec2(w, 72.0));
        p.rect_filled(box_r, 14.0, PANEL);
        p.galley(pos2(box_r.center().x - tg.size().x / 2.0, box_r.top() + 8.0), tg, col);
        p.galley(pos2(box_r.center().x - sg.size().x / 2.0, box_r.top() + 46.0), sg, Color32::WHITE);
    } else if !sub.is_empty() {
        // the last line of the top left
        let f = FontId::proportional(13.0);
        let gal = p.layout_no_wrap(fit(p, &sub, f.clone(), tv_room(sr) - 24.0), f, col);
        let r = tv_bar(p, sr.left() + 12.0, sr.top() + TOP_H - 4.0, gal.size().x + 20.0, 20.0, PANEL);
        p.galley(pos2(r.left() + 10.0, r.center().y - gal.size().y / 2.0), gal, col);
    }
    // an idle thrower's clock, under the ping
    if g.state == State::Aim && g.net_aim_left >= 0.0 && g.net_aim_left < 10.0 {
        let gal = p.layout_no_wrap(format!("{:.0}", g.net_aim_left.ceil()), anton(26.0), BAD);
        let c = pos2(sr.right() - 12.0 - 22.0, sr.top() + BTN_Y + BTN + 30.0 + 22.0);
        p.circle_filled(c, 22.0, PANEL);
        p.galley(c - gal.size() / 2.0, gal, BAD);
    }
    big
}

/// How many straight pieces an arc of this radius and angle needs to look round: one every 1.5 points.
fn arc_steps(radius: f32, angle: f32) -> usize {
    ((radius * angle.abs() / 1.5).ceil() as usize).clamp(8, 512)
}

/// The beer in DRINK's glass: everything in a circle (`inner` round `cen`) below a surface at `level`
/// rocking by `rock`, and a head of foam along it. The surface is a smooth function of x, sampled closer
/// together towards the glass's sides, and meets the glass exactly (found by halving), so it reaches the
/// edge at any level and nothing pops in or out as it goes down.
#[allow(clippy::too_many_arguments)]
fn beer_in_glass(p: &egui::Painter, cen: Pos2, inner: f32, level: f32, rock: f32, now: f32, top_c: Color32, bot_c: Color32) {
    let surf = |x: f32| {
        let u = (x - cen.x) / inner;
        level + (now * 3.1 + u * 7.7).sin() * rock + (now * 1.7 - u * 4.3).sin() * rock * 0.5
    };
    let half = |x: f32| (inner * inner - (x - cen.x) * (x - cen.x)).max(0.0).sqrt();
    // where the surface is, against the glass: < 0 above its top, > 0 below its bottom, 0 in between
    let side = |x: f32| {
        let (y, h) = (surf(x), half(x));
        if y < cen.y - h { y - (cen.y - h) } else if y > cen.y + h { y - (cen.y + h) } else { 0.0 }
    };
    let n = 96;
    let mut xs: Vec<f32> = (0..=n).map(|j| cen.x - inner * (std::f32::consts::PI * j as f32 / n as f32).cos()).collect();
    // add the exact points where the surface meets the glass
    let mut extra = Vec::new();
    for w in xs.windows(2) {
        let (a, b) = (w[0], w[1]);
        for want in [-1.0f32, 1.0] {
            // the surface crosses the glass's top (want -1) or bottom (want 1) between a and b
            let out = |x: f32| side(x) * want > 0.0;
            if out(a) != out(b) {
                let (mut lo, mut hi) = (a, b);
                for _ in 0..20 {
                    let m = 0.5 * (lo + hi);
                    if out(m) == out(lo) { lo = m } else { hi = m }
                }
                extra.push(0.5 * (lo + hi));
            }
        }
    }
    xs.extend(extra);
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut m = egui::Mesh::default();
    let mut foam: Vec<Pos2> = Vec::new();
    let mut edge: Vec<Pos2> = Vec::new();
    for (i, &x) in xs.iter().enumerate() {
        let h = half(x);
        let bottom = cen.y + h;
        let y = surf(x);
        let top = y.clamp(cen.y - h, bottom);
        let k2 = ((top - (cen.y - inner)) / (2.0 * inner)).clamp(0.0, 1.0);
        m.colored_vertex(pos2(x, top), top_c.lerp_to_gamma(bot_c, k2 * 0.5));
        m.colored_vertex(pos2(x, bottom), bot_c);
        if i > 0 {
            let a0 = (i as u32 - 1) * 2;
            m.add_triangle(a0, a0 + 1, a0 + 2);
            m.add_triangle(a0 + 1, a0 + 3, a0 + 2);
        }
        if top < bottom - 0.01 || y <= bottom {
            edge.push(pos2(x, bottom));
        }
        if y >= cen.y - h - 0.01 && y <= bottom + 0.01 {
            foam.push(pos2(x, top));
        }
    }
    p.add(egui::Shape::mesh(m));
    // the mesh has hard edges: a fine line along the glass smooths the curve
    if edge.len() > 1 {
        p.add(egui::Shape::line(edge, Stroke::new(1.0, bot_c)));
    }
    if foam.len() > 1 {
        p.add(egui::Shape::line(foam, Stroke::new(3.0, Color32::from_rgb(0xfb, 0xf1, 0xd8))));
    }
}

fn controls(app: &FlunkiApp, p: &egui::Painter, sr: Rect) {
    let g = &app.game;
    for c in app.controls(sr) {
        match c.kind {
            CtlKind::Drink(t) => {
                let Some(k) = app.lead(t) else { continue };
                let d = &g.teams[t].dc[k];
                let cen = c.rect.center();
                let rad = c.rect.width() * 0.5 * if d.hold { 0.96 } else { 1.0 };
                let stop_now = !g.can_drink(t) && d.stop_show > 0.0;
                let now = app.time as f32;
                // what's left in the bottle being drunk
                let b = g.teams[t].beers[k];
                let left = if b <= 0.0 { 0.0 } else { let f = b - (b - 1e-6).floor(); if f <= 1e-6 { 1.0 } else { f.min(1.0) } };
                // the button: dark glass, a soft shadow under it, a thin rim
                p.circle_filled(cen + vec2(0.0, 5.0), rad + 2.0, Color32::from_black_alpha(80));
                p.circle_filled(cen, rad, Color32::from_rgb(0x14, 0x1c, 0x18));
                // the beer in it, as much as is left, its surface rocking (more while you drink)
                let inner = rad - 5.0;
                let level = cen.y + inner - 2.0 * inner * left;
                let rock = if d.hold { 3.0 } else { 1.4 };
                let (top_c, bot_c) = if d.cough > 0.0 { (Color32::from_rgb(0xb0, 0x7a, 0x4a), Color32::from_rgb(0x6a, 0x42, 0x24)) } else { (Color32::from_rgb(0xf7, 0xc8, 0x4a), Color32::from_rgb(0xb8, 0x6a, 0x0e)) };
                if left > 0.02 {
                    beer_in_glass(p, cen, inner, level, rock, now, top_c, bot_c);
                    // bubbles rising while it goes down
                    if d.hold {
                        for q in 0..7 {
                            let h = ((q as f32 * 12.9898).sin() * 43758.547).fract().abs();
                            let u = (now * (0.6 + h * 0.5) + h * 3.0).fract();
                            let x = cen.x + (h - 0.5) * inner * 1.3;
                            let y = cen.y + inner - u * (cen.y + inner - level).max(0.0);
                            p.circle_filled(pos2(x, y), 1.6 + h * 1.4, Color32::from_white_alpha((120.0 * (1.0 - u)) as u8));
                        }
                    }
                }
                // a gloss over the top half, like a glass dome
                p.circle_filled(cen - vec2(rad * 0.22, rad * 0.38), rad * 0.42, Color32::from_white_alpha(10));
                let rim = if stop_now { BAD } else if d.hold { GOLD } else { Color32::from_white_alpha(70) };
                p.circle_stroke(cen, rad, Stroke::new(2.0, rim));
                // the breath ring: how close to choking, green, then yellow, then red; a tick where it gets risky
                let rr = rad + 8.0;
                p.circle_stroke(cen, rr, Stroke::new(5.0, Color32::from_black_alpha(110)));
                if d.p > 0.005 {
                    let gc = if d.p < 0.6 { GOOD } else if d.p < 0.85 { WARN } else { BAD };
                    let n = arc_steps(rr, d.p.min(1.0) * std::f32::consts::TAU);
                    let pts: Vec<Pos2> = (0..=n).map(|i| {
                        let a = -std::f32::consts::FRAC_PI_2 + d.p.min(1.0) * std::f32::consts::TAU * i as f32 / n as f32;
                        cen + vec2(a.cos(), a.sin()) * rr
                    }).collect();
                    p.add(egui::Shape::line(pts, Stroke::new(5.0, gc)));
                }
                let ta = -std::f32::consts::FRAC_PI_2 + 0.85 * std::f32::consts::TAU;
                p.line_segment([cen + vec2(ta.cos(), ta.sin()) * (rr - 4.0), cen + vec2(ta.cos(), ta.sin()) * (rr + 4.0)], Stroke::new(1.5, Color32::from_white_alpha(140)));
                // a red flash over all of it when it's STOP
                if stop_now {
                    let pulse = 0.55 + 0.25 * (now * 14.0).sin();
                    p.circle_filled(cen, rad, fade(BAD, pulse));
                }
                let (m1, m2) = if stop_now {
                    ("STOP", "let go!")
                } else if d.cough > 0.0 {
                    ("COUGH", "spilled")
                } else if d.hold {
                    (if d.p > 0.8 { "LET GO" } else { "GLUG" }, if d.p > 0.8 { "breathe" } else { "" })
                } else {
                    ("DRINK", if g.mode == Mode::Hot { g.teams[t].name } else { "hold" })
                };
                shadow_text(p, cen + vec2(0.0, -6.0), Align2::CENTER_CENTER, m1, anton(28.0), Color32::WHITE);
                if !m2.is_empty() {
                    p.text(cen + vec2(0.0, 18.0), Align2::CENTER_CENTER, m2.to_uppercase(), bold(12.0), Color32::from_white_alpha(210));
                }
            }
            CtlKind::Pad(t, f) => {
                let Some(k) = app.lead(t) else { continue };
                let rc = &g.teams[t].rc[k];
                let wait = g.false_start_window(t);
                let next = !wait && ((f == Foot::L && rc.last != Some(Foot::L)) || (f == Foot::R && rc.last == Some(Foot::L)));
                let down = rc.down[f as usize] > 0.0;
                let r = if down { c.rect.shrink(4.0) } else { c.rect };
                p.rect_filled(r.translate(vec2(0.0, 4.0)), 18.0, Color32::from_black_alpha(90));
                let base = if rc.lock > 0.0 { Color32::from_gray(70) } else if wait { Color32::from_rgb(0x3a, 0x44, 0x40) } else if next { Color32::from_rgb(0x2f, 0x86, 0xb8) } else { Color32::from_rgb(0x24, 0x4a, 0x60) };
                p.rect_filled(r, 18.0, base);
                if next {
                    p.rect_stroke(r, 18.0, Stroke::new(3.0, Color32::from_rgb(0xbf, 0xe8, 0xff)), StrokeKind::Inside);
                }
                p.text(r.center(), Align2::CENTER_CENTER, if f == Foot::L { "L" } else { "R" }, anton(44.0), Color32::WHITE);
            }
            CtlKind::Sneak => {
                let prog = g.sneak_progress();
                let (cen, rad) = (c.rect.center(), c.rect.width() * 0.5);
                p.circle_filled(cen, rad, if prog.is_some() { Color32::from_rgb(0x3c, 0x2a, 0x5c) } else { PANEL });
                p.circle_stroke(cen, rad - 2.0, Stroke::new(3.0, Color32::from_rgba_unmultiplied(0xc8, 0xa8, 0xff, 70)));
                if let Some(k) = prog {
                    let n = arc_steps(rad - 2.0, k.min(1.0) * std::f32::consts::TAU);
                    let pts: Vec<Pos2> = (0..=n)
                        .map(|i| {
                            let a = -std::f32::consts::FRAC_PI_2 + k.min(1.0) * std::f32::consts::TAU * i as f32 / n as f32;
                            cen + vec2(a.cos(), a.sin()) * (rad - 2.0)
                        })
                        .collect();
                    p.add(egui::Shape::line(pts, Stroke::new(3.5, Color32::from_rgb(0xc8, 0xa8, 0xff))));
                }
                let (l1, l2) = if prog.is_some() { ("Sipping", "stay low") } else { ("Sneak", "sip") };
                p.text(cen + vec2(0.0, -7.0), Align2::CENTER_CENTER, l1, FontId::proportional(15.0), Color32::WHITE);
                p.text(cen + vec2(0.0, 10.0), Align2::CENTER_CENTER, l2, FontId::proportional(12.0), Color32::from_white_alpha(190));
            }
            CtlKind::Cine => {
                let on = app.cine.is_some();
                let p = &p.with_clip_rect(p.clip_rect());
                let al = if app.cine_clean() { 0.35 } else { 1.0 };
                let p = &{
                    let mut q = p.clone();
                    q.set_opacity(al);
                    q
                };
                let rad = c.rect.width() * 0.5;
                p.circle_filled(c.rect.center(), rad, if on { GOLD } else { PANEL });
                p.circle_stroke(c.rect.center(), rad, Stroke::new(1.0, Color32::from_white_alpha(60)));
                p.text(c.rect.center(), Align2::CENTER_CENTER, VIDEO, FontId::proportional(20.0), if on { INK } else { Color32::WHITE });
            }
            CtlKind::Ar | CtlKind::ArMove | CtlKind::ArStand | CtlKind::ArView => {
                let editing = app.ar.as_ref().map_or(false, |a| a.mode == crate::ar::Mode::Edit);
                let on = matches!(c.kind, CtlKind::Ar) && app.ar.is_some() || matches!(c.kind, CtlKind::ArMove) && editing;
                let rad = c.rect.width() * 0.5;
                p.circle_filled(c.rect.center(), rad, if on { GOLD } else { PANEL });
                p.circle_stroke(c.rect.center(), rad, Stroke::new(1.0, Color32::from_white_alpha(60)));
                let icon = match c.kind {
                    CtlKind::Ar => AR,
                    CtlKind::ArMove if editing => CHECK,
                    CtlKind::ArMove => MOVE,
                    // what a tap switches to
                    CtlKind::ArView if app.ar.as_ref().map_or(false, |a| a.arena) => CAMERA,
                    CtlKind::ArView => TREE,
                    _ => USER,
                };
                p.text(c.rect.center(), Align2::CENTER_CENTER, icon, FontId::proportional(20.0), if on { INK } else { Color32::WHITE });
            }
            CtlKind::Qm | CtlKind::Emote => {
                p.circle_filled(c.rect.center(), 26.0, PANEL);
                p.circle_stroke(c.rect.center(), 26.0, Stroke::new(1.0, Color32::from_white_alpha(60)));
                p.text(c.rect.center(), Align2::CENTER_CENTER, if matches!(c.kind, CtlKind::Qm) { CHAT } else { EMOTE }, FontId::proportional(22.0), Color32::WHITE);
                // messages nobody's looked at yet
                let unread = app.net.as_ref().map_or(0, |n| n.unread);
                if matches!(c.kind, CtlKind::Qm) && unread > 0 {
                    let b = c.rect.center() + vec2(18.0, -18.0);
                    p.circle_filled(b, 9.0, BAD);
                    p.text(b, Align2::CENTER_CENTER, unread.min(9).to_string(), bold(12.0), Color32::WHITE);
                }
            }
        }
    }
}

/// A button in a quick menu; a locked one says at what level it comes, and only tells you that when tapped.
fn quick_btn(ui: &mut Ui, text: String, size: f32, need: Option<u32>, fill: Color32, col: Color32, min: egui::Vec2) -> egui::Response {
    let (text, fill, col, size) = match need {
        Some(lv) => (format!("{}\n{LOCK} Level {lv}", text.rsplit('\n').next().unwrap_or("")), Color32::from_white_alpha(14), MUTED, 12.0),
        None => (text, fill, col, size),
    };
    ui.add(egui::Button::new(RichText::new(text).size(size).color(col)).fill(fill).corner_radius(CornerRadius::same(10)).min_size(min))
}
fn quick_need(app: &FlunkiApp, u: Unlock) -> Option<u32> {
    (!app.save.unlocked(u)).then(|| save::unlock_lv(u))
}
const MENU_ABOVE: f32 = -200.0;

fn emote_panel(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let w = (sr.width() - 24.0).min(380.0);
    let shown = egui::Area::new(egui::Id::new("emotepanel")).order(egui::Order::Foreground).pivot(Align2::LEFT_BOTTOM).fixed_pos(anc(Align2::LEFT_BOTTOM, vec2(12.0, MENU_ABOVE))).show(ctx, |ui| {
        panel().show(ui, |ui| {
            ui.set_width(w - 32.0);
            label_caps(ui, "Emotes");
            let ew = (w - 32.0 - 30.0) / 4.0;
            for (r, row) in crate::anim::EMOTES.chunks(4).enumerate() {
                ui.horizontal(|ui| {
                    for (k, (name, icon, _)) in row.iter().enumerate() {
                        let i = r * 4 + k;
                        let need = quick_need(app, Unlock::Emote(i));
                        if quick_btn(ui, format!("{icon}\n{name}"), 13.0, need, CARD, Color32::WHITE, vec2(ew, 56.0)).clicked() {
                            match need {
                                Some(lv) => app.hint = Some((format!("{name} unlocks at level {lv}"), 1.6)),
                                None => app.send_emote(i),
                            }
                        }
                    }
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if small_btn(ui, "Close").clicked() {
                    app.menu = MatchMenu::None;
                }
            });
        });
    });
    app.menu_rect = on_screen(shown.response.rect);
}

/// The last few lines of the room's chat, down the left side over the match, fading after a while: the
/// newest line's bottom at `y`, as many as fit under the top of the HUD.
fn chat_feed(app: &FlunkiApp, p: &egui::Painter, sr: Rect, y: f32) {
    let Some(n) = app.net.as_ref().filter(|n| n.in_room && app.game.mode == Mode::Online) else { return };
    const SHOW: f64 = 9.0;
    let lines: Vec<&net::ChatLine> = n.chat.iter().rev().take(4).filter(|l| app.time - l.at < SHOW).collect();
    let w = (sr.width() * 0.62).min(340.0);
    let mut y = y;
    for l in lines {
        let a = ((SHOW - (app.time - l.at)) / 0.6).clamp(0.0, 1.0) as f32;
        let gal = chat_galley(p, l, w - 16.0, a);
        let r = Rect::from_min_size(pos2(sr.left() + 10.0, y - gal.size().y - 8.0), gal.size() + vec2(16.0, 8.0));
        if r.top() < sr.top() + TOP_H {
            break;
        }
        p.rect_filled(r, 10.0, fade(Color32::from_black_alpha(150), a));
        p.galley(r.min + vec2(8.0, 4.0), gal, Color32::WHITE);
        y = r.top() - 4.0;
    }
}
/// "Name: what they said", the name in their team's colour.
fn chat_galley(p: &egui::Painter, l: &net::ChatLine, w: f32, a: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    let tc = if l.team == 0 { Color32::from_rgb(0xe8, 0xb0, 0x28) } else { Color32::from_rgb(0x4c, 0xa8, 0xe0) };
    job.append(&format!("{}: ", l.name), 0.0, egui::TextFormat { font_id: bold(14.0), color: fade(tc, a), ..Default::default() });
    job.append(&l.text, 0.0, egui::TextFormat { font_id: FontId::proportional(14.0), color: fade(Color32::WHITE, a), ..Default::default() });
    job.wrap.max_width = w;
    p.layout_job(job)
}
/// The room's chat: what's been said (scrolls, newest at the bottom, `log_h` tall), and a field to say something.
fn room_chat(app: &mut FlunkiApp, ui: &mut Ui, w: f32, log_h: f32) {
    let Some(n) = app.net.as_mut().filter(|n| n.in_room) else { return };
    n.unread = 0;
    let lines: Vec<net::ChatLine> = n.chat.iter().rev().take(60).rev().cloned().collect();
    egui::Frame::NONE.fill(Color32::from_black_alpha(70)).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
        ui.set_width(w - 16.0);
        egui::ScrollArea::vertical().id_salt("roomchatlog").max_height(log_h).min_scrolled_height(log_h).auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            ui.set_width(w - 16.0);
            ui.spacing_mut().item_spacing.y = 4.0;
            if lines.is_empty() {
                ui.label(RichText::new("Nothing said yet. Say hi!").color(MUTED).size(13.0));
            }
            for l in &lines {
                let gal = chat_galley(ui.painter(), l, w - 24.0, 1.0);
                let (r, _) = ui.allocate_exact_size(gal.size(), Sense::hover());
                ui.painter().galley(r.min, gal, Color32::WHITE);
            }
        });
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let bw = 76.0;
        let r = text_field(ui, "roomchat", egui::TextEdit::singleline(&mut app.chat_in).hint_text("Type a message…").char_limit(net::ROOM_CHAT).desired_width(w - bw - 8.0 - 20.0).margin(vec2(10.0, 11.0)).font(FontId::proportional(16.0)));
        let enter = submitted(ui, &r, "roomchat");
        if std::mem::take(&mut app.chat_focus) {
            r.request_focus();
        }
        let has = !app.chat_in.trim().is_empty();
        let tap = ui.add(egui::Button::new(RichText::new("SEND").font(bold(15.0)).color(if has { INK } else { MUTED })).fill(if has { GOLD } else { Color32::from_white_alpha(18) }).corner_radius(CornerRadius::same(10)).min_size(vec2(bw, r.rect.height()))).clicked();
        if (tap || enter) && has {
            app.send_chat();
            // on a computer you just keep typing
            #[cfg(not(target_os = "android"))]
            r.request_focus();
        }
        if tap {
            // on a phone the keyboard stays up for the next message
            keep_typing(app.chat_in.is_empty());
        }
    });
}

fn qm_panel(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let w = (sr.width() - 24.0).min(380.0);
    let shown = egui::Area::new(egui::Id::new("qmpanel")).order(egui::Order::Foreground).pivot(Align2::LEFT_BOTTOM).fixed_pos(anc(Align2::LEFT_BOTTOM, vec2(12.0, MENU_ABOVE))).show(ctx, |ui| {
        panel().show(ui, |ui| {
            ui.set_width(w - 32.0);
            if app.game.mode == Mode::Online && app.net.as_ref().map_or(false, |n| n.in_room) {
                label_caps(ui, "Chat");
                room_chat(app, ui, w - 32.0, 96.0);
                ui.add_space(4.0);
            }
            label_caps(ui, "Quick chat");
            let cw = (w - 32.0 - 20.0) / 3.0;
            for row in 0..3 {
                ui.horizontal(|ui| {
                    for col in 0..3 {
                        let i = row * 3 + col;
                        let need = quick_need(app, Unlock::Quick(i));
                        if quick_btn(ui, voice::QM[i].to_string(), if (6..8).contains(&i) { 22.0 } else { 15.0 }, need, Color32::from_rgb(0xfd, 0xfa, 0xf0), INK, vec2(cw, 44.0)).clicked() {
                            match need {
                                Some(lv) => app.hint = Some((format!("{} unlocks at level {lv}", voice::QM[i]), 1.6)),
                                None => app.send_qm(i),
                            }
                        }
                    }
                });
            }
            ui.horizontal(|ui| {
                if app.game.mode == Mode::Online && small_btn(ui, &if app.qm_muted { format!("{SOUND} Unmute others") } else { format!("{MUTE} Mute others") }).clicked() {
                    app.qm_muted = !app.qm_muted;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if small_btn(ui, "Close").clicked() {
                        app.menu = MatchMenu::None;
                    }
                });
            });
        });
    });
    app.menu_rect = on_screen(shown.response.rect);
}

fn coach(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect, t: Tut) {
    let (title, text) = t.text();
    let w = (sr.width() - 24.0).min(420.0);
    let y = if t.hold() { sr.height() * 0.38 } else { TOP_H + 6.0 };
    egui::Area::new(egui::Id::new("coach")).order(egui::Order::Foreground).pivot(Align2::CENTER_TOP).fixed_pos(anc(Align2::CENTER_TOP, vec2(0.0, y))).show(ctx, |ui| {
        panel().show(ui, |ui| {
            ui.set_width(w - 32.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("TUTORIAL · STEP {} OF 5", t.step())).size(12.0).color(GOOD).font(bold(16.0)));
                if t != Tut::Done {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(egui::Button::new(RichText::new("Skip").size(13.0)).fill(Color32::TRANSPARENT)).clicked() {
                            app.save.tut_done = true;
                            app.save.store();
                            app.game.tut = None;
                        }
                    });
                }
            });
            ui.label(RichText::new(title).font(anton(24.0)).color(Color32::WHITE));
            ui.label(RichText::new(text).color(MUTED).size(15.0));
            match t {
                Tut::Intro => {
                    if big(ui, "SHOW ME", true, w - 32.0).clicked() {
                        app.game.set_tut(Tut::Throw);
                    }
                }
                Tut::Ref => {
                    if big(ui, "GOT IT", true, w - 32.0).clicked() {
                        app.game.set_tut(Tut::Done);
                        app.finish_tutorial();
                    }
                }
                Tut::Done => {
                    ui.horizontal(|ui| {
                        let hw = (w - 42.0) / 2.0;
                        if big(ui, "REAL MATCH", true, hw).clicked() {
                            app.start(Mode::Cpu);
                        }
                        if big(ui, "KEEP PLAYING", false, hw).clicked() {
                            app.game.tut = None;
                        }
                    });
                }
                _ => {}
            }
        });
    });
}

fn pause(app: &mut FlunkiApp, ctx: &egui::Context, p: &egui::Painter, sr: Rect) {
    let bw = (sr.width() - 48.0).min(320.0);
    p.rect_filled(full_rect(), 0.0, Color32::from_black_alpha(120));
    egui::Area::new(egui::Id::new("pause")).order(egui::Order::Foreground).pivot(Align2::CENTER_CENTER).fixed_pos(anc(Align2::CENTER_CENTER, vec2(0.0, 0.0))).show(ctx, |ui| {
        panel().show(ui, |ui| {
            ui.set_width(bw);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("PAUSED").font(anton(34.0)).color(GOLD));
                if app.game.mode == Mode::Online {
                    ui.label(RichText::new("The match goes on for everyone else").color(MUTED).size(13.0));
                }
                if big(ui, "RESUME", true, bw).clicked() {
                    app.screen = Screen::Playing;
                }
                // online: the room's code, and bringing people in (to watch now, and play the next one)
                if let Some(code) = app.net.as_ref().filter(|n| n.in_room && app.game.mode == Mode::Online).map(|n| n.code.clone()) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(RichText::new("CODE").size(12.0).color(MUTED));
                        ui.label(RichText::new(code.clone()).font(anton(24.0)).color(GOLD));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if small_btn(ui, SHARE).on_hover_text("Share a link").clicked() {
                                app.share_room(ui.ctx());
                            }
                            copy_btn(app, ui, &code);
                        });
                    });
                    if big(ui, &format!("{FRIENDS} INVITE FRIENDS"), false, bw).clicked() {
                        app.sheet = Sheet::Friends;
                    }
                }
                // a drill: from the start again
                if let Some(k) = app.game.train.as_ref().map(|t| t.kind) {
                    if big(ui, "RESTART", false, bw).clicked() {
                        app.start_drill(k);
                    }
                }
                if big(ui, "SETTINGS", false, bw).clicked() {
                    app.sheet = Sheet::Settings;
                }
                let quit = if app.game.train.is_some() { "BACK TO THE CLUBHOUSE" } else if app.game.mode == Mode::Online { "LEAVE THE MATCH" } else { "QUIT TO MENU" };
                if big(ui, quit, false, bw).clicked() {
                    let v = if app.game.train.is_some() { View::Club } else { app.view };
                    app.go_home(v);
                }
            });
        });
    });
}

fn over(app: &mut FlunkiApp, ctx: &egui::Context, p: &egui::Painter, sr: Rect) {
    p.rect_filled(full_rect(), 0.0, Color32::from_black_alpha(100));
    let g = &app.game;
    let Some(wn) = g.win else { return };
    let hot = g.mode == Mode::Hot;
    let mine = !hot && g.my_team == Some(wn);
    let title = if hot { format!("{} win{}", g.teams[wn].name, if wn == 0 { "!" } else { "s!" }) } else if mine { "You win!".into() } else { format!("{} win", team_name(app, wn)) };
    let rows = [
        ("Hits / throws", format!("{} / {}", g.teams[0].hits, g.teams[0].throws), format!("{} / {}", g.teams[1].hits, g.teams[1].throws)),
        ("Strafbier", g.teams[0].straf.to_string(), g.teams[1].straf.to_string()),
    ];
    let names = (team_name(app, 0), team_name(app, 1));
    let guest = g.mirror && !app.net.as_ref().map_or(false, |n| n.host());
    let online = g.mode == Mode::Online;
    let bw = (sr.width() - 40.0).min(380.0);
    let xp = app.last_xp.clone();
    let mut act = 0;
    // at the bottom: the winners celebrate in the top half (`cam_targets`)
    egui::Area::new(egui::Id::new("over")).order(egui::Order::Foreground).pivot(Align2::CENTER_BOTTOM).fixed_pos(anc(Align2::CENTER_BOTTOM, vec2(0.0, -14.0))).show(ctx, |ui| {
        panel().show(ui, |ui| {
            ui.set_width(bw);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(title).font(anton(38.0)).color(if mine || hot { GOLD } else { Color32::WHITE }));
            });
            egui::Grid::new("stats").num_columns(3).spacing(vec2(16.0, 6.0)).show(ui, |ui| {
                ui.label("");
                ui.label(RichText::new(names.0).color(GOLD).font(bold(16.0)));
                ui.label(RichText::new(names.1).color(BLUE).font(bold(16.0)));
                ui.end_row();
                for (k, a, b) in rows.iter() {
                    ui.label(RichText::new(*k).color(MUTED));
                    ui.label(a);
                    ui.label(b);
                    ui.end_row();
                }
            });
            if let Some(x) = &xp {
                xp_box(ui, x, bw);
            } else if app.save.locked() {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(format!("{LOCK} Logged out: no XP, nothing kept")).color(WARN).size(14.0));
                    if small_btn(ui, "Log in").clicked() {
                        act = 9;
                    }
                });
            }
            let otour = app.otourney.as_ref().map(|o| o.0.clone());
            let ntour = app.net.as_ref().filter(|_| online).and_then(|n| n.tourney.clone());
            ui.vertical_centered(|ui| {
                if let Some(t) = otour.as_ref() {
                    // a tournament on your own: on to the next round, or how it ended
                    let (line, col) = if t.champion == Some(0) {
                        (format!("{TROPHY} You won the tournament!"), GOLD)
                    } else if t.alive(0) {
                        (format!("Through to the {}!", t.round_name().to_lowercase()), GOOD)
                    } else {
                        (format!("Out of the tournament · {} win{}", t.wins(0), if t.wins(0) == 1 { "" } else { "s" }), MUTED)
                    };
                    ui.label(RichText::new(line).font(bold(18.0)).color(col));
                    if t.champion.is_none() && t.alive(0) {
                        if big(ui, &format!("ON TO THE {}", t.round_name().to_uppercase()), true, bw).clicked() {
                            act = 5;
                        }
                    } else if big(ui, &format!("{TROPHY}  THE BRACKET"), true, bw).clicked() {
                        act = 6;
                    }
                } else if let Some(t) = ntour.as_ref().filter(|t| t.champion.is_none()) {
                    ui.label(RichText::new(format!("{TROPHY} Next up: the {} · starts by itself", t.round_name().to_lowercase())).color(GOLD).size(14.0));
                } else if online {
                    // the room is a lobby again a few seconds after the whistle (`room::OVER_HOLD`); no need to wait
                    ui.label(RichText::new("Everyone goes back to the lobby in a moment").color(MUTED).size(13.0));
                    if big(ui, "TO THE LOBBY", true, bw).clicked() {
                        act = 4;
                    }
                } else if guest {
                    ui.label(RichText::new("The host can start the next match").color(MUTED));
                } else if big(ui, "PLAY AGAIN", true, bw).clicked() {
                    act = 1;
                }
                ui.horizontal(|ui| {
                    let hw = (bw - 10.0) / 2.0;
                    if big(ui, "STATS", false, hw).clicked() {
                        act = 2;
                    }
                    if big(ui, if online { "LEAVE" } else { "MENU" }, false, hw).clicked() {
                        act = 3;
                    }
                });
            });
        });
    });
    match act {
        1 => {
            if online {
                app.net_start();
            } else {
                let m = app.game.mode;
                app.start(m);
            }
        }
        2 => app.sheet = Sheet::Stats,
        9 => app.sheet = Sheet::Account,
        3 => {
            app.tourney_done();
            let v = app.view;
            app.go_home(v);
        }
        5 => app.tourney_play(),
        6 => {
            let v = app.view;
            app.go_home(v);
            app.screen = Screen::Play;
            app.step = PlayStep::Tourney;
        }
        4 => app.to_lobby(),
        _ => {}
    }
}

fn train_over(app: &mut FlunkiApp, ctx: &egui::Context, p: &egui::Painter, sr: Rect) {
    p.rect_filled(full_rect(), 0.0, Color32::from_black_alpha(110));
    let Some((k, v, note, rec, prev)) = app.train_res.clone() else { return };
    let bw = (sr.width() - 40.0).min(380.0);
    let xp = app.last_xp.clone();
    let mut act = 0;
    egui::Area::new(egui::Id::new("trainover")).order(egui::Order::Foreground).pivot(Align2::CENTER_CENTER).fixed_pos(anc(Align2::CENTER_CENTER, vec2(0.0, 0.0))).show(ctx, |ui| {
        panel().show(ui, |ui| {
            ui.set_width(bw);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(format!("TRAINING · {}", k.name().to_uppercase())).size(12.0).color(GOOD).font(bold(16.0)));
                ui.label(RichText::new(if rec && prev.is_some() { "New record!" } else if rec { "First record set" } else { "Drill done" }).font(anton(34.0)).color(if rec { GOLD } else { Color32::WHITE }));
                ui.label(RichText::new(k.fmt(Some(v))).font(anton(56.0)).color(Color32::WHITE));
                let more = if rec { String::new() } else { format!(" Your record: {}.", k.fmt(prev)) };
                ui.label(RichText::new(format!("{note}{more}")).color(MUTED));
            });
            if let Some(x) = &xp {
                xp_box(ui, x, bw);
            } else if app.save.locked() {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(format!("{LOCK} Logged out: no XP, nothing kept")).color(WARN).size(14.0));
                    if small_btn(ui, "Log in").clicked() {
                        act = 9;
                    }
                });
            }
            ui.horizontal(|ui| {
                let hw = (bw - 10.0) / 2.0;
                if big(ui, "AGAIN", true, hw).clicked() {
                    act = 1;
                }
                if big(ui, "CLUBHOUSE", false, hw).clicked() {
                    act = 2;
                }
            });
        });
    });
    match act {
        1 => app.start_drill(k),
        2 => app.go_home(View::Club),
        9 => app.sheet = Sheet::Account,
        _ => {}
    }
}

// ---------- sheets ----------
/// egui lays an `Area` out in the size it had last frame (a new one in `default_area_size`), so a scroll
/// area in it could never grow past that and scrolled while the screen had room to spare. Every area that
/// holds one starts with this: the whole screen's height to lay out in (`ui_tests::areas_with_scrolling_fill_the_room`).
fn fill_room(ui: &mut Ui, sr: Rect) {
    ui.set_max_height(sr.height());
}
/// How tall a sheet may be: up to the top bar.
fn sheet_room(sr: Rect) -> f32 {
    (sr.height() - 72.0 - 8.0 - 40.0).max(200.0)
}
fn sheet<R>(ctx: &egui::Context, sr: Rect, id: &str, max_h: f32, add: impl FnOnce(&mut Ui, f32) -> R) {
    let w = (sr.width() - 16.0).min(520.0);
    egui::Area::new(egui::Id::new(id)).order(egui::Order::Foreground).pivot(Align2::CENTER_BOTTOM).fixed_pos(anc(Align2::CENTER_BOTTOM, vec2(0.0, -8.0))).show(ctx, |ui| {
        fill_room(ui, sr);
        panel().show(ui, |ui| {
            ui.set_width(w - 32.0);
            egui::ScrollArea::vertical().max_height(max_h.min(sheet_room(sr))).show(ui, |ui| {
                add(ui, w - 44.0);
            });
        });
    });
}
// ---------- friends ----------
/// A sheet of a fixed height, for what grows: gives `add` its width and the height to fill.
fn tall_sheet(ctx: &egui::Context, sr: Rect, id: &str, frac: f32, add: impl FnOnce(&mut Ui, f32, f32)) {
    let w = (sr.width() - 16.0).min(520.0);
    let h = sr.height() * frac;
    egui::Area::new(egui::Id::new(id)).order(egui::Order::Foreground).pivot(Align2::CENTER_TOP).fixed_pos(anc(Align2::CENTER_BOTTOM, vec2(0.0, -8.0 - h))).show(ctx, |ui| {
        fill_room(ui, sr);
        panel().show(ui, |ui| {
            ui.set_width(w - 32.0);
            ui.set_height(h - 32.0);
            add(ui, w - 44.0, h - 32.0);
        });
    });
}
fn friends_line(app: &FlunkiApp) -> String {
    let so = &app.social;
    let on = so.friends.iter().filter(|f| f.online).count();
    let mut parts = Vec::new();
    if so.unread() > 0 {
        parts.push(format!("{} new", so.unread()));
    }
    if !so.requests.is_empty() {
        parts.push(format!("{} asking", so.requests.len()));
    }
    if parts.is_empty() {
        parts.push(if so.friends.is_empty() { "Add friends with a code".to_string() } else { format!("{on} of {} online", so.friends.len()) });
    }
    parts.join(" · ")
}
fn status_text(f: &crate::net::Friend) -> (&'static str, Color32) {
    if !f.online {
        ("Offline", MUTED)
    } else if f.status == crate::net::STATUS_MATCH {
        ("In a match", WARN)
    } else if f.status == crate::net::STATUS_LOBBY {
        ("In a lobby", GOOD)
    } else {
        ("Online", GOOD)
    }
}
/// Someone asks you to play. Not during your own match: it waits (a while) until that's over.
/// What each build brought, newest first: shown once after updating (`FlunkiApp::patch_from`).
/// Add a line for every release (`proto::APP_BUILD`).
pub const PATCH_NOTES: &[(u32, &[&str])] = &[
    (
        44,
        &[
            "No more autoclicker check: fast tapping on DRINK and the run pads is never blocked",
            "AR: you're always the one throwing. The match slides so your next thrower stands where you do",
            "AR: a big card says when to tap to start, and you can't throw by accident while placing",
        ],
    ),
    (
        43,
        &[
            "AR on Android: play life-size on your own floor, from your own player's spot. Tap the AR button in a match",
            "Move, resize and turn the pitch onto the floor or a table, or see the arena round you while you look about",
        ],
    ),
    (
        42,
        &[
            "A curveball spins round the way it flies, and its speed lines twist with the ball itself",
        ],
    ),
    (
        41,
        &[
            "Balls and beers are in the item shop now, with tabs of their own (BuzzBallz is the dearest). Classic and Heineken are everyone's",
            "Profile pictures stay put after uploading",
            "Longer, thinner speed lines, of more different widths, and only as strong as the throw is fast",
            "The ball turns slower in the air",
            "An update notification comes once, not again with every new version while you haven't updated",
        ],
    ),
    (
        40,
        &[
            "Profile pictures: pick one in your player's Me tab; friends and the leaderboards show it",
            "Pick your ball: Classic, Beach, Sunset, Midnight, Ice, Basket, Disco and Gold (some unlock as you level up). Everyone sees yours when you throw",
            "Your player is sorted into tabs: Me, Colours, Clothes, Beer and Ball",
            "The ball's trail is comic-style speed lines now, white streaks round its path that twist on a curveball",
            "After your throw the camera stays a moment, so you see how it went",
            "At kick-off the ball comes from the thrower's hand as the camera comes in, instead of popping up",
            "No more big square shadows under the referee's smoke and the dust from running feet",
        ],
    ),
    (
        39,
        &[
            "The throwing drill scores points: every hit 100, times its ring and curveball bonus, and each throw comes from the next spot on the line",
            "Leaderboards for the drills: everyone's best throwing score and fastest drink and run",
            "The ball's trail is clean air lines now, no more magic glow",
            "The ball waits in the thrower's hand during the kick-off instead of hanging in the air",
            "RESTART in a drill starts over straight away, without a camera trip through the door",
        ],
    ),
    (
        38,
        &[
            "Kick-off: the camera sweeps over the pitch while the match-up shows, then the HUD comes in and the first throw is on",
            "The ball's trail is one glowing ribbon now, and the air round a flying ball shows its speed and spin (violet for a curveball)",
            "The referee's smoke billows and curls like real smoke, and running feet kick up clouds of dust and grit at every step",
            "Matchmaking evens the teams out by rating before every match; no picking sides, watching or betting in a matched room",
            "Leaving a match takes you out at once (no more \"Connection trouble\" and a second tap)",
            "When someone else lines up a throw, their arm winds back and swings the way the ball will go",
            "New beers: Brouwers, Jupiler, Dors (a can) and BuzzBallz; your beer is at the top of your player now",
            "A bigger score bug, a smoother DRINK button, RESTART in a drill's pause menu",
            "Panels use the whole screen before they scroll",
            "FlunkieBal is made by the FlunkCie: tap \"by FlunkCie\" on the main menu for flunkcie.nl",
        ],
    ),
    (
        37,
        &[
            "The match HUD is the TV score bug now, cinematic mode or not: the score top left, pause and the camera top right, what happens as lower thirds, and nothing on top of anything else",
            "Your own team goes by your name",
            "Cinematic mode cuts far less often, holds a hit on the bottle, and opens the lens up on a phone held upright",
            "The main menu shows each arena for 5 seconds",
        ],
    ),
    (
        36,
        &[
            "Cinematic mode is a TV broadcast now: a score bug with LIVE and the clock, the camera's name, what happens as lower thirds, and a sweep between shots instead of a cut. Every match starts with a match-up card. Don't like it? Settings, TV graphics",
            "The main menu sweeps from one arena to the next, both on screen at once",
            "Online tournaments for up to 24 people: pick one of up to 8 teams in the lobby, the computer fills the bracket. Off unless the host turns it on",
            "Tournaments show the whole bracket: every round, who beat whom, the match on now, the champion",
            "Coins depend on how good the opponent is: harder computers, and people rated higher than you, pay more",
            "Random arena: a different one every match",
        ],
    ),
    (
        35,
        &[
            "FIND A MATCH: one tap and you're looking; when enough people are, you're all put in a match (2 to 6 of you, a random arena) and it starts by itself",
            "Tournaments: knock-out with 4, 8 or 16 teams, a new arena every match. On your own against the computer's teams, or online with your room's two teams in the bracket. The champions win big",
            "Coins for everything now: matches against the computer, training, tournaments, and the first win of each day pays 50 extra. Online matches pay more too",
            "Coins land with a bang: a shower of them, the counter jumping as each lands, golden rays for big wins",
            "Flash deals in the shop: one thing 40% off for three hours, the clock ticking. The featured items show when they change. Sometimes a deal turns up on the main menu",
            "The main menu tours every arena, switching like a sports broadcast",
            "Fixed: a black screen in Chrome on some computers",
        ],
    ),
    (
        34,
        &[
            "Pick your beer (customize your player): Heineken, Amstel, Grolsch, Bavaria, Hertog Jan, Brand, Dommelsch or Gulpener, each in its own bottle: longneck, pijpje, steinie or a swing-top beugel. Everyone online sees yours",
            "Spin is real now: circle the ball and it spins up, a little more each turn, and it runs down if you wait. More spin, more bend; from half spin it's a curveball. A ring round the ball shows how fast it spins",
            "Bottles sit in the hand, and when you drink the neck is at your lips with the bottom tipped up. The ball rests on the palm",
            "Online you see the thrower's arm move with their aim",
            "A new DRINK button: your beer in it, going down as you drink, the breath ring round it",
            "Cinematic mode follows your throw a moment longer before it cuts away",
            "A sunny Vondelpark: clear air, a deep blue sky with real-looking clouds, the sun's glow",
        ],
    ),
    (
        33,
        &[
            "Typing on Android: the screen slides up so the field you tapped sits right above the keyboard, and you type in it there. Tap anywhere else to finish",
            "Chat sends from the keyboard's send button and keeps the keyboard up for the next message; SEND works straight from typing too",
            "The online screen, tidied: host, join with a code or pick an open match (the list keeps itself up to date). The lobby has tabs for chat, bets and the match, and the button at the bottom says what it's waiting for",
            "Settings or stats opened from the pause or results screen no longer sit on top of it; the chat and emote menus close with a tap outside them",
            "Cinematic mode keeps the screen clean while you throw too",
            "Watching, the free camera is all gestures: one finger turns round the action, two fingers sideways move, up and down zoom",
            "Shadows on the moon are lighter: you can see what's in them",
            "Real bottles: properly shaped beer bottles in amber glass and a ribbed water bottle, with the sun and the lamps shining through the glass and the beer. The beer at your feet shows how much is left, and stays level as it's lifted to the lips",
            "Your friends list shows who's in a match or a lobby: WATCH or JOIN in one tap. During an online match the pause menu has the code and INVITE FRIENDS",
            "After a match the camera goes to the winners celebrating, coins, XP and rating land first, then the results",
            "Watching: the camera picker sits at the bottom, out of the way of the score and the ping, no more black bars; Follow has a button for every player",
            "Throws feel the same at any frame rate",
        ],
    ),
    (
        32,
        &[
            "The online lobby fits narrow phones: its button rows wrap instead of pushing everything sideways",
        ],
    ),
    (
        31,
        &[
            "Cinematic mode is clean: only DRINK and the run pads stay on screen (and the camera button, to get out), no gaze cone on the grass. Lining up your own throw brings the screen back",
            "The camera button sits with the round buttons on the left, out of the way",
        ],
    ),
    (
        30,
        &[
            "The online lobby fits the screen again",
        ],
    ),
    (
        29,
        &[
            "Watch any online match: join one that's on (or full) and you're a spectator, with a Director camera, a free-flying camera, follow-a-player and a wide TV angle. Pick a team in the next lobby",
            "Cinematic camera in your matches: the camera button by pause. Hero angles, the ball in flight, the bottle going over, runners up close, drinkers' faces, drone shots. Your own throws keep your camera",
            "Bets, all new: everyone has to be in, three kinds (winners share, top hitter takes all, first hit wins), and side bets on either team for anyone, with live odds",
            "Coins, XP and rating changes now land with a bang",
            "After an online match everyone goes back to the lobby",
        ],
    ),
    (
        28,
        &[
            "Cinematic mode (main menu): sit back while the camera films a match like a film crew, cutting between cranes, dollies, long lenses and the ball in flight. Tap for the arena switcher",
            "The clubhouse and the training hall are done up: neon signs, a basketball hoop and scoreboard, championship banners, a bike on the wall, bunting, a stolen road sign and a very dead plant",
            "Every update's notes, any time: settings, WHAT'S NEW",
        ],
    ),
    (
        27,
        &[
            "Running kicks up dust: grey moon dust flying in arcs, puffs of dirt on the park's pitch, a scuff on the parking lot",
            "The moon looks softer and more real: light bounces off the dust into the shadows, hollows and craters are darker, and the camera shows a lens's bloom and flare",
            "The play screens and the online lobby fit any phone: they scroll, with START always at the bottom",
        ],
    ),
    (
        26,
        &[
            "The moon's ground in sharp detail on every scale, from pebbles at your feet to the craters on the mountains, with the sun's shadows in every crater and behind every stone",
            "Normal gravity on the moon: it plays like any other pitch",
        ],
    ),
    (
        25,
        &[
            "The moon is rebuilt: real craters and mountains round the horizon, angular boulders, footprints and rover tracks in the dust, and light the way it falls on the moon",
        ],
    ),
    (
    24,
    &[
        "A new arena: Mare Tranquillitatis, on the moon. Unlocks at level 8",
        "Chat in online matches: type to everyone in the lobby and during the match (the chat button, or Enter on a computer), with speech bubbles over the players",
        "Tapping a text field on Android opens the keyboard every time",
        "This list, after every update",
    ],
    ),
];

/// The match's camera controls: the cinematic toggle for players; for a spectator the camera picker
/// (Director, Free, Follow, Wide), a stick and a drag-to-look area when flying free, and who's followed.
fn match_cams(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let full = full_rect();
    if !app.spectating() {
        // players: the camera button is one of the round controls (`CtlKind::Cine`), its shots named by the
        // score bug
        return;
    }
    let mode = app.spect.mode;
    // the free camera: gestures anywhere (under every button). One finger turns round the point, two fingers
    // sideways move it, up and down (or a pinch) zoom; a mouse turns with the left button, moves with the
    // right one (or shift), zooms with the wheel
    if mode == SpecMode::Free {
        egui::Area::new(egui::Id::new("speclook")).order(egui::Order::Background).fixed_pos(full.min).show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(full.size(), Sense::drag());
            let s = &mut app.spect;
            if let Some(mt) = ui.input(|i| i.multi_touch()) {
                let d = mt.translation_delta;
                // whichever way the two fingers mostly go
                if d.x.abs() > d.y.abs() {
                    s.pan += d.x;
                } else {
                    s.zoom += d.y;
                }
                s.pinch *= mt.zoom_delta;
            } else if resp.dragged() {
                let d = resp.drag_delta();
                if ui.input(|i| i.pointer.secondary_down() || i.pointer.middle_down() || i.modifiers.shift) {
                    s.pan += d.x;
                    s.zoom += d.y;
                } else {
                    s.orbit += glam::vec2(d.x, d.y);
                }
            }
            if resp.hovered() {
                let wheel = ui.input(|i| i.smooth_scroll_delta.y);
                s.zoom -= wheel;
            }
        });
    }
    let mut pick = None;
    // at the bottom: a spectator has no buttons there, and the top has the score, the ping and the match's news
    let w = (sr.width() - 24.0).min(420.0);
    let mut follow = None;
    egui::Area::new(egui::Id::new("specbar")).order(egui::Order::Foreground).pivot(Align2::CENTER_BOTTOM).fixed_pos(anc(Align2::CENTER_BOTTOM, vec2(0.0, -12.0))).show(ctx, |ui| {
        egui::Frame::NONE.fill(PANEL).corner_radius(CornerRadius::same(16)).inner_margin(egui::Margin::same(10)).stroke(Stroke::new(1.0, Color32::from_white_alpha(26))).show(ui, |ui| {
            let iw = w - 20.0;
            ui.set_width(iw);
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{VIDEO} WATCHING")).font(bold(13.0)).color(BAD));
                if mode == SpecMode::Director {
                    if let Some(c) = &app.cine {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(c.shot.name().to_uppercase()).font(bold(12.0)).color(MUTED));
                        });
                    }
                }
            });
            ui.horizontal(|ui| {
                let sw = ((iw - 3.0 * 6.0) / 4.0).floor();
                for (m, name) in crate::cine::SPEC_MODES {
                    if seg(ui, name, mode == m, false, sw).clicked() {
                        pick = Some(m);
                    }
                }
            });
            if mode == SpecMode::Follow {
                // all six, a row per team: tap one to follow them
                let cw = ((iw - 2.0 * 6.0) / 3.0).floor();
                for t in 0..2usize {
                    ui.horizontal(|ui| {
                        for i in 0..3usize {
                            let name = app.net.as_ref().and_then(|n| net::owner_of(&n.members, t, i)).map_or_else(|| "CPU".to_string(), |m| m.name.clone());
                            let sel = app.spect.follow == (t, i);
                            let accent = if t == 0 { GOLD } else { BLUE };
                            let (r, resp) = ui.allocate_exact_size(vec2(cw, 34.0), Sense::click());
                            let p = ui.painter();
                            p.rect_filled(r, 10.0, if sel { fade(accent, 0.9) } else if resp.hovered() { Color32::from_white_alpha(30) } else { CARD });
                            if !sel {
                                p.circle_filled(r.left_center() + vec2(11.0, 0.0), 4.0, accent);
                            }
                            let f = bold(14.0);
                            let tx = r.left() + if sel { 10.0 } else { 21.0 };
                            p.text(pos2(tx, r.center().y), Align2::LEFT_CENTER, fit(p, &name, f.clone(), r.right() - tx - 6.0), f, if sel { INK } else { Color32::WHITE });
                            if resp.clicked() {
                                audio::ui(Cue::Tick);
                                follow = Some((t, i));
                            }
                        }
                    });
                }
            }
            if mode == SpecMode::Free {
                let txt = if app.touch_seen { "Drag to turn · two fingers: sideways to move, up and down to zoom" } else { "Drag to turn · right-drag to move · wheel to zoom · WASD, Q/E" };
                ui.add(egui::Label::new(RichText::new(txt).size(13.0).color(MUTED)).wrap());
            }
        });
    });
    if let Some(f) = follow {
        app.spect.follow = f;
    }
    if let Some(m) = pick {
        app.spect_mode(m);
    }
}

/// Rewards, one after another, over everything: coins burst out and fly into a counter that counts up
/// (or tumble out of it, lost), XP rises in sparks over a filling level bar, the rating card slides in
/// and counts to its new number.
fn rewards(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let Some((r, why, age)) = app.rewards.front().cloned() else { return };
    ctx.request_repaint();
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("rewards")));
    let u = (age / crate::app::REWARD_DUR).clamp(0.0, 1.0);
    let ease_out = |x: f32| 1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3);
    let ease_in = |x: f32| x.clamp(0.0, 1.0).powi(2);
    // in, hold, out
    let a = ((age / 0.18).min(1.0)) * ((crate::app::REWARD_DUR - age) / 0.35).clamp(0.0, 1.0);
    // over the results (online, the rating comes in after them) up in the free space above them
    let up = matches!(app.screen, Screen::Over | Screen::TrainOver);
    let c = pos2(sr.center().x, sr.top() + sr.height() * if up { 0.2 } else { 0.36 });
    let coin = |p: &egui::Painter, at: Pos2, rad: f32, spin: f32, al: f32| {
        let w = rad * (0.25 + 0.75 * spin.cos().abs());
        p.add(egui::Shape::ellipse_filled(at, vec2(w, rad), fade(Color32::from_rgb(0xa8, 0x70, 0x10), al)));
        p.add(egui::Shape::ellipse_filled(at, vec2(w * 0.8, rad * 0.8), fade(GOLD, al)));
        p.add(egui::Shape::ellipse_filled(at - vec2(w * 0.25, rad * 0.3), vec2(w * 0.25, rad * 0.22), fade(Color32::from_rgb(0xff, 0xf2, 0xb0), al * 0.9)));
    };
    match r {
        crate::app::Reward::Coins { n, total } => {
            let counter = pos2(sr.right() - 74.0, sr.top() + 32.0);
            // the counter, counting
            let shown = if n > 0 { total as f32 - n as f32 * (1.0 - ease_out((u - 0.45) / 0.4)) } else { total as f32 - n as f32 * (1.0 - ease_out(u / 0.5)) };
            let gain = n > 0;
            // more coins for more: from a handful to a shower
            let many = if gain { (n.unsigned_abs() as usize / 4).clamp(12, 40) } else { 16 };
            // one after another, the whole shower in about as long however many there are
            let gap = 0.29 / many as f32;
            let land = |k: usize| 0.42 + k as f32 * gap + 0.3;
            // as each one lands: a clink, the counter jumps, sparks fly off it
            let dt = ctx.input(|i| i.stable_dt).min(0.1);
            let landed = |u: f32| (0..many).filter(|k| u >= land(*k)).count();
            let (was, now) = (landed(((age - dt) / crate::app::REWARD_DUR).max(0.0)), landed(u));
            if gain && now > was && now % 3 == 1 {
                audio::ui(Cue::Tick);
            }
            let last_land = (0..many).rev().find(|k| u >= land(*k)).map(|k| land(k));
            let bump = gain && last_land.is_some_and(|l| (u - l) * crate::app::REWARD_DUR < 0.08);
            let cr = Rect::from_center_size(counter, vec2(if bump { 128.0 } else { 120.0 }, if bump { 44.0 } else { 40.0 }));
            if gain && now > 0 && now < many {
                p.circle_filled(counter, 40.0, fade(Color32::from_rgba_unmultiplied(255, 200, 60, 50), a));
            }
            p.rect_filled(cr, 22.0, fade(PANEL, a));
            p.rect_stroke(cr, 22.0, Stroke::new(if bump { 2.5 } else { 1.5 }, fade(if bump { Color32::WHITE } else { GOLD }, a)), StrokeKind::Inside);
            coin(&p, cr.left_center() + vec2(22.0, 0.0), 11.0, age * 3.0, a);
            p.text(cr.left_center() + vec2(40.0, 0.0), Align2::LEFT_CENTER, format!("{}", shown.round().max(0.0) as i64), anton(if bump { 28.0 } else { 24.0 }), fade(if bump { GOLD } else { Color32::WHITE }, a));
            if gain {
                for k in 0..many {
                    let since = (u - land(k)) * crate::app::REWARD_DUR;
                    if (0.0..0.35).contains(&since) {
                        for s in 0..4 {
                            let ang = (k * 4 + s) as f32 * 1.7;
                            let d = 10.0 + since * 120.0;
                            p.circle_filled(counter + vec2(ang.cos(), ang.sin()) * d, 2.2 * (1.0 - since / 0.35), fade(Color32::from_rgb(0xff, 0xf0, 0xa0), a));
                        }
                    }
                }
            }
            // a big win: golden rays turning slowly behind the number
            if gain && n >= 50 {
                let rays = 12;
                let len = 120.0 + 40.0 * ease_out(age / 0.6);
                for k in 0..rays {
                    let a0 = age * 0.4 + k as f32 / rays as f32 * std::f32::consts::TAU;
                    let (d0, d1) = (vec2(a0.cos(), a0.sin()), vec2((a0 + 0.13).cos(), (a0 + 0.13).sin()));
                    p.add(egui::Shape::convex_polygon(vec![c, c + d0 * len, c + d1 * len], fade(Color32::from_rgba_unmultiplied(255, 205, 80, 28), a * (1.0 - u * 0.6)), Stroke::NONE));
                }
            }
            for k in 0..many {
                let ang = k as f32 / many as f32 * std::f32::consts::TAU + 0.3;
                let dir = vec2(ang.cos(), ang.sin());
                let delay = k as f32 * gap;
                let pos = if gain {
                    // burst out from the middle, hang, then fly into the counter one after another, on a curve
                    let burst = c + dir * (40.0 + 80.0 * ((k * 7) % 5) as f32 / 4.0) * ease_out((age - delay) / 0.35) - vec2(0.0, 30.0 * ease_out((age - delay) / 0.35) * (1.0 - ease_out((age - delay - 0.2) / 0.5)));
                    let fly = ease_in((u - 0.42 - delay) / 0.3);
                    let arc = vec2(0.0, -60.0 * fly * (1.0 - fly) * 4.0);
                    burst + (counter - burst) * fly + arc
                } else {
                    // lost: they tumble out of the counter and fall
                    let t = (age - delay * 2.0).max(0.0);
                    counter + vec2(dir.x * 60.0 * t, -120.0 * t + 420.0 * t * t)
                };
                let al = if gain { a * (1.0 - ((u - 0.72 - delay) / 0.06).clamp(0.0, 1.0)) } else { a };
                if al > 0.01 && age > delay {
                    coin(&p, pos, 9.0, age * 6.0 + k as f32, al);
                }
            }
            // the amount, popping in and rising a little
            let rise = ease_out(age / 0.4) * 18.0;
            let col = if gain { GOLD } else { BAD };
            let txt = if gain { format!("+{n}") } else { format!("{n}") };
            if gain {
                let glow = 70.0 + 30.0 * ease_out(age / 0.5);
                p.circle_filled(c - vec2(0.0, rise), glow, fade(Color32::from_rgba_unmultiplied(255, 190, 40, 40), a * (1.0 - u)));
            }
            p.text(c - vec2(-2.0, rise - 3.0), Align2::CENTER_CENTER, &txt, anton(44.0), fade(Color32::BLACK, a * 0.5));
            p.text(c - vec2(0.0, rise), Align2::CENTER_CENTER, &txt, anton(44.0), fade(col, a));
            p.text(c - vec2(0.0, rise - 34.0), Align2::CENTER_CENTER, if why.is_empty() { "coins".to_string() } else { why.clone() }, bold(15.0), fade(Color32::WHITE, a));
        }
        crate::app::Reward::Xp { n } => {
            let blue = Color32::from_rgb(0x6c, 0xc8, 0xff);
            // sparks rising
            for k in 0..22 {
                let seed = (k as f32 * 12.9898).sin() * 43758.547;
                let fx = seed.fract().abs();
                let t = (age * 0.8 + fx).fract();
                let at = c + vec2((fx - 0.5) * 220.0, 50.0 - t * 140.0);
                let al = a * (1.0 - t) * 0.9;
                p.circle_filled(at, 2.0 + 2.0 * fx, fade(blue, al));
                p.circle_filled(at, 6.0 + 4.0 * fx, fade(blue, al * 0.15));
            }
            let rise = ease_out(age / 0.4) * 18.0;
            p.text(c - vec2(-2.0, rise - 3.0), Align2::CENTER_CENTER, format!("+{n} XP"), anton(44.0), fade(Color32::BLACK, a * 0.5));
            p.text(c - vec2(0.0, rise), Align2::CENTER_CENTER, format!("+{n} XP"), anton(44.0), fade(blue, a));
            // the level bar filling up to where you are now
            let lv = save::level_of(app.save.xp);
            let before = (lv.into as f32 - n as f32).max(0.0) / lv.need as f32;
            let now = lv.into as f32 / lv.need as f32;
            let k = before + (now - before) * ease_out((age - 0.3) / 1.0);
            let br = Rect::from_center_size(c + vec2(0.0, 40.0 - rise), vec2(220.0, 12.0));
            p.rect_filled(br, 6.0, fade(Color32::from_black_alpha(160), a));
            p.rect_filled(Rect::from_min_size(br.min, vec2(br.width() * k.clamp(0.0, 1.0), br.height())), 6.0, fade(blue, a));
            p.text(br.center_bottom() + vec2(0.0, 6.0), Align2::CENTER_TOP, format!("LEVEL {}", lv.lv), bold(13.0), fade(Color32::WHITE, a));
        }
        crate::app::Reward::Mmr { mmr, delta } => {
            // a card sliding in from the right, the rating counting to its new number
            let slide = ease_out(age / 0.35) * (1.0 - ease_in((age - (crate::app::REWARD_DUR - 0.35)) / 0.35));
            let w = 230.0;
            let r = Rect::from_min_size(pos2(sr.right() - slide * (w + 16.0), c.y - 40.0), vec2(w, 80.0));
            let up = delta >= 0;
            let col = if up { GOOD } else { BAD };
            p.rect_filled(r, 16.0, fade(PANEL, a));
            p.rect_stroke(r, 16.0, Stroke::new(2.0, fade(col, a)), StrokeKind::Inside);
            // a ring pulsing out when it lands
            let pr = ease_out((age - 0.35) / 0.6);
            if pr > 0.0 && pr < 1.0 {
                p.rect_stroke(r.expand(pr * 14.0), 16.0 + pr * 14.0, Stroke::new(2.0, fade(col, a * (1.0 - pr))), StrokeKind::Outside);
            }
            p.text(r.left_top() + vec2(16.0, 10.0), Align2::LEFT_TOP, "RATING", bold(13.0), fade(MUTED, a));
            let shown = mmr as f32 - delta as f32 * (1.0 - ease_out((age - 0.4) / 1.0));
            p.text(r.left_top() + vec2(16.0, 28.0), Align2::LEFT_TOP, format!("{}", shown.round() as i32), anton(34.0), fade(Color32::WHITE, a));
            let dr = p.text(r.right_center() - vec2(16.0, 0.0), Align2::RIGHT_CENTER, format!("{}", delta.abs()), anton(28.0), fade(col, a));
            let tc = pos2(dr.left() - 14.0, r.center().y);
            let tri = if up { vec![tc + vec2(-9.0, 7.0), tc + vec2(9.0, 7.0), tc + vec2(0.0, -8.0)] } else { vec![tc + vec2(-9.0, -7.0), tc + vec2(9.0, -7.0), tc + vec2(0.0, 8.0)] };
            p.add(egui::Shape::convex_polygon(tri, fade(col, a), Stroke::NONE));
        }
    }
}

/// The patch notes, after an update, over the main menu.
fn patch_notes(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let Some(from) = app.patch_from else { return };
    if app.screen != Screen::Home || app.sheet != Sheet::None {
        return;
    }
    // after an update the last few builds' notes; from settings (from 0) all of them
    let notes: Vec<&(u32, &[&str])> = PATCH_NOTES.iter().filter(|(b, _)| *b > from).take(if from == 0 { usize::MAX } else { 3 }).collect();
    if notes.is_empty() {
        app.patch_from = None;
        return;
    }
    let full = full_rect();
    let w = (sr.width() - 32.0).min(420.0);
    let mut close = false;
    egui::Area::new(egui::Id::new("patch_back")).order(egui::Order::Foreground).fixed_pos(full.min).show(ctx, |ui| {
        let (_, resp) = ui.allocate_exact_size(full.size(), Sense::click());
        ui.painter().rect_filled(full, 0.0, Color32::from_black_alpha(150));
        close |= resp.clicked();
    });
    egui::Area::new(egui::Id::new("patch")).order(egui::Order::Tooltip).pivot(Align2::CENTER_CENTER).fixed_pos(sr.center()).show(ctx, |ui| {
        fill_room(ui, sr);
        panel().show(ui, |ui| {
            ui.set_width(w - 32.0);
            ui.label(RichText::new("WHAT'S NEW").font(anton(28.0)).color(GOLD));
            egui::ScrollArea::vertical().max_height(sr.height() * 0.55).show(ui, |ui| {
                for (b, lines) in notes {
                    label_caps(ui, &format!("Build {b}"));
                    for l in lines.iter() {
                        ui.horizontal_top(|ui| {
                            ui.label(RichText::new("•").color(GOLD).size(15.0));
                            ui.add(egui::Label::new(RichText::new(*l).size(15.0).color(Color32::WHITE)).wrap());
                        });
                        ui.add_space(2.0);
                    }
                }
            });
            ui.add_space(6.0);
            if big(ui, "LET'S GO", true, w - 32.0).clicked() {
                close = true;
            }
        });
    });
    if close {
        app.patch_from = None;
    }
}

fn invite_prompt(app: &mut FlunkiApp, ctx: &egui::Context) {
    if matches!(app.screen, Screen::Playing | Screen::Paused) {
        return;
    }
    let Some(i) = app.social.invite.as_ref() else { return };
    let (name, room) = (i.name.clone(), i.room.clone());
    let mut act = 0;
    egui::Area::new(egui::Id::new("invite")).order(egui::Order::Tooltip).pivot(Align2::CENTER_TOP).fixed_pos(anc(Align2::CENTER_TOP, vec2(0.0, 84.0))).show(ctx, |ui| {
        panel().show(ui, |ui| {
            ui.label(RichText::new(format!("{name} invites you")).font(anton(22.0)).color(GOLD));
            ui.label(RichText::new(format!("Match {room}")).color(MUTED).size(14.0));
            ui.horizontal(|ui| {
                if big(ui, "JOIN", true, 120.0).clicked() {
                    act = 1;
                }
                if big(ui, "NOT NOW", false, 120.0).clicked() {
                    act = 2;
                }
            });
        });
    });
    match act {
        1 => app.accept_invite(),
        2 => app.social.invite = None,
        _ => {}
    }
}
fn friends_sheet(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    if let Some(code) = app.social.open_chat.clone() {
        chat_sheet(app, ctx, sr, &code);
        return;
    }
    if let Some(code) = app.social.open_stats.clone() {
        pair_stats_sheet(app, ctx, sr, &code);
        return;
    }
    let mut close = false;
    // your room, to invite friends to (during the match too: they come in to watch, and play the next one)
    let room = app.net.as_ref().filter(|n| n.in_room).map(|n| n.code.clone());
    enum Act {
        Add(String),
        Remove(String),
        Chat(String),
        Stats(String),
        Invite(String),
        Copy(String),
        /// a friend's room: watch their match (true), or join their lobby
        Go(String, bool),
    }
    let mut act = None;
    tall_sheet(ctx, sr, "friends", 0.72, |ui, w, h| {
        if sheet_head(ui, "Friends") {
            close = true;
        }
        if !app.save.online() {
            login_box(app, ui, w, "Log in to add friends, chat and invite them to a match.");
            return;
        }
        // invites and messages while the game is away: the browser or the phone has to allow them first
        if app.save.settings.notify && app.notify_state() == "ask" {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{BELL} Hear about invites and messages while you're away")).color(MUTED).size(13.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let b = small_btn(ui, "Turn on");
                    NOTIFY_RECTS.with(|t| t.borrow_mut().push(b.rect));
                    if b.clicked() {
                        app.ask_notify();
                    }
                });
            });
        }
        let so = &mut app.social;
        egui::ScrollArea::vertical().id_salt("friendlist").max_height(h - 52.0).auto_shrink([false, false]).show(ui, |ui| {
        if !so.err.is_empty() {
            ui.label(RichText::new(so.err.clone()).color(BAD).size(14.0));
        }
        if !so.ready {
            ui.label(RichText::new(if so.stopped { "Friends aren't available: update the game" } else { "Connecting to the server…" }).color(MUTED));
        } else {
            ui.horizontal(|ui| {
                ui.label(RichText::new("YOUR CODE").size(12.0).color(MUTED));
                ui.label(RichText::new(so.code.clone()).font(anton(26.0)).color(GOLD));
                if small_btn(ui, &format!("{COPY} Copy")).clicked() {
                    act = Some(Act::Copy(so.code.clone()));
                }
            });
            ui.label(RichText::new("Give this to a friend, or add theirs:").color(MUTED).size(13.0));
            ui.horizontal(|ui| {
                text_field(ui, "friendcode", egui::TextEdit::singleline(&mut so.add_in).hint_text("FRIEND CODE").char_limit(crate::net::CODE_LEN).desired_width(w - 110.0).margin(vec2(12.0, 11.0)).font(anton(18.0)));
                so.add_in = so.add_in.to_uppercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
                if big(ui, "ADD", false, 90.0).clicked() && !so.add_in.is_empty() {
                    act = Some(Act::Add(std::mem::take(&mut so.add_in)));
                }
            });
        }
        if !so.requests.is_empty() {
            label_caps(ui, "Want to be friends");
            for f in &so.requests {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(f.name.clone()).color(Color32::WHITE).size(16.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if small_btn(ui, "Decline").clicked() {
                            act = Some(Act::Remove(f.code.clone()));
                        }
                        if small_btn(ui, "Accept").clicked() {
                            act = Some(Act::Add(f.code.clone()));
                        }
                    });
                });
            }
        }
        if !so.friends.is_empty() {
            label_caps(ui, "Your friends");
        } else if so.ready && so.requests.is_empty() {
            ui.label(RichText::new("No friends yet. Trade codes and add each other.").color(MUTED).size(14.0));
        }
        let mut list: Vec<_> = so.friends.iter().collect();
        list.sort_by_key(|f| (!f.online, f.name.to_lowercase()));
        for f in list {
            egui::Frame::NONE.fill(CARD).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
                ui.set_width(w - 20.0);
                ui.horizontal(|ui| {
                    let (txt, col) = status_text(f);
                    let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
                    face(ui.painter(), &mut so.pics, &f.code, &f.name, r.center(), 19.0);
                    ui.painter().circle_filled(r.right_bottom() - vec2(5.0, 5.0), 6.0, CARD);
                    ui.painter().circle_filled(r.right_bottom() - vec2(5.0, 5.0), 4.5, col);
                    ui.vertical(|ui| {
                        ui.label(RichText::new(f.name.clone()).color(Color32::WHITE).size(16.0));
                        ui.label(RichText::new(txt).color(MUTED).size(13.0));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let chat = if f.unread > 0 { format!("Chat ({})", f.unread) } else { "Chat".to_string() };
                        if small_btn(ui, &chat).clicked() {
                            act = Some(Act::Chat(f.code.clone()));
                        }
                        if small_btn(ui, "Stats").clicked() {
                            act = Some(Act::Stats(f.code.clone()));
                        }
                        // offline friends get a notification on their phone
                        let theirs = f.online && !f.room.is_empty();
                        let together = theirs && room.as_deref() == Some(f.room.as_str());
                        if room.is_some() && !together && f.status != crate::net::STATUS_MATCH && small_btn(ui, "Invite").clicked() {
                            act = Some(Act::Invite(f.code.clone()));
                        }
                        // in a match or a lobby of their own: go and watch, or join in
                        if theirs && !together {
                            let watch = f.status == crate::net::STATUS_MATCH;
                            if ui.add(egui::Button::new(RichText::new(if watch { format!("{VIDEO} Watch") } else { format!("{SIGN_IN} Join") }).size(15.0).color(INK)).fill(GOLD).corner_radius(CornerRadius::same(10))).clicked() {
                                act = Some(Act::Go(f.room.clone(), watch));
                            }
                        }
                    });
                });
            });
        }
        if !so.sent.is_empty() {
            label_caps(ui, "Waiting for an answer");
            for f in &so.sent {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(f.name.clone()).color(MUTED).size(15.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if small_btn(ui, "Cancel").clicked() {
                            act = Some(Act::Remove(f.code.clone()));
                        }
                    });
                });
            }
        }
        });
    });
    use crate::net::ToServer as T;
    app.social.err = if act.is_some() { String::new() } else { std::mem::take(&mut app.social.err) };
    match act {
        Some(Act::Add(code)) => app.social.send(T::FriendAdd { code }),
        Some(Act::Remove(code)) => app.social.send(T::FriendRemove { code }),
        Some(Act::Chat(code)) => app.social.open(&code),
        Some(Act::Stats(code)) => app.social.open_stats_for(&code),
        Some(Act::Invite(to)) => {
            let name = app.social.name_of(&to);
            let online = app.social.friends.iter().any(|f| f.code == to && f.online);
            app.social.send(T::Invite { to, room: room.clone().unwrap_or_default() });
            app.hint = Some((if online { format!("Invited {name}") } else { format!("Invited {name}: they'll get a notification") }, 2.0));
        }
        Some(Act::Copy(code)) => {
            copy_text(ctx, &code);
            app.lock_note = Some((format!("{CHECK} Copied {code}"), 1.6));
        }
        Some(Act::Go(code, watch)) => {
            audio::ui(Cue::TapBig);
            app.go_to_room(&code, watch);
        }
        None => {}
    }
    if close {
        app.sheet = Sheet::None;
    }
}
/// What you've played with this friend. The server keeps count, so it's the same on any screen.
fn pair_stats_sheet(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect, code: &str) {
    let mut back = false;
    let name = app.social.name_of(code);
    let st = app.social.stats.get(code).cloned();
    tall_sheet(ctx, sr, "pairstats", 0.72, |ui, w, h| {
        ui.horizontal(|ui| {
            if small_btn(ui, BACK).clicked() {
                back = true;
            }
            ui.label(RichText::new(format!("You & {name}")).font(anton(24.0)).color(GOLD));
        });
        let Some(st) = st.as_ref() else {
            ui.label(RichText::new(if app.social.err.is_empty() { "Getting the numbers…".to_string() } else { app.social.err.clone() }).color(MUTED));
            return;
        };
        let played = st.together + st.against;
        if played == 0 {
            ui.label(RichText::new(format!("You haven't finished an online match with {name} yet. Matches you play together or against each other from now on show up here.")).color(MUTED).size(14.0));
            return;
        }
        egui::ScrollArea::vertical().id_salt("pairstats").max_height(h - 52.0).auto_shrink([false, false]).show(ui, |ui| {
            let row = |ui: &mut Ui, k: &str, v: String| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(k).color(MUTED).size(15.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(v).color(Color32::WHITE).font(bold(16.0)));
                    });
                });
            };
            let rate = |h: u32, t: u32| if t == 0 { "–".to_string() } else { format!("{h} of {t} ({:.0}%)", h as f32 * 100.0 / t as f32) };
            label_caps(ui, "Against each other");
            if st.against == 0 {
                ui.label(RichText::new("No matches yet").color(MUTED).size(14.0));
            } else {
                row(ui, "You – them", format!("{} – {}", st.my_wins, st.their_wins));
            }
            label_caps(ui, "On the same team");
            if st.together == 0 {
                ui.label(RichText::new("No matches yet").color(MUTED).size(14.0));
            } else {
                row(ui, "Won", format!("{} of {}", st.together_wins, st.together));
            }
            label_caps(ui, "In those matches");
            row(ui, "Your hits", rate(st.my_hits, st.my_throws));
            row(ui, "Their hits", rate(st.their_hits, st.their_throws));
            let m = st.seconds / 60;
            row(ui, "Played", if m >= 60 { format!("{} h {} min", m / 60, m % 60) } else { format!("{m} min") });
            label_caps(ui, "Latest matches");
            for r in &st.recent {
                let (txt, col) = if r.won { ("Won", GOOD) } else { ("Lost", BAD) };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(txt).color(col).font(bold(15.0)));
                    ui.label(RichText::new(format!("{} · {}", if r.together { "same team" } else { "against" }, ArenaKey::from_id(&r.arena).name())).color(Color32::WHITE).size(14.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(format!("hits {} – {}", r.my_hits, r.their_hits)).color(MUTED).size(13.0));
                    });
                });
            }
        });
    });
    if back {
        app.social.open_stats = None;
    }
}
fn chat_sheet(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect, code: &str) {
    let mut back = false;
    let mut unfriend = false;
    let name = app.social.name_of(code);
    let me = app.social.code.clone();
    let online = app.social.friends.iter().find(|f| f.code == code).map_or(("", MUTED), status_text);
    let msgs = app.social.chats.get(code).cloned().unwrap_or_default();
    tall_sheet(ctx, sr, "chat", 0.72, |ui, w, h| {
        ui.horizontal(|ui| {
            if small_btn(ui, BACK).clicked() {
                back = true;
            }
            ui.label(RichText::new(name.clone()).font(anton(24.0)).color(GOLD));
            ui.label(RichText::new(online.0).color(online.1).size(13.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if small_btn(ui, "Remove").clicked() {
                    unfriend = true;
                }
            });
        });
        let err = app.social.err.clone();
        if !err.is_empty() {
            ui.label(RichText::new(err).color(BAD).size(13.0));
        }
        // the message box stays put under this, however long the chat gets
        let log_h = h - 118.0;
        egui::ScrollArea::vertical().id_salt("chatlog").max_height(log_h).min_scrolled_height(log_h).auto_shrink([false, false]).stick_to_bottom(true).show(ui, |ui| {
            ui.set_width(w);
            if msgs.is_empty() {
                ui.label(RichText::new(format!("Nothing yet. Say hi to {name}. They'll get it even if they're offline.")).color(MUTED).size(14.0));
            }
            for m in &msgs {
                let mine = m.from == me;
                let layout = if mine { Layout::right_to_left(Align::TOP) } else { Layout::left_to_right(Align::TOP) };
                ui.with_layout(layout, |ui| {
                    egui::Frame::NONE.fill(if mine { Color32::from_rgb(0x8a, 0x6a, 0x1a) } else { CARD }).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::symmetric(11, 7)).show(ui, |ui| {
                        ui.set_max_width(w * 0.75);
                        ui.add(egui::Label::new(RichText::new(m.text.clone()).color(Color32::WHITE).size(16.0)).wrap());
                    });
                });
                ui.add_space(3.0);
            }
        });
        ui.horizontal(|ui| {
            let so = &mut app.social;
            let r = text_field(ui, "chat", egui::TextEdit::singleline(&mut so.say_in).hint_text("Message…").char_limit(crate::net::MAX_CHAT).desired_width(w - 100.0).margin(vec2(12.0, 11.0)).font(FontId::proportional(16.0)));
            let enter = submitted(ui, &r, "chat");
            let tap = big(ui, "SEND", true, 84.0).clicked();
            if (tap || enter) && !so.say_in.trim().is_empty() {
                so.err.clear();
                so.say_open_chat();
                #[cfg(not(target_os = "android"))]
                r.request_focus();
            }
            if tap {
                // on a phone the keyboard stays up for the next message
                keep_typing(so.say_in.is_empty());
            }
        });
    });
    if back {
        app.social.open_chat = None;
    }
    if unfriend {
        app.social.send(crate::net::ToServer::FriendRemove { code: code.to_string() });
        app.social.open_chat = None;
    }
}
/// Put a code on the clipboard, each platform its own way.
pub(crate) fn copy_text(ctx: &egui::Context, t: &str) {
    #[cfg(target_os = "android")]
    {
        let _ = ctx;
        crate::android::copy_text(t);
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = ctx;
        web_copy(t);
    }
    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    ctx.copy_text(t.to_string());
}
/// `navigator.clipboard` only exists on https (and localhost): otherwise the old way, a selected
/// textarea and `execCommand`. Everything through `Reflect`, as a missing API mustn't throw.
#[cfg(target_arch = "wasm32")]
fn web_copy(t: &str) {
    use js_sys::{Function, Reflect};
    use wasm_bindgen::{JsCast, JsValue};
    let Some(w) = web_sys::window() else { return };
    let get = |o: &JsValue, k: &str| Reflect::get(o, &k.into()).ok().filter(|v| !v.is_undefined() && !v.is_null());
    let call = |o: &JsValue, k: &str, args: &[JsValue]| get(o, k).and_then(|f| f.dyn_into::<Function>().ok()).and_then(|f| f.apply(o, &args.iter().cloned().collect()).ok());
    let w: JsValue = w.into();
    if let Some(clip) = get(&w, "navigator").and_then(|n| get(&n, "clipboard")) {
        if let Some(p) = call(&clip, "writeText", &[t.into()]) {
            // a refusal arrives later, as a rejected promise: nobody needs to hear of it
            if let Ok(p) = p.dyn_into::<js_sys::Promise>() {
                let ignore = wasm_bindgen::closure::Closure::<dyn FnMut(JsValue)>::new(|_: JsValue| {});
                let _ = p.catch(&ignore);
                ignore.forget();
            }
            return;
        }
    }
    let Some(doc) = get(&w, "document") else { return };
    let Some(ta) = call(&doc, "createElement", &["textarea".into()]) else { return };
    let _ = Reflect::set(&ta, &"value".into(), &t.into());
    if let Some(body) = get(&doc, "body") {
        call(&body, "appendChild", &[ta.clone()]);
        call(&ta, "select", &[]);
        call(&doc, "execCommand", &["copy".into()]);
        call(&body, "removeChild", &[ta]);
    }
}
/// A small copy button after a code; says so when done.
fn copy_btn(app: &mut FlunkiApp, ui: &mut Ui, code: &str) {
    if small_btn(ui, &format!("{COPY} Copy")).clicked() && !code.is_empty() {
        copy_text(ui.ctx(), code);
        app.lock_note = Some((format!("{CHECK} Copied {code}"), 1.6));
    }
}

/// Username and password, to log in or make an account (the web version).
fn login_box(app: &mut FlunkiApp, ui: &mut Ui, w: f32, why: &str) {
    ui.label(RichText::new(why).color(Color32::WHITE).size(15.0));
    ui.label(RichText::new("Your XP, stats and records are kept with your account, on any device.").color(MUTED).size(13.0));
    let busy = app.social.busy;
    let ru = text_field(ui, "loginuser", egui::TextEdit::singleline(&mut app.login_user).hint_text("Username").char_limit(net::USER_MAX).desired_width(w).margin(vec2(12.0, 10.0)).font(FontId::proportional(18.0)));
    let next = submitted(ui, &ru, "loginuser");
    let r = text_field(ui, "loginpass", egui::TextEdit::singleline(&mut app.login_pass).password(true).hint_text("Password").char_limit(net::PASS_MAX).desired_width(w).margin(vec2(12.0, 10.0)).font(FontId::proportional(18.0)));
    // enter in the username goes on to the password (on a computer; a phone's keyboard just closes)
    if next && !cfg!(target_os = "android") {
        r.request_focus();
    }
    let enter = submitted(ui, &r, "loginpass");
    if !app.social.auth_err.is_empty() {
        ui.label(RichText::new(app.social.auth_err.clone()).color(BAD).size(14.0));
    }
    let mut go = None;
    if busy {
        ui.label(RichText::new("Checking…").color(MUTED));
    } else {
        ui.horizontal(|ui| {
            let hw = (w - 10.0) / 2.0;
            if big(ui, "LOG IN", true, hw).clicked() || enter {
                go = Some(false);
            }
            if big(ui, "SIGN UP", false, hw).clicked() {
                go = Some(true);
            }
        });
        ui.label(RichText::new(format!("New here? Pick a username ({}–{} letters or digits; it's your player's name) and a password of at least {} characters, then Sign up.", net::USER_MIN, net::USER_MAX, net::PASS_MIN)).color(MUTED).size(13.0));
    }
    if let Some(new) = go {
        // say what's wrong before asking the server
        let err = if let Err(e) = net::clean_user(&app.login_user) {
            Some(e)
        } else if new && app.login_pass.chars().count() < net::PASS_MIN {
            Some(format!("A password has at least {} characters", net::PASS_MIN))
        } else if app.login_pass.is_empty() {
            Some("Enter your password".to_string())
        } else {
            None
        };
        match err {
            Some(e) => app.social.auth_err = e,
            None => {
                let name = app.save.profile.name.clone();
                let (u, p) = (app.login_user.clone(), app.login_pass.clone());
                app.social.log_in(&u, &p, &name, new);
            }
        }
    }
}

fn account_sheet(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let mut close = false;
    sheet(ctx, sr, "account", sheet_room(sr), |ui, w| {
        if sheet_head(ui, "Account") {
            close = true;
        }
        if app.save.locked() {
            login_box(app, ui, w, "Log in to play online, add friends and earn XP.");
        } else if !app.save.logged_in() {
            // the phone plays offline without one; online needs it
            login_box(app, ui, w, "Log in to play online, add friends, earn coins and get on the leaderboards. Sign up and this phone's player and progress come along.");
            ui.label(RichText::new("Logging in to another account switches to it; log out to get this phone's own player back.").color(MUTED).size(13.0));
        } else {
            ui.label(RichText::new(format!("{CHECK} Logged in as {}", app.save.user)).color(GOOD).size(16.0));
            close |= done_row(ui, w);
        }
    });
    if close {
        app.sheet = Sheet::None;
    }
}

// ---------- coins ----------
/// Show the leaderboard, freshly asked for.
fn open_board(app: &mut FlunkiApp) {
    app.social.ask_board(app.board);
    app.board_pick = None;
    app.sheet = Sheet::Board;
}

/// Hats for coins. The server keeps the coins and what's bought, and says yes or no.
/// The leaderboards: online matches against people only, each kept by the server.
/// Someone on the leaderboard: their numbers, and asking them to be friends (or your numbers together, once you are).
fn board_player(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect, r: &net::BoardRow) {
    let mut back = false;
    let mut add = false;
    let mut together = false;
    tall_sheet(ctx, sr, "boardplayer", 0.72, |ui, w, h| {
        ui.horizontal(|ui| {
            if small_btn(ui, BACK).clicked() {
                back = true;
            }
            ui.label(RichText::new(fit(ui.painter(), &r.name, anton(24.0), w - 70.0)).font(anton(24.0)).color(GOLD));
        });
        egui::ScrollArea::vertical().id_salt("boardplayer").max_height(h - 52.0).auto_shrink([false, false]).show(ui, |ui| {
            let row = |ui: &mut Ui, k: &str, v: String| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(k).color(MUTED).size(15.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(v).color(Color32::WHITE).font(bold(16.0)));
                    });
                });
            };
            let board = net::BOARDS.iter().chain(net::BOARD_DRILLS.iter()).find(|b| b.0 == app.board).map_or("", |b| b.1);
            label_caps(ui, "Online matches");
            row(ui, &format!("Place ({board})"), format!("#{}", r.rank));
            if app.board >= net::BOARD_DRILL && r.drill > 0.0 {
                row(ui, &format!("Best ({board})"), if app.board == net::BOARD_DRILL { format!("{} pts", r.drill.round() as u32) } else { format!("{:.1} s", r.drill) });
            }
            row(ui, "MMR", r.rating.to_string());
            row(ui, "Won", format!("{} of {}", r.wins, r.played));
            if r.played > 0 {
                row(ui, "Win rate", format!("{:.0}%", 100.0 * r.wins as f32 / r.played as f32));
            }
            row(ui, "Hits", if r.throws == 0 { "–".to_string() } else { format!("{} of {} ({:.0}%)", r.hits, r.throws, 100.0 * r.hits as f32 / r.throws as f32) });
            row(ui, "Coins", format!("{COIN} {}", r.coins));
            ui.add_space(8.0);
            let so = &app.social;
            if r.code == so.code {
                ui.label(RichText::new("That's you!").color(MUTED).size(14.0));
            } else if so.friends.iter().any(|f| f.code == r.code) {
                ui.label(RichText::new(format!("{CHECK} You're friends")).color(GOOD).size(14.0));
                if big(ui, "YOU & THEM", false, w).clicked() {
                    together = true;
                }
            } else if so.sent.iter().any(|f| f.code == r.code) {
                ui.label(RichText::new(format!("{CHECK} Friend request sent")).color(MUTED).size(14.0));
            } else {
                let asked = so.requests.iter().any(|f| f.code == r.code);
                if asked {
                    ui.label(RichText::new("They asked to be your friend").color(MUTED).size(14.0));
                }
                if big(ui, if asked { "ACCEPT FRIEND REQUEST" } else { "ADD AS FRIEND" }, true, w).clicked() {
                    add = true;
                }
            }
            if !app.social.err.is_empty() {
                ui.label(RichText::new(app.social.err.clone()).color(BAD).size(14.0));
            }
        });
    });
    if add {
        audio::ui(Cue::Tap);
        app.social.err.clear();
        app.social.send(net::ToServer::FriendAdd { code: r.code.clone() });
    }
    if together {
        app.board_pick = None;
        app.sheet = Sheet::Friends;
        app.social.open_stats_for(&r.code);
    }
    if back {
        app.social.err.clear();
        app.board_pick = None;
    }
}

fn board_sheet(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    if let Some(r) = app.board_pick.clone() {
        board_player(app, ctx, sr, &r);
        return;
    }
    let mut close = false;
    let mut tapped = None;
    let mut pick = None;
    tall_sheet(ctx, sr, "board", 0.78, |ui, w, h| {
        if sheet_head(ui, "Leaderboard") {
            close = true;
        }
        if !app.save.online() {
            login_box(app, ui, w, "Log in to see the leaderboards and get on them.");
            return;
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let sw = ((w - 4.0 * 6.0) / 5.0).max(50.0);
            for (k, name) in net::BOARDS {
                if seg(ui, name, app.board == k, false, sw).clicked() {
                    pick = Some(k);
                }
            }
        });
        // the drills' boards: everyone's best
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let sw = ((w - 2.0 * 6.0) / 3.0).max(50.0);
            for (k, name) in net::BOARD_DRILLS {
                if seg(ui, name, app.board == k, false, sw).clicked() {
                    pick = Some(k);
                }
            }
        });
        let by = app.board;
        let drill = by >= net::BOARD_DRILL;
        let value = |r: &net::BoardRow| match by {
            net::BOARD_DRILL => format!("{} pts", r.drill.round() as u32),
            _ if drill => format!("{:.1} s", r.drill),
            net::BOARD_WINS => format!("{}", r.wins),
            net::BOARD_COINS => format!("{COIN} {}", r.coins),
            net::BOARD_HITS => format!("{}", r.hits),
            net::BOARD_ACCURACY => format!("{:.0}%", 100.0 * r.hits as f32 / r.throws.max(1) as f32),
            _ => format!("{}", r.rating),
        };
        let sub = |r: &net::BoardRow| format!("{} MMR · {} won of {} · {} hits", r.rating, r.wins, r.played, r.hits);
        let me = app.social.code.clone();
        let mut line = |ui: &mut Ui, r: &net::BoardRow| {
            let (rr, resp) = ui.allocate_exact_size(vec2(w, 48.0), Sense::click());
            if resp.clicked() {
                tapped = Some(r.clone());
            }
            let p = ui.painter();
            let mine = r.code == me;
            let card = if resp.hovered() { Color32::from_white_alpha(28) } else { CARD };
            p.rect_filled(rr, 10.0, if mine { Color32::from_rgba_unmultiplied(0xf2, 0xb6, 0x32, 30) } else { card });
            let medal = match r.rank {
                1 => Some(GOLD),
                2 => Some(Color32::from_rgb(0xc8, 0xcc, 0xd0)),
                3 => Some(Color32::from_rgb(0xcd, 0x7f, 0x32)),
                _ => None,
            };
            let rc = rr.left_center() + vec2(22.0, 0.0);
            match medal {
                Some(c) => {
                    p.circle_filled(rc, 13.0, c);
                    p.text(rc, Align2::CENTER_CENTER, r.rank.to_string(), bold(15.0), INK);
                }
                None => {
                    p.text(rc, Align2::CENTER_CENTER, r.rank.to_string(), bold(15.0), MUTED);
                }
            }
            let v = value(r);
            let vg = p.layout_no_wrap(v, bold(18.0), GOLD);
            let vx = rr.right() - 12.0 - vg.size().x;
            p.galley(pos2(vx, rr.center().y - vg.size().y / 2.0), vg, GOLD);
            face(p, &mut app.social.pics, &r.code, &r.name, rr.left_center() + vec2(60.0, 0.0), 16.0);
            let tx = rr.left() + 84.0;
            let tw = vx - tx - 8.0;
            p.text(pos2(tx, rr.top() + 6.0), Align2::LEFT_TOP, fit(p, &r.name, bold(16.0), tw), bold(16.0), if mine { GOLD } else { Color32::WHITE });
            p.text(pos2(tx, rr.top() + 27.0), Align2::LEFT_TOP, fit(p, &sub(r), FontId::proportional(12.0), tw), FontId::proportional(12.0), MUTED);
        };
        let got = app.social.boards.get(&by).cloned();
        if !app.social.ready {
            ui.label(RichText::new("Connecting to the server…").color(MUTED));
        }
        let note = if drill {
            "Everyone's best in the drill, in the training hall.".to_string()
        } else {
            let acc = if by == net::BOARD_ACCURACY { format!("Hits per throw, from {} throws on. ", net::ACCURACY_MIN) } else { String::new() };
            format!("{acc}Online matches against other players count.")
        };
        ui.label(RichText::new(note).color(MUTED).size(13.0));
        let Some((rows, mine)) = got else { return };
        let below = mine.as_ref().filter(|m| m.rank as usize > rows.len());
        egui::ScrollArea::vertical().id_salt("boardlist").max_height(h - 172.0 - if below.is_some() { 54.0 } else { 0.0 }).auto_shrink([false, false]).show(ui, |ui| {
            if rows.is_empty() {
                ui.label(RichText::new(if drill { "Nobody on it yet: be the first!" } else { "Nobody on it yet: play someone online!" }).color(MUTED));
            }
            for r in &rows {
                line(ui, r);
            }
        });
        match (below, &mine) {
            (Some(m), _) => line(ui, m),
            (None, None) => {
                ui.label(RichText::new(if drill { "You're not on it yet: finish the drill in the training hall." } else { "You're not on it yet: play someone online." }).color(MUTED).size(13.0));
            }
            _ => {}
        }
    });
    if let Some(k) = pick {
        app.board = k;
        app.social.ask_board(k);
    }
    if let Some(r) = tapped {
        audio::ui(Cue::Tap);
        app.social.err.clear();
        app.board_pick = Some(r);
    }
    if close {
        app.sheet = Sheet::None;
    }
}

fn done_row(ui: &mut Ui, w: f32) -> bool {
    big(ui, "DONE", true, w).clicked()
}

/// A beer's bottle, drawn flat (the picker): its shape, the glass, the label and its band, the cap. `base`:
/// the middle of its bottom, `px`: how tall it's drawn.
pub(crate) fn bottle_icon(p: &egui::Painter, base: Pos2, px: f32, b: &crate::scene::BeerStyle) {
    use crate::scene::Shape;
    let (h, r, (l0, l1), _, _) = b.shape.dims();
    let k = px / 0.26;
    let at = |x: f32, y: f32| pos2(base.x + x * k, base.y - y * k);
    match b.shape {
        Shape::Can => {
            let body = Rect::from_min_max(at(-r, h), at(r, 0.0));
            p.rect_filled(body, 3.0, hex_col(b.label));
            p.rect_filled(Rect::from_min_max(at(-r, 0.062), at(r, 0.05)), 0.0, hex_col(b.band));
            p.rect_filled(Rect::from_min_max(at(-r * 0.82, h + 0.004), at(r * 0.82, h - 0.004)), 1.5, hex_col(b.cap));
            p.line_segment([at(-r * 0.55, 0.012), at(-r * 0.55, h - 0.012)], Stroke::new(1.5, Color32::from_white_alpha(70)));
            return;
        }
        Shape::Ball => {
            let c = at(0.0, r);
            p.circle_filled(c, r * k, hex_col(b.label));
            p.rect_filled(Rect::from_center_size(c, vec2(r * k * 2.0, 0.018 * k)), 0.0, hex_col(b.band));
            p.rect_filled(Rect::from_min_max(at(-0.021, h), at(0.021, h - 0.018)), 2.0, hex_col(b.cap));
            p.circle_filled(c - vec2(r * k * 0.35, r * k * 0.4), r * k * 0.25, Color32::from_white_alpha(50));
            return;
        }
        _ => {}
    }
    let g = b.glass;
    let glass = Color32::from_rgb((g[0] * 150.0) as u8, (g[1] * 150.0) as u8, (g[2] * 150.0) as u8);
    // the outline up one side (radius, height), as in the 3D bottle's profile, roughly
    let (shoulder, neck, nr) = match b.shape {
        Shape::Longneck => (0.15, 0.2, 0.0138),
        Shape::Pijpje => (0.12, 0.178, 0.0135),
        Shape::Steinie => (0.102, 0.146, 0.0155),
        Shape::Beugel => (0.15, 0.216, 0.0175),
        Shape::Can | Shape::Ball => return,
    };
    let half = [(r, 0.004), (r, shoulder), (nr, neck), (nr, h)];
    let mut pts: Vec<Pos2> = half.iter().map(|&(x, y)| at(x, y)).collect();
    pts.extend(half.iter().rev().map(|&(x, y)| at(-x, y)));
    p.add(egui::Shape::convex_polygon(pts, glass, Stroke::new(1.0, Color32::from_black_alpha(90))));
    // a highlight down the glass
    p.line_segment([at(-r * 0.55, 0.015), at(-r * 0.55, shoulder - 0.005)], Stroke::new(1.5, Color32::from_white_alpha(70)));
    let lab = Rect::from_min_max(at(-r * 1.02, l1), at(r * 1.02, l0));
    p.rect_filled(lab, 1.5, hex_col(b.label));
    p.rect_filled(Rect::from_min_max(pos2(lab.left(), lab.bottom() - lab.height() * 0.3), pos2(lab.right(), lab.bottom() - lab.height() * 0.17)), 0.0, hex_col(b.band));
    if b.shape == Shape::Beugel {
        p.circle_filled(at(0.0, h + 0.006), nr * k * 1.05, hex_col(b.cap));
    } else {
        p.rect_filled(Rect::from_min_max(at(-nr * 1.2, h + 0.008), at(nr * 1.2, h)), 1.0, hex_col(b.cap));
    }
}

/// Your profile picture: what it is now, and a button to pick another (or take it down). Online only.
fn pic_row(app: &mut FlunkiApp, ui: &mut Ui, w: f32) {
    label_caps(ui, "Profile picture");
    if !app.save.logged_in() && !(app.save.online() && app.social.ready) {
        ui.label(RichText::new("Log in to put up a picture.").color(MUTED).size(13.0));
        return;
    }
    let code = app.social.code.clone();
    let has = app.social.pics.get(&code).map_or(false, |p| !p.png.is_empty());
    let mut pick = false;
    let mut remove = false;
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
        let name = app.save.profile.name.clone();
        face(ui.painter(), &mut app.social.pics, &code, &name, r.center(), 30.0);
        ui.painter().circle_stroke(r.center(), 31.0, Stroke::new(2.0, GOLD));
        ui.vertical(|ui| {
            let b = ui.add(egui::Button::new(RichText::new(format!("{CAMERA} {}", if has { "Change picture" } else { "Choose a picture" })).size(15.0).color(INK)).fill(GOLD).corner_radius(CornerRadius::same(10)).min_size(vec2((w - 80.0).min(220.0), 36.0)));
            // the browser opens its file picker during the tap (`flunki_pic_hit`)
            PIC_RECTS.with(|t| t.borrow_mut().push(on_screen(b.rect)));
            pick = b.clicked();
            if has && small_btn(ui, "Remove").clicked() {
                remove = true;
            }
        });
    });
    ui.label(RichText::new("Friends and the leaderboards show it.").color(MUTED).size(12.0));
    if pick {
        audio::ui(Cue::Tap);
        app.pick_pic();
    }
    if remove {
        audio::ui(Cue::Tap);
        app.set_pic(String::new());
    }
}

/// The profile sheet's tabs (`FlunkiApp::profile_tab`).
const PROFILE_TABS: [&str; 5] = ["Me", "Colours", "Clothes", "Beer", "Ball"];

/// A ball's picture: its three colours in bands, a shine on top.
pub(crate) fn ball_icon(p: &egui::Painter, c: Pos2, r: f32, b: &crate::scene::BallStyle) {
    p.circle_filled(c, r, hex_col(b.cols[0]));
    // the other two as bands across it, clipped to the circle
    for (k, col) in [b.cols[1], b.cols[2]].iter().enumerate() {
        let y = c.y + (k as f32 * 0.7 - 0.05) * r;
        let n = 24;
        let pts: Vec<Pos2> = (0..=n)
            .map(|j| {
                let a = std::f32::consts::PI * j as f32 / n as f32;
                pos2(c.x - a.cos() * r, y)
            })
            .map(|q| {
                let dx = q.x - c.x;
                let h = (r * r - dx * dx).max(0.0).sqrt();
                pos2(q.x, q.y.clamp(c.y - h, c.y + h))
            })
            .collect();
        let mut band = pts.clone();
        for q in pts.iter().rev() {
            let dx = q.x - c.x;
            let h = (r * r - dx * dx).max(0.0).sqrt();
            band.push(pos2(q.x, (q.y + r * 0.32).clamp(c.y - h, c.y + h)));
        }
        p.add(egui::Shape::convex_polygon(band, hex_col(*col), Stroke::NONE));
    }
    p.circle_stroke(c, r, Stroke::new(1.5, Color32::from_black_alpha(90)));
    p.circle_filled(c + vec2(-r * 0.35, -r * 0.4), r * 0.22, Color32::from_white_alpha(70));
}

/// The balls you throw (`scene::BALLS`) or the beers you drink (`scene::BEERS`): the free one, and those
/// bought in the shop to pick from; the rest show their price and take you to the shop. Everyone online
/// sees yours.
fn ball_beer_picker(app: &mut FlunkiApp, ui: &mut Ui, w: f32, ball: bool) -> bool {
    let mut changed = false;
    let mut shop = None;
    label_caps(ui, if ball { "Your ball" } else { "Your beer" });
    let n = if ball { crate::scene::BALLS.len() } else { crate::scene::BEERS.len() };
    let cw = ((w - 3.0 * 8.0) / 4.0).floor();
    let th = if ball { 92.0 } else { 100.0 };
    for row in 0..n.div_ceil(4) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for i in row * 4..(row * 4 + 4).min(n) {
                let item = if ball { net::ball_item(i as u8) } else { net::beer_item(i as u8) };
                let have = app.save.has_item(item);
                let sel = (if ball { app.save.my_ball() } else { app.save.my_beer() }) as usize == i;
                let (r, resp) = ui.allocate_exact_size(vec2(cw, th), Sense::click());
                let p = ui.painter();
                p.rect_filled(r, 12.0, if sel { Color32::from_rgba_unmultiplied(0xf2, 0xb6, 0x32, 40) } else if resp.hovered() { Color32::from_white_alpha(22) } else { CARD });
                if sel {
                    p.rect_stroke(r, 12.0, Stroke::new(2.0, GOLD), StrokeKind::Inside);
                }
                let name = if ball {
                    let b = &crate::scene::BALLS[i];
                    ball_icon(p, pos2(r.center().x, r.top() + 38.0), 24.0, b);
                    b.name
                } else {
                    let b = &crate::scene::BEERS[i];
                    bottle_icon(p, pos2(r.center().x, r.top() + 72.0), 62.0, b);
                    b.name
                };
                if !have {
                    p.rect_filled(r, 12.0, Color32::from_black_alpha(110));
                }
                let price = net::price_of(item).unwrap_or(0);
                let (label, col) = if have { (name.to_string(), if sel { GOLD } else { Color32::WHITE }) } else { (format!("{COIN} {price}"), Color32::from_rgb(0xff, 0xd8, 0x4a)) };
                p.text(pos2(r.center().x, r.bottom() - 11.0), Align2::CENTER_CENTER, fit(p, &label, bold(12.0), cw - 6.0), bold(12.0), col);
                if resp.clicked() {
                    if !have {
                        shop = Some(item);
                    } else if !sel {
                        audio::ui(Cue::Tick);
                        if ball {
                            app.save.profile.ball = i as u8;
                        } else {
                            app.save.profile.beer = i as u8;
                        }
                        changed = true;
                    }
                }
            }
        });
    }
    ui.label(RichText::new(if ball { "More balls in the item shop." } else { "More beers in the item shop." }).color(MUTED).size(12.0));
    if let Some(item) = shop {
        audio::ui(Cue::Tap);
        shop::open_at(app, item);
    }
    changed
}

fn profile_sheet(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let mut close = false;
    // partly: the player you're dressing stays in view above it
    sheet(ctx, sr, "profile", sr.height() * 0.62, |ui, w| {
        if sheet_head(ui, "Your player") {
            close = true;
        }
        if app.save.locked() {
            login_box(app, ui, w, "Log in to make your player your own.");
            return;
        }
        let lv = app.save.level();
        let mut changed = false;
        let mut note: Option<(String, u32)> = None;
        // tabs: you, your colours, your clothes, your beer, your ball
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let tw = ((w - 4.0 * 6.0) / 5.0).floor();
            for (k, name) in PROFILE_TABS.iter().enumerate() {
                if seg(ui, name, app.profile_tab as usize == k, false, tw).clicked() && app.profile_tab as usize != k {
                    audio::ui(Cue::Tick);
                    app.profile_tab = k as u8;
                }
            }
        });
        ui.add_space(4.0);
        match app.profile_tab {
            0 => {
                if app.save.logged_in() {
                    // the username is the name
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Name").color(MUTED));
                        ui.label(RichText::new(app.save.user.clone()).font(bold(18.0)).color(Color32::WHITE));
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Name").color(MUTED));
                        let r = text_field(ui, "name", egui::TextEdit::singleline(&mut app.name_edit).char_limit(16).desired_width(w - 70.0).margin(vec2(12.0, 9.0)).font(FontId::proportional(18.0)));
                        if r.changed() {
                            let n: String = app.name_edit.chars().filter(|c| !c.is_control()).collect();
                            if !n.trim().is_empty() {
                                app.save.profile.name = n.trim().to_string();
                                app.save.store();
                            }
                        }
                    });
                }
                pic_row(app, ui, w);
                label_caps(ui, "Voice");
                ui.horizontal_wrapped(|ui| {
                    for (i, v) in save::VOICES.iter().enumerate() {
                        let need = save::unlock_lv(Unlock::Voice(i));
                        let locked = lv < need;
                        if seg(ui, v.0, app.save.profile.voice == i, locked, 70.0).clicked() {
                            if locked {
                                note = Some(("voice".into(), need));
                            } else {
                                app.save.profile.voice = i;
                                changed = true;
                                let (txt, lang) = voice::QM_SAY[0];
                                voice::speak(txt, lang, v.1, v.2, app.audio.volume.max(0.1));
                            }
                        }
                    }
                });
            }
            1 => {
                let rows: [(&str, &[u32], fn(usize) -> Option<Unlock>, usize); 4] = [
                    ("Shirt", &save::SWATCHES, |i| Some(Unlock::Shirt(i)), app.save.profile.color),
                    ("Skin", &save::SKIN_OPTS, |_| None, app.save.profile.skin),
                    ("Hair", &save::HAIR_OPTS, |i| Some(Unlock::Hair(i)), app.save.profile.hair),
                    ("Shorts", &save::SHORTS_OPTS, |i| Some(Unlock::Shorts(i)), app.save.profile.shorts),
                ];
                for (ri, (name, opts, unl, cur)) in rows.iter().enumerate() {
                    label_caps(ui, name);
                    ui.horizontal_wrapped(|ui| {
                        for (i, c) in opts.iter().enumerate() {
                            let need = unl(i).map_or(1, save::unlock_lv);
                            let locked = lv < need;
                            if swatch(ui, *c, i == *cur, locked).clicked() {
                                if locked {
                                    note = Some((name.to_lowercase(), need));
                                } else {
                                    let p = &mut app.save.profile;
                                    match ri {
                                        0 => p.color = i,
                                        1 => p.skin = i,
                                        2 => p.hair = i,
                                        _ => p.shorts = i,
                                    }
                                    changed = true;
                                }
                            }
                        }
                    });
                }
            }
            2 => {
                changed |= shop::locker(app, ui, w);
                if app.sheet == Sheet::Shop {
                    return;
                }
            }
            3 => {
                changed |= ball_beer_picker(app, ui, w, false);
            }
            _ => {
                changed |= ball_beer_picker(app, ui, w, true);
            }
        }
        if let Some((what, need)) = note {
            audio::ui(Cue::Denied);
            app.lock_note = Some((format!("{LOCK} That {what} unlocks at level {need} · you are level {lv}"), 2.6));
        }
        if changed {
            app.save.store();
            app.hub_cheer = 1.1;
        }
        close |= done_row(ui, w);
    });
    if close {
        app.sheet = Sheet::None;
    }
}

fn progress_sheet(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let mut close = false;
    let l = save::level_of(app.save.xp);
    sheet(ctx, sr, "progress", sheet_room(sr), |ui, w| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Level {}", l.lv)).font(anton(34.0)).color(GOLD));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("{} XP", app.save.xp)).color(MUTED));
            });
        });
        if app.save.locked() {
            ui.label(RichText::new(format!("{LOCK} Logged out, nothing is earned.")).color(WARN).size(14.0));
            if small_btn(ui, "Log in to earn XP").clicked() {
                app.sheet = Sheet::Account;
            }
        }
        let (r, _) = ui.allocate_exact_size(vec2(w, 10.0), Sense::hover());
        ui.painter().rect_filled(r, 5.0, Color32::from_white_alpha(25));
        let f = if l.need > 0 { l.into as f32 / l.need as f32 } else { 1.0 };
        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(r.width() * f, 10.0)), 5.0, GOLD);
        ui.label(RichText::new(format!("{} XP to level {}", l.need - l.into, l.lv + 1)).color(Color32::WHITE));
        ui.label(RichText::new("Earn XP by finishing matches (more for a win, each hit and every sneaky sip you get away with), drills, records and the tutorial.").color(MUTED).size(13.0));
        for lvn in 2..=save::TOP_UNLOCK {
            let items: Vec<&str> = save::UNLOCKS.iter().filter(|u| u.0 == lvn).map(|u| u.2).collect();
            if items.is_empty() {
                continue;
            }
            let got = l.lv >= lvn;
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("{} Level {lvn}", if got { CHECK } else { LOCK })).color(if got { GOOD } else { MUTED }).font(bold(16.0)));
                ui.label(RichText::new(items.join(", ")).color(if got { Color32::WHITE } else { MUTED }).size(14.0));
            });
        }
        close |= done_row(ui, w);
    });
    if close {
        app.sheet = Sheet::None;
    }
}

fn train_sheet(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let mut act: Option<Drill> = None;
    let mut tut = false;
    let mut close = false;
    sheet(ctx, sr, "train", sheet_room(sr), |ui, w| {
        if sheet_head(ui, "Training") {
            close = true;
        }
        ui.label(RichText::new("Solo drills in the training hall. Fouls cost 2 seconds. Records go on the chalkboard.").color(MUTED).size(14.0));
        for (k, sub) in [(Drill::Throw, "10 throws from every spot; points for hits, more for bonuses"), (Drill::Drink, "One bottle, as fast as you can without choking"), (Drill::Run, "Three runs, fetch and back")] {
            let pb = app.save.train_pb[k.idx()];
            let line = format!("{sub} · record {}", k.fmt(pb));
            if card_btn(ui, k.name(), &line, w, GOOD).clicked() {
                act = Some(k);
            }
        }
        let tl = if app.save.tut_done { "Replay the tutorial" } else { "New here? Play the tutorial" };
        if card_btn(ui, tl, "A guided practice round on the real pitch", w, GOLD).clicked() {
            tut = true;
        }
        close |= done_row(ui, w);
    });
    if let Some(k) = act {
        app.start_drill(k);
    } else if tut {
        app.start_tutorial();
    } else if close {
        app.sheet = Sheet::None;
    }
}

fn settings_sheet(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let mut close = false;
    sheet(ctx, sr, "settings", sheet_room(sr), |ui, w| {
        if sheet_head(ui, "Settings") {
            close = true;
        }
        let s = &mut app.save.settings;
        let mut dirty = false;
        let mut vol = s.volume as f32;
        if slider_row(ui, "Volume", &mut vol, 0.0, 100.0, |v| format!("{}%", v.round()), w) {
            // a tap at the new level, to hear it by
            if vol.round() as u32 / 5 != s.volume / 5 {
                audio::ui(Cue::Tap);
            }
            s.volume = vol.round() as u32;
            dirty = true;
        }
        dirty |= slider_row(ui, "Flick power", &mut s.sens, 0.6, 1.6, |v| format!("{:.0}%", v * 100.0), w);
        dirty |= toggle(ui, &mut s.vibrate, "Vibrate on hits and fouls", w);
        dirty |= toggle(ui, &mut s.trail, "Ball trail", w);
        dirty |= toggle(ui, &mut s.broadcast, "TV graphics (cinematic mode, kick-off)", w);
        dirty |= toggle(ui, &mut s.voices, "Spoken quick messages", w);
        // on only once the browser or the phone allows it; switching it on asks
        dirty |= notify_toggle(app, ui, w);
        let s = &mut app.save.settings;
        label_caps(ui, "Graphics");
        ui.horizontal(|ui| {
            let sw = (w - 2.0 * ui.spacing().item_spacing.x) / 3.0;
            for (i, q) in crate::save::QUALITY.iter().enumerate() {
                if seg(ui, q.name, s.quality as usize == i, false, sw).clicked() && s.quality as usize != i {
                    s.quality = i as u8;
                    s.quality_picked = true;
                    dirty = true;
                }
            }
        });
        let q = s.quality();
        let what = match (q.shadows, q.grass >= 1.0) {
            (false, _) => "No shadows or glow, sparser grass, softer picture: for older phones and the longest battery",
            (true, false) => "Shadows and glow, less grass, a little softer picture",
            (true, true) => "Everything, at full sharpness; the picture softens by itself if the phone can't keep up",
        };
        ui.label(RichText::new(what).color(MUTED).size(13.0));
        if !s.quality_picked {
            ui.label(RichText::new("Picked for this device; lowers itself if it can't keep up").color(MUTED).size(13.0));
        }
        #[cfg(target_os = "android")]
        {
            dirty |= toggle(ui, &mut s.max_fps, "Smoothest motion (90/120 Hz screens)", w);
            ui.label(RichText::new("Off: 60 frames a second, which keeps the phone cooler").color(MUTED).size(13.0));
        }
        {
            label_caps(ui, "Account");
            if !app.save.logged_in() {
                if big(ui, "LOG IN OR SIGN UP", false, w).clicked() {
                    app.sheet = Sheet::Account;
                }
            } else {
                let user = app.save.user.clone();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Logged in as {user}")).color(Color32::WHITE).size(15.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if small_btn(ui, "Log out").clicked() {
                            app.log_out();
                        }
                    });
                });
            }
        }
        label_caps(ui, "About");
        ui.label(RichText::new(format!("FlunkieBal build {}", crate::net::APP_BUILD)).color(MUTED).size(14.0));
        update_row(app, ui, w);
        #[cfg(target_arch = "wasm32")]
        if crate::app::web_android() && big(ui, &format!("{DOWNLOAD} GET THE ANDROID APP"), false, w).clicked() {
            crate::app::web_offer_apk();
        }
        if big(ui, &format!("{STAR} WHAT'S NEW"), false, w).clicked() {
            // every build's notes, over the main menu
            app.patch_from = Some(0);
            close = true;
        }
        if big(ui, &format!("{BUG} REPORT A BUG"), false, w).clicked() {
            app.sheet = Sheet::Bug;
        }
        // who made it
        ui.vertical_centered(|ui| {
            let r = ui.add(egui::Label::new(RichText::new("FlunkieBal by FlunkCie · flunkcie.nl").size(13.0).color(MUTED)).sense(Sense::click()));
            if r.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if r.clicked() {
                open_flunkcie(ui.ctx());
            }
        });
        if dirty {
            app.save.store();
            app.audio.volume = app.save.settings.volume as f32 / 100.0;
        }
        close |= done_row(ui, w);
    });
    if close {
        app.sheet = Sheet::None;
    }
}

/// A newer version is out: say so, and get it from here.
fn update_row(app: &mut FlunkiApp, ui: &mut Ui, w: f32) {
    if !app.outdated() {
        return;
    }
    let state = app.update_state().to_string();
    egui::Frame::NONE.fill(Color32::from_rgb(0x3a, 0x2a, 0x0a)).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
        ui.set_width(w - 20.0);
        ui.label(RichText::new(format!("{DOWNLOAD} A new version is out")).font(bold(16.0)).color(GOLD));
        // (what's happening, the button)
        let (line, button) = if let Some(p) = state.strip_prefix("get:") {
            (format!("Downloading… {p}%"), None)
        } else if state == "install" {
            ("Follow the installer to finish".to_string(), Some("INSTALL"))
        } else if state == "done" {
            ("Installed: open FlunkieBal again".to_string(), None)
        } else if let Some(e) = state.strip_prefix("err:") {
            (format!("That didn't work: {e}"), Some("TRY AGAIN"))
        } else if cfg!(target_os = "android") {
            ("Update to keep playing online with everyone".to_string(), Some("UPDATE NOW"))
        } else if cfg!(target_arch = "wasm32") {
            ("Reload to get it".to_string(), Some("RELOAD"))
        } else {
            ("Pull and rebuild to get it".to_string(), None)
        };
        ui.label(RichText::new(line).color(Color32::WHITE).size(14.0));
        if let Some(b) = button {
            if big(ui, b, true, w - 20.0).clicked() {
                app.update_app();
            }
        }
    });
}

/// Notifications for invites and messages: a switch that shows whether they really can come (the
/// browser or the phone may not allow them yet), and asks when turned on. True when it changed.
fn notify_toggle(app: &mut FlunkiApp, ui: &mut Ui, w: f32) -> bool {
    let state = app.notify_state();
    if state == "unsupported" {
        return false;
    }
    let s = &mut app.save.settings;
    let mut on = s.notify && state == "granted";
    let r = Rect::from_min_size(ui.cursor().min, vec2(w, 44.0));
    if !on {
        NOTIFY_RECTS.with(|t| t.borrow_mut().push(r));
    }
    let changed = toggle(ui, &mut on, "Notify me of invites and messages", w);
    if changed {
        s.notify = on;
        if on && state != "granted" {
            app.ask_notify();
        }
    }
    if state == "blocked" && app.save.settings.notify {
        let why = if cfg!(target_os = "android") { "Notifications are off for FlunkieBal in your phone's settings: switch on to open them" } else { "Notifications are blocked for this site in your browser's settings" };
        ui.label(RichText::new(why).color(MUTED).size(13.0));
    }
    changed
}

/// Tell us what went wrong. The game adds what it knows about itself.
fn bug_sheet(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let mut close = false;
    let mut send = false;
    sheet(ctx, sr, "bug", sheet_room(sr), |ui, w| {
        if sheet_head(ui, "Report a bug") {
            close = true;
        }
        ui.label(RichText::new("What happened, and what were you doing? The FlunkCie gets it with your game's version and its last log lines; nothing else.").color(MUTED).size(14.0));
        text_field(ui, "bug", egui::TextEdit::multiline(&mut app.bug_text).hint_text("The ball flew sideways when…").char_limit(crate::net::BUG_TEXT).desired_rows(5).desired_width(w));
        let busy = app.social.bug_busy;
        if let Some((false, msg)) = &app.social.bug_res {
            ui.label(RichText::new(msg.clone()).color(BAD).size(14.0));
        }
        if big(ui, if busy { "SENDING…" } else { "SEND" }, true, w).clicked() && !busy && !app.bug_text.trim().is_empty() {
            send = true;
        }
        close |= done_row(ui, w);
    });
    if send {
        app.send_bug();
    }
    // it got there: say thanks and go back to the settings, where it was opened
    if app.social.bug_res.as_ref().is_some_and(|r| r.0) {
        app.bug_text.clear();
        app.lock_note = Some((format!("{CHECK} Thank you! The FlunkCie got your report"), 2.6));
        audio::ui(Cue::Chime);
        close = true;
    }
    if close {
        app.social.bug_res = None;
        app.sheet = Sheet::Settings;
    }
}

fn stats_sheet(app: &mut FlunkiApp, ctx: &egui::Context, sr: Rect) {
    let mut close = false;
    let mut reset = false;
    let all = app.save.matches.clone();
    let armed = app.reset_armed > 0.0;
    sheet(ctx, sr, "stats", sheet_room(sr), |ui, w| {
        if sheet_head(ui, "Stats") {
            close = true;
        }
        if app.save.locked() {
            ui.label(RichText::new(format!("{LOCK} Logged out, matches aren't kept.")).color(WARN).size(14.0));
            if small_btn(ui, "Log in to keep your stats").clicked() {
                app.sheet = Sheet::Account;
            }
        }
        if all.is_empty() {
            ui.label(RichText::new("No matches yet. Play one against the computer or online and your numbers show up here.").color(MUTED));
            close |= done_row(ui, w);
            return;
        }
        let mine: Vec<&save::MatchRec> = all.iter().filter(|m| m.win.is_some()).collect();
        let sum = |f: fn(&save::MatchRec) -> f32| mine.iter().map(|m| f(m)).sum::<f32>();
        let wins = mine.iter().filter(|m| m.win == Some(true)).count();
        let throws = sum(|m| m.throws as f32);
        let hits = sum(|m| m.hits as f32);
        let litres = sum(|m| m.litres);
        let pct = |a: f32, b: f32| if b > 0.0 { format!("{}%", (a / b * 100.0).round()) } else { "–".into() };
        let mut best = 0;
        let mut run = 0;
        for m in &mine {
            run = if m.win == Some(true) { run + 1 } else { 0 };
            best = best.max(run);
        }
        let hot = all.len() - mine.len();
        let fr: Vec<f32> = mine.iter().map(|m| m.fast_run).filter(|v| *v > 0.0).collect();
        let kpis = [
            ("Matches", mine.len().to_string(), if hot > 0 { format!("+{hot} pass-and-play") } else { "vs CPU and online".into() }),
            ("Win rate", pct(wins as f32, mine.len() as f32), format!("{wins} won · {} lost", mine.len() - wins)),
            ("Hit rate", pct(hits, throws), format!("{hits} hits from {throws} throws")),
            ("Drunk", format!("{litres:.1} L"), format!("≈ {} bottles", (litres / 0.5).round())),
            ("Strafbier", sum(|m| m.straf as f32).to_string(), "given to your team".into()),
            ("Ref missed", sum(|m| m.dodged as f32).to_string(), "fouls unseen".into()),
            ("Fastest run", fr.iter().cloned().fold(None, |a: Option<f32>, b| Some(a.map_or(b, |a| a.min(b)))).map_or("–".into(), |v| format!("{v:.1} s")), "hit to STOP".into()),
            ("Best streak", best.to_string(), "wins in a row".into()),
        ];
        let cw = (w - 10.0) / 2.0;
        for row in kpis.chunks(2) {
            ui.horizontal(|ui| {
                for (k, v, s) in row {
                    let (r, _) = ui.allocate_exact_size(vec2(cw, 66.0), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(r, 12.0, CARD);
                    p.text(r.left_top() + vec2(12.0, 8.0), Align2::LEFT_TOP, k.to_uppercase(), FontId::proportional(11.0), MUTED);
                    p.text(r.left_top() + vec2(12.0, 24.0), Align2::LEFT_TOP, v, anton(22.0), Color32::WHITE);
                    p.text(r.left_top() + vec2(12.0, 50.0), Align2::LEFT_TOP, s, FontId::proportional(11.0), MUTED);
                }
            });
        }
        // form: last ten
        label_caps(ui, "Form · last 10");
        ui.horizontal(|ui| {
            let last: Vec<&&save::MatchRec> = mine.iter().rev().take(10).collect::<Vec<_>>().into_iter().rev().collect();
            for _ in last.len()..10 {
                let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                ui.painter().rect_filled(r, 6.0, Color32::from_white_alpha(12));
            }
            for m in last {
                let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                let win = m.win == Some(true);
                ui.painter().rect_filled(r, 6.0, if win { GOLD } else { Color32::from_white_alpha(25) });
                ui.painter().text(r.center(), Align2::CENTER_CENTER, if win { "W" } else { "L" }, FontId::proportional(12.0), if win { INK } else { Color32::WHITE });
            }
        });
        // hit rate per match
        let ms: Vec<&&save::MatchRec> = mine.iter().filter(|m| m.throws > 0).collect();
        let ms: Vec<&&save::MatchRec> = ms.iter().rev().take(20).rev().cloned().collect();
        if ms.len() >= 2 {
            label_caps(ui, &format!("Hit rate per match · last {}", ms.len()));
            let (r, _) = ui.allocate_exact_size(vec2(w, 120.0), Sense::hover());
            let p = ui.painter();
            let (l, rt, t, b) = (r.left() + 34.0, r.right() - 8.0, r.top() + 8.0, r.bottom() - 16.0);
            let x = |i: usize| l + (rt - l) * i as f32 / (ms.len() - 1) as f32;
            let y = |v: f32| t + (b - t) * (1.0 - v);
            for v in [0.0f32, 0.5, 1.0] {
                p.line_segment([pos2(l, y(v)), pos2(rt, y(v))], Stroke::new(1.0, Color32::from_white_alpha(if v == 0.0 { 55 } else { 20 })));
                p.text(pos2(l - 6.0, y(v)), Align2::RIGHT_CENTER, format!("{}%", (v * 100.0) as i32), FontId::monospace(10.0), MUTED);
            }
            let avg = ms.iter().map(|m| m.hits as f32).sum::<f32>() / ms.iter().map(|m| m.throws as f32).sum::<f32>();
            p.add(egui::Shape::dashed_line(&[pos2(l, y(avg)), pos2(rt, y(avg))], Stroke::new(1.0, MUTED), 3.0, 4.0));
            p.text(pos2(rt, y(avg) - 4.0), Align2::RIGHT_BOTTOM, format!("avg {}%", (avg * 100.0).round()), FontId::monospace(10.0), MUTED);
            let pts: Vec<Pos2> = ms.iter().enumerate().map(|(i, m)| pos2(x(i), y(m.hits as f32 / m.throws as f32))).collect();
            p.add(egui::Shape::line(pts.clone(), Stroke::new(2.0, GOLD)));
            for (i, q) in pts.iter().enumerate() {
                let win = ms[i].win == Some(true);
                p.circle(*q, 4.0, if win { GOLD } else { INK }, Stroke::new(2.0, if win { INK } else { GOLD }));
            }
        }
        // by arena
        label_caps(ui, "By arena");
        egui::Grid::new("byarena").num_columns(4).spacing(vec2(14.0, 4.0)).show(ui, |ui| {
            for hd in ["Arena", "Played", "Won", "Hits"] {
                ui.label(RichText::new(hd).color(MUTED).size(13.0));
            }
            ui.end_row();
            for k in PITCHES {
                let ms: Vec<&&save::MatchRec> = mine.iter().filter(|m| m.arena == k.id()).collect();
                ui.label(k.name());
                if ms.is_empty() {
                    ui.label(RichText::new("0").color(MUTED));
                    ui.label(RichText::new("–").color(MUTED));
                    ui.label(RichText::new("–").color(MUTED));
                } else {
                    let w = ms.iter().filter(|m| m.win == Some(true)).count();
                    let th: u32 = ms.iter().map(|m| m.throws).sum();
                    let ht: u32 = ms.iter().map(|m| m.hits).sum();
                    ui.label(ms.len().to_string());
                    ui.label(pct(w as f32, ms.len() as f32));
                    ui.label(pct(ht as f32, th as f32));
                }
                ui.end_row();
            }
        });
        // recent
        label_caps(ui, "Recent");
        for m in all.iter().rev().take(8) {
            let res = match m.win {
                Some(true) => "W",
                Some(false) => "L",
                None => "–",
            };
            let what = match m.mode.as_str() {
                "hot" => format!("{} won · pass-and-play", m.winner),
                "online" => format!("{} vs {}", if m.win == Some(true) { "Win" } else { "Loss" }, if m.opp.is_empty() { "the computer".to_string() } else { m.opp.join(", ") }),
                _ => format!("{} vs CPU · {}", if m.win == Some(true) { "Win" } else { "Loss" }, game::DIFF_NAMES[m.diff.min(2)]),
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(res).font(anton(18.0)).color(if m.win == Some(true) { GOLD } else { MUTED }));
                ui.vertical(|ui| {
                    ui.label(RichText::new(what).color(Color32::WHITE).size(14.0));
                    ui.label(RichText::new(format!("{} · {}:{:02} · {}/{} hits · {:.2} L", ArenaKey::from_id(&m.arena).name(), m.dur / 60, m.dur % 60, m.hits, m.throws, m.litres)).color(MUTED).size(12.0));
                });
            });
        }
        ui.horizontal(|ui| {
            if small_btn(ui, if armed { "Tap again to delete all stats" } else { "Reset stats" }).clicked() {
                reset = true;
            }
        });
        close |= done_row(ui, w);
    });
    if reset {
        if armed {
            app.save.matches.clear();
            app.save.store();
            app.reset_armed = 0.0;
        } else {
            app.reset_armed = 4.0;
        }
    }
    if close {
        app.sheet = Sheet::None;
    }
}

#[allow(dead_code)]
fn _unused(_: Ctrl) {}

#[cfg(test)]
mod font_tests {
    use super::*;
    /// Laying out every size up front leaves the atlas big enough that the game's own text doesn't grow it.
    #[test]
    fn warm_fonts_fill_the_atlas_once() {
        let ctx = egui::Context::default();
        setup_style(&ctx);
        ctx.all_styles_mut(|s| {
            s.visuals.text_options.font_hinting = false;
            s.visuals.text_options.subpixel_binning = false;
        });
        let mut input = egui::RawInput { max_texture_side: Some(4096), ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(3.0);
        let mut sizes = Vec::new();
        for frame in 0..3 {
            let t = std::time::Instant::now();
            let out = ctx.run_ui(input.clone(), |ui| {
                if frame == 1 {
                    warm_fonts(ui.ctx(), 390.0);
                }
            });
            for (_, ds) in &out.textures_delta.set {
                for d in ds {
                    sizes.push((frame, d.image.size(), d.pos.is_none()));
                }
            }
            println!("frame {frame}: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        }
        println!("atlas uploads: {sizes:?}, fill {:.2}", ctx.fonts(|f| f.font_atlas_fill_ratio()));
        // the HUD's text after that: nothing new for the atlas
        let out = ctx.run_ui(input.clone(), |ui| {
            let p = ui.painter();
            p.text(pos2(10.0, 10.0), Align2::LEFT_TOP, "HIT!", anton(banner_size(390.0)), Color32::WHITE);
            p.text(pos2(10.0, 90.0), Align2::LEFT_TOP, "Flick up to throw · spin in circles for a curveball", FontId::proportional(14.0), Color32::WHITE);
            ui.label(RichText::new("Fouls only count when the ref sees them. Watch the light on the grass: that is where he is looking. When he smokes, he sees nothing.").color(MUTED));
        });
        assert!(out.textures_delta.set.iter().flat_map(|(_, ds)| ds.iter()).all(|d| d.pos.is_some()), "no whole-atlas upload after warming");
    }
}

#[cfg(test)]
mod ui_tests {
    /// An egui `Area` lays out in the size it had last frame, so a scroll area inside one could never grow
    /// (it scrolled with room to spare). Every function that makes an area and scrolls in it gives the
    /// area's Ui the whole screen first (`fill_room`), or lays the scroll area out in a rect of its own.
    #[test]
    fn areas_with_scrolling_fill_the_room() {
        for (name, src) in [("ui.rs", include_str!("ui.rs")), ("shop.rs", include_str!("shop.rs"))] {
            let mut fns: Vec<&str> = Vec::new();
            let mut rest = src;
            while let Some(i) = rest.find("\nfn ").or_else(|| rest.find("\npub fn ")) {
                let j = rest[i + 1..].find("\nfn ").into_iter().chain(rest[i + 1..].find("\npub fn ")).min().map_or(rest.len(), |j| i + 1 + j);
                fns.push(&rest[i..j]);
                rest = &rest[j..];
                if j == rest.len() {
                    break;
                }
            }
            for f in fns {
                if f.contains("Area::new") && f.contains("ScrollArea::") && !f.contains("fill_room(") && !f.contains(".max_rect(") {
                    let head = f.trim_start().lines().next().unwrap_or("");
                    panic!("{name}: `{head}` scrolls inside an egui Area without `fill_room`: it would never grow past its first size");
                }
            }
        }
    }
}
