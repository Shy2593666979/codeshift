#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;
mod ui;

pub(crate) use crate::core::providers::{self as provider, agy, agy_env, codex, codex_switch};
pub(crate) use crate::core::services::{cli, scheduler, usage};
pub(crate) use crate::core::{db, demo, quota, totp, vault};
pub(crate) use crate::ui::theme::palette;

use crate::ui::CodeShiftApp;
use gpui_kit::assets::{Assets, icon_assets};
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use std::borrow::Cow;

icon_assets!(
    ExtraIcons,
    [
        KeyRound,
        Pencil,
        Trash,
        ShieldCheck,
        Lock,
        Clock,
        Calendar,
        CalendarPlus,
        Folder,
        MessageSquare,
        ChevronDown,
        ChevronLeft,
        ChevronRight,
        ChevronUp,
        ArrowRight,
        ArrowUp,
        HardDrive,
        Files,
        Ellipsis,
        AppWindowMac,
        LogOut,
        ChartColumn
    ]
);

pub const LOGO_APP: &str = "icons/brand-codeshift.svg";
pub const LOGO_CODEX: &str = "icons/brand-codex.svg";
pub const LOGO_CLAUDE_CODE: &str = "icons/brand-claude-code.svg";
pub const LOGO_OPENCODE: &str = "icons/brand-opencode.svg";
pub const LOGO_OPENCODE_DARK: &str = "icons/brand-opencode-dark.svg";
pub const LOGO_AGY: &str = "icons/brand-antigravity.png";
pub const LOGO_2FA: &str = "icons/brand-2fa.svg";
pub const LOGO_APIKEY: &str = "icons/brand-apikey.svg";

const CUSTOM_ASSETS: &[(&str, &[u8])] = &[
    (
        "icons/storage-drive.svg",
        include_bytes!("../assets/icons/storage-drive.svg"),
    ),
    (
        "icons/storage-folder.svg",
        include_bytes!("../assets/icons/storage-folder.svg"),
    ),
    (
        LOGO_AGY,
        include_bytes!("../assets/icons/brand-antigravity.png"),
    ),
    ("icons/cli.svg", include_bytes!("../assets/icons/cli.svg")),
    ("icons/refresh.svg", include_bytes!("../assets/icons/refresh.svg")),
    (
        "icons/session-chat.svg",
        include_bytes!("../assets/icons/session-chat.svg"),
    ),
    (
        LOGO_APP,
        include_bytes!("../assets/icons/brand-codeshift.svg"),
    ),
    (
        LOGO_CODEX,
        include_bytes!("../assets/icons/brand-codex.svg"),
    ),
    (
        LOGO_CLAUDE_CODE,
        include_bytes!("../assets/icons/brand-claude-code.svg"),
    ),
    (
        LOGO_OPENCODE,
        include_bytes!("../assets/icons/brand-opencode.svg"),
    ),
    (
        LOGO_OPENCODE_DARK,
        include_bytes!("../assets/icons/brand-opencode-dark.svg"),
    ),
    (LOGO_2FA, include_bytes!("../assets/icons/brand-2fa.svg")),
    (
        LOGO_APIKEY,
        include_bytes!("../assets/icons/brand-apikey.svg"),
    ),
];

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        for (name, bytes) in CUSTOM_ASSETS {
            if path == *name {
                return Ok(Some(Cow::Borrowed(bytes)));
            }
        }
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items = Assets.list(path)?;
        items.extend(ExtraIcons.list(path)?);
        for (name, _) in CUSTOM_ASSETS {
            if name.starts_with(path) {
                items.push((*name).into());
            }
        }
        Ok(items)
    }
}

fn main() {
    let demo_mode = quota::is_demo_mode();
    let start_in_tray = !demo_mode && std::env::args().any(|a| a == "--tray");

    if !demo_mode && crate::core::services::tray::activate_existing_instance() {
        return;
    }

    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            palette::apply_theme(false, None, cx);

            let bounds = Bounds::centered(None, size(px(1040.), px(680.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(860.), px(560.))),
                app_owns_titlebar_drag: false,
                ..TitleBar::window_options()
            };

            gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("CodeShift");
                let view = cx.new(|cx| CodeShiftApp::new(window, cx));
                if !demo_mode {
                    let close_to_tray = view.read(cx).close_to_tray;
                    let is_dark = view.read(cx).is_dark;
                    crate::core::services::tray::set_dark_mode(is_dark);
                    let main_hwnd = crate::core::services::tray::find_current_thread_main_hwnd();
                    let (menu_tx, menu_rx) = std::sync::mpsc::channel::<(f32, f32)>();
                    let menu_rx = std::sync::Arc::new(std::sync::Mutex::new(menu_rx));
                    cx.spawn(async move |cx| {
                        loop {
                            let rx_ref = menu_rx.clone();
                            let next = cx
                                .background_executor()
                                .spawn(async move { rx_ref.lock().ok()?.recv().ok() })
                                .await;
                            let Some((x, y)) = next else { break };
                            cx.update(|cx| crate::ui::tray_menu::open_tray_popup(x, y, cx));
                        }
                    })
                    .detach();
                    crate::core::services::tray::start(main_hwnd, close_to_tray, menu_tx);
                    if start_in_tray {
                        crate::core::services::tray::hide_main_window();
                    }
                    window.on_window_should_close(cx, |_window, _cx| {
                        if crate::core::services::tray::should_allow_close() {
                            crate::core::services::tray::shutdown();
                            true
                        } else {
                            crate::core::services::tray::hide_main_window();
                            false
                        }
                    });
                }
                view
            })
            .detach_and_log_err(cx);

            if !start_in_tray {
                cx.activate(true);
            }
        });
}
