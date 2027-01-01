use crate::bridge::{format_jst_datetime, format_jst_hms, BridgeView, GuiAction, GuiBridge};
use eframe::egui::{self, Color32, Pos2, Rect, RichText, ScrollArea, Stroke, Vec2};
use ollama_agent_rs::prelude::{
    ApprovalEventKind, ApprovalMode, PendingApprovalInfo, SwarmSnapshot, SwarmSubtaskStatus,
    SwarmSubtaskView,
};
use std::collections::VecDeque;

const MAX_TELEMETRY_SAMPLES: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CenterTab {
    LiveStream,
    RunHistory,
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

/// GUI 側のローカル入力・選択状態とテレメトリ履歴
pub struct UiState {
    pub center_tab: CenterTab,
    pub right_tab: RightTab,
    pub role_filter: RoleFilter,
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
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            center_tab: CenterTab::LiveStream,
            right_tab: RightTab::PendingQueue,
            role_filter: RoleFilter::All,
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
            utilization_history: VecDeque::with_capacity(MAX_TELEMETRY_SAMPLES),
            active_worker_history: VecDeque::with_capacity(MAX_TELEMETRY_SAMPLES),
            waiting_approval_history: VecDeque::with_capacity(MAX_TELEMETRY_SAMPLES),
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
                let util = (snap.active_computing_workers as f32 / denom).clamp(0.0, 1.0);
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
}

fn push_sample(buf: &mut VecDeque<f32>, val: f32) {
    if buf.len() >= MAX_TELEMETRY_SAMPLES {
        buf.pop_front();
    }
    buf.push_back(val);
}

/// 上部パネル：稼働ステータス・並列ワーカー動的スライダー・リアルタイムタスク投入バー
pub fn render_top_panel(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    ui.add_space(6.0);

    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(12.0, 8.0))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading(RichText::new("agent-gui").strong());
                ui.separator();

                let (dot_color, status_short) = match view.ollama_online {
                    Some(true) => (Color32::from_rgb(70, 210, 120), "Ollama Online"),
                    Some(false) => (Color32::from_rgb(235, 85, 85), "Ollama Offline"),
                    None => (Color32::from_rgb(170, 170, 170), "Ollama Checking..."),
                };
                status_pill(ui, dot_color, status_short, &view.ollama_status);

                let (seal_color, seal_label) = if view.config_seal_ok {
                    (Color32::from_rgb(90, 205, 140), "Seal OK")
                } else {
                    (Color32::from_rgb(245, 80, 80), "SEAL ALERT")
                };
                status_pill(
                    ui,
                    seal_color,
                    seal_label,
                    &format!(
                        "{}\nConfig: {}\nWorkspace: {}\nTier-1 Grants: {} 件",
                        view.config_seal_msg,
                        view.config_path_display,
                        view.policy_summary.workspace_root,
                        view.tier1_grants.len()
                    ),
                );

                if ui
                    .button("再確認")
                    .on_hover_text("Ollamaモデル一覧と封印ハッシュを再検証")
                    .clicked()
                {
                    bridge.send(GuiAction::RefreshHealthAndModels);
                }

                ui.separator();

                ui.push_id("top_model_combo", |ui| {
                    egui::ComboBox::from_label("Model")
                        .selected_text(&state.draft_model)
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            for m in &view.available_models {
                                ui.selectable_value(&mut state.draft_model, m.clone(), m);
                            }
                        });
                });

                ui.push_id("top_approval_combo", |ui| {
                    egui::ComboBox::from_label("Guard")
                        .selected_text(approval_mode_label(state.draft_approval_mode))
                        .width(145.0)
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

                ui.checkbox(&mut state.draft_dry_run, "Dry-Run")
                    .on_hover_text("有効時は書き込み・コマンド実行を行わず調査と提案のみ実行");

                let is_session_active = view.swarm.as_ref().is_some_and(|s| !s.finished);
                let start_label = if is_session_active {
                    "設定反映して再起動"
                } else {
                    "セッション開始"
                };
                if ui.button(start_label).clicked() {
                    bridge.send(GuiAction::StartOrRestartSession {
                        approval_mode: state.draft_approval_mode,
                        dry_run: state.draft_dry_run,
                        max_workers: view.max_workers,
                        model: state.draft_model.clone(),
                    });
                }
                if is_session_active && ui.button("停止・保存").clicked() {
                    bridge.send(GuiAction::StopSession);
                }
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                let min_w = view
                    .swarm
                    .as_ref()
                    .map(|s| s.min_workers)
                    .unwrap_or(1)
                    .max(1);
                let mut max_w = view.max_workers.max(min_w);
                if ui
                    .add(egui::Slider::new(&mut max_w, min_w..=16).text("最大並列ロール"))
                    .changed()
                {
                    bridge.send(GuiAction::SetMaxWorkers(max_w));
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(snap) = &view.swarm {
                        metric_chip(
                            ui,
                            "分割中",
                            &snap.in_flight_planners.to_string(),
                            Color32::from_rgb(190, 155, 255),
                        );
                        metric_chip(
                            ui,
                            "承認待機",
                            &snap.waiting_approval_workers.to_string(),
                            Color32::from_rgb(245, 195, 65),
                        );
                        metric_chip(
                            ui,
                            "計算稼働",
                            &format!("{}/{}", snap.active_computing_workers, snap.desired_pool),
                            Color32::from_rgb(95, 190, 255),
                        );
                    }
                });
            });
        });

    if let Some((msg, is_err)) = &view.status_banner {
        ui.add_space(6.0);
        let (bg, border) = if *is_err {
            (
                Color32::from_rgba_unmultiplied(120, 30, 30, 220),
                Color32::from_rgb(230, 90, 90),
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(25, 85, 55, 220),
                Color32::from_rgb(80, 200, 130),
            )
        };
        egui::Frame::group(ui.style())
            .fill(bg)
            .stroke(Stroke::new(1.0_f32, border))
            .inner_margin(egui::Margin::symmetric(12.0, 8.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(msg).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("閉じる").clicked() {
                            bridge.send(GuiAction::ClearBanner);
                        }
                    });
                });
            });
    }

    ui.add_space(6.0);

    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut state.quick_mode, false, "自動ロール分割 (Goal)");
                ui.selectable_value(&mut state.quick_mode, true, "単一ロール即時投入 (Quick)");

                if state.quick_mode {
                    ui.separator();
                    ui.label("役割名:");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.quick_role_input)
                            .desired_width(140.0)
                            .hint_text("例: PureCalc"),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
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

    ui.add_space(4.0);
}

