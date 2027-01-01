use crate::bridge::{format_jst_datetime, format_jst_hms, BridgeView, GuiAction, GuiBridge};
use crate::studio::{self, StudioState};
use eframe::egui::{self, Color32, Pos2, Rect, RichText, ScrollArea, Stroke, Vec2};
use ollama_agent_rs::prelude::{
    ApprovalEventKind, ApprovalMode, PendingApprovalInfo, SwarmSnapshot, SwarmSubtaskStatus,
    SwarmSubtaskView,
};
use std::collections::VecDeque;

const MAX_TELEMETRY_SAMPLES: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CenterTab {
    Dashboard,
    LiveStream,
    OutputStudio,
    RunHistory,
    SecurityAndPolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecuritySubTab {
    Tier1Grants,
    PolicyInspector,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightTab {
    PendingQueue,
    GuardrailEvents,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleFilter {
    All,
    ActiveOrWaiting,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryDetailTab {
    UnifiedDiff,
    MarkdownLog,
}

/// GUI 側のローカル入力・選択状態・ドロワー開閉状態
pub struct UiState {
    pub center_tab: CenterTab,
    pub security_sub_tab: SecuritySubTab,
    pub right_tab: RightTab,
    pub role_filter: RoleFilter,
    /// タスク入力ドロワーを開いているか
    pub show_composer_drawer: bool,
    /// タスク投入時に自動で入力ドロワーを畳んで画面を広くするか
    pub auto_collapse_composer: bool,
    /// モデル・ガード・並列数などのセッション設定ドロワーを開いているか
    pub show_settings_drawer: bool,
    /// 集中最大化モード (F11)
    pub focus_maximize: bool,
    /// ライブログ画面で左ロールパネルを表示するか
    pub show_left_on_live: bool,
    /// 他タブでも左ロールパネルを常時ピン留めするか
    pub pin_left_globally: bool,
    /// 右承認パネルを幅広モード (640px) で表示するか
    pub wide_right_panel: bool,
    /// ヘッダーから右承認パネルを開く要求フラグ
    pub request_open_right_panel: bool,
    pub quick_mode: bool,
    pub quick_role_input: String,
    pub task_input: String,
    pub draft_model: String,
    pub draft_approval_mode: ApprovalMode,
    pub draft_dry_run: bool,
    pub draft_synced: bool,
    pub selected_subtask_id: Option<u64>,
    pub filter_logs_by_subtask: bool,
    pub log_text_filter: String,
    pub auto_scroll_logs: bool,
    pub selected_approval_id: Option<u64>,
    pub grant_filter: String,
    pub history_search: String,
    pub history_status_filter: String,
    pub history_detail_tab: HistoryDetailTab,
    pub rollback_force: bool,
    pub confirm_rollback_id: Option<String>,
    pub policy_cmd_input: String,
    pub policy_write_input: String,
    pub last_recorded_rev: u64,
    pub utilization_history: VecDeque<f32>,
    pub active_worker_history: VecDeque<f32>,
    pub waiting_approval_history: VecDeque<f32>,
    pub studio: StudioState,
}

impl Default for UiState {
    fn default() -> Self {
        let mut init_util = VecDeque::with_capacity(MAX_TELEMETRY_SAMPLES);
        let mut init_active = VecDeque::with_capacity(MAX_TELEMETRY_SAMPLES);
        let mut init_wait = VecDeque::with_capacity(MAX_TELEMETRY_SAMPLES);
        for _ in 0..12 {
            init_util.push_back(0.0_f32);
            init_active.push_back(0.0_f32);
            init_wait.push_back(0.0_f32);
        }

        Self {
            center_tab: CenterTab::Dashboard,
            security_sub_tab: SecuritySubTab::Tier1Grants,
            right_tab: RightTab::PendingQueue,
            role_filter: RoleFilter::All,
            show_composer_drawer: false,
            auto_collapse_composer: true,
            show_settings_drawer: false,
            focus_maximize: false,
            show_left_on_live: true,
            pin_left_globally: false,
            wide_right_panel: false,
            request_open_right_panel: false,
            quick_mode: false,
            quick_role_input: "PureCalc".to_string(),
            task_input: String::new(),
            draft_model: String::new(),
            draft_approval_mode: ApprovalMode::AutoSafe,
            draft_dry_run: false,
            draft_synced: false,
            selected_subtask_id: None,
            filter_logs_by_subtask: false,
            log_text_filter: String::new(),
            auto_scroll_logs: true,
            selected_approval_id: None,
            grant_filter: String::new(),
            history_search: String::new(),
            history_status_filter: "all".to_string(),
            history_detail_tab: HistoryDetailTab::UnifiedDiff,
            rollback_force: false,
            confirm_rollback_id: None,
            policy_cmd_input: "cargo test --manifest-path examples/matrix_calc/Cargo.toml"
                .to_string(),
            policy_write_input: "examples/demo/src/main.rs".to_string(),
            last_recorded_rev: 0,
            utilization_history: init_util,
            active_worker_history: init_active,
            waiting_approval_history: init_wait,
            studio: StudioState::default(),
        }
    }
}

impl UiState {
    pub fn sync_once_from_view(&mut self, view: &BridgeView) {
        if !self.draft_synced {
            self.draft_model = view.active_model.clone();
            self.draft_approval_mode = view.approval_mode;
            self.draft_dry_run = view.dry_run;
            self.draft_synced = true;
        }
        if let Some(sel) = self.selected_approval_id {
            if !view.pending_approvals.iter().any(|p| p.id == sel) {
                self.selected_approval_id = view.pending_approvals.first().map(|p| p.id);
            }
        } else if let Some(first) = view.pending_approvals.first() {
            self.selected_approval_id = Some(first.id);
        }

        if let Some(snap) = &view.swarm {
            if snap.revision != self.last_recorded_rev {
                self.last_recorded_rev = snap.revision;
                let denom = snap.max_workers.max(1) as f32;
                let util = (snap.active_computing_workers as f32 / denom).clamp(0.0_f32, 1.0_f32);
                push_sample(&mut self.utilization_history, util);
                push_sample(
                    &mut self.active_worker_history,
                    snap.active_computing_workers as f32,
                );
                push_sample(
                    &mut self.waiting_approval_history,
                    snap.waiting_approval_workers as f32,
                );
            }
        }
    }

    /// 現在のタブに応じた左ロール一覧パネルの表示判定（二重サイドバー防止）
    pub fn is_left_panel_visible(&self, view: &BridgeView) -> bool {
        if self.focus_maximize {
            return false;
        }
        if self.pin_left_globally {
            return true;
        }
        self.center_tab == CenterTab::LiveStream && self.show_left_on_live && view.swarm.is_some()
    }

    pub fn toggle_left_panel(&mut self, view: &BridgeView) {
        let cur = self.is_left_panel_visible(view);
        if self.center_tab == CenterTab::LiveStream && view.swarm.is_some() {
            self.show_left_on_live = !cur;
            if cur {
                self.pin_left_globally = false;
            }
        } else {
            self.pin_left_globally = !cur;
        }
    }
}

fn push_sample(buf: &mut VecDeque<f32>, val: f32) {
    if buf.len() >= MAX_TELEMETRY_SAMPLES {
        buf.pop_front();
    }
    buf.push_back(val);
}

// ============================================================================
// 共通の整列・カード・チャート描画コンポーネント
// ============================================================================

fn section_card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(Color32::from_rgb(27, 32, 42))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(56, 68, 88)))
        .rounding(egui::Rounding::same(8.0_f32))
        .inner_margin(egui::Margin::symmetric(12.0_f32, 9.0_f32))
        .show(ui, add_contents);
}

fn aligned_label(ui: &mut egui::Ui, text: &str, color: Color32) {
    let font_id = egui::TextStyle::Body.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font_id, color);
    let height = ui.spacing().interact_size.y.max(galley.size().y);
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(galley.size().x, height), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let pos = Pos2::new(rect.min.x, rect.center().y - galley.size().y * 0.5_f32);
        ui.painter().galley(pos, galley, color);
    }
}

fn status_pill(ui: &mut egui::Ui, color: Color32, text: &str, hover: &str) {
    let font_id = egui::TextStyle::Small.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font_id, color);
    let height = 25.0_f32.max(galley.size().y + 6.0_f32);
    let pad_x = 10.0_f32;
    let dot_space = 12.0_f32;
    let width = pad_x * 2.0_f32 + dot_space + galley.size().x;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());

    if ui.is_rect_visible(rect) {
        let rounding = egui::Rounding::same(height * 0.5_f32);
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            rounding,
            Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30),
        );
        painter.rect_stroke(rect, rounding, Stroke::new(1.0_f32, color));

        let dot_center = Pos2::new(rect.min.x + pad_x + 3.5_f32, rect.center().y);
        painter.circle_filled(dot_center, 3.5_f32, color);

        let text_pos = Pos2::new(
            rect.min.x + pad_x + dot_space,
            rect.center().y - galley.size().y * 0.5_f32,
        );
        painter.galley(text_pos, galley, color);
    }

    resp.on_hover_text(hover);
}

fn metric_chip(ui: &mut egui::Ui, label: &str, value: &str, color: Color32) {
    let label_font = egui::TextStyle::Small.resolve(ui.style());
    let val_font = egui::TextStyle::Monospace.resolve(ui.style());
    let label_col = Color32::from_rgb(172, 184, 202);
    let g_label = ui
        .painter()
        .layout_no_wrap(format!("{label}:"), label_font, label_col);
    let g_val = ui
        .painter()
        .layout_no_wrap(value.to_string(), val_font, color);

    let height = 26.0_f32;
    let pad_x = 8.0_f32;
    let gap = 5.0_f32;
    let width = pad_x * 2.0_f32 + g_label.size().x + gap + g_val.size().x;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());

    if ui.is_rect_visible(rect) {
        let rounding = egui::Rounding::same(6.0_f32);
        let painter = ui.painter();
        painter.rect_filled(rect, rounding, Color32::from_rgb(32, 38, 49));
        painter.rect_stroke(
            rect,
            rounding,
            Stroke::new(1.0_f32, Color32::from_rgb(62, 74, 94)),
        );

        let l_pos = Pos2::new(
            rect.min.x + pad_x,
            rect.center().y - g_label.size().y * 0.5_f32,
        );
        let v_pos = Pos2::new(
            rect.min.x + pad_x + g_label.size().x + gap,
            rect.center().y - g_val.size().y * 0.5_f32,
        );
        painter.galley(l_pos, g_label, label_col);
        painter.galley(v_pos, g_val, color);
    }
}

