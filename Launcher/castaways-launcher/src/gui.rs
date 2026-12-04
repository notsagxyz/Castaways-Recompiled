//! The launcher window: disc → PC check → first-run notice → build progress → play.
//!
//! Island look: the animated beach (background.rs) behind a wooden sign with a bamboo frame, the
//! steps as wooden planks (the current one green, like the game's own menus) and a sand-coloured
//! card for each screen. The window has no Windows frame: the strip along the top moves it and
//! carries our own minimise and close buttons. All of it is drawn here; no game art is used.

use std::cmp::Ordering as Order;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Stroke, TextStyle};

use crate::background::{self, SeaBackground};
use crate::beach_video::BeachVideo;
use crate::disc::{self, DiscReport};
use crate::i18n::{self, tr};
use crate::layout::Layout;
use crate::pc::{self, PcReport, Status};
use crate::pipeline::{self, Outcome, Progress, Shared, Stage};
use crate::release::{self, Release};
use crate::state::State;
use crate::{download, manifest, util};

// Palette: driftwood, bamboo, sand and palm green.
const WOOD_DARK: Color32 = Color32::from_rgb(96, 48, 20);
const WOOD: Color32 = Color32::from_rgb(132, 72, 34);
const WOOD_LIGHT: Color32 = Color32::from_rgb(170, 112, 60);
const BAMBOO: Color32 = Color32::from_rgb(222, 190, 112);
const BAMBOO_DARK: Color32 = Color32::from_rgb(150, 112, 44);
const CREAM: Color32 = Color32::from_rgb(250, 228, 170);
const SAND_CARD: Color32 = Color32::from_rgb(250, 240, 212);
const INK: Color32 = Color32::from_rgb(88, 50, 22);
const INK_SOFT: Color32 = Color32::from_rgb(128, 92, 56);
const LEAF: Color32 = Color32::from_rgb(76, 166, 62);
const LEAF_LIGHT: Color32 = Color32::from_rgb(122, 206, 98);
const LEAF_DARK: Color32 = Color32::from_rgb(46, 110, 36);
const OK: Color32 = Color32::from_rgb(64, 150, 52);
const WARN: Color32 = Color32::from_rgb(214, 140, 30);
const FAIL: Color32 = Color32::from_rgb(196, 64, 44);
const TITLE_BAR: f32 = 40.0;
/// The taskbar and Alt+Tab icon (64x64 RGBA from projects/castaway/icon/make_icon.py).
const WINDOW_ICON: &[u8] = include_bytes!("../../../projects/castaway/icon/castaways_64.rgba");
/// The game's logo (the bamboo board with "Recompiled"), straight-alpha RGBA, from icon/logo.png.
const LOGO: &[u8] = include_bytes!("../../../projects/castaway/icon/logo_428x159.rgba");
const LOGO_SIZE: [usize; 2] = [428, 159];

/// One painted piece of the launcher's art, loaded once as a texture.
struct Piece {
    texture: egui::TextureHandle,
    size: egui::Vec2,
}

struct Art {
    plank_todo: Piece,
    plank_current: Piece,
    panel: Piece,
    green: [Piece; 3],
    brown: [Piece; 3],
    square: [Piece; 3],
    parchment: Piece,
}

fn art(ctx: &egui::Context) -> &'static Art {
    static ART: std::sync::OnceLock<Art> = std::sync::OnceLock::new();
    ART.get_or_init(|| {
        let load = |name: &str, bytes: &[u8], w: usize, h: usize| Piece {
            texture: ctx.load_texture(name, egui::ColorImage::from_rgba_unmultiplied([w, h], bytes), egui::TextureOptions::LINEAR),
            size: egui::vec2(w as f32, h as f32),
        };
        Art {
            plank_todo: load("plank_todo", include_bytes!("../ui/plank_todo_412x145.rgba"), 412, 145),
            plank_current: load("plank_current", include_bytes!("../ui/plank_current_412x148.rgba"), 412, 148),
            panel: load("panel", include_bytes!("../ui/panel_614x414.rgba"), 614, 414),
            green: [
                load("btn_green_normal", include_bytes!("../ui/btn_green_normal_420x87.rgba"), 420, 87),
                load("btn_green_hover", include_bytes!("../ui/btn_green_hover_420x87.rgba"), 420, 87),
                load("btn_green_pressed", include_bytes!("../ui/btn_green_pressed_420x87.rgba"), 420, 87),
            ],
            brown: [
                load("btn_brown_normal", include_bytes!("../ui/btn_brown_normal_420x87.rgba"), 420, 87),
                load("btn_brown_hover", include_bytes!("../ui/btn_brown_hover_420x87.rgba"), 420, 87),
                load("btn_brown_pressed", include_bytes!("../ui/btn_brown_pressed_420x87.rgba"), 420, 87),
            ],
            square: [
                load("square_normal", include_bytes!("../ui/square_normal_114x115.rgba"), 114, 115),
                load("square_hover", include_bytes!("../ui/square_hover_114x115.rgba"), 114, 115),
                load("square_pressed", include_bytes!("../ui/square_pressed_114x115.rgba"), 114, 115),
            ],
            parchment: load("parchment", include_bytes!("../ui/parchment_620x119.rgba"), 620, 119),
        }
    })
}

/// A piece stretched to `rect` with its edges kept whole: `border` is left, top, right, bottom in
/// texture pixels, drawn `scale` screen pixels per texture pixel; only the middle stretches.
fn nine_slice(piece: &Piece, rect: egui::Rect, border: [f32; 4], scale: f32) -> egui::Shape {
    let [l, t, r, b] = border;
    let (w, h) = (piece.size.x, piece.size.y);
    let tex_x = [0.0, l, w - r, w];
    let tex_y = [0.0, t, h - b, h];
    let scr_x = [rect.left(), rect.left() + l * scale, rect.right() - r * scale, rect.right()];
    let scr_y = [rect.top(), rect.top() + t * scale, rect.bottom() - b * scale, rect.bottom()];
    let mut shapes = Vec::with_capacity(9);
    for i in 0..3 {
        for j in 0..3 {
            if scr_x[i + 1] <= scr_x[i] || scr_y[j + 1] <= scr_y[j] {
                continue;
            }
            shapes.push(egui::Shape::image(
                piece.texture.id(),
                egui::Rect::from_min_max(egui::pos2(scr_x[i], scr_y[j]), egui::pos2(scr_x[i + 1], scr_y[j + 1])),
                egui::Rect::from_min_max(egui::pos2(tex_x[i] / w, tex_y[j] / h), egui::pos2(tex_x[i + 1] / w, tex_y[j + 1] / h)),
                Color32::WHITE,
            ));
        }
    }
    egui::Shape::Vec(shapes)
}

/// Which of a normal / hover / pressed set a control shows right now.
fn by_state<'a>(set: &'a [Piece; 3], response: &egui::Response) -> &'a Piece {
    if response.is_pointer_button_down_on() {
        &set[2]
    } else if response.hovered() {
        &set[1]
    } else {
        &set[0]
    }
}

/// The green board for the main action of a screen, stretched to `rect` with its ends kept whole.
fn paint_green_button(ui: &egui::Ui, rect: egui::Rect, response: &egui::Response, tint: Color32) {
    let piece = by_state(&art(ui.ctx()).green, response);
    ui.painter().add(tinted(nine_slice(piece, rect, [40.0, 0.0, 40.0, 0.0], rect.height() / piece.size.y), tint));
}

/// The plain brown board for everything else.
fn paint_wood_button(ui: &egui::Ui, rect: egui::Rect, response: &egui::Response) {
    let piece = by_state(&art(ui.ctx()).brown, response);
    ui.painter().add(nine_slice(piece, rect, [40.0, 0.0, 40.0, 0.0], rect.height() / piece.size.y));
}

/// An upward arrow, the sign for updates.
fn paint_up_arrow(painter: &egui::Painter, c: egui::Pos2, color: Color32) {
    for (offset, color) in [(egui::vec2(0.0, 1.5), Color32::from_black_alpha(150)), (egui::Vec2::ZERO, color)] {
        let s = Stroke::new(2.6, color);
        painter.line_segment([c + offset + egui::vec2(0.0, 6.0), c + offset + egui::vec2(0.0, -6.0)], s);
        painter.line_segment([c + offset + egui::vec2(-5.0, -1.0), c + offset + egui::vec2(0.0, -6.0)], s);
        painter.line_segment([c + offset + egui::vec2(5.0, -1.0), c + offset + egui::vec2(0.0, -6.0)], s);
    }
}

/// A brown update button: an arrow and a label, clearly not the green Play.
fn update_action(ui: &mut egui::Ui, text: &str) -> bool {
    let width = ui.painter().layout_no_wrap(text.to_owned(), bold(17.0), CREAM).size().x;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width + 84.0, 48.0), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    paint_wood_button(ui, rect, &response);
    let painter = ui.painter();
    paint_up_arrow(painter, egui::pos2(rect.left() + 34.0, rect.center().y), Color32::from_rgb(170, 230, 120));
    shadowed_text(painter, egui::pos2(rect.left() + 50.0, rect.center().y), egui::Align2::LEFT_CENTER, text, bold(17.0), CREAM);
    response.clicked()
}

