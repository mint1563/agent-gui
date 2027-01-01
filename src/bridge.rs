use anyhow::{Context, Result};
use eframe::egui;
use ollama_agent_rs::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle as ThreadJoinHandle;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch, Notify};

/// SQLite 履歴一覧表示用の軽量レコード
#[derive(Debug, Clone)]
pub struct HistRunEntry {
    pub id: String,
    pub status: String,
    pub mode: String,
    pub turn_count: usize,
    pub proposal_applied: usize,
    pub proposal_total: usize,
    pub resume_count: usize,
    pub task: String,
}

/// GUI 各パネルがフレームごとにロック競合なく参照する状態スナップショット
#[derive(Debug, Clone)]
pub struct BridgeView {
    pub config_path_display: String,
    pub active_model: String,
    pub available_models: Vec<String>,
    pub ollama_online: Option<bool>,
    pub ollama_status: String,
    pub approval_mode: ApprovalMode,
    pub dry_run: bool,
    pub max_workers: usize,
    pub policy_summary: PolicySummary,
    pub config_seal_ok: bool,
    pub config_seal_msg: String,
    pub grant_db_path: String,
    pub swarm: Option<SwarmSnapshot>,
    pub pending_approvals: Vec<PendingApprovalInfo>,
    pub approval_events: Vec<ApprovalEvent>,
    pub tier1_grants: Vec<ApprovalGrantEntry>,
    pub history_entries: Vec<HistRunEntry>,
    pub db_stats_line: String,
    pub selected_run_id: Option<String>,
    pub selected_run_markdown: String,
    pub selected_run_diff: String,
    pub policy_check_output: String,
    /// `(メッセージ, エラーかどうか)`
    pub status_banner: Option<(String, bool)>,
}

/// GUI からバックグラウンドランタイムへ送信する操作アクション
#[derive(Debug, Clone)]
pub enum GuiAction {
    /// 新しいゴールを追加（セッション未起動なら自動起動してロール分割・並列実行）
    AddGoal(String),
    /// LLM 分割なしで単一ロールを即時投入
    AddQuickRole { role: String, instruction: String },
    /// 最大並列ワーカー数（`1..=32`）を動的変更
    SetMaxWorkers(usize),
    /// 指定 ID の Tier-2 承認待ちを承認（以降同一条件を Tier-1 降格）または却下
    ResolveApproval { id: u64, approve: bool },
    /// 保留中の全 Tier-2 承認待ちを一括承認または一括却下
    ResolveAllApprovals { approve: bool },
    /// 指定設定で Swarm セッションを新規開始（稼働中セッションがあれば完了保存してから再起動）
    StartOrRestartSession {
        approval_mode: ApprovalMode,
        dry_run: bool,
        max_workers: usize,
        model: String,
    },
    /// 現在稼働中の Swarm セッションを安全に停止してサマリーを保存
    StopSession,
    /// Ollama 疎通・モデル一覧と `config.toml` SHA-256 封印状態を再確認
    RefreshHealthAndModels,
    /// ワークスペース外承認DBから Tier-1 降格済みレコード一覧を再取得
    RefreshTier1Grants,
    /// 指定した Tier-1 降格レコードを取り消して次回から Tier-2（手動確認）へ戻す
    RevokeTier1Grant {
        scoped_site_id: String,
        code_sha256: String,
        input_sha256: String,
    },
    /// SQLite から実行履歴一覧を検索・フィルタ取得
    RefreshHistory {
        search_query: String,
        status_filter: String,
    },
    /// 指定 Run ID の Markdown ログと Unified Diff を読み込む
    InspectRun(String),
    /// 指定 Run ID の変更を適用前スナップショットからロールバック
    RollbackRun { run_id: String, force: bool },
    /// シェルコマンドの 3段階ティア事前判定
    CheckCommandPolicy(String),
    /// ファイル書き込みパスの 3段階ティア事前判定
    CheckWritePolicy(String),
    /// 上部通知バナーを閉じる
    ClearBanner,
}

enum Envelope {
    Action(GuiAction),
    Shutdown(oneshot::Sender<()>),
}

pub struct GuiBridge {
    view: Arc<Mutex<BridgeView>>,
    tx: mpsc::UnboundedSender<Envelope>,
    worker_thread: Option<ThreadJoinHandle<()>>,
    shutdown_sent: bool,
}