fn tab_button(ui: &mut egui::Ui, selected: bool, label: &str, accent: Color32) -> bool {
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let text_color = if selected {
        Color32::WHITE
    } else {
        Color32::from_rgb(188, 200, 218)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id, text_color);
    let height = 28.0_f32;
    let pad_x = 11.0_f32;
    let width = galley.size().x + pad_x * 2.0_f32;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());

    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let bg = if selected {
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 66)
        } else if hovered {
            Color32::from_rgb(46, 55, 72)
        } else {
            Color32::from_rgb(31, 37, 48)
        };
        let border = if selected {
            Stroke::new(1.5_f32, accent)
        } else if hovered {
            Stroke::new(1.0_f32, Color32::from_rgb(110, 138, 178))
        } else {
            Stroke::new(1.0_f32, Color32::from_rgb(56, 68, 88))
        };
        let rounding = egui::Rounding::same(6.0_f32);
        let painter = ui.painter();
        painter.rect_filled(rect, rounding, bg);
        painter.rect_stroke(rect, rounding, border);

        if selected {
            let bar_rect = Rect::from_min_max(
                Pos2::new(rect.min.x + 6.0_f32, rect.max.y - 2.5_f32),
                Pos2::new(rect.max.x - 6.0_f32, rect.max.y - 0.5_f32),
            );
            painter.rect_filled(bar_rect, egui::Rounding::same(1.0_f32), accent);
        }

        let text_pos = Pos2::new(
            rect.center().x - galley.size().x * 0.5_f32,
            rect.center().y - galley.size().y * 0.5_f32,
        );
        painter.galley(text_pos, galley, text_color);
    }

    resp.clicked()
}

fn kpi_card(ui: &mut egui::Ui, title: &str, main_value: &str, sub_note: &str, accent: Color32) {
    egui::Frame::none()
        .fill(Color32::from_rgb(29, 35, 46))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(62, 75, 96)))
        .rounding(egui::Rounding::same(8.0_f32))
        .inner_margin(egui::Margin::symmetric(12.0_f32, 9.0_f32))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(title)
                    .small()
                    .color(Color32::from_rgb(168, 180, 200)),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(main_value)
                    .size(17.5)
                    .strong()
                    .monospace()
                    .color(accent),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(sub_note)
                    .small()
                    .color(Color32::from_rgb(148, 160, 180)),
            );
        });
}

// ============================================================================
// 上部 1行グローバルナビゲーションヘッダー + 折りたたみ式ドロワー
// ============================================================================

pub fn render_top_panel(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    let accent = Color32::from_rgb(70, 155, 245);
    let studio_accent = Color32::from_rgb(190, 130, 250);
    let live_log_count = view
        .swarm
        .as_ref()
        .map(|s| s.recent_logs.len())
        .unwrap_or(0);
    let studio_count = studio::count_available_artifacts(view, &state.studio);
    let pending_cnt = view.pending_approvals.len();

    // 1行目: メイン画面タブ（左）＋ ステータス・ドロワー開閉トグル（右）
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);

        ui.label(
            RichText::new("agent-gui")
                .strong()
                .color(Color32::from_rgb(215, 228, 248)),
        );
        ui.separator();

        if tab_button(
            ui,
            state.center_tab == CenterTab::Dashboard,
            "ダッシュボード",
            accent,
        ) {
            state.center_tab = CenterTab::Dashboard;
        }
        if tab_button(
            ui,
            state.center_tab == CenterTab::LiveStream,
            &format!("ライブログ ({live_log_count})"),
            accent,
        ) {
            state.center_tab = CenterTab::LiveStream;
        }
        if tab_button(
            ui,
            state.center_tab == CenterTab::OutputStudio,
            &format!("AI 出力スタジオ ({studio_count})"),
            studio_accent,
        ) {
            state.center_tab = CenterTab::OutputStudio;
        }
        if tab_button(
            ui,
            state.center_tab == CenterTab::RunHistory,
            &format!("履歴 & Rollback ({})", view.history_entries.len()),
            accent,
        ) {
            state.center_tab = CenterTab::RunHistory;
        }
        if tab_button(
            ui,
            state.center_tab == CenterTab::SecurityAndPolicy,
            &format!("ガードレール ({})", view.tier1_grants.len()),
            accent,
        ) {
            state.center_tab = CenterTab::SecurityAndPolicy;
        }

        // 右側: 状態ピル & ドロワー開閉ボタン
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;

            let settings_open = !state.focus_maximize && state.show_settings_drawer;
            if tab_button(ui, settings_open, "設定", Color32::from_rgb(130, 175, 235)) {
                state.focus_maximize = false;
                state.show_settings_drawer = !state.show_settings_drawer;
            }

            let composer_open = !state.focus_maximize && state.show_composer_drawer;
            if tab_button(
                ui,
                composer_open,
                "＋ タスク投入 (F2)",
                Color32::from_rgb(75, 195, 135),
            ) {
                state.focus_maximize = false;
                state.show_composer_drawer = !state.show_composer_drawer;
            }

            if pending_cnt > 0
                && tab_button(
                    ui,
                    true,
                    &format!("承認待ち {pending_cnt} 件"),
                    Color32::from_rgb(245, 190, 60),
                )
            {
                state.request_open_right_panel = true;
            }

            let (comp, pool) = match &view.swarm {
                Some(s) => (s.active_computing_workers, s.desired_pool),
                None => (0, view.max_workers),
            };
            metric_chip(
                ui,
                "稼働",
                &format!("{comp}/{pool}"),
                Color32::from_rgb(95, 195, 255),
            );

            let (seal_color, seal_label) = if view.config_seal_ok {
                (Color32::from_rgb(90, 210, 145), "Seal")
            } else {
                (Color32::from_rgb(245, 85, 85), "SEAL!")
            };
            status_pill(
                ui,
                seal_color,
                seal_label,
                &format!(
                    "{}\nConfig: {}\nWS: {}",
                    view.config_seal_msg,
                    view.config_path_display,
                    view.policy_summary.workspace_root
                ),
            );

            let (dot_color, status_short) = match view.ollama_online {
                Some(true) => (Color32::from_rgb(70, 215, 130), "Ollama"),
                Some(false) => (Color32::from_rgb(240, 90, 90), "Offline"),
                None => (Color32::from_rgb(175, 180, 190), "..."),
            };
            status_pill(ui, dot_color, status_short, &view.ollama_status);
        });
    });

    // 通知バナー（存在する場合のみ 1行で表示）
    if let Some((msg, is_err)) = &view.status_banner {
        ui.add_space(5.0);
        let (bg, border) = if *is_err {
            (
                Color32::from_rgba_unmultiplied(120, 30, 30, 225),
                Color32::from_rgb(235, 95, 95),
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(24, 82, 52, 225),
                Color32::from_rgb(85, 205, 135),
            )
        };
        egui::Frame::none()
            .fill(bg)
            .stroke(Stroke::new(1.0_f32, border))
            .rounding(egui::Rounding::same(6.0_f32))
            .inner_margin(egui::Margin::symmetric(10.0_f32, 5.0_f32))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(msg).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("閉じる").clicked() {
                            bridge.send(GuiAction::ClearBanner);
                        }
                    });
                });
            });
    }

    if state.focus_maximize {
        return;
    }

    // 折りたたみドロワー1: セッション・モデル・並列数設定（「設定」押下時のみ展開）
    if state.show_settings_drawer {
        ui.add_space(6.0);
        section_card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                aligned_label(ui, "Model:", Color32::from_rgb(185, 196, 214));
                ui.push_id("top_model_combo", |ui| {
                    egui::ComboBox::from_label("")
                        .selected_text(&state.draft_model)
                        .width(155.0)
                        .show_ui(ui, |ui| {
                            for m in &view.available_models {
                                ui.selectable_value(&mut state.draft_model, m.clone(), m);
                            }
                        });
                });

                aligned_label(ui, "Guard:", Color32::from_rgb(185, 196, 214));
                ui.push_id("top_guard_combo", |ui| {
                    egui::ComboBox::from_label("")
                        .selected_text(approval_mode_label(state.draft_approval_mode))
                        .width(165.0)
                        .show_ui(ui, |ui| {
                            for mode in [
                                ApprovalMode::AutoSafe,
                                ApprovalMode::PromptAll,
                                ApprovalMode::DenyShell,
                                ApprovalMode::AutoSafeNonInteractive,
                            ] {
                                ui.selectable_value(
                                    &mut state.draft_approval_mode,
                                    mode,
                                    approval_mode_label(mode),
                                );
                            }
                        });
                });

                ui.checkbox(&mut state.draft_dry_run, "Dry-Run");
                ui.separator();

                let min_w = view
                    .swarm
                    .as_ref()
                    .map(|s| s.min_workers)
                    .unwrap_or(1)
                    .max(1);
                let mut max_w = view.max_workers.max(min_w);
                aligned_label(ui, "最大並列:", Color32::from_rgb(185, 196, 214));
                if ui
                    .add_sized(
                        [110.0, 26.0],
                        egui::Slider::new(&mut max_w, min_w..=16).show_value(false),
                    )
                    .changed()
                {
                    bridge.send(GuiAction::SetMaxWorkers(max_w));
                }
                metric_chip(
                    ui,
                    "上限",
                    &format!("{max_w}"),
                    Color32::from_rgb(130, 205, 255),
                );

                if ui.button("疎通再確認").clicked() {
                    bridge.send(GuiAction::RefreshHealthAndModels);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("▲ 閉じる").clicked() {
                        state.show_settings_drawer = false;
                    }
                    let is_session_active = view.swarm.as_ref().is_some_and(|s| !s.finished);
                    if is_session_active && ui.button("停止・保存").clicked() {
                        bridge.send(GuiAction::StopSession);
                    }
                    let start_label = if is_session_active {
                        "設定反映して再起動"
                    } else {
                        "セッション開始"
                    };
                    if ui.button(RichText::new(start_label).strong()).clicked() {
                        bridge.send(GuiAction::StartOrRestartSession {
                            approval_mode: state.draft_approval_mode,
                            dry_run: state.draft_dry_run,
                            max_workers: view.max_workers,
                            model: state.draft_model.clone(),
                        });
                    }
                });
            });
        });
    }

    // 折りたたみドロワー2: タスク投入バー（「＋ タスク投入 (F2)」押下時のみ展開）
    if state.show_composer_drawer {
        ui.add_space(6.0);
        section_card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if tab_button(ui, !state.quick_mode, "自動ロール分割 (Goal)", accent) {
                    state.quick_mode = false;
                }
                if tab_button(ui, state.quick_mode, "単一ロール即時投入 (Quick)", accent) {
                    state.quick_mode = true;
                }

                if state.quick_mode {
                    ui.separator();
                    aligned_label(ui, "役割名:", Color32::from_rgb(185, 196, 214));
                    ui.add(
                        egui::TextEdit::singleline(&mut state.quick_role_input)
                            .desired_width(135.0)
                            .hint_text("例: PureCalc"),
                    );
                }

                ui.separator();
                ui.checkbox(&mut state.auto_collapse_composer, "投入後に自動で畳む");

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("▲ 畳む").clicked() {
                        state.show_composer_drawer = false;
                    }

                    let can_submit = !state.task_input.trim().is_empty()
                        && (!state.quick_mode || !state.quick_role_input.trim().is_empty());
                    let submit_clicked = ui
                        .add_enabled(
                            can_submit,
                            egui::Button::new(
                                RichText::new("＋ 並列キューへ投入 (Ctrl+Enter)").strong(),
                            ),
                        )
                        .clicked();
                    let ctrl_enter =
                        ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Enter));

                    if (submit_clicked || ctrl_enter) && can_submit {
                        submit_task_from_bar(state, bridge);
                    }

                    if ui.button("クリア").clicked() {
                        state.task_input.clear();
                    }
                });
            });

            ui.add_space(6.0);
            let hint = if state.quick_mode {
                "単一ロールへの具体的な指示を入力（例: 12, 18, 25, 30 の平均と標準偏差を eval_pure で計算して報告して）"
            } else {
                "エージェント稼働中でも新しいタスクを追加できます（自動で専門ロールを増減して並列実行）"
            };
            ui.add(
                egui::TextEdit::multiline(&mut state.task_input)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text(hint),
            );
        });
    }
}

