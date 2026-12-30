use crate::core::services::{system, tray};
use crate::ui::app::*;

const REPO_URL: &str = "https://github.com/Shy2593666979/codeshift";

fn render_ios_switch(
    id: &'static str,
    on: bool,
    p: &ApplePalette,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_flex()
        .id(id)
        .w(px(42.))
        .h(px(24.))
        .p(px(3.))
        .rounded_full()
        .cursor_pointer()
        .bg(if on {
            p.accent_fill
        } else if p.is_dark {
            rgb(0x515867).into()
        } else {
            rgb(0xCBD3DF).into()
        })
        .when(on, |el| el.justify_end())
        .items_center()
        .child(div().size(px(18.)).rounded_full().bg(rgb(0xffffff)))
        .on_click(on_toggle)
}

impl CodeShiftApp {
    pub(crate) fn refresh_settings_state(&mut self) {
        if !quota::is_demo_mode() {
            self.autostart = system::is_autostart_enabled();
        }
    }

    pub(crate) fn toggle_autostart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = !self.autostart;
        if quota::is_demo_mode() {
            self.autostart = next;
            cx.notify();
            return;
        }
        match system::set_autostart(next) {
            Ok(()) => {
                self.autostart = next;
                window.push_notification(
                    Notification::success(if next {
                        "已开启开机自动启动"
                    } else {
                        "已关闭开机自动启动"
                    }),
                    cx,
                );
            }
            Err(err) => {
                window.push_notification(Notification::error(err.to_string()), cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn toggle_close_to_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = !self.close_to_tray;
        if let Err(err) = self
            .db
            .set_setting(SETTING_CLOSE_TO_TRAY, if next { "1" } else { "0" })
        {
            window.push_notification(Notification::error(err.to_string()), cx);
            return;
        }
        self.close_to_tray = next;
        if !quota::is_demo_mode() {
            tray::set_close_to_tray(next);
        }
        window.push_notification(
            Notification::success(if next {
                "关闭窗口时将最小化到系统托盘"
            } else {
                "关闭窗口时将直接退出应用"
            }),
            cx,
        );
        cx.notify();
    }

    pub(crate) fn toggle_prevent_sleep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = !self.prevent_sleep;
        if let Err(err) = self
            .db
            .set_setting(SETTING_PREVENT_SLEEP, if next { "1" } else { "0" })
        {
            window.push_notification(Notification::error(err.to_string()), cx);
            return;
        }
        self.prevent_sleep = next;
        if !quota::is_demo_mode() {
            let _ = system::set_prevent_sleep(next);
        }
        window.push_notification(
            Notification::success(if next {
                "已开启防自动睡眠（锁屏与熄屏不受影响）"
            } else {
                "已恢复系统默认睡眠策略"
            }),
            cx,
        );
        cx.notify();
    }

    pub(crate) fn render_settings_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let is_dark = self.is_dark;
        let data_dir = self.db.data_dir();

        let section_title = |text: &'static str| {
            div()
                .px_1()
                .text_size(px(type_scale::CAPTION))
                .font_semibold()
                .text_color(p.label_tertiary)
                .ui_text(text)
        };

        let card = || {
            v_flex()
                .w_full()
                .rounded(px(14.))
                .bg(p.group_bg)
                .border_1()
                .border_color(p.group_border)
                .overflow_hidden()
        };

        let row = || {
            h_flex()
                .w_full()
                .h(px(54.))
                .px_4()
                .items_center()
                .justify_between()
                .gap_4()
        };

