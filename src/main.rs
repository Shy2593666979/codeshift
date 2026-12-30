#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;
mod ui;

pub(crate) use crate::core::providers::{self as provider, agy, agy_env, codex, codex_switch};
pub(crate) use crate::core::services::{cli, scheduler};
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
        HardDrive,
        Files,
        Ellipsis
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
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            palette::apply_theme(false, None, cx);

            let bounds = Bounds::centered(None, size(px(1040.), px(680.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(860.), px(560.))),
                app_owns_titlebar_drag: false,
                ..TitleBar::window_options()
            };

            gpui_kit::open_window(options, cx, |window, cx| {
                window.set_window_title("CodeShift");
                cx.new(|cx| CodeShiftApp::new(window, cx))
            })
            .detach_and_log_err(cx);

            cx.activate(true);
        });
}
