use crate::bridge::{BridgeView, GuiAction, GuiBridge};
use eframe::egui::{self, Color32, Mesh, Pos2, Rect, RichText, ScrollArea, Stroke, Vec2};
use serde::Deserialize;
use std::collections::{hash_map::DefaultHasher, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const RESCAN_INTERVAL: Duration = Duration::from_millis(2500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactKind {
    TreeGraph,
    VectorSvg,
    RasterImage,
    DataChart,
}

impl ArtifactKind {
    pub fn badge_label(self) -> &'static str {
        match self {
            Self::TreeGraph => "Tree / Graph",
            Self::VectorSvg => "Vector SVG",
            Self::RasterImage => "Image",
            Self::DataChart => "Chart",
        }
    }

    pub fn badge_color(self) -> Color32 {
        match self {
            Self::TreeGraph => Color32::from_rgb(95, 195, 255),
            Self::VectorSvg => Color32::from_rgb(225, 150, 255),
            Self::RasterImage => Color32::from_rgb(100, 225, 155),
            Self::DataChart => Color32::from_rgb(250, 195, 85),
        }
    }
}

#[derive(Debug, Clone)]
pub enum ArtifactSource {
    LiveSwarm {
        origin: String,
    },
    HistoryRun {
        run_id: String,
    },
    WorkspaceFile {
        path: PathBuf,
        modified: Option<SystemTime>,
        size_bytes: u64,
    },
    Scratchpad,
    Sample,
}

impl ArtifactSource {
    pub fn short_label(&self) -> String {
        match self {
            Self::LiveSwarm { origin } => format!("AI応答 ({origin})"),
            Self::HistoryRun { run_id } => format!("履歴 ({run_id})"),
            Self::WorkspaceFile { path, .. } => path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("file")
                .to_string(),
            Self::Scratchpad => "ライブ編集パッド".to_string(),
            Self::Sample => "内蔵サンプル".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct StudioArtifact {
    pub id: String,
    pub title: String,
    pub kind: ArtifactKind,
    pub format_hint: String,
    pub content: String,
    pub source: ArtifactSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudioFilter {
    All,
    Graphs,
    Illustrations,
    Charts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudioPromptKind {
    MermaidTree,
    SvgIllustration,
    RustPngArt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GraphOrientation {
    TopDown,
    LeftRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NodeShape {
    RoundedRect,
    SharpRect,
    Diamond,
    Circle,
}

#[derive(Debug, Clone)]
struct GraphNode {
    id: String,
    label: String,
    shape: NodeShape,
    layer: usize,
    pos: Pos2,
    size: Vec2,
}

#[derive(Debug, Clone)]
struct GraphEdge {
    from: usize,
    to: usize,
    label: String,
    directed: bool,
    dashed: bool,
}

#[derive(Debug, Clone)]
struct ParsedGraph {
    nodes: Vec<GraphNode>,
    edges: Vec<GraphEdge>,
}

struct CachedGraphLayout {
    artifact_id: String,
    content_hash: u64,
    orientation: GraphOrientation,
    graph: ParsedGraph,
}

struct CachedTexture {
    modified: Option<SystemTime>,
    texture: Option<egui::TextureHandle>,
    resolution: [usize; 2],
    error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct ChartSpec {
    #[serde(default)]
    title: String,
    #[serde(default = "default_chart_kind")]
    kind: String,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    series: Vec<ChartSeries>,
}

fn default_chart_kind() -> String {
    "bar".to_string()
}

#[derive(Debug, Clone, Deserialize)]
struct ChartSeries {
    name: String,
    values: Vec<f32>,
}

#[derive(Debug, Clone, Deserialize)]
struct JsonTreeNode {
    #[serde(alias = "label", alias = "title", alias = "id")]
    name: String,
    #[serde(default)]
    children: Vec<JsonTreeNode>,
}

pub struct StudioState {
    pub filter: StudioFilter,
    pub selected_id: Option<String>,
    pub show_gallery_sidebar: bool,
    pub show_launcher_drawer: bool,
    pub watch_dir_input: String,
    pub prompt_subject: String,
    pub prompt_kind: StudioPromptKind,
    pub canvas_zoom: f32,
    pub canvas_pan: Vec2,
    pub graph_orientation: GraphOrientation,
    pub show_checkerboard: bool,
    pub show_source_drawer: bool,
    pub scratchpad_format: String,
    pub scratchpad_text: String,
    dragging_node_idx: Option<usize>,
    file_artifacts: Vec<StudioArtifact>,
    known_file_ids: HashSet<String>,
    initial_scan_done: bool,
    last_scan_instant: Option<Instant>,
    last_scanned_dir: String,
    last_seen_swarm_rev: u64,
    last_auto_selected_live_id: Option<String>,
    cached_graph: Option<CachedGraphLayout>,
    texture_cache: HashMap<PathBuf, CachedTexture>,
    pub notice: Option<(String, bool)>,
}

impl Default for StudioState {
    fn default() -> Self {
        Self {
            filter: StudioFilter::All,
            selected_id: Some("sample:mermaid_arch".to_string()),
            show_gallery_sidebar: true,
            show_launcher_drawer: false,
            watch_dir_input: "outputs".to_string(),
            prompt_subject: "Rust並列AIエージェントのタスク分割ツリーと2層ガードレール".to_string(),
            prompt_kind: StudioPromptKind::MermaidTree,
            canvas_zoom: 1.0_f32,
            canvas_pan: Vec2::ZERO,
            graph_orientation: GraphOrientation::TopDown,
            show_checkerboard: true,
            show_source_drawer: false,
            scratchpad_format: "mermaid".to_string(),
            scratchpad_text: sample_mermaid_source().to_string(),
            dragging_node_idx: None,
            file_artifacts: Vec::new(),
            known_file_ids: HashSet::new(),
            initial_scan_done: false,
            last_scan_instant: None,
            last_scanned_dir: String::new(),
            last_seen_swarm_rev: 0,
            last_auto_selected_live_id: None,
            cached_graph: None,
            texture_cache: HashMap::new(),
            notice: None,
        }
    }
}

pub fn count_available_artifacts(view: &BridgeView, state: &StudioState) -> usize {
    collect_live_and_history_artifacts(view).len() + state.file_artifacts.len()
}

/// 中央ペイン「AI 出力スタジオ」タブのメイン描画エントリ（大画面キャンバス優先構成）
pub fn render_output_studio_tab(
    ui: &mut egui::Ui,
    view: &BridgeView,
    state: &mut StudioState,
    bridge: &GuiBridge,
) {
    let ws_root = PathBuf::from(&view.policy_summary.workspace_root);
    maybe_rescan_workspace_files(&ws_root, view, state, false);

    let mut all_artifacts = collect_live_and_history_artifacts(view);

    // 新しい AI ライブ出力が到着したら自動的にキャンバスへ表示
    if let Some(first_live) = all_artifacts
        .iter()
        .find(|a| matches!(a.source, ArtifactSource::LiveSwarm { .. }))
    {
        if state.last_auto_selected_live_id.as_deref() != Some(first_live.id.as_str()) {
            state.last_auto_selected_live_id = Some(first_live.id.clone());
            state.selected_id = Some(first_live.id.clone());
            state.canvas_zoom = 1.0_f32;
            state.canvas_pan = Vec2::ZERO;
        }
    }

    all_artifacts.extend(state.file_artifacts.clone());
    all_artifacts.push(build_scratchpad_artifact(state));
    all_artifacts.extend(builtin_sample_artifacts());

    if state
        .selected_id
        .as_ref()
        .is_none_or(|id| !all_artifacts.iter().any(|a| &a.id == id))
    {
        state.selected_id = all_artifacts.first().map(|a| a.id.clone());
    }

    let selected = state
        .selected_id
        .as_ref()
        .and_then(|id| all_artifacts.iter().find(|a| &a.id == id))
        .cloned();

    // 1. 上部：1行スリムツールバー（＋開いている場合のみ AI 生成ランチャードロワー）
    egui::TopBottomPanel::top("studio_compact_top_bar")
        .frame(egui::Frame::none())
        .show_inside(ui, |ui| {
            render_studio_top_toolbar(ui, &ws_root, view, state, &all_artifacts, selected.as_ref());

            if state.show_launcher_drawer {
                ui.add_space(6.0);
                render_prompt_launcher_card(ui, state, bridge);
            }

            if let Some((msg, is_err)) = state.notice.clone() {
                ui.add_space(6.0);
                let (bg, border) = if is_err {
                    (
                        Color32::from_rgba_unmultiplied(115, 28, 32, 220),
                        Color32::from_rgb(238, 95, 95),
                    )
                } else {
                    (
                        Color32::from_rgba_unmultiplied(22, 82, 52, 220),
                        Color32::from_rgb(85, 210, 140),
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
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("閉じる").clicked() {
                                        state.notice = None;
                                    }
                                },
                            );
                        });
                    });
            }
            ui.add_space(6.0);
        });

    // 2. 左サイドバー：ギャラリー一覧（開閉トグル可能）
    if state.show_gallery_sidebar {
        egui::SidePanel::left("studio_artifact_list_panel")
            .resizable(true)
            .default_width(240.0)
            .min_width(195.0)
            .max_width(370.0)
            .frame(egui::Frame::none())
            .show_inside(ui, |ui| {
                render_artifact_gallery_sidebar(ui, &ws_root, view, state, &all_artifacts);
            });
    }

    // 3. 右サイドバー：ソース確認 / ライブ編集パネル（横分割にしてキャンバスの縦幅を維持）
    if let Some(ref artifact) = selected {
        if state.show_source_drawer && artifact.kind != ArtifactKind::RasterImage {
            egui::SidePanel::right("studio_source_side_panel")
                .resizable(true)
                .default_width(360.0)
                .min_width(260.0)
                .max_width(620.0)
                .frame(egui::Frame::none())
                .show_inside(ui, |ui| {
                    render_source_editor_panel(ui, state, artifact);
                });
        }
    }

    // 4. 中央：フルサイズ描画キャンバス
    egui::CentralPanel::default()
        .frame(egui::Frame::none())
        .show_inside(ui, |ui| {
            let avail = ui.available_size();
            let canvas_size = Vec2::new(avail.x.max(240.0_f32), avail.y.max(220.0_f32));

            if let Some(artifact) = selected {
                match artifact.kind {
                    ArtifactKind::TreeGraph => {
                        render_tree_graph_canvas(ui, canvas_size, state, &artifact)
                    }
                    ArtifactKind::VectorSvg => {
                        render_svg_canvas(ui, canvas_size, state, &artifact.content)
                    }
                    ArtifactKind::RasterImage => {
                        render_raster_image_canvas(ui, canvas_size, state, &artifact)
                    }
                    ArtifactKind::DataChart => {
                        render_data_chart_canvas(ui, canvas_size, &artifact.content)
                    }
                }
            } else {
                studio_card(ui, |ui| {
                    ui.label("表示するツリー・グラフまたはイラストを選択してください。");
                });
            }
        });
}

// ============================================================================
// スリムツールバー・生成ランチャー・ギャラリー・横分割ソースエディタ
// ============================================================================

fn render_studio_top_toolbar(
    ui: &mut egui::Ui,
    ws_root: &Path,
    view: &BridgeView,
    state: &mut StudioState,
    all_artifacts: &[StudioArtifact],
    selected: Option<&StudioArtifact>,
) {
    studio_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;

            if mini_tab(
                ui,
                state.show_gallery_sidebar,
                &format!("ギャラリー ({})", all_artifacts.len()),
                Color32::from_rgb(70, 155, 245),
            ) {
                state.show_gallery_sidebar = !state.show_gallery_sidebar;
            }

            // ギャラリーを閉じていても即座に切り替えられるクイック選択コンボ
            let current_title = selected
                .map(|a| format!("[{}] {}", a.kind.badge_label(), a.title))
                .unwrap_or_else(|| "選択なし".to_string());
            let current_short: String = current_title.chars().take(30).collect();
            ui.push_id("studio_quick_select_combo", |ui| {
                egui::ComboBox::from_label("")
                    .selected_text(current_short)
                    .width(215.0)
                    .show_ui(ui, |ui| {
                        for art in all_artifacts {
                            let is_sel = state.selected_id.as_deref() == Some(art.id.as_str());
                            let label = format!(
                                "[{}] {} ({})",
                                art.kind.badge_label(),
                                art.title,
                                art.source.short_label()
                            );
                            if ui.selectable_label(is_sel, label).clicked() {
                                state.selected_id = Some(art.id.clone());
                                state.canvas_zoom = 1.0_f32;
                                state.canvas_pan = Vec2::ZERO;
                            }
                        }
                    });
            });

            if mini_tab(
                ui,
                state.show_launcher_drawer,
                "＋ AI新規生成",
                Color32::from_rgb(185, 125, 250),
            ) {
                state.show_launcher_drawer = !state.show_launcher_drawer;
            }

            ui.separator();

            if ui.small_button("－").clicked() {
                state.canvas_zoom = (state.canvas_zoom - 0.15_f32).clamp(0.25_f32, 4.0_f32);
            }
            if ui
                .small_button(format!("{:.0}%", state.canvas_zoom * 100.0_f32))
                .on_hover_text("クリックで 100% & 中央位置にリセット")
                .clicked()
            {
                state.canvas_zoom = 1.0_f32;
                state.canvas_pan = Vec2::ZERO;
            }
            if ui.small_button("＋").clicked() {
                state.canvas_zoom = (state.canvas_zoom + 0.15_f32).clamp(0.25_f32, 4.0_f32);
            }
            if ui.small_button("フィット").clicked() {
                state.canvas_zoom = 1.0_f32;
                state.canvas_pan = Vec2::ZERO;
            }

            if let Some(artifact) = selected {
                if artifact.kind == ArtifactKind::TreeGraph {
                    ui.separator();
                    let is_td = state.graph_orientation == GraphOrientation::TopDown;
                    if mini_tab(ui, is_td, "縦 (TD)", Color32::from_rgb(70, 155, 245)) {
                        state.graph_orientation = GraphOrientation::TopDown;
                        state.cached_graph = None;
                    }
                    if mini_tab(ui, !is_td, "横 (LR)", Color32::from_rgb(70, 155, 245)) {
                        state.graph_orientation = GraphOrientation::LeftRight;
                        state.cached_graph = None;
                    }
                    if ui
                        .small_button("再整列")
                        .on_hover_text("ドラッグ移動したノード位置を初期ツリー配置に戻します")
                        .clicked()
                    {
                        state.cached_graph = None;
                        state.canvas_pan = Vec2::ZERO;
                    }
                }

                if matches!(
                    artifact.kind,
                    ArtifactKind::RasterImage | ArtifactKind::VectorSvg
                ) {
                    ui.separator();
                    ui.checkbox(&mut state.show_checkerboard, "背景格子");
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if artifact.kind != ArtifactKind::RasterImage {
                        if mini_tab(
                            ui,
                            state.show_source_drawer,
                            "ソース編集",
                            Color32::from_rgb(95, 190, 245),
                        ) {
                            state.show_source_drawer = !state.show_source_drawer;
                        }
                        if !matches!(artifact.source, ArtifactSource::WorkspaceFile { .. })
                            && ui
                                .small_button("outputs/ 保存")
                                .on_hover_text("ワークスペースの outputs/ フォルダへ保存します")
                                .clicked()
                        {
                            save_text_artifact_to_outputs(ws_root, view, state, artifact);
                        }
                    }
                });
            }
        });
    });
}