fn status_pill(ui: &mut egui::Ui, color: Color32, text: &str, hover: &str) {
    egui::Frame::none()
        .fill(Color32::from_rgba_unmultiplied(
            color.r(),
            color.g(),
            color.b(),
            28,
        ))
        .stroke(Stroke::new(1.0_f32, color))
        .rounding(egui::Rounding::same(12.0))
        .inner_margin(egui::Margin::symmetric(8.0, 3.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.0, color);
                ui.label(RichText::new(text).color(color).strong());
            });
        })
        .response
        .on_hover_text(hover);
}

fn metric_chip(ui: &mut egui::Ui, label: &str, value: &str, color: Color32) {
    egui::Frame::none()
        .fill(Color32::from_rgb(31, 37, 48))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(65, 77, 96)))
        .rounding(egui::Rounding::same(6.0))
        .inner_margin(egui::Margin::symmetric(8.0, 3.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new(label).color(Color32::from_rgb(175, 186, 202)));
                ui.label(RichText::new(value).color(color).monospace().strong());
            });
        });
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
    state.center_tab = CenterTab::LiveStream;
}

/// 左ペイン：動的ロール＆サブタスク DAG 稼働ボード + 稼働率スパークライン
pub fn render_left_roles_panel(ui: &mut egui::Ui, view: &BridgeView, state: &mut UiState) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.heading("動的ロール & タスク");
        if let Some(snap) = &view.swarm {
            let tag = if snap.finished {
                "終了"
            } else if snap.is_idle {
                "待機中"
            } else {
                "並列稼働中"
            };
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(tag)
                        .monospace()
                        .color(Color32::from_rgb(160, 205, 255)),
                );
            });
        }
    });

    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut state.role_filter, RoleFilter::All, "全て");
        ui.selectable_value(
            &mut state.role_filter,
            RoleFilter::ActiveOrWaiting,
            "稼働/待機",
        );
        ui.selectable_value(&mut state.role_filter, RoleFilter::Completed, "完了");
        ui.selectable_value(&mut state.role_filter, RoleFilter::Failed, "失敗");
    });

    if state.selected_subtask_id.is_some() {
        ui.horizontal(|ui| {
            ui.checkbox(&mut state.filter_logs_by_subtask, "選択ロールのみ");
            if ui.button("解除").clicked() {
                state.selected_subtask_id = None;
                state.filter_logs_by_subtask = false;
            }
        });
    }

    ui.separator();

    // 下部固定：ワーカー稼働率スパークライン
    egui::TopBottomPanel::bottom("left_utilization_chart")
        .resizable(false)
        .show_inside(ui, |ui| {
            ui.add_space(4.0);
            let latest_pct = state
                .utilization_history
                .back()
                .map(|v| (v * 100.0).round() as usize)
                .unwrap_or(0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Worker Utilization").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{latest_pct}%"))
                            .monospace()
                            .strong()
                            .color(Color32::from_rgb(95, 195, 255)),
                    );
                });
            });
            ui.add_space(4.0);
            draw_sparkline(
                ui,
                &state.utilization_history,
                0.0,
                1.0,
                64.0,
                Color32::from_rgb(80, 185, 255),
            );
            ui.add_space(4.0);
        });

    let Some(snap) = &view.swarm else {
        ui.label(
            RichText::new(
                "Swarm セッション未起動です。\n上部の入力欄からタスクを投入すると自動で開始します。",
            )
            .color(Color32::from_rgb(165, 176, 192)),
        );
        return;
    };

    egui::Grid::new("left_run_meta_grid")
        .num_columns(2)
        .spacing([8.0, 3.0])
        .show(ui, |ui| {
            ui.label(RichText::new("Run").color(Color32::GRAY));
            ui.label(RichText::new(&snap.run_id).monospace());
            ui.end_row();

            ui.label(RichText::new("WS").color(Color32::GRAY));
            ui.label(RichText::new(&snap.workspace_root).monospace());
            ui.end_row();

            if let Some(saved) = &snap.saved_run_dir {
                ui.label(RichText::new("Saved").color(Color32::GRAY));
                ui.label(
                    RichText::new(saved.display().to_string())
                        .monospace()
                        .color(Color32::from_rgb(110, 210, 140)),
                );
                ui.end_row();
            }
        });

    ui.add_space(6.0);

    ui.push_id("left_roles_scroll", |ui| {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if !snap.goals.is_empty() {
                    egui::CollapsingHeader::new(format!("投入済みゴール ({})", snap.goals.len()))
                        .default_open(true)
                        .show(ui, |ui| {
                            egui::Grid::new("goals_table")
                                .striped(true)
                                .num_columns(2)
                                .spacing([8.0, 4.0])
                                .show(ui, |ui| {
                                    for g in &snap.goals {
                                        ui.label(
                                            RichText::new(format!("G#{}", g.id))
                                                .monospace()
                                                .strong(),
                                        );
                                        let preview: String =
                                            g.text.replace('\n', " ").chars().take(48).collect();
                                        ui.label(preview).on_hover_text(&g.text);
                                        ui.end_row();
                                    }
                                });
                        });
                    ui.add_space(6.0);
                }

                if snap.subtasks.is_empty() {
                    if snap.in_flight_planners > 0 {
                        ui.label(
                            RichText::new("コーディネーターがロールへ細分化中...")
                                .color(Color32::from_rgb(130, 195, 255)),
                        );
                    } else {
                        ui.label(RichText::new("サブタスク待機中").color(Color32::GRAY));
                    }
                    return;
                }

                for st in &snap.subtasks {
                    if !matches_role_filter(st, state.role_filter) {
                        continue;
                    }
                    render_subtask_card(ui, st, state);
                    ui.add_space(8.0);
                }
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

    egui::Frame::group(ui.style())
        .fill(bg_color)
        .stroke(Stroke::new(
            if is_selected { 2.0_f32 } else { 1.0_f32 },
            border_color,
        ))
        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(
                        is_selected,
                        RichText::new(format!("T{} (G#{}) {}", st.id, st.goal_id, st.role))
                            .strong()
                            .monospace(),
                    )
                    .clicked()
                {
                    state.selected_subtask_id = Some(st.id);
                    state.center_tab = CenterTab::LiveStream;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    status_pill(ui, border_color, badge_text, st.status.as_str());
                });
            });

            ui.add_space(3.0);
            ui.label(&st.title);

            if !st.depends_on.is_empty() {
                let deps: Vec<String> = st.depends_on.iter().map(|d| format!("T{d}")).collect();
                ui.label(
                    RichText::new(format!("依存: {}", deps.join(", ")))
                        .monospace()
                        .color(Color32::from_rgb(165, 180, 205)),
                );
            }

            if st.status == SwarmSubtaskStatus::Running {
                let ratio = (st.current_step as f32 / st.max_steps.max(1) as f32).clamp(0.0, 1.0);
                ui.add_space(4.0);
                ui.add(
                    egui::ProgressBar::new(ratio)
                        .text(format!(
                            "step {}/{} {}",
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
                        RichText::new(format!("承認待ち #{app_id}: {target_desc}"))
                            .color(Color32::from_rgb(255, 210, 90))
                            .strong(),
                    );
                    if ui.button("Diff確認 →").clicked() {
                        state.selected_approval_id = Some(*app_id);
                        state.right_tab = RightTab::PendingQueue;
                    }
                });
            }

            if !st.summary.trim().is_empty() {
                let sum_prev: String = st.summary.replace('\n', " ").chars().take(96).collect();
                ui.add_space(3.0);
                ui.label(RichText::new(sum_prev).color(Color32::from_rgb(190, 205, 195)));
            }
        });
}

