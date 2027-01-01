use crate::bridge::{GuiAction, GuiBridge};
use crate::panels::{self, UiState};
use eframe::egui::{self, Color32, FontFamily, FontId, RichText, Stroke, TextStyle, Vec2};
use std::path::PathBuf;

pub struct AgentGuiApp {
    config_path: PathBuf,
    bridge: Result<GuiBridge, String>,
    ui_state: UiState,
    /// 画面全体の表示倍率（初期値 1.05 で情報量と視認性を両立）
    ui_zoom: f32,
    /// フレーム途中の座標系変更を避けるため次フレーム先頭で適用する予約倍率
    queued_zoom: Option<f32>,
    /// 右ペイン（承認キュー＆Diff）を手動で常時表示するか
    pin_right_panel: bool,
    /// 承認待ちが発生したときに右ペインを自動で開くか
    auto_open_right_on_pending: bool,
}

impl AgentGuiApp {
    pub fn new(cc: &eframe::CreationContext<'_>, config_path: PathBuf) -> Self {
        let initial_zoom = 1.05_f32;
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
    let clamped = ((next_zoom * 20.0_f32).round() / 20.0_f32).clamp(0.80_f32, 1.80_f32);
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

        if let Some(target) = self.queued_zoom.take() {
            apply_zoom(ctx, &mut self.ui_zoom, target);
        }

        // グローバルショートカット
        let mut zoom_delta: Option<f32> = None;
        let mut reset_zoom = false;
        let mut toggle_left = false;
        let mut toggle_composer = false;
        ctx.input(|i| {
            if i.modifiers.ctrl {
                if i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals) {
                    zoom_delta = Some(0.05_f32);
                } else if i.key_pressed(egui::Key::Minus) {
                    zoom_delta = Some(-0.05_f32);
                } else if i.key_pressed(egui::Key::Num0) {
                    reset_zoom = true;
                } else if i.key_pressed(egui::Key::N) || i.key_pressed(egui::Key::K) {
                    toggle_composer = true;
                }
            }
            if i.key_pressed(egui::Key::F2) {
                toggle_composer = true;
            }
            if i.key_pressed(egui::Key::F9) {
                toggle_left = true;
            }
            if i.key_pressed(egui::Key::F10) {
                self.pin_right_panel = !self.pin_right_panel;
            }
            if i.key_pressed(egui::Key::F11) {
                self.ui_state.focus_maximize = !self.ui_state.focus_maximize;
            }
        });

        if reset_zoom {
            apply_zoom(ctx, &mut self.ui_zoom, 1.05_f32);
        } else if let Some(d) = zoom_delta {
            let next = self.ui_zoom + d;
            apply_zoom(ctx, &mut self.ui_zoom, next);
        }