fn render_prompt_launcher_card(ui: &mut egui::Ui, state: &mut StudioState, bridge: &GuiBridge) {
    studio_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new("AI ビジュアル生成:").strong());

            if mini_tab(
                ui,
                state.prompt_kind == StudioPromptKind::MermaidTree,
                "ツリー / DAG グラフ",
                Color32::from_rgb(70, 155, 245),
            ) {
                state.prompt_kind = StudioPromptKind::MermaidTree;
                state.prompt_subject =
                    "Rust並列AIエージェントのタスク分割ツリーと2層ガードレール".to_string();
            }
            if mini_tab(
                ui,
                state.prompt_kind == StudioPromptKind::SvgIllustration,
                "ベクターイラスト (SVG)",
                Color32::from_rgb(205, 130, 250),
            ) {
                state.prompt_kind = StudioPromptKind::SvgIllustration;
                state.prompt_subject =
                    "星空の下の超高圧変電所と光るAIネットワークのフラットイラスト".to_string();
            }
            if mini_tab(
                ui,
                state.prompt_kind == StudioPromptKind::RustPngArt,
                "高精細 画像生成 (マンデルブロ等・Rust実行)",
                Color32::from_rgb(90, 210, 145),
            ) {
                state.prompt_kind = StudioPromptKind::RustPngArt;
                state.prompt_subject =
                    "マンデルブロ集合の鮮やかなカラーグラデーション画像 (800x520)".to_string();
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("▲ 閉じる").clicked() {
                    state.show_launcher_drawer = false;
                }
            });
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("テーマ:");
            let desired_w = (ui.available_width() - 175.0_f32).max(160.0_f32);
            let resp = ui.add(
                egui::TextEdit::singleline(&mut state.prompt_subject)
                    .desired_width(desired_w)
                    .hint_text("描きたいツリー構造・グラフ・イラストのテーマを入力..."),
            );
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let can_send = !state.prompt_subject.trim().is_empty();

            if (ui
                .add_enabled(
                    can_send,
                    egui::Button::new(RichText::new("AI に生成させる").strong()),
                )
                .clicked()
                || enter)
                && can_send
            {
                dispatch_visual_prompt(state, bridge);
                state.show_launcher_drawer = false;
            }
        });
    });
}

fn dispatch_visual_prompt(state: &mut StudioState, bridge: &GuiBridge) {
    let theme = state.prompt_subject.trim();
    if theme.is_empty() {
        return;
    }
    match state.prompt_kind {
        StudioPromptKind::MermaidTree => {
            let instruction = format!(
                "テーマ「{theme}」について、階層関係や処理フローがひと目で分かる Mermaid 図を作成してください。\n\
                 必ず回答内に ```mermaid コードブロック（`graph TD` または `graph LR`）を1つ含め、各ノードには日本語ラベル（例: `A[親ノード] --> B(子ノード)`、`C{{分岐}}`）を付けてください。ファイル作成やコマンド実行は不要です。"
            );
            bridge.send(GuiAction::AddQuickRole {
                role: "GraphArchitect".to_string(),
                instruction,
            });
            state.notice = Some((
                "GraphArchitect ロールを投入しました。応答が届くと自動でキャンバスへ描画されます。"
                    .to_string(),
                false,
            ));
        }
        StudioPromptKind::SvgIllustration => {
            let instruction = format!(
                "テーマ「{theme}」のカラーベクターイラストを SVG で描いてください。\n\
                 必ず回答内に ```svg コードブロックを1つ出力し、`<svg viewBox=\"0 0 800 500\" width=\"800\" height=\"500\">` をルートにして、\
                 `<defs><linearGradient>` によるグラデーションや `<rect>`, `<circle>`, `<ellipse>`, `<polygon>`, `<path>`, `<line>`, `<text>` を組み合わせて視覚的に美しいイラストに仕上げてください。ツール実行は不要です。"
            );
            bridge.send(GuiAction::AddQuickRole {
                role: "SvgIllustrator".to_string(),
                instruction,
            });
            state.notice = Some((
                "SvgIllustrator ロールを投入しました。完了するとキャンバスにイラストが描画されます。"
                    .to_string(),
                false,
            ));
        }
        StudioPromptKind::RustPngArt => {
            let slug = unix_timestamp_secs() % 100_000;
            let instruction = format!(
                "テーマ「{theme}」のカラー画像（800x520 ピクセル、バイナリ PPM P6 形式）を生成する外部クレート不要の純 Rust プログラムを `examples/art_gen`（`Cargo.toml` と `src/main.rs`）に作成し、`cargo run --release --manifest-path examples/art_gen/Cargo.toml` を実行してワークスペース内の `outputs/ai_art_{slug}.ppm`（`outputs` フォルダも `std::fs::create_dir_all(\"outputs\")` で自動作成）へ書き出してください。"
            );
            bridge.send(GuiAction::AddQuickRole {
                role: "ArtGenerator".to_string(),
                instruction,
            });
            state.notice = Some((
                format!(
                    "ArtGenerator ロールを投入しました。Tier-2 承認後に `outputs/ai_art_{slug}.ppm` が生成されると自動表示されます。"
                ),
                false,
            ));
        }
    }
}

fn render_artifact_gallery_sidebar(
    ui: &mut egui::Ui,
    ws_root: &Path,
    view: &BridgeView,
    state: &mut StudioState,
    all_artifacts: &[StudioArtifact],
) {
    studio_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("監視フォルダ").small().strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("隠す").clicked() {
                    state.show_gallery_sidebar = false;
                }
            });
        });
        ui.add_space(3.0);
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 56.0_f32).max(80.0_f32);
            ui.add(
                egui::TextEdit::singleline(&mut state.watch_dir_input)
                    .desired_width(w)
                    .hint_text("outputs..."),
            )
            .on_hover_text("相対パス（既定: outputs）または外部画像出力フォルダの絶対パス");
            if ui.small_button("更新").clicked() {
                maybe_rescan_workspace_files(ws_root, view, state, true);
            }
        });

        ui.add_space(6.0);
        let accent = Color32::from_rgb(70, 155, 245);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            if mini_tab(ui, state.filter == StudioFilter::All, "全", accent) {
                state.filter = StudioFilter::All;
            }
            if mini_tab(ui, state.filter == StudioFilter::Graphs, "図/木", accent) {
                state.filter = StudioFilter::Graphs;
            }
            if mini_tab(
                ui,
                state.filter == StudioFilter::Illustrations,
                "画像/SVG",
                accent,
            ) {
                state.filter = StudioFilter::Illustrations;
            }
            if mini_tab(ui, state.filter == StudioFilter::Charts, "統計", accent) {
                state.filter = StudioFilter::Charts;
            }
        });

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(4.0);

        ui.push_id("studio_gallery_scroll", |ui| {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for art in all_artifacts {
                        if !matches_studio_filter(art.kind, state.filter) {
                            continue;
                        }
                        let is_sel = state.selected_id.as_deref() == Some(art.id.as_str());
                        let badge_col = art.kind.badge_color();
                        let bg = if is_sel {
                            Color32::from_rgba_unmultiplied(
                                badge_col.r(),
                                badge_col.g(),
                                badge_col.b(),
                                42,
                            )
                        } else {
                            Color32::from_rgb(32, 38, 49)
                        };
                        let border = if is_sel {
                            Stroke::new(1.6_f32, badge_col)
                        } else {
                            Stroke::new(1.0_f32, Color32::from_rgb(54, 66, 84))
                        };

                        let card_resp = egui::Frame::none()
                            .fill(bg)
                            .stroke(border)
                            .rounding(egui::Rounding::same(6.0_f32))
                            .inner_margin(egui::Margin::symmetric(8.0_f32, 6.0_f32))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(art.kind.badge_label())
                                            .small()
                                            .strong()
                                            .color(badge_col),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(art.source.short_label())
                                                    .small()
                                                    .color(Color32::from_rgb(150, 164, 184)),
                                            );
                                        },
                                    );
                                });
                                let title_prev: String = art.title.chars().take(28).collect();
                                ui.label(RichText::new(title_prev).small().strong());
                            })
                            .response
                            .interact(egui::Sense::click());

                        if card_resp.clicked() {
                            state.selected_id = Some(art.id.clone());
                            state.canvas_zoom = 1.0_f32;
                            state.canvas_pan = Vec2::ZERO;
                        }
                        ui.add_space(5.0);
                    }
                });
        });
    });
}

fn render_source_editor_panel(
    ui: &mut egui::Ui,
    state: &mut StudioState,
    artifact: &StudioArtifact,
) {
    studio_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new("ソース表示 / ライブ編集").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("閉じる").clicked() {
                    state.show_source_drawer = false;
                }
            });
        });
        ui.add_space(4.0);

        if matches!(artifact.source, ArtifactSource::Scratchpad) {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                for (fmt, label) in [
                    ("mermaid", "Mermaid"),
                    ("tree", "Tree"),
                    ("svg", "SVG"),
                    ("chart", "Chart"),
                ] {
                    if mini_tab(
                        ui,
                        state.scratchpad_format == fmt,
                        label,
                        Color32::from_rgb(70, 155, 245),
                    ) {
                        state.scratchpad_format = fmt.to_string();
                        state.scratchpad_text = match fmt {
                            "svg" => sample_svg_source().to_string(),
                            "tree" => sample_tree_source().to_string(),
                            "chart" => sample_chart_source().to_string(),
                            _ => sample_mermaid_source().to_string(),
                        };
                        state.cached_graph = None;
                    }
                }
            });
            ui.add_space(6.0);
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut state.scratchpad_text)
                            .code_editor()
                            .desired_rows(22)
                            .desired_width(f32::INFINITY),
                    );
                });
        } else {
            ui.horizontal(|ui| {
                if ui.button("編集パッドへ複製して書き換える").clicked() {
                    state.scratchpad_format = artifact.format_hint.clone();
                    state.scratchpad_text = artifact.content.clone();
                    state.selected_id = Some("scratchpad:live".to_string());
                }
            });
            ui.add_space(6.0);
            ui.push_id("artifact_readonly_source", |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut preview = artifact.content.clone();
                        ui.add_enabled(
                            false,
                            egui::TextEdit::multiline(&mut preview)
                                .code_editor()
                                .desired_rows(22)
                                .desired_width(f32::INFINITY),
                        );
                    });
            });
        }
    });
}

fn matches_studio_filter(kind: ArtifactKind, filter: StudioFilter) -> bool {
    match filter {
        StudioFilter::All => true,
        StudioFilter::Graphs => kind == ArtifactKind::TreeGraph,
        StudioFilter::Illustrations => {
            matches!(kind, ArtifactKind::VectorSvg | ArtifactKind::RasterImage)
        }
        StudioFilter::Charts => kind == ArtifactKind::DataChart,
    }
}

// ============================================================================
// 1. インタラクティブ ツリー / DAG グラフ レンダラ
// ============================================================================

