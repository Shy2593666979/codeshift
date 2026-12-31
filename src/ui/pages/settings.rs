use crate::core::services::{system, tray, updater};
use crate::ui::app::*;

const REPO_URL: &str = "https://github.com/Shy2593666979/codeshift";

#[derive(Default)]
pub(crate) struct UpdateState {
    pub(crate) checking: bool,
    pub(crate) check_spin_gen: u64,
    pub(crate) checked_up_to_date: bool,
    pub(crate) available: Option<updater::ReleaseInfo>,
    pub(crate) downloading: bool,
    pub(crate) downloaded_bytes: u64,
    pub(crate) total_bytes: u64,
    pub(crate) phase: &'static str,
    pub(crate) error: Option<String>,
    pub(crate) last_checked_at: Option<Instant>,
}

impl UpdateState {
    pub(crate) fn download_pct(&self) -> u8 {
        if self.total_bytes == 0 {
            return 0;
        }
        ((self.downloaded_bytes.saturating_mul(100)) / self.total_bytes).min(100) as u8
    }

    pub(crate) fn set_demo(&mut self, downloading: bool) {
        self.checking = false;
        self.checked_up_to_date = false;
        self.error = None;
        self.available = Some(updater::ReleaseInfo {
            version: "0.2.0".to_string(),
            html_url: "https://github.com/Shy2593666979/codeshift/releases/tag/v0.2.0".to_string(),
            setup_url: Some(
                "https://github.com/Shy2593666979/codeshift/releases/download/v0.2.0/CodeShift-Setup.exe"
                    .to_string(),
            ),
            setup_size: 6_420_000,
            checksums_url: None,
        });
        self.downloading = downloading;
        self.downloaded_bytes = if downloading { 3_980_000 } else { 0 };
        self.total_bytes = 6_420_000;
        self.phase = if downloading {
            "正在下载新版本安装包…"
        } else {
            ""
        };
    }
}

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

    pub(crate) fn maybe_auto_check_updates(&mut self, min_gap: Duration, cx: &mut Context<Self>) {
        if self.update.checking || self.update.downloading || quota::is_demo_mode() {
            return;
        }
        if self
            .update
            .last_checked_at
            .is_some_and(|t| t.elapsed() < min_gap)
        {
            return;
        }
        self.check_for_updates(false, cx);
    }

    pub(crate) fn check_for_updates(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.update.checking || self.update.downloading || quota::is_demo_mode() {
            return;
        }
        let started = Instant::now();
        self.update.checking = true;
        self.update.last_checked_at = Some(started);
        self.update.check_spin_gen = self.update.check_spin_gen.wrapping_add(1);
        if manual {
            self.update.error = None;
            self.update.checked_up_to_date = false;
        }
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { updater::check_latest() })
                .await;
            if manual {
                let min_spin = Duration::from_millis(650);
                let elapsed = started.elapsed();
                if elapsed < min_spin {
                    cx.background_executor().timer(min_spin - elapsed).await;
                }
            }
            let _ = weak.update(cx, |this, cx| {
                this.update.checking = false;
                match res {
                    Ok(Some(release)) => {
                        this.update.available = Some(release);
                        this.update.checked_up_to_date = false;
                        this.update.error = None;
                    }
                    Ok(None) => {
                        this.update.available = None;
                        if manual {
                            this.update.checked_up_to_date = true;
                            this.update.error = None;
                        }
                    }
                    Err(err) => {
                        if manual {
                            this.update.error = Some(err.to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn start_app_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.update.downloading {
            return;
        }
        let Some(release) = self.update.available.clone() else {
            return;
        };
        if quota::is_demo_mode() {
            window.push_notification(Notification::info("演示模式不下载安装包"), cx);
            return;
        }
        if release.setup_url.is_none() {
            let _ = system::open_url(&release.html_url);
            return;
        }

        self.update.downloading = true;
        self.update.downloaded_bytes = 0;
        self.update.total_bytes = release.setup_size;
        self.update.phase = "正在连接下载服务器…";
        self.update.error = None;
        cx.notify();

        let progress = updater::DownloadProgress::new(release.setup_size);
        let progress_poll = progress.clone();
        let progress_bg = progress.clone();

        cx.spawn(async move |weak, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let (dl, tot, phase) = progress_poll.snapshot();
            let keep_going = weak
                .update(cx, |this, cx| {
                    if !this.update.downloading {
                        return false;
                    }
                    this.update.downloaded_bytes = dl;
                    if tot > 0 {
                        this.update.total_bytes = tot;
                    }
                    this.update.phase = phase;
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !keep_going {
                break;
            }
        })
        .detach();

        cx.spawn(async move |weak, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    let path = updater::download_and_verify_installer(&release, &progress_bg)?;
                    updater::launch_installer(&path)?;
                    anyhow::Ok(())
                })
                .await;

            match res {
                Ok(()) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.update.downloading = false;
                        this.update.phase = "已启动安装程序，正在退出旧版本…";
                        cx.notify();
                        tray::shutdown();
                        cx.quit();
                    });
                }
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.update.downloading = false;
                        this.update.error = Some(err.to_string());
                        cx.notify();
                    });
                }
            }
        })
        .detach();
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
                            .child({
                                let checking = self.update.checking;
                                let downloading = self.update.downloading;
                                let up_to_date =
                                    self.update.checked_up_to_date && self.update.available.is_none();
                                let has_update = self.update.available.is_some();
                                let check_icon: AnyElement = if checking {
                                    Icon::default()
                                        .path("icons/refresh.svg")
                                        .size(px(13.))
                                        .with_animation(
                                            ("update-check-spin", self.update.check_spin_gen),
                                            Animation::new(Duration::from_millis(1050)).repeat(),
                                            |this, delta| {
                                                this.transform(Transformation::rotate(percentage(
                                                    delta.clamp(0., 1.),
                                                )))
                                            },
                                        )
                                        .into_any_element()
                                } else {
                                    Icon::default()
                                        .path("icons/refresh.svg")
                                        .size(px(13.))
                                        .into_any_element()
                                };

                                row()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(div().font_medium().child(format!(
                                                "CodeShift v{}",
                                                env!("CARGO_PKG_VERSION")
                                            )))
                                            .when(up_to_date, |el| {
                                                el.child(
                                                    div()
                                                        .px_2()
                                                        .py(px(2.))
                                                        .rounded(px(5.))
                                                        .bg(p.system_green_soft_bg)
                                                        .text_size(px(type_scale::BADGE))
                                                        .font_medium()
                                                        .text_color(p.system_green_soft_text)
                                                        .ui_text("已是最新版"),
                                                )
                                            })
                                            .when(has_update, |el| {
                                                el.child(
                                                    div()
                                                        .px_2()
                                                        .py(px(2.))
                                                        .rounded(px(5.))
                                                        .bg(p.system_blue_soft_bg)
                                                        .text_size(px(type_scale::BADGE))
                                                        .font_semibold()
                                                        .text_color(p.system_blue_soft_text)
                                                        .ui_text("有新版本"),
                                                )
                                            }),
                                    )
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                h_flex()
                                                    .id("set-check-update")
                                                    .h(px(30.))
                                                    .px_3()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .rounded(px(7.))
                                                    .bg(p.secondary_fill)
                                                    .text_size(px(type_scale::CAPTION))
                                                    .font_medium()
                                                    .text_color(p.label_primary)
                                                    .when(!checking && !downloading, |el| {
                                                        el.cursor_pointer()
                                                            .hover(move |s| {
                                                                s.bg(p.secondary_fill_hover)
                                                            })
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.check_for_updates(
                                                                        true, cx,
                                                                    );
                                                                },
                                                            ))
                                                    })
                                                    .when(downloading, |el| el.opacity(0.5))
                                                    .child(check_icon)
                                                    .ui_text("检查更新"),
                                            )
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
                                                        if let Err(err) = system::open_url(REPO_URL)
                                                        {
                                                            window.push_notification(
                                                                Notification::error(
                                                                    err.to_string(),
                                                                ),
                                                                cx,
                                                            );
                                                        }
                                                    })),
                                            ),
                                    )
                            })
                            .when_some(self.update.available.clone(), |el, rel| {
                                let downloading = self.update.downloading;
                                let pct = self.update.download_pct();
                                let phase = if self.update.phase.is_empty() {
                                    "正在下载新版本安装包…"
                                } else {
                                    self.update.phase
                                };
                                let dl_text = if self.update.total_bytes > 0 {
                                    format!(
                                        "{} / {} · {}%",
                                        updater::format_mb(self.update.downloaded_bytes),
                                        updater::format_mb(self.update.total_bytes),
                                        pct
                                    )
                                } else {
                                    format!("{pct}%")
                                };

                                el.child(div().mx_4().h(px(1.)).bg(p.hairline)).child(
                                    v_flex()
                                        .w_full()
                                        .px_4()
                                        .py_3p5()
                                        .gap_2p5()
                                        .bg(p.code_bg)
                                        .child(if downloading {
                                            v_flex()
                                                .w_full()
                                                .gap_2()
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .gap_3()
                                                        .child(
                                                            h_flex()
                                                                .items_center()
                                                                .gap_2()
                                                                .child(
                                                                    Icon::default()
                                                                        .path("icons/refresh.svg")
                                                                        .size(px(14.))
                                                                        .text_color(
                                                                            p.system_blue_soft_text,
                                                                        )
                                                                        .with_animation(
                                                                            "update-dl-spin",
                                                                            Animation::new(
                                                                                Duration::from_millis(
                                                                                    1050,
                                                                                ),
                                                                            )
                                                                            .repeat(),
                                                                            |this, delta| {
                                                                                this.transform(
                                                                                    Transformation::rotate(
                                                                                        percentage(
                                                                                            delta.clamp(
                                                                                                0., 1.,
                                                                                            ),
                                                                                        ),
                                                                                    ),
                                                                                )
                                                                            },
                                                                        ),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .font_medium()
                                                                        .text_size(px(
                                                                            type_scale::CAPTION,
                                                                        ))
                                                                        .ui_text(phase),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(type_scale::CAPTION))
                                                                .font_semibold()
                                                                .text_color(p.system_blue_soft_text)
                                                                .child(dl_text),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .h(px(7.))
                                                        .rounded_full()
                                                        .bg(p.progress_track)
                                                        .overflow_hidden()
                                                        .child(
                                                            div()
                                                                .h_full()
                                                                .w(relative(
                                                                    (pct as f32 / 100.0)
                                                                        .clamp(0.03, 1.0),
                                                                ))
                                                                .rounded_full()
                                                                .bg(p.accent_fill),
                                                        ),
                                                )
                                                .into_any_element()
                                        } else {
                                            h_flex()
                                                .w_full()
                                                .items_center()
                                                .justify_between()
                                                .gap_3()
                                                .child(
                                                    h_flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .size(px(7.))
                                                                .rounded_full()
                                                                .bg(p.accent_fill),
                                                        )
                                                        .child(
                                                            div()
                                                                .font_semibold()
                                                                .text_color(p.label_primary)
                                                                .ui_text(format!(
                                                                    "发现新版本 v{}",
                                                                    rel.version
                                                                )),
                                                        ),
                                                )
                                                .child(
                                                    h_flex()
                                                        .id("set-install-update")
                                                        .h(px(30.))
                                                        .px_3p5()
                                                        .items_center()
                                                        .rounded(px(7.))
                                                        .cursor_pointer()
                                                        .bg(p.accent_fill)
                                                        .text_size(px(type_scale::CAPTION))
                                                        .font_semibold()
                                                        .text_color(rgb(0xFFFFFF))
                                                        .hover(move |s| s.bg(p.accent_fill_hover))
                                                        .active(|s| s.opacity(0.84))
                                                        .ui_text("立即更新")
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.start_app_update(window, cx);
                                                            },
                                                        )),
                                                )
                                                .into_any_element()
                                        }),
                                )
                            })
                            .when_some(self.update.error.clone(), |el, err| {
                                el.child(div().mx_4().h(px(1.)).bg(p.hairline)).child(
                                    h_flex()
                                        .w_full()
                                        .px_4()
                                        .py_2p5()
                                        .items_center()
                                        .justify_between()
                                        .gap_3()
                                        .bg(p.system_red_soft_bg)
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_size(px(type_scale::CAPTION))
                                                .text_color(p.system_red)
                                                .ui_text(err),
                                        ),
                                )
                            }),
                    ),
            )
    }
}