fn subtask_visual_style(
    st: &SwarmSubtaskView,
    is_selected: bool,
) -> (&'static str, Color32, Color32) {
    let alpha = if is_selected { 72 } else { 36 };
    if st.waiting_approval.is_some() {
        return (
            "Tier-2承認待",
            Color32::from_rgb(245, 195, 65),
            Color32::from_rgba_unmultiplied(120, 90, 20, alpha),
        );
    }
    match st.status {
        SwarmSubtaskStatus::Queued => (
            "待機キュー",
            Color32::from_rgb(145, 160, 180),
            Color32::from_rgba_unmultiplied(55, 65, 80, alpha),
        ),
        SwarmSubtaskStatus::Running => (
            "稼働中",
            Color32::from_rgb(80, 175, 255),
            Color32::from_rgba_unmultiplied(25, 75, 130, alpha),
        ),
        SwarmSubtaskStatus::Completed => (
            "完了",
            Color32::from_rgb(80, 205, 130),
            Color32::from_rgba_unmultiplied(25, 95, 50, alpha),
        ),
        SwarmSubtaskStatus::Failed => (
            "失敗/却下",
            Color32::from_rgb(235, 90, 90),
            Color32::from_rgba_unmultiplied(115, 30, 30, alpha),
        ),
    }
}