        if toggle_composer {
            self.ui_state.focus_maximize = false;
            self.ui_state.show_composer_drawer = !self.ui_state.show_composer_drawer;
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

        if toggle_left {
            ui_state.focus_maximize = false;
            ui_state.toggle_left_panel(&view);
        }

        // ヘッダー内の「承認待ち」ボタン押下時は右パネルを確実に開く
        if ui_state.request_open_right_panel {
            ui_state.request_open_right_panel = false;
            ui_state.focus_maximize = false;
            *pin_right_panel = true;
            *auto_open_right_on_pending = true;
        }

        let has_pending = !view.pending_approvals.is_empty();
        let show_left_panel = ui_state.is_left_panel_visible(&view);
        let show_right_panel = !ui_state.focus_maximize
            && (*pin_right_panel || (*auto_open_right_on_pending && has_pending));

        // 1. スリムな 1行グローバルヘッダー（＋開いているドロワーのみ描画）
        egui::TopBottomPanel::top("top_control_panel")
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(20, 24, 31))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(48, 58, 74)))
                    .inner_margin(egui::Margin::symmetric(12.0_f32, 6.0_f32)),
            )
            .show(ctx, |ui| {
                panels::render_top_panel(ui, &view, ui_state, bridge);
            });

        // 2. 下部ステータスバー（コンパクト 26px）
        egui::TopBottomPanel::bottom("bottom_status_bar")
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(18, 22, 28))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(45, 54, 70)))
                    .inner_margin(egui::Margin::symmetric(12.0_f32, 3.0_f32)),
            )
            .show(ctx, |ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), 26.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        let mut left_chk = show_left_panel;
                        if ui
                            .toggle_value(&mut left_chk, "左: ロール一覧 (F9)")
                            .on_hover_text("ライブログでは自動表示されます。他タブでも固定表示したい場合にクリック")
                            .clicked()
                        {
                            ui_state.focus_maximize = false;
                            ui_state.toggle_left_panel(&view);
                        }

                        let right_btn_label = if has_pending {
                            format!("右: 承認 & Diff ({} 件待機)", view.pending_approvals.len())
                        } else {
                            "右: 承認 & Diff (F10)".to_string()
                        };
                        let mut right_toggle = show_right_panel;
                        if ui.toggle_value(&mut right_toggle, right_btn_label).clicked() {
                            ui_state.focus_maximize = false;
                            *pin_right_panel = right_toggle;
                            if !right_toggle && has_pending {
                                *auto_open_right_on_pending = false;
                            } else if right_toggle {
                                *auto_open_right_on_pending = true;
                            }
                        }

                        ui.toggle_value(&mut ui_state.focus_maximize, "最大化 (F11)")
                            .on_hover_text("サイドバーと入力ドロワーを一括で隠し、メイン画面を最大化します");

                        ui.separator();

                        ui.label("倍率:");
                        if ui.small_button("－").on_hover_text("Ctrl + Minus").clicked() {
                            *queued_zoom = Some(ui_zoom - 0.05_f32);
                            ctx.request_repaint();
                        }
                        if ui
                            .small_button(format!("{:.0}%", ui_zoom * 100.0_f32))
                            .on_hover_text("クリックで 105% にリセット (Ctrl + 0)")
                            .clicked()
                        {
                            *queued_zoom = Some(1.05_f32);
                            ctx.request_repaint();
                        }
                        if ui.small_button("＋").on_hover_text("Ctrl + Plus").clicked() {
                            *queued_zoom = Some(ui_zoom + 0.05_f32);
                            ctx.request_repaint();
                        }

                        ui.separator();
                        ui.label(
                            RichText::new(format!(
                                "Model: {} | WS: {}",
                                view.active_model, view.policy_summary.workspace_root
                            ))
                            .small()
                            .monospace()
                            .color(Color32::from_rgb(165, 178, 198)),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new("[F2: タスク入力 | F9/F10: パネル | F11: 最大化]")
                                    .small()
                                    .color(Color32::from_rgb(148, 160, 178)),
                            );
                        });
                    },
                );
            });

        // 3. 左ペイン（ライブログ時または手動ピン留め時のみ展開し、二重サイドバーを防止）
        if show_left_panel {
            egui::SidePanel::left("left_roles_panel")
                .resizable(true)
                .default_width(265.0)
                .min_width(220.0)
                .max_width(440.0)
                .show(ctx, |ui| {
                    panels::render_left_roles_panel(ui, &view, ui_state);
                });
        }

        // 4. 右ペイン（通常幅 / 幅広 Diff モード切替対応）
        if show_right_panel {
            let (panel_id, def_w) = if ui_state.wide_right_panel {
                ("right_approvals_panel_wide", 640.0_f32)
            } else {
                ("right_approvals_panel_norm", 390.0_f32)
            };
            egui::SidePanel::right(panel_id)
                .resizable(true)
                .default_width(def_w)
                .min_width(300.0)
                .max_width(860.0)
                .show(ctx, |ui| {
                    panels::render_right_approvals_panel(ui, &view, ui_state, bridge);
                });
        }

        // 5. メイン作業ペイン（タブバーを上部ヘッダーへ統合したためフルハイトで描画）
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(Color32::from_rgb(22, 26, 33))
                    .inner_margin(egui::Margin::symmetric(12.0_f32, 8.0_f32)),
            )
            .show(ctx, |ui| {
                panels::render_center_panel(ui, &view, ui_state, bridge);
            });
    }
}

fn apply_readable_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();

    style.text_styles = [
        (
            TextStyle::Heading,
            FontId::new(17.5, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(13.8, FontFamily::Proportional)),
        (
            TextStyle::Button,
            FontId::new(13.5, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(13.0, FontFamily::Monospace),
        ),
        (
            TextStyle::Small,
            FontId::new(12.0, FontFamily::Proportional),
        ),
    ]
    .into();

    style.spacing.interact_size = egui::vec2(40.0, 27.0);
    style.spacing.item_spacing = egui::vec2(7.0, 5.0);
    style.spacing.button_padding = egui::vec2(9.0, 4.0);
    style.spacing.window_margin = egui::Margin::same(8.0_f32);
    style.spacing.slider_rail_height = 7.0;
    style.spacing.indent = 16.0;

    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(Color32::from_rgb(232, 236, 244));
    visuals.panel_fill = Color32::from_rgb(22, 26, 33);
    visuals.window_fill = Color32::from_rgb(26, 30, 38);
    visuals.extreme_bg_color = Color32::from_rgb(14, 17, 22);
    visuals.faint_bg_color = Color32::from_rgb(31, 36, 46);

    visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(28, 33, 42);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(58, 68, 86));
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(6.0_f32);

    visuals.widgets.inactive.bg_fill = Color32::from_rgb(37, 44, 57);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(70, 82, 102));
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