fn render_tree_graph_canvas(
    ui: &mut egui::Ui,
    canvas_size: Vec2,
    state: &mut StudioState,
    artifact: &StudioArtifact,
) {
    let mut hasher = DefaultHasher::new();
    artifact.content.hash(&mut hasher);
    let content_hash = hasher.finish();

    let needs_rebuild = state.cached_graph.as_ref().is_none_or(|c| {
        c.artifact_id != artifact.id
            || c.content_hash != content_hash
            || c.orientation != state.graph_orientation
    });

    if needs_rebuild {
        let mut parsed = parse_any_graph(&artifact.format_hint, &artifact.content);
        layout_hierarchical_graph(&mut parsed, state.graph_orientation);
        state.cached_graph = Some(CachedGraphLayout {
            artifact_id: artifact.id.clone(),
            content_hash,
            orientation: state.graph_orientation,
            graph: parsed,
        });
        state.dragging_node_idx = None;
    }

    let (resp, painter) = ui.allocate_painter(canvas_size, egui::Sense::click_and_drag());
    let rect = resp.rect;

    painter.rect_filled(
        rect,
        egui::Rounding::same(8.0_f32),
        Color32::from_rgb(15, 18, 24),
    );
    draw_dot_grid(&painter, rect, state.canvas_pan, state.canvas_zoom);
    painter.rect_stroke(
        rect,
        egui::Rounding::same(8.0_f32),
        Stroke::new(1.0_f32, Color32::from_rgb(56, 68, 88)),
    );

    if resp.hovered() {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.5_f32 {
            let factor = (1.0_f32 + scroll_y * 0.0015_f32).clamp(0.85_f32, 1.18_f32);
            state.canvas_zoom = (state.canvas_zoom * factor).clamp(0.25_f32, 4.0_f32);
        }
    }

    let Some(cache) = &mut state.cached_graph else {
        return;
    };
    let graph = &mut cache.graph;

    if graph.nodes.is_empty() {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "表示可能なノードが見つかりませんでした（「ソース編集」から構文を確認できます）",
            egui::TextStyle::Body.resolve(ui.style()),
            Color32::GRAY,
        );
        return;
    }

    let zoom = state.canvas_zoom;
    let origin = rect.center() + state.canvas_pan;

    if resp.drag_started() {
        if let Some(pointer) = resp.interact_pointer_pos() {
            state.dragging_node_idx = graph.nodes.iter().enumerate().rev().find_map(|(idx, n)| {
                let screen_rect =
                    Rect::from_center_size(origin + n.pos.to_vec2() * zoom, n.size * zoom);
                screen_rect.contains(pointer).then_some(idx)
            });
        }
    }
    if resp.dragged() {
        let delta = resp.drag_delta();
        if let Some(idx) = state.dragging_node_idx {
            if let Some(node) = graph.nodes.get_mut(idx) {
                node.pos += delta / zoom;
            }
        } else {
            state.canvas_pan += delta;
        }
    }
    if resp.drag_stopped() {
        state.dragging_node_idx = None;
    }

    let is_td = state.graph_orientation == GraphOrientation::TopDown;

    for edge in &graph.edges {
        let (Some(src), Some(dst)) = (graph.nodes.get(edge.from), graph.nodes.get(edge.to)) else {
            continue;
        };
        let src_c = origin + src.pos.to_vec2() * zoom;
        let dst_c = origin + dst.pos.to_vec2() * zoom;
        let src_half = src.size * (0.5_f32 * zoom);
        let dst_half = dst.size * (0.5_f32 * zoom);

        let (p0, p3, c1, c2) = if is_td {
            let start = Pos2::new(src_c.x, src_c.y + src_half.y);
            let end = Pos2::new(dst_c.x, dst_c.y - dst_half.y);
            let bend = ((end.y - start.y).abs() * 0.45_f32).max(24.0_f32 * zoom);
            (
                start,
                end,
                Pos2::new(start.x, start.y + bend),
                Pos2::new(end.x, end.y - bend),
            )
        } else {
            let start = Pos2::new(src_c.x + src_half.x, src_c.y);
            let end = Pos2::new(dst_c.x - dst_half.x, dst_c.y);
            let bend = ((end.x - start.x).abs() * 0.45_f32).max(24.0_f32 * zoom);
            (
                start,
                end,
                Pos2::new(start.x + bend, start.y),
                Pos2::new(end.x - bend, end.y),
            )
        };

        let edge_col = if edge.dashed {
            Color32::from_rgb(135, 155, 185)
        } else {
            Color32::from_rgb(100, 175, 240)
        };
        let stroke = Stroke::new((1.8_f32 * zoom).clamp(1.0_f32, 3.5_f32), edge_col);
        let pts = sample_cubic_bezier(p0, c1, c2, p3, 18);

        if edge.dashed {
            for seg in pts.chunks(2) {
                if seg.len() == 2 {
                    painter.line_segment([seg[0], seg[1]], stroke);
                }
            }
        } else {
            painter.add(egui::Shape::line(pts.clone(), stroke));
        }

        if edge.directed && pts.len() >= 2 {
            let prev = pts[pts.len() - 2];
            draw_arrow_head(
                &painter,
                prev,
                p3,
                edge_col,
                (7.5_f32 * zoom).clamp(4.5_f32, 14.0_f32),
            );
        }

        if !edge.label.is_empty() {
            let mid = pts[pts.len() / 2];
            let font = egui::FontId::proportional((11.5_f32 * zoom).clamp(9.0_f32, 18.0_f32));
            let galley =
                painter.layout_no_wrap(edge.label.clone(), font, Color32::from_rgb(220, 230, 245));
            let pill = Rect::from_center_size(mid, galley.size() + Vec2::new(10.0_f32, 4.0_f32));
            painter.rect_filled(
                pill,
                egui::Rounding::same(4.0_f32),
                Color32::from_rgba_unmultiplied(20, 26, 36, 230),
            );
            painter.rect_stroke(
                pill,
                egui::Rounding::same(4.0_f32),
                Stroke::new(1.0_f32, Color32::from_rgb(70, 90, 120)),
            );
            painter.galley(
                Pos2::new(
                    mid.x - galley.size().x * 0.5_f32,
                    mid.y - galley.size().y * 0.5_f32,
                ),
                galley,
                Color32::from_rgb(220, 230, 245),
            );
        }
    }

    let palette = [
        Color32::from_rgb(80, 175, 250),
        Color32::from_rgb(95, 210, 150),
        Color32::from_rgb(240, 185, 75),
        Color32::from_rgb(195, 145, 250),
        Color32::from_rgb(245, 125, 145),
    ];

    let pointer_pos = ui.input(|i| i.pointer.hover_pos());
    for (idx, node) in graph.nodes.iter().enumerate() {
        let center = origin + node.pos.to_vec2() * zoom;
        let size = node.size * zoom;
        let n_rect = Rect::from_center_size(center, size);
        let accent = palette[node.layer % palette.len()];
        let is_hovered = pointer_pos.is_some_and(|p| n_rect.contains(p));
        let is_dragged = state.dragging_node_idx == Some(idx);

        let fill = if is_dragged || is_hovered {
            Color32::from_rgb(38, 48, 66)
        } else {
            Color32::from_rgb(26, 33, 45)
        };
        let border_w = if is_dragged || is_hovered {
            2.2_f32
        } else {
            1.4_f32
        };
        let stroke = Stroke::new(border_w, accent);

        match node.shape {
            NodeShape::SharpRect => {
                painter.rect_filled(n_rect, egui::Rounding::same(4.0_f32 * zoom), fill);
                painter.rect_stroke(n_rect, egui::Rounding::same(4.0_f32 * zoom), stroke);
            }
            NodeShape::RoundedRect => {
                painter.rect_filled(n_rect, egui::Rounding::same(12.0_f32 * zoom), fill);
                painter.rect_stroke(n_rect, egui::Rounding::same(12.0_f32 * zoom), stroke);
            }
            NodeShape::Circle => {
                let rad = size.x.max(size.y) * 0.5_f32;
                painter.circle(center, rad, fill, stroke);
            }
            NodeShape::Diamond => {
                let pts = vec![
                    Pos2::new(center.x, n_rect.min.y - 4.0_f32 * zoom),
                    Pos2::new(n_rect.max.x + 8.0_f32 * zoom, center.y),
                    Pos2::new(center.x, n_rect.max.y + 4.0_f32 * zoom),
                    Pos2::new(n_rect.min.x - 8.0_f32 * zoom, center.y),
                ];
                painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
            }
        }

        let font = egui::FontId::proportional((13.0_f32 * zoom).clamp(9.0_f32, 22.0_f32));
        let galley = painter.layout_no_wrap(node.label.clone(), font, Color32::WHITE);
        painter.galley(
            Pos2::new(
                center.x - galley.size().x * 0.5_f32,
                center.y - galley.size().y * 0.5_f32,
            ),
            galley,
            Color32::WHITE,
        );
    }

    let info = format!(
        "Nodes: {} | Edges: {}  (ノードドラッグ: 個別移動 / 背景ドラッグ: 視点移動 / ホイール: ズーム)",
        graph.nodes.len(),
        graph.edges.len()
    );
    painter.text(
        Pos2::new(rect.min.x + 12.0_f32, rect.max.y - 10.0_f32),
        egui::Align2::LEFT_BOTTOM,
        info,
        egui::TextStyle::Small.resolve(ui.style()),
        Color32::from_rgb(135, 150, 175),
    );
}

// ============================================================================
// 2. ラスター画像ビューア (PNG / BMP / PPM / ICO 等)
// ============================================================================

fn render_raster_image_canvas(
    ui: &mut egui::Ui,
    canvas_size: Vec2,
    state: &mut StudioState,
    artifact: &StudioArtifact,
) {
    let ArtifactSource::WorkspaceFile {
        path,
        modified,
        size_bytes,
    } = &artifact.source
    else {
        return;
    };

    let reload = state
        .texture_cache
        .get(path)
        .is_none_or(|c| c.modified != *modified);

    if reload {
        let entry = match image::open(path) {
            Ok(dyn_img) => {
                let rgba = dyn_img.to_rgba8();
                let w = rgba.width() as usize;
                let h = rgba.height() as usize;
                let color_img = egui::ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw());
                let tex = ui.ctx().load_texture(
                    path.display().to_string(),
                    color_img,
                    egui::TextureOptions::LINEAR,
                );
                CachedTexture {
                    modified: *modified,
                    texture: Some(tex),
                    resolution: [w, h],
                    error: None,
                }
            }
            Err(err) => CachedTexture {
                modified: *modified,
                texture: None,
                resolution: [0, 0],
                error: Some(format!("画像デコード失敗: {err}")),
            },
        };
        state.texture_cache.insert(path.clone(), entry);
    }

    let (resp, painter) = ui.allocate_painter(canvas_size, egui::Sense::click_and_drag());
    let rect = resp.rect;

    painter.rect_filled(
        rect,
        egui::Rounding::same(8.0_f32),
        Color32::from_rgb(15, 18, 24),
    );
    if resp.dragged() {
        state.canvas_pan += resp.drag_delta();
    }
    if resp.hovered() {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.5_f32 {
            let factor = (1.0_f32 + scroll_y * 0.0015_f32).clamp(0.85_f32, 1.18_f32);
            state.canvas_zoom = (state.canvas_zoom * factor).clamp(0.25_f32, 5.0_f32);
        }
    }

    if let Some(cached) = state.texture_cache.get(path) {
        if let Some(tex) = &cached.texture {
            let [w, h] = cached.resolution;
            let avail = rect.shrink(16.0_f32).size();
            let base_scale = (avail.x / w.max(1) as f32)
                .min(avail.y / h.max(1) as f32)
                .min(1.0_f32);
            let draw_size = Vec2::new(w as f32, h as f32) * (base_scale * state.canvas_zoom);
            let img_rect = Rect::from_center_size(rect.center() + state.canvas_pan, draw_size);

            if state.show_checkerboard {
                draw_checkerboard(&painter, img_rect.intersect(rect));
            }

            painter.image(
                tex.id(),
                img_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0_f32, 1.0_f32)),
                Color32::WHITE,
            );
            painter.rect_stroke(
                img_rect,
                egui::Rounding::ZERO,
                Stroke::new(1.0_f32, Color32::from_rgb(75, 90, 115)),
            );

            let meta = format!(
                "{}  |  {} x {} px  |  {:.1} KB",
                path.display(),
                w,
                h,
                *size_bytes as f64 / 1024.0
            );
            painter.text(
                Pos2::new(rect.min.x + 12.0_f32, rect.max.y - 10.0_f32),
                egui::Align2::LEFT_BOTTOM,
                meta,
                egui::TextStyle::Small.resolve(ui.style()),
                Color32::from_rgb(155, 170, 195),
            );
        } else if let Some(err) = &cached.error {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                err,
                egui::TextStyle::Body.resolve(ui.style()),
                Color32::from_rgb(245, 105, 105),
            );
        }
    }

    painter.rect_stroke(
        rect,
        egui::Rounding::same(8.0_f32),
        Stroke::new(1.0_f32, Color32::from_rgb(56, 68, 88)),
    );
}

// ============================================================================
// 3. 軽量 SVG ベクターイラスト レンダラ
// ============================================================================

#[derive(Clone)]
struct SvgGradient {
    vertical: bool,
    start_col: Color32,
    end_col: Color32,
}

