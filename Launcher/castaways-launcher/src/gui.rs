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

#[derive(PartialEq, Eq, Clone, Copy)]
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
    shortcut_made: bool,
    log_copied: bool,
    /// A newer release, once the background check has found one.
    update: Option<Release>,
    update_check: Option<mpsc::Receiver<Option<Release>>>,
    self_update: Option<SelfUpdate>,
    /// Rebuild the game as soon as the disc image checks out (after a launcher update).
    auto_build: bool,
    sea: Option<Arc<SeaBackground>>,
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
            let sea = cc.gl.as_ref().and_then(|gl| SeaBackground::new(gl)).map(Arc::new);
            Ok(Box::new(App::new(cfg, sea)))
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
    egui::Frame::new()
        .fill(Color32::from_rgb(255, 249, 232))
        .stroke(Stroke::new(1.5, Color32::from_rgb(226, 196, 136)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// The green, rounded main button (like the game's own confirm buttons).
fn primary(ui: &mut egui::Ui, enabled: bool, text: &str) -> bool {
    let button = egui::Button::new(RichText::new(text).font(bold(18.0)).color(Color32::WHITE))
        .fill(if enabled { LEAF } else { Color32::from_rgb(160, 186, 150) })
        .stroke(Stroke::new(3.0, CREAM))
        .corner_radius(CornerRadius::same(22))
        .min_size(egui::vec2(170.0, 44.0));
    let response = ui.add_enabled(enabled, button);
    if enabled && response.hovered() {
        ui.painter().rect_stroke(response.rect.expand(2.0), CornerRadius::same(24), Stroke::new(2.0, LEAF_LIGHT), egui::StrokeKind::Outside);
    }
    response.clicked()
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
    ui.allocate_ui_with_layout(egui::vec2(width, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_max_width(width);
        ui.add(egui::Label::new(text).wrap());
    });
}

/// The logo at the top of the steps column.
fn title_sign(ui: &mut egui::Ui) {
    static TEXTURE: std::sync::OnceLock<egui::TextureHandle> = std::sync::OnceLock::new();
    let texture = TEXTURE.get_or_init(|| {
        ui.ctx().load_texture("logo", egui::ColorImage::from_rgba_unmultiplied(LOGO_SIZE, LOGO), egui::TextureOptions::LINEAR)
    });
    let width = ui.available_width();
    let size = egui::vec2(width, width * LOGO_SIZE[1] as f32 / LOGO_SIZE[0] as f32);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
}

/// One step as a wooden plank with a numbered peg; the current one is green.
fn step_plank(ui: &mut egui::Ui, number: usize, label: &str, state: Order) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 38.0), egui::Sense::hover());
    let painter = ui.painter();
    let (top, bottom, text) = match state {
        Order::Equal => (LEAF_LIGHT, LEAF, Color32::WHITE),
        Order::Less => (Color32::from_rgb(190, 140, 86), Color32::from_rgb(160, 112, 64), CREAM),
        Order::Greater => (Color32::from_rgb(176, 128, 78), Color32::from_rgb(146, 98, 54), Color32::from_rgb(240, 222, 190)),
    };
    painter.rect_filled(rect.translate(egui::vec2(0.0, 3.0)), CornerRadius::same(7), Color32::from_black_alpha(60));
    painter.rect_filled(rect, CornerRadius::same(7), bottom);
    painter.rect_filled(
        egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.center().y)),
        CornerRadius { nw: 7, ne: 7, sw: 0, se: 0 },
        top,
    );
    let peg = egui::pos2(rect.left() + 20.0, rect.center().y);
    if state == Order::Less {
        painter.circle_filled(peg, 11.0, CREAM);
        let s = Stroke::new(2.6, OK);
        painter.line_segment([peg + egui::vec2(-5.0, 0.0), peg + egui::vec2(-1.5, 4.0)], s);
        painter.line_segment([peg + egui::vec2(-1.5, 4.0), peg + egui::vec2(5.5, -4.0)], s);
    } else {
        let current = state == Order::Equal;
        painter.circle_filled(peg, 11.0, if current { Color32::WHITE } else { CREAM });
        painter.text(peg, egui::Align2::CENTER_CENTER, number.to_string(), bold(13.0), if current { LEAF_DARK } else { WOOD });
    }
    painter.text(egui::pos2(rect.left() + 40.0, rect.center().y), egui::Align2::LEFT_CENTER, label, bold(15.0), text);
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