/// 右ペイン：Tier-2 承認キュー＆色付き Unified Diff ビューア・ガードレールイベント履歴
pub fn render_right_approvals_panel(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    ui.add_space(4.0);
    let pending_len = view.pending_approvals.len();

    ui.horizontal(|ui| {
        let q_label = if pending_len > 0 {
            RichText::new(format!("Tier-2 承認キュー ({pending_len})"))
                .color(Color32::from_rgb(255, 210, 90))
                .strong()
        } else {
            RichText::new("Tier-2 承認キュー (0)")
        };
        ui.selectable_value(&mut state.right_tab, RightTab::PendingQueue, q_label);
        ui.selectable_value(
            &mut state.right_tab,
            RightTab::GuardrailEvents,
            format!("通過/降格ログ ({})", view.approval_events.len()),
        );
    });

    ui.separator();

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
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("現在 Tier-2 の承認待ちリクエストはありません。")
                        .strong()
                        .color(Color32::from_rgb(125, 220, 155)),
                );
                ui.add_space(6.0);
                ui.label("• 純粋計算 (eval_pure) は無条件 Tier-1 で自動通過します。");
                ui.label("• 書き込みやコマンド実行で確認が必要になるとここに表示され、他ロールは並列稼働を続けます。");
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

    ui.add_space(6.0);

    ui.push_id("pending_cards_scroll", |ui| {
        ScrollArea::vertical()
            .max_height(190.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for req in &view.pending_approvals {
                    let is_sel = state.selected_approval_id == Some(req.id);
                    let border = if is_sel {
                        Color32::from_rgb(255, 210, 85)
                    } else {
                        Color32::from_rgb(110, 100, 65)
                    };
                    egui::Frame::group(ui.style())
                        .stroke(Stroke::new(if is_sel { 2.0_f32 } else { 1.0_f32 }, border))
                        .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                        .show(ui, |ui| {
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
                                    RichText::new(format!("待機 {}s", req.elapsed_secs()))
                                        .monospace()
                                        .color(Color32::from_rgb(240, 200, 100)),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .button(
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
                                            .button(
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
                            ui.label(RichText::new(&req.target).monospace());
                            ui.label(
                                RichText::new(format!("site: {}", req.site_key))
                                    .monospace()
                                    .color(Color32::GRAY),
                            );
                        });
                    ui.add_space(6.0);
                }
            });
    });

    ui.separator();

    let selected: Option<&PendingApprovalInfo> = state
        .selected_approval_id
        .and_then(|id| view.pending_approvals.iter().find(|p| p.id == id))
        .or_else(|| view.pending_approvals.first());

    if let Some(req) = selected {
        egui::Frame::group(ui.style())
            .inner_margin(egui::Margin::symmetric(10.0, 8.0))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("詳細レビュー #{} [{}]", req.id, req.kind))
                            .strong()
                            .color(Color32::from_rgb(255, 215, 100)),
                    );
                    ui.label(
                        RichText::new(format!("{} JST", format_jst_hms(req.created_at_secs)))
                            .monospace()
                            .color(Color32::GRAY),
                    );
                });

                egui::Grid::new("approval_meta_grid")
                    .num_columns(2)
                    .spacing([10.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Target").color(Color32::GRAY));
                        ui.label(RichText::new(&req.target).monospace());
                        ui.end_row();
                        ui.label(RichText::new("Reason").color(Color32::GRAY));
                        ui.label(&req.reason);
                        ui.end_row();
                        ui.label(RichText::new("Scope").color(Color32::GRAY));
                        ui.label(
                            RichText::new(&req.scope_brief)
                                .monospace()
                                .color(Color32::from_rgb(160, 200, 240)),
                        );
                        ui.end_row();
                    });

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
            });

        ui.add_space(6.0);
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
    }
}