fn submit_task_from_bar(state: &mut UiState, bridge: &GuiBridge) {
    let text = state.task_input.trim().to_string();
    if text.is_empty() {
        return;
    }
    if state.quick_mode {
        let role = state.quick_role_input.trim().to_string();
        if role.is_empty() {
            return;
        }
        bridge.send(GuiAction::AddQuickRole {
            role,
            instruction: text,
        });
    } else {
        bridge.send(GuiAction::AddGoal(text));
    }
    state.task_input.clear();
    if state.auto_collapse_composer {
        state.show_composer_drawer = false;
    }
    if state.center_tab != CenterTab::OutputStudio {
        state.center_tab = CenterTab::LiveStream;
    }
}

// ============================================================================
// 左ペイン：動的ロール＆サブタスク稼働ボード
// ============================================================================

pub fn render_left_roles_panel(ui: &mut egui::Ui, view: &BridgeView, state: &mut UiState) {
    egui::TopBottomPanel::bottom("left_utilization_chart")
        .resizable(false)
        .frame(egui::Frame::none())
        .show_inside(ui, |ui| {
            ui.add_space(4.0);
            section_card(ui, |ui| {
                let latest_pct = state
                    .utilization_history
                    .back()
                    .map(|v| (v * 100.0_f32).round() as usize)
                    .unwrap_or(0);
                ui.horizontal(|ui| {
                    aligned_label(ui, "Utilization", Color32::from_rgb(205, 215, 232));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        aligned_label(
                            ui,
                            &format!("{latest_pct}%"),
                            Color32::from_rgb(95, 195, 255),
                        );
                    });
                });
                ui.add_space(2.0);
                draw_sparkline(
                    ui,
                    &state.utilization_history,
                    0.0_f32,
                    1.0_f32,
                    58.0_f32,
                    Color32::from_rgb(80, 185, 255),
                    "100%",
                );
            });
            ui.add_space(4.0);
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::none())
        .show_inside(ui, |ui| {
            ui.add_space(4.0);

            let (total_cnt, active_cnt, done_cnt, fail_cnt, state_tag, tag_color) =
                match &view.swarm {
                    Some(snap) => {
                        let total = snap.subtasks.len();
                        let active = snap
                            .subtasks
                            .iter()
                            .filter(|s| {
                                matches!(
                                    s.status,
                                    SwarmSubtaskStatus::Running | SwarmSubtaskStatus::Queued
                                )
                            })
                            .count();
                        let done = snap
                            .subtasks
                            .iter()
                            .filter(|s| s.status == SwarmSubtaskStatus::Completed)
                            .count();
                        let fail = snap
                            .subtasks
                            .iter()
                            .filter(|s| s.status == SwarmSubtaskStatus::Failed)
                            .count();
                        let (t, c) = if snap.finished {
                            ("終了", Color32::from_rgb(165, 175, 190))
                        } else if snap.is_idle {
                            ("待機中", Color32::from_rgb(120, 215, 155))
                        } else {
                            ("稼働中", Color32::from_rgb(95, 190, 255))
                        };
                        (total, active, done, fail, t, c)
                    }
                    None => (0, 0, 0, 0, "未起動", Color32::from_rgb(155, 168, 186)),
                };

            ui.horizontal(|ui| {
                aligned_label(ui, "ロール一覧", Color32::WHITE);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    status_pill(ui, tag_color, state_tag, "現在の Swarm スケジューラ状態");
                });
            });

            ui.add_space(4.0);
            let filter_accent = Color32::from_rgb(70, 155, 245);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                if tab_button(
                    ui,
                    state.role_filter == RoleFilter::All,
                    &format!("全 ({total_cnt})"),
                    filter_accent,
                ) {
                    state.role_filter = RoleFilter::All;
                }
                if tab_button(
                    ui,
                    state.role_filter == RoleFilter::ActiveOrWaiting,
                    &format!("稼働 ({active_cnt})"),
                    filter_accent,
                ) {
                    state.role_filter = RoleFilter::ActiveOrWaiting;
                }
                if tab_button(
                    ui,
                    state.role_filter == RoleFilter::Completed,
                    &format!("完 ({done_cnt})"),
                    filter_accent,
                ) {
                    state.role_filter = RoleFilter::Completed;
                }
                if tab_button(
                    ui,
                    state.role_filter == RoleFilter::Failed,
                    &format!("失敗 ({fail_cnt})"),
                    filter_accent,
                ) {
                    state.role_filter = RoleFilter::Failed;
                }
            });

            if state.selected_subtask_id.is_some() {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.checkbox(&mut state.filter_logs_by_subtask, "選択のみ");
                    if ui.small_button("解除").clicked() {
                        state.selected_subtask_id = None;
                        state.filter_logs_by_subtask = false;
                    }
                });
            }

            ui.add_space(4.0);
            ui.separator();
            ui.add_space(4.0);

            let Some(snap) = &view.swarm else {
                section_card(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new("Swarm セッション待機中")
                            .strong()
                            .color(Color32::from_rgb(195, 208, 228)),
                    );
                    ui.add_space(4.0);
                    ui.label("右上の「＋ タスク投入 (F2)」から指示を送ると自動編成されます。");
                });
                return;
            };

            ui.push_id("left_roles_scroll", |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if snap.subtasks.is_empty() {
                            section_card(ui, |ui| {
                                ui.set_width(ui.available_width());
                                if snap.in_flight_planners > 0 {
                                    ui.label(
                                        RichText::new("コーディネーターがロール分割中...")
                                            .color(Color32::from_rgb(130, 195, 255))
                                            .strong(),
                                    );
                                } else {
                                    ui.label(
                                        RichText::new("ゴール投入待機中").color(Color32::GRAY),
                                    );
                                }
                            });
                            return;
                        }

                        for st in &snap.subtasks {
                            if !matches_role_filter(st, state.role_filter) {
                                continue;
                            }
                            render_subtask_card(ui, st, state);
                            ui.add_space(6.0);
                        }
                    });
            });
        });
}

fn matches_role_filter(st: &SwarmSubtaskView, filter: RoleFilter) -> bool {
    match filter {
        RoleFilter::All => true,
        RoleFilter::ActiveOrWaiting => matches!(
            st.status,
            SwarmSubtaskStatus::Running | SwarmSubtaskStatus::Queued
        ),
        RoleFilter::Completed => st.status == SwarmSubtaskStatus::Completed,
        RoleFilter::Failed => st.status == SwarmSubtaskStatus::Failed,
    }
}

fn render_subtask_card(ui: &mut egui::Ui, st: &SwarmSubtaskView, state: &mut UiState) {
    let is_selected = state.selected_subtask_id == Some(st.id);
    let (badge_text, border_color, bg_color) = subtask_visual_style(st, is_selected);

    egui::Frame::none()
        .fill(bg_color)
        .stroke(Stroke::new(
            if is_selected { 2.0_f32 } else { 1.0_f32 },
            border_color,
        ))
        .rounding(egui::Rounding::same(7.0_f32))
        .inner_margin(egui::Margin::symmetric(10.0_f32, 8.0_f32))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(
                        is_selected,
                        RichText::new(format!("T{}: {}", st.id, st.role))
                            .strong()
                            .monospace(),
                    )
                    .clicked()
                {
                    state.selected_subtask_id = Some(st.id);
                    if state.center_tab != CenterTab::OutputStudio {
                        state.center_tab = CenterTab::LiveStream;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    status_pill(ui, border_color, badge_text, st.status.as_str());
                });
            });

            ui.add_space(2.0);
            ui.label(RichText::new(&st.title).small());

            if st.status == SwarmSubtaskStatus::Running {
                let ratio =
                    (st.current_step as f32 / st.max_steps.max(1) as f32).clamp(0.0_f32, 1.0_f32);
                ui.add_space(4.0);
                ui.add(
                    egui::ProgressBar::new(ratio)
                        .text(format!(
                            "{}/{} {}",
                            st.current_step,
                            st.max_steps,
                            st.active_tool
                                .as_deref()
                                .map(|t| format!("({t})"))
                                .unwrap_or_default()
                        ))
                        .desired_width(f32::INFINITY),
                );
            }

            if let Some((app_id, target_desc)) = &st.waiting_approval {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("承認待 #{app_id}: {target_desc}"))
                            .small()
                            .color(Color32::from_rgb(255, 210, 90))
                            .strong(),
                    );
                    if ui.small_button("Diff →").clicked() {
                        state.selected_approval_id = Some(*app_id);
                        state.right_tab = RightTab::PendingQueue;
                        state.request_open_right_panel = true;
                    }
                });
            }
        });
}

