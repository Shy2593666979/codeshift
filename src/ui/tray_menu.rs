use crate::core::services::tray;
use crate::palette::{self, ApplePalette};
use crate::ui::app::type_scale;
use crate::ui::theme::typography::UiText;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::*;
use std::cell::RefCell;
use std::time::Duration;

const POPUP_TITLE: &str = "CodeShiftTrayMenu";

thread_local! {
    static ACTIVE_POPUP: RefCell<Option<AnyWindowHandle>> = const { RefCell::new(None) };
}

pub(crate) struct TrayMenuPopup {
    _dismiss_task: Task<()>,
}

impl TrayMenuPopup {
    fn new(hwnd: isize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Because the popup uses WS_EX_NOACTIVATE (so Windows' tray overflow flyout stays
        // steady while hovering), watch for Escape or any fresh click outside the popup rect.
        let dismiss_task = cx.spawn_in(window, async move |_, cx| {
            let mut prev_down = true; // ignore any button still held at open instant
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(25))
                    .await;
                let (outside_or_esc, btn_down) = tray::is_escape_or_outside_click(hwnd);
                let fresh_dismiss = outside_or_esc && (!btn_down || !prev_down);
                prev_down = btn_down;
                if fresh_dismiss {
                    let _ = cx.update(|window, _| {
                        window.remove_window();
                    });
                    break;
                }
            }
        });
        Self {
            _dismiss_task: dismiss_task,
        }
    }
}

impl Render for TrayMenuPopup {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = ApplePalette::for_mode(tray::is_dark_mode());

        v_flex()
            .id("tray-menu-root")
            .size_full()
            .p(px(6.))
            .gap(px(2.))
            .justify_center()
            .bg(p.modal_bg)
            .font(palette::ui_font())
            .text_size(px(type_scale::BODY))
            .text_color(p.label_primary)
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, _| {
                if event.keystroke.key == "escape" {
                    window.remove_window();
                }
            }))
            .child(
                h_flex()
                    .id("tray-show-main")
                    .w_full()
                    .h(px(34.))
                    .px_2p5()
                    .gap_2()
                    .items_center()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .font_medium()
                    .text_color(p.label_primary)
                    .hover(move |s| {
                        s.bg(p.nav_selected_bg)
                            .text_color(p.system_blue_soft_text)
                    })
                    .active(|s| s.opacity(0.8))
                    .child(Icon::new(LucideIcon::AppWindowMac).size(px(15.)))
                    .ui_text("打开主窗口")
                    .on_click(|_, window, _| {
                        window.remove_window();
                        tray::show_main_window();
                    }),
            )
            .child(div().mx_1p5().my(px(1.)).h(px(1.)).bg(p.hairline))
            .child(
                h_flex()
                    .id("tray-quit-app")
                    .w_full()
                    .h(px(34.))
                    .px_2p5()
                    .gap_2()
                    .items_center()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .font_medium()
                    .text_color(p.system_red)
                    .hover(move |s| s.bg(p.system_red_soft_bg))
                    .active(|s| s.opacity(0.8))
                    .child(Icon::new(LucideIcon::LogOut).size(px(15.)))
                    .ui_text("退出")
                    .on_click(|_, window, _| {
                        window.remove_window();
                        tray::quit_app();
                    }),
            )
    }
}

pub(crate) fn open_tray_popup(x: f32, y: f32, cx: &mut App) {
    // Close any previously open tray popup cleanly first.
    let prev = ACTIVE_POPUP.with(|cell| cell.borrow_mut().take());
    if let Some(handle) = prev {
        let _ = cx.update_window(handle, |_, window, _| {
            window.remove_window();
        });
    }

    let bounds = Bounds::new(
        point(px(x), px(y)),
        size(px(tray::POPUP_WIDTH), px(tray::POPUP_HEIGHT)),
    );
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        window_decorations: Some(WindowDecorations::Client),
        ..Default::default()
    };

    cx.open_window(options, |window, cx| {
        window.set_window_title(POPUP_TITLE);
        let hwnd = tray::find_thread_hwnd_by_title(POPUP_TITLE);
        tray::style_popup_hwnd(hwnd, tray::is_dark_mode());
        let handle = window.window_handle();
        ACTIVE_POPUP.with(|cell| {
            *cell.borrow_mut() = Some(handle);
        });
        cx.new(|cx| TrayMenuPopup::new(hwnd, window, cx))
    })
    .detach_and_log_err(cx);
}