fn render_guardrail_events_tab(ui: &mut egui::Ui, view: &BridgeView) {
    if view.approval_events.is_empty() {
        ui.label(RichText::new("まだガードレール判定イベントはありません。").color(Color32::GRAY));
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
                        ui.label(RichText::new("対象 / サイト").strong());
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
}

/// 中央ペイン：4タブ（ライブログ / SQLite履歴＆Rollback / Tier-1降格キャッシュ管理 / 2層ロック＆ポリシー検証）
pub fn render_center_panel(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(
            &mut state.center_tab,
            CenterTab::LiveStream,
            "ライブログ & ロール詳細",
        );
        ui.selectable_value(
            &mut state.center_tab,
            CenterTab::RunHistory,
            format!("SQLite 履歴 & Rollback ({})", view.history_entries.len()),
        );
        ui.selectable_value(
            &mut state.center_tab,
            CenterTab::Tier1Grants,
            format!("Tier-1 降格キャッシュ ({})", view.tier1_grants.len()),
        );
        ui.selectable_value(
            &mut state.center_tab,
            CenterTab::PolicyInspector,
            "2層ロック & ティア検証",
        );
    });
    ui.separator();

    match state.center_tab {
        CenterTab::LiveStream => render_center_live_stream(ui, view, state),
        CenterTab::RunHistory => render_center_run_history(ui, view, state, bridge),
        CenterTab::Tier1Grants => render_center_tier1_grants(ui, view, state, bridge),
        CenterTab::PolicyInspector => render_center_policy_inspector(ui, view, state, bridge),
    }
}

fn render_center_live_stream(ui: &mut egui::Ui, view: &BridgeView, state: &mut UiState) {
    let Some(snap) = &view.swarm else {
        ui.label(
            RichText::new(
                "タスクを投入すると、各専門ロールの思考・ツール呼び出し・計算結果がここにリアルタイム配信されます。",
            )
            .color(Color32::GRAY),
        );
        return;
    };

    // 下部固定：並列スロット＆ガードレール推移グラフ
    egui::TopBottomPanel::bottom("center_telemetry_bars")
        .resizable(false)
        .show_inside(ui, |ui| {
            ui.add_space(6.0);
            render_telemetry_bar_panel(ui, snap, view, state);
            ui.add_space(4.0);
        });

    if let Some(sel_id) = state.selected_subtask_id {
        if let Some(st) = snap.subtasks.iter().find(|s| s.id == sel_id) {
            render_selected_subtask_inspector(ui, st, state);
            ui.separator();
        }
    }

    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("rev={}", snap.revision)).monospace());
        ui.separator();
        ui.label("検索:");
        ui.add(
            egui::TextEdit::singleline(&mut state.log_text_filter)
                .desired_width(210.0)
                .hint_text("ロール名・ツール名・本文..."),
        );
        if !state.log_text_filter.is_empty() && ui.button("✕").clicked() {
            state.log_text_filter.clear();
        }
        if state.selected_subtask_id.is_some() {
            ui.checkbox(&mut state.filter_logs_by_subtask, "選択中ロールのみ");
        }
        ui.checkbox(&mut state.auto_scroll_logs, "末尾追従");
    });

    ui.add_space(6.0);
    let q_low = state.log_text_filter.trim().to_ascii_lowercase();

    ui.push_id("center_live_logs_scroll", |ui| {
        ScrollArea::vertical()
            .stick_to_bottom(state.auto_scroll_logs)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("live_logs_grid")
                    .striped(true)
                    .num_columns(3)
                    .spacing([12.0, 5.0])
                    .show(ui, |ui| {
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

                            let kind_color = match entry.kind.as_str() {
                                "coordinator" => Color32::from_rgb(190, 155, 255),
                                "tool_call" => Color32::from_rgb(110, 195, 255),
                                "tool_output" => Color32::from_rgb(120, 220, 155),
                                "assistant" => Color32::from_rgb(235, 235, 235),
                                "error" => Color32::from_rgb(250, 95, 95),
                                _ => Color32::from_rgb(175, 185, 195),
                            };
                            let task_prefix = match entry.subtask_id {
                                Some(id) => format!("T{id}:{}", entry.role),
                                None => entry.role.clone(),
                            };

                            ui.label(
                                RichText::new(format_jst_hms(entry.ts_unix_secs))
                                    .monospace()
                                    .color(Color32::GRAY),
                            );
                            ui.label(
                                RichText::new(format!("[{task_prefix}]"))
                                    .monospace()
                                    .strong()
                                    .color(kind_color),
                            );
                            ui.label(RichText::new(&entry.message).monospace().color(kind_color));
                            ui.end_row();
                        }
                    });
            });
    });
}

