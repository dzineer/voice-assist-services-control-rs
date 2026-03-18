use eframe::egui::{self, Color32, CornerRadius, CursorIcon, Frame, RichText, ScrollArea, Stroke, StrokeKind, Vec2};
use eframe::egui::text::LayoutJob;
use eframe::epaint::text::{FontId as EpaintFontId, TextFormat};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

use tray_icon::{TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::config::PanelConfig;
use crate::icon;
use crate::config::DependencyEntry;
use crate::services::{self, LogLine, ServiceConfig, ServiceState, StartResult, StopResult};
use crate::theme;

struct TrayClickInfo {
    position: (f64, f64),
    rect_pos: (f64, f64),
    rect_size: (f64, f64),
}

const MAX_LOG_LINES: usize = 500;
const GRACE_PERIOD: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_secs(2);
const CARD_ROUNDING: u8 = 14;
const BTN_ROUNDING: u8 = 10;

pub struct DevPanel {
    configs: Vec<ServiceConfig>,
    states: HashMap<String, ServiceState>,
    dependencies: Vec<DependencyEntry>,
    dep_status: HashMap<String, bool>,
    log_tx: Sender<LogLine>,
    log_rx: Receiver<LogLine>,
    logs: Vec<LogLine>,
    last_poll: Instant,
    auto_scroll: bool,
    visible: bool,
    positioned: bool,
    tray: Option<TrayIcon>,
    tray_click_rx: Receiver<TrayClickInfo>,
    repaint_flag: Arc<AtomicBool>,
    last_tray_click: Instant,
    start_result_tx: Sender<StartResult>,
    start_result_rx: Receiver<StartResult>,
    stop_result_tx: Sender<StopResult>,
    stop_result_rx: Receiver<StopResult>,
}

impl DevPanel {
    pub fn new(_cc: &eframe::CreationContext<'_>, base_dir: PathBuf, panel_config: PanelConfig) -> Self {
        let (log_tx, log_rx) = mpsc::channel();
        let (start_result_tx, start_result_rx) = mpsc::channel();
        let (stop_result_tx, stop_result_rx) = mpsc::channel();

        let configs: Vec<ServiceConfig> = panel_config
            .services
            .iter()
            .map(|svc| {
                let cwd = panel_config.resolve_service_cwd(svc, &base_dir);
                let mut cmd = svc.cmd.clone();

                if let Some(first) = cmd.first() {
                    if first.starts_with("python") {
                        let resolved = resolve_python(&base_dir, &cwd);
                        cmd[0] = resolved;
                    }
                }

                sync_port_flag(&mut cmd, svc.port);

                ServiceConfig {
                    name: svc.name.clone(),
                    cmd,
                    cwd,
                    port: svc.port,
                    host: svc.host.clone(),
                    protocol: svc.protocol.clone(),
                    depends_on: svc.depends_on.clone(),
                }
            })
            .collect();

        let mut states = HashMap::new();
        for cfg in &configs {
            states.insert(cfg.name.clone(), ServiceState::new());
        }

        let dependencies = panel_config.dependencies.clone();
        let mut dep_status = HashMap::new();

        log_tx
            .send(LogLine::new("panel", "Panel started. Checking services..."))
            .ok();

        for cfg in &configs {
            if let Some(state) = states.get_mut(&cfg.name) {
                state.running = services::port_in_use(cfg.port);
                if state.running {
                    log_tx
                        .send(LogLine::new(
                            &cfg.name,
                            &format!("{} already running on :{}", cfg.name, cfg.port),
                        ))
                        .ok();
                }
            }
        }

        // Check dependencies
        log_tx
            .send(LogLine::new("panel", "Checking dependencies..."))
            .ok();
        for dep in &dependencies {
            let reachable = services::check_reachable(&dep.host, dep.port);
            dep_status.insert(dep.name.clone(), reachable);
            let status_str = if reachable { "available" } else { "not available" };
            let level = if !reachable && dep.required { "error" } else { "panel" };
            log_tx
                .send(LogLine::new(
                    level,
                    &format!("{} (:{}) - {}", dep.description, dep.port, status_str),
                ))
                .ok();
        }

        let tray = {
            let tray_icon_img = icon::create_tray_icon();
            match TrayIconBuilder::new()
                .with_icon(tray_icon_img)
                .with_tooltip("Voice Assist Services Control")
                .build()
            {
                Ok(t) => {
                    eprintln!("[DevPanel] Tray icon created successfully");
                    Some(t)
                }
                Err(e) => {
                    eprintln!("[DevPanel] ERROR creating tray icon: {e}");
                    None
                }
            }
        };

        let (tray_click_tx, tray_click_rx) = mpsc::channel();
        let repaint_flag = Arc::new(AtomicBool::new(false));
        let repaint_flag_clone = repaint_flag.clone();
        let egui_ctx = _cc.egui_ctx.clone();
        std::thread::spawn(move || {
            loop {
                if let Ok(event) = TrayIconEvent::receiver().try_recv() {
                    if let TrayIconEvent::Click { position, rect, .. } = event {
                        let _ = tray_click_tx.send(TrayClickInfo {
                            position: (position.x, position.y),
                            rect_pos: (rect.position.x, rect.position.y),
                            rect_size: (rect.size.width.into(), rect.size.height.into()),
                        });
                        repaint_flag_clone.store(true, Ordering::SeqCst);
                        egui_ctx.request_repaint();
                    }
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });

        Self {
            configs,
            states,
            dependencies,
            dep_status,
            log_tx,
            log_rx,
            logs: vec![],
            last_poll: Instant::now(),
            auto_scroll: true,
            visible: false,
            positioned: false,
            tray,
            tray_click_rx,
            repaint_flag,
            last_tray_click: Instant::now() - Duration::from_secs(10),
            start_result_tx,
            start_result_rx,
            stop_result_tx,
            stop_result_rx,
        }
    }

    fn drain_logs(&mut self) {
        while let Ok(line) = self.log_rx.try_recv() {
            self.logs.push(line);
        }
        if self.logs.len() > MAX_LOG_LINES {
            let excess = self.logs.len() - MAX_LOG_LINES;
            self.logs.drain(..excess);
        }
    }

    fn drain_async_results(&mut self) {
        while let Ok(result) = self.start_result_rx.try_recv() {
            if let Some(state) = self.states.get_mut(&result.name) {
                if result.child.is_some() {
                    state.process = result.child;
                    state.running = true;
                    state.starting = false;
                    state.grace_start = None;
                    self.log_tx
                        .send(LogLine::new(
                            &result.name,
                            &format!("{} is now running.", capitalize(&result.name)),
                        ))
                        .ok();
                } else {
                    state.starting = false;
                    state.grace_start = None;
                    state.running = false;
                    self.log_tx
                        .send(LogLine::new(
                            "error",
                            &format!("{} failed to start.", capitalize(&result.name)),
                        ))
                        .ok();
                }
            }
        }
        while let Ok(result) = self.stop_result_rx.try_recv() {
            self.log_tx
                .send(LogLine::new(
                    &result.name,
                    &format!("{} has stopped.", capitalize(&result.name)),
                ))
                .ok();
        }
    }

    fn poll_status(&mut self) {
        if self.last_poll.elapsed() < POLL_INTERVAL {
            return;
        }
        self.last_poll = Instant::now();

        for cfg in &self.configs {
            if let Some(state) = self.states.get_mut(&cfg.name) {
                if state.starting {
                    if let Some(start) = state.grace_start {
                        if start.elapsed() > GRACE_PERIOD {
                            state.starting = false;
                            state.grace_start = None;
                        } else {
                            continue;
                        }
                    }
                }
                let was_running = state.running;
                state.running = services::is_running(state, cfg.port);

                // Log state transitions detected by polling
                if was_running && !state.running {
                    self.log_tx
                        .send(LogLine::new(
                            &cfg.name,
                            &format!("{} went down.", capitalize(&cfg.name)),
                        ))
                        .ok();
                } else if !was_running && state.running && !state.starting {
                    self.log_tx
                        .send(LogLine::new(
                            &cfg.name,
                            &format!("{} came up on :{}.", capitalize(&cfg.name), cfg.port),
                        ))
                        .ok();
                }
            }
        }

        // Re-check dependencies
        for dep in &self.dependencies {
            let reachable = services::check_reachable(&dep.host, dep.port);
            self.dep_status.insert(dep.name.clone(), reachable);
        }
    }

    fn handle_tray_events(&mut self, ctx: &egui::Context) {
        let mut got_click = false;
        while let Ok(_click) = self.tray_click_rx.try_recv() {
            if !got_click && self.last_tray_click.elapsed() > Duration::from_millis(600) {
                got_click = true;
            }
        }

        if got_click {
            self.last_tray_click = Instant::now();
            self.visible = !self.visible;
            if self.visible {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }
        self.repaint_flag.store(false, Ordering::SeqCst);
    }

    fn start(&mut self, name: &str) {
        let cfg = match self.configs.iter().find(|c| c.name == name) {
            Some(c) => c,
            None => return,
        };

        // Check required dependencies before starting
        for dep_name in &cfg.depends_on {
            if let Some(dep) = self.dependencies.iter().find(|d| &d.name == dep_name) {
                if dep.required {
                    let reachable = self.dep_status.get(dep_name).copied().unwrap_or(false);
                    if !reachable {
                        self.log_tx
                            .send(LogLine::new(
                                "error",
                                &format!(
                                    "Cannot start {}: required dependency '{}' (:{}) is not available",
                                    name, dep.description, dep.port
                                ),
                            ))
                            .ok();
                        return;
                    }
                }
            }
        }

        // Warn about optional missing deps
        for dep_name in &cfg.depends_on {
            if let Some(dep) = self.dependencies.iter().find(|d| &d.name == dep_name) {
                if !dep.required {
                    let reachable = self.dep_status.get(dep_name).copied().unwrap_or(false);
                    if !reachable {
                        self.log_tx
                            .send(LogLine::new(
                                "panel",
                                &format!(
                                    "Warning: optional dependency '{}' (:{}) is not available",
                                    dep.description, dep.port
                                ),
                            ))
                            .ok();
                    }
                }
            }
        }

        if let Some(state) = self.states.get_mut(name) {
            state.starting = true;
            state.grace_start = Some(Instant::now());
        }
        services::start_service_async(cfg, &self.log_tx, &self.start_result_tx);
    }

    fn stop(&mut self, name: &str) {
        let port = self.configs.iter().find(|c| c.name == name).map(|c| c.port).unwrap_or(0);
        if let Some(state) = self.states.get_mut(name) {
            services::stop_service(name, state, &self.log_tx);
        }
        services::stop_service_async(name, port, &self.log_tx, &self.stop_result_tx);
    }

    fn start_all(&mut self) {
        let names: Vec<String> = self.configs.iter().map(|c| c.name.clone()).collect();
        for name in names {
            let running = self.states.get(&name).map(|s| s.running || s.starting).unwrap_or(false);
            if !running {
                self.start(&name);
            }
        }
    }

    fn stop_all(&mut self) {
        let names: Vec<String> = self.configs.iter().map(|c| c.name.clone()).collect();
        for name in names {
            self.stop(&name);
        }
    }

    fn clear_log(&mut self) {
        self.logs.clear();
        self.log_tx.send(LogLine::new("panel", "Log cleared.")).ok();
    }

    // ── UI Components ──

    /// Pill-shaped button with solid fill or outlined style. Always shows pointer cursor.
    fn pill_button(
        ui: &mut egui::Ui,
        text: &str,
        color: Color32,
        filled: bool,
        width: f32,
        height: f32,
    ) -> bool {
        let desired = Vec2::new(width, height);
        let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::click());
        let painter = ui.painter();
        let hovered = response.hovered();

        if filled {
            // Dark tinted fill matching the text color
            let bg = if color == theme::DANGER {
                if hovered { theme::BTN_DANGER_HOVER } else { theme::BTN_DANGER_BG }
            } else if color == theme::SUCCESS {
                if hovered { theme::SUCCESS_BTN_HOVER } else { theme::SUCCESS_BTN }
            } else {
                if hovered { theme::BTN_NEUTRAL_HOVER } else { theme::BTN_NEUTRAL_BG }
            };
            painter.rect_filled(rect, CornerRadius::same(BTN_ROUNDING), bg);
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::new(13.0, egui::FontFamily::Proportional),
                if hovered { Color32::WHITE } else { color },
            );
        } else {
            let bg = if hovered { theme::BG_CARD_HOVER } else { theme::BG_CARD };
            let stroke_color = if hovered { color } else { theme::BORDER_BRIGHT };
            painter.rect_filled(rect, CornerRadius::same(BTN_ROUNDING), bg);
            painter.rect_stroke(rect, CornerRadius::same(BTN_ROUNDING), Stroke::new(1.0, stroke_color), StrokeKind::Inside);
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::new(13.0, egui::FontFamily::Proportional),
                if hovered { Color32::WHITE } else { color },
            );
        }

        if hovered {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        response.clicked()
    }

    /// Wide action button with tinted background.
    fn action_button(
        ui: &mut egui::Ui,
        text: &str,
        text_color: Color32,
        bg: Color32,
        bg_hover: Color32,
        width: f32,
    ) -> bool {
        let desired = Vec2::new(width, 40.0);
        let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::click());
        let painter = ui.painter();
        let hovered = response.hovered();

        let fill = if hovered { bg_hover } else { bg };
        painter.rect_filled(rect, CornerRadius::same(BTN_ROUNDING), fill);
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::new(14.0, egui::FontFamily::Proportional),
            if hovered { Color32::WHITE } else { text_color },
        );

        if hovered {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        response.clicked()
    }

    fn log_color(source: &str) -> Color32 {
        match source {
            "backend" => theme::SUCCESS,
            "frontend" => theme::ACCENT,
            "whisper-stt" => theme::ORANGE,
            "panel" => theme::WARNING,
            "error" => theme::DANGER,
            _ => theme::TEXT_SECONDARY,
        }
    }
}

impl eframe::App for DevPanel {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.059, 0.059, 0.078, 1.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        theme::apply_theme(ctx);
        self.drain_logs();
        self.drain_async_results();
        self.poll_status();
        self.handle_tray_events(ctx);

        if !self.positioned {
            self.positioned = true;
            self.visible = true;
        }

        ctx.request_repaint_after(Duration::from_millis(500));

        egui::CentralPanel::default()
            .frame(
                Frame::NONE
                    .fill(theme::BG_PRIMARY)
                    .inner_margin(egui::Margin { left: 20, right: 20, top: 18, bottom: 14 }),
            )
            .show(ctx, |ui| {
                // ── Header ──
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Voice Assist")
                            .color(Color32::WHITE)
                            .size(20.0)
                            .strong(),
                    );

                    // Running count badge — top right
                    let running_count = self.states.values().filter(|s| s.running || s.starting).count();
                    let total = self.configs.len();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let badge_color = if running_count == total {
                            theme::SUCCESS
                        } else if running_count > 0 {
                            theme::WARNING
                        } else {
                            theme::DANGER
                        };

                        // Badge pill — dark fill, white text
                        let text = format!("{}/{} active", running_count, total);
                        let desired = Vec2::new(90.0, 24.0);
                        let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
                        let badge_bg = Color32::from_rgb(
                            (badge_color.r() as u16 * 25 / 100) as u8,
                            (badge_color.g() as u16 * 25 / 100) as u8,
                            (badge_color.b() as u16 * 25 / 100) as u8,
                        );
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(11u8),
                            badge_bg,
                        );
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            &text,
                            egui::FontId::new(12.0, egui::FontFamily::Proportional),
                            Color32::WHITE,
                        );
                    });
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Manage your development services")
                        .color(theme::TEXT_DIM)
                        .size(12.5),
                );
                ui.add_space(14.0);

                // ── Service Cards ──
                let names: Vec<(String, u16, String, String)> = self
                    .configs
                    .iter()
                    .map(|c| (c.name.clone(), c.port, c.host.clone(), c.protocol.clone()))
                    .collect();

                for (name, port, host, protocol) in &names {
                    let running = self
                        .states
                        .get(name.as_str())
                        .map(|s| s.running || s.starting)
                        .unwrap_or(false);

                    Frame::NONE
                        .fill(theme::BG_CARD)
                        .corner_radius(CornerRadius::same(CARD_ROUNDING))
                        .inner_margin(egui::Margin { left: 16, right: 16, top: 14, bottom: 14 })
                        .show(ui, |ui| {
                            // Top row: name + status dot
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(capitalize(name))
                                        .color(Color32::WHITE)
                                        .size(17.0)
                                        .strong(),
                                );

                                ui.label(
                                    RichText::new(format!(":{}", port))
                                        .color(theme::TEXT_DIM)
                                        .size(13.0),
                                );

                                // Right side — status dot in card corner
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let dot_color = if running { theme::SUCCESS } else { theme::DANGER };
                                    let (dot_resp, painter) =
                                        ui.allocate_painter(Vec2::splat(18.0), egui::Sense::hover());
                                    let center = dot_resp.rect.center();

                                    // Outer glow
                                    if running {
                                        painter.circle_filled(center, 8.0, Color32::from_rgba_premultiplied(
                                            dot_color.r(), dot_color.g(), dot_color.b(), 35,
                                        ));
                                    }
                                    painter.circle_filled(center, 5.0, dot_color);
                                });
                            });

                            ui.add_space(8.0);

                            // Bottom row: status text + action buttons
                            ui.horizontal(|ui| {
                                let (status_text, status_color) = if running {
                                    ("Running", theme::SUCCESS)
                                } else {
                                    ("Stopped", theme::TEXT_DIM)
                                };
                                ui.label(
                                    RichText::new(status_text)
                                        .color(status_color)
                                        .size(13.0),
                                );

                                // Buttons on the right
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;

                                    if running {
                                        let name_clone = name.clone();
                                        if Self::pill_button(ui, "Stop", theme::DANGER, false, 62.0, 30.0) {
                                            self.stop(&name_clone);
                                        }

                                        let url = format!("{}://{}:{}", protocol, host, port);
                                        if Self::pill_button(ui, "Open", theme::ACCENT, false, 62.0, 30.0) {
                                            let _ = std::process::Command::new("open").arg(&url).spawn();
                                        }
                                    } else {
                                        let name_clone = name.clone();
                                        if Self::pill_button(ui, "Start", theme::DANGER, true, 68.0, 30.0) {
                                            self.start(&name_clone);
                                        }
                                    }
                                });
                            });
                        });

                    ui.add_space(8.0);
                }

                // ── Dependencies Section ──
                if !self.dependencies.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Dependencies")
                                .color(Color32::WHITE)
                                .size(14.0)
                                .strong(),
                        );
                        ui.label(
                            RichText::new("External services")
                                .color(theme::TEXT_DIM)
                                .size(11.0),
                        );
                    });
                    ui.add_space(4.0);

                    Frame::NONE
                        .fill(theme::BG_SECONDARY)
                        .corner_radius(CornerRadius::same(CARD_ROUNDING))
                        .inner_margin(egui::Margin { left: 14, right: 14, top: 10, bottom: 10 })
                        .show(ui, |ui| {
                            let deps: Vec<_> = self.dependencies.clone();
                            for (i, dep) in deps.iter().enumerate() {
                                let reachable = self.dep_status.get(&dep.name).copied().unwrap_or(false);

                                ui.horizontal(|ui| {
                                    // Status dot
                                    let dot_color = if reachable { theme::SUCCESS } else if dep.required { theme::DANGER } else { theme::WARNING };
                                    let (dot_resp, painter) =
                                        ui.allocate_painter(Vec2::splat(14.0), egui::Sense::hover());
                                    painter.circle_filled(dot_resp.rect.center(), 4.0, dot_color);

                                    // Name + port
                                    ui.label(
                                        RichText::new(&dep.description)
                                            .color(theme::TEXT_PRIMARY)
                                            .size(12.0),
                                    );
                                    ui.label(
                                        RichText::new(format!(":{}", dep.port))
                                            .color(theme::TEXT_DIM)
                                            .size(11.0),
                                    );

                                    // Status on the right
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if reachable {
                                            ui.label(
                                                RichText::new("OK")
                                                    .color(theme::SUCCESS)
                                                    .size(11.0),
                                            );
                                        } else {
                                            let label = if dep.required { "MISSING" } else { "offline" };
                                            let color = if dep.required { theme::DANGER } else { theme::TEXT_DIM };
                                            ui.label(
                                                RichText::new(label)
                                                    .color(color)
                                                    .size(11.0),
                                            );
                                        }
                                    });
                                });

                                if i < deps.len() - 1 {
                                    ui.add_space(2.0);
                                }
                            }
                        });
                    ui.add_space(4.0);
                }

                // ── Action Buttons Row ──
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let spacing = 8.0;
                    let btn_width = (ui.available_width() - spacing * 2.0) / 3.0;

                    // Toggle button: Start All / Stop All based on state
                    let all_running = self.states.values().all(|s| s.running || s.starting)
                        && !self.configs.is_empty();

                    if all_running {
                        if Self::action_button(
                            ui, "Stop All", theme::DANGER,
                            theme::BTN_DANGER_BG, theme::BTN_DANGER_HOVER,
                            btn_width,
                        ) {
                            self.stop_all();
                        }
                    } else {
                        if Self::action_button(
                            ui, "Start All", theme::DANGER,
                            theme::BTN_DANGER_BG, theme::BTN_DANGER_HOVER,
                            btn_width,
                        ) {
                            self.start_all();
                        }
                    }

                    ui.add_space(spacing);
                    if Self::action_button(
                        ui, "Clear Log", theme::TEXT_SECONDARY,
                        theme::BTN_NEUTRAL_BG, theme::BTN_NEUTRAL_HOVER,
                        btn_width,
                    ) {
                        self.clear_log();
                    }

                    ui.add_space(spacing);
                    if Self::action_button(
                        ui, "Quit", theme::TEXT_DIM,
                        theme::BTN_NEUTRAL_BG, theme::BTN_DANGER_HOVER,
                        btn_width,
                    ) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });

                ui.add_space(10.0);

                // ── Divider ──
                {
                    let rect = ui.available_rect_before_wrap();
                    let line_rect = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), 1.0));
                    ui.painter().rect_filled(line_rect, 0.0, theme::BORDER);
                    ui.add_space(12.0);
                }

                // ── Logs Section ──
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Logs")
                            .color(Color32::WHITE)
                            .size(16.0)
                            .strong(),
                    );
                    ui.label(
                        RichText::new("Service output")
                            .color(theme::TEXT_DIM)
                            .size(12.0),
                    );
                });
                ui.add_space(8.0);

                let log_height = ui.available_height().max(80.0);
                Frame::NONE
                    .fill(theme::BG_SECONDARY)
                    .corner_radius(CornerRadius::same(CARD_ROUNDING))
                    .inner_margin(egui::Margin { left: 12, right: 12, top: 10, bottom: 10 })
                    .show(ui, |ui| {
                        ui.set_min_height(log_height - 20.0);

                        // Build plain text (for copy) and color metadata (for rendering)
                        let log_text: String = self
                            .logs
                            .iter()
                            .map(|line| {
                                format!(
                                    "{} [{}] {}",
                                    line.timestamp,
                                    line.source.to_uppercase(),
                                    line.text
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n");

                        // Clone log metadata for the layouter closure
                        let log_meta: Vec<(usize, usize, String)> = self
                            .logs
                            .iter()
                            .map(|line| {
                                let ts_len = line.timestamp.len();
                                let src_str = format!("[{}]", line.source.to_uppercase());
                                let src_len = src_str.len();
                                (ts_len, src_len, line.source.clone())
                            })
                            .collect();

                        let mut layouter = |ui: &egui::Ui, string: &str, wrap_width: f32| {
                            let mono = EpaintFontId::new(11.0, egui::FontFamily::Monospace);
                            let mut job = LayoutJob::default();
                            job.wrap.max_width = wrap_width;

                            let ts_fmt = TextFormat {
                                font_id: mono.clone(),
                                color: theme::TEXT_DIM,
                                ..Default::default()
                            };
                            let msg_fmt = TextFormat {
                                font_id: mono.clone(),
                                color: theme::TEXT_PRIMARY,
                                ..Default::default()
                            };

                            let mut pos = 0;
                            for (i, (ts_len, src_len, source)) in log_meta.iter().enumerate() {
                                if pos >= string.len() {
                                    break;
                                }

                                // Newline between lines (except first)
                                if i > 0 {
                                    if pos < string.len() && string.as_bytes().get(pos) == Some(&b'\n') {
                                        job.append("\n", 0.0, msg_fmt.clone());
                                        pos += 1;
                                    }
                                }

                                let line_start = pos;

                                // Timestamp
                                let ts_end = (line_start + ts_len).min(string.len());
                                if ts_end > line_start {
                                    job.append(&string[line_start..ts_end], 0.0, ts_fmt.clone());
                                }
                                pos = ts_end;

                                // Space
                                if pos < string.len() && string.as_bytes().get(pos) == Some(&b' ') {
                                    job.append(" ", 0.0, ts_fmt.clone());
                                    pos += 1;
                                }

                                // Source tag [XXX]
                                let src_end = (pos + src_len).min(string.len());
                                let src_color = Self::log_color(source);
                                let src_fmt = TextFormat {
                                    font_id: mono.clone(),
                                    color: src_color,
                                    ..Default::default()
                                };
                                if src_end > pos {
                                    job.append(&string[pos..src_end], 0.0, src_fmt);
                                }
                                pos = src_end;

                                // Space
                                if pos < string.len() && string.as_bytes().get(pos) == Some(&b' ') {
                                    job.append(" ", 0.0, msg_fmt.clone());
                                    pos += 1;
                                }

                                // Rest of line (message text)
                                if let Some(nl) = string[pos..].find('\n') {
                                    let msg_end = pos + nl;
                                    if msg_end > pos {
                                        job.append(&string[pos..msg_end], 0.0, msg_fmt.clone());
                                    }
                                    pos = msg_end;
                                } else {
                                    // Last line
                                    if pos < string.len() {
                                        job.append(&string[pos..], 0.0, msg_fmt.clone());
                                    }
                                    pos = string.len();
                                }
                            }

                            // Any remaining text not covered by metadata
                            if pos < string.len() {
                                job.append(&string[pos..], 0.0, msg_fmt);
                            }

                            ui.fonts(|f| f.layout_job(job))
                        };

                        ScrollArea::vertical()
                            .auto_shrink([false; 2])
                            .stick_to_bottom(self.auto_scroll)
                            .show(ui, |ui| {
                                let mut text = log_text;
                                egui::TextEdit::multiline(&mut text)
                                    .font(egui::FontId::new(11.0, egui::FontFamily::Monospace))
                                    .desired_width(f32::INFINITY)
                                    .frame(false)
                                    .interactive(true)
                                    .layouter(&mut layouter)
                                    .show(ui);
                            });
                    });
            });
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        None => String::new(),
        Some(f) => f.to_uppercase().to_string() + c.as_str(),
    }
}