fn subtask_visual_style(
    st: &SwarmSubtaskView,
    is_selected: bool,
) -> (&'static str, Color32, Color32) {
    let alpha = if is_selected { 78 } else { 42 };
    if st.waiting_approval.is_some() {
        return (
            "承認待",
            Color32::from_rgb(245, 195, 65),
            Color32::from_rgba_unmultiplied(120, 90, 20, alpha),
        );
    }
    match st.status {
        SwarmSubtaskStatus::Queued => (
            "待機",
            Color32::from_rgb(148, 164, 186),
            Color32::from_rgba_unmultiplied(55, 65, 82, alpha),
        ),
        SwarmSubtaskStatus::Running => (
            "稼働中",
            Color32::from_rgb(80, 178, 255),
            Color32::from_rgba_unmultiplied(25, 78, 136, alpha),
        ),
        SwarmSubtaskStatus::Completed => (
            "完了",
            Color32::from_rgb(82, 210, 135),
            Color32::from_rgba_unmultiplied(25, 96, 52, alpha),
        ),
        SwarmSubtaskStatus::Failed => (
            "失敗",
            Color32::from_rgb(238, 92, 92),
            Color32::from_rgba_unmultiplied(116, 30, 32, alpha),
        ),
    }
}

// ============================================================================
// 右ペイン：Tier-2 承認キュー＆色付き Unified Diff ビューア（幅広切替対応）
// ============================================================================

pub fn render_right_approvals_panel(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    ui.add_space(4.0);
    let pending_len = view.pending_approvals.len();
    let q_accent = if pending_len > 0 {
        Color32::from_rgb(245, 195, 65)
    } else {
        Color32::from_rgb(70, 155, 245)
    };

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if tab_button(
            ui,
            state.right_tab == RightTab::PendingQueue,
            &format!("承認キュー ({pending_len})"),
            q_accent,
        ) {
            state.right_tab = RightTab::PendingQueue;
        }
        if tab_button(
            ui,
            state.right_tab == RightTab::GuardrailEvents,
            &format!("通過ログ ({})", view.approval_events.len()),
            Color32::from_rgb(70, 155, 245),
        ) {
            state.right_tab = RightTab::GuardrailEvents;
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.toggle_value(&mut state.wide_right_panel, "幅広 Diff")
                .on_hover_text("Diff レビュー領域を 640px に広げて見やすくします");
        });
    });

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);

    match state.right_tab {
        RightTab::PendingQueue => render_pending_queue_tab(ui, view, state, bridge),
        RightTab::GuardrailEvents => render_guardrail_events_tab(ui, view),
    }
}

fn render_pending_queue_tab(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    if view.pending_approvals.is_empty() {
        section_card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("現在 Tier-2 の承認待ちはありません")
                    .strong()
                    .color(Color32::from_rgb(125, 220, 155)),
            );
            ui.add_space(6.0);
            ui.label("書き込みやコマンド実行で確認が必要になるとここに表示され、他ロールは止まらず並列稼働を続けます。");
        });
        return;
    }

    ui.horizontal(|ui| {
        if ui
            .button(
                RichText::new(format!("全 {} 件を一括承認", view.pending_approvals.len()))
                    .color(Color32::from_rgb(100, 230, 145))
                    .strong(),
            )
            .clicked()
        {
            bridge.send(GuiAction::ResolveAllApprovals { approve: true });
        }
        if ui
            .button(RichText::new("全件却下").color(Color32::from_rgb(245, 110, 110)))
            .clicked()
        {
            bridge.send(GuiAction::ResolveAllApprovals { approve: false });
        }
    });

    ui.add_space(4.0);

    ui.push_id("pending_cards_scroll", |ui| {
        ScrollArea::vertical()
            .max_height(145.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for req in &view.pending_approvals {
                    let is_sel = state.selected_approval_id == Some(req.id);
                    let border = if is_sel {
                        Color32::from_rgb(255, 210, 85)
                    } else {
                        Color32::from_rgb(110, 100, 65)
                    };
                    egui::Frame::none()
                        .fill(Color32::from_rgb(33, 36, 44))
                        .stroke(Stroke::new(if is_sel { 2.0_f32 } else { 1.0_f32 }, border))
                        .rounding(egui::Rounding::same(7.0_f32))
                        .inner_margin(egui::Margin::symmetric(10.0_f32, 6.0_f32))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_label(
                                        is_sel,
                                        RichText::new(format!("#{} [{}]", req.id, req.kind))
                                            .strong()
                                            .monospace(),
                                    )
                                    .clicked()
                                {
                                    state.selected_approval_id = Some(req.id);
                                }
                                ui.label(
                                    RichText::new(format!("{}s", req.elapsed_secs()))
                                        .small()
                                        .monospace()
                                        .color(Color32::from_rgb(240, 200, 100)),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .small_button(
                                                RichText::new("却下")
                                                    .color(Color32::from_rgb(245, 110, 110)),
                                            )
                                            .clicked()
                                        {
                                            bridge.send(GuiAction::ResolveApproval {
                                                id: req.id,
                                                approve: false,
                                            });
                                        }
                                        if ui
                                            .small_button(
                                                RichText::new("承認")
                                                    .color(Color32::from_rgb(100, 230, 145))
                                                    .strong(),
                                            )
                                            .clicked()
                                        {
                                            bridge.send(GuiAction::ResolveApproval {
                                                id: req.id,
                                                approve: true,
                                            });
                                        }
                                    },
                                );
                            });
                            ui.label(RichText::new(&req.target).small().monospace());
                        });
                    ui.add_space(4.0);
                }
            });
    });

    ui.add_space(4.0);

    let selected: Option<&PendingApprovalInfo> = state
        .selected_approval_id
        .and_then(|id| view.pending_approvals.iter().find(|p| p.id == id))
        .or_else(|| view.pending_approvals.first());

    if let Some(req) = selected {
        section_card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("#{} {} — {}", req.id, req.kind, req.target))
                        .strong()
                        .monospace()
                        .color(Color32::from_rgb(255, 215, 100)),
                );
            });
            ui.label(RichText::new(&req.reason).small().color(Color32::GRAY));

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .button(
                        RichText::new("承認して Tier-1 降格")
                            .strong()
                            .color(Color32::from_rgb(90, 235, 145)),
                    )
                    .clicked()
                {
                    bridge.send(GuiAction::ResolveApproval {
                        id: req.id,
                        approve: true,
                    });
                }
                if ui
                    .button(
                        RichText::new("却下してブロック")
                            .strong()
                            .color(Color32::from_rgb(245, 105, 105)),
                    )
                    .clicked()
                {
                    bridge.send(GuiAction::ResolveApproval {
                        id: req.id,
                        approve: false,
                    });
                }
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);

            ui.push_id("approval_diff_scroll", |ui| {
                ScrollArea::both()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if req.detail.trim().is_empty() {
                            ui.label(
                                RichText::new("(読み取り操作のため Diff プレビューはありません)")
                                    .color(Color32::GRAY),
                            );
                        } else {
                            render_colored_diff(ui, &req.detail);
                        }
                    });
            });
        });
    }
}

fn render_guardrail_events_tab(ui: &mut egui::Ui, view: &BridgeView) {
    section_card(ui, |ui| {
        ui.set_width(ui.available_width());
        if view.approval_events.is_empty() {
            ui.label(
                RichText::new("まだガードレール判定イベントはありません。").color(Color32::GRAY),
            );
            return;
        }
        ui.push_id("guardrail_events_scroll", |ui| {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Grid::new("guardrail_events_grid")
                        .striped(true)
                        .num_columns(4)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("時刻").strong());
                            ui.label(RichText::new("判定").strong());
                            ui.label(RichText::new("種別").strong());
                            ui.label(RichText::new("対象").strong());
                            ui.end_row();

                            for ev in &view.approval_events {
                                let (badge, color) = match ev.event_kind {
                                    ApprovalEventKind::Tier1DemotedAuto => {
                                        ("Tier-1降格", Color32::from_rgb(80, 215, 140))
                                    }
                                    ApprovalEventKind::QueuedForHuman => {
                                        ("Tier-2待機", Color32::from_rgb(245, 200, 80))
                                    }
                                    ApprovalEventKind::ApprovedByHuman => {
                                        ("承認→T1", Color32::from_rgb(110, 230, 160))
                                    }
                                    ApprovalEventKind::RejectedByHuman => {
                                        ("却下", Color32::from_rgb(240, 110, 110))
                                    }
                                    ApprovalEventKind::SkippedNonInteractive => {
                                        ("スキップ", Color32::from_rgb(230, 165, 95))
                                    }
                                    ApprovalEventKind::BlockedTier3 => {
                                        ("Tier-3遮断", Color32::from_rgb(255, 80, 80))
                                    }
                                };
                                ui.label(
                                    RichText::new(format_jst_hms(ev.ts_unix_secs))
                                        .monospace()
                                        .color(Color32::GRAY),
                                );
                                ui.label(RichText::new(badge).color(color).strong());
                                ui.label(RichText::new(&ev.action_kind).monospace());
                                ui.label(RichText::new(&ev.target).monospace())
                                    .on_hover_text(format!("{} | {}", ev.site_key, ev.note));
                                ui.end_row();
                            }
                        });
                });
        });
    });
}

// ============================================================================
// 中央ペイン（上部ヘッダーにタブを統合したためフル領域で各画面を描画）
// ============================================================================

pub fn render_center_panel(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    match state.center_tab {
        CenterTab::Dashboard => render_center_dashboard(ui, view, state, bridge),
        CenterTab::LiveStream => render_center_live_stream(ui, view, state, bridge),
        CenterTab::OutputStudio => {
            studio::render_output_studio_tab(ui, view, &mut state.studio, bridge)
        }
        CenterTab::RunHistory => render_center_run_history(ui, view, state, bridge),
        CenterTab::SecurityAndPolicy => render_center_security_and_policy(ui, view, state, bridge),
    }
}

