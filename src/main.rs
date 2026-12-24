mod apps;
mod platform;
mod surge;
mod ui;

use gpui_kit::*;
use ui::SurgePilotApp;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--convert-surge") {
        let Some(src) = args.get(pos + 1) else {
            eprintln!("用法: surge-pilot --convert-surge <surge.conf> [output.yaml]");
            std::process::exit(2);
        };
        let input = match std::fs::read_to_string(src) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("无法读取 Surge 配置 {src}: {e}");
                std::process::exit(1);
            }
        };
        let yaml = surge::mihomo::convert::convert_surge_to_mihomo_yaml(&input);
        if let Some(dst) = args.get(pos + 2) {
            if let Some(parent) = std::path::Path::new(dst).parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(parent);
                }
            }
            if let Err(e) = std::fs::write(dst, &yaml) {
                eprintln!("无法写入 mihomo 配置 {dst}: {e}");
                std::process::exit(1);
            }
            println!("已转换为 Windows mihomo / FlClash 配置: {dst}");
        } else {
            print!("{yaml}");
        }
        return;
    }
    if args.iter().any(|v| v == "--check-live") {
        let w = surge::SurgeWorkspace::load();
        if w.is_draft_mode || w.error.is_some() {
            eprintln!("{}", w.error.as_deref().unwrap_or("保留草稿模式"));
            std::process::exit(1);
        }
        println!(
            "正式模式检查通过 [{}] · {} 条可编辑规则 · detached={}",
            surge::backend_display_name(),
            w.rules.len(),
            w.detached()
        );
        match surge::hosts::Hosts::load() {
            Ok(h) => println!(
                "Host 本地 {} · 远程 {}",
                h.entries.iter().filter(|e| !e.remote).count(),
                h.entries.iter().filter(|e| e.remote).count()
            ),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1)
            }
        }
        return;
    }
    application().with_assets(assets::Assets).run(|cx| {
        init(cx);
        ui::bind_keys(cx);
        let workspace = surge::SurgeWorkspace::load();
        let bounds = Bounds::centered(None, size(px(1280.), px(820.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(980.), px(640.))),
            #[cfg(target_os = "macos")]
            titlebar: Some(TitlebarOptions {
                title: None,
                appears_transparent: true,
                traffic_light_position: Some(point(px(15.), px(17.))),
            }),
            #[cfg(not(target_os = "macos"))]
            titlebar: Some(TitlebarOptions {
                title: Some("Surge Pilot".into()),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            ..Default::default()
        };
        open_window(options, cx, move |window, cx| {
            cx.new(|cx| SurgePilotApp::new(workspace, window, cx))
        })
        .detach_and_log_err(cx);
        if std::env::var_os("GPUI_KIT_DRIVER").is_none() {
            cx.activate(true);
        }
    });
}
