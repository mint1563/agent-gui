use crate::bridge::{GuiAction, GuiBridge};
use crate::panels::{self, UiState};
use eframe::egui::{self, Color32, FontFamily, FontId, RichText, Stroke, TextStyle};
use std::path::PathBuf;

pub struct AgentGuiApp {
    config_path: PathBuf,
    bridge: Result<GuiBridge, String>,
    ui_state: UiState,
    /// 画面全体の表示倍率（1.0 = 標準、初期値 1.15 で少し大きめ）
    ui_zoom: f32,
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
        // ウィンドウ終了要求時にバックグラウンドの Swarm セッションを安全に停止・保存
        if ctx.input(|i| i.viewport().close_requested()) {
            if let Ok(bridge) = &mut self.bridge {
                bridge.shutdown_blocking();
            }
        }

        // キーボードショートカット: ズーム変更 & パネル開閉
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

        // 設定ファイル読込失敗時などの診断・再試行画面
        if let Err(err_msg) = &self.bridge {
            let err_cloned = err_msg.clone();
            let mut retry = false;
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.add_space(24.0);
                ui.heading(
                    RichText::new("⚠ agent-gui 初期化エラー")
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
                    "`config.toml` の内容や `workspace_dir` のパスを確認・修正してから再読み込みしてください。",
                );
                ui.add_space(8.0);
                if ui
                    .button(RichText::new("🔄 設定を再読み込み").strong())
                    .clicked()
                {
                    retry = true;
                }
            });
            if retry {
                self.retry_init(ctx);
            }
            return;
        }

        // フィールド単位で分割借用することで E0500 競合を防ぐ
        let Ok(ref bridge) = self.bridge else {
            return;
        };
        let ui_state = &mut self.ui_state;
        let ui_zoom = &mut self.ui_zoom;
        let show_left_panel = &mut self.show_left_panel;
        let pin_right_panel = &mut self.pin_right_panel;
        let auto_open_right_on_pending = &mut self.auto_open_right_on_pending;

        // F5 キーで Ollama 疎通・封印検証・Tier-1 承認キャッシュ・履歴を一括更新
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

        // 1. 上部: セッション制御・並列ワーカースライダー・リアルタイムタスク追加バー
        egui::TopBottomPanel::top("top_control_panel").show(ctx, |ui| {
            panels::render_top_panel(ui, &view, ui_state, bridge);
        });

        // 2. 下部: レイアウト開閉トグル・UI倍率調整・ワークスペース情報バー
        let mut pending_zoom: Option<f32> = None;
        egui::TopBottomPanel::bottom("bottom_status_bar").show(ctx, |ui| {
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                // 左右ペインの開閉トグルボタン
                ui.toggle_value(show_left_panel, "◧ 左: ロール一覧 (F9)");

                let right_btn_label = if has_pending {
                    format!(
                        "◨ 右: 承認キュー ({} 件待機中!)",
                        view.pending_approvals.len()
                    )
                } else {
                    "◨ 右: 承認 & Diff 固定 (F10)".to_string()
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

                // 文字サイズ（UI倍率）ワンクリック調整
                ui.label("表示倍率:");
                if ui
                    .small_button("－")
                    .on_hover_text("Ctrl + Minus")
                    .clicked()
                {
                    pending_zoom = Some(*ui_zoom - 0.10_f32);
                }
                if ui
                    .small_button(format!("{:.0}%", *ui_zoom * 100.0_f32))
                    .on_hover_text("クリックで 115% にリセット (Ctrl + 0)")
                    .clicked()
                {
                    pending_zoom = Some(1.15_f32);
                }
                if ui.small_button("＋").on_hover_text("Ctrl + Plus").clicked() {
                    pending_zoom = Some(*ui_zoom + 0.10_f32);
                }

                ui.separator();
                ui.label(
                    RichText::new(format!("WS: {}", view.policy_summary.workspace_root))
                        .small()
                        .monospace()
                        .color(Color32::from_rgb(175, 185, 200)),
                );
                ui.separator();
                ui.label(
                    RichText::new(format!("Tier-1降格: {} 件", view.tier1_grants.len()))
                        .small()
                        .monospace()
                        .color(Color32::from_rgb(125, 220, 155)),
                )
                .on_hover_text(format!("外部承認DB: {}", view.grant_db_path));

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new("[Ctrl+Enter: 投入 | F5: 更新]")
                            .small()
                            .color(Color32::from_rgb(165, 175, 190)),
                    );
                });
            });
            ui.add_space(2.0);
        });

        if let Some(target_zoom) = pending_zoom {
            apply_zoom(ctx, ui_zoom, target_zoom);
        }

        // 3. 左ペイン: 動的ロール＆サブタスク DAG 稼働ボード（開閉可能）
        if *show_left_panel {
            egui::SidePanel::left("left_roles_panel")
                .resizable(true)
                .default_width(270.0)
                .min_width(210.0)
                .max_width(460.0)
                .show(ctx, |ui| {
                    panels::render_left_roles_panel(ui, &view, ui_state);
                });
        }

        // 4. 右ペイン: Tier-2 承認キュー＆色付き Unified Diff ビューア（承認待ち発生時に自動展開）
        if show_right_panel {
            egui::SidePanel::right("right_approvals_panel")
                .resizable(true)
                .default_width(370.0)
                .min_width(270.0)
                .max_width(680.0)
                .show(ctx, |ui| {
                    panels::render_right_approvals_panel(ui, &view, ui_state, bridge);
                });
        }

        // 5. 中央ペイン: ライブログ / SQLite 履歴＆Rollback / Tier-1 キャッシュ管理 / 2層ロック検証
        egui::CentralPanel::default().show(ctx, |ui| {
            panels::render_center_panel(ui, &view, ui_state, bridge);
        });
    }
}

/// 日本語フォントでも潰れず読みやすいフォントサイズ・余白・高コントラストダーク配色を設定
fn apply_readable_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();

    style.text_styles = [
        (
            TextStyle::Heading,
            FontId::new(19.0, FontFamily::Proportional),
        ),
        (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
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

    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(9.0, 5.0);
    style.spacing.window_margin = egui::Margin::same(10.0);
    style.spacing.indent = 18.0;

    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(Color32::from_rgb(232, 236, 244));
    visuals.panel_fill = Color32::from_rgb(24, 28, 35);
    visuals.window_fill = Color32::from_rgb(28, 32, 40);
    visuals.extreme_bg_color = Color32::from_rgb(15, 18, 23);
    visuals.faint_bg_color = Color32::from_rgb(33, 38, 48);

    visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(30, 35, 44);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(62, 72, 90));
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(6.0);

    visuals.widgets.inactive.bg_fill = Color32::from_rgb(40, 47, 60);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(72, 84, 105));
    visuals.widgets.inactive.rounding = egui::Rounding::same(6.0);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(55, 68, 90);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.5_f32, Color32::from_rgb(120, 175, 255));
    visuals.widgets.hovered.rounding = egui::Rounding::same(6.0);

    visuals.widgets.active.bg_fill = Color32::from_rgb(45, 95, 160);
    visuals.widgets.active.rounding = egui::Rounding::same(6.0);

    visuals.selection.bg_fill = Color32::from_rgb(45, 105, 185);
    visuals.selection.stroke = Stroke::new(1.5_f32, Color32::from_rgb(185, 220, 255));

    style.visuals = visuals;
    ctx.set_style(style);
}