/// Text with a dark drop shadow, so it reads on painted wood and leaves.
fn shadowed_text(painter: &egui::Painter, pos: egui::Pos2, align: egui::Align2, text: &str, font: FontId, color: Color32) {
    painter.text(pos + egui::vec2(0.0, 1.5), align, text, font.clone(), Color32::from_black_alpha(150));
    painter.text(pos, align, text, font, color);
}

fn tinted(shape: egui::Shape, tint: Color32) -> egui::Shape {
    match shape {
        egui::Shape::Vec(shapes) => egui::Shape::Vec(shapes.into_iter().map(|s| tinted(s, tint)).collect()),
        egui::Shape::Mesh(mut mesh) => {
            for v in &mut std::sync::Arc::make_mut(&mut mesh).vertices {
                v.color = tint;
            }
            egui::Shape::Mesh(mesh)
        }
        other => other,
    }
}
const HEART: Color32 = Color32::from_rgb(236, 72, 153);
const CAFECITO_URL: &str = "https://cafecito.app/notsagxyz";
const KOFI_URL: &str = "https://ko-fi.com/notsag#checkoutModal";
const DISC_EXTENSIONS: [&str; 7] = ["iso", "wbfs", "rvz", "wia", "ciso", "gcz", "nfs"];

pub struct Config {
    pub layout: Layout,
    /// The source tree, and the release package that fills it (None for a checkout).
    pub workspace: Option<(PathBuf, Option<crate::manifest::Entry>)>,
    pub dev_toolchain: bool,
    pub image: Option<PathBuf>,
    /// A newer release already found (by --play), so the window does not ask GitHub again.
    pub update: Option<Release>,
    /// Started by the previous launcher right after it replaced itself.
    pub updated: bool,
}

/// The launcher replacing itself with a newer release.
struct SelfUpdate {
    bytes: Arc<Mutex<(u64, Option<u64>)>>,
    result: mpsc::Receiver<util::Result<PathBuf>>,
}

#[derive(PartialEq, Eq, Clone, Copy, Hash, Debug)]
enum Screen {
    Ready,
    Disc,
    Pc,
    Notice,
    Working,
    Done,
}

struct Job {
    progress: Shared,
    cancel: Arc<AtomicBool>,
}

pub struct App {
    cfg: Config,
    state: State,
    screen: Screen,
    image: Option<PathBuf>,
    inspecting: Option<mpsc::Receiver<util::Result<DiscReport>>>,
    report: Option<util::Result<DiscReport>>,
    pc: Option<PcReport>,
    job: Option<Job>,
    message: Option<String>,
    show_full_log: bool,
    /// Scroll the screen to this offset on the next frame (the "more below" arrow).
    scroll_to: Option<f32>,
    shortcut_made: bool,
    log_copied: bool,
    /// A newer release, once the background check has found one.
    update: Option<Release>,
    update_check: Option<mpsc::Receiver<Option<Release>>>,
    self_update: Option<SelfUpdate>,
    /// Rebuild the game as soon as the disc image checks out (after a launcher update).
    auto_build: bool,
    /// The recorded beach loop behind everything; None without OpenGL 3.
    beach: Option<BeachVideo>,
    /// When the beach last moved on, to move it by the time since.
    beach_clock: f64,
}

pub fn run(cfg: Config) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Castaways Recompiled")
            .with_inner_size([980.0, 640.0])
            .with_decorations(false)
            .with_resizable(false)
            .with_icon(egui::IconData { rgba: WINDOW_ICON.to_vec(), width: 64, height: 64 }),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Castaways Recompiled",
        options,
        Box::new(|cc| {
            style(&cc.egui_ctx);
            if let Some(out) = std::env::var_os("CASTAWAYS_RECORD_BEACH") {
                let sea = cc.gl.as_ref().and_then(|gl| SeaBackground::new(gl));
                let result = match (cc.gl.as_ref(), sea.as_ref()) {
                    (Some(gl), Some(sea)) => background::record_loop(gl, sea, std::path::Path::new(&out)),
                    _ => Err("no OpenGL 3 context for the beach shader".into()),
                };
                if let Err(e) = &result {
                    eprintln!("recording the beach: {e}");
                }
                std::process::exit(if result.is_ok() { 0 } else { 1 });
            }
            let beach = cc.gl.as_ref().and_then(|gl| BeachVideo::new(gl));
            Ok(Box::new(App::new(cfg, beach)))
        }),
    )
}

/// Windows' Trebuchet and Segoe UI Black, read from the PC at run time (not shipped with the
/// launcher); egui's own fonts stay behind them for anything they lack.
fn fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let windows = std::env::var_os("WINDIR").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from).join("Fonts");
    let mut load = |key: &str, file: &str| -> bool {
        match std::fs::read(windows.join(file)) {
            Ok(bytes) => {
                fonts.font_data.insert(key.to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
                true
            }
            Err(_) => false,
        }
    };
    let body = load("body", "trebuc.ttf");
    let bold = load("bold", "trebucbd.ttf");
    let title = load("title", "seguibl.ttf");
    let fallback = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let family = |first: Option<&str>| {
        let mut list: Vec<String> = first.map(|f| vec![f.to_owned()]).unwrap_or_default();
        list.extend(fallback.iter().cloned());
        list
    };
    let bold_name = if bold { Some("bold") } else if body { Some("body") } else { None };
    fonts.families.insert(FontFamily::Proportional, family(if body { Some("body") } else { None }));
    fonts.families.insert(FontFamily::Name("bold".into()), family(bold_name));
    fonts.families.insert(FontFamily::Name("title".into()), family(if title { Some("title") } else { bold_name }));
    ctx.set_fonts(fonts);
}

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

fn style(ctx: &egui::Context) {
    fonts(ctx);
    let mut visuals = egui::Visuals::light();
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.window_fill = SAND_CARD;
    visuals.selection.bg_fill = LEAF_LIGHT;
    visuals.hyperlink_color = LEAF_DARK;
    visuals.extreme_bg_color = Color32::from_rgb(236, 222, 186);
    let base = visuals.widgets.inactive;
    let wood = |fill: Color32| {
        let mut w = base;
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(2.0, BAMBOO);
        w.fg_stroke = Stroke::new(1.5, CREAM);
        w.corner_radius = CornerRadius::same(8);
        w
    };
    visuals.widgets.inactive = wood(WOOD);
    visuals.widgets.hovered = wood(WOOD_LIGHT);
    visuals.widgets.active = wood(WOOD_DARK);
    visuals.widgets.open = wood(WOOD_DARK);
    // Text on the sand is dark brown; on the wooden buttons it is cream (their fg_stroke above).
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, INK);
    ctx.set_theme(egui::Theme::Light);
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.text_styles.insert(TextStyle::Heading, bold(28.0));
        style.text_styles.insert(TextStyle::Body, FontId::proportional(15.5));
        style.text_styles.insert(TextStyle::Button, bold(15.5));
        style.text_styles.insert(TextStyle::Small, FontId::proportional(12.5));
        style.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));
        style.spacing.button_padding = egui::vec2(16.0, 8.0);
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    });
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).font(bold(28.0)).color(WOOD_DARK));
}

fn soft(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).color(INK_SOFT)
}