fn render_telemetry_bar_panel(
    ui: &mut egui::Ui,
    snap: &SwarmSnapshot,
    view: &BridgeView,
    state: &UiState,
) {
    let total = snap.subtasks.len().max(1) as f32;
    let running = snap
        .subtasks
        .iter()
        .filter(|s| s.status == SwarmSubtaskStatus::Running)
        .count() as f32;
    let queued = snap
        .subtasks
        .iter()
        .filter(|s| s.status == SwarmSubtaskStatus::Queued)
        .count() as f32;
    let completed = snap
        .subtasks
        .iter()
        .filter(|s| s.status == SwarmSubtaskStatus::Completed)
        .count() as f32;
    let failed = snap
        .subtasks
        .iter()
        .filter(|s| s.status == SwarmSubtaskStatus::Failed)
        .count() as f32;

    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(12.0, 8.0))
        .show(ui, |ui| {
            ui.columns(2, |cols| {
                cols[0].label(RichText::new("サブタスク進捗バー").strong());
                cols[0].add_space(4.0);
                draw_horizontal_bar(
                    &mut cols[0],
                    "稼働中",
                    running / total,
                    &format!("{}", running as usize),
                    Color32::from_rgb(80, 175, 255),
                );
                draw_horizontal_bar(
                    &mut cols[0],
                    "待機中",
                    queued / total,
                    &format!("{}", queued as usize),
                    Color32::from_rgb(145, 160, 180),
                );
                draw_horizontal_bar(
                    &mut cols[0],
                    "完了",
                    completed / total,
                    &format!("{}", completed as usize),
                    Color32::from_rgb(80, 205, 130),
                );
                draw_horizontal_bar(
                    &mut cols[0],
                    "失敗",
                    failed / total,
                    &format!("{}", failed as usize),
                    Color32::from_rgb(235, 90, 90),
                );

                cols[1].label(RichText::new("並列ワーカー & 承認待機推移").strong());
                cols[1].add_space(4.0);
                let max_scale = snap.max_workers.max(view.pending_approvals.len()).max(1) as f32;
                cols[1].label(
                    RichText::new("計算稼働スロット").color(Color32::from_rgb(110, 195, 255)),
                );
                draw_sparkline(
                    &mut cols[1],
                    &state.active_worker_history,
                    0.0,
                    max_scale,
                    28.0,
                    Color32::from_rgb(80, 185, 255),
                );
                cols[1].add_space(4.0);
                cols[1].label(
                    RichText::new("Tier-2 承認待機数").color(Color32::from_rgb(245, 195, 65)),
                );
                draw_sparkline(
                    &mut cols[1],
                    &state.waiting_approval_history,
                    0.0,
                    max_scale,
                    28.0,
                    Color32::from_rgb(245, 195, 65),
                );
            });
        });
}

fn draw_horizontal_bar(
    ui: &mut egui::Ui,
    label: &str,
    ratio: f32,
    value_text: &str,
    color: Color32,
) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(56.0, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(label);
            },
        );
        let desired = Vec2::new((ui.available_width() - 42.0).max(60.0), 14.0);
        let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, 4.0, Color32::from_rgb(35, 42, 54));
        let fill_w = rect.width() * ratio.clamp(0.0, 1.0);
        if fill_w > 0.0 {
            let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
            painter.rect_filled(fill_rect, 4.0, color);
        }
        ui.label(RichText::new(value_text).monospace());
    });
}

fn draw_sparkline(
    ui: &mut egui::Ui,
    samples: &VecDeque<f32>,
    min_val: f32,
    max_val: f32,
    height: f32,
    color: Color32,
) {
    let desired = Vec2::new(ui.available_width().max(80.0), height);
    let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 6.0, Color32::from_rgb(18, 22, 28));
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0_f32, Color32::from_rgb(56, 66, 82)),
    );

    if samples.len() < 2 {
        return;
    }
    let span = (max_val - min_val).max(f32::EPSILON);
    let inner = rect.shrink2(Vec2::new(6.0, 5.0));
    let n = samples.len() - 1;
    let points: Vec<Pos2> = samples
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = inner.min.x + (i as f32 / n as f32) * inner.width();
            let norm = ((v - min_val) / span).clamp(0.0, 1.0);
            let y = inner.max.y - norm * inner.height();
            Pos2::new(x, y)
        })
        .collect();

    painter.add(egui::Shape::line(points, Stroke::new(2.0_f32, color)));
}

fn render_selected_subtask_inspector(
    ui: &mut egui::Ui,
    st: &SwarmSubtaskView,
    state: &mut UiState,
) {
    egui::CollapsingHeader::new(
        RichText::new(format!(
            "選択中ロール詳細: [T{} | G#{}] {} — {} ({})",
            st.id,
            st.goal_id,
            st.role,
            st.title,
            st.status.as_str()
        ))
        .strong(),
    )
    .default_open(true)
    .show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "Site Prefix: {} (slot {})",
                    st.site_prefix, st.local_slot
                ))
                .monospace()
                .color(Color32::GRAY),
            );
            if ui.button("閉じる").clicked() {
                state.selected_subtask_id = None;
                state.filter_logs_by_subtask = false;
            }
        });
        ui.label(format!("役割指針: {}", st.role_prompt));

        ui.push_id("subtask_inspector_scroll", |ui| {
            ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                ui.label(RichText::new("【作業指示】").strong());
                ui.label(RichText::new(&st.instruction).monospace());
                if !st.summary.trim().is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("【実行結果サマリー】")
                            .strong()
                            .color(Color32::from_rgb(120, 225, 150)),
                    );
                    ui.label(&st.summary);
                }
            });
        });
    });
}