fn render_svg_canvas(ui: &mut egui::Ui, canvas_size: Vec2, state: &mut StudioState, svg_src: &str) {
    let (resp, painter) = ui.allocate_painter(canvas_size, egui::Sense::click_and_drag());
    let rect = resp.rect;

    painter.rect_filled(
        rect,
        egui::Rounding::same(8.0_f32),
        Color32::from_rgb(15, 18, 24),
    );
    if resp.dragged() {
        state.canvas_pan += resp.drag_delta();
    }
    if resp.hovered() {
        let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.5_f32 {
            let factor = (1.0_f32 + scroll_y * 0.0015_f32).clamp(0.85_f32, 1.18_f32);
            state.canvas_zoom = (state.canvas_zoom * factor).clamp(0.25_f32, 4.0_f32);
        }
    }

    let (vb_min, vb_size) = extract_svg_viewbox(svg_src);
    let avail = rect.shrink(16.0_f32).size();
    let fit_scale = (avail.x / vb_size.x.max(1.0_f32)).min(avail.y / vb_size.y.max(1.0_f32));
    let scale = fit_scale * state.canvas_zoom;
    let stage_rect = Rect::from_center_size(rect.center() + state.canvas_pan, vb_size * scale);

    if state.show_checkerboard {
        draw_checkerboard(&painter, stage_rect.intersect(rect));
    } else {
        painter.rect_filled(
            stage_rect,
            egui::Rounding::ZERO,
            Color32::from_rgb(20, 24, 32),
        );
    }

    let stage_painter = painter.with_clip_rect(stage_rect.intersect(rect));
    let map_pt = |x: f32, y: f32| -> Pos2 {
        Pos2::new(
            stage_rect.min.x + (x - vb_min.x) * scale,
            stage_rect.min.y + (y - vb_min.y) * scale,
        )
    };

    let gradients = parse_svg_gradients(svg_src);
    let elements = tokenize_svg_elements(svg_src);

    for (tag, attrs, inner_text) in elements {
        let opacity = attr_f32(&attrs, "opacity").unwrap_or(1.0_f32);
        let fill_op = attr_f32(&attrs, "fill-opacity").unwrap_or(1.0_f32) * opacity;
        let stroke_op = attr_f32(&attrs, "stroke-opacity").unwrap_or(1.0_f32) * opacity;

        let fill_raw = attrs.get("fill").map(String::as_str);
        let grad_ref = fill_raw
            .and_then(|v| v.strip_prefix("url(#"))
            .and_then(|v| v.strip_suffix(')'))
            .and_then(|id| gradients.get(id));

        let fill_col = match fill_raw {
            Some("none") | Some("transparent") => None,
            Some(v) if v.starts_with("url(#") => {
                grad_ref.map(|g| apply_alpha(g.start_col, fill_op))
            }
            Some(v) => parse_svg_color(v).map(|c| apply_alpha(c, fill_op)),
            None => {
                if tag == "line" || tag == "polyline" {
                    None
                } else {
                    Some(apply_alpha(Color32::WHITE, fill_op))
                }
            }
        };

        let stroke_col = attrs
            .get("stroke")
            .filter(|v| v.as_str() != "none" && v.as_str() != "transparent")
            .and_then(|v| parse_svg_color(v))
            .map(|c| apply_alpha(c, stroke_op));
        let stroke_w = attr_f32(&attrs, "stroke-width").unwrap_or(1.5_f32) * scale;
        let stroke = stroke_col
            .map(|c| Stroke::new(stroke_w.max(0.8_f32), c))
            .unwrap_or(Stroke::NONE);

        match tag.as_str() {
            "rect" => {
                let x = attr_f32(&attrs, "x").unwrap_or(0.0_f32);
                let y = attr_f32(&attrs, "y").unwrap_or(0.0_f32);
                let w = attr_f32(&attrs, "width").unwrap_or(0.0_f32);
                let h = attr_f32(&attrs, "height").unwrap_or(0.0_f32);
                if w <= 0.0_f32 || h <= 0.0_f32 {
                    continue;
                }
                let r = Rect::from_min_max(map_pt(x, y), map_pt(x + w, y + h));
                let rx = attr_f32(&attrs, "rx")
                    .or_else(|| attr_f32(&attrs, "ry"))
                    .unwrap_or(0.0_f32)
                    * scale;
                if let Some(g) = grad_ref {
                    draw_gradient_rect(
                        &stage_painter,
                        r,
                        apply_alpha(g.start_col, fill_op),
                        apply_alpha(g.end_col, fill_op),
                        g.vertical,
                    );
                } else if let Some(fc) = fill_col {
                    stage_painter.rect_filled(r, egui::Rounding::same(rx), fc);
                }
                if stroke != Stroke::NONE {
                    stage_painter.rect_stroke(r, egui::Rounding::same(rx), stroke);
                }
            }
            "circle" => {
                let cx = attr_f32(&attrs, "cx").unwrap_or(0.0_f32);
                let cy = attr_f32(&attrs, "cy").unwrap_or(0.0_f32);
                let r = attr_f32(&attrs, "r").unwrap_or(0.0_f32) * scale;
                if r > 0.0_f32 {
                    stage_painter.circle(
                        map_pt(cx, cy),
                        r,
                        fill_col.unwrap_or(Color32::TRANSPARENT),
                        stroke,
                    );
                }
            }
            "ellipse" => {
                let cx = attr_f32(&attrs, "cx").unwrap_or(0.0_f32);
                let cy = attr_f32(&attrs, "cy").unwrap_or(0.0_f32);
                let rx = attr_f32(&attrs, "rx").unwrap_or(0.0_f32);
                let ry = attr_f32(&attrs, "ry").unwrap_or(0.0_f32);
                if rx > 0.0_f32 && ry > 0.0_f32 {
                    let pts: Vec<Pos2> = (0..36)
                        .map(|i| {
                            let ang = (i as f32 / 36.0_f32) * std::f32::consts::TAU;
                            map_pt(cx + rx * ang.cos(), cy + ry * ang.sin())
                        })
                        .collect();
                    draw_svg_polygon(&stage_painter, &pts, fill_col, stroke, true);
                }
            }
            "line" => {
                let x1 = attr_f32(&attrs, "x1").unwrap_or(0.0_f32);
                let y1 = attr_f32(&attrs, "y1").unwrap_or(0.0_f32);
                let x2 = attr_f32(&attrs, "x2").unwrap_or(0.0_f32);
                let y2 = attr_f32(&attrs, "y2").unwrap_or(0.0_f32);
                if stroke != Stroke::NONE {
                    stage_painter.line_segment([map_pt(x1, y1), map_pt(x2, y2)], stroke);
                }
            }
            "polyline" | "polygon" => {
                if let Some(raw_pts) = attrs.get("points") {
                    let nums = parse_float_list(raw_pts);
                    let pts: Vec<Pos2> = nums.chunks_exact(2).map(|c| map_pt(c[0], c[1])).collect();
                    let closed = tag == "polygon";
                    draw_svg_polygon(
                        &stage_painter,
                        &pts,
                        if closed { fill_col } else { None },
                        stroke,
                        closed,
                    );
                }
            }
            "path" => {
                if let Some(d) = attrs.get("d") {
                    for (sub_pts, closed) in parse_svg_path_subpaths(d) {
                        let mapped: Vec<Pos2> =
                            sub_pts.into_iter().map(|(x, y)| map_pt(x, y)).collect();
                        draw_svg_polygon(
                            &stage_painter,
                            &mapped,
                            if closed { fill_col } else { None },
                            stroke,
                            closed,
                        );
                    }
                }
            }
            "text" => {
                let txt = inner_text.trim();
                if !txt.is_empty() {
                    let x = attr_f32(&attrs, "x").unwrap_or(0.0_f32);
                    let y = attr_f32(&attrs, "y").unwrap_or(0.0_f32);
                    let fs = (attr_f32(&attrs, "font-size").unwrap_or(16.0_f32) * scale)
                        .clamp(8.0_f32, 64.0_f32);
                    let anchor = match attrs.get("text-anchor").map(String::as_str) {
                        Some("middle") => egui::Align2::CENTER_BOTTOM,
                        Some("end") => egui::Align2::RIGHT_BOTTOM,
                        _ => egui::Align2::LEFT_BOTTOM,
                    };
                    stage_painter.text(
                        map_pt(x, y),
                        anchor,
                        txt,
                        egui::FontId::proportional(fs),
                        fill_col.unwrap_or(Color32::WHITE),
                    );
                }
            }
            _ => {}
        }
    }

    painter.rect_stroke(
        stage_rect,
        egui::Rounding::ZERO,
        Stroke::new(1.0_f32, Color32::from_rgb(70, 84, 108)),
    );
    painter.rect_stroke(
        rect,
        egui::Rounding::same(8.0_f32),
        Stroke::new(1.0_f32, Color32::from_rgb(56, 68, 88)),
    );
}

// ============================================================================
// 4. データチャート レンダラ
// ============================================================================

fn render_data_chart_canvas(ui: &mut egui::Ui, canvas_size: Vec2, json_src: &str) {
    let (_resp, painter) = ui.allocate_painter(canvas_size, egui::Sense::hover());
    let rect = _resp.rect;

    painter.rect_filled(
        rect,
        egui::Rounding::same(8.0_f32),
        Color32::from_rgb(15, 18, 24),
    );
    painter.rect_stroke(
        rect,
        egui::Rounding::same(8.0_f32),
        Stroke::new(1.0_f32, Color32::from_rgb(56, 68, 88)),
    );

    let spec: ChartSpec = match serde_json::from_str(json_src) {
        Ok(s) => s,
        Err(err) => {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                format!("チャート JSON 解析エラー: {err}"),
                egui::TextStyle::Body.resolve(ui.style()),
                Color32::from_rgb(245, 105, 105),
            );
            return;
        }
    };

    if spec.series.is_empty() {
        return;
    }

    let palette = [
        Color32::from_rgb(85, 185, 255),
        Color32::from_rgb(95, 220, 150),
        Color32::from_rgb(250, 195, 80),
        Color32::from_rgb(215, 140, 255),
    ];

    if !spec.title.is_empty() {
        painter.text(
            Pos2::new(rect.min.x + 24.0_f32, rect.min.y + 18.0_f32),
            egui::Align2::LEFT_TOP,
            &spec.title,
            egui::TextStyle::Heading.resolve(ui.style()),
            Color32::WHITE,
        );
    }

    let mut leg_x = rect.max.x - 24.0_f32;
    for (i, s) in spec.series.iter().enumerate().rev() {
        let col = palette[i % palette.len()];
        let galley = painter.layout_no_wrap(
            s.name.clone(),
            egui::TextStyle::Small.resolve(ui.style()),
            Color32::from_rgb(210, 220, 236),
        );
        leg_x -= galley.size().x;
        painter.galley(
            Pos2::new(leg_x, rect.min.y + 22.0_f32),
            galley,
            Color32::from_rgb(210, 220, 236),
        );
        leg_x -= 16.0_f32;
        painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(leg_x, rect.min.y + 24.0_f32),
                Vec2::new(10.0_f32, 10.0_f32),
            ),
            egui::Rounding::same(2.0_f32),
            col,
        );
        leg_x -= 14.0_f32;
    }

    let plot = Rect::from_min_max(
        Pos2::new(rect.min.x + 64.0_f32, rect.min.y + 58.0_f32),
        Pos2::new(rect.max.x - 28.0_f32, rect.max.y - 46.0_f32),
    );
    if plot.width() < 60.0_f32 || plot.height() < 60.0_f32 {
        return;
    }

    let max_v = spec
        .series
        .iter()
        .flat_map(|s| s.values.iter().copied())
        .fold(1.0_f32, f32::max)
        * 1.12_f32;
    let min_v = spec
        .series
        .iter()
        .flat_map(|s| s.values.iter().copied())
        .fold(0.0_f32, f32::min);
    let span = (max_v - min_v).max(1e-5_f32);

    for step in 0..=4 {
        let frac = step as f32 / 4.0_f32;
        let y = plot.max.y - frac * plot.height();
        painter.line_segment(
            [Pos2::new(plot.min.x, y), Pos2::new(plot.max.x, y)],
            Stroke::new(1.0_f32, Color32::from_rgb(36, 44, 58)),
        );
        let val = min_v + frac * span;
        painter.text(
            Pos2::new(plot.min.x - 8.0_f32, y),
            egui::Align2::RIGHT_CENTER,
            format!("{val:.1}"),
            egui::TextStyle::Monospace.resolve(ui.style()),
            Color32::from_rgb(145, 160, 182),
        );
    }

    let n_cats = spec
        .labels
        .len()
        .max(
            spec.series
                .iter()
                .map(|s| s.values.len())
                .max()
                .unwrap_or(0),
        )
        .max(1);
    let zero_y = plot.max.y - ((0.0_f32 - min_v) / span).clamp(0.0_f32, 1.0_f32) * plot.height();
    let is_line = spec.kind.eq_ignore_ascii_case("line");

    if is_line {
        for (si, s) in spec.series.iter().enumerate() {
            let col = palette[si % palette.len()];
            let pts: Vec<Pos2> = s
                .values
                .iter()
                .enumerate()
                .map(|(ci, &v)| {
                    let x = plot.min.x + ((ci as f32 + 0.5_f32) / n_cats as f32) * plot.width();
                    let y =
                        plot.max.y - ((v - min_v) / span).clamp(0.0_f32, 1.0_f32) * plot.height();
                    Pos2::new(x, y)
                })
                .collect();
            if pts.len() >= 2 {
                painter.add(egui::Shape::line(pts.clone(), Stroke::new(2.4_f32, col)));
            }
            for p in pts {
                painter.circle_filled(p, 4.0_f32, col);
            }
        }
    } else {
        let group_w = plot.width() / n_cats as f32;
        let bar_area = group_w * 0.72_f32;
        let bar_w = (bar_area / spec.series.len().max(1) as f32).max(4.0_f32);

        for (si, s) in spec.series.iter().enumerate() {
            let col = palette[si % palette.len()];
            for (ci, &v) in s.values.iter().enumerate() {
                let gx = plot.min.x + ci as f32 * group_w + (group_w - bar_area) * 0.5_f32;
                let x0 = gx + si as f32 * bar_w;
                let y = plot.max.y - ((v - min_v) / span).clamp(0.0_f32, 1.0_f32) * plot.height();
                let bar_rect = Rect::from_min_max(
                    Pos2::new(x0 + 1.0_f32, y.min(zero_y)),
                    Pos2::new(x0 + bar_w - 1.0_f32, y.max(zero_y)),
                );
                painter.rect_filled(bar_rect, egui::Rounding::same(3.0_f32), col);
            }
        }
    }

    for ci in 0..n_cats {
        let lbl = spec
            .labels
            .get(ci)
            .cloned()
            .unwrap_or_else(|| format!("#{}", ci + 1));
        let cx = plot.min.x + ((ci as f32 + 0.5_f32) / n_cats as f32) * plot.width();
        painter.text(
            Pos2::new(cx, plot.max.y + 8.0_f32),
            egui::Align2::CENTER_TOP,
            lbl,
            egui::TextStyle::Small.resolve(ui.style()),
            Color32::from_rgb(185, 198, 218),
        );
    }
}

