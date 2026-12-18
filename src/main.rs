mod apps;
mod surge;
mod ui;

use gpui_kit::*;
use ui::SurgePilotApp;

fn main() {
    if std::env::args().any(|v| v == "--check-live") {
        let w = surge::SurgeWorkspace::load();
        if w.is_draft_mode || w.error.is_some() {
            eprintln!("{}", w.error.as_deref().unwrap_or("保留草稿模式"));
            std::process::exit(1);
        }
        println!(
            "正式模式检查通过 · {} 条可编辑规则 · detached={}",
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
            titlebar: Some(TitlebarOptions {
                title: None,
                appears_transparent: true,
                traffic_light_position: Some(point(px(15.), px(17.))),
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