/// タブ1: ダッシュボード
fn render_center_dashboard(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    ui.push_id("dashboard_main_scroll", |ui| {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.columns(4, |cols| {
                    let (st_text, st_sub, st_col) = match &view.swarm {
                        Some(s) if s.finished => (
                            "完了 / 保存済",
                            s.run_id.as_str(),
                            Color32::from_rgb(130, 215, 160),
                        ),
                        Some(s) if s.is_idle => (
                            "待機中 (Idle)",
                            s.run_id.as_str(),
                            Color32::from_rgb(120, 215, 155),
                        ),
                        Some(s) => (
                            "並列稼働中",
                            s.run_id.as_str(),
                            Color32::from_rgb(95, 195, 255),
                        ),
                        None => (
                            "Ready (未起動)",
                            "F2 またはプリセットで開始",
                            Color32::from_rgb(180, 195, 218),
                        ),
                    };
                    kpi_card(&mut cols[0], "セッション状態", st_text, st_sub, st_col);

                    let (act, max_w, sub_cnt) = match &view.swarm {
                        Some(s) => (
                            s.active_computing_workers,
                            s.max_workers,
                            s.subtasks.len(),
                        ),
                        None => (0, view.max_workers, 0),
                    };
                    kpi_card(
                        &mut cols[1],
                        "並列ロール稼働枠",
                        &format!("{act} / {max_w} Roles"),
                        &format!("累計サブタスク: {sub_cnt} 件"),
                        Color32::from_rgb(95, 195, 255),
                    );

                    let pend = view.pending_approvals.len();
                    let pend_col = if pend > 0 {
                        Color32::from_rgb(250, 200, 75)
                    } else {
                        Color32::from_rgb(110, 215, 150)
                    };
                    kpi_card(
                        &mut cols[2],
                        "Tier-2 承認キュー",
                        &format!("{pend} 件待機"),
                        "他ロールはノンブロッキング継続",
                        pend_col,
                    );

                    kpi_card(
                        &mut cols[3],
                        "Tier-1 降格 / SQLite 履歴",
                        &format!(
                            "{} 件 / {} Runs",
                            view.tier1_grants.len(),
                            view.history_entries.len()
                        ),
                        &format!("WS: {}", view.policy_summary.workspace_root),
                        Color32::from_rgb(155, 215, 180),
                    );
                });

                ui.add_space(10.0);
                render_telemetry_bar_panel(ui, view.swarm.as_ref(), view, state);
                ui.add_space(10.0);

                if let Some(snap) = &view.swarm {
                    section_card(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            aligned_label(
                                ui,
                                &format!(
                                    "現在のロール編成 & サブタスク進捗表 ({} 件 | Run: {})",
                                    snap.subtasks.len(),
                                    snap.run_id
                                ),
                                Color32::WHITE,
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("AI 出力スタジオ →").clicked() {
                                        state.center_tab = CenterTab::OutputStudio;
                                    }
                                    if ui.button("ライブログ →").clicked() {
                                        state.center_tab = CenterTab::LiveStream;
                                    }
                                },
                            );
                        });

                        ui.add_space(4.0);
                        ui.separator();
                        ui.add_space(6.0);

                        if snap.subtasks.is_empty() {
                            let msg = if snap.in_flight_planners > 0 {
                                "コーディネーターがゴールを専門ロールへ細分化しています..."
                            } else {
                                "現在サブタスクはありません。右上の「＋ タスク投入 (F2)」から新しいゴールを追加できます。"
                            };
                            ui.label(RichText::new(msg).color(Color32::from_rgb(160, 185, 215)));
                        } else {
                            egui::Grid::new("dashboard_subtasks_table")
                                .striped(true)
                                .num_columns(6)
                                .spacing([16.0, 7.0])
                                .show(ui, |ui| {
                                    ui.label(RichText::new("ID").strong());
                                    ui.label(RichText::new("専門ロール").strong());
                                    ui.label(RichText::new("状態").strong());
                                    ui.label(RichText::new("ステップ").strong());
                                    ui.label(RichText::new("サブタスク概要").strong());
                                    ui.label(RichText::new("操作").strong());
                                    ui.end_row();

                                    for st in &snap.subtasks {
                                        let (badge, col, _) = subtask_visual_style(st, false);
                                        ui.label(
                                            RichText::new(format!("T{} (G#{})", st.id, st.goal_id))
                                                .monospace()
                                                .strong(),
                                        );
                                        ui.label(RichText::new(&st.role).strong());
                                        ui.label(RichText::new(badge).color(col).strong());
                                        ui.label(
                                            RichText::new(format!(
                                                "{}/{}",
                                                st.current_step, st.max_steps
                                            ))
                                            .monospace(),
                                        );
                                        let title_prev: String =
                                            st.title.chars().take(52).collect();
                                        ui.label(title_prev).on_hover_text(&st.instruction);
                                        if ui.small_button("ログ詳細").clicked() {
                                            state.selected_subtask_id = Some(st.id);
                                            state.filter_logs_by_subtask = true;
                                            state.center_tab = CenterTab::LiveStream;
                                        }
                                        ui.end_row();
                                    }
                                });
                        }
                    });
                    ui.add_space(10.0);
                }

                render_quickstart_and_recent_table(ui, view, state, bridge);
                ui.add_space(6.0);
            });
    });
}

/// タブ2: ライブログ（フルハイト表示）
fn render_center_live_stream(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    let Some(snap) = &view.swarm else {
        section_card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("まだアクティブな Swarm セッションがありません")
                    .strong()
                    .color(Color32::from_rgb(195, 208, 228)),
            );
            ui.add_space(6.0);
            ui.label(
                "右上の「＋ タスク投入 (F2)」から指示を投入すると、各専門ロールの思考・ツール呼び出し・結果がここにリアルタイム配信されます。",
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("＋ タスク投入欄を開く (F2)").clicked() {
                    state.show_composer_drawer = true;
                }
                if ui.button("セッション開始").clicked() {
                    bridge.send(GuiAction::StartOrRestartSession {
                        approval_mode: state.draft_approval_mode,
                        dry_run: state.draft_dry_run,
                        max_workers: view.max_workers,
                        model: state.draft_model.clone(),
                    });
                }
            });
        });
        return;
    };

    if let Some(sel_id) = state.selected_subtask_id {
        if let Some(st) = snap.subtasks.iter().find(|s| s.id == sel_id) {
            render_selected_subtask_inspector(ui, st, state);
            ui.add_space(6.0);
        }
    }

    section_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            aligned_label(
                ui,
                &format!(
                    "ライブログ ({} 件 | rev={})",
                    snap.recent_logs.len(),
                    snap.revision
                ),
                Color32::WHITE,
            );
            ui.separator();

            aligned_label(ui, "ロール:", Color32::from_rgb(180, 192, 210));
            let current_role_label = match state.selected_subtask_id {
                Some(id) if state.filter_logs_by_subtask => snap
                    .subtasks
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| format!("T{}: {}", s.id, s.role))
                    .unwrap_or_else(|| format!("T{id}")),
                _ => "全ロール表示".to_string(),
            };
            ui.push_id("live_role_filter_combo", |ui| {
                egui::ComboBox::from_label("")
                    .selected_text(current_role_label)
                    .width(160.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(!state.filter_logs_by_subtask, "全ロール表示")
                            .clicked()
                        {
                            state.filter_logs_by_subtask = false;
                        }
                        for st in &snap.subtasks {
                            let is_cur = state.filter_logs_by_subtask
                                && state.selected_subtask_id == Some(st.id);
                            if ui
                                .selectable_label(is_cur, format!("T{}: {}", st.id, st.role))
                                .clicked()
                            {
                                state.selected_subtask_id = Some(st.id);
                                state.filter_logs_by_subtask = true;
                            }
                        }
                    });
            });

            ui.separator();
            aligned_label(ui, "検索:", Color32::from_rgb(180, 192, 210));
            ui.add(
                egui::TextEdit::singleline(&mut state.log_text_filter)
                    .desired_width(200.0)
                    .hint_text("ロール名・ツール名・本文..."),
            );
            if !state.log_text_filter.is_empty() && ui.small_button("クリア").clicked() {
                state.log_text_filter.clear();
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("＋ 追加投入 (F2)").clicked() {
                    state.show_composer_drawer = !state.show_composer_drawer;
                }
                ui.checkbox(&mut state.auto_scroll_logs, "末尾追従");
            });
        });

        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);

        let q_low = state.log_text_filter.trim().to_ascii_lowercase();

        ui.push_id("center_live_logs_scroll", |ui| {
            ScrollArea::vertical()
                .stick_to_bottom(state.auto_scroll_logs)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if snap.recent_logs.is_empty() {
                        ui.label(RichText::new("ログ出力を待機しています...").color(Color32::GRAY));
                        return;
                    }

                    egui::Grid::new("live_logs_grid")
                        .striped(true)
                        .num_columns(4)
                        .spacing([14.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("時刻").strong());
                            ui.label(RichText::new("担当ロール").strong());
                            ui.label(RichText::new("種別").strong());
                            ui.label(RichText::new("メッセージ").strong());
                            ui.end_row();

                            for entry in &snap.recent_logs {
                                if state.filter_logs_by_subtask
                                    && state.selected_subtask_id.is_some()
                                    && entry.subtask_id != state.selected_subtask_id
                                {
                                    continue;
                                }
                                if !q_low.is_empty()
                                    && !entry.role.to_ascii_lowercase().contains(&q_low)
                                    && !entry.kind.to_ascii_lowercase().contains(&q_low)
                                    && !entry.message.to_ascii_lowercase().contains(&q_low)
                                {
                                    continue;
                                }

                                let (kind_label, kind_color) = match entry.kind.as_str() {
                                    "coordinator" => ("分割編成", Color32::from_rgb(195, 160, 255)),
                                    "tool_call" => ("ツール呼出", Color32::from_rgb(110, 198, 255)),
                                    "tool_output" => {
                                        ("ツール結果", Color32::from_rgb(120, 225, 158))
                                    }
                                    "assistant" => ("思考/応答", Color32::from_rgb(232, 236, 244)),
                                    "error" => ("エラー", Color32::from_rgb(250, 98, 98)),
                                    _ => ("システム", Color32::from_rgb(175, 186, 202)),
                                };

                                ui.label(
                                    RichText::new(format_jst_hms(entry.ts_unix_secs))
                                        .monospace()
                                        .color(Color32::GRAY),
                                );

                                if let Some(sid) = entry.subtask_id {
                                    let is_sel = state.selected_subtask_id == Some(sid);
                                    if ui
                                        .selectable_label(
                                            is_sel,
                                            RichText::new(format!("T{sid}: {}", entry.role))
                                                .monospace()
                                                .strong()
                                                .color(kind_color),
                                        )
                                        .clicked()
                                    {
                                        state.selected_subtask_id = Some(sid);
                                    }
                                } else {
                                    ui.label(
                                        RichText::new(&entry.role)
                                            .monospace()
                                            .strong()
                                            .color(kind_color),
                                    );
                                }

                                ui.label(
                                    RichText::new(kind_label).small().strong().color(kind_color),
                                );
                                ui.label(
                                    RichText::new(&entry.message).monospace().color(kind_color),
                                );
                                ui.end_row();
                            }
                        });
                });
        });
    });
}

