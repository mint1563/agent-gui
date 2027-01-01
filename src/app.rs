use crate::bridge::{GuiAction, GuiBridge};
use crate::panels::{self, UiState};
use eframe::egui::{self, Color32, FontFamily, FontId, RichText, Stroke, TextStyle, Vec2};
use std::path::PathBuf;

pub struct AgentGuiApp {
    config_path: PathBuf,
    bridge: Result<GuiBridge, String>,
    ui_state: UiState,
    /// 画面全体の表示倍率（初期値 1.15）
    ui_zoom: f32,
    /// フレーム途中の座標系変更を避けるため次フレーム先頭で適用する予約倍率
    queued_zoom: Option<f32>,
    /// 左ペイン（ロール一覧）の表示状態
    show_left_panel: bool,
    /// 右ペイン（承認キュー＆Diff）を手動で常時表示するか
    pin_right_panel: bool,
    /// 承認待ちが発生したときに右ペインを自動で開くか
    auto_open_right_on_pending: bool,
}

impl AgentGuiApp {
    pub fn new(cc: &eframe::CreationContext<'_>, config_path: PathBuf) -> Self {
        let initial_zoom = 1.15_f32;
        apply_readable_style(&cc.egui_ctx);
        cc.egui_ctx.set_zoom_factor(initial_zoom);

        let bridge =
            GuiBridge::new(config_path.clone(), cc.egui_ctx.clone()).map_err(|e| format!("{e:#}"));

        Self {
            config_path,
            bridge,
            ui_state: UiState::default(),
            ui_zoom: initial_zoom,
            queued_zoom: None,
            show_left_panel: true,
            pin_right_panel: false,
            auto_open_right_on_pending: true,
        }
    }

    fn retry_init(&mut self, ctx: &egui::Context) {
        self.ui_state = UiState::default();
        self.bridge =
            GuiBridge::new(self.config_path.clone(), ctx.clone()).map_err(|e| format!("{e:#}"));
    }
}

fn apply_zoom(ctx: &egui::Context, ui_zoom: &mut f32, next_zoom: f32) {
    let clamped = ((next_zoom * 20.0_f32).round() / 20.0_f32).clamp(0.85_f32, 1.80_f32);
    if (*ui_zoom - clamped).abs() > f32::EPSILON {
        *ui_zoom = clamped;
        ctx.set_zoom_factor(*ui_zoom);
    }
}

