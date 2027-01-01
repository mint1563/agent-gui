mod app;
mod bridge;
mod panels;

use app::AgentGuiApp;
use eframe::egui;
use std::path::PathBuf;
use tracing_subscriber::EnvFilter;

fn main() -> eframe::Result<()> {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .try_init();

    let config_path = parse_config_arg();

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("agent-gui — Dynamic Multi-Role Swarm & Guardrail Studio")
            .with_inner_size([1440.0, 880.0])
            .with_min_inner_size([980.0, 620.0]),
        ..Default::default()
    };

    eframe::run_native(
        "agent-gui",
        native_options,
        Box::new(move |cc| {
            install_japanese_fonts(&cc.egui_ctx);
            Ok(Box::new(AgentGuiApp::new(cc, config_path)))
        }),
    )
}

/// `-c <path>` / `--config <path>` / `--config=<path>` を簡易解析（省略時は `config.toml`）
fn parse_config_arg() -> PathBuf {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "-c" || arg == "--config" {
            if let Some(val) = args.next() {
                return PathBuf::from(val);
            }
        } else if let Some(val) = arg.strip_prefix("--config=") {
            return PathBuf::from(val);
        }
    }
    PathBuf::from("config.toml")
}

/// 英数字と日本語のベースラインずれを防ぐため、日本語システムフォントをファミリ先頭(index 0)へ設定する
fn install_japanese_fonts(ctx: &egui::Context) {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Ok(custom) = std::env::var("AGENT_GUI_FONT") {
        if !custom.trim().is_empty() {
            candidates.push(PathBuf::from(custom));
        }
    }

    if cfg!(target_os = "windows") {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_string());
        let fonts_dir = PathBuf::from(windir).join("Fonts");
        // BIZ UDGothic / メイリオ はグレースケール描画でも輪郭がくっきりし、上下余白のバランスが良好
        for file in [
            "BIZ-UDGothicR.ttc",
            "meiryo.ttc",
            "YuGothM.ttc",
            "YuGothR.ttc",
            "msgothic.ttc",
        ] {
            candidates.push(fonts_dir.join(file));
        }
    } else {
        for path in [
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/opentype/ipafont-gothic/ipag.ttf",
            "/usr/share/fonts/truetype/fonts-japanese-gothic.ttf",
            "/usr/share/fonts/truetype/takao-gothic/TakaoPGothic.ttf",
        ] {
            candidates.push(PathBuf::from(path));
        }
    }

    let mut loaded: Option<(PathBuf, Vec<u8>)> = None;
    for path in candidates {
        if path.is_file() {
            if let Ok(bytes) = std::fs::read(&path) {
                loaded = Some((path, bytes));
                break;
            }
        }
    }

    let Some((font_path, bytes)) = loaded else {
        tracing::warn!(
            "Japanese system font not found; set AGENT_GUI_FONT=/path/to/font.ttf if characters fail to render"
        );
        return;
    };

    let file_name_low = font_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    // BIZ-UDGothicR.ttc は index 0 が等幅 (BIZ UDGothic)、index 1 がプロポーショナル (BIZ UDPGothic)
    let has_second_ttc_face = bytes.len() >= 12
        && &bytes[0..4] == b"ttcf"
        && u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) >= 2;
    let prop_face_index = if file_name_low == "biz-udgothicr.ttc" && has_second_ttc_face {
        1
    } else {
        0
    };

    let mut fonts = egui::FontDefinitions::default();

    let mut prop_data = egui::FontData::from_owned(bytes.clone());
    prop_data.index = prop_face_index;
    fonts
        .font_data
        .insert("jp_prop".to_string(), prop_data.into());

    let mut mono_data = egui::FontData::from_owned(bytes);
    mono_data.index = 0;
    fonts
        .font_data
        .insert("jp_mono".to_string(), mono_data.into());

    // 先頭 (index 0) に挿入することで、英数字・括弧・スラッシュと日本語を同一フォント・同一ベースラインで描画する
    if let Some(prop) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        prop.insert(0, "jp_prop".to_string());
    }
    if let Some(mono) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
        mono.insert(0, "jp_mono".to_string());
    }

    ctx.set_fonts(fonts);
    tracing::info!(
        "Loaded primary Japanese UI font: {} (prop_index={}, mono_index=0)",
        font_path.display(),
        prop_face_index
    );
}