fn render_quickstart_and_recent_table(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    section_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            aligned_label(
                ui,
                "クイック起動プリセット:",
                Color32::from_rgb(200, 212, 230),
            );
            if ui
                .button("純粋計算テスト (無条件 Tier-1)")
                .on_hover_text("承認待ちなしで即完了する統計計算タスクを入力ドロワーへセットします")
                .clicked()
            {
                state.quick_mode = true;
                state.quick_role_input = "PureCalc".to_string();
                state.task_input =
                    "12, 18, 25, 30, 42 の平均・分散・標準偏差を eval_pure で計算して日本語で簡潔に報告して"
                        .to_string();
                state.show_composer_drawer = true;
            }
            if ui
                .button("並列ロール編成 & Rustテスト作成")
                .on_hover_text("複数ロールへの自動分割と Tier-2 Diff 承認を試すタスクを入力ドロワーへセットします")
                .clicked()
            {
                state.quick_mode = false;
                state.task_input =
                    "examples/demo_calc に四則演算ライブラリと単体テストを作成し、cargo test --manifest-path examples/demo_calc/Cargo.toml で検証して"
                        .to_string();
                state.show_composer_drawer = true;
            }
            if ui
                .button(
                    RichText::new("AI 出力スタジオを開く →")
                        .color(Color32::from_rgb(215, 175, 255)),
                )
                .clicked()
            {
                state.center_tab = CenterTab::OutputStudio;
            }
        });

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            aligned_label(
                ui,
                &format!("直近の実行履歴サマリー ({} 件)", view.history_entries.len()),
                Color32::WHITE,
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("全履歴・Rollback 画面へ →").clicked() {
                    state.center_tab = CenterTab::RunHistory;
                }
            });
        });

        ui.add_space(4.0);

        if view.history_entries.is_empty() {
            ui.label(
                RichText::new("まだ実行履歴はありません。右上の「＋ タスク投入 (F2)」またはプリセットから開始できます。")
                    .color(Color32::GRAY),
            );
            return;
        }

        egui::Grid::new("dashboard_recent_runs_table")
            .striped(true)
            .num_columns(5)
            .spacing([16.0, 7.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Run ID").strong());
                ui.label(RichText::new("状態").strong());
                ui.label(RichText::new("Turns / 提案適用").strong());
                ui.label(RichText::new("タスク概要").strong());
                ui.label(RichText::new("詳細").strong());
                ui.end_row();

                for entry in view.history_entries.iter().take(8) {
                    let st_color = match entry.status.as_str() {
                        "completed" => Color32::from_rgb(95, 215, 140),
                        "failed" => Color32::from_rgb(240, 95, 95),
                        "running" => Color32::from_rgb(95, 180, 255),
                        _ => Color32::GRAY,
                    };
                    ui.label(RichText::new(&entry.id).monospace().strong());
                    ui.label(RichText::new(&entry.status).color(st_color).monospace());
                    ui.label(
                        RichText::new(format!(
                            "{} turns | {}/{}",
                            entry.turn_count, entry.proposal_applied, entry.proposal_total
                        ))
                        .monospace(),
                    );
                    let task_prev: String =
                        entry.task.replace('\n', " ").chars().take(54).collect();
                    ui.label(task_prev).on_hover_text(&entry.task);
                    if ui.small_button("Diff / ログ").clicked() {
                        bridge.send(GuiAction::InspectRun(entry.id.clone()));
                        state.center_tab = CenterTab::RunHistory;
                    }
                    ui.end_row();
                }
            });
    });
}

fn render_telemetry_bar_panel(
    ui: &mut egui::Ui,
    snap: Option<&SwarmSnapshot>,
    view: &BridgeView,
    state: &UiState,
) {
    let (total_raw, running, waiting, queued, completed, failed, max_scale) = match snap {
        Some(s) => {
            let run_c = s
                .subtasks
                .iter()
                .filter(|x| x.status == SwarmSubtaskStatus::Running && x.waiting_approval.is_none())
                .count();
            let wait_c = s
                .subtasks
                .iter()
                .filter(|x| x.waiting_approval.is_some())
                .count();
            let q_c = s
                .subtasks
                .iter()
                .filter(|x| x.status == SwarmSubtaskStatus::Queued)
                .count();
            let done_c = s
                .subtasks
                .iter()
                .filter(|x| x.status == SwarmSubtaskStatus::Completed)
                .count();
            let fail_c = s
                .subtasks
                .iter()
                .filter(|x| x.status == SwarmSubtaskStatus::Failed)
                .count();
            let scale = s.max_workers.max(view.pending_approvals.len()).max(1) as f32;
            (s.subtasks.len(), run_c, wait_c, q_c, done_c, fail_c, scale)
        }
        None => (0, 0, 0, 0, 0, 0, view.max_workers.max(1) as f32),
    };

    let denom = total_raw.max(1) as f32;

    section_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.columns(2, |cols| {
            cols[0]
                .label(RichText::new(format!("サブタスク状態分布 (合計 {total_raw} 件)")).strong());
            cols[0].add_space(6.0);
            draw_horizontal_bar(
                &mut cols[0],
                "並列稼働",
                running as f32 / denom,
                running,
                Color32::from_rgb(80, 180, 255),
            );
            draw_horizontal_bar(
                &mut cols[0],
                "承認待機",
                waiting as f32 / denom,
                waiting,
                Color32::from_rgb(245, 195, 65),
            );
            draw_horizontal_bar(
                &mut cols[0],
                "待機キュー",
                queued as f32 / denom,
                queued,
                Color32::from_rgb(145, 160, 182),
            );
            draw_horizontal_bar(
                &mut cols[0],
                "完了",
                completed as f32 / denom,
                completed,
                Color32::from_rgb(82, 210, 135),
            );
            draw_horizontal_bar(
                &mut cols[0],
                "失敗/却下",
                failed as f32 / denom,
                failed,
                Color32::from_rgb(238, 92, 92),
            );

            cols[1].label(RichText::new("並列ワーカースロット & 承認待機推移").strong());
            cols[1].add_space(4.0);
            let max_label = format!("max {}", max_scale as usize);
            cols[1].label(
                RichText::new("計算稼働ロール数")
                    .small()
                    .color(Color32::from_rgb(115, 198, 255)),
            );
            draw_sparkline(
                &mut cols[1],
                &state.active_worker_history,
                0.0_f32,
                max_scale,
                38.0_f32,
                Color32::from_rgb(80, 185, 255),
                &max_label,
            );
            cols[1].add_space(4.0);
            cols[1].label(
                RichText::new("Tier-2 承認待機数")
                    .small()
                    .color(Color32::from_rgb(245, 198, 75)),
            );
            draw_sparkline(
                &mut cols[1],
                &state.waiting_approval_history,
                0.0_f32,
                max_scale,
                38.0_f32,
                Color32::from_rgb(245, 195, 65),
                &max_label,
            );
        });
    });
}

fn draw_horizontal_bar(ui: &mut egui::Ui, label: &str, ratio: f32, count: usize, color: Color32) {
    let row_h = 21.0_f32;
    let total_w = ui.available_width().max(180.0_f32);
    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, row_h), egui::Sense::hover());
    if !ui.is_rect_visible(row_rect) {
        return;
    }

    let painter = ui.painter();
    let label_w = 78.0_f32;
    let count_w = 56.0_f32;
    let bar_w = (total_w - label_w - count_w - 12.0_f32).max(40.0_f32);

    let font_label = egui::TextStyle::Small.resolve(ui.style());
    let g_label = painter.layout_no_wrap(
        label.to_string(),
        font_label,
        Color32::from_rgb(195, 206, 222),
    );
    painter.galley(
        Pos2::new(
            row_rect.min.x,
            row_rect.center().y - g_label.size().y * 0.5_f32,
        ),
        g_label,
        Color32::from_rgb(195, 206, 222),
    );

    let bar_rect = Rect::from_min_size(
        Pos2::new(row_rect.min.x + label_w, row_rect.center().y - 6.0_f32),
        Vec2::new(bar_w, 12.0_f32),
    );
    let rounding = egui::Rounding::same(4.0_f32);
    painter.rect_filled(bar_rect, rounding, Color32::from_rgb(18, 22, 29));
    painter.rect_stroke(
        bar_rect,
        rounding,
        Stroke::new(1.0_f32, Color32::from_rgb(48, 58, 74)),
    );

    let clamped = ratio.clamp(0.0_f32, 1.0_f32);
    let fill_w = bar_rect.width() * clamped;
    if fill_w > 1.0_f32 {
        let fill_rect = Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_rect.height()));
        painter.rect_filled(fill_rect, rounding, color);
    }

    let font_val = egui::TextStyle::Monospace.resolve(ui.style());
    let pct = (clamped * 100.0_f32).round() as usize;
    let g_val = painter.layout_no_wrap(
        format!("{count:>2} ({pct:>3}%)"),
        font_val,
        Color32::from_rgb(210, 220, 235),
    );
    painter.galley(
        Pos2::new(
            bar_rect.max.x + 8.0_f32,
            row_rect.center().y - g_val.size().y * 0.5_f32,
        ),
        g_val,
        Color32::from_rgb(210, 220, 235),
    );
}