// ============================================================================
// アーティファクト抽出・ファイル監視・パーサ群
// ============================================================================

fn collect_live_and_history_artifacts(view: &BridgeView) -> Vec<StudioArtifact> {
    let mut out = Vec::new();

    if let Some(snap) = &view.swarm {
        for entry in snap.recent_logs.iter().rev() {
            let origin = match entry.subtask_id {
                Some(id) => format!("T{id}:{}", entry.role),
                None => entry.role.clone(),
            };
            extract_fenced_artifacts(
                &entry.message,
                &format!("live:log:{}", entry.seq),
                &ArtifactSource::LiveSwarm { origin },
                &mut out,
            );
        }
        for st in snap.subtasks.iter().rev() {
            if !st.summary.trim().is_empty() {
                extract_fenced_artifacts(
                    &st.summary,
                    &format!("live:subtask:{}", st.id),
                    &ArtifactSource::LiveSwarm {
                        origin: format!("T{}:{}", st.id, st.role),
                    },
                    &mut out,
                );
            }
        }
    }

    if let Some(run_id) = &view.selected_run_id {
        if !view.selected_run_markdown.trim().is_empty() {
            extract_fenced_artifacts(
                &view.selected_run_markdown,
                &format!("hist:{run_id}"),
                &ArtifactSource::HistoryRun {
                    run_id: run_id.clone(),
                },
                &mut out,
            );
        }
    }

    out
}

fn extract_fenced_artifacts(
    text: &str,
    id_prefix: &str,
    source: &ArtifactSource,
    out: &mut Vec<StudioArtifact>,
) {
    let mut in_fence = false;
    let mut fence_tag = String::new();
    let mut buf = Vec::new();
    let mut block_idx = 0_usize;

    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("```") {
            if !in_fence {
                in_fence = true;
                fence_tag = rest.trim().to_ascii_lowercase();
                buf.clear();
            } else {
                in_fence = false;
                let body = buf.join("\n");
                if let Some((kind, fmt, title)) = classify_code_block(&fence_tag, &body) {
                    let id = format!("{id_prefix}:{block_idx}");
                    if !out.iter().any(|a| a.content == body && a.kind == kind) {
                        out.push(StudioArtifact {
                            id,
                            title,
                            kind,
                            format_hint: fmt,
                            content: body,
                            source: source.clone(),
                        });
                        block_idx += 1;
                    }
                }
            }
        } else if in_fence {
            buf.push(line);
        }
    }

    if block_idx == 0 {
        if let (Some(s), Some(e)) = (text.find("<svg"), text.rfind("</svg>")) {
            if e > s {
                let svg_body = text[s..e + 6].to_string();
                if !out.iter().any(|a| a.content == svg_body) {
                    out.push(StudioArtifact {
                        id: format!("{id_prefix}:raw_svg"),
                        title: "AI 生成 SVG イラスト".to_string(),
                        kind: ArtifactKind::VectorSvg,
                        format_hint: "svg".to_string(),
                        content: svg_body,
                        source: source.clone(),
                    });
                }
            }
        }
    }
}

fn classify_code_block(tag: &str, body: &str) -> Option<(ArtifactKind, String, String)> {
    let clean = body.trim();
    if clean.is_empty() {
        return None;
    }
    match tag {
        "mermaid" | "mmd" => Some((
            ArtifactKind::TreeGraph,
            "mermaid".to_string(),
            first_meaningful_title(clean, "Mermaid ツリー / グラフ"),
        )),
        "dot" | "graphviz" => Some((
            ArtifactKind::TreeGraph,
            "dot".to_string(),
            first_meaningful_title(clean, "Graphviz DOT グラフ"),
        )),
        "tree" | "ascii-tree" => Some((
            ArtifactKind::TreeGraph,
            "tree".to_string(),
            first_meaningful_title(clean, "階層ツリー構造"),
        )),
        "svg" => Some((
            ArtifactKind::VectorSvg,
            "svg".to_string(),
            "SVG ベクターイラスト".to_string(),
        )),
        "xml" | "html" if clean.contains("<svg") && clean.contains("</svg>") => Some((
            ArtifactKind::VectorSvg,
            "svg".to_string(),
            "SVG ベクターイラスト".to_string(),
        )),
        "chart" | "json-chart" => Some((
            ArtifactKind::DataChart,
            "chart".to_string(),
            "AI データチャート".to_string(),
        )),
        "json" if clean.contains("\"series\"") && clean.contains("\"values\"") => Some((
            ArtifactKind::DataChart,
            "chart".to_string(),
            "AI データチャート".to_string(),
        )),
        "" if clean.contains("├──") || clean.contains("└──") => Some((
            ArtifactKind::TreeGraph,
            "tree".to_string(),
            first_meaningful_title(clean, "ディレクトリ / 階層ツリー"),
        )),
        _ => None,
    }
}

fn first_meaningful_title(body: &str, fallback: &str) -> String {
    for line in body.lines() {
        let t = line.trim();
        if t.is_empty()
            || t.starts_with("graph ")
            || t.starts_with("flowchart ")
            || t.starts_with("mindmap")
            || t.starts_with("digraph")
            || t.starts_with("%%")
        {
            continue;
        }
        return t.chars().take(32).collect();
    }
    fallback.to_string()
}

fn maybe_rescan_workspace_files(
    ws_root: &Path,
    view: &BridgeView,
    state: &mut StudioState,
    force: bool,
) {
    let cur_rev = view.swarm.as_ref().map(|s| s.revision).unwrap_or(0);
    let rev_changed = cur_rev != state.last_seen_swarm_rev;
    let dir_changed = state.watch_dir_input.trim() != state.last_scanned_dir;
    let expired = state
        .last_scan_instant
        .is_none_or(|t| t.elapsed() >= RESCAN_INTERVAL);

    if !force && !rev_changed && !dir_changed && !expired {
        return;
    }

    state.last_seen_swarm_rev = cur_rev;
    state.last_scanned_dir = state.watch_dir_input.trim().to_string();
    state.last_scan_instant = Some(Instant::now());

    let mut roots = Vec::new();
    let custom = state.watch_dir_input.trim();
    if !custom.is_empty() {
        let p = PathBuf::from(custom);
        roots.push(if p.is_absolute() { p } else { ws_root.join(p) });
    }
    for sub in ["outputs", "artifacts", "images", "examples"] {
        let p = ws_root.join(sub);
        if !roots.contains(&p) {
            roots.push(p);
        }
    }
    if !roots.contains(&ws_root.to_path_buf()) {
        roots.push(ws_root.to_path_buf());
    }

    let mut found: Vec<(SystemTime, StudioArtifact)> = Vec::new();
    let mut visited = HashSet::new();

    for r in roots {
        let max_depth = if r == ws_root { 1 } else { 3 };
        scan_dir_for_artifacts(&r, 0, max_depth, &mut visited, &mut found);
    }

    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.truncate(60);

    let mut newest_created_id: Option<String> = None;
    for (_, art) in &found {
        if state.initial_scan_done && !state.known_file_ids.contains(&art.id) {
            if newest_created_id.is_none() {
                newest_created_id = Some(art.id.clone());
            }
        }
        state.known_file_ids.insert(art.id.clone());
    }

    state.file_artifacts = found.into_iter().map(|(_, a)| a).collect();
    state.initial_scan_done = true;

    if let Some(new_id) = newest_created_id {
        state.selected_id = Some(new_id);
        state.canvas_zoom = 1.0_f32;
        state.canvas_pan = Vec2::ZERO;
    }
}

fn scan_dir_for_artifacts(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    visited: &mut HashSet<PathBuf>,
    out: &mut Vec<(SystemTime, StudioArtifact)>,
) {
    if depth > max_depth || !dir.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.starts_with('.') || matches!(name, "target" | "crates" | "node_modules" | "data") {
            continue;
        }
        if path.is_dir() {
            scan_dir_for_artifacts(&path, depth + 1, max_depth, visited, out);
            continue;
        }
        if !visited.insert(path.clone()) {
            continue;
        }

        let name_low = name.to_ascii_lowercase();
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let meta = std::fs::metadata(&path).ok();
        let mtime = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .unwrap_or(UNIX_EPOCH);
        let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);

        let kind_fmt = if matches!(
            ext.as_str(),
            "png" | "bmp" | "ppm" | "pgm" | "pbm" | "ico" | "jpg" | "jpeg" | "webp"
        ) {
            Some((ArtifactKind::RasterImage, ext.clone()))
        } else if ext == "svg" {
            Some((ArtifactKind::VectorSvg, "svg".to_string()))
        } else if matches!(ext.as_str(), "mmd" | "mermaid") {
            Some((ArtifactKind::TreeGraph, "mermaid".to_string()))
        } else if matches!(ext.as_str(), "dot" | "gv") {
            Some((ArtifactKind::TreeGraph, "dot".to_string()))
        } else if ext == "tree" {
            Some((ArtifactKind::TreeGraph, "tree".to_string()))
        } else if name_low.ends_with(".chart.json") {
            Some((ArtifactKind::DataChart, "chart".to_string()))
        } else {
            None
        };

        let Some((kind, fmt)) = kind_fmt else {
            continue;
        };

        let content = if kind == ArtifactKind::RasterImage {
            String::new()
        } else if size_bytes <= 512 * 1024 {
            std::fs::read_to_string(&path).unwrap_or_default()
        } else {
            continue;
        };

        let mtime_secs = mtime
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let id = format!("file:{}:{mtime_secs}", path.display());

        out.push((
            mtime,
            StudioArtifact {
                id,
                title: name.to_string(),
                kind,
                format_hint: fmt,
                content,
                source: ArtifactSource::WorkspaceFile {
                    path,
                    modified: Some(mtime),
                    size_bytes,
                },
            },
        ));
    }
}

fn save_text_artifact_to_outputs(
    ws_root: &Path,
    view: &BridgeView,
    state: &mut StudioState,
    artifact: &StudioArtifact,
) {
    let out_dir = ws_root.join("outputs");
    if let Err(err) = std::fs::create_dir_all(&out_dir) {
        state.notice = Some((format!("outputs フォルダ作成失敗: {err}"), true));
        return;
    }
    let ext = match artifact.kind {
        ArtifactKind::VectorSvg => "svg",
        ArtifactKind::DataChart => "chart.json",
        ArtifactKind::TreeGraph => match artifact.format_hint.as_str() {
            "dot" => "dot",
            "tree" => "tree",
            _ => "mmd",
        },
        ArtifactKind::RasterImage => return,
    };
    let file_path = out_dir.join(format!("studio_{}.{ext}", unix_timestamp_secs() % 100_000));
    match std::fs::write(&file_path, &artifact.content) {
        Ok(()) => {
            state.notice = Some((format!("保存しました: {}", file_path.display()), false));
            maybe_rescan_workspace_files(ws_root, view, state, true);
        }
        Err(err) => {
            state.notice = Some((format!("ファイル保存失敗: {err}"), true));
        }
    }
}

// ============================================================================
// Mermaid / DOT / インデントツリー / JSON ツリー パーサ & 階層レイアウト
// ============================================================================

fn parse_any_graph(format_hint: &str, src: &str) -> ParsedGraph {
    let trimmed = src.trim();
    if trimmed.starts_with('{') {
        if let Ok(root) = serde_json::from_str::<JsonTreeNode>(trimmed) {
            return build_graph_from_json_tree(&root);
        }
    }
    if format_hint == "tree"
        || trimmed.starts_with("mindmap")
        || trimmed.contains("├──")
        || trimmed.contains("└──")
    {
        return parse_indented_tree(trimmed);
    }
    parse_mermaid_or_dot(trimmed)
}

fn build_graph_from_json_tree(root: &JsonTreeNode) -> ParsedGraph {
    let mut g = ParsedGraph {
        nodes: Vec::new(),
        edges: Vec::new(),
    };
    fn walk(node: &JsonTreeNode, g: &mut ParsedGraph) -> usize {
        let idx = g.nodes.len();
        g.nodes.push(GraphNode {
            id: format!("n{idx}"),
            label: node.name.clone(),
            shape: if idx == 0 {
                NodeShape::RoundedRect
            } else {
                NodeShape::SharpRect
            },
            layer: 0,
            pos: Pos2::ZERO,
            size: estimate_node_size(&node.name, NodeShape::RoundedRect),
        });
        for child in &node.children {
            let c_idx = walk(child, g);
            g.edges.push(GraphEdge {
                from: idx,
                to: c_idx,
                label: String::new(),
                directed: true,
                dashed: false,
            });
        }
        idx
    }
    walk(root, &mut g);
    g
}