fn sync_port_flag(cmd: &mut Vec<String>, port: u16) {
    let port_str = port.to_string();
    for i in 0..cmd.len() {
        if cmd[i] == "--port" {
            if let Some(val) = cmd.get_mut(i + 1) {
                if *val != port_str {
                    eprintln!("[config] Syncing --port {} -> {}", val, port_str);
                    *val = port_str;
                }
                return;
            }
        }
        if cmd[i].starts_with("--port=") {
            let new_flag = format!("--port={}", port_str);
            if cmd[i] != new_flag {
                eprintln!("[config] Syncing {} -> {}", cmd[i], new_flag);
                cmd[i] = new_flag;
            }
            return;
        }
    }
}

fn resolve_python(base_dir: &std::path::Path, service_cwd: &std::path::Path) -> String {
    let root_venv = base_dir.join(".venv").join("bin").join("python");
    let svc_venv = service_cwd.join(".venv").join("bin").join("python");

    let venv_python = if root_venv.exists() {
        root_venv
    } else {
        svc_venv
    };

    if venv_python.exists() {
        return venv_python.to_string_lossy().to_string();
    }

    if cfg!(target_os = "macos") || cfg!(unix) {
        let candidates = ["python3.10", "python3.11", "python3.12", "python3"];
        for candidate in candidates {
            if std::process::Command::new(candidate)
                .args(["-c", "import sqlalchemy"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                return candidate.to_string();
            }
        }
        "python3".to_string()
    } else {
        "python".to_string()
    }
}