fn draw_sparkline(
    ui: &mut egui::Ui,
    samples: &VecDeque<f32>,
    min_val: f32,
    max_val: f32,
    height: f32,
    color: Color32,
    top_axis_label: &str,
) {
    let desired = Vec2::new(ui.available_width().max(80.0_f32), height);
    let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let rounding = egui::Rounding::same(6.0_f32);
    let painter = ui.painter();
    painter.rect_filled(rect, rounding, Color32::from_rgb(16, 20, 26));
    painter.rect_stroke(
        rect,
        rounding,
        Stroke::new(1.0_f32, Color32::from_rgb(56, 68, 86)),
    );

    let inner = rect.shrink2(Vec2::new(8.0_f32, 6.0_f32));
    let grid_stroke = Stroke::new(1.0_f32, Color32::from_rgb(32, 40, 52));
    for frac in [0.0_f32, 0.5_f32, 1.0_f32] {
        let y = inner.min.y + inner.height() * frac;
        painter.line_segment(
            [Pos2::new(inner.min.x, y), Pos2::new(inner.max.x, y)],
            grid_stroke,
        );
    }

    let axis_font = egui::TextStyle::Small.resolve(ui.style());
    let g_top = painter.layout_no_wrap(
        top_axis_label.to_string(),
        axis_font,
        Color32::from_rgb(120, 134, 155),
    );
    painter.galley(
        Pos2::new(inner.max.x - g_top.size().x, inner.min.y),
        g_top,
        Color32::from_rgb(120, 134, 155),
    );

    if samples.len() < 2 {
        return;
    }

    let span = (max_val - min_val).max(f32::EPSILON);
    let n = samples.len() - 1;
    let fill_stroke = Stroke::new(
        2.0_f32,
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 48),
    );

    let mut points: Vec<Pos2> = Vec::with_capacity(samples.len());
    for (i, v) in samples.iter().enumerate() {
        let x = inner.min.x + (i as f32 / n as f32) * inner.width();
        let norm = ((v - min_val) / span).clamp(0.0_f32, 1.0_f32);
        let y = inner.max.y - norm * inner.height();
        let pt = Pos2::new(x, y);
        if norm > 0.01_f32 {
            painter.line_segment([Pos2::new(x, inner.max.y), pt], fill_stroke);
        }
        points.push(pt);
    }

    painter.add(egui::Shape::line(points, Stroke::new(2.0_f32, color)));
}

fn render_selected_subtask_inspector(
    ui: &mut egui::Ui,
    st: &SwarmSubtaskView,
    state: &mut UiState,
) {
    section_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "選択中ロール詳細: [T{} | G#{}] {} — {} ({})",
                    st.id,
                    st.goal_id,
                    st.role,
                    st.title,
                    st.status.as_str()
                ))
                .strong()
                .color(Color32::from_rgb(140, 205, 255)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("閉じる").clicked() {
                    state.selected_subtask_id = None;
                    state.filter_logs_by_subtask = false;
                }
            });
        });

        ui.push_id("subtask_inspector_scroll", |ui| {
            ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
                ui.label(RichText::new(&st.instruction).small().monospace());
                if !st.summary.trim().is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("結果: {}", st.summary))
                            .small()
                            .color(Color32::from_rgb(155, 228, 175)),
                    );
                }
            });
        });
    });
}

// ============================================================================
// タブ4: SQLite 履歴 & Rollback（左右マスター・ディテール分割でフルハイト Diff 表示）
// ============================================================================

fn render_center_run_history(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    // 左カラム: 検索・フィルタ・Run ID リスト
    egui::SidePanel::left("history_master_list_panel")
        .resizable(true)
        .default_width(350.0)
        .min_width(260.0)
        .max_width(540.0)
        .frame(egui::Frame::none())
        .show_inside(ui, |ui| {
            section_card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 68.0_f32).max(100.0_f32);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut state.history_search)
                            .desired_width(w)
                            .hint_text("タスク・パス・コマンド検索..."),
                    );
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("検索").clicked() || enter {
                        bridge.send(GuiAction::RefreshHistory {
                            search_query: state.history_search.clone(),
                            status_filter: state.history_status_filter.clone(),
                        });
                    }
                });

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("状態:").small());
                    ui.push_id("hist_status_combo", |ui| {
                        egui::ComboBox::from_label("")
                            .selected_text(&state.history_status_filter)
                            .width(115.0)
                            .show_ui(ui, |ui| {
                                for st in ["all", "completed", "failed", "running", "legacy"] {
                                    if ui
                                        .selectable_value(
                                            &mut state.history_status_filter,
                                            st.to_string(),
                                            st,
                                        )
                                        .clicked()
                                    {
                                        bridge.send(GuiAction::RefreshHistory {
                                            search_query: state.history_search.clone(),
                                            status_filter: state.history_status_filter.clone(),
                                        });
                                    }
                                }
                            });
                    });
                });

                if !view.db_stats_line.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(&view.db_stats_line)
                            .small()
                            .color(Color32::from_rgb(145, 190, 235)),
                    );
                }

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                ui.push_id("history_list_scroll", |ui| {
                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if view.history_entries.is_empty() {
                                ui.label(
                                    RichText::new("一致する実行ログはありません。")
                                        .color(Color32::GRAY),
                                );
                                return;
                            }
                            for entry in &view.history_entries {
                                let is_sel =
                                    view.selected_run_id.as_deref() == Some(entry.id.as_str());
                                let st_color = match entry.status.as_str() {
                                    "completed" => Color32::from_rgb(95, 215, 140),
                                    "failed" => Color32::from_rgb(240, 95, 95),
                                    "running" => Color32::from_rgb(95, 180, 255),
                                    _ => Color32::GRAY,
                                };
                                let bg = if is_sel {
                                    Color32::from_rgb(38, 56, 84)
                                } else {
                                    Color32::from_rgb(32, 38, 49)
                                };
                                let border = if is_sel {
                                    Stroke::new(1.5_f32, Color32::from_rgb(95, 175, 255))
                                } else {
                                    Stroke::new(1.0_f32, Color32::from_rgb(54, 66, 84))
                                };

                                let resp = egui::Frame::none()
                                    .fill(bg)
                                    .stroke(border)
                                    .rounding(egui::Rounding::same(6.0_f32))
                                    .inner_margin(egui::Margin::symmetric(10.0_f32, 7.0_f32))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(&entry.id).monospace().strong());
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(&entry.status)
                                                            .small()
                                                            .monospace()
                                                            .color(st_color),
                                                    );
                                                },
                                            );
                                        });
                                        let task_prev: String = entry
                                            .task
                                            .replace('\n', " ")
                                            .chars()
                                            .take(42)
                                            .collect();
                                        ui.label(
                                            RichText::new(task_prev)
                                                .small()
                                                .color(Color32::from_rgb(190, 202, 220)),
                                        );
                                        ui.label(
                                            RichText::new(format!(
                                                "turns={} | proposals={}/{}",
                                                entry.turn_count,
                                                entry.proposal_applied,
                                                entry.proposal_total
                                            ))
                                            .small()
                                            .monospace()
                                            .color(Color32::GRAY),
                                        );
                                    })
                                    .response
                                    .interact(egui::Sense::click());

                                if resp.clicked() {
                                    state.confirm_rollback_id = None;
                                    bridge.send(GuiAction::InspectRun(entry.id.clone()));
                                }
                                ui.add_space(5.0);
                            }
                        });
                });
            });
        });

    // 右メイン領域: フルハイト Unified Diff / Markdown ログ & Rollback
    egui::CentralPanel::default()
        .frame(egui::Frame::none())
        .show_inside(ui, |ui| {
            section_card(ui, |ui| {
                ui.set_width(ui.available_width());
                let Some(sel_id) = &view.selected_run_id else {
                    ui.set_min_height(ui.available_height().max(240.0));
                    ui.label(
                        RichText::new(
                            "左の一覧から Run ID をクリックすると、ここにフルハイトで Unified Diff・実行ログ・Rollback 操作を表示します。",
                        )
                        .color(Color32::GRAY),
                    );
                    return;
                };

                let accent = Color32::from_rgb(70, 155, 245);
                ui.horizontal_wrapped(|ui| {
                    aligned_label(ui, &format!("Run: {sel_id}"), Color32::WHITE);
                    ui.separator();
                    if tab_button(
                        ui,
                        state.history_detail_tab == HistoryDetailTab::UnifiedDiff,
                        "Unified Diff / 提案",
                        accent,
                    ) {
                        state.history_detail_tab = HistoryDetailTab::UnifiedDiff;
                    }
                    if tab_button(
                        ui,
                        state.history_detail_tab == HistoryDetailTab::MarkdownLog,
                        "Markdown 実行ログ",
                        accent,
                    ) {
                        state.history_detail_tab = HistoryDetailTab::MarkdownLog;
                    }
                    if ui
                        .button("スタジオで図解抽出 →")
                        .on_hover_text("このログ内の Mermaid ツリーや SVG イラストを AI 出力スタジオで描画します")
                        .clicked()
                    {
                        state.center_tab = CenterTab::OutputStudio;
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if state.confirm_rollback_id.as_deref() == Some(sel_id.as_str()) {
                            if ui.button("キャンセル").clicked() {
                                state.confirm_rollback_id = None;
                            }
                            if ui
                                .button(
                                    RichText::new("復元を実行")
                                        .color(Color32::from_rgb(250, 110, 110))
                                        .strong(),
                                )
                                .clicked()
                            {
                                bridge.send(GuiAction::RollbackRun {
                                    run_id: sel_id.clone(),
                                    force: state.rollback_force,
                                });
                                state.confirm_rollback_id = None;
                            }
                            aligned_label(ui, "復元しますか？", Color32::from_rgb(255, 200, 90));
                        } else if ui.button("Rollback").clicked() {
                            state.confirm_rollback_id = Some(sel_id.clone());
                        }
                        ui.checkbox(&mut state.rollback_force, "force");
                    });
                });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                ui.push_id("history_detail_scroll", |ui| {
                    ScrollArea::both()
                        .auto_shrink([false, false])
                        .show(ui, |ui| match state.history_detail_tab {
                            HistoryDetailTab::UnifiedDiff => {
                                render_colored_diff(ui, &view.selected_run_diff);
                            }
                            HistoryDetailTab::MarkdownLog => {
                                ui.label(RichText::new(&view.selected_run_markdown).monospace());
                            }
                        });
                });
            });
        });
}

// ============================================================================
// タブ5: ガードレール & 権限（Tier-1 降格キャッシュ + 2層ロック & ティア事前検証を統合）
// ============================================================================