impl GuiBridge {
    pub fn new(config_path: PathBuf, egui_ctx: egui::Context) -> Result<Self> {
        let cfg = AppConfig::load(&config_path)
            .with_context(|| format!("failed to load {}", config_path.display()))?;

        let extra_locks = collect_host_gui_locks(&config_path);
        let mut init_policy = build_policy_engine(&cfg, &config_path)?;
        for (p, label) in &extra_locks {
            init_policy.add_immutable_locked_path(p, label.clone());
        }
        let seal_res = init_policy.verify_config_seal();
        let policy_summary = init_policy.summary();

        let grant_store =
            ApprovalGrantStore::default_outside_workspace(init_policy.workspace_root())?;
        let init_grants = grant_store
            .list_grants(Some(&policy_summary.workspace_root), 300)
            .unwrap_or_default();

        let approval_mode = default_approval_mode(&cfg);
        let dry_run = !cfg.agent.auto_apply;
        let max_workers = cfg.swarm.max_workers.max(cfg.swarm.min_workers.max(1));

        let init_view = BridgeView {
            config_path_display: config_path.display().to_string(),
            active_model: cfg.ollama.model.clone(),
            available_models: vec![cfg.ollama.model.clone()],
            ollama_online: None,
            ollama_status: "Checking Ollama...".to_string(),
            approval_mode,
            dry_run,
            max_workers,
            policy_summary,
            config_seal_ok: seal_res.is_ok(),
            config_seal_msg: match seal_res {
                Ok(()) => "Layer-1 SHA-256 Config Seal OK".to_string(),
                Err(e) => format!("SEAL ALERT: {e}"),
            },
            grant_db_path: grant_store.db_path_display(),
            swarm: None,
            pending_approvals: Vec::new(),
            approval_events: Vec::new(),
            tier1_grants: init_grants,
            history_entries: Vec::new(),
            db_stats_line: String::new(),
            selected_run_id: None,
            selected_run_markdown: String::new(),
            selected_run_diff: String::new(),
            policy_check_output: String::new(),
            status_banner: None,
        };

        let view = Arc::new(Mutex::new(init_view));
        let (tx, rx) = mpsc::unbounded_channel::<Envelope>();

        let view_for_thread = Arc::clone(&view);
        let worker_thread = std::thread::Builder::new()
            .name("agent-gui-tokio".to_string())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()
                    .expect("failed to build tokio runtime for agent-gui");
                rt.block_on(actor_loop(
                    config_path,
                    cfg,
                    extra_locks,
                    init_policy,
                    grant_store,
                    view_for_thread,
                    egui_ctx,
                    rx,
                ));
            })
            .context("failed to spawn background runtime thread")?;

        Ok(Self {
            view,
            tx,
            worker_thread: Some(worker_thread),
            shutdown_sent: false,
        })
    }

    pub fn view(&self) -> BridgeView {
        self.view.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn send(&self, action: GuiAction) {
        let _ = self.tx.send(Envelope::Action(action));
    }

    pub fn shutdown_blocking(&mut self) {
        if self.shutdown_sent {
            return;
        }
        self.shutdown_sent = true;
        let (ack_tx, ack_rx) = oneshot::channel::<()>();
        if self.tx.send(Envelope::Shutdown(ack_tx)).is_ok() {
            let _ = ack_rx.blocking_recv();
        }
        if let Some(handle) = self.worker_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for GuiBridge {
    fn drop(&mut self) {
        self.shutdown_blocking();
    }
}

struct ActorCtx {
    config_path: PathBuf,
    cfg: AppConfig,
    extra_locks: Vec<(PathBuf, String)>,
    policy: PolicyEngine,
    grant_store: ApprovalGrantStore,
    view: Arc<Mutex<BridgeView>>,
    egui_ctx: egui::Context,
    active_handle: Option<SwarmHandle>,
    active_broker: Option<ApprovalBroker>,
    last_broker_rev: u64,
    last_history_query: String,
    last_history_status: String,
}

impl ActorCtx {
    fn mutate_view(&self, f: impl FnOnce(&mut BridgeView)) {
        if let Ok(mut guard) = self.view.lock() {
            f(&mut guard);
        }
        self.egui_ctx.request_repaint();
    }

    fn set_banner(&self, msg: impl Into<String>, is_error: bool) {
        let text = msg.into();
        self.mutate_view(|v| {
            v.status_banner = Some((text, is_error));
        });
    }

    fn verify_seal_and_refresh_policy(&mut self) {
        if let Ok(mut p) = build_policy_engine(&self.cfg, &self.config_path) {
            for (path, label) in &self.extra_locks {
                p.add_immutable_locked_path(path, label.clone());
            }
            self.policy = p;
        }
        let seal = self.policy.verify_config_seal();
        let summary = self.policy.summary();
        self.mutate_view(|v| {
            v.policy_summary = summary;
            v.config_seal_ok = seal.is_ok();
            v.config_seal_msg = match seal {
                Ok(()) => "Layer-1 SHA-256 Config Seal OK".to_string(),
                Err(e) => format!("SEAL ALERT: {e}"),
            };
        });
    }

    async fn refresh_ollama_health(&self) {
        match build_ollama_client(&self.cfg) {
            Ok(client) => match client.list_models().await {
                Ok(mut models) => {
                    if !models.contains(&self.cfg.ollama.model) {
                        models.insert(0, self.cfg.ollama.model.clone());
                    }
                    let count = models.len();
                    let base = self.cfg.ollama.base_url.clone();
                    self.mutate_view(|v| {
                        v.ollama_online = Some(true);
                        v.ollama_status = format!("Online ({base} | {count} models)");
                        v.available_models = models;
                    });
                }
                Err(err) => {
                    self.mutate_view(|v| {
                        v.ollama_online = Some(false);
                        v.ollama_status = format!("Offline / Error: {err}");
                    });
                }
            },
            Err(err) => {
                self.mutate_view(|v| {
                    v.ollama_online = Some(false);
                    v.ollama_status = format!("Client init error: {err}");
                });
            }
        }
    }

    fn refresh_grants(&self) {
        let ws = self.policy.workspace_root_display();
        match self.grant_store.list_grants(Some(&ws), 300) {
            Ok(grants) => {
                self.mutate_view(|v| {
                    v.tier1_grants = grants;
                });
            }
            Err(err) => {
                self.set_banner(format!("承認キャッシュ読込エラー: {err}"), true);
            }
        }
    }

    fn refresh_history(&mut self) {
        let store = match RunStore::new(&self.cfg.storage.db_path) {
            Ok(s) => s,
            Err(err) => {
                self.set_banner(format!("SQLite RunStore 読込エラー: {err}"), true);
                return;
            }
        };

        let stats_line = match store.db_stats() {
            Ok(s) => format!(
                "Runs: {} (完了={}, 失敗={}, 実行中={}) | Turns: {} | Proposals: {}/{} | Artifacts: {}",
                s.runs_total,
                s.runs_completed,
                s.runs_failed,
                s.runs_running,
                s.steps_total,
                s.proposals_applied,
                s.proposals_total,
                s.artifacts_total
            ),
            Err(_) => String::new(),
        };

        let q = self.last_history_query.trim();
        let st_filter = self.last_history_status.trim();
        let raw_entries = if !q.is_empty() {
            store.search_entries(q, 50)
        } else {
            let filter_opt = if st_filter.is_empty() || st_filter == "all" {
                None
            } else {
                Some(st_filter)
            };
            store.list_entries(filter_opt, 50)
        };

        match raw_entries {
            Ok(list) => {
                let mapped: Vec<HistRunEntry> = list
                    .into_iter()
                    .map(|e| HistRunEntry {
                        id: e.id.to_string(),
                        status: format!("{}", e.status),
                        mode: format!("{}", e.mode),
                        turn_count: e.turn_count as usize,
                        proposal_applied: e.proposal_applied as usize,
                        proposal_total: e.proposal_total as usize,
                        resume_count: e.resume_count as usize,
                        task: e.task.to_string(),
                    })
                    .collect();

                self.mutate_view(|v| {
                    v.history_entries = mapped;
                    v.db_stats_line = stats_line;
                });
            }
            Err(err) => {
                self.set_banner(format!("履歴検索エラー: {err}"), true);
            }
        }
    }

    fn inspect_run(&self, run_id: &str) {
        let store = match RunStore::new(&self.cfg.storage.db_path) {
            Ok(s) => s,
            Err(err) => {
                self.set_banner(format!("RunStore オープン失敗: {err}"), true);
                return;
            }
        };
        let md = store
            .load_markdown(run_id)
            .unwrap_or_else(|e| format!("Markdown 読込エラー: {e}"));
        let diff = store
            .render_diffs(run_id, &self.policy)
            .unwrap_or_else(|e| format!("Diff 生成エラー: {e}"));

        let id_owned = run_id.to_string();
        self.mutate_view(|v| {
            v.selected_run_id = Some(id_owned);
            v.selected_run_markdown = md;
            v.selected_run_diff = diff;
        });
    }

    fn rollback_run(&mut self, run_id: &str, force: bool) {
        let store = match RunStore::new(&self.cfg.storage.db_path) {
            Ok(s) => s,
            Err(err) => {
                self.set_banner(format!("RunStore オープン失敗: {err}"), true);
                return;
            }
        };
        let audit = AuditLogger::new(&self.cfg.storage.audit_log_path).ok();
        match store.rollback_by_id(run_id, &self.policy, audit.as_ref(), force) {
            Ok((saved_dir, lines)) => {
                let summary = if lines.is_empty() {
                    format!(
                        "Run `{run_id}` をロールバックしました ({})",
                        saved_dir.display()
                    )
                } else {
                    format!("Rollback 完了 ({run_id}): {}", lines.join(" | "))
                };
                self.set_banner(summary, false);
                self.refresh_history();
                self.inspect_run(run_id);
            }
            Err(err) => {
                self.set_banner(format!("Rollback 失敗 ({run_id}): {err}"), true);
            }
        }
    }

    async fn stop_current_session(
        &mut self,
        snap_rx: &mut Option<watch::Receiver<SwarmSnapshot>>,
        broker_notify: &mut Option<Arc<Notify>>,
    ) {
        if let Some(handle) = self.active_handle.take() {
            let _ = handle.shutdown();
            let _ = handle.join().await;
        }
        *snap_rx = None;
        *broker_notify = None;
        self.sync_active_state();
        self.refresh_history();
    }

    async fn ensure_session_started(
        &mut self,
        snap_rx: &mut Option<watch::Receiver<SwarmSnapshot>>,
        broker_notify: &mut Option<Arc<Notify>>,
    ) -> Result<()> {
        let needs_start = match &self.active_handle {
            Some(h) => h.snapshot().finished,
            None => true,
        };
        if !needs_start {
            return Ok(());
        }

        if let Some(old_handle) = self.active_handle.take() {
            let _ = old_handle.join().await;
        }

        let (approval_mode, dry_run, max_workers, active_model) = {
            let guard = self.view.lock().unwrap_or_else(|e| e.into_inner());
            (
                guard.approval_mode,
                guard.dry_run,
                guard.max_workers,
                guard.active_model.clone(),
            )
        };

        self.cfg.ollama.model = active_model;
        let client = build_ollama_client(&self.cfg)?;
        let broker = ApprovalBroker::gui_queued();

        let mut opts = SwarmSessionOptions::for_gui(approval_mode, dry_run);
        opts.max_workers_override = Some(max_workers);
        opts.broker = Some(broker.clone());
        opts.extra_locked_paths = self.extra_locks.clone();

        let handle = start_swarm_session(&self.cfg, Some(&self.config_path), &client, opts)?;
        *snap_rx = Some(handle.subscribe());
        *broker_notify = Some(broker.notifier());
        self.last_broker_rev = 0;
        self.active_broker = Some(broker);
        self.active_handle = Some(handle);
        self.sync_active_state();
        self.refresh_history();
        Ok(())
    }

    fn sync_active_state(&mut self) {
        let mut latest_snap = self.active_handle.as_ref().map(|h| h.snapshot());
        let mut pending = Vec::new();
        let mut events = Vec::new();
        let mut broker_rev_changed = false;

        if let Some(broker) = &self.active_broker {
            pending = broker.list_pending();
            events = broker.recent_events(120);
            let rev = broker.revision();
            if rev != self.last_broker_rev {
                self.last_broker_rev = rev;
                broker_rev_changed = true;
            }
        }

        // ブローカー通知が先行したフレームでも承認待ちバッジが即座にロールカードへ反映されるよう補正
        if let Some(snap) = &mut latest_snap {
            snap.waiting_approval_workers = pending.len();
            snap.active_computing_workers = snap.in_flight_workers.saturating_sub(pending.len());
            for st in &mut snap.subtasks {
                if st.status == SwarmSubtaskStatus::Running {
                    st.waiting_approval = pending
                        .iter()
                        .find(|p| p.site_key.starts_with(&st.site_prefix))
                        .map(|p| (p.id, format!("[{}] {}", p.kind, p.target)));
                } else {
                    st.waiting_approval = None;
                }
            }
        }

        let session_finished = latest_snap.as_ref().is_some_and(|s| s.finished);

        self.mutate_view(|v| {
            if let Some(s) = latest_snap {
                v.max_workers = s.max_workers;
                v.swarm = Some(s);
            }
            v.pending_approvals = pending;
            v.approval_events = events;
        });

        if broker_rev_changed {
            self.refresh_grants();
        }
        if session_finished {
            self.refresh_history();
        }
    }

    fn has_pending_approvals(&self) -> bool {
        self.active_broker
            .as_ref()
            .is_some_and(|b| b.waiting_count() > 0)
    }
}

#[allow(clippy::too_many_arguments)]
async fn actor_loop(
    config_path: PathBuf,
    cfg: AppConfig,
    extra_locks: Vec<(PathBuf, String)>,
    init_policy: PolicyEngine,
    grant_store: ApprovalGrantStore,
    view: Arc<Mutex<BridgeView>>,
    egui_ctx: egui::Context,
    mut rx: mpsc::UnboundedReceiver<Envelope>,
) {
    let mut ctx = ActorCtx {
        config_path,
        cfg,
        extra_locks,
        policy: init_policy,
        grant_store,
        view,
        egui_ctx,
        active_handle: None,
        active_broker: None,
        last_broker_rev: 0,
        last_history_query: String::new(),
        last_history_status: "all".to_string(),
    };

    ctx.refresh_history();
    ctx.refresh_ollama_health().await;

    let mut snap_rx: Option<watch::Receiver<SwarmSnapshot>> = None;
    let mut broker_notify: Option<Arc<Notify>> = None;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            maybe_env = rx.recv() => {
                match maybe_env {
                    Some(Envelope::Shutdown(ack)) => {
                        ctx.stop_current_session(&mut snap_rx, &mut broker_notify).await;
                        let _ = ack.send(());
                        break;
                    }
                    Some(Envelope::Action(action)) => {
                        handle_gui_action(&mut ctx, &mut snap_rx, &mut broker_notify, action).await;
                    }
                    None => {
                        ctx.stop_current_session(&mut snap_rx, &mut broker_notify).await;
                        break;
                    }
                }
            }
            res = wait_snapshot_changed(&mut snap_rx) => {
                ctx.sync_active_state();
                if res.is_err() {
                    snap_rx = None;
                }
            }
            _ = wait_broker_notified(&broker_notify) => {
                ctx.sync_active_state();
            }
            _ = tick.tick() => {
                if ctx.has_pending_approvals() {
                    ctx.egui_ctx.request_repaint();
                }
            }
        }
    }
}