fn render_center_run_history(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    if !view.db_stats_line.is_empty() {
        ui.label(
            RichText::new(&view.db_stats_line)
                .monospace()
                .color(Color32::from_rgb(160, 200, 240)),
        );
    }

    ui.horizontal(|ui| {
        ui.label("横断検索:");
        let resp = ui.add(
            egui::TextEdit::singleline(&mut state.history_search)
                .desired_width(220.0)
                .hint_text("タスク・変更パス・コマンド..."),
        );
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

        ui.push_id("hist_status_combo", |ui| {
            egui::ComboBox::from_label("状態")
                .selected_text(&state.history_status_filter)
                .width(110.0)
                .show_ui(ui, |ui| {
                    for st in ["all", "completed", "failed", "running", "legacy"] {
                        ui.selectable_value(&mut state.history_status_filter, st.to_string(), st);
                    }
                });
        });

        if ui.button("検索 / 更新").clicked() || enter {
            bridge.send(GuiAction::RefreshHistory {
                search_query: state.history_search.clone(),
                status_filter: state.history_status_filter.clone(),
            });
        }
    });

    ui.add_space(6.0);

    ui.push_id("history_list_scroll", |ui| {
        ScrollArea::vertical()
            .max_height(210.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if view.history_entries.is_empty() {
                    ui.label(RichText::new("一致する実行ログはありません。").color(Color32::GRAY));
                    return;
                }
                egui::Grid::new("history_table")
                    .striped(true)
                    .num_columns(5)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Run ID").strong());
                        ui.label(RichText::new("状態").strong());
                        ui.label(RichText::new("モード").strong());
                        ui.label(RichText::new("Turns / Prop").strong());
                        ui.label(RichText::new("タスク").strong());
                        ui.end_row();

                        for entry in &view.history_entries {
                            let is_sel = view.selected_run_id.as_deref() == Some(entry.id.as_str());
                            let st_color = match entry.status.as_str() {
                                "completed" => Color32::from_rgb(95, 215, 140),
                                "failed" => Color32::from_rgb(240, 95, 95),
                                "running" => Color32::from_rgb(95, 180, 255),
                                _ => Color32::GRAY,
                            };
                            if ui
                                .selectable_label(
                                    is_sel,
                                    RichText::new(&entry.id).monospace().strong(),
                                )
                                .clicked()
                            {
                                state.confirm_rollback_id = None;
                                bridge.send(GuiAction::InspectRun(entry.id.clone()));
                            }
                            ui.label(RichText::new(&entry.status).color(st_color).monospace());
                            ui.label(RichText::new(&entry.mode).monospace().color(Color32::GRAY));
                            let resume_tag = if entry.resume_count > 0 {
                                format!(" r={}", entry.resume_count)
                            } else {
                                String::new()
                            };
                            ui.label(
                                RichText::new(format!(
                                    "{} | {}/{}{}",
                                    entry.turn_count,
                                    entry.proposal_applied,
                                    entry.proposal_total,
                                    resume_tag
                                ))
                                .monospace(),
                            );
                            let task_prev: String =
                                entry.task.replace('\n', " ").chars().take(52).collect();
                            ui.label(task_prev).on_hover_text(&entry.task);
                            ui.end_row();
                        }
                    });
            });
    });

    ui.separator();

    let Some(sel_id) = &view.selected_run_id else {
        ui.label(
            RichText::new(
                "上の表から Run ID をクリックすると、Unified Diff・実行ログ・Rollback 操作を表示します。",
            )
            .color(Color32::GRAY),
        );
        return;
    };

    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("選択中: {sel_id}"))
                .strong()
                .monospace(),
        );
        ui.separator();
        ui.selectable_value(
            &mut state.history_detail_tab,
            HistoryDetailTab::UnifiedDiff,
            "Unified Diff / 提案",
        );
        ui.selectable_value(
            &mut state.history_detail_tab,
            HistoryDetailTab::MarkdownLog,
            "Markdown 実行ログ",
        );
        ui.separator();
        ui.checkbox(&mut state.rollback_force, "force");

        if state.confirm_rollback_id.as_deref() == Some(sel_id.as_str()) {
            ui.label(
                RichText::new("復元しますか？")
                    .color(Color32::from_rgb(255, 200, 90))
                    .strong(),
            );
            if ui
                .button(
                    RichText::new("実行する")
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
            if ui.button("キャンセル").clicked() {
                state.confirm_rollback_id = None;
            }
        } else if ui.button("この Run を Rollback").clicked() {
            state.confirm_rollback_id = Some(sel_id.clone());
        }
    });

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
}