fn render_center_security_and_policy(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    let accent = Color32::from_rgb(70, 155, 245);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if tab_button(
            ui,
            state.security_sub_tab == SecuritySubTab::Tier1Grants,
            &format!("Tier-1 降格キャッシュ管理 ({} 件)", view.tier1_grants.len()),
            accent,
        ) {
            state.security_sub_tab = SecuritySubTab::Tier1Grants;
        }
        if tab_button(
            ui,
            state.security_sub_tab == SecuritySubTab::PolicyInspector,
            "2層不変ロック & 3段階ティア事前検証",
            accent,
        ) {
            state.security_sub_tab = SecuritySubTab::PolicyInspector;
        }
    });

    ui.add_space(6.0);

    match state.security_sub_tab {
        SecuritySubTab::Tier1Grants => render_center_tier1_grants(ui, view, state, bridge),
        SecuritySubTab::PolicyInspector => render_center_policy_inspector(ui, view, state, bridge),
    }
}

fn render_center_tier1_grants(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    section_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            aligned_label(ui, "フィルタ:", Color32::from_rgb(185, 196, 214));
            ui.add(
                egui::TextEdit::singleline(&mut state.grant_filter)
                    .desired_width(260.0)
                    .hint_text("箇所ID・ファイル名・コマンド..."),
            );
            if !state.grant_filter.is_empty() && ui.small_button("クリア").clicked() {
                state.grant_filter.clear();
            }

            ui.separator();
            ui.label(
                RichText::new(format!("承認DB: {}", view.grant_db_path))
                    .small()
                    .monospace()
                    .color(Color32::from_rgb(150, 205, 250)),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("再読込").clicked() {
                    bridge.send(GuiAction::RefreshTier1Grants);
                }
            });
        });

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);

        let q_low = state.grant_filter.trim().to_ascii_lowercase();

        ui.push_id("tier1_grants_scroll", |ui| {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if view.tier1_grants.is_empty() {
                        ui.label(
                            RichText::new("現在 Tier-1 に降格登録されている箇所はありません。")
                                .color(Color32::GRAY),
                        );
                        return;
                    }

                    egui::Grid::new("tier1_grants_table")
                        .striped(true)
                        .num_columns(4)
                        .spacing([16.0, 8.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("概要").strong());
                            ui.label(RichText::new("登録日時 (JST)").strong());
                            ui.label(RichText::new("Code / Input SHA-256").strong());
                            ui.label(RichText::new("操作").strong());
                            ui.end_row();

                            for g in &view.tier1_grants {
                                if !q_low.is_empty()
                                    && !g.scoped_site_id.to_ascii_lowercase().contains(&q_low)
                                    && !g.summary.to_ascii_lowercase().contains(&q_low)
                                {
                                    continue;
                                }
                                ui.label(
                                    RichText::new(&g.summary)
                                        .monospace()
                                        .color(Color32::from_rgb(115, 225, 155)),
                                )
                                .on_hover_text(&g.scoped_site_id);
                                ui.label(
                                    RichText::new(format_jst_datetime(g.approved_at_unix_secs))
                                        .monospace(),
                                );
                                let c_short: String = g.code_sha256.chars().take(10).collect();
                                let i_short: String = g.input_sha256.chars().take(10).collect();
                                ui.label(
                                    RichText::new(format!("{c_short} / {i_short}"))
                                        .monospace()
                                        .color(Color32::GRAY),
                                )
                                .on_hover_text(format!(
                                    "code : {}\ninput: {}",
                                    g.code_sha256, g.input_sha256
                                ));
                                if ui
                                    .small_button(
                                        RichText::new("Tier-2へ戻す")
                                            .color(Color32::from_rgb(245, 130, 110)),
                                    )
                                    .clicked()
                                {
                                    bridge.send(GuiAction::RevokeTier1Grant {
                                        scoped_site_id: g.scoped_site_id.clone(),
                                        code_sha256: g.code_sha256.clone(),
                                        input_sha256: g.input_sha256.clone(),
                                    });
                                }
                                ui.end_row();
                            }
                        });
                });
        });
    });
}

fn render_center_policy_inspector(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    section_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new("コマンド / 書き込み先 3段階ティア事前検証 (実行せず判定のみ)").strong(),
        );
        ui.add_space(6.0);

        egui::Grid::new("policy_check_grid")
            .num_columns(3)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                aligned_label(ui, "Command", Color32::from_rgb(185, 196, 214));
                ui.add(
                    egui::TextEdit::singleline(&mut state.policy_cmd_input).desired_width(420.0),
                );
                if ui.button("コマンド判定").clicked() {
                    bridge.send(GuiAction::CheckCommandPolicy(
                        state.policy_cmd_input.clone(),
                    ));
                }
                ui.end_row();

                aligned_label(ui, "Write Path", Color32::from_rgb(185, 196, 214));
                ui.add(
                    egui::TextEdit::singleline(&mut state.policy_write_input).desired_width(420.0),
                );
                if ui.button("書込パス判定").clicked() {
                    bridge.send(GuiAction::CheckWritePolicy(
                        state.policy_write_input.clone(),
                    ));
                }
                ui.end_row();
            });

        if !view.policy_check_output.is_empty() {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            ui.label(
                RichText::new(&view.policy_check_output)
                    .monospace()
                    .color(Color32::from_rgb(180, 225, 255)),
            );
        }
    });

    ui.add_space(8.0);

    let sum = &view.policy_summary;
    section_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.push_id("policy_summary_scroll", |ui| {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::Grid::new("policy_meta_grid")
                        .striped(true)
                        .num_columns(2)
                        .spacing([16.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("Workspace Root").strong());
                            ui.label(RichText::new(&sum.workspace_root).monospace());
                            ui.end_row();

                            if let (Some(p), Some(sha)) =
                                (&sum.sealed_config_path, &sum.sealed_config_sha256)
                            {
                                ui.label(RichText::new("Layer-1 Config Seal").strong());
                                ui.label(
                                    RichText::new(format!("{p} ({})", &sha[..sha.len().min(16)]))
                                        .monospace()
                                        .color(Color32::from_rgb(120, 220, 155)),
                                )
                                .on_hover_text(sha);
                                ui.end_row();
                            }

                            ui.label(RichText::new("無条件 Tier-1").strong());
                            let auto_desc = if sum.tier1_auto_commands.is_empty() {
                                "eval_pure / calc のみ (OSコマンド 0 件)".to_string()
                            } else {
                                sum.tier1_auto_commands.join(", ")
                            };
                            ui.label(auto_desc);
                            ui.end_row();
                        });

                    ui.add_space(10.0);
                    egui::CollapsingHeader::new(
                        RichText::new(format!(
                            "第1層 不変書き込みロック対象 ({} ルート)",
                            sum.immutable_locked_paths.len()
                        ))
                        .strong(),
                    )
                    .default_open(true)
                    .show(ui, |ui| {
                        egui::Grid::new("locked_paths_table")
                            .striped(true)
                            .num_columns(2)
                            .spacing([16.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("保護パス").strong());
                                ui.label(RichText::new("ロック種別").strong());
                                ui.end_row();

                                for item in &sum.immutable_locked_paths {
                                    let (path_part, label_part) = item
                                        .split_once(" [")
                                        .map(|(a, b)| (a, b.trim_end_matches(']')))
                                        .unwrap_or((item.as_str(), ""));
                                    ui.label(RichText::new(path_part).monospace());
                                    ui.label(
                                        RichText::new(label_part)
                                            .color(Color32::from_rgb(185, 198, 218)),
                                    );
                                    ui.end_row();
                                }
                            });
                    });

                    ui.add_space(10.0);
                    egui::CollapsingHeader::new(
                        RichText::new(format!(
                            "第2層 初期 Tier-2 コマンドホワイトリスト ({} ルール)",
                            sum.tier2_prompt_commands.len()
                        ))
                        .strong(),
                    )
                    .default_open(true)
                    .show(ui, |ui| {
                        egui::Grid::new("whitelist_table")
                            .striped(true)
                            .num_columns(4)
                            .spacing([18.0, 6.0])
                            .show(ui, |ui| {
                                for (idx, rule) in sum.tier2_prompt_commands.iter().enumerate() {
                                    ui.label(RichText::new(rule).monospace());
                                    if (idx + 1) % 4 == 0 {
                                        ui.end_row();
                                    }
                                }
                            });
                    });

                    if !sum.rejected_config_commands.is_empty() {
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("第2層上限により無視された設定ルール:")
                                .color(Color32::from_rgb(245, 190, 90))
                                .strong(),
                        );
                        for r in &sum.rejected_config_commands {
                            ui.label(RichText::new(format!("! {r}")).monospace());
                        }
                    }
                });
        });
    });
}

/// Unified Diff を行ごとに色分け（`+` 緑 / `-` 赤 / `@@` 水色）して等幅表示するヘルパー
pub fn render_colored_diff(ui: &mut egui::Ui, text: &str) {
    ui.spacing_mut().item_spacing.y = 2.0_f32;
    for line in text.lines() {
        let (fg, bg) = if line.starts_with("+++") || line.starts_with("---") {
            (Color32::from_rgb(210, 215, 225), Color32::TRANSPARENT)
        } else if line.starts_with('+') {
            (
                Color32::from_rgb(135, 245, 160),
                Color32::from_rgba_unmultiplied(25, 95, 45, 95),
            )
        } else if line.starts_with('-') {
            (
                Color32::from_rgb(255, 145, 145),
                Color32::from_rgba_unmultiplied(110, 30, 35, 95),
            )
        } else if line.starts_with("@@") {
            (
                Color32::from_rgb(125, 205, 255),
                Color32::from_rgba_unmultiplied(25, 70, 110, 80),
            )
        } else {
            (Color32::from_rgb(205, 210, 215), Color32::TRANSPARENT)
        };

        let mut rt = RichText::new(if line.is_empty() { " " } else { line })
            .monospace()
            .color(fg);
        if bg != Color32::TRANSPARENT {
            rt = rt.background_color(bg);
        }
        ui.label(rt);
    }
}

fn approval_mode_label(mode: ApprovalMode) -> &'static str {
    match mode {
        ApprovalMode::AutoSafe => "AutoSafe (推奨)",
        ApprovalMode::PromptAll => "PromptAll (毎回確認)",
        ApprovalMode::DenyShell => "DenyShell (シェル禁止)",
        ApprovalMode::AutoSafeNonInteractive => "NonInteractive (無人)",
    }
}