async fn handle_gui_action(
    ctx: &mut ActorCtx,
    snap_rx: &mut Option<watch::Receiver<SwarmSnapshot>>,
    broker_notify: &mut Option<Arc<Notify>>,
    action: GuiAction,
) {
    match action {
        GuiAction::AddGoal(goal) => {
            let trimmed = goal.trim().to_string();
            if trimmed.is_empty() {
                return;
            }
            if let Err(err) = ctx.ensure_session_started(snap_rx, broker_notify).await {
                ctx.set_banner(format!("Swarm セッション起動失敗: {err}"), true);
                return;
            }
            if let Some(h) = &ctx.active_handle {
                if let Err(err) = h.add_goal(trimmed) {
                    ctx.set_banner(format!("タスク追加失敗: {err}"), true);
                }
            }
        }
        GuiAction::AddQuickRole { role, instruction } => {
            let r = role.trim().to_string();
            let inst = instruction.trim().to_string();
            if r.is_empty() || inst.is_empty() {
                return;
            }
            if let Err(err) = ctx.ensure_session_started(snap_rx, broker_notify).await {
                ctx.set_banner(format!("Swarm セッション起動失敗: {err}"), true);
                return;
            }
            if let Some(h) = &ctx.active_handle {
                if let Err(err) = h.add_quick_role(r, inst) {
                    ctx.set_banner(format!("Quick ロール追加失敗: {err}"), true);
                }
            }
        }
        GuiAction::SetMaxWorkers(n) => {
            let clamped = n.clamp(1, 32);
            ctx.mutate_view(|v| {
                v.max_workers = clamped;
            });
            if let Some(h) = &ctx.active_handle {
                let _ = h.set_max_workers(clamped);
            }
        }
        GuiAction::ResolveApproval { id, approve } => {
            if let Some(broker) = &ctx.active_broker {
                let _ = broker.resolve(id, approve);
            }
            ctx.sync_active_state();
            ctx.refresh_grants();
        }
        GuiAction::ResolveAllApprovals { approve } => {
            if let Some(broker) = &ctx.active_broker {
                let count = broker.resolve_all(approve).len();
                let label = if approve {
                    "一括承認"
                } else {
                    "一括却下"
                };
                ctx.set_banner(format!("{count} 件のリクエストを{label}しました。"), false);
            }
            ctx.sync_active_state();
            ctx.refresh_grants();
        }
        GuiAction::StartOrRestartSession {
            approval_mode,
            dry_run,
            max_workers,
            model,
        } => {
            ctx.stop_current_session(snap_rx, broker_notify).await;
            let chosen_model = if model.trim().is_empty() {
                ctx.cfg.ollama.model.clone()
            } else {
                model.trim().to_string()
            };
            ctx.mutate_view(|v| {
                v.approval_mode = approval_mode;
                v.dry_run = dry_run;
                v.max_workers = max_workers.clamp(1, 32);
                v.active_model = chosen_model;
                v.status_banner = None;
            });
            ctx.verify_seal_and_refresh_policy();
            match ctx.ensure_session_started(snap_rx, broker_notify).await {
                Ok(()) => ctx.set_banner("新しい Swarm セッションを開始しました。", false),
                Err(err) => ctx.set_banner(format!("セッション開始エラー: {err}"), true),
            }
        }
        GuiAction::StopSession => {
            ctx.stop_current_session(snap_rx, broker_notify).await;
            ctx.set_banner("Swarm セッションを停止し、実行ログを保存しました。", false);
        }
        GuiAction::RefreshHealthAndModels => {
            ctx.verify_seal_and_refresh_policy();
            ctx.refresh_ollama_health().await;
        }
        GuiAction::RefreshTier1Grants => {
            ctx.refresh_grants();
        }
        GuiAction::RevokeTier1Grant {
            scoped_site_id,
            code_sha256,
            input_sha256,
        } => match ctx
            .grant_store
            .revoke_grant(&scoped_site_id, &code_sha256, &input_sha256)
        {
            Ok(true) => {
                ctx.refresh_grants();
                ctx.set_banner(
                    format!("Tier-1 降格を取り消しました（次回から Tier-2 確認へ復帰）: {scoped_site_id}"),
                    false,
                );
            }
            Ok(false) => {
                ctx.refresh_grants();
            }
            Err(err) => {
                ctx.set_banner(format!("Tier-1 取り消し失敗: {err}"), true);
            }
        },
        GuiAction::RefreshHistory {
            search_query,
            status_filter,
        } => {
            ctx.last_history_query = search_query;
            ctx.last_history_status = status_filter;
            ctx.refresh_history();
        }
        GuiAction::InspectRun(run_id) => {
            ctx.inspect_run(&run_id);
        }
        GuiAction::RollbackRun { run_id, force } => {
            ctx.rollback_run(&run_id, force);
        }
        GuiAction::CheckCommandPolicy(cmd) => {
            let trimmed = cmd.trim();
            let result = match ctx.policy.evaluate_command(trimmed) {
                CommandDecision::AutoApproved { matched_rules } => format!(
                    "[Command: `{trimmed}`]\n-> TIER-1 AUTO-APPROVED (whitelist: {})",
                    matched_rules.join(", ")
                ),
                CommandDecision::NeedsApproval {
                    reason,
                    matched_rules,
                } => format!(
                    "[Command: `{trimmed}`]\n-> INITIAL TIER-2 (人間の確認が必要)\n   reason   : {reason}\n   whitelist: {}\n   ※承認後は (箇所 + コードツリー + 入力) が不変の間のみ Tier-1 に自動降格",
                    matched_rules.join(", ")
                ),
                CommandDecision::Denied(reason) => format!(
                    "[Command: `{trimmed}`]\n-> TIER-3 BLOCKED IMMEDIATELY\n   reason: {reason}"
                ),
            };
            ctx.mutate_view(|v| {
                v.policy_check_output = result;
            });
        }
        GuiAction::CheckWritePolicy(path) => {
            let trimmed = path.trim();
            let result = match ctx.policy.evaluate_write(trimmed, "") {
                Ok((resolved, WriteDecision::AutoApproved)) => format!(
                    "[Write: `{trimmed}` ({})]\n-> TIER-1 AUTO-APPROVED",
                    resolved.display()
                ),
                Ok((resolved, WriteDecision::NeedsApproval(reason))) => format!(
                    "[Write: `{trimmed}` ({})]\n-> INITIAL TIER-2 (人間の確認が必要)\n   reason: {reason}",
                    resolved.display()
                ),
                Err(err) => format!(
                    "[Write: `{trimmed}`]\n-> TIER-3 BLOCKED IMMEDIATELY\n   reason: {err}"
                ),
            };
            ctx.mutate_view(|v| {
                v.policy_check_output = result;
            });
        }
        GuiAction::ClearBanner => {
            ctx.mutate_view(|v| {
                v.status_banner = None;
            });
        }
    }
}