/// A paler box inside the sand card, for one group of things.
fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    // A torn strip of lighter parchment, drawn behind once the content's size is known.
    let backdrop = ui.painter().add(egui::Shape::Noop);
    let shown = egui::Frame::new().inner_margin(Margin { left: 22, right: 22, top: 16, bottom: 16 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
    let shape = nine_slice(&art(ui.ctx()).parchment, shown.response.rect, [30.0, 26.0, 30.0, 26.0], 0.8);
    ui.painter().set(backdrop, shape);
    shown.inner
}

/// The green, rounded main button (like the game's own confirm buttons).
fn primary(ui: &mut egui::Ui, enabled: bool, text: &str) -> bool {
    let galley_width = ui.painter().layout_no_wrap(text.to_owned(), bold(18.0), Color32::WHITE).size().x;
    let size = egui::vec2((galley_width + 90.0).max(190.0), 52.0);
    let (rect, response) = ui.allocate_exact_size(size, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let response = if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
    paint_green_button(ui, rect, &response, if enabled { Color32::WHITE } else { Color32::from_gray(150) });
    let color = if enabled { Color32::WHITE } else { Color32::from_gray(225) };
    shadowed_text(ui.painter(), rect.center() + egui::vec2(0.0, -1.0), egui::Align2::CENTER_CENTER, text, bold(18.0), color);
    enabled && response.clicked()
}

/// A brown wooden button: the other choice next to a green one (Back, Change, Cancel...).
fn secondary(ui: &mut egui::Ui, text: &str) -> bool {
    let width = ui.painter().layout_no_wrap(text.to_owned(), bold(16.0), CREAM).size().x;
    let (rect, response) = ui.allocate_exact_size(egui::vec2((width + 64.0).max(124.0), 46.0), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    paint_wood_button(ui, rect, &response);
    shadowed_text(ui.painter(), rect.center() + egui::vec2(0.0, -1.0), egui::Align2::CENTER_CENTER, text, bold(16.0), CREAM);
    response.clicked()
}

/// A wooden trough filling with green. Without a fraction a short green piece slides back and
/// forth.
fn progress_bar(ui: &mut egui::Ui, fraction: Option<f32>) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect.translate(egui::vec2(0.0, 1.5)), CornerRadius::same(10), Color32::from_black_alpha(50));
    painter.rect_filled(rect, CornerRadius::same(10), WOOD_DARK);
    let inner = rect.shrink(3.0);
    painter.rect_filled(inner, CornerRadius::same(7), Color32::from_rgb(232, 212, 166));
    let fill = match fraction {
        Some(f) => egui::Rect::from_min_size(inner.min, egui::vec2((inner.width() * f.clamp(0.0, 1.0)).max(inner.height()), inner.height())),
        None => {
            let t = ui.ctx().input(|i| i.time) as f32;
            let w = inner.width() * 0.25;
            let x = (inner.width() - w) * (0.5 - 0.5 * (t * 1.6).cos());
            ui.ctx().request_repaint_after(Duration::from_millis(33));
            egui::Rect::from_min_size(inner.min + egui::vec2(x, 0.0), egui::vec2(w, inner.height()))
        }
    };
    painter.rect_filled(fill, CornerRadius::same(7), LEAF);
    let shine = egui::Rect::from_min_max(fill.min + egui::vec2(5.0, 3.0), egui::pos2(fill.max.x - 5.0, fill.center().y));
    if shine.width() > 4.0 {
        painter.rect_filled(shine, CornerRadius::same(4), Color32::from_rgba_unmultiplied(255, 255, 255, 60));
    }
}

/// A round wooden button with an arrow pointing down, bobbing a little: there is more below.
fn more_below(ui: &egui::Ui, center: egui::Pos2) -> bool {
    let t = ui.ctx().input(|i| i.time) as f32;
    ui.ctx().request_repaint_after(Duration::from_millis(33));
    let c = center + egui::vec2(0.0, 2.5 * (t * 3.0).sin());
    let rect = egui::Rect::from_center_size(c, egui::vec2(34.0, 34.0));
    let response = ui
        .interact(rect, egui::Id::unique("more_below"), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tr("There is more below", "Hay más abajo"));
    let piece = by_state(&art(ui.ctx()).square, &response);
    let painter = ui.painter();
    painter.circle_filled(c + egui::vec2(0.0, 2.0), 17.0, Color32::from_black_alpha(60));
    painter.image(piece.texture.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
    for (offset, color) in [(egui::vec2(0.0, 1.5), Color32::from_black_alpha(150)), (egui::Vec2::ZERO, CREAM)] {
        let s = Stroke::new(2.8, color);
        painter.line_segment([c + offset + egui::vec2(-6.0, -2.5), c + offset + egui::vec2(0.0, 3.5)], s);
        painter.line_segment([c + offset + egui::vec2(6.0, -2.5), c + offset + egui::vec2(0.0, 3.5)], s);
    }
    response.clicked()
}

/// A parchment strip with a badge and a bold first line, for a problem or a notice.
fn notice_card(ui: &mut egui::Ui, status: Status, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            status_badge(ui, status, 22.0);
            let color = if status == Status::Fail { FAIL } else { INK };
            ui.add(egui::Label::new(RichText::new(title).font(bold(16.0)).color(color)).wrap());
        });
        add(ui);
    });
}

/// The one big button on the ready screen.
fn play_button(ui: &mut egui::Ui, text: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(250.0, 70.0), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    paint_green_button(ui, rect, &response, Color32::WHITE);
    shadowed_text(ui.painter(), rect.center() + egui::vec2(0.0, -1.0), egui::Align2::CENTER_CENTER, text, bold(26.0), Color32::WHITE);
    response.clicked()
}

/// A secondary action shown as plain text, underlined while the pointer is over it.
fn quiet_action(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let id = ui.next_auto_id();
    let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let mut label = RichText::new(text).font(bold(14.0)).color(WOOD);
    if hovered {
        label = label.underline().color(WOOD_DARK);
    }
    ui.add(egui::Label::new(label).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A round badge: a tick, a cross or an exclamation mark, drawn rather than taken from a font.
fn status_badge(ui: &mut egui::Ui, status: Status, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let painter = ui.painter();
    let c = rect.center();
    let r = size * 0.5;
    let color = match status {
        Status::Ok => OK,
        Status::Warn => WARN,
        Status::Fail => FAIL,
    };
    painter.circle_filled(c, r, color);
    let s = Stroke::new(size * 0.13, Color32::WHITE);
    match status {
        Status::Ok => {
            painter.line_segment([c + egui::vec2(-r * 0.45, 0.0), c + egui::vec2(-r * 0.1, r * 0.38)], s);
            painter.line_segment([c + egui::vec2(-r * 0.1, r * 0.38), c + egui::vec2(r * 0.48, -r * 0.35)], s);
        }
        Status::Fail => {
            painter.line_segment([c + egui::vec2(-r * 0.38, -r * 0.38), c + egui::vec2(r * 0.38, r * 0.38)], s);
            painter.line_segment([c + egui::vec2(-r * 0.38, r * 0.38), c + egui::vec2(r * 0.38, -r * 0.38)], s);
        }
        Status::Warn => {
            painter.line_segment([c + egui::vec2(0.0, -r * 0.5), c + egui::vec2(0.0, r * 0.12)], s);
            painter.circle_filled(c + egui::vec2(0.0, r * 0.45), size * 0.08, Color32::WHITE);
        }
    }
}

/// A grid value that wraps inside what is left of the card instead of widening it past the window.
fn wrapped_value(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>, width: f32) {
    ui.vertical(|ui| {
        ui.set_max_width(width);
        ui.add(egui::Label::new(text).wrap());
    });
}

/// The logo at the top of the steps column.
fn title_sign(ui: &mut egui::Ui) -> egui::Rect {
    static TEXTURE: std::sync::OnceLock<egui::TextureHandle> = std::sync::OnceLock::new();
    let texture = TEXTURE.get_or_init(|| {
        ui.ctx().load_texture("logo", egui::ColorImage::from_rgba_unmultiplied(LOGO_SIZE, LOGO), egui::TextureOptions::LINEAR)
    });
    let width = ui.available_width();
    let size = egui::vec2(width, width * LOGO_SIZE[1] as f32 / LOGO_SIZE[0] as f32);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
    rect
}

/// One step as a painted plank hanging on its own rope loops: green for the current step, a tick
/// in the peg once done.
fn step_plank(ui: &mut egui::Ui, number: usize, label: &str, state: Order) -> egui::Rect {
    let art = art(ui.ctx());
    let piece = if state == Order::Equal { &art.plank_current } else { &art.plank_todo };
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, width * piece.size.y / piece.size.x), egui::Sense::hover());
    let painter = ui.painter();
    painter.image(piece.texture.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
    // The board is the lower three quarters; the rope loops sit above it.
    let middle = rect.top() + rect.height() * 0.59;
    let current = state == Order::Equal;
    // A round peg: the step number, or a tick once the step is done.
    let peg = egui::pos2(rect.left() + width * 0.17, middle);
    painter.circle_filled(peg + egui::vec2(0.0, 1.5), 12.0, Color32::from_black_alpha(90));
    painter.circle_filled(peg, 12.0, if current { Color32::WHITE } else { Color32::from_rgb(240, 222, 190) });
    painter.circle_stroke(peg, 12.0, Stroke::new(1.5, if current { LEAF_DARK } else { WOOD_DARK }));
    if state == Order::Less {
        let tick = [peg + egui::vec2(-5.5, 0.5), peg + egui::vec2(-1.5, 4.5), peg + egui::vec2(5.5, -4.0)];
        painter.add(egui::Shape::line(tick.to_vec(), Stroke::new(3.0, LEAF_DARK)));
    } else {
        painter.text(peg, egui::Align2::CENTER_CENTER, number.to_string(), bold(14.0), if current { LEAF_DARK } else { WOOD_DARK });
    }
    let at = egui::pos2(rect.left() + width * 0.31, middle);
    painter.text(at + egui::vec2(0.0, 1.5), egui::Align2::LEFT_CENTER, label, bold(16.0), Color32::from_black_alpha(140));
    painter.text(at, egui::Align2::LEFT_CENTER, label, bold(16.0), if current { Color32::WHITE } else { CREAM });
    rect
}

/// A small flag: Spain's (red, yellow, red) or the United Kingdom's, drawn with shapes.
fn paint_flag(painter: &egui::Painter, rect: egui::Rect, spanish: bool) {
    let painter = painter.with_clip_rect(rect);
    if spanish {
        let band = rect.height() / 4.0;
        painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_rgb(198, 11, 30));
        painter.rect_filled(
            egui::Rect::from_min_max(egui::pos2(rect.left(), rect.top() + band), egui::pos2(rect.right(), rect.bottom() - band)),
            CornerRadius::ZERO,
            Color32::from_rgb(255, 196, 0),
        );
    } else {
        let h = rect.height();
        let (white, red) = (Color32::WHITE, Color32::from_rgb(200, 16, 46));
        painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_rgb(1, 33, 105));
        for (a, b) in [(rect.left_top(), rect.right_bottom()), (rect.left_bottom(), rect.right_top())] {
            painter.line_segment([a, b], Stroke::new(h * 0.2, white));
            painter.line_segment([a, b], Stroke::new(h * 0.08, red));
        }
        let c = rect.center();
        painter.line_segment([egui::pos2(rect.left(), c.y), egui::pos2(rect.right(), c.y)], Stroke::new(h * 0.34, white));
        painter.line_segment([egui::pos2(c.x, rect.top()), egui::pos2(c.x, rect.bottom())], Stroke::new(h * 0.34, white));
        painter.line_segment([egui::pos2(rect.left(), c.y), egui::pos2(rect.right(), c.y)], Stroke::new(h * 0.2, red));
        painter.line_segment([egui::pos2(c.x, rect.top()), egui::pos2(c.x, rect.bottom())], Stroke::new(h * 0.2, red));
    }
}