/// The two flags in the top bar; the language in use is bright, the other dimmed until hovered.
fn language_switch(ui: &mut egui::Ui, right: f32, top: f32) {
    let flag = egui::vec2(30.0, 20.0);
    let tag = egui::Rect::from_min_size(egui::pos2(right - (flag.x * 2.0 + 18.0), top), egui::vec2(flag.x * 2.0 + 18.0, 26.0));
    let painter = ui.painter();
    painter.rect_filled(tag.translate(egui::vec2(0.0, 2.0)), CornerRadius::same(6), Color32::from_black_alpha(70));
    painter.rect_filled(tag, CornerRadius::same(6), WOOD);
    painter.rect_stroke(tag, CornerRadius::same(6), Stroke::new(1.5, BAMBOO), egui::StrokeKind::Inside);
    let current = i18n::spanish();
    for (index, spanish) in [(0, true), (1, false)] {
        let rect = egui::Rect::from_min_size(egui::pos2(tag.left() + 6.0 + index as f32 * (flag.x + 6.0), tag.center().y - flag.y / 2.0), flag);
        let response = ui
            .interact(rect.expand(2.0), egui::Id::unique(if spanish { "lang_es" } else { "lang_en" }), egui::Sense::click())
            .on_hover_text(if spanish { "Español" } else { "English" });
        let active = spanish == current;
        paint_flag(ui.painter(), rect, spanish);
        if !active && !response.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(120));
        }
        ui.painter().rect_stroke(rect, CornerRadius::same(2), Stroke::new(if active { 2.0 } else { 1.0 }, if active { CREAM } else { BAMBOO_DARK }), egui::StrokeKind::Outside);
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
    let tag = egui::Rect::from_min_size(egui::pos2(right - (galley.size().x + 44.0), top), egui::vec2(galley.size().x + 44.0, 26.0));
    let response = ui.interact(tag, egui::Id::unique("support"), egui::Sense::click());
    let painter = ui.painter();
    painter.rect_filled(tag.translate(egui::vec2(0.0, 2.0)), CornerRadius::same(13), Color32::from_black_alpha(70));
    painter.rect_filled(tag, CornerRadius::same(13), if response.hovered() { WOOD_LIGHT } else { WOOD });
    painter.rect_stroke(tag, CornerRadius::same(13), Stroke::new(1.5, HEART), egui::StrokeKind::Inside);
    paint_heart(painter, egui::pos2(tag.left() + 18.0, tag.center().y + 1.0), 15.0, HEART);
    painter.galley(egui::pos2(tag.left() + 32.0, tag.center().y - galley.size().y / 2.0), galley, CREAM);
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
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::click());
    let painter = ui.painter();
    let fill = if response.is_pointer_button_down_on() { WOOD_DARK } else if response.hovered() { WOOD_LIGHT } else { WOOD };
    painter.rect_filled(rect.translate(egui::vec2(0.0, 3.0)), CornerRadius::same(7), Color32::from_black_alpha(60));
    painter.rect_filled(rect, CornerRadius::same(7), fill);
    painter.rect_stroke(rect, CornerRadius::same(7), Stroke::new(1.5, BAMBOO), egui::StrokeKind::Inside);
    // The folder: a tab and a body.
    let icon = egui::Rect::from_center_size(egui::pos2(rect.left() + 22.0, rect.center().y + 1.0), egui::vec2(20.0, 14.0));
    let folder = Color32::from_rgb(255, 214, 120);
    painter.rect_filled(egui::Rect::from_min_size(icon.min - egui::vec2(0.0, 3.0), egui::vec2(9.0, 5.0)), CornerRadius::same(2), folder);
    painter.rect_filled(icon, CornerRadius::same(2), folder);
    painter.line_segment([egui::pos2(icon.left(), icon.top() + 4.0), egui::pos2(icon.right(), icon.top() + 4.0)], Stroke::new(1.0, Color32::from_rgb(214, 160, 60)));
    painter.text(egui::pos2(rect.left() + 42.0, rect.center().y), egui::Align2::LEFT_CENTER, label, bold(14.0), CREAM);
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
    let size = egui::vec2(34.0, 26.0);
    let close = egui::Rect::from_min_size(egui::pos2(bar.right() - size.x - 10.0, bar.top() + 7.0), size);
    let minimise = close.translate(egui::vec2(-size.x - 8.0, 0.0));
    language_switch(ui, minimise.left() - 12.0, minimise.top());
    let support_left = support_button(ui, minimise.left() - 12.0 - (30.0 * 2.0 + 18.0) - 12.0, minimise.top());
    for (rect, id, is_close) in [(minimise, "minimise", false), (close, "close", true)] {
        let response = ui.interact(rect, egui::Id::unique(id), egui::Sense::click());
        let fill = match (is_close, response.hovered()) {
            (true, true) => FAIL,
            (_, true) => WOOD_LIGHT,
            _ => WOOD,
        };
        let painter = ui.painter();
        painter.rect_filled(rect.translate(egui::vec2(0.0, 2.0)), CornerRadius::same(6), Color32::from_black_alpha(70));
        painter.rect_filled(rect, CornerRadius::same(6), fill);
        painter.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.5, BAMBOO), egui::StrokeKind::Inside);
        let c = rect.center();
        let s = Stroke::new(2.0, CREAM);
        if is_close {
            painter.line_segment([c + egui::vec2(-5.0, -5.0), c + egui::vec2(5.0, 5.0)], s);
            painter.line_segment([c + egui::vec2(-5.0, 5.0), c + egui::vec2(5.0, -5.0)], s);
        } else {
            painter.line_segment([c + egui::vec2(-6.0, 4.0), c + egui::vec2(6.0, 4.0)], s);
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
    fn new(cfg: Config, sea: Option<Arc<SeaBackground>>) -> App {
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
            shortcut_made: false,
            log_copied: false,
            update: None,
            update_check: None,
            self_update: None,
            auto_build: false,
            state,
            cfg,
            sea,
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
        let galley = ui.painter().layout_no_wrap(label, bold(14.0), Color32::WHITE);
        let width = galley.size().x + 44.0;
        let tag = egui::Rect::from_min_size(egui::pos2(right - width, top), egui::vec2(width, 26.0));
        let busy = self.building();
        let response = ui.interact(tag, egui::Id::unique("update"), egui::Sense::click());
        let painter = ui.painter();
        let fill = if busy { LEAF_DARK } else if response.hovered() { LEAF_LIGHT } else { LEAF };
        painter.rect_filled(tag.translate(egui::vec2(0.0, 2.0)), CornerRadius::same(13), Color32::from_black_alpha(70));
        painter.rect_filled(tag, CornerRadius::same(13), fill);
        painter.rect_stroke(tag, CornerRadius::same(13), Stroke::new(1.5, CREAM), egui::StrokeKind::Inside);
        // An upward arrow.
        let c = egui::pos2(tag.left() + 17.0, tag.center().y);
        let s = Stroke::new(2.2, Color32::WHITE);
        painter.line_segment([c + egui::vec2(0.0, 6.0), c + egui::vec2(0.0, -6.0)], s);
        painter.line_segment([c + egui::vec2(-5.0, -1.0), c + egui::vec2(0.0, -6.0)], s);
        painter.line_segment([c + egui::vec2(5.0, -1.0), c + egui::vec2(0.0, -6.0)], s);
        painter.galley(egui::pos2(tag.left() + 31.0, tag.center().y - galley.size().y / 2.0), galley, Color32::WHITE);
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
            } else if primary(ui, true, tr("Update", "Actualizar")) {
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

    fn steps_panel(&self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        title_sign(ui);
        ui.add_space(22.0);
        let current = match self.screen {
            Screen::Disc => 0,
            Screen::Pc => 1,
            Screen::Notice | Screen::Working => 2,
            Screen::Done | Screen::Ready => 3,
        };
        let labels = [tr("Your disc", "Tu disco"), tr("Your PC", "Tu PC"), tr("Build", "Construir"), tr("Play!", "¡A jugar!")];
        for (index, label) in labels.iter().enumerate() {
            step_plank(ui, index + 1, label, index.cmp(&current));
            ui.add_space(4.0);
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(14.0);
            ui.label(RichText::new(format!("Launcher {}", env!("CARGO_PKG_VERSION"))).small().color(INK));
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
        ui.label(tr("The game is installed on this PC.", "El juego está instalado en esta PC."));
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
                if primary(ui, true, tr("Update the game", "Actualizar el juego")) {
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
        card(ui, |ui| {
            if let Some(image) = &self.state.image {
                ui.label(format!("{} {}", tr("Built from:", "Armado a partir de:"), image.display()));
            }
            if let Some(when) = self.state.installed_at {
                let days = util::now_secs().saturating_sub(when) / 86_400;
                ui.label(soft(match days {
                    0 => tr("Built today.", "Armado hoy.").to_string(),
                    1 => tr("Built yesterday.", "Armado ayer.").to_string(),
                    n => format!("{} {n} {}", tr("Built", "Armado hace"), tr("days ago.", "días.")),
                }));
            }
        });
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            if primary(ui, true, tr("Play", "Jugar")) {
                self.play();
            }
            ui.add_space(6.0);
            if ui
                .button(tr("Update / rebuild", "Actualizar / reconstruir"))
                .on_hover_text(tr("Re-run every stage; unchanged stages are skipped.", "Vuelve a correr cada paso; los que no cambiaron se saltean."))
                .clicked()
            {
                self.screen = if self.disc_report().is_some_and(DiscReport::is_supported) { Screen::Notice } else { Screen::Disc };
            }
            if ui.button(tr("Use another disc image", "Usar otra imagen del disco")).clicked() {
                self.screen = Screen::Disc;
            }
        });
        ui.add_space(8.0);
        self.shortcut_button(ui);
    }

    fn shortcut_button(&mut self, ui: &mut egui::Ui) {
        // The shortcut is a Windows .lnk; on macOS the launcher's own app is what the player opens.
        if !cfg!(windows) {
            return;
        }
        if self.shortcut_made {
            ui.label(soft(tr("A shortcut is on your desktop.", "Hay un acceso directo en tu escritorio.")));
        } else if ui
            .button(tr("Create a desktop shortcut", "Crear acceso directo en el escritorio"))
            .on_hover_text(tr("Checks for updates, then opens the game.", "Busca actualizaciones y después abre el juego."))
            .clicked()
        {
            match pipeline::create_desktop_shortcut(&self.cfg.layout) {
                Ok(()) => self.shortcut_made = true,
                Err(e) => self.message = Some(e),
            }
        }
    }

    fn disc_screen(&mut self, ui: &mut egui::Ui) {
        self.update_card(ui);
        heading(ui, tr("Your disc", "Tu disco"));
        ui.label(tr(
            "Castaways Recompiled builds the game on this PC from a dump of your own disc. Nothing from the game is downloaded or shared.",
            "Castaways Recompiled arma el juego en esta PC a partir de la copia de tu propio disco. No se descarga ni se comparte nada del juego.",
        ));
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(4.0);
                let choose = egui::Button::new(RichText::new(tr("Choose disc image…", "Elegir imagen del disco…")).font(bold(17.0)).color(CREAM))
                    .min_size(egui::vec2(260.0, 42.0));
                if ui.add(choose).clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .set_title(tr("Choose your The Sims 2: Castaway disc image", "Elegí la imagen de tu disco de Los Sims 2: Náufragos"))
                        .add_filter(tr("Wii disc image", "Imagen de disco de Wii"), &DISC_EXTENSIONS)
                        .add_filter(tr("All files", "Todos los archivos"), &["*"])
                        .pick_file()
                {
                    self.choose_image(path);
                }
                ui.label(soft(tr("or drop it on this window · ISO, WBFS, RVZ, WIA, CISO or GCZ", "o arrastrala a esta ventana · ISO, WBFS, RVZ, WIA, CISO o GCZ")).small());
                if let Some(image) = &self.image {
                    ui.add_space(4.0);
                    ui.label(RichText::new(image.display().to_string()).monospace().color(INK_SOFT));
                }
            });
        });
        ui.add_space(10.0);
        if self.inspecting.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr("Reading the disc…", "Leyendo el disco…"));
            });
        }
        let mut supported = false;
        match &self.report {
            Some(Ok(report)) => {
                supported = report.is_supported();
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        status_badge(ui, if supported { Status::Ok } else { Status::Fail }, 24.0);
                        ui.label(RichText::new(format!("{}  ·  {}", report.title, report.game_id)).font(bold(16.0)));
                    });
                    ui.label(report.explanation());
                    egui::Grid::new("disc").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                        let mut row = |k: &str, v: String| {
                            ui.label(soft(k));
                            ui.label(v);
                            ui.end_row();
                        };
                        row(tr("Format", "Formato"), report.format.clone());
                        row(tr("Disc revision", "Revisión del disco"), report.disc_version.to_string());
                        if !report.dol_sha256.is_empty() {
                            row("main.dol SHA-256", format!("{}…", &report.dol_sha256[..16]));
                        }
                        if report.file_count > 0 {
                            row(
                                tr("Game data", "Datos del juego"),
                                format!("{} {}, {}", report.file_count, tr("files", "archivos"), util::human_bytes(report.data_bytes)),
                            );
                        }
                    });
                });
            }
            Some(Err(error)) => {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        status_badge(ui, Status::Fail, 24.0);
                        ui.label(RichText::new(tr("This file could not be read as a disc image", "Este archivo no se pudo leer como imagen de disco")).font(bold(16.0)));
                    });
                    ui.label(error);
                });
            }
            None => {}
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
        ui.label(tr("The game is compiled on this PC, once. This is what it needs:", "El juego se compila en esta PC una sola vez. Esto es lo que necesita:"));
        ui.add_space(12.0);
        let Some(pc) = &self.pc else { return };
        card(ui, |ui| {
            // Badge plus the longest check name, about 190 px.
            let value_width = (ui.available_width() - 215.0).max(160.0);
            egui::Grid::new("pc").num_columns(3).spacing([14.0, 10.0]).show(ui, |ui| {
                for check in &pc.checks {
                    status_badge(ui, check.status, 20.0);
                    ui.label(RichText::new(check_name(check.name)).font(bold(15.5)));
                    wrapped_value(ui, check.detail.as_str(), value_width);
                    ui.end_row();
                }
            });
        });
        ui.add_space(8.0);
        ui.label(soft(format!(
            "{} {} {}",
            tr("The build will run", "La compilación va a usar"),
            pc.jobs,
            tr("jobs in parallel on this PC.", "tareas en paralelo en esta PC.")
        )));
        ui.add_space(8.0);
        let disk_short = pc.checks.iter().any(|c| c.name == "Disk space" && c.status == Status::Fail);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr("Data folder", "Carpeta de datos")).font(bold(15.5)));
                ui.label(RichText::new(self.cfg.layout.home.display().to_string()).monospace().color(INK_SOFT));
            });
            ui.label(
                soft(tr(
                    "The tools, the game data and the build go here. Your settings and saves stay in your user profile.",
                    "Acá van las herramientas, los datos del juego y la compilación. Tus ajustes y partidas guardadas quedan en tu perfil de usuario.",
                ))
                .small(),
            );
            let label = if disk_short { tr("Use a folder on another drive…", "Usar una carpeta en otra unidad…") } else { tr("Change…", "Cambiar…") };
            if ui.button(label).clicked()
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
        });
        ui.add_space(16.0);
        let can_build = self.pc.as_ref().is_some_and(PcReport::can_build);
        ui.horizontal(|ui| {
            if ui.button(tr("Back", "Volver")).clicked() {
                self.screen = Screen::Disc;
            }
            ui.add_space(6.0);
            if primary(ui, can_build, tr("Continue", "Continuar")) {
                self.screen = Screen::Notice;
            }
            if !can_build && ui.button(tr("Check again", "Volver a comprobar")).clicked() {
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
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if ui.button(tr("Back", "Volver")).clicked() {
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
        ui.add_space(8.0);
        card(ui, |ui| {
            for stage in Stage::ALL {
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
                            ui.painter().circle_stroke(rect.center(), 8.0, Stroke::new(2.0, Color32::from_rgb(214, 190, 150)));
                        }
                    }
                    let text = RichText::new(stage.title());
                    ui.label(if current { text.font(bold(15.5)) } else if done { text } else { text.color(INK_SOFT) });
                });
            }
            if progress.outcome.is_none() {
                ui.add_space(8.0);
                let bar = match progress.fraction {
                    Some(f) => egui::ProgressBar::new(f).show_percentage(),
                    None => egui::ProgressBar::new(0.0).animate(true),
                };
                ui.add(bar.fill(LEAF).corner_radius(CornerRadius::same(8)));
                ui.horizontal(|ui| {
                    ui.label(soft(progress.detail.clone()));
                    if let Some(eta) = progress.eta_secs {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(soft(format!("{} {}", tr("about", "faltan unos"), util::human_duration(eta))));
                        });
                    }
                });
            }
        });

        if let Some(Outcome::Failed { stage, message, hint }) = &progress.outcome {
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(Color32::from_rgb(252, 226, 214))
                .stroke(Stroke::new(1.5, FAIL))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("{}: {}", tr("Failed", "Falló"), stage.title())).font(bold(15.5)).color(FAIL));
                    ui.label(message);
                    ui.label(soft(hint.clone()));
                });
        }

        ui.add_space(8.0);
        let lines = if self.show_full_log || failed { 18 } else { 6 };
        egui::Frame::new().fill(Color32::from_rgb(58, 36, 20)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().stick_to_bottom(true).max_height(lines as f32 * 16.0).auto_shrink([false, true]).show(ui, |ui| {
                for line in &progress.tail {
                    ui.label(RichText::new(line).monospace().color(Color32::from_rgb(240, 224, 190)));
                }
            });
        });

        ui.add_space(10.0);
        let mut retry = false;
        ui.horizontal(|ui| match &progress.outcome {
            None => {
                if ui.button(tr("Cancel", "Cancelar")).clicked() {
                    job.cancel.store(true, Ordering::Relaxed);
                }
                ui.checkbox(&mut self.show_full_log, tr("More log lines", "Más líneas del registro"));
            }
            Some(Outcome::Success) => {}
            Some(_) => {
                if primary(ui, true, tr("Retry", "Reintentar")) {
                    retry = true;
                }
                if let Some(log) = &progress.log_path {
                    let label = if self.log_copied { tr("Copied", "Copiado") } else { tr("Copy log", "Copiar registro") };
                    if ui.button(label).clicked() {
                        let text = std::fs::read_to_string(log).unwrap_or_default();
                        let tail: Vec<&str> = text.lines().rev().take(300).collect();
                        if copy_to_clipboard(&tail.into_iter().rev().collect::<Vec<_>>().join("\r\n")) {
                            self.log_copied = true;
                        } else {
                            self.message = Some(tr("The log could not be copied; open the log folder instead.", "No se pudo copiar el registro; abrí la carpeta del registro.").into());
                        }
                    }
                    if ui.button(tr("Open log folder", "Abrir carpeta del registro")).clicked() {
                        open_folder(log.parent().unwrap_or(log));
                    }
                }
                if cancelled {
                    ui.label(soft(tr("The next run continues from the stage that was stopped.", "La próxima vez sigue desde el paso que se detuvo.")));
                }
            }
        });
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
        ui.label(tr("It was built on this PC and installed in:", "Se armó en esta PC y quedó instalado en:"));
        ui.label(RichText::new(self.cfg.layout.game().display().to_string()).monospace().color(INK_SOFT));
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            if primary(ui, true, tr("Play", "Jugar")) {
                self.play();
            }
            ui.add_space(6.0);
            if ui.button(tr("Back to start", "Volver al inicio")).clicked() {
                self.screen = Screen::Ready;
            }
        });
        ui.add_space(8.0);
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

        // The beach behind everything. It moves only while the window has focus (about 30 fps),
        // so the launcher costs nothing in the background.
        let window = ui.ctx().content_rect();
        let (time, focused) = ui.ctx().input(|i| (i.time as f32, i.focused));
        match &self.sea {
            Some(sea) => background::paint(ui.painter(), window, sea, time),
            None => {
                ui.painter().rect_filled(window, CornerRadius::ZERO, Color32::from_rgb(18, 110, 160));
            }
        }
        if focused && self.sea.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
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
            .frame(egui::Frame::new().inner_margin(Margin { left: 18, right: 26, top: TITLE_BAR as i8 + 4, bottom: 74 }))
            .show(ui, |ui| {
                egui::Frame::new()
                    .fill(SAND_CARD)
                    .stroke(Stroke::new(4.0, BAMBOO))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin { left: 24, right: 24, top: 18, bottom: 18 })
                    .shadow(egui::Shadow { offset: [0, 8], blur: 0, spread: 0, color: Color32::from_black_alpha(60) })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        // The card is as tall as its content, so the beach shows below it.
                        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                            if let Some(message) = self.message.clone() {
                                egui::Frame::new()
                                    .fill(Color32::from_rgb(252, 226, 214))
                                    .stroke(Stroke::new(1.5, FAIL))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(message).color(FAIL));
                                            if ui.small_button("X").clicked() {
                                                self.message = None;
                                            }
                                        });
                                    });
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
                    });
            });
        // Last, so the buttons sit above the panels.
        let support_left = title_bar(ui, window);
        self.update_button(ui, support_left - 12.0, 7.0);
        self.poll_self_update();
    }
}