        let theme_pill = |id: &'static str, label: &'static str, icon: IconName, dark: bool| {
            let active = is_dark == dark;
            h_flex()
                .id(id)
                .h_full()
                .px_3p5()
                .gap_1p5()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .cursor_pointer()
                .text_size(px(type_scale::BODY))
                .when(active, |el| {
                    el.bg(p.segmented_thumb)
                        .font_semibold()
                        .text_color(p.system_blue_soft_text)
                        .shadow(p.thumb_shadow())
                })
                .when(!active, |el| {
                    el.font_medium()
                        .text_color(p.label_secondary)
                        .hover(move |s| s.text_color(p.system_blue_soft_text))
                })
                .child(Icon::new(icon).size(px(14.)))
                .ui_text(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.is_dark != dark {
                        this.set_theme_mode(dark, window, cx);
                    }
                }))
        };

        v_flex()
            .w_full()
            .px_7()
            .pt_4()
            .pb_6()
            .gap_5()
            .text_size(px(type_scale::BODY))
            .text_color(p.label_primary)
            // Pure bold header matching all tool pages
            .child(
                div()
                    .text_size(px(type_scale::PAGE_TITLE))
                    .font_bold()
                    .text_color(p.label_primary)
                    .ui_text("设置"),
            )
            // Section 1: 外观
            .child(
                v_flex()
                    .gap_2()
                    .child(section_title("外观"))
                    .child(
                        card().child(
                            row()
                                .child(div().font_medium().ui_text("主题外观"))
                                .child(
                                    h_flex()
                                        .h(px(34.))
                                        .p(px(3.))
                                        .gap(px(2.))
                                        .items_center()
                                        .rounded(px(8.))
                                        .bg(p.segmented_trough)
                                        .child(theme_pill("set-theme-light", "浅色", IconName::Sun, false))
                                        .child(theme_pill("set-theme-dark", "深色", IconName::Moon, true)),
                                ),
                        ),
                    ),
            )
            // Section 2: 系统与后台
            .child(
                v_flex()
                    .gap_2()
                    .child(section_title("系统与后台"))
                    .child(
                        card()
                            .child(
                                row()
                                    .child(div().font_medium().ui_text("开机自动启动"))
                                    .child(render_ios_switch(
                                        "set-autostart",
                                        self.autostart,
                                        &p,
                                        cx.listener(|this, _, window, cx| {
                                            this.toggle_autostart(window, cx);
                                        }),
                                    )),
                            )
                            .child(div().mx_4().h(px(1.)).bg(p.hairline))
                            .child(
                                row()
                                    .child(div().font_medium().ui_text("关闭窗口时最小化到托盘"))
                                    .child(render_ios_switch(
                                        "set-close-to-tray",
                                        self.close_to_tray,
                                        &p,
                                        cx.listener(|this, _, window, cx| {
                                            this.toggle_close_to_tray(window, cx);
                                        }),
                                    )),
                            )
                            .child(div().mx_4().h(px(1.)).bg(p.hairline))
                            .child(
                                row()
                                    .child(div().font_medium().ui_text("锁屏后阻止系统自动休眠"))
                                    .child(render_ios_switch(
                                        "set-prevent-sleep",
                                        self.prevent_sleep,
                                        &p,
                                        cx.listener(|this, _, window, cx| {
                                            this.toggle_prevent_sleep(window, cx);
                                        }),
                                    )),
                            ),
                    ),
            )
            // Section 3: 数据与关于
            .child(
                v_flex()
                    .gap_2()
                    .child(section_title("数据与关于"))
                    .child(
                        card()
                            .child(
                                row()
                                    .child(div().font_medium().ui_text("本地数据目录"))
                                    .child(
                                        h_flex()
                                            .id("set-open-dir")
                                            .h(px(30.))
                                            .px_3()
                                            .gap_1p5()
                                            .items_center()
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .bg(p.system_blue_soft_bg)
                                            .text_size(px(type_scale::CAPTION))
                                            .font_semibold()
                                            .text_color(p.system_blue_soft_text)
                                            .hover(move |s| s.bg(p.system_blue_soft_hover))
                                            .child(Icon::new(LucideIcon::Folder).size(px(14.)))
                                            .ui_text("打开目录")
                                            .on_click(cx.listener(move |_, _, window, cx| {
                                                if quota::is_demo_mode() {
                                                    window.push_notification(
                                                        Notification::info("演示模式不打开系统目录"),
                                                        cx,
                                                    );
                                                    return;
                                                }
                                                if let Err(err) = system::open_in_explorer(&data_dir) {
                                                    window.push_notification(
                                                        Notification::error(err.to_string()),
                                                        cx,
                                                    );
                                                }
                                            })),
                                    ),
                            )
                            .child(div().mx_4().h(px(1.)).bg(p.hairline))
                            .child(
                                row()
                                    .child(div().font_medium().child(format!(
                                        "CodeShift v{}",
                                        env!("CARGO_PKG_VERSION")
                                    )))
                                    .child(
                                        h_flex()
                                            .id("set-open-repo")
                                            .h(px(30.))
                                            .px_3()
                                            .gap_1p5()
                                            .items_center()
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .bg(p.secondary_fill)
                                            .text_size(px(type_scale::CAPTION))
                                            .font_medium()
                                            .text_color(p.label_primary)
                                            .hover(move |s| s.bg(p.secondary_fill_hover))
                                            .child(Icon::new(IconName::Github).size(px(14.)))
                                            .ui_text("GitHub")
                                            .on_click(cx.listener(|_, _, window, cx| {
                                                if let Err(err) = system::open_url(REPO_URL) {
                                                    window.push_notification(
                                                        Notification::error(err.to_string()),
                                                        cx,
                                                    );
                                                }
                                            })),
                                    ),
                            ),
                    ),
            )
    }
}
