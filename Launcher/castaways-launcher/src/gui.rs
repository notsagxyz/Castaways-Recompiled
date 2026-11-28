//! The launcher window: disc → PC check → first-run notice → build progress → play.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use eframe::egui::{self, Color32, CornerRadius, FontId, Margin, RichText, TextStyle};

use crate::disc::{self, DiscReport};
use crate::layout::Layout;
use crate::pc::{self, PcReport, Status};
use crate::pipeline::{self, Outcome, Progress, Shared, Stage};
use crate::state::State;
use crate::{download, manifest, util};

const ACCENT: Color32 = Color32::from_rgb(47, 183, 166);
const SAND: Color32 = Color32::from_rgb(232, 201, 138);
const OK: Color32 = Color32::from_rgb(110, 200, 120);
const WARN: Color32 = Color32::from_rgb(235, 180, 70);
const FAIL: Color32 = Color32::from_rgb(235, 95, 85);
const CARD: Color32 = Color32::from_rgb(28, 38, 44);
const DISC_EXTENSIONS: [&str; 7] = ["iso", "wbfs", "rvz", "wia", "ciso", "gcz", "nfs"];

pub struct Config {
    pub layout: Layout,
    pub workspace: Option<PathBuf>,
    pub dev_toolchain: bool,
    pub image: Option<PathBuf>,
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
}

pub fn run(cfg: Config) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Castaways Recompiled")
            .with_inner_size([900.0, 600.0])
            .with_min_inner_size([760.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Castaways Recompiled",
        options,
        Box::new(|cc| {
            style(&cc.egui_ctx);
            Ok(Box::new(App::new(cfg)))
        }),
    )
}

fn style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(18, 24, 28);
    visuals.window_fill = visuals.panel_fill;
    visuals.selection.bg_fill = ACCENT.linear_multiply(0.6);
    visuals.hyperlink_color = ACCENT;
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(40, 62, 66);
    visuals.widgets.active.weak_bg_fill = ACCENT.linear_multiply(0.5);
    // The palette is designed for dark mode only.
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.text_styles.insert(TextStyle::Heading, FontId::proportional(26.0));
        style.text_styles.insert(TextStyle::Body, FontId::proportional(15.0));
        style.text_styles.insert(TextStyle::Button, FontId::proportional(15.0));
        style.text_styles.insert(TextStyle::Small, FontId::proportional(12.5));
        style.text_styles.insert(TextStyle::Monospace, FontId::monospace(12.5));
        style.spacing.button_padding = egui::vec2(14.0, 7.0);
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    });
}

fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn primary(ui: &mut egui::Ui, enabled: bool, text: &str) -> bool {
    let button = egui::Button::new(RichText::new(text).strong().color(Color32::BLACK)).fill(ACCENT).min_size(egui::vec2(150.0, 36.0));
    ui.add_enabled(enabled, button).clicked()
}

fn status_icon(status: Status) -> RichText {
    match status {
        Status::Ok => RichText::new("✔").color(OK),
        Status::Warn => RichText::new("⚠").color(WARN),
        Status::Fail => RichText::new("✖").color(FAIL),
    }
}

fn open_folder(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    let _ = std::process::Command::new("explorer").arg(path).spawn();
}

impl App {
    fn new(cfg: Config) -> App {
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
            state,
            cfg,
        };
        if let Some(image) = app.cfg.image.clone().or_else(|| app.state.image.clone().filter(|p| p.is_file())) {
            app.choose_image(image);
        }
        app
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