fn parse_indented_tree(src: &str) -> ParsedGraph {
    let mut g = ParsedGraph {
        nodes: Vec::new(),
        edges: Vec::new(),
    };
    let mut stack: Vec<(usize, usize)> = Vec::new();

    for raw in src.lines() {
        let t = raw.trim();
        if t.is_empty() || t.eq_ignore_ascii_case("mindmap") || t.starts_with("%%") {
            continue;
        }
        let mut indent = 0_usize;
        for ch in raw.chars() {
            match ch {
                ' ' => indent += 1,
                '\t' => indent += 4,
                '│' | '├' | '└' | '─' | '|' | '+' | '-' => indent += 1,
                _ => break,
            }
        }
        let clean = raw
            .trim_start_matches(|c: char| {
                c.is_whitespace() || matches!(c, '│' | '├' | '└' | '─' | '|' | '+' | '-')
            })
            .trim();
        if clean.is_empty() {
            continue;
        }
        let (_, label, shape) = parse_node_token(clean);
        let idx = g.nodes.len();
        g.nodes.push(GraphNode {
            id: format!("t{idx}"),
            label: label.clone(),
            shape,
            layer: 0,
            pos: Pos2::ZERO,
            size: estimate_node_size(&label, shape),
        });

        while stack.last().is_some_and(|&(d, _)| d >= indent) {
            stack.pop();
        }
        if let Some(&(_, parent_idx)) = stack.last() {
            g.edges.push(GraphEdge {
                from: parent_idx,
                to: idx,
                label: String::new(),
                directed: true,
                dashed: false,
            });
        }
        stack.push((indent, idx));
    }
    g
}

fn parse_mermaid_or_dot(src: &str) -> ParsedGraph {
    let mut g = ParsedGraph {
        nodes: Vec::new(),
        edges: Vec::new(),
    };
    let mut id_map: HashMap<String, usize> = HashMap::new();

    let upsert_node =
        |token: &str, g: &mut ParsedGraph, map: &mut HashMap<String, usize>| -> Option<usize> {
            let (id, label, shape) = parse_node_token(token);
            if id.is_empty() {
                return None;
            }
            if let Some(&idx) = map.get(&id) {
                if label != id {
                    g.nodes[idx].label = label.clone();
                    g.nodes[idx].shape = shape;
                    g.nodes[idx].size = estimate_node_size(&label, shape);
                }
                Some(idx)
            } else {
                let idx = g.nodes.len();
                g.nodes.push(GraphNode {
                    id: id.clone(),
                    label: label.clone(),
                    shape,
                    layer: 0,
                    pos: Pos2::ZERO,
                    size: estimate_node_size(&label, shape),
                });
                map.insert(id, idx);
                Some(idx)
            }
        };

    for raw_line in src.lines() {
        let line = raw_line.trim().trim_end_matches(';').trim();
        if line.is_empty()
            || line.starts_with("%%")
            || line.starts_with("//")
            || line.starts_with('#')
            || line.starts_with("graph ")
            || line.starts_with("flowchart ")
            || line.starts_with("digraph")
            || line.starts_with("strict ")
            || line.starts_with("subgraph")
            || line == "end"
            || line == "{"
            || line == "}"
            || line.starts_with("classDef ")
            || line.starts_with("class ")
            || line.starts_with("style ")
            || line.starts_with("linkStyle ")
            || line.starts_with("rankdir")
            || line.starts_with("node ")
            || line.starts_with("edge ")
        {
            continue;
        }

        if let Some((lhs, op, edge_lbl, rhs)) = split_first_edge(line) {
            let mut cur_lhs = lhs;
            let mut cur_op = op;
            let mut cur_lbl = edge_lbl;
            let mut rem = rhs;

            loop {
                if let Some((next_mid, next_op, next_lbl, next_rhs)) = split_first_edge(rem) {
                    if let (Some(u), Some(v)) = (
                        upsert_node(cur_lhs, &mut g, &mut id_map),
                        upsert_node(next_mid, &mut g, &mut id_map),
                    ) {
                        g.edges.push(GraphEdge {
                            from: u,
                            to: v,
                            label: cur_lbl,
                            directed: cur_op.contains('>'),
                            dashed: cur_op.contains('.'),
                        });
                    }
                    cur_lhs = next_mid;
                    cur_op = next_op;
                    cur_lbl = next_lbl;
                    rem = next_rhs;
                } else {
                    let (target_tok, dot_lbl) = strip_dot_edge_attr(rem);
                    let final_lbl = if cur_lbl.is_empty() { dot_lbl } else { cur_lbl };
                    if let (Some(u), Some(v)) = (
                        upsert_node(cur_lhs, &mut g, &mut id_map),
                        upsert_node(target_tok, &mut g, &mut id_map),
                    ) {
                        g.edges.push(GraphEdge {
                            from: u,
                            to: v,
                            label: final_lbl,
                            directed: cur_op.contains('>'),
                            dashed: cur_op.contains('.'),
                        });
                    }
                    break;
                }
            }
        } else {
            let _ = upsert_node(line, &mut g, &mut id_map);
        }
    }

    g
}