fn render_center_tier1_grants(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("承認DB: {}", view.grant_db_path))
                .monospace()
                .color(Color32::from_rgb(150, 205, 250)),
        );
        if ui.button("再読込").clicked() {
            bridge.send(GuiAction::RefreshTier1Grants);
        }
    });

    ui.horizontal(|ui| {
        ui.label("フィルタ:");
        ui.add(
            egui::TextEdit::singleline(&mut state.grant_filter)
                .desired_width(260.0)
                .hint_text("箇所ID・ファイル名・コマンド..."),
        );
        if !state.grant_filter.is_empty() && ui.button("✕").clicked() {
            state.grant_filter.clear();
        }
    });

    ui.separator();
    let q_low = state.grant_filter.trim().to_ascii_lowercase();

    ui.push_id("tier1_grants_scroll", |ui| {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if view.tier1_grants.is_empty() {
                    ui.label(
                        RichText::new("Tier-1 に降格登録されている箇所はありません。")
                            .color(Color32::GRAY),
                    );
                    return;
                }

                egui::Grid::new("tier1_grants_table")
                    .striped(true)
                    .num_columns(4)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("概要").strong());
                        ui.label(RichText::new("登録日時 (JST)").strong());
                        ui.label(RichText::new("ハッシュ").strong());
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
                                RichText::new(format!("{c_short}/{i_short}"))
                                    .monospace()
                                    .color(Color32::GRAY),
                            )
                            .on_hover_text(format!(
                                "code: {}\ninput: {}",
                                g.code_sha256, g.input_sha256
                            ));
                            if ui
                                .button(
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
}

fn render_center_policy_inspector(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut UiState,
    bridge: &GuiBridge,
) {
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
        .show(ui, |ui| {
            ui.label(RichText::new("3段階ティア事前検証").strong());
            ui.add_space(4.0);

            egui::Grid::new("policy_check_grid")
                .num_columns(3)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Command");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.policy_cmd_input)
                            .desired_width(360.0),
                    );
                    if ui.button("コマンド判定").clicked() {
                        bridge.send(GuiAction::CheckCommandPolicy(
                            state.policy_cmd_input.clone(),
                        ));
                    }
                    ui.end_row();

                    ui.label("Write Path");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.policy_write_input)
                            .desired_width(360.0),
                    );
                    if ui.button("書込パス判定").clicked() {
                        bridge.send(GuiAction::CheckWritePolicy(
                            state.policy_write_input.clone(),
                        ));
                    }
                    ui.end_row();
                });

            if !view.policy_check_output.is_empty() {
                ui.separator();
                ui.label(
                    RichText::new(&view.policy_check_output)
                        .monospace()
                        .color(Color32::from_rgb(180, 225, 255)),
                );
            }
        });

    ui.add_space(8.0);

    let sum = &view.policy_summary;
    ui.push_id("policy_summary_scroll", |ui| {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("policy_meta_grid")
                    .num_columns(2)
                    .spacing([12.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Workspace").strong());
                        ui.label(RichText::new(&sum.workspace_root).monospace());
                        ui.end_row();

                        if let (Some(p), Some(sha)) =
                            (&sum.sealed_config_path, &sum.sealed_config_sha256)
                        {
                            ui.label(RichText::new("Config Seal").strong());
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
                            "eval_pure / calc のみ".to_string()
                        } else {
                            sum.tier1_auto_commands.join(", ")
                        };
                        ui.label(auto_desc);
                        ui.end_row();
                    });

                ui.add_space(8.0);
                egui::CollapsingHeader::new(format!(
                    "第1層 不変書き込みロック対象 ({} ルート)",
                    sum.immutable_locked_paths.len()
                ))
                .default_open(true)
                .show(ui, |ui| {
                    egui::Grid::new("locked_paths_table")
                        .striped(true)
                        .num_columns(2)
                        .spacing([14.0, 5.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("パス").strong());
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

                ui.add_space(8.0);
                egui::CollapsingHeader::new(format!(
                    "第2層 初期 Tier-2 コマンドホワイトリスト ({} ルール)",
                    sum.tier2_prompt_commands.len()
                ))
                .default_open(true)
                .show(ui, |ui| {
                    egui::Grid::new("whitelist_table")
                        .striped(true)
                        .num_columns(3)
                        .spacing([16.0, 5.0])
                        .show(ui, |ui| {
                            for (idx, rule) in sum.tier2_prompt_commands.iter().enumerate() {
                                ui.label(RichText::new(rule).monospace());
                                if (idx + 1) % 3 == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                });

                if !sum.rejected_config_commands.is_empty() {
                    ui.add_space(8.0);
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
}

/// Unified Diff を行ごとに色分け（`+` 緑 / `-` 赤 / `@@` 水色）して等幅表示するヘルパー
pub fn render_colored_diff(ui: &mut egui::Ui, text: &str) {
    ui.spacing_mut().item_spacing.y = 2.0;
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