    fn start_install(&mut self, ctx: &egui::Context) {
        let Some(workspace) = self.cfg.workspace.clone() else {
            self.message = Some("The game's source package was not found next to the launcher.".into());
            return;
        };
        let Some(image) = self.image.clone() else { return };
        let pc = self.pc.get_or_insert_with(|| pc::probe(&self.cfg.layout.home, 0));
        let options = pipeline::Options {
            layout: self.cfg.layout.clone(),
            workspace,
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
        self.screen = Screen::Working;
    }

    fn steps_panel(&self, ui: &mut egui::Ui) {
        ui.add_space(18.0);
        ui.label(RichText::new("Castaways").size(24.0).strong().color(SAND));
        ui.label(RichText::new("Recompiled").size(24.0).strong().color(ACCENT));
        ui.add_space(24.0);
        let current = match self.screen {
            Screen::Disc => 0,
            Screen::Pc => 1,
            Screen::Notice | Screen::Working => 2,
            Screen::Done | Screen::Ready => 3,
        };
        for (index, label) in ["Your disc", "PC check", "Build", "Play"].iter().enumerate() {
            let (marker, color) = if index < current {
                ("✔", OK)
            } else if index == current {
                ("▶", ACCENT)
            } else {
                ("○", Color32::GRAY)
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(marker).color(color));
                let text = RichText::new(*label);
                ui.label(if index == current { text.strong().color(Color32::WHITE) } else { text.color(Color32::GRAY) });
            });
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(12.0);
            ui.label(RichText::new(format!("Launcher {}", env!("CARGO_PKG_VERSION"))).small().color(Color32::GRAY));
            if self.cfg.dev_toolchain {
                ui.label(RichText::new("development toolchain").small().color(WARN));
            }
            if ui.small_button("Open data folder").clicked() {
                open_folder(&self.cfg.layout.home);
            }
        });
    }

    fn ready_screen(&mut self, ui: &mut egui::Ui) {
        ui.heading("Ready to play");
        ui.label("The game is installed on this PC.");
        ui.add_space(12.0);
        card(ui, |ui| {
            if let Some(image) = &self.state.image {
                ui.label(format!("Built from: {}", image.display()));
            }
            if let Some(when) = self.state.installed_at {
                let days = util::now_secs().saturating_sub(when) / 86_400;
                ui.label(match days {
                    0 => "Built today.".to_string(),
                    1 => "Built yesterday.".to_string(),
                    n => format!("Built {n} days ago."),
                });
            }
        });
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if primary(ui, true, "▶  Play") {
                if let Err(e) = pipeline::launch_game(&self.cfg.layout) {
                    self.message = Some(e);
                }
            }
            if ui.button("Update / rebuild").on_hover_text("Re-run every stage; unchanged stages are skipped.").clicked() {
                if self.report.as_ref().is_some_and(|r| r.as_ref().is_ok_and(DiscReport::is_supported)) {
                    self.screen = Screen::Notice;
                } else {
                    self.screen = Screen::Disc;
                }
            }
            if ui.button("Use another disc image").clicked() {
                self.screen = Screen::Disc;
            }
        });
    }

    fn disc_screen(&mut self, ui: &mut egui::Ui) {
        ui.heading("Your disc");
        ui.label("Castaways Recompiled builds the game on this PC from a dump of your own disc. Nothing from the game is downloaded or shared.");
        ui.add_space(12.0);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Choose disc image…").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .set_title("Choose your The Sims 2: Castaway disc image")
                        .add_filter("Wii disc image", &DISC_EXTENSIONS)
                        .add_filter("All files", &["*"])
                        .pick_file()
                {
                    self.choose_image(path);
                }
                ui.label(RichText::new("or drop it on this window").color(Color32::GRAY));
            });
            ui.label(RichText::new("ISO, WBFS, RVZ, WIA, CISO or GCZ").small().color(Color32::GRAY));
            if let Some(image) = &self.image {
                ui.add_space(6.0);
                ui.label(RichText::new(image.display().to_string()).monospace());
            }
        });
        ui.add_space(10.0);
        if self.inspecting.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Reading the disc…");
            });
        }
        let mut supported = false;
        match &self.report {
            Some(Ok(report)) => {
                supported = report.is_supported();
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(if supported { status_icon(Status::Ok) } else { status_icon(Status::Fail) }.size(20.0));
                        ui.label(RichText::new(format!("{}  ·  {}", report.title, report.game_id)).strong());
                    });
                    ui.label(report.explanation());
                    egui::Grid::new("disc").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                        let mut row = |k: &str, v: String| {
                            ui.label(RichText::new(k).color(Color32::GRAY));
                            ui.label(v);
                            ui.end_row();
                        };
                        row("Format", report.format.clone());
                        row("Disc revision", report.disc_version.to_string());
                        if !report.dol_sha256.is_empty() {
                            row("main.dol SHA-256", format!("{}…", &report.dol_sha256[..16]));
                        }
                        if report.file_count > 0 {
                            row("Game data", format!("{} files, {}", report.file_count, util::human_bytes(report.data_bytes)));
                        }
                    });
                });
            }
            Some(Err(error)) => {
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(status_icon(Status::Fail).size(20.0));
                        ui.label(RichText::new("This file could not be read as a disc image").strong());
                    });
                    ui.label(error);
                });
            }
            None => {}
        }
        ui.add_space(16.0);
        if primary(ui, supported, "Continue") {
            let bytes = self.report.as_ref().and_then(|r| r.as_ref().ok()).map_or(0, |r| r.data_bytes);
            self.pc = Some(pc::probe(&self.cfg.layout.home, bytes));
            self.screen = Screen::Pc;
        }
    }

    fn pc_screen(&mut self, ui: &mut egui::Ui) {
        ui.heading("PC check");
        ui.label("The game is compiled on this PC, once. This is what it needs:");
        ui.add_space(12.0);
        let Some(pc) = &self.pc else { return };
        card(ui, |ui| {
            egui::Grid::new("pc").num_columns(3).spacing([14.0, 10.0]).show(ui, |ui| {
                for check in &pc.checks {
                    ui.label(status_icon(check.status).size(18.0));
                    ui.label(RichText::new(check.name).strong());
                    ui.label(&check.detail);
                    ui.end_row();
                }
            });
        });
        ui.add_space(8.0);
        ui.label(RichText::new(format!("The build will run {} jobs in parallel on this PC.", pc.jobs)).color(Color32::GRAY));
        ui.add_space(8.0);
        let disk_short = pc.checks.iter().any(|c| c.name == "Disk space" && c.status == Status::Fail);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Data folder").strong());
                ui.label(RichText::new(self.cfg.layout.home.display().to_string()).monospace());
            });
            ui.label(
                RichText::new("The tools, the game data and the build go here. Your settings and saves stay in your user profile.")
                    .small()
                    .color(Color32::GRAY),
            );
            let label = if disk_short { "Use a folder on another drive…" } else { "Change…" };
            if ui.button(label).clicked()
                && let Some(folder) = rfd::FileDialog::new().set_title("Where should Castaways Recompiled keep its files?").pick_folder()
            {
                // A drive root or an empty folder gets its own subfolder, so nothing else is mixed in.
                let home = if folder.ends_with(crate::layout::APP_DIR) { folder } else { folder.join(crate::layout::APP_DIR) };
                self.cfg.layout = Layout::new(Some(home), self.cfg.layout.portable);
                if let Err(e) = self.cfg.layout.remember() {
                    self.message = Some(e);
                }
                self.state = State::load(&self.cfg.layout);
                let bytes = self.report.as_ref().and_then(|r| r.as_ref().ok()).map_or(0, |r| r.data_bytes);
                self.pc = Some(pc::probe(&self.cfg.layout.home, bytes));
            }
        });
        ui.add_space(16.0);
        let can_build = self.pc.as_ref().is_some_and(PcReport::can_build);
        ui.horizontal(|ui| {
            if ui.button("Back").clicked() {
                self.screen = Screen::Disc;
            }
            if primary(ui, can_build, "Continue") {
                self.screen = Screen::Notice;
            }
        });
    }

    fn notice_screen(&mut self, ui: &mut egui::Ui) {
        ui.heading("Before the first build");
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
        card(ui, |ui| {
            let download = if self.cfg.dev_toolchain {
                "Nothing (development toolchain from the source checkout).".to_string()
            } else if missing.is_empty() {
                "Nothing: the build tools are already on this PC.".to_string()
            } else {
                let more = if unknown > 0 { " (plus a little more)" } else { "" };
                format!("About {}{more}: the compiler, CMake, Ninja and the libraries the game uses.", util::human_bytes(bytes))
            };
            egui::Grid::new("notice").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
                ui.label(RichText::new("Download").strong());
                ui.label(download);
                ui.end_row();
                ui.label(RichText::new("Time").strong());
                ui.label(format!("Roughly {minutes} minutes on this PC ({jobs} parallel jobs). Only the first build takes this long; updates rebuild only what changed."));
                ui.end_row();
                ui.label(RichText::new("Disk").strong());
                ui.label(format!(
                    "About {} in {}",
                    util::human_bytes(pc::TOOLCHAIN_BYTES + pc::BUILD_BYTES + self.report.as_ref().and_then(|r| r.as_ref().ok()).map_or(0, |r| r.data_bytes)),
                    layout.home.display()
                ));
                ui.end_row();
                ui.label(RichText::new("Your game").strong());
                ui.label("The game data and the compiled game stay on this PC. Do not share them.");
                ui.end_row();
            });
        });
        ui.add_space(8.0);
        ui.label(
            RichText::new("Tip: real-time antivirus scanning slows the build down a lot. You can add the data folder above to your antivirus exclusions; the launcher does not change any security setting.")
                .small()
                .color(Color32::GRAY),
        );
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if ui.button("Back").clicked() {
                self.screen = if self.pc.is_some() { Screen::Pc } else { Screen::Disc };
            }
            if primary(ui, true, "Start") {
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
        ui.heading(match &progress.outcome {
            None => "Building the game",
            Some(Outcome::Success) => "Done",
            Some(Outcome::Cancelled) => "Stopped",
            Some(Outcome::Failed { .. }) => "The build stopped",
        });
        ui.add_space(8.0);
        card(ui, |ui| {
            for stage in Stage::ALL {
                let done = progress.completed.contains(&stage);
                let current = progress.stage == Some(stage) && !done;
                ui.horizontal(|ui| {
                    let icon = if done {
                        RichText::new("✔").color(OK)
                    } else if current && failed {
                        RichText::new("✖").color(FAIL)
                    } else if current {
                        RichText::new("▶").color(ACCENT)
                    } else {
                        RichText::new("○").color(Color32::GRAY)
                    };
                    ui.label(icon);
                    let text = RichText::new(stage.title());
                    ui.label(if current { text.strong() } else if done { text } else { text.color(Color32::GRAY) });
                });
            }
            if progress.outcome.is_none() {
                ui.add_space(8.0);
                let bar = match progress.fraction {
                    Some(f) => egui::ProgressBar::new(f).show_percentage(),
                    None => egui::ProgressBar::new(0.0).animate(true),
                };
                ui.add(bar.fill(ACCENT.linear_multiply(0.8)));
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&progress.detail).color(Color32::GRAY));
                    if let Some(eta) = progress.eta_secs {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(format!("about {} left", util::human_duration(eta))).color(Color32::GRAY));
                        });
                    }
                });
            }
        });

        if let Some(Outcome::Failed { stage, message, hint }) = &progress.outcome {
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(Color32::from_rgb(60, 28, 28))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("{} failed", stage.title())).strong().color(FAIL));
                    ui.label(message);
                    ui.label(RichText::new(hint).color(Color32::LIGHT_GRAY));
                });
        }

        ui.add_space(8.0);
        let lines = if self.show_full_log || failed { 18 } else { 6 };
        egui::Frame::new().fill(Color32::from_rgb(10, 14, 16)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().stick_to_bottom(true).max_height(lines as f32 * 16.0).auto_shrink([false, true]).show(ui, |ui| {
                for line in &progress.tail {
                    ui.label(RichText::new(line).monospace().color(Color32::from_rgb(170, 185, 190)));
                }
            });
        });

        ui.add_space(10.0);
        let mut retry = false;
        ui.horizontal(|ui| match &progress.outcome {
            None => {
                if ui.button("Cancel").clicked() {
                    job.cancel.store(true, Ordering::Relaxed);
                }
                ui.checkbox(&mut self.show_full_log, "More log lines");
            }
            Some(Outcome::Success) => {}
            Some(_) => {
                if primary(ui, true, "Retry") {
                    retry = true;
                }
                if let Some(log) = &progress.log_path {
                    if ui.button("Copy log").clicked() {
                        let text = std::fs::read_to_string(log).unwrap_or_default();
                        let tail: Vec<&str> = text.lines().rev().take(300).collect();
                        ui.ctx().copy_text(tail.into_iter().rev().collect::<Vec<_>>().join("\n"));
                    }
                    if ui.button("Open log folder").clicked() {
                        open_folder(log.parent().unwrap_or(log));
                    }
                }
                if cancelled {
                    ui.label(RichText::new("The next run continues from the stage that was stopped.").color(Color32::GRAY));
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
        ui.heading("The game is ready");
        ui.label("It was built on this PC and installed in:");
        ui.label(RichText::new(self.cfg.layout.game().display().to_string()).monospace());
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if primary(ui, true, "▶  Play") {
                if let Err(e) = pipeline::launch_game(&self.cfg.layout) {
                    self.message = Some(e);
                }
            }
            if ui.button("Back to start").clicked() {
                self.screen = Screen::Ready;
            }
        });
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
        let dropped: Vec<PathBuf> = ui.ctx().input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if let Some(path) = dropped.into_iter().next()
            && matches!(self.screen, Screen::Disc | Screen::Ready)
        {
            self.screen = Screen::Disc;
            self.choose_image(path);
        }

        egui::Panel::left("steps").exact_size(190.0).resizable(false).show(ui, |ui| self.steps_panel(ui));
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(Margin { left: 28, right: 28, top: 24, bottom: 16 }).fill(ui.visuals().panel_fill))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    if let Some(message) = self.message.clone() {
                        egui::Frame::new().fill(Color32::from_rgb(60, 28, 28)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(10)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(message).color(Color32::WHITE));
                                if ui.small_button("✖").clicked() {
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
    }
}