impl eframe::App for AgentGuiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) {
            if let Ok(bridge) = &mut self.bridge {
                bridge.shutdown_blocking();
            }
        }

        // 前フレームのボタン操作で予約されたズーム変更をパネル描画前に適用
        if let Some(target) = self.queued_zoom.take() {
            apply_zoom(ctx, &mut self.ui_zoom, target);
        }

        let mut zoom_delta: Option<f32> = None;
        let mut reset_zoom = false;
        ctx.input(|i| {
            if i.modifiers.ctrl {
                if i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals) {
                    zoom_delta = Some(0.10_f32);
                } else if i.key_pressed(egui::Key::Minus) {
                    zoom_delta = Some(-0.10_f32);
                } else if i.key_pressed(egui::Key::Num0) {
                    reset_zoom = true;
                }
            }
            if i.key_pressed(egui::Key::F9) {
                self.show_left_panel = !self.show_left_panel;
            }
            if i.key_pressed(egui::Key::F10) {
                self.pin_right_panel = !self.pin_right_panel;
            }
        });
        if reset_zoom {
            apply_zoom(ctx, &mut self.ui_zoom, 1.15_f32);
        } else if let Some(d) = zoom_delta {
            let next = self.ui_zoom + d;
            apply_zoom(ctx, &mut self.ui_zoom, next);
        }

        if let Err(err_msg) = &self.bridge {
            let err_cloned = err_msg.clone();
            let mut retry = false;
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add_space(24.0);
                ui.heading(
                    RichText::new("[!] agent-gui 初期化エラー")
                        .color(Color32::from_rgb(245, 105, 105))
                        .strong(),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("設定ファイル: {}", self.config_path.display()))
                        .monospace(),
                );
                ui.add_space(8.0);
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.label(
                        RichText::new(&err_cloned)
                            .monospace()
                            .color(Color32::from_rgb(255, 200, 160)),
                    );
                });
                ui.add_space(12.0);
                ui.label(
                    "`config.toml` の内容や `workspace_dir` (D:/agent-work 等) のフォルダが存在するか確認してから再読み込みしてください。",
                );
                ui.add_space(8.0);
                if ui.button(RichText::new("設定を再読み込み").strong()).clicked() {
                    retry = true;
                }
            });
            if retry {
                self.retry_init(ctx);
            }
            return;
        }

        let Ok(ref bridge) = self.bridge else {
            return;
        };
        let ui_state = &mut self.ui_state;
        let ui_zoom = self.ui_zoom;
        let queued_zoom = &mut self.queued_zoom;
        let show_left_panel = &mut self.show_left_panel;
        let pin_right_panel = &mut self.pin_right_panel;
        let auto_open_right_on_pending = &mut self.auto_open_right_on_pending;

        if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            bridge.send(GuiAction::RefreshHealthAndModels);
            bridge.send(GuiAction::RefreshTier1Grants);
            bridge.send(GuiAction::RefreshHistory {
                search_query: ui_state.history_search.clone(),
                status_filter: ui_state.history_status_filter.clone(),
            });
        }

        let view = bridge.view();
        ui_state.sync_once_from_view(&view);

        let has_pending = !view.pending_approvals.is_empty();
        let show_right_panel = *pin_right_panel || (*auto_open_right_on_pending && has_pending);

        // 1. 上部コントロール＆タスク投入バー
        egui::TopBottomPanel::top("top_control_panel").show(ctx, |ui| {
            panels::render_top_panel(ui, &view, ui_state, bridge);
        });

        // 2. 下部ステータスバー（文字化け記号を排除し、高さ 28px で縦中央揃え）
        egui::TopBottomPanel::bottom("bottom_status_bar").show(ctx, |ui| {
            ui.add_space(3.0);
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), 28.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.toggle_value(show_left_panel, "左: ロール一覧 (F9)");

                    let right_btn_label = if has_pending {
                        format!("右: 承認キュー ({} 件待機中)", view.pending_approvals.len())
                    } else {
                        "右: 承認 & Diff 固定 (F10)".to_string()
                    };
                    let mut right_toggle = show_right_panel;
                    if ui
                        .toggle_value(&mut right_toggle, right_btn_label)
                        .clicked()
                    {
                        *pin_right_panel = right_toggle;
                        if !right_toggle && has_pending {
                            *auto_open_right_on_pending = false;
                        } else if right_toggle {
                            *auto_open_right_on_pending = true;
                        }
                    }

                    ui.separator();

                    ui.label("表示倍率:");
                    if ui.button("－").on_hover_text("Ctrl + Minus").clicked() {
                        *queued_zoom = Some(ui_zoom - 0.10_f32);
                        ctx.request_repaint();
                    }
                    if ui
                        .button(format!("{:.0}%", ui_zoom * 100.0_f32))
                        .on_hover_text("クリックで 115% にリセット (Ctrl + 0)")
                        .clicked()
                    {
                        *queued_zoom = Some(1.15_f32);
                        ctx.request_repaint();
                    }
                    if ui.button("＋").on_hover_text("Ctrl + Plus").clicked() {
                        *queued_zoom = Some(ui_zoom + 0.10_f32);
                        ctx.request_repaint();
                    }

                    ui.separator();
                    ui.label(
                        RichText::new(format!("WS: {}", view.policy_summary.workspace_root))
                            .monospace()
                            .color(Color32::from_rgb(175, 185, 200)),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(format!("Tier-1降格: {} 件", view.tier1_grants.len()))
                            .monospace()
                            .color(Color32::from_rgb(125, 220, 155)),
                    )
                    .on_hover_text(format!("外部承認DB: {}", view.grant_db_path));

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new("[Ctrl+Enter: 投入 | F5: 更新]")
                                .color(Color32::from_rgb(165, 175, 190)),
                        );
                    });
                },
            );
            ui.add_space(3.0);
        });

        // 3. 左ペイン
        if *show_left_panel {
            egui::SidePanel::left("left_roles_panel")
                .resizable(true)
                .default_width(290.0)
                .min_width(230.0)
                .max_width(480.0)
                .show(ctx, |ui| {
                    panels::render_left_roles_panel(ui, &view, ui_state);
                });
        }

        // 4. 右ペイン
        if show_right_panel {
            egui::SidePanel::right("right_approvals_panel")
                .resizable(true)
                .default_width(390.0)
                .min_width(290.0)
                .max_width(680.0)
                .show(ctx, |ui| {
                    panels::render_right_approvals_panel(ui, &view, ui_state, bridge);
                });
        }

        // 5. 中央ペイン
        egui::CentralPanel::default().show(ctx, |ui| {
            panels::render_center_panel(ui, &view, ui_state, bridge);
        });
    }
}

fn apply_readable_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();

    style.text_styles = [
        (
            TextStyle::Heading,
            FontId::new(18.5, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(14.0, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(13.5, FontFamily::Monospace),
        ),
        (
            TextStyle::Small,
            FontId::new(12.5, FontFamily::Proportional),
        ),
    ]
    .into();

    style.spacing.interact_size = egui::vec2(44.0, 28.0);
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.window_margin = egui::Margin::same(10.0);
    style.spacing.slider_rail_height = 8.0;
    style.spacing.indent = 18.0;

    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(Color32::from_rgb(232, 236, 244));
    visuals.panel_fill = Color32::from_rgb(22, 26, 33);
    visuals.window_fill = Color32::from_rgb(26, 30, 38);
    visuals.extreme_bg_color = Color32::from_rgb(14, 17, 22);
    visuals.faint_bg_color = Color32::from_rgb(31, 36, 46);

    visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(28, 33, 42);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(60, 70, 88));
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(6.0_f32);

    visuals.widgets.inactive.bg_fill = Color32::from_rgb(38, 45, 58);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(72, 84, 105));
    visuals.widgets.inactive.rounding = egui::Rounding::same(6.0_f32);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(52, 65, 86);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.5_f32, Color32::from_rgb(120, 175, 255));
    visuals.widgets.hovered.rounding = egui::Rounding::same(6.0_f32);

    visuals.widgets.active.bg_fill = Color32::from_rgb(45, 95, 160);
    visuals.widgets.active.rounding = egui::Rounding::same(6.0_f32);

    visuals.selection.bg_fill = Color32::from_rgb(45, 105, 185);
    visuals.selection.stroke = Stroke::new(1.5_f32, Color32::from_rgb(185, 220, 255));

    style.visuals = visuals;
    ctx.set_style(style);
}