async fn wait_snapshot_changed(
    rx: &mut Option<watch::Receiver<SwarmSnapshot>>,
) -> std::result::Result<(), ()> {
    match rx {
        Some(r) => r.changed().await.map_err(|_| ()),
        None => std::future::pending().await,
    }
}

async fn wait_broker_notified(notify: &Option<Arc<Notify>>) {
    match notify {
        Some(n) => n.notified().await,
        None => std::future::pending().await,
    }
}

fn default_approval_mode(cfg: &AppConfig) -> ApprovalMode {
    match cfg.agent.approval_policy {
        ApprovalPolicyConfig::AutoSafe => ApprovalMode::AutoSafe,
        ApprovalPolicyConfig::NonInteractive => ApprovalMode::AutoSafeNonInteractive,
        ApprovalPolicyConfig::Prompt => ApprovalMode::PromptAll,
        ApprovalPolicyConfig::Deny => ApprovalMode::DenyShell,
    }
}

fn collect_host_gui_locks(config_path: &Path) -> Vec<(PathBuf, String)> {
    let base_dir = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let items = [
        (
            "Cargo.toml",
            "agent-gui `Cargo.toml` (immutable Layer-1 lock)",
        ),
        (
            "Cargo.lock",
            "agent-gui `Cargo.lock` (immutable Layer-1 lock)",
        ),
        ("src", "agent-gui `src` (immutable Layer-1 lock)"),
        (
            "crates",
            "agent-gui `crates` submodule (immutable Layer-1 lock)",
        ),
        ("target", "agent-gui `target` (immutable Layer-1 lock)"),
        ("data", "agent-gui `data` (immutable Layer-1 lock)"),
        (".git", "agent-gui `.git` (immutable Layer-1 lock)"),
    ];

    items
        .into_iter()
        .map(|(rel, label)| (base_dir.join(rel), label.to_string()))
        .collect()
}

/// UNIX 秒を JST (`HH:MM:SS`) へ変換する軽量ヘルパー
pub fn format_jst_hms(unix_secs: u64) -> String {
    let jst = unix_secs + 9 * 3600;
    let rem = jst % 86_400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

/// UNIX 秒を JST (`YYYY-MM-DD HH:MM:SS`) へ変換する軽量ヘルパー
pub fn format_jst_datetime(unix_secs: u64) -> String {
    let jst = (unix_secs + 9 * 3600) as i64;
    let days = jst.div_euclid(86_400);
    let rem = jst.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let s = rem % 60;
    format!("{year:04}-{month:02}-{d:02} {h:02}:{m:02}:{s:02}")
}
