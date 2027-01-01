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

/// Windows / Linux の標準システムフォントから日本語グリフを読み込んで文字化けを防止する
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
        for file in [
            "YuGothM.ttc",
            "YuGothR.ttc",
            "BIZ-UDGothicR.ttc",
            "meiryo.ttc",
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

    let mut loaded_bytes: Option<(String, Vec<u8>)> = None;
    for path in candidates {
        if path.is_file() {
            if let Ok(bytes) = std::fs::read(&path) {
                loaded_bytes = Some((path.display().to_string(), bytes));
                break;
            }
        }
    }

    let Some((font_path, bytes)) = loaded_bytes else {
        tracing::warn!(
            "Japanese system font not found; set AGENT_GUI_FONT=/path/to/font.ttf if characters fail to render"
        );
        return;
    };

    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "jp_fallback".to_string(),
        egui::FontData::from_owned(bytes).into(),
    );

    // 英数字・記号の等幅アライメントは標準フォントを維持しつつ、日本語グリフをフォールバック補完
    if let Some(prop) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        prop.push("jp_fallback".to_string());
    }
    if let Some(mono) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
        mono.push("jp_fallback".to_string());
    }

    ctx.set_fonts(fonts);
    tracing::info!("Loaded Japanese fallback font: {font_path}");
}