/// The two flags in the top bar, each on a square wooden tag like the window buttons; the
/// language in use is bright, the other dimmed until hovered.
const LANGUAGE_WIDTH: f32 = 30.0 * 2.0 + 6.0;
fn language_switch(ui: &mut egui::Ui, right: f32, top: f32) {
    let size = egui::vec2(30.0, 30.0);
    let current = i18n::spanish();
    for (index, spanish) in [(0, true), (1, false)] {
        let rect = egui::Rect::from_min_size(egui::pos2(right - LANGUAGE_WIDTH + index as f32 * (size.x + 6.0), top), size);
        let response = ui
            .interact(rect, egui::Id::unique(if spanish { "lang_es" } else { "lang_en" }), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(if spanish { "Español" } else { "English" });
        let active = spanish == current;
        let piece = by_state(&art(ui.ctx()).square, &response);
        let painter = ui.painter();
        painter.image(piece.texture.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        let flag = egui::Rect::from_center_size(rect.center() + egui::vec2(0.0, -0.5), egui::vec2(18.0, 12.0));
        painter.rect_filled(flag.translate(egui::vec2(0.0, 1.5)), CornerRadius::same(1), Color32::from_black_alpha(110));
        paint_flag(painter, flag, spanish);
        if !active && !response.hovered() {
            painter.rect_filled(flag, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(70, 40, 16, 150));
        }
        painter.rect_stroke(flag, CornerRadius::same(1), Stroke::new(1.0, if active { CREAM } else { WOOD_DARK }), egui::StrokeKind::Outside);
        if response.clicked() && !active {
            i18n::set_spanish(spanish);
        }
    }
}

/// A heart: two circles and a point, drawn rather than taken from a font.
fn paint_heart(painter: &egui::Painter, center: egui::Pos2, size: f32, color: Color32) {
    let r = size * 0.27;
    painter.circle_filled(center + egui::vec2(-r * 0.92, -size * 0.12), r, color);
    painter.circle_filled(center + egui::vec2(r * 0.92, -size * 0.12), r, color);
    painter.add(egui::Shape::convex_polygon(
        vec![center + egui::vec2(-size * 0.49, -size * 0.04), center + egui::vec2(size * 0.49, -size * 0.04), center + egui::vec2(0.0, size * 0.46)],
        color,
        Stroke::NONE,
    ));
}

/// "Support" in the top bar: a menu with the creator's Cafecito and Ko-fi pages.
fn support_button(ui: &mut egui::Ui, right: f32, top: f32) -> f32 {
    let label = tr("Support", "Apoyar");
    let galley = ui.painter().layout_no_wrap(label.to_owned(), bold(14.0), CREAM);
    let tag = egui::Rect::from_min_size(egui::pos2(right - (galley.size().x + 50.0), top), egui::vec2(galley.size().x + 50.0, 30.0));
    let response = ui.interact(tag, egui::Id::unique("support"), egui::Sense::click());
    paint_wood_button(ui, tag, &response);
    let painter = ui.painter();
    paint_heart(painter, egui::pos2(tag.left() + 21.0, tag.center().y + 1.0), 15.0, HEART);
    shadowed_text(painter, egui::pos2(tag.left() + 35.0, tag.center().y), egui::Align2::LEFT_CENTER, label, bold(14.0), CREAM);
    egui::Popup::menu(&response)
        .width(240.0)
        .frame(
            egui::Frame::new()
                .fill(SAND_CARD)
                .stroke(Stroke::new(2.0, BAMBOO))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(6))
                .shadow(egui::Shadow { offset: [0, 4], blur: 8, spread: 0, color: Color32::from_black_alpha(60) }),
        )
        .show(|ui| {
            for (text, url) in [(tr("Buy me a Cafecito", "Invitar un Cafecito"), CAFECITO_URL), (tr("Support on Ko-fi", "Apoyar en Ko-fi"), KOFI_URL)] {
                let (row, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::click());
                let painter = ui.painter();
                if response.hovered() {
                    painter.rect_filled(row, CornerRadius::same(7), Color32::from_rgb(242, 224, 186));
                }
                paint_heart(painter, egui::pos2(row.left() + 18.0, row.center().y + 1.0), 15.0, HEART);
                painter.text(egui::pos2(row.left() + 34.0, row.center().y), egui::Align2::LEFT_CENTER, text, bold(14.5), INK);
                // An "opens outside" mark: a small box with an arrow.
                let mark = egui::Rect::from_center_size(egui::pos2(row.right() - 16.0, row.center().y), egui::vec2(11.0, 11.0));
                let s = Stroke::new(1.5, INK_SOFT);
                painter.rect_stroke(mark, CornerRadius::same(2), s, egui::StrokeKind::Inside);
                painter.line_segment([mark.center(), mark.right_top() + egui::vec2(2.0, -2.0)], s);
                if response.on_hover_text(url).clicked() {
                    open_link(url);
                    ui.close();
                }
            }
        });
    tag.left()
}

/// A wooden button with a folder drawn on it, as wide as the step planks.
fn folder_button(ui: &mut egui::Ui, label: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 42.0), egui::Sense::click());
    paint_wood_button(ui, rect, &response);
    let painter = ui.painter();
    // The folder: a tab and a body.
    let icon = egui::Rect::from_center_size(egui::pos2(rect.left() + 26.0, rect.center().y + 1.0), egui::vec2(20.0, 14.0));
    let folder = Color32::from_rgb(255, 214, 120);
    painter.rect_filled(egui::Rect::from_min_size(icon.min - egui::vec2(0.0, 3.0), egui::vec2(9.0, 5.0)), CornerRadius::same(2), folder);
    painter.rect_filled(icon, CornerRadius::same(2), folder);
    painter.line_segment([egui::pos2(icon.left(), icon.top() + 4.0), egui::pos2(icon.right(), icon.top() + 4.0)], Stroke::new(1.0, Color32::from_rgb(214, 160, 60)));
    shadowed_text(painter, egui::pos2(rect.left() + 44.0, rect.center().y), egui::Align2::LEFT_CENTER, label, bold(14.0), CREAM);
    response.on_hover_text(tr("Where the tools, the game data and the build are kept.", "Donde se guardan las herramientas, los datos del juego y la compilación.")).clicked()
}

/// The strip along the top that replaces the Windows title bar: dragging it moves the window,
/// and it holds the minimise and close buttons (small wooden tags).
fn title_bar(ui: &mut egui::Ui, window: egui::Rect) -> f32 {
    let bar = egui::Rect::from_min_size(window.min, egui::vec2(window.width(), TITLE_BAR));
    let drag = ui.interact(bar, egui::Id::unique("title_bar"), egui::Sense::click_and_drag());
    if drag.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    let size = egui::vec2(30.0, 30.0);
    let close = egui::Rect::from_min_size(egui::pos2(bar.right() - size.x - 10.0, bar.top() + 5.0), size);
    let minimise = close.translate(egui::vec2(-size.x - 8.0, 0.0));
    language_switch(ui, minimise.left() - 12.0, minimise.top());
    let support_left = support_button(ui, minimise.left() - 12.0 - LANGUAGE_WIDTH - 12.0, minimise.top());
    for (rect, id, is_close) in [(minimise, "minimise", false), (close, "close", true)] {
        let response = ui.interact(rect, egui::Id::unique(id), egui::Sense::click());
        let piece = by_state(&art(ui.ctx()).square, &response);
        // Close warms to red under the pointer, like a warning.
        let tint = if is_close && response.hovered() { Color32::from_rgb(255, 150, 130) } else { Color32::WHITE };
        let painter = ui.painter();
        painter.image(piece.texture.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
        let c = rect.center() + egui::vec2(0.0, -0.5);
        for (offset, color) in [(egui::vec2(0.0, 1.5), Color32::from_black_alpha(150)), (egui::Vec2::ZERO, CREAM)] {
            let s = Stroke::new(2.6, color);
            if is_close {
                painter.line_segment([c + offset + egui::vec2(-5.0, -5.0), c + offset + egui::vec2(5.0, 5.0)], s);
                painter.line_segment([c + offset + egui::vec2(-5.0, 5.0), c + offset + egui::vec2(5.0, -5.0)], s);
            } else {
                painter.line_segment([c + offset + egui::vec2(-6.0, 4.0), c + offset + egui::vec2(6.0, 4.0)], s);
            }
        }
        let response = response.on_hover_text(if is_close { tr("Close", "Cerrar") } else { tr("Minimise", "Minimizar") });
        if response.clicked() {
            ui.ctx().send_viewport_cmd(if is_close { egui::ViewportCommand::Close } else { egui::ViewportCommand::Minimized(true) });
        }
    }
    support_left
}

/// The names of the PC checks (pc.rs keeps them in English as keys).
fn check_name(name: &str) -> &str {
    match name {
        "Windows" => "Windows",
        "Processor" => tr("Processor", "Procesador"),
        "Memory" => tr("Memory", "Memoria"),
        "Disk space" => tr("Disk space", "Espacio en disco"),
        ".NET" => ".NET",
        "Graphics" => tr("Graphics", "Gráficos"),
        "Compiler" => tr("Compiler", "Compilador"),
        other => other,
    }
}

/// Puts text on the system clipboard. eframe is built without its clipboard support, so egui's
/// copy_text would do nothing here.
fn copy_to_clipboard(text: &str) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
        use windows_sys::Win32::Foundation::GlobalFree;
        use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
        const CF_UNICODETEXT: u32 = 13;
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        EmptyClipboard();
        let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
        let target = if memory.is_null() { std::ptr::null_mut() } else { GlobalLock(memory) as *mut u16 };
        if target.is_null() {
            if !memory.is_null() {
                GlobalFree(memory);
            }
            CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
        GlobalUnlock(memory);
        // On success the clipboard owns the memory.
        let stored = !SetClipboardData(CF_UNICODETEXT, memory).is_null();
        if !stored {
            GlobalFree(memory);
        }
        CloseClipboard();
        stored
    }
    #[cfg(target_os = "macos")]
    {
        use std::io::Write;
        let Ok(mut child) = std::process::Command::new("/usr/bin/pbcopy").stdin(std::process::Stdio::piped()).spawn() else { return false };
        let written = child.stdin.take().is_some_and(|mut stdin| stdin.write_all(text.as_bytes()).is_ok());
        child.wait().is_ok_and(|status| status.success()) && written
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = text;
        false
    }
}