fn split_first_edge(s: &str) -> Option<(&str, &'static str, String, &str)> {
    let ops = ["-.->", "==>", "-->", "---", "->", "--"];
    let mut depth = 0_i32;
    let mut in_quote = false;
    let bytes = s.as_bytes();
    let mut i = 0_usize;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            in_quote = !in_quote;
        } else if !in_quote {
            match b {
                b'[' | b'(' | b'{' => depth += 1,
                b']' | b')' | b'}' => depth = (depth - 1).max(0),
                _ => {}
            }
            if depth == 0 {
                for &op in &ops {
                    if s[i..].starts_with(op) {
                        let lhs = s[..i].trim();
                        if lhs.is_empty() {
                            break;
                        }
                        let mut rhs = s[i + op.len()..].trim();
                        let mut label = String::new();
                        if let Some(after_bar) = rhs.strip_prefix('|') {
                            if let Some(end_bar) = after_bar.find('|') {
                                label = after_bar[..end_bar].trim().to_string();
                                rhs = after_bar[end_bar + 1..].trim();
                            }
                        } else if op == "--" {
                            if let Some(arrow_pos) = rhs.find("-->") {
                                label = rhs[..arrow_pos].trim().to_string();
                                rhs = rhs[arrow_pos + 3..].trim();
                                return Some((lhs, "-->", label, rhs));
                            }
                        }
                        return Some((lhs, op, label, rhs));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn strip_dot_edge_attr(s: &str) -> (&str, String) {
    let t = s.trim();
    if let Some(idx) = t.find(" [") {
        let attr = &t[idx + 2..];
        let mut lbl = String::new();
        if let Some(lpos) = attr.find("label=") {
            let rest = attr[lpos + 6..].trim_start_matches('"');
            if let Some(endq) = rest.find('"') {
                lbl = rest[..endq].to_string();
            }
        }
        return (t[..idx].trim(), lbl);
    }
    (t, String::new())
}

fn parse_node_token(token: &str) -> (String, String, NodeShape) {
    let mut t = token.trim();
    if let Some(idx) = t.find(":::") {
        t = t[..idx].trim();
    }
    if let Some(idx) = t.find(" [") {
        if t.contains("label=") {
            let id = t[..idx].trim().trim_matches('"').to_string();
            let attr = &t[idx + 2..];
            if let Some(lpos) = attr.find("label=") {
                let rest = attr[lpos + 6..].trim_start_matches('"');
                if let Some(endq) = rest.find('"') {
                    return (id, rest[..endq].to_string(), NodeShape::RoundedRect);
                }
            }
        }
    }

    for (open, close, shape) in [
        ("((", "))", NodeShape::Circle),
        ("([", "])", NodeShape::RoundedRect),
        ("[", "]", NodeShape::SharpRect),
        ("(", ")", NodeShape::RoundedRect),
        ("{", "}", NodeShape::Diamond),
    ] {
        if let Some(pos) = t.find(open) {
            if t.ends_with(close) && pos > 0 {
                let id = t[..pos].trim().trim_matches('"').to_string();
                let inner = &t[pos + open.len()..t.len() - close.len()];
                let clean = inner
                    .trim()
                    .trim_matches('"')
                    .replace("<br/>", " ")
                    .replace("<br>", " ")
                    .replace("\\n", " ");
                return (id.clone(), if clean.is_empty() { id } else { clean }, shape);
            }
        }
    }

    let clean = t.trim_matches('"').to_string();
    (clean.clone(), clean, NodeShape::RoundedRect)
}

fn estimate_node_size(label: &str, shape: NodeShape) -> Vec2 {
    let units: f32 = label
        .chars()
        .map(|c| if c.is_ascii() { 0.62_f32 } else { 1.12_f32 })
        .sum();
    let base_w = (units * 13.5_f32 + 34.0_f32).clamp(96.0_f32, 310.0_f32);
    let base_h = match shape {
        NodeShape::Diamond => 52.0_f32,
        NodeShape::Circle => base_w.min(86.0_f32),
        _ => 42.0_f32,
    };
    Vec2::new(base_w, base_h)
}

fn layout_hierarchical_graph(g: &mut ParsedGraph, orientation: GraphOrientation) {
    let n = g.nodes.len();
    if n == 0 {
        return;
    }

    let mut layers = vec![0_usize; n];
    for _ in 0..n {
        let mut changed = false;
        for e in &g.edges {
            if e.from < n && e.to < n && e.from != e.to && layers[e.to] < layers[e.from] + 1 {
                layers[e.to] = (layers[e.from] + 1).min(n - 1);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let max_layer = layers.iter().copied().max().unwrap_or(0);
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); max_layer + 1];
    for (idx, &l) in layers.iter().enumerate() {
        g.nodes[idx].layer = l;
        buckets[l].push(idx);
    }

    let mut order_pos = vec![0.0_f32; n];
    for (l, bucket) in buckets.iter_mut().enumerate() {
        if l > 0 {
            bucket.sort_by(|&a, &b| {
                let bary = |target: usize| -> f32 {
                    let mut sum = 0.0_f32;
                    let mut cnt = 0_usize;
                    for e in &g.edges {
                        if e.to == target && layers[e.from] < l {
                            sum += order_pos[e.from];
                            cnt += 1;
                        }
                    }
                    if cnt > 0 {
                        sum / cnt as f32
                    } else {
                        target as f32
                    }
                };
                bary(a)
                    .partial_cmp(&bary(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        for (rank, &idx) in bucket.iter().enumerate() {
            order_pos[idx] = rank as f32;
        }
    }

    match orientation {
        GraphOrientation::TopDown => {
            let layer_gap_y = 104.0_f32;
            let total_h = max_layer as f32 * layer_gap_y;
            for (l, bucket) in buckets.iter().enumerate() {
                let gap_x = 32.0_f32;
                let row_w: f32 = bucket.iter().map(|&i| g.nodes[i].size.x).sum::<f32>()
                    + gap_x * bucket.len().saturating_sub(1) as f32;
                let mut cursor_x = -row_w * 0.5_f32;
                let y = -total_h * 0.5_f32 + l as f32 * layer_gap_y;
                for &idx in bucket {
                    let w = g.nodes[idx].size.x;
                    g.nodes[idx].pos = Pos2::new(cursor_x + w * 0.5_f32, y);
                    cursor_x += w + gap_x;
                }
            }
        }
        GraphOrientation::LeftRight => {
            let mut layer_widths = Vec::with_capacity(buckets.len());
            for bucket in &buckets {
                let max_w = bucket
                    .iter()
                    .map(|&i| g.nodes[i].size.x)
                    .fold(110.0_f32, f32::max);
                layer_widths.push(max_w);
            }
            let gap_x = 74.0_f32;
            let total_w: f32 =
                layer_widths.iter().sum::<f32>() + gap_x * buckets.len().saturating_sub(1) as f32;
            let mut cursor_x = -total_w * 0.5_f32;

            for (l, bucket) in buckets.iter().enumerate() {
                let lw = layer_widths[l];
                let cx = cursor_x + lw * 0.5_f32;
                let gap_y = 28.0_f32;
                let col_h: f32 = bucket.iter().map(|&i| g.nodes[i].size.y).sum::<f32>()
                    + gap_y * bucket.len().saturating_sub(1) as f32;
                let mut cursor_y = -col_h * 0.5_f32;
                for &idx in bucket {
                    let h = g.nodes[idx].size.y;
                    g.nodes[idx].pos = Pos2::new(cx, cursor_y + h * 0.5_f32);
                    cursor_y += h + gap_y;
                }
                cursor_x += lw + gap_x;
            }
        }
    }
}

// ============================================================================
// SVG / ジオメトリ描画ユーティリティ
// ============================================================================

fn extract_svg_viewbox(svg: &str) -> (Pos2, Vec2) {
    if let Some(pos) = svg.find("viewBox=") {
        let rest = &svg[pos + 8..];
        let q = rest.chars().next().unwrap_or('"');
        if q == '"' || q == '\'' {
            if let Some(end) = rest[1..].find(q) {
                let nums = parse_float_list(&rest[1..1 + end]);
                if nums.len() == 4 && nums[2] > 0.0_f32 && nums[3] > 0.0_f32 {
                    return (Pos2::new(nums[0], nums[1]), Vec2::new(nums[2], nums[3]));
                }
            }
        }
    }
    (Pos2::ZERO, Vec2::new(800.0_f32, 500.0_f32))
}

fn parse_svg_gradients(svg: &str) -> HashMap<String, SvgGradient> {
    let mut out = HashMap::new();
    let mut search = svg;
    while let Some(s) = search.find("<linearGradient") {
        let after = &search[s..];
        let Some(e) = after.find("</linearGradient>") else {
            break;
        };
        let block = &after[..e + 17];
        search = &after[e + 17..];

        if let Some(gt) = block.find('>') {
            let head_attrs = parse_xml_attrs(&block[15..gt]);
            let Some(id) = head_attrs.get("id").cloned() else {
                continue;
            };
            let y2 = head_attrs.get("y2").map(String::as_str).unwrap_or("0");
            let x2 = head_attrs.get("x2").map(String::as_str).unwrap_or("1");
            let vertical = y2.contains('1') || (y2.ends_with('%') && y2 != "0%" && x2 == "0%");

            let mut stops = Vec::new();
            let mut inner = &block[gt + 1..];
            while let Some(st) = inner.find("<stop") {
                let st_after = &inner[st + 5..];
                let Some(st_end) = st_after.find('>') else {
                    break;
                };
                let st_attrs = parse_xml_attrs(&st_after[..st_end]);
                if let Some(c_str) = st_attrs.get("stop-color") {
                    if let Some(c) = parse_svg_color(c_str) {
                        stops.push(c);
                    }
                } else if let Some(style) = st_attrs.get("style") {
                    for part in style.split(';') {
                        if let Some(val) = part.trim().strip_prefix("stop-color:") {
                            if let Some(c) = parse_svg_color(val.trim()) {
                                stops.push(c);
                            }
                        }
                    }
                }
                inner = &st_after[st_end + 1..];
            }
            if let (Some(&first), Some(&last)) = (stops.first(), stops.last()) {
                out.insert(
                    id,
                    SvgGradient {
                        vertical,
                        start_col: first,
                        end_col: last,
                    },
                );
            }
        }
    }
    out
}

fn tokenize_svg_elements(svg: &str) -> Vec<(String, HashMap<String, String>, String)> {
    let mut out = Vec::new();
    let mut i = 0_usize;
    let bytes = svg.as_bytes();
    let mut in_defs = false;

    while i < bytes.len() {
        let Some(rel_lt) = svg[i..].find('<') else {
            break;
        };
        let lt = i + rel_lt;
        if svg[lt..].starts_with("<!--") {
            if let Some(end_c) = svg[lt + 4..].find("-->") {
                i = lt + 4 + end_c + 3;
                continue;
            }
            break;
        }
        let Some(rel_gt) = svg[lt..].find('>') else {
            break;
        };
        let gt = lt + rel_gt;
        let inside = svg[lt + 1..gt].trim();
        i = gt + 1;

        if inside.starts_with('/') {
            if inside[1..].trim().eq_ignore_ascii_case("defs") {
                in_defs = false;
            }
            continue;
        }
        if inside.starts_with('?') || inside.starts_with('!') {
            continue;
        }

        let self_closing = inside.ends_with('/');
        let clean = inside.trim_end_matches('/').trim();
        let mut parts = clean.splitn(2, char::is_whitespace);
        let tag = parts.next().unwrap_or("").to_ascii_lowercase();
        let attr_str = parts.next().unwrap_or("");

        if tag == "defs" {
            if !self_closing {
                in_defs = true;
            }
            continue;
        }
        if in_defs {
            continue;
        }

        let attrs = parse_xml_attrs(attr_str);
        let mut inner_text = String::new();
        if tag == "text" && !self_closing {
            if let Some(close_rel) = svg[i..].find("</text>") {
                inner_text = strip_xml_tags(&svg[i..i + close_rel]);
                i += close_rel + 7;
            }
        }
        out.push((tag, attrs, inner_text));
    }
    out
}

fn strip_xml_tags(s: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for ch in s.chars() {
        if ch == '<' {
            inside = true;
        } else if ch == '>' {
            inside = false;
        } else if !inside {
            out.push(ch);
        }
    }
    out
}

fn parse_xml_attrs(s: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut rest = s.trim();
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq]
            .split_whitespace()
            .last()
            .unwrap_or("")
            .to_ascii_lowercase();
        let after = rest[eq + 1..].trim_start();
        let Some(q) = after.chars().next() else {
            break;
        };
        if q == '"' || q == '\'' {
            if let Some(endq) = after[1..].find(q) {
                let val = &after[1..1 + endq];
                if !key.is_empty() {
                    map.insert(key, val.to_string());
                }
                rest = &after[1 + endq + 1..];
                continue;
            }
        }
        break;
    }
    if let Some(style) = map.get("style").cloned() {
        for decl in style.split(';') {
            if let Some((k, v)) = decl.split_once(':') {
                map.entry(k.trim().to_ascii_lowercase())
                    .or_insert_with(|| v.trim().to_string());
            }
        }
    }
    map
}

fn attr_f32(attrs: &HashMap<String, String>, key: &str) -> Option<f32> {
    let raw = attrs.get(key)?.trim().trim_end_matches("px");
    raw.parse::<f32>().ok()
}

fn parse_float_list(s: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (idx, &ch) in chars.iter().enumerate() {
        if ch.is_ascii_digit() || ch == '.' || ch == 'e' || ch == 'E' {
            cur.push(ch);
        } else if (ch == '-' || ch == '+')
            && (cur.is_empty() || cur.ends_with('e') || cur.ends_with('E'))
        {
            cur.push(ch);
        } else {
            if !cur.is_empty() {
                if let Ok(v) = cur.parse::<f32>() {
                    out.push(v);
                }
                cur.clear();
            }
            if (ch == '-' || ch == '+') && idx + 1 < chars.len() {
                cur.push(ch);
            }
        }
    }
    if !cur.is_empty() {
        if let Ok(v) = cur.parse::<f32>() {
            out.push(v);
        }
    }
    out
}

fn parse_svg_path_subpaths(d: &str) -> Vec<(Vec<(f32, f32)>, bool)> {
    let mut subpaths = Vec::new();
    let mut cur_pts: Vec<(f32, f32)> = Vec::new();
    let mut cx = 0.0_f32;
    let mut cy = 0.0_f32;
    let mut sx = 0.0_f32;
    let mut sy = 0.0_f32;

    let mut tokens: Vec<String> = Vec::new();
    let mut num_buf = String::new();
    for ch in d.chars() {
        if ch.is_ascii_alphabetic() && ch != 'e' && ch != 'E' {
            if !num_buf.is_empty() {
                tokens.push(std::mem::take(&mut num_buf));
            }
            tokens.push(ch.to_string());
        } else if ch.is_ascii_digit() || ch == '.' || ch == 'e' || ch == 'E' {
            num_buf.push(ch);
        } else if ch == '-' || ch == '+' {
            if num_buf.is_empty() || num_buf.ends_with('e') || num_buf.ends_with('E') {
                num_buf.push(ch);
            } else {
                tokens.push(std::mem::take(&mut num_buf));
                num_buf.push(ch);
            }
        } else if !num_buf.is_empty() {
            tokens.push(std::mem::take(&mut num_buf));
        }
    }
    if !num_buf.is_empty() {
        tokens.push(num_buf);
    }

    let mut idx = 0_usize;
    let mut cmd = 'M';
    let next_f = |idx: &mut usize, tokens: &[String]| -> Option<f32> {
        let t = tokens.get(*idx)?;
        if t.len() == 1 && t.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        let val = t.parse::<f32>().ok()?;
        *idx += 1;
        Some(val)
    };

    while idx < tokens.len() {
        if tokens[idx].len() == 1
            && tokens[idx]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
        {
            cmd = tokens[idx].chars().next().unwrap_or('M');
            idx += 1;
        }
        match cmd {
            'M' | 'm' => {
                if !cur_pts.is_empty() {
                    subpaths.push((std::mem::take(&mut cur_pts), false));
                }
                let (Some(x), Some(y)) = (next_f(&mut idx, &tokens), next_f(&mut idx, &tokens))
                else {
                    break;
                };
                if cmd == 'm' {
                    cx += x;
                    cy += y;
                } else {
                    cx = x;
                    cy = y;
                }
                sx = cx;
                sy = cy;
                cur_pts.push((cx, cy));
                cmd = if cmd == 'm' { 'l' } else { 'L' };
            }
            'L' | 'l' => {
                let (Some(x), Some(y)) = (next_f(&mut idx, &tokens), next_f(&mut idx, &tokens))
                else {
                    break;
                };
                if cmd == 'l' {
                    cx += x;
                    cy += y;
                } else {
                    cx = x;
                    cy = y;
                }
                cur_pts.push((cx, cy));
            }
            'H' | 'h' => {
                let Some(x) = next_f(&mut idx, &tokens) else {
                    break;
                };
                cx = if cmd == 'h' { cx + x } else { x };
                cur_pts.push((cx, cy));
            }
            'V' | 'v' => {
                let Some(y) = next_f(&mut idx, &tokens) else {
                    break;
                };
                cy = if cmd == 'v' { cy + y } else { y };
                cur_pts.push((cx, cy));
            }
            'Q' | 'q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    next_f(&mut idx, &tokens),
                    next_f(&mut idx, &tokens),
                    next_f(&mut idx, &tokens),
                    next_f(&mut idx, &tokens),
                ) else {
                    break;
                };
                let (qx1, qy1, qx, qy) = if cmd == 'q' {
                    (cx + x1, cy + y1, cx + x, cy + y)
                } else {
                    (x1, y1, x, y)
                };
                for s in 1..=12 {
                    let t = s as f32 / 12.0_f32;
                    let u = 1.0_f32 - t;
                    let px = u * u * cx + 2.0_f32 * u * t * qx1 + t * t * qx;
                    let py = u * u * cy + 2.0_f32 * u * t * qy1 + t * t * qy;
                    cur_pts.push((px, py));
                }
                cx = qx;
                cy = qy;
            }
            'C' | 'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_f(&mut idx, &tokens),
                    next_f(&mut idx, &tokens),
                    next_f(&mut idx, &tokens),
                    next_f(&mut idx, &tokens),
                    next_f(&mut idx, &tokens),
                    next_f(&mut idx, &tokens),
                ) else {
                    break;
                };
                let (cx1, cy1, cx2, cy2, ex, ey) = if cmd == 'c' {
                    (cx + x1, cy + y1, cx + x2, cy + y2, cx + x, cy + y)
                } else {
                    (x1, y1, x2, y2, x, y)
                };
                for s in 1..=14 {
                    let t = s as f32 / 14.0_f32;
                    let u = 1.0_f32 - t;
                    let px = u * u * u * cx
                        + 3.0_f32 * u * u * t * cx1
                        + 3.0_f32 * u * t * t * cx2
                        + t * t * t * ex;
                    let py = u * u * u * cy
                        + 3.0_f32 * u * u * t * cy1
                        + 3.0_f32 * u * t * t * cy2
                        + t * t * t * ey;
                    cur_pts.push((px, py));
                }
                cx = ex;
                cy = ey;
            }
            'Z' | 'z' => {
                cx = sx;
                cy = sy;
                if !cur_pts.is_empty() {
                    subpaths.push((std::mem::take(&mut cur_pts), true));
                }
            }
            _ => {
                let _ = next_f(&mut idx, &tokens);
            }
        }
    }
    if !cur_pts.is_empty() {
        subpaths.push((cur_pts, false));
    }
    subpaths
}

fn draw_svg_polygon(
    painter: &egui::Painter,
    pts: &[Pos2],
    fill: Option<Color32>,
    stroke: Stroke,
    closed: bool,
) {
    if pts.len() < 2 {
        return;
    }
    if let Some(fc) = fill {
        if pts.len() >= 3 {
            let mut mesh = Mesh::default();
            for &p in pts {
                mesh.colored_vertex(p, fc);
            }
            for tri in ear_clip_triangulate(pts) {
                mesh.add_triangle(tri[0], tri[1], tri[2]);
            }
            painter.add(egui::Shape::mesh(mesh));
        }
    }
    if stroke != Stroke::NONE {
        if closed {
            painter.add(egui::Shape::closed_line(pts.to_vec(), stroke));
        } else {
            painter.add(egui::Shape::line(pts.to_vec(), stroke));
        }
    }
}

fn ear_clip_triangulate(pts: &[Pos2]) -> Vec<[u32; 3]> {
    let mut indices: Vec<usize> = (0..pts.len()).collect();
    if indices.len() > 1 {
        let a = pts[0];
        let b = pts[indices.len() - 1];
        if (a.x - b.x).abs() < 0.01_f32 && (a.y - b.y).abs() < 0.01_f32 {
            indices.pop();
        }
    }
    let mut tris = Vec::new();
    if indices.len() < 3 {
        return tris;
    }

    let signed_area: f32 = (0..indices.len())
        .map(|i| {
            let p = pts[indices[i]];
            let q = pts[indices[(i + 1) % indices.len()]];
            p.x * q.y - q.x * p.y
        })
        .sum();
    let ccw = signed_area >= 0.0_f32;
    let cross = |a: Pos2, b: Pos2, c: Pos2| -> f32 {
        (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
    };

    let mut guard = indices.len() * indices.len() + 8;
    let mut i = 0_usize;
    while indices.len() > 3 && guard > 0 {
        guard -= 1;
        let len = indices.len();
        let prev = indices[(i + len - 1) % len];
        let curr = indices[i % len];
        let next = indices[(i + 1) % len];
        let (a, b, c) = (pts[prev], pts[curr], pts[next]);
        let cr = cross(a, b, c);
        let is_convex = if ccw { cr > 1e-4_f32 } else { cr < -1e-4_f32 };

        let mut ear_ok = is_convex;
        if ear_ok {
            for &other in &indices {
                if other == prev || other == curr || other == next {
                    continue;
                }
                let p = pts[other];
                let c1 = cross(a, b, p);
                let c2 = cross(b, c, p);
                let c3 = cross(c, a, p);
                let inside = if ccw {
                    c1 >= 0.0_f32 && c2 >= 0.0_f32 && c3 >= 0.0_f32
                } else {
                    c1 <= 0.0_f32 && c2 <= 0.0_f32 && c3 <= 0.0_f32
                };
                if inside {
                    ear_ok = false;
                    break;
                }
            }
        }

        if ear_ok {
            tris.push([prev as u32, curr as u32, next as u32]);
            indices.remove(i % len);
            i = 0;
        } else {
            i = (i + 1) % len;
        }
    }
    if indices.len() == 3 {
        tris.push([indices[0] as u32, indices[1] as u32, indices[2] as u32]);
    }
    tris
}

fn draw_gradient_rect(
    painter: &egui::Painter,
    rect: Rect,
    start: Color32,
    end: Color32,
    vertical: bool,
) {
    let mut mesh = Mesh::default();
    let (c_tl, c_tr, c_br, c_bl) = if vertical {
        (start, start, end, end)
    } else {
        (start, end, end, start)
    };
    mesh.colored_vertex(rect.left_top(), c_tl);
    mesh.colored_vertex(rect.right_top(), c_tr);
    mesh.colored_vertex(rect.right_bottom(), c_br);
    mesh.colored_vertex(rect.left_bottom(), c_bl);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

fn parse_svg_color(s: &str) -> Option<Color32> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix('#') {
        match hex.len() {
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                return Some(Color32::from_rgb(r, g, b));
            }
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                return Some(Color32::from_rgb(r, g, b));
            }
            _ => return None,
        }
    }
    if let Some(rgb) = t.strip_prefix("rgb(").and_then(|v| v.strip_suffix(')')) {
        let nums = parse_float_list(rgb);
        if nums.len() >= 3 {
            return Some(Color32::from_rgb(
                nums[0].clamp(0.0_f32, 255.0_f32) as u8,
                nums[1].clamp(0.0_f32, 255.0_f32) as u8,
                nums[2].clamp(0.0_f32, 255.0_f32) as u8,
            ));
        }
    }
    match t.to_ascii_lowercase().as_str() {
        "white" => Some(Color32::WHITE),
        "black" => Some(Color32::BLACK),
        "red" => Some(Color32::from_rgb(235, 75, 75)),
        "green" => Some(Color32::from_rgb(75, 205, 120)),
        "blue" => Some(Color32::from_rgb(75, 155, 245)),
        "cyan" | "aqua" => Some(Color32::from_rgb(75, 225, 240)),
        "yellow" | "gold" => Some(Color32::from_rgb(250, 210, 75)),
        "orange" => Some(Color32::from_rgb(250, 150, 60)),
        "purple" | "violet" => Some(Color32::from_rgb(185, 115, 245)),
        "gray" | "grey" | "silver" => Some(Color32::from_rgb(150, 160, 175)),
        _ => None,
    }
}

fn apply_alpha(c: Color32, alpha: f32) -> Color32 {
    let a = (c.a() as f32 * alpha.clamp(0.0_f32, 1.0_f32)).round() as u8;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn sample_cubic_bezier(p0: Pos2, c1: Pos2, c2: Pos2, p3: Pos2, steps: usize) -> Vec<Pos2> {
    (0..=steps)
        .map(|i| {
            let t = i as f32 / steps as f32;
            let u = 1.0_f32 - t;
            Pos2::new(
                u * u * u * p0.x
                    + 3.0_f32 * u * u * t * c1.x
                    + 3.0_f32 * u * t * t * c2.x
                    + t * t * t * p3.x,
                u * u * u * p0.y
                    + 3.0_f32 * u * u * t * c1.y
                    + 3.0_f32 * u * t * t * c2.y
                    + t * t * t * p3.y,
            )
        })
        .collect()
}

fn draw_arrow_head(painter: &egui::Painter, from: Pos2, tip: Pos2, color: Color32, size: f32) {
    let dir = (tip - from).normalized();
    if !dir.x.is_finite() || !dir.y.is_finite() {
        return;
    }
    let perp = Vec2::new(-dir.y, dir.x);
    let base = tip - dir * size;
    let left = base + perp * (size * 0.55_f32);
    let right = base - perp * (size * 0.55_f32);
    painter.add(egui::Shape::convex_polygon(
        vec![tip, left, right],
        color,
        Stroke::NONE,
    ));
}

fn draw_dot_grid(painter: &egui::Painter, rect: Rect, pan: Vec2, zoom: f32) {
    let step = (28.0_f32 * zoom).clamp(16.0_f32, 64.0_f32);
    let ox = (rect.center().x + pan.x).rem_euclid(step);
    let oy = (rect.center().y + pan.y).rem_euclid(step);
    let dot_col = Color32::from_rgb(35, 43, 56);

    let mut x = rect.min.x + ox - step;
    while x < rect.max.x {
        if x >= rect.min.x {
            let mut y = rect.min.y + oy - step;
            while y < rect.max.y {
                if y >= rect.min.y {
                    painter.circle_filled(Pos2::new(x, y), 1.2_f32, dot_col);
                }
                y += step;
            }
        }
        x += step;
    }
}

fn draw_checkerboard(painter: &egui::Painter, rect: Rect) {
    if !rect.is_positive() {
        return;
    }
    let tile = 14.0_f32;
    let c_a = Color32::from_rgb(28, 32, 40);
    let c_b = Color32::from_rgb(38, 44, 54);
    let cols = ((rect.width() / tile).ceil() as usize).min(220);
    let rows = ((rect.height() / tile).ceil() as usize).min(220);

    for r in 0..rows {
        for c in 0..cols {
            let min = Pos2::new(rect.min.x + c as f32 * tile, rect.min.y + r as f32 * tile);
            let max = Pos2::new(
                (min.x + tile).min(rect.max.x),
                (min.y + tile).min(rect.max.y),
            );
            let col = if (r + c) % 2 == 0 { c_a } else { c_b };
            painter.rect_filled(Rect::from_min_max(min, max), egui::Rounding::ZERO, col);
        }
    }
}

fn studio_card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(Color32::from_rgb(27, 32, 42))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(56, 68, 88)))
        .rounding(egui::Rounding::same(8.0_f32))
        .inner_margin(egui::Margin::symmetric(10.0_f32, 7.0_f32))
        .show(ui, add_contents);
}

fn mini_tab(ui: &mut egui::Ui, selected: bool, label: &str, accent: Color32) -> bool {
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let text_color = if selected {
        Color32::WHITE
    } else {
        Color32::from_rgb(185, 198, 218)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font_id, text_color);
    let rect_size = Vec2::new(galley.size().x + 18.0_f32, 25.0_f32);
    let (rect, resp) = ui.allocate_exact_size(rect_size, egui::Sense::click());

    if ui.is_rect_visible(rect) {
        let bg = if selected {
            Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 64)
        } else if resp.hovered() {
            Color32::from_rgb(44, 53, 68)
        } else {
            Color32::from_rgb(32, 38, 49)
        };
        let border = if selected {
            Stroke::new(1.4_f32, accent)
        } else {
            Stroke::new(1.0_f32, Color32::from_rgb(56, 68, 88))
        };
        let rounding = egui::Rounding::same(6.0_f32);
        ui.painter().rect_filled(rect, rounding, bg);
        ui.painter().rect_stroke(rect, rounding, border);
        ui.painter().galley(
            Pos2::new(
                rect.center().x - galley.size().x * 0.5_f32,
                rect.center().y - galley.size().y * 0.5_f32,
            ),
            galley,
            text_color,
        );
    }
    resp.clicked()
}