/// Opens a web page in the default browser. eframe is built without its link support, so
/// egui's open_url would do nothing here.
fn open_link(url: &str) {
    #[cfg(windows)]
    let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("open").arg(url).spawn();
}

fn open_folder(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(path).spawn();
    #[cfg(not(windows))]
    let _ = std::process::Command::new("open").arg(path).spawn();
}

impl App {
    fn new(cfg: Config, beach: Option<BeachVideo>) -> App {
        let state = State::load(&cfg.layout);
        let installed = cfg.layout.game_exe().is_file();
        let mut app = App {
            screen: if installed { Screen::Ready } else { Screen::Disc },
            image: None,
            inspecting: None,
            report: None,
            pc: None,
            job: None,
            message: None,
            show_full_log: false,
            scroll_to: None,
            shortcut_made: false,
            log_copied: false,
            update: None,
            update_check: None,
            self_update: None,
            auto_build: false,
            state,
            cfg,
            beach,
            beach_clock: 0.0,
        };
        if let Some(image) = app.cfg.image.clone().or_else(|| app.state.image.clone().filter(|p| p.is_file())) {
            app.choose_image(image);
        }
        app.update = app.cfg.update.take();
        if app.update.is_none() {
            let (sender, receiver) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = sender.send(release::check(Duration::from_secs(10)));
            });
            app.update_check = Some(receiver);
        }
        app.auto_build = app.cfg.updated && installed && app.needs_rebuild() && app.image.is_some();
        app
    }

    /// The installed game was built by another version of the launcher: the code has changed.
    fn needs_rebuild(&self) -> bool {
        self.cfg.workspace.as_ref().is_some_and(|(_, source)| source.is_some())
            && self.cfg.layout.game_exe().is_file()
            && self.state.built_version.as_deref() != Some(release::VERSION)
    }

    fn start_self_update(&mut self, ctx: &egui::Context) {
        let Some(release) = self.update.clone() else { return };
        let bytes = Arc::new(Mutex::new((0u64, None)));
        let (sender, receiver) = mpsc::channel();
        let (thread_bytes, layout, repaint) = (bytes.clone(), self.cfg.layout.clone(), ctx.clone());
        std::thread::spawn(move || {
            let never = AtomicBool::new(false);
            let result = release::install_launcher(
                &release,
                &layout,
                |done, total| {
                    if let Ok(mut b) = thread_bytes.lock() {
                        *b = (done, total);
                    }
                    repaint.request_repaint();
                },
                &never,
            );
            let _ = sender.send(result);
            repaint.request_repaint();
        });
        self.self_update = Some(SelfUpdate { bytes, result: receiver });
    }

    /// The "new version" card: release notes and the button that updates the launcher, after
    /// which the new launcher rebuilds the game with the new code.
    /// Once the new launcher is in place, start it (it goes on to rebuild the game) and leave.
    fn poll_self_update(&mut self) {
        let Some(job) = &self.self_update else { return };
        match job.result.try_recv() {
            Ok(Ok(exe)) => match release::restart(&exe) {
                Ok(()) => std::process::exit(0),
                Err(e) => {
                    self.message = Some(e);
                    self.self_update = None;
                }
            },
            Ok(Err(e)) => {
                self.message = Some(e);
                self.self_update = None;
            }
            Err(_) => {}
        }
    }

    /// True while a build is running: the launcher is not replaced under it.
    fn building(&self) -> bool {
        self.job.as_ref().is_some_and(|job| job.progress.lock().map_or(true, |p| p.outcome.is_none()))
    }

    /// "Update available", next to Support in the top bar, when a newer release exists. One click
    /// downloads and swaps in the new launcher, which restarts and rebuilds the game by itself.
    fn update_button(&mut self, ui: &mut egui::Ui, right: f32, top: f32) {
        let Some(release) = self.update.clone() else { return };
        let progress = self.self_update.as_ref().map(|job| job.bytes.lock().map(|b| *b).unwrap_or((0, None)));
        let label = match progress {
            Some((done, Some(total))) if total > 0 => format!("{} {}%", tr("Updating…", "Actualizando…"), done * 100 / total),
            Some(_) => tr("Updating…", "Actualizando…").to_string(),
            None => tr("Update available", "Actualización disponible").to_string(),
        };
        let galley = ui.painter().layout_no_wrap(label.clone(), bold(14.0), Color32::WHITE);
        let width = galley.size().x + 44.0;
        let width = width + 24.0;
        let tag = egui::Rect::from_min_size(egui::pos2(right - width, top - 2.0), egui::vec2(width, 34.0));
        let busy = self.building();
        let response = ui.interact(tag, egui::Id::unique("update"), egui::Sense::click());
        paint_wood_button(ui, tag, &response);
        let painter = ui.painter();
        paint_up_arrow(painter, egui::pos2(tag.left() + 26.0, tag.center().y), if busy { CREAM } else { Color32::from_rgb(170, 230, 120) });
        drop(galley);
        shadowed_text(painter, egui::pos2(tag.left() + 40.0, tag.center().y), egui::Align2::LEFT_CENTER, &label, bold(14.0), CREAM);
        let notes = release.notes(10);
        let hover = if busy {
            tr("Available when the build finishes.", "Disponible cuando termine la compilación.").to_string()
        } else if notes.is_empty() {
            release.tag_name.clone()
        } else {
            format!("{}\n{notes}", release.tag_name)
        };
        if response.on_hover_text(hover).clicked() && !busy && self.self_update.is_none() {
            let ctx = ui.ctx().clone();
            self.start_self_update(&ctx);
        }
    }

    fn update_card(&mut self, ui: &mut egui::Ui) {
        let Some(release) = self.update.clone() else { return };
        card(ui, |ui| {
            ui.label(
                RichText::new(format!("{} {}", tr("New version available:", "Hay una versión nueva:"), release.tag_name))
                    .font(bold(17.0))
                    .color(LEAF_DARK),
            );
            let notes = release.notes(8);
            if !notes.is_empty() {
                ui.add_space(4.0);
                ui.label(soft(notes));
            }
            ui.add_space(8.0);
            if let Some(job) = &self.self_update {
                let (done, total) = job.bytes.lock().map(|b| *b).unwrap_or((0, None));
                let label = tr("Downloading the new launcher…", "Descargando el launcher nuevo…");
                let text = match total {
                    Some(total) => format!("{label} {} / {}", util::human_bytes(done), util::human_bytes(total)),
                    None => label.to_string(),
                };
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(text);
                });
            } else if update_action(ui, tr("Update", "Actualizar")) {
                let ctx = ui.ctx().clone();
                self.start_self_update(&ctx);
            }
            ui.label(
                soft(tr(
                    "The launcher updates itself, then rebuilds the game with only what changed.",
                    "El launcher se actualiza solo y después rearma el juego con solo lo que cambió.",
                ))
                .small(),
            );
        });
        ui.add_space(12.0);
    }

    fn choose_image(&mut self, path: PathBuf) {
        let (sender, receiver) = mpsc::channel();
        let probe = path.clone();
        std::thread::spawn(move || {
            let _ = sender.send(disc::inspect(&probe));
        });
        self.image = Some(path);
        self.report = None;
        self.inspecting = Some(receiver);
    }

    fn disc_report(&self) -> Option<&DiscReport> {
        self.report.as_ref().and_then(|r| r.as_ref().ok())
    }

    fn start_install(&mut self, ctx: &egui::Context) {
        let Some((workspace, source)) = self.cfg.workspace.clone() else {
            self.message = Some(
                tr("The game's source package was not found next to the launcher.", "No se encontró el paquete del código del juego junto al launcher.").into(),
            );
            return;
        };
        let Some(image) = self.image.clone() else { return };
        let bytes = self.disc_report().map_or(0, |r| r.data_bytes);
        let pc = self.pc.get_or_insert_with(|| pc::probe(&self.cfg.layout.home, bytes));
        let options = pipeline::Options {
            layout: self.cfg.layout.clone(),
            workspace,
            source,
            image,
            dev_toolchain: self.cfg.dev_toolchain,
            jobs: pc.jobs,
            translated_jobs: pc.translated_jobs,
        };
        let progress: Shared = Arc::new(Mutex::new(Progress::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let (thread_progress, thread_cancel, repaint_ctx) = (progress.clone(), cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let repaint = move || repaint_ctx.request_repaint();
            pipeline::run(&options, &thread_progress, &thread_cancel, &repaint);
        });
        self.job = Some(Job { progress, cancel });
        self.show_full_log = false;
        self.log_copied = false;
        self.screen = Screen::Working;
    }

    fn play(&mut self) {
        if let Err(e) = pipeline::launch_game(&self.cfg.layout) {
            self.message = Some(e);
        }
    }

    fn beach_switch(&mut self, ui: &mut egui::Ui) {
        if self.beach.is_none() {
            return;
        }
        let moving = !self.state.still_background;
        let label = if moving { tr("Moving beach: on", "Playa animada: sí") } else { tr("Moving beach: off", "Playa animada: no") };
        let hover = tr("Turn the waves and palms moving on or off.", "Activa o desactiva el movimiento de las olas y las palmeras.");
        if quiet_action(ui, label).on_hover_text(hover).clicked() {
            self.state.still_background = moving;
            if let Err(e) = self.state.save(&self.cfg.layout) {
                self.message = Some(e);
            }
        }
    }

    fn steps_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        title_sign(ui);
        ui.add_space(-12.0);
        let current = match self.screen {
            Screen::Disc => 0,
            Screen::Pc => 1,
            Screen::Notice | Screen::Working => 2,
            Screen::Done | Screen::Ready => 3,
        };
        let labels = [tr("Your disc", "Tu disco"), tr("Your PC", "Tu PC"), tr("Build", "Construir"), tr("Play!", "¡A jugar!")];
        // Each plank's rope loops reach up behind the one above (the first, behind the sign).
        for (index, label) in labels.iter().enumerate() {
            step_plank(ui, index + 1, label, index.cmp(&current));
            ui.add_space(-14.0);
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(14.0);
            ui.label(RichText::new(format!("Launcher {}", env!("CARGO_PKG_VERSION"))).small().color(INK));
            self.beach_switch(ui);
            if self.cfg.dev_toolchain {
                ui.label(RichText::new(tr("development toolchain", "herramientas de desarrollo")).small().color(WARN));
            }
            ui.add_space(2.0);
            if folder_button(ui, tr("Open data folder", "Abrir carpeta de datos")) {
                open_folder(&self.cfg.layout.home);
            }
        });
    }

    fn ready_screen(&mut self, ui: &mut egui::Ui) {
        heading(ui, tr("Ready to play", "Listo para jugar"));
        if let Some(when) = self.state.installed_at {
            let days = util::now_secs().saturating_sub(when) / 86_400;
            ui.label(soft(match days {
                0 => tr("Built today from your disc.", "Armado hoy a partir de tu disco.").to_string(),
                1 => tr("Built yesterday from your disc.", "Armado ayer a partir de tu disco.").to_string(),
                n => format!("{} {n} {}", tr("Built from your disc", "Armado a partir de tu disco hace"), tr("days ago.", "días.")),
            }));
        }
        ui.add_space(12.0);
        self.update_card(ui);
        if self.update.is_none() && self.needs_rebuild() {
            card(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        tr("The launcher was updated to version", "El launcher se actualizó a la versión"),
                        release::VERSION
                    ))
                    .font(bold(16.0)),
                );
                ui.label(tr(
                    "Rebuild the game to get the fixes; only what changed is compiled again.",
                    "Rearmá el juego para tener los arreglos; solo se vuelve a compilar lo que cambió.",
                ));
                ui.add_space(6.0);
                if update_action(ui, tr("Update the game", "Actualizar el juego")) {
                    if self.disc_report().is_some_and(DiscReport::is_supported) {
                        let ctx = ui.ctx().clone();
                        self.start_install(&ctx);
                    } else {
                        self.screen = Screen::Disc;
                    }
                }
            });
            ui.add_space(12.0);
        }
        ui.add_space(10.0);
        if play_button(ui, tr("Play", "Jugar")) {
            self.play();
        }
        ui.add_space(14.0);
        // Everything else is occasional, so it stays as quiet text under the one big button.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            if quiet_action(ui, tr("Rebuild the game", "Rearmar el juego"))
                .on_hover_text(tr("Re-run every stage; unchanged stages are skipped.", "Vuelve a correr cada paso; los que no cambiaron se saltean."))
                .clicked()
            {
                self.screen = if self.disc_report().is_some_and(DiscReport::is_supported) { Screen::Notice } else { Screen::Disc };
            }
            let mut change = quiet_action(ui, tr("Change disc image", "Cambiar imagen del disco"));
            if let Some(image) = &self.state.image {
                change = change.on_hover_text(format!("{} {}", tr("Now:", "Ahora:"), image.display()));
            }
            if change.clicked() {
                self.screen = Screen::Disc;
            }
            self.shortcut_button(ui);
        });
    }

    fn shortcut_button(&mut self, ui: &mut egui::Ui) {
        // The shortcut is a Windows .lnk; on macOS the launcher's own app is what the player opens.
        if !cfg!(windows) {
            return;
        }
        if self.shortcut_made {
            ui.label(soft(tr("Shortcut added to your desktop", "Acceso directo creado en el escritorio")));
        } else if quiet_action(ui, tr("Add a desktop shortcut", "Crear acceso directo"))
            .on_hover_text(tr("Checks for updates, then opens the game.", "Busca actualizaciones y después abre el juego."))
            .clicked()
        {
            match pipeline::create_desktop_shortcut(&self.cfg.layout) {
                Ok(()) => self.shortcut_made = true,
                Err(e) => self.message = Some(e),
            }
        }
    }

    fn choose_disc_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title(tr("Choose your The Sims 2: Castaway disc image", "Elegí la imagen de tu disco de Los Sims 2: Náufragos"))
            .add_filter(tr("Wii disc image", "Imagen de disco de Wii"), &DISC_EXTENSIONS)
            .add_filter(tr("All files", "Todos los archivos"), &["*"])
            .pick_file()
        {
            self.choose_image(path);
        }
    }

    fn disc_screen(&mut self, ui: &mut egui::Ui) {
        self.update_card(ui);
        heading(ui, tr("Your disc", "Tu disco"));
        ui.label(soft(tr(
            "The game is built on this PC from a dump of your own disc. Nothing from the game is downloaded or shared.",
            "El juego se arma en esta PC a partir de la copia de tu propio disco. No se descarga ni se comparte nada del juego.",
        )));
        ui.add_space(12.0);
        let supported = self.disc_report().is_some_and(DiscReport::is_supported);
        // Until a good disc is in, choosing one is the thing to do: a big wooden button.
        if !supported {
            card(ui, |ui| {
                ui.vertical_centered(|ui| {
                    if secondary(ui, tr("Choose disc image…", "Elegir imagen del disco…")) {
                        self.choose_disc_dialog();
                    }
                    ui.label(soft(tr("or drop it on this window: ISO, WBFS, RVZ, WIA, CISO or GCZ", "o arrastrala a esta ventana: ISO, WBFS, RVZ, WIA, CISO o GCZ")).small());
                });
            });
            ui.add_space(10.0);
        }
        if self.inspecting.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr("Reading the disc…", "Leyendo el disco…"));
            });
        }
        let mut choose_other = false;
        match &self.report {
            Some(Ok(report)) => {
                let title = format!("{}  ·  {}", report.title, report.game_id);
                notice_card(ui, if supported { Status::Ok } else { Status::Fail }, &title, |ui| {
                    ui.label(report.explanation());
                    let mut facts = vec![report.format.clone(), format!("{} {}", tr("revision", "revisión"), report.disc_version)];
                    if report.file_count > 0 {
                        facts.push(format!("{} {}, {}", report.file_count, tr("files", "archivos"), util::human_bytes(report.data_bytes)));
                    }
                    let mut hover = report.path.display().to_string();
                    if !report.dol_sha256.is_empty() {
                        hover.push_str(&format!("\nmain.dol SHA-256 {}", report.dol_sha256));
                    }
                    ui.label(soft(facts.join("  ·  ")).small()).on_hover_text(hover);
                    if supported {
                        ui.add_space(2.0);
                        choose_other = quiet_action(ui, tr("Choose another disc image", "Elegir otra imagen")).clicked();
                    }
                });
            }
            Some(Err(error)) => {
                notice_card(ui, Status::Fail, tr("This file could not be read as a disc image", "Este archivo no se pudo leer como imagen de disco"), |ui| {
                    ui.label(error);
                });
            }
            None => {}
        }
        if choose_other {
            self.choose_disc_dialog();
        }
        ui.add_space(16.0);
        if primary(ui, supported, tr("Continue", "Continuar")) {
            let bytes = self.disc_report().map_or(0, |r| r.data_bytes);
            self.pc = Some(pc::probe(&self.cfg.layout.home, bytes));
            self.screen = Screen::Pc;
        }
    }

    fn pc_screen(&mut self, ui: &mut egui::Ui) {
        heading(ui, tr("Your PC", "Tu PC"));
        ui.label(soft(tr("The game is compiled on this PC, once. This is what it needs:", "El juego se compila en esta PC una sola vez. Esto es lo que necesita:")));
        ui.add_space(10.0);
        let Some(pc) = &self.pc else { return };
        let jobs = pc.jobs;
        card(ui, |ui| {
            // Badge plus the longest check name, about 190 px.
            let value_width = (ui.available_width() - 200.0).max(160.0);
            egui::Grid::new("pc").num_columns(3).spacing([12.0, 6.0]).show(ui, |ui| {
                for check in &pc.checks {
                    status_badge(ui, check.status, 18.0);
                    ui.label(RichText::new(check_name(check.name)).font(bold(15.0)));
                    wrapped_value(ui, check.detail.as_str(), value_width);
                    ui.end_row();
                }
            });
            ui.label(soft(format!(
                "{} {} {}",
                tr("The build will run", "La compilación va a usar"),
                jobs,
                tr("jobs in parallel on this PC.", "tareas en paralelo en esta PC.")
            )).small());
        });
        ui.add_space(8.0);
        let disk_short = pc.checks.iter().any(|c| c.name == "Disk space" && c.status == Status::Fail);
        let mut change = false;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Data folder", "Carpeta de datos")).font(bold(15.0)));
                let label = if disk_short { tr("Use another drive…", "Usar otra unidad…") } else { tr("Change…", "Cambiar…") };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    change = quiet_action(ui, label).clicked();
                    ui.add(egui::Label::new(soft(self.cfg.layout.home.display().to_string())).truncate()).on_hover_text(tr(
                        "The tools, the game data and the build go here. Your settings and saves stay in your user profile.",
                        "Acá van las herramientas, los datos del juego y la compilación. Tus ajustes y partidas guardadas quedan en tu perfil de usuario.",
                    ));
                });
            });
        });
        if change
            && let Some(folder) = rfd::FileDialog::new()
                .set_title(tr("Where should Castaways Recompiled keep its files?", "¿Dónde guarda Castaways Recompiled sus archivos?"))
                .pick_folder()
        {
            // A drive root or an empty folder gets its own subfolder, so nothing else is mixed in.
            let home = if folder.ends_with(crate::layout::APP_DIR) { folder } else { folder.join(crate::layout::APP_DIR) };
            self.cfg.layout = Layout::new(Some(home), self.cfg.layout.portable);
            if let Err(e) = self.cfg.layout.remember() {
                self.message = Some(e);
            }
            self.state = State::load(&self.cfg.layout);
            let bytes = self.disc_report().map_or(0, |r| r.data_bytes);
            self.pc = Some(pc::probe(&self.cfg.layout.home, bytes));
        }
        ui.add_space(14.0);
        let can_build = self.pc.as_ref().is_some_and(PcReport::can_build);
        ui.horizontal(|ui| {
            if secondary(ui, tr("Back", "Volver")) {
                self.screen = Screen::Disc;
            }
            ui.add_space(6.0);
            if primary(ui, can_build, tr("Continue", "Continuar")) {
                self.screen = Screen::Notice;
            }
            if !can_build && secondary(ui, tr("Check again", "Volver a comprobar")) {
                let bytes = self.disc_report().map_or(0, |r| r.data_bytes);
                self.pc = Some(pc::probe(&self.cfg.layout.home, bytes));
            }
        });
    }

    fn notice_screen(&mut self, ui: &mut egui::Ui) {
        heading(ui, tr("Before the first build", "Antes de la primera compilación"));
        ui.add_space(8.0);
        let entries = manifest::entries();
        let layout = &self.cfg.layout;
        let missing: Vec<_> = entries
            .iter()
            .filter(|e| {
                let target = match e.kind {
                    manifest::Kind::Tool => layout.toolchain().join(&e.name),
                    manifest::Kind::Dependency => layout.deps().join(&e.name),
                };
                !download::is_installed(e, &target)
            })
            .cloned()
            .collect();
        let (bytes, unknown) = manifest::download_size(&missing);
        let jobs = self.pc.as_ref().map_or(4, |p| p.jobs);
        let minutes = pc::estimated_build_minutes(jobs);
        let disk = pc::TOOLCHAIN_BYTES + pc::BUILD_BYTES + self.disc_report().map_or(0, |r| r.data_bytes);
        card(ui, |ui| {
            let download = if self.cfg.dev_toolchain {
                tr("Nothing (development toolchain from the source checkout).", "Nada (herramientas de desarrollo del código fuente).").to_string()
            } else if missing.is_empty() {
                tr("Nothing: the build tools are already on this PC.", "Nada: las herramientas ya están en esta PC.").to_string()
            } else {
                let more = if unknown > 0 { tr(" (plus a little more)", " (y un poco más)") } else { "" };
                format!(
                    "{} {}{more}{}",
                    tr("About", "Unos"),
                    util::human_bytes(bytes),
                    tr(": the compiler, CMake, Ninja and the libraries the game uses.", ": el compilador, CMake, Ninja y las bibliotecas que usa el juego.")
                )
            };
            // The names column is about 95 px wide in both languages.
            let value_width = (ui.available_width() - 115.0).max(160.0);
            egui::Grid::new("notice").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                ui.label(RichText::new(tr("Download", "Descarga")).font(bold(15.5)));
                wrapped_value(ui, download, value_width);
                ui.end_row();
                ui.label(RichText::new(tr("Time", "Tiempo")).font(bold(15.5)));
                wrapped_value(ui, format!(
                    "{} {minutes} {} ({jobs} {}). {}",
                    tr("Roughly", "Unos"),
                    tr("minutes on this PC", "minutos en esta PC"),
                    tr("parallel jobs", "tareas en paralelo"),
                    tr("Only the first build takes this long; updates rebuild only what changed.", "Solo la primera vez tarda tanto; las actualizaciones rehacen solo lo que cambió.")
                ), value_width);
                ui.end_row();
                ui.label(RichText::new(tr("Disk", "Disco")).font(bold(15.5)));
                wrapped_value(ui, format!("{} {} {} {}", tr("About", "Unos"), util::human_bytes(disk), tr("in", "en"), layout.home.display()), value_width);
                ui.end_row();
                ui.label(RichText::new(tr("Your game", "Tu juego")).font(bold(15.5)));
                wrapped_value(
                    ui,
                    tr(
                        "The game data and the compiled game stay on this PC. Do not share them.",
                        "Los datos del juego y el juego compilado quedan en esta PC. No los compartas.",
                    ),
                    value_width,
                );
                ui.end_row();
            });
        });
        ui.add_space(8.0);
        ui.label(
            soft(tr(
                "Tip: real-time antivirus scanning slows the build down a lot. You can add the data folder above to your antivirus exclusions; the launcher does not change any security setting.",
                "Consejo: el análisis en tiempo real del antivirus hace la compilación mucho más lenta. Podés agregar la carpeta de datos a las exclusiones del antivirus; el launcher no cambia ningún ajuste de seguridad.",
            ))
            .small(),
        );
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if secondary(ui, tr("Back", "Volver")) {
                self.screen = if self.pc.is_some() { Screen::Pc } else { Screen::Disc };
            }
            ui.add_space(6.0);
            if primary(ui, true, tr("Start", "Empezar")) {
                let ctx = ui.ctx().clone();
                self.start_install(&ctx);
            }
        });
    }

    fn working_screen(&mut self, ui: &mut egui::Ui) {
        let Some(job) = &self.job else { return };
        let progress = job.progress.lock().map(|p| p.clone()).unwrap_or_default();
        let failed = matches!(progress.outcome, Some(Outcome::Failed { .. }));
        let cancelled = matches!(progress.outcome, Some(Outcome::Cancelled));
        heading(
            ui,
            match &progress.outcome {
                None => tr("Building the game", "Construyendo el juego"),
                Some(Outcome::Success) => tr("Done", "Listo"),
                Some(Outcome::Cancelled) => tr("Stopped", "Detenido"),
                Some(Outcome::Failed { .. }) => tr("The build stopped", "La compilación se detuvo"),
            },
        );
        ui.add_space(6.0);
        card(ui, |ui| {
            // Six stages in two columns of three, read top to bottom.
            let column = (ui.available_width() - 12.0) / 2.0;
            egui::Grid::new("stages").num_columns(2).min_col_width(column).spacing([12.0, 6.0]).show(ui, |ui| {
                for row in 0..3 {
                    for col in 0..2 {
                        let stage = Stage::ALL[col * 3 + row];
                        let done = progress.completed.contains(&stage);
                        let current = progress.stage == Some(stage) && !done;
                        ui.horizontal(|ui| {
                            if done {
                                status_badge(ui, Status::Ok, 18.0);
                            } else if current && failed {
                                status_badge(ui, Status::Fail, 18.0);
                            } else {
                                let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                                if current {
                                    ui.painter().circle_filled(rect.center(), 9.0, LEAF);
                                    ui.painter().circle_filled(rect.center(), 4.0, Color32::WHITE);
                                } else {
                                    ui.painter().circle_stroke(rect.center(), 8.0, Stroke::new(2.0, Color32::from_rgb(196, 166, 120)));
                                }
                            }
                            let text = RichText::new(stage.title());
                            ui.label(if current { text.font(bold(15.0)) } else if done { text } else { text.color(INK_SOFT) });
                        });
                    }
                    ui.end_row();
                }
            });
            if progress.outcome.is_none() {
                ui.add_space(10.0);
                let mut label = progress.fraction.map_or(String::new(), |f| format!("{:.0}%", f * 100.0));
                if let Some(eta) = progress.eta_secs {
                    label = format!("{label}  ·  {} {}", tr("about", "faltan unos"), util::human_duration(eta));
                }
                progress_bar(ui, progress.fraction);
                ui.horizontal(|ui| {
                    if !label.is_empty() {
                        ui.label(RichText::new(label).font(bold(14.0)).color(INK));
                    }
                    ui.add(egui::Label::new(soft(progress.detail.clone()).small()).truncate());
                });
            }
        });

        if let Some(Outcome::Failed { stage, message, hint }) = &progress.outcome {
            ui.add_space(6.0);
            notice_card(ui, Status::Fail, &format!("{}: {}", tr("Failed", "Falló"), stage.title()), |ui| {
                ui.label(message);
                ui.label(soft(hint.clone()).small());
            });
        }

        ui.add_space(6.0);
        let lines = if self.show_full_log { 16 } else { 4 };
        egui::Frame::new()
            .fill(Color32::from_rgb(58, 36, 20))
            .stroke(Stroke::new(2.0, WOOD))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical().id_salt("log").stick_to_bottom(true).max_height(lines as f32 * 16.0).auto_shrink([false, true]).show(ui, |ui| {
                    for line in &progress.tail {
                        ui.add(egui::Label::new(RichText::new(line).monospace().color(Color32::from_rgb(240, 224, 190))).truncate());
                    }
                });
            });
        let more = if self.show_full_log { tr("Show less of the log", "Mostrar menos del registro") } else { tr("Show more of the log", "Mostrar más del registro") };
        if quiet_action(ui, more).clicked() {
            self.show_full_log = !self.show_full_log;
        }

        ui.add_space(8.0);
        let mut retry = false;
        ui.horizontal(|ui| match &progress.outcome {
            None => {
                if secondary(ui, tr("Cancel", "Cancelar")) {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            }
            Some(Outcome::Success) => {}
            Some(_) => {
                if primary(ui, true, tr("Retry", "Reintentar")) {
                    retry = true;
                }
                if let Some(log) = &progress.log_path {
                    ui.add_space(6.0);
                    let label = if self.log_copied { tr("Copied", "Copiado") } else { tr("Copy log", "Copiar registro") };
                    if secondary(ui, label) {
                        let text = std::fs::read_to_string(log).unwrap_or_default();
                        let tail: Vec<&str> = text.lines().rev().take(300).collect();
                        if copy_to_clipboard(&tail.into_iter().rev().collect::<Vec<_>>().join("\r\n")) {
                            self.log_copied = true;
                        } else {
                            self.message = Some(tr("The log could not be copied; open the log folder instead.", "No se pudo copiar el registro; abrí la carpeta del registro.").into());
                        }
                    }
                    ui.add_space(6.0);
                    if quiet_action(ui, tr("Open log folder", "Abrir carpeta del registro")).clicked() {
                        open_folder(log.parent().unwrap_or(log));
                    }
                }
            }
        });
        if cancelled {
            ui.label(soft(tr("The next run continues from the stage that was stopped.", "La próxima vez sigue desde el paso que se detuvo.")).small());
        }
        if retry {
            let ctx = ui.ctx().clone();
            self.start_install(&ctx);
        } else if matches!(progress.outcome, Some(Outcome::Success)) {
            self.state = State::load(&self.cfg.layout);
            self.screen = Screen::Done;
        } else if progress.outcome.is_none() {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
    }

    fn done_screen(&mut self, ui: &mut egui::Ui) {
        heading(ui, tr("The game is ready", "¡El juego está listo!"));
        ui.label(soft(tr("It was built on this PC and installed in:", "Se armó en esta PC y quedó instalado en:")));
        ui.add(egui::Label::new(soft(self.cfg.layout.game().display().to_string()).small()).truncate());
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            if play_button(ui, tr("Play", "Jugar")) {
                self.play();
            }
            ui.add_space(8.0);
            if secondary(ui, tr("Back to start", "Volver al inicio")) {
                self.screen = Screen::Ready;
            }
        });
        ui.add_space(12.0);
        self.shortcut_button(ui);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if let Some(receiver) = &self.inspecting {
            match receiver.try_recv() {
                Ok(result) => {
                    self.report = Some(result);
                    self.inspecting = None;
                }
                Err(mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(Duration::from_millis(100)),
                Err(mpsc::TryRecvError::Disconnected) => self.inspecting = None,
            }
        }
        if let Some(receiver) = &self.update_check
            && let Ok(found) = receiver.try_recv()
        {
            self.update = found;
            self.update_check = None;
        }
        if self.auto_build && self.inspecting.is_none() && self.job.is_none() {
            self.auto_build = false;
            if self.disc_report().is_some_and(DiscReport::is_supported) {
                let ctx = ui.ctx().clone();
                self.start_install(&ctx);
            }
        }
        let dropped: Vec<PathBuf> = ui.ctx().input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if let Some(path) = dropped.into_iter().next()
            && matches!(self.screen, Screen::Disc | Screen::Ready | Screen::Done)
        {
            self.screen = Screen::Disc;
            self.choose_image(path);
        }

        // The beach behind everything. It moves only while the window has focus, so the
        // launcher costs nothing in the background.
        let window = ui.ctx().content_rect();
        let (time, focused) = ui.ctx().input(|i| (i.time, i.focused));
        let moving = focused && !self.state.still_background;
        let dt = if moving { (time - self.beach_clock) as f32 } else { 0.0 };
        self.beach_clock = time;
        match &mut self.beach {
            Some(beach) => {
                if !beach.advance(dt) {
                    ui.ctx().request_repaint_after(Duration::from_millis(10));
                }
                ui.painter().rect_filled(window, CornerRadius::ZERO, Color32::from_rgb(18, 110, 160));
                beach.paint(ui.painter(), window);
                if moving {
                    ui.ctx().request_repaint_after(Duration::from_secs_f32(1.0 / crate::beach_video::FPS));
                }
            }
            None => {
                ui.painter().rect_filled(window, CornerRadius::ZERO, Color32::from_rgb(18, 110, 160));
            }
        }
        // A thin bamboo edge, since the window has no Windows frame.
        ui.painter().rect_stroke(window, CornerRadius::ZERO, Stroke::new(3.0, BAMBOO_DARK), egui::StrokeKind::Inside);

        egui::Panel::left("steps")
            .exact_size(236.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().inner_margin(Margin { left: 22, right: 8, top: TITLE_BAR as i8, bottom: 0 }))
            .show(ui, |ui| self.steps_panel(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(Margin { left: 18, right: 26, top: TITLE_BAR as i8 + 4, bottom: 40 }))
            .show(ui, |ui| {
                // The painted bamboo-and-parchment panel goes behind the content once its size is known.
                let backdrop = ui.painter().add(egui::Shape::Noop);
                let panel = egui::Frame::new()
                    .inner_margin(Margin { left: 46, right: 46, top: 40, bottom: 40 })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        // The card is as tall as its content, so the beach shows below it. Screens are
                        // laid out to fit; when one does not (a long log, an error), a wooden arrow
                        // at the bottom says so, and each screen keeps its own scroll position.
                        let mut scroll = egui::ScrollArea::vertical().id_salt(self.screen).auto_shrink([false, true]);
                        if let Some(offset) = self.scroll_to.take() {
                            scroll = scroll.vertical_scroll_offset(offset);
                        }
                        let shown = scroll.show(ui, |ui| {
                            if let Some(message) = self.message.clone() {
                                let mut dismiss = false;
                                notice_card(ui, Status::Warn, &message, |ui| {
                                    dismiss = quiet_action(ui, tr("Dismiss", "Cerrar")).clicked();
                                });
                                if dismiss {
                                    self.message = None;
                                }
                                ui.add_space(8.0);
                            }
                            match self.screen {
                                Screen::Ready => self.ready_screen(ui),
                                Screen::Disc => self.disc_screen(ui),
                                Screen::Pc => self.pc_screen(ui),
                                Screen::Notice => self.notice_screen(ui),
                                Screen::Working => self.working_screen(ui),
                                Screen::Done => self.done_screen(ui),
                            }
                        });
                        let hidden = shown.content_size.y - shown.inner_rect.height() - shown.state.clamped_offset().y;
                        if hidden > 4.0 && more_below(ui, egui::pos2(shown.inner_rect.center().x, shown.inner_rect.bottom() + 14.0)) {
                            self.scroll_to = Some(shown.state.clamped_offset().y + shown.inner_rect.height() * 0.8);
                        }
                    });
                let shape = nine_slice(&art(ui.ctx()).panel, panel.response.rect, [70.0, 66.0, 70.0, 66.0], 0.72);
                ui.painter().set(backdrop, shape);
            });
        // Last, so the buttons sit above the panels.
        let support_left = title_bar(ui, window);
        self.update_button(ui, support_left - 12.0, 7.0);
        self.poll_self_update();
    }
}