fn unix_timestamp_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ============================================================================
// スクラッチパッド & 内蔵ビジュアルサンプル
// ============================================================================

fn build_scratchpad_artifact(state: &StudioState) -> StudioArtifact {
    let kind = match state.scratchpad_format.as_str() {
        "svg" => ArtifactKind::VectorSvg,
        "chart" => ArtifactKind::DataChart,
        _ => ArtifactKind::TreeGraph,
    };
    StudioArtifact {
        id: "scratchpad:live".to_string(),
        title: "ライブ編集スクラッチパッド".to_string(),
        kind,
        format_hint: state.scratchpad_format.clone(),
        content: state.scratchpad_text.clone(),
        source: ArtifactSource::Scratchpad,
    }
}

fn builtin_sample_artifacts() -> Vec<StudioArtifact> {
    vec![
        StudioArtifact {
            id: "sample:mermaid_arch".to_string(),
            title: "Swarm 並列ロール & 2層ガードレール図".to_string(),
            kind: ArtifactKind::TreeGraph,
            format_hint: "mermaid".to_string(),
            content: sample_mermaid_source().to_string(),
            source: ArtifactSource::Sample,
        },
        StudioArtifact {
            id: "sample:svg_grid".to_string(),
            title: "星空と超高圧ネットワーク (SVG イラスト)".to_string(),
            kind: ArtifactKind::VectorSvg,
            format_hint: "svg".to_string(),
            content: sample_svg_source().to_string(),
            source: ArtifactSource::Sample,
        },
        StudioArtifact {
            id: "sample:chart_perf".to_string(),
            title: "ロール別スループット比較チャート".to_string(),
            kind: ArtifactKind::DataChart,
            format_hint: "chart".to_string(),
            content: sample_chart_source().to_string(),
            source: ArtifactSource::Sample,
        },
    ]
}

fn sample_mermaid_source() -> &'static str {
    r#"graph TD
    Goal([ユーザータスク投入]) --> Coord[Coordinator 自動分割]
    Coord --> R1(PureCalc 数値解析)
    Coord --> R2(CodeBuilder 実装生成)
    Coord --> R3(SvgIllustrator 図解生成)
    R1 -->|eval_pure| T1((無条件 Tier-1 通過))
    R2 --> Gate{3段階ティア判定}
    Gate -->|ハッシュ一致| T1
    Gate -->|新規書込/実行| T2[Tier-2 Diff承認キュー]
    T2 -->|承認後キャッシュ| Out([AI 出力スタジオ描画])
    T1 --> Out
    R3 -->|Mermaid / SVG| Out"#
}

fn sample_tree_source() -> &'static str {
    r#"agent-work
├── examples
│   ├── mandelbrot_gen
│   │   ├── Cargo.toml
│   │   └── src/main.rs
│   └── matrix_calc
└── outputs
    ├── ai_art_mandelbrot.ppm
    └── architecture.mmd"#
}

fn sample_svg_source() -> &'static str {
    r##"<svg viewBox="0 0 800 500" width="800" height="500">
  <defs>
    <linearGradient id="nightSky" x1="0%" y1="0%" x2="0%" y2="100%">
      <stop offset="0%" stop-color="#0b132b" />
      <stop offset="100%" stop-color="#1c2541" />
    </linearGradient>
    <linearGradient id="horizonGlow" x1="0%" y1="0%" x2="100%" y2="0%">
      <stop offset="0%" stop-color="#3a86ff" />
      <stop offset="100%" stop-color="#8338ec" />
    </linearGradient>
  </defs>
  <rect x="0" y="0" width="800" height="500" fill="url(#nightSky)" />
  <circle cx="650" cy="95" r="44" fill="#ffd166" fill-opacity="0.9" />
  <circle cx="632" cy="85" r="38" fill="#0f1833" />
  <circle cx="140" cy="70" r="3" fill="#ffffff" />
  <circle cx="260" cy="115" r="2.5" fill="#90e0ef" />
  <circle cx="420" cy="60" r="3" fill="#ffffff" />
  <circle cx="510" cy="130" r="2" fill="#caf0f8" />
  <polygon points="0,420 180,290 340,420" fill="#141e38" />
  <polygon points="240,420 460,260 680,420" fill="#192647" />
  <polygon points="520,420 710,305 800,420" fill="#131c35" />
  <rect x="0" y="415" width="800" height="85" fill="#090e1a" />
  <rect x="0" y="413" width="800" height="4" fill="url(#horizonGlow)" />
  <polygon points="180,415 215,210 235,210 270,415 250,415 225,245 200,415" fill="none" stroke="#4cc9f0" stroke-width="3" />
  <line x1="165" y1="255" x2="285" y2="255" stroke="#4cc9f0" stroke-width="3" />
  <line x1="175" y1="305" x2="275" y2="305" stroke="#4cc9f0" stroke-width="2.5" />
  <polygon points="530,415 565,210 585,210 620,415 600,415 575,245 550,415" fill="none" stroke="#4cc9f0" stroke-width="3" />
  <line x1="515" y1="255" x2="635" y2="255" stroke="#4cc9f0" stroke-width="3" />
  <line x1="525" y1="305" x2="625" y2="305" stroke="#4cc9f0" stroke-width="2.5" />
  <path d="M 285 255 Q 400 320 515 255" fill="none" stroke="#72efdd" stroke-width="2.5" />
  <path d="M 275 305 Q 400 365 525 305" fill="none" stroke="#56cfe1" stroke-width="2" />
  <circle cx="400" cy="288" r="10" fill="#80ffdb" fill-opacity="0.85" />
  <text x="400" y="465" font-size="18" fill="#caf0f8" text-anchor="middle">AI Output Studio — Vector &amp; Graph Stage</text>
</svg>"##
}

fn sample_chart_source() -> &'static str {
    r#"{
  "title": "並列ロール別 処理ステップ & 自動通過率",
  "kind": "bar",
  "labels": ["PureCalc", "GraphArchitect", "CodeBuilder", "TestRunner"],
  "series": [
    { "name": "完了タスク数", "values": [14, 9, 11, 10] },
    { "name": "Tier-1 自動通過", "values": [14, 9, 7, 8] }
  ]
}"#
}
