use crate::core::services::migration::{
    Location, MoveProgress, Row, Stats, check_target, clean_backups, display, locations,
    migrate_with_progress, running_process_count, scan, sibling, size, stop_agent_processes,
};
use crate::core::services::system;
use crate::ui::app::*;
use std::path::PathBuf;
struct Review {
    row: Row,
    dest: Option<PathBuf>,
    backup: PathBuf,
    keep: bool,
    expanded: bool,
    error: String,
    progress_pct: u8,
    progress_phase: &'static str,
    run_error: String,
    run_notice: String,
    blocked_agent: Option<AgentProvider>,
    stopping: bool,
}
#[derive(Default)]
pub(crate) struct Page {
    review: Option<Review>,
    rows: Vec<Row>,
    busy: bool,
    cleaning: Option<PathBuf>,
    spin_gen: u64,
    pub(crate) moving: bool,
    message: String,
    failed: bool,
}

impl Page {
    pub(crate) fn set_demo_cards(&mut self) {
        self.review = None;
        self.busy = false;
        self.moving = false;
        self.cleaning = None;
        self.message.clear();
        self.failed = false;
        self.rows = vec![
            Row {
                loc: Location {
                    agent: AgentProvider::Codex,
                    name: "Codex".into(),
                    path: PathBuf::from(r"C:\Users\demo\.codex"),
                },
                link: None,
                backups: Vec::new(),
                backup_bytes: 0,
                stats: Stats {
                    sizes: [
                        5_690_000_000,
                        1_018_000_000,
                        155_000_000,
                        3_220_000_000,
                    ],
                    files: 20473,
                    links: 0,
                },
                error: String::new(),
            },
            Row {
                loc: Location {
                    agent: AgentProvider::Codex,
                    name: "Codex · .codex-2".into(),
                    path: PathBuf::from(r"C:\Users\demo\.codex-2"),
                },
                link: Some(PathBuf::from(r"D:\codex-lowcost")),
                backups: vec![PathBuf::from(
                    r"C:\Users\demo\.codex-2.codeshift-20261231-135606-571-backup",
                )],
                backup_bytes: 8_160_000_000,
                stats: Stats {
                    sizes: [
                        5_476_000_000,
                        465_350_000,
                        122_680_000,
                        2_040_000_000,
                    ],
                    files: 6368,
                    links: 0,
                },
                error: String::new(),
            },
            Row {
                loc: Location {
                    agent: AgentProvider::ClaudeCode,
                    name: "Claude Code".into(),
                    path: PathBuf::from(r"C:\Users\demo\.claude"),
                },
                link: None,
                backups: Vec::new(),
                backup_bytes: 0,
                stats: Stats {
                    sizes: [438_000, 0, 3_565_000, 20_866_000],
                    files: 957,
                    links: 0,
                },
                error: String::new(),
            },
        ];
    }

    pub(crate) fn set_demo_review(&mut self, moving: bool) {
        let row = Row {
            loc: Location {
                agent: AgentProvider::Codex,
                name: "Codex".into(),
                path: PathBuf::from(r"C:\Users\demo\.codex"),
            },
            link: None,
            backups: Vec::new(),
            backup_bytes: 0,
            stats: Stats {
                sizes: [
                    1_024 * 1024 * 968,
                    1_024 * 1024 * 553,
                    1_024 * 1024 * 130,
                    1_024 * 1024 * 2200,
                ],
                files: 7864,
                links: 0,
            },
            error: String::new(),
        };
        self.moving = moving;
        self.busy = moving;
        self.review = Some(Review {
            row,
            dest: Some(PathBuf::from(r"D:\AI-Data\Codex")),
            backup: PathBuf::from(r"C:\Users\demo\.codex.codeshift-bak"),
            keep: true,
            expanded: false,
            error: String::new(),
            progress_pct: if moving { 46 } else { 0 },
            progress_phase: if moving { "正在复制数据文件…" } else { "" },
            run_error: if moving {
                String::new()
            } else {
                "检测到 Codex 仍在后台运行（5 个进程），请退出或点击「全部关闭」后重试".into()
            },
            run_notice: String::new(),
            blocked_agent: (!moving).then_some(AgentProvider::Codex),
            stopping: false,
        });
    }
}

impl CodeShiftApp {
    pub(crate) fn scan_storage(&mut self, cx: &mut Context<Self>) {
        self.scan_storage_inner(false, cx);
    }

    fn scan_storage_inner(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.migration.busy {
            return;
        }
        self.migration.review = None;
        self.migration.busy = true;
        self.migration.spin_gen = self.migration.spin_gen.wrapping_add(1);
        let sources = locations(&self.db);
        let started = Instant::now();
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let rows = cx
                .background_executor()
                .spawn(async move { sources.into_iter().map(scan).collect() })
                .await;
            if manual {
                let min_spin = Duration::from_millis(750);
                let elapsed = started.elapsed();
                if elapsed < min_spin {
                    cx.background_executor().timer(min_spin - elapsed).await;
                }
            }
            let _ = weak.update(cx, |this, cx| {
                this.migration.rows = rows;
                this.migration.busy = false;
                cx.notify()
            });
        })
        .detach();
    }
    pub(crate) fn review_open(&self) -> bool {
        self.migration.review.is_some()
    }
    fn render_review(&self, review: &Review, compact: bool, cx: &mut Context<Self>) -> Div {
        let p = self.palette();
        let row = &review.row;
        let restore = row.link.is_some();
        let moving = self.migration.moving;
        let busy = self.migration.busy || moving;
        let blocked = self.cli.busy || self.codex_busy.is_some();
        let ready = review.dest.is_some() && !busy && !blocked && review.error.is_empty();
        let from = display(row.link.as_deref().unwrap_or(&row.loc.path));
        let to = if restore {
            display(&row.loc.path)
        } else {
            review
                .dest
                .as_deref()
                .map(display)
                .unwrap_or_else(|| "请选择目标文件夹".into())
        };
        let card = || {
            v_flex()
                .rounded(px(16.))
                .bg(p.group_bg)
                .border_1()
                .border_color(p.group_border)
                .shadow(p.group_shadow())
        };
        let heading = h_flex()
            .items_center()
            .gap_3()
            .child(
                h_flex()
                    .id("review-back")
                    .size(px(32.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(p.group_border)
                    .bg(p.group_bg)
                    .items_center()
                    .justify_center()
                    .when(!moving, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(p.secondary_fill_hover))
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_review(cx)))
                    })
                    .when(moving, |el| el.opacity(0.45))
                    .child(Icon::new(LucideIcon::ChevronLeft).size(px(18.))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(type_scale::PAGE_TITLE))
                    .font_semibold()
                    .ui_text(format!(
                        "{} {}",
                        if restore { "迁回" } else { "迁移" },
                        row.loc.name
                    )),
            )
            .child(
                div()
                    .text_size(px(type_scale::BODY))
                    .text_color(p.label_secondary)
                    .ui_text(format!("{} 个文件", row.stats.files)),
            )
            .child(div().size(px(3.)).rounded_full().bg(p.label_tertiary))
            .child(
                div()
                    .font_semibold()
                    .text_size(px(16.))
                    .child(size(row.stats.total())),
            );
        let location = |target: bool, label: &'static str, value: String| {
            v_flex()
                .min_w_0()
                .flex_1()
                .items_center()
                .gap_2()
                .child(
                    img(if target {
                        "icons/storage-folder.svg"
                    } else {
                        "icons/storage-drive.svg"
                    })
                    .w(px(if compact { 58. } else { 82. }))
                    .h(px(if compact { 48. } else { 68. })),
                )
                .child(div().font_semibold().text_size(px(15.)).ui_text(label))
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .text_size(px(type_scale::BODY))
                        .text_color(if target && !restore && review.dest.is_none() {
                            p.label_tertiary
                        } else {
                            p.label_secondary
                        })
                        .child(value.replace('\\', "\\\u{200b}")),
                )
        };
        let arrow = h_flex()
            .gap_2()
            .items_center()
            .mt(px(if compact { 9. } else { 20. }))
            .child(div().h(px(1.)).w(px(18.)).bg(p.group_border))
            .child(
                h_flex()
                    .size(px(32.))
                    .rounded_full()
                    .items_center()
                    .justify_center()
                    .bg(p.system_blue_soft_bg)
                    .child(
                        Icon::new(LucideIcon::ArrowRight)
                            .size(px(17.))
                            .text_color(p.system_blue_soft_text),
                    ),
            )
            .child(div().h(px(1.)).w(px(18.)).bg(p.group_border));
        let route = card()
            .px_5()
            .py(px(if compact { 10. } else { 16. }))
            .gap(px(if compact { 10. } else { 16. }))
            .child(
                h_flex()
                    .items_start()
                    .gap_2()
                    .child(location(false, "当前位置", from))
                    .child(arrow)
                    .child(location(true, "迁移到", to)),
            )
            .when(!review.error.is_empty(), |e| {
                e.child(
                    div()
                        .text_center()
                        .text_color(p.system_red)
                        .ui_text(review.error.clone()),
                )
            })
            .child(div().h(px(1.)).bg(p.hairline))
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(p.label_secondary)
                            .ui_text(if restore {
                                "原位置将恢复为普通文件夹，迁移盘上的副本会保留。"
                            } else {
                                "数据直接存入所选空文件夹，原路径继续可用。"
                            }),
                    )
                    .when(!restore, |e| {
                        e.child(
                            h_flex()
                                .id("pick-target")
                                .items_center()
                                .gap_2()
                                .px_4()
                                .h(px(34.))
                                .rounded(px(9.))
                                .bg(if review.dest.is_some() {
                                    p.system_blue_soft_bg
                                } else {
                                    p.accent_fill
                                })
                                .text_color(if review.dest.is_some() {
                                    p.system_blue_soft_text
                                } else {
                                    rgb(0xffffff).into()
                                })
                                .font_semibold()
                                .child(Icon::new(LucideIcon::Folder).size(px(15.)))
                                .ui_text(if busy && !moving {
                                    "选择中…"
                                } else if review.dest.is_some() {
                                    "更改位置"
                                } else {
                                    "选择文件夹"
                                })
                                .when(moving, |e| e.opacity(0.45))
                                .when(!busy, |e| {
                                    e.cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(p.accent_fill_hover).text_color(rgb(0xffffff))
                                        })
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.pick_target(cx)),
                                        )
                                }),
                        )
                    }),
            );
        let icon = |name: LucideIcon, color: Hsla, bg: Hsla| {
            h_flex()
                .size(px(34.))
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .rounded(px(10.))
                .bg(bg)
                .child(Icon::new(name).size(px(18.)).text_color(color))
        };
        let scope = h_flex()
            .id("move-scope")
            .gap_3()
            .items_center()
            .cursor_pointer()
            .py(px(if compact { 11. } else { 16. }))
            .px_5()
            .hover(move |s| s.bg(p.row_hover_bg))
            .child(icon(
                LucideIcon::Files,
                p.system_blue_soft_text,
                p.system_blue_soft_bg,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .gap_1()
                    .child(div().text_size(px(type_scale::BODY)).font_semibold().ui_text("迁移内容"))
                    .child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .text_color(p.label_secondary)
                            .ui_text("包含会话、数据库、配置和登录凭证，不含目录外的文件。"),
                    ),
            )
            .child(
                div()
                    .text_color(p.label_secondary)
                    .text_size(px(type_scale::CAPTION))
                    .ui_text(if review.expanded {
                        "收起"
                    } else {
                        "查看明细"
                    }),
            )
            .child(
                Icon::new(if review.expanded {
                    LucideIcon::ChevronUp
                } else {
                    LucideIcon::ChevronDown
                })
                .size(px(15.))
                .text_color(p.label_tertiary),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(r) = &mut this.migration.review {
                    r.expanded = !r.expanded;
                    cx.notify()
                }
            }));
        let mut settings = card().overflow_hidden().child(scope);
        if review.expanded {
            let mut details = v_flex()
                .mx_5()
                .mb_4()
                .p_4()
                .gap_2()
                .rounded(px(10.))
                .bg(p.canvas_bg)
                .text_size(px(type_scale::CAPTION));
            let mut parts = h_flex().gap_2();
            for (i, label) in ["会话记录", "数据库", "缓存", "其他文件"]
                .iter()
                .enumerate()
            {
                parts = parts.child(
                    v_flex()
                        .flex_1()
                        .gap_1()
                        .child(div().text_color(p.label_secondary).child(*label))
                        .child(
                            div()
                                .font_semibold()
                                .text_size(px(15.))
                                .child(size(row.stats.sizes[i])),
                        ),
                );
            }
            details = details
                .child(parts)
                .child(div().h(px(1.)).my_1().bg(p.hairline))
                .ui_text("会迁移　目录内的文件和共享链接。数据库也可能包含会话。")
                .child(
                    div()
                        .text_color(p.label_secondary)
                        .ui_text("不迁移　目录外的项目、应用程序和共享链接指向的外部文件。"),
                );
            if row.loc.agent == AgentProvider::Codex {
                details = details.child(
                    div()
                        .text_color(p.label_secondary)
                        .ui_text("　　　　跳过 Codex 后台服务的临时通信文件。"),
                )
            }
            settings = settings.child(details);
        }
        if !restore {
            let keep = review.keep;
            let toggle = h_flex()
                .id("keep-original")
                .w(px(42.))
                .h(px(24.))
                .p(px(3.))
                .rounded_full()
                .items_center()
                .bg(if keep {
                    p.accent_fill
                } else if p.is_dark {
                    rgb(0x515867).into()
                } else {
                    rgb(0xCBD3DF).into()
                })
                .when(keep, |e| e.justify_end())
                .when(moving, |e| e.opacity(0.5))
                .child(div().rounded_full().size(px(18.)).bg(rgb(0xffffff)))
                .when(!moving, |e| {
                    e.cursor_pointer().on_click(cx.listener(|this, _, _, cx| {
                        if let Some(r) = &mut this.migration.review {
                            r.keep = !r.keep;
                            cx.notify()
                        }
                    }))
                });
            settings = settings.child(div().h(px(1.)).mx_5().bg(p.hairline)).child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .px_5()
                    .py(px(if compact { 11. } else { 16. }))
                    .child(icon(
                        LucideIcon::ShieldCheck,
                        if keep {
                            p.system_green_soft_text
                        } else {
                            p.system_orange_text
                        },
                        if keep {
                            p.system_green_soft_bg
                        } else {
                            p.system_orange_soft_bg
                        },
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .font_semibold()
                                    .text_size(px(type_scale::BODY))
                                    .ui_text("在原盘保留备份"),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(if keep {
                                        p.label_secondary
                                    } else {
                                        p.system_orange_text
                                    })
                                    .ui_text(if keep {
                                        format!(
                                            "备份与原目录同级，约占 {}，确认迁移成功后可手动删除。",
                                            size(row.stats.total())
                                        )
                                    } else {
                                        "校验成功后永久删除原副本，不经过回收站。".into()
                                    }),
                            )
                            .when(keep && review.expanded, |e| {
                                e.child(
                                    div()
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(p.label_tertiary)
                                        .child(display(&review.backup)),
                                )
                            }),
                    )
                    .child(toggle),
            );
        }
        let status_panel: Option<AnyElement> = if moving {
            let pct = review.progress_pct.min(100);
            let phase = if review.progress_phase.is_empty() {
                "正在迁移…"
            } else {
                review.progress_phase
            };
            Some(
                card()
                    .px_5()
                    .py_4()
                    .gap_2p5()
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
                                            .size(px(15.))
                                            .text_color(p.system_blue_soft_text)
                                            .with_animation(
                                                "migration-moving-spin",
                                                Animation::new(Duration::from_millis(1050))
                                                    .repeat(),
                                                |this, delta| {
                                                    this.transform(Transformation::rotate(
                                                        percentage(delta.clamp(0., 1.)),
                                                    ))
                                                },
                                            ),
                                    )
                                    .child(
                                        div()
                                            .font_semibold()
                                            .text_size(px(type_scale::BODY))
                                            .ui_text(phase),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_bold()
                                    .text_color(p.system_blue_soft_text)
                                    .child(format!("{pct}%")),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(8.))
                            .rounded_full()
                            .bg(p.progress_track)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(relative((pct as f32 / 100.0).clamp(0.02, 1.0)))
                                    .rounded_full()
                                    .bg(p.accent_fill),
                            ),
                    )
                    .into_any_element(),
            )
        } else if !review.run_error.is_empty() {
            let blocked_agent = review.blocked_agent;
            let stopping = review.stopping;
            Some(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .rounded(px(12.))
                    .bg(p.system_red_soft_bg)
                    .border_1()
                    .border_color(p.system_red.opacity(0.24))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(p.label_primary)
                            .ui_text(review.run_error.clone()),
                    )
                    .when_some(blocked_agent, |el, agent| {
                        el.child(
                            div()
                                .id("review-stop-blocked-processes")
                                .flex_shrink_0()
                                .h(px(32.))
                                .px_3p5()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(8.))
                                .bg(p.red_fill)
                                .text_size(px(type_scale::CAPTION))
                                .font_semibold()
                                .text_color(rgb(0xFFFFFF))
                                .when(!stopping, |b| {
                                    b.cursor_pointer()
                                        .hover(move |s| s.bg(p.red_fill_hover))
                                        .active(|s| s.opacity(0.84))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.stop_blocked_processes(agent, cx);
                                        }))
                                })
                                .when(stopping, |b| b.opacity(0.65))
                                .ui_text(if stopping { "关闭中…" } else { "全部关闭" }),
                        )
                    })
                    .into_any_element(),
            )
        } else if !review.run_notice.is_empty() {
            Some(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_3()
                    .rounded(px(12.))
                    .bg(p.system_green_soft_bg)
                    .border_1()
                    .border_color(p.system_green.opacity(0.24))
                    .text_color(p.system_green_soft_text)
                    .child(Icon::new(IconName::CircleCheck).size(px(15.)))
                    .child(div().flex_1().min_w_0().ui_text(review.run_notice.clone()))
                    .into_any_element(),
            )
        } else {
            None
        };

        let footer = h_flex()
            .gap_3()
            .items_center()
            .w_full()
            .max_w(px(920.))
            .child(
                Icon::new(IconName::Info)
                    .size(px(15.))
                    .text_color(p.label_tertiary),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(type_scale::CAPTION))
                    .text_color(p.label_secondary)
                    .ui_text(if moving {
                        "迁移期间请勿关闭应用或启动对应客户端"
                    } else if blocked {
                        "请等待账号操作完成"
                    } else {
                        "请先退出相关客户端和扩展"
                    }),
            )
            .child(
                div()
                    .id("review-cancel")
                    .px_4()
                    .py_2()
                    .rounded(px(9.))
                    .when(!moving, |el| {
                        el.cursor_pointer()
                            .hover(move |s| s.bg(p.secondary_fill))
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_review(cx)))
                    })
                    .when(moving, |el| el.opacity(0.45))
                    .ui_text("取消"),
            )
            .child(
                h_flex()
                    .id("review-start")
                    .gap_2()
                    .items_center()
                    .px_5()
                    .h(px(38.))
                    .rounded(px(9.))
                    .font_semibold()
                    .bg(if !ready {
                        p.segmented_trough
                    } else if !review.keep {
                        p.red_fill
                    } else {
                        p.accent_fill
                    })
                    .text_color(if ready {
                        rgb(0xffffff).into()
                    } else {
                        p.label_tertiary
                    })
                    .ui_text(if moving {
                        format!("迁移中 {}%", review.progress_pct.min(100))
                    } else if restore {
                        "开始迁回".to_string()
                    } else if review.keep {
                        "开始迁移".to_string()
                    } else {
                        "迁移并删除原副本".to_string()
                    })
                    .when(!moving, |el| {
                        el.child(Icon::new(LucideIcon::ArrowRight).size(px(15.)))
                    })
                    .when(ready, |e| {
                        e.cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| this.start_move(cx)))
                    }),
            );
        let body = v_flex()
            .w_full()
            .items_center()
            .px_7()
            .py(px(if compact { 10. } else { 16. }))
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(920.))
                    .gap(px(if compact { 12. } else { 16. }))
                    .child(heading)
                    .when_some(status_panel, |el, panel| el.child(panel))
                    .child(route)
                    .child(settings),
            );
        v_flex()
            .size_full()
            .text_size(px(type_scale::BODY))
            .text_color(p.label_primary)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .child(body),
            )
            .child(
                v_flex()
                    .flex_shrink_0()
                    .w_full()
                    .items_center()
                    .bg(p.group_bg)
                    .border_t_1()
                    .border_color(p.group_border)
                    .px_7()
                    .py_3()
                    .child(footer),
            )
    }
    fn choose_move(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.migration.busy || quota::is_demo_mode() {
            return;
        }
        let Some(row) = self.migration.rows.get(index).cloned() else {
            return;
        };
        let restore = row.link.is_some();
        let Ok(backup) = sibling(&row.loc.path, if restore { "old-link" } else { "backup" }) else {
            return;
        };
        let dest = if restore {
            sibling(&row.loc.path, "restore").ok()
        } else {
            None
        };
        self.migration.review = Some(Review {
            row,
            dest,
            backup,
            keep: true,
            expanded: false,
            error: String::new(),
            progress_pct: 0,
            progress_phase: "",
            run_error: String::new(),
            run_notice: String::new(),
            blocked_agent: None,
            stopping: false,
        });
        self.migration.message.clear();
        cx.notify();
    }
    pub(crate) fn cancel_review(&mut self, cx: &mut Context<Self>) {
        if !self.migration.moving {
            self.migration.review = None;
            cx.notify()
        }
    }
    fn pick_target(&mut self, cx: &mut Context<Self>) {
        if self.migration.busy {
            return;
        }
        let Some(review) = &self.migration.review else {
            return;
        };
        if review.row.link.is_some() {
            return;
        }
        let loc = review.row.loc.clone();
        let key = review.backup.clone();
        self.migration.busy = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move {
                    let dest = rfd::FileDialog::new()
                        .set_title("选择用于存放数据的空文件夹")
                        .pick_folder()?;
                    let error = check_target(&loc.path, &dest)
                        .err()
                        .map(|e| e.to_string())
                        .unwrap_or_default();
                    Some((dest, error))
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.migration.busy = false;
                if let Some(review) = &mut this.migration.review
                    && review.backup == key
                    && let Some((dest, error)) = picked
                {
                    review.dest = Some(dest);
                    review.error = error;
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn start_move(&mut self, cx: &mut Context<Self>) {
        if self.migration.busy || quota::is_demo_mode() || self.page != NavPage::Migration {
            return;
        }
        let Some(review) = self.migration.review.as_mut() else {
            return;
        };
        if !review.error.is_empty() || self.cli.busy || self.codex_busy.is_some() {
            return;
        }
        let Some(dest) = review.dest.clone() else {
            return;
        };
        let loc = review.row.loc.clone();
        let link = review.row.link.clone();
        let keep = review.keep;
        let backup = review.backup.clone();
        let agent = loc.agent;

        review.progress_pct = 2;
        review.progress_phase = "正在检查进程与目标路径…";
        review.run_error.clear();
        review.run_notice.clear();
        review.blocked_agent = None;

        self.migration.busy = true;
        self.migration.moving = true;
        self.migration.failed = false;
        self.migration.message.clear();
        cx.notify();

        let progress = MoveProgress::new();
        let progress_poll = progress.clone();
        let progress_bg = progress.clone();

        // Smooth progress ticker while migration runs in background
        cx.spawn(async move |weak, cx| {
            let mut ticks: u32 = 0;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(140))
                    .await;
                ticks = ticks.wrapping_add(1);
                let (base_pct, ceil, phase) = progress_poll.snapshot();
                let keep_running = weak
                    .update(cx, |this, cx| {
                        if !this.migration.moving {
                            return false;
                        }
                        if let Some(r) = &mut this.migration.review {
                            r.progress_phase = phase;
                            if r.progress_pct < base_pct {
                                r.progress_pct = base_pct;
                            } else if r.progress_pct < ceil && ticks % 2 == 0 {
                                r.progress_pct += 1;
                            }
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_running {
                    break;
                }
            }
        })
        .detach();

        cx.spawn(async move |weak, cx| {
            let (result, has_procs) = cx
                .background_executor()
                .spawn(async move {
                    let res = migrate_with_progress(
                        &loc,
                        link.as_deref(),
                        &dest,
                        true,
                        &backup,
                        keep,
                        Some(&progress_bg),
                    );
                    let procs = res.is_err() && running_process_count(agent) > 0;
                    (res, procs)
                })
                .await;

            match result {
                Ok(_msg) => {
                    let _ = weak.update(cx, |this, cx| {
                        if let Some(r) = &mut this.migration.review {
                            r.progress_pct = 100;
                            r.progress_phase = "迁移完成";
                        }
                        cx.notify();
                    });
                    cx.background_executor()
                        .timer(Duration::from_millis(420))
                        .await;
                    let _ = weak.update(cx, |this, cx| {
                        this.migration.moving = false;
                        this.migration.busy = false;
                        this.migration.review = None;
                        this.migration.failed = false;
                        this.migration.message.clear();
                        this.scan_storage(cx);
                    });
                }
                Err(err) => {
                    let _ = weak.update(cx, |this, cx| {
                        this.migration.moving = false;
                        this.migration.busy = false;
                        if let Some(r) = &mut this.migration.review {
                            r.progress_pct = 0;
                            r.progress_phase = "";
                            r.run_error = format!("{err:#}");
                            r.run_notice.clear();
                            r.blocked_agent = has_procs.then_some(agent);
                        } else {
                            this.migration.failed = true;
                            this.migration.message = format!("{err:#}");
                        }
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn stop_blocked_processes(&mut self, agent: AgentProvider, cx: &mut Context<Self>) {
        if self.migration.moving || quota::is_demo_mode() {
            return;
        }
        let Some(review) = self.migration.review.as_mut() else {
            return;
        };
        if review.stopping {
            return;
        }
        review.stopping = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { stop_agent_processes(agent) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(r) = &mut this.migration.review {
                    r.stopping = false;
                    match result {
                        Ok(closed) => {
                            r.run_error.clear();
                            r.blocked_agent = None;
                            r.run_notice = if closed > 0 {
                                format!(
                                    "已关闭 {} 个 {} 后台进程，现在可以点击下方「开始迁移」重试。",
                                    closed,
                                    agent.display_name()
                                )
                            } else {
                                format!(
                                    "后台已无运行中的 {} 进程，现在可以直接开始迁移。",
                                    agent.display_name()
                                )
                            };
                        }
                        Err(err) => {
                            r.run_error = format!("{err:#}");
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn clean_row_backups(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.migration.busy || self.migration.cleaning.is_some() {
            return;
        }
        let Some(row) = self.migration.rows.get(index).cloned() else {
            return;
        };
        if row.backups.is_empty() {
            return;
        }
        if quota::is_demo_mode() {
            if let Some(target) = self.migration.rows.get_mut(index) {
                target.backups.clear();
                target.backup_bytes = 0;
            }
            window.push_notification(Notification::success("已清理原盘备份"), cx);
            cx.notify();
            return;
        }
        let src = row.loc.path.clone();
        let backups = row.backups.clone();
        let freed = row.backup_bytes;
        self.migration.cleaning = Some(src.clone());
        cx.notify();
        cx.spawn_in(window, async move |weak, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { clean_backups(&src, &backups) })
                .await;
            let _ = weak.update_in(cx, |this, window, cx| {
                this.migration.cleaning = None;
                match res {
                    Ok(_) => {
                        let msg = if freed > 0 {
                            format!("已清理原盘备份，释放 {}", size(freed))
                        } else {
                            "已清理原盘备份".to_string()
                        };
                        window.push_notification(Notification::success(msg), cx);
                        this.scan_storage(cx);
                    }
                    Err(err) => {
                        window.push_notification(
                            Notification::error(format!("清理备份失败：{err:#}")),
                            cx,
                        );
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn render_storage(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let page = &self.migration;
        if let Some(r) = &page.review {
            return self.render_review(r, compact, cx);
        }
        let colors = [
            p.accent_fill,
            p.system_green,
            p.system_orange,
            p.label_tertiary,
        ];
        let mut content = v_flex()
            .w_full()
            .px_7()
            .pt_4()
            .pb_6()
            .gap_3()
            .text_size(px(type_scale::BODY))
            .text_color(p.label_primary)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(type_scale::PAGE_TITLE))
                            .font_bold()
                            .ui_text("数据迁移"),
                    )
                    .child(
                        h_flex()
                            .id("scan-storage")
                            .h(px(36.))
                            .px_3()
                            .gap_1p5()
                            .items_center()
                            .rounded(px(9.))
                            .bg(p.secondary_fill)
                            .text_size(px(type_scale::CAPTION))
                            .font_medium()
                            .text_color(p.label_primary)
                            .when(!page.busy, |e| {
                                e.cursor_pointer()
                                    .hover(move |s| s.bg(p.secondary_fill_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scan_storage_inner(true, cx)
                                    }))
                            })
                            .child(if page.busy {
                                Icon::default()
                                    .path("icons/refresh.svg")
                                    .size(px(15.))
                                    .with_animation(
                                        ("storage-refresh-spin", page.spin_gen),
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
                                    .size(px(15.))
                                    .into_any_element()
                            })
                            .ui_text("刷新"),
                    ),
            )
            .child(
                div()
                    .text_color(p.label_secondary)
                    .ui_text("迁移整个数据目录。原路径继续可用，新会话自动写入新位置。"),
            );
        if page.failed && !page.message.is_empty() {
            content = content.child(
                div()
                    .rounded(px(9.))
                    .p_3()
                    .bg(p.system_red_soft_bg)
                    .ui_text(page.message.clone()),
            )
        }
        if quota::is_demo_mode() {
            content = content.ui_text("演示模式下不访问真实数据目录。")
        }
        for (i, row) in page.rows.iter().enumerate() {
            let total = row.stats.total();
            let linked = row.link.is_some();
            let has_backups = linked && !row.backups.is_empty();
            let is_cleaning = page.cleaning.as_ref() == Some(&row.loc.path);
            let backup_label = if is_cleaning {
                "清理中…".to_string()
            } else if row.backup_bytes > 0 {
                format!("清理备份 {}", size(row.backup_bytes))
            } else {
                "清理备份".to_string()
            };
            let mut card = v_flex()
                .gap_3()
                .rounded(px(13.))
                .p_4()
                .bg(p.group_bg)
                .border_1()
                .border_color(p.group_border)
                .child(
                    h_flex()
                        .items_center()
                        .gap_3()
                        .child(render_agent_soft_badge(row.loc.agent, 37., 19., &p))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .font_semibold()
                                                .text_size(px(15.))
                                                .truncate()
                                                .ui_text(row.loc.name.clone()),
                                        )
                                        .when(linked, |e| {
                                            e.child(
                                                div()
                                                    .px_2()
                                                    .py(px(1.5))
                                                    .rounded(px(5.))
                                                    .bg(p.system_green_soft_bg)
                                                    .text_size(px(type_scale::BADGE))
                                                    .font_medium()
                                                    .text_color(p.system_green_soft_text)
                                                    .ui_text("已迁移"),
                                            )
                                        }),
                                )
                                .when_some(row.link.as_ref(), |e, t| {
                                    let open_target = t.clone();
                                    e.child(
                                        h_flex()
                                            .id(("open-migrated-dir", i))
                                            .max_w_full()
                                            .items_center()
                                            .gap_1()
                                            .cursor_pointer()
                                            .text_size(px(type_scale::CAPTION))
                                            .text_color(p.system_blue_soft_text)
                                            .hover(move |s| s.text_color(p.accent_fill).underline())
                                            .child(
                                                div()
                                                    .truncate()
                                                    .child(format!("→ {}", display(t))),
                                            )
                                            .on_click(cx.listener(move |_, _, window, cx| {
                                                if quota::is_demo_mode() {
                                                    window.push_notification(
                                                        Notification::info("演示模式不打开系统目录"),
                                                        cx,
                                                    );
                                                    return;
                                                }
                                                if let Err(err) =
                                                    system::open_in_explorer(&open_target)
                                                {
                                                    window.push_notification(
                                                        Notification::error(err.to_string()),
                                                        cx,
                                                    );
                                                }
                                            })),
                                    )
                                }),
                        )
                        .when(row.error.is_empty(), |e| {
                            e.child(div().font_semibold().text_size(px(16.)).child(size(total)))
                                .when(has_backups, |e| {
                                    e.child(
                                        h_flex()
                                            .id(("clean-backup", i))
                                            .h(px(34.))
                                            .px_2p5()
                                            .gap_1()
                                            .items_center()
                                            .rounded(px(8.))
                                            .bg(p.system_orange_soft_bg)
                                            .text_size(px(type_scale::CAPTION))
                                            .font_medium()
                                            .text_color(p.system_orange_text)
                                            .when(!page.busy && page.cleaning.is_none(), |el| {
                                                el.cursor_pointer()
                                                    .hover(move |s| s.opacity(0.86))
                                                    .active(|s| s.opacity(0.75))
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.clean_row_backups(i, window, cx)
                                                        },
                                                    ))
                                            })
                                            .when(is_cleaning, |el| el.opacity(0.7))
                                            .child(Icon::new(LucideIcon::Trash).size(px(13.)))
                                            .ui_text(backup_label.clone()),
                                    )
                                })
                                .child(
                                    div()
                                        .id(("move-data", i))
                                        .px_3()
                                        .py_2()
                                        .rounded(px(8.))
                                        .text_size(px(type_scale::CAPTION))
                                        .font_medium()
                                        .when(linked, |el| {
                                            el.bg(p.secondary_fill)
                                                .text_color(p.label_primary)
                                                .when(!page.busy && !is_cleaning, |el| {
                                                    el.cursor_pointer()
                                                        .hover(move |s| {
                                                            s.bg(p.secondary_fill_hover)
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.choose_move(i, cx)
                                                            },
                                                        ))
                                                })
                                        })
                                        .when(!linked, |el| {
                                            el.bg(p.system_blue_soft_bg)
                                                .text_color(p.system_blue_soft_text)
                                                .when(!page.busy, |el| {
                                                    el.cursor_pointer()
                                                        .hover(move |s| {
                                                            s.bg(p.accent_fill)
                                                                .text_color(rgb(0xffffff))
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.choose_move(i, cx)
                                                            },
                                                        ))
                                                })
                                        })
                                        .ui_text(if linked {
                                            "迁回原位"
                                        } else {
                                            "开始迁移"
                                        }),
                                )
                        })
                        .when(!row.error.is_empty(), |e| {
                            e.child(
                                div()
                                    .text_size(px(type_scale::CAPTION))
                                    .text_color(p.label_secondary)
                                    .ui_text(row.error.clone()),
                            )
                        }),
                );
            if total > 0 {
                let mut bar = h_flex()
                    .w_full()
                    .h(px(6.))
                    .gap(px(2.))
                    .rounded_full()
                    .overflow_hidden();
                let mut legend = h_flex()
                    .items_center()
                    .flex_wrap()
                    .gap_4()
                    .text_size(px(type_scale::CAPTION))
                    .text_color(p.label_secondary);
                for (k, label) in ["会话", "数据库", "缓存", "其他"].iter().enumerate() {
                    let bytes = row.stats.sizes[k];
                    if bytes > 0 {
                        bar = bar.child(
                            div()
                                .h_full()
                                .min_w(px(3.))
                                .w(relative(bytes as f32 / total as f32))
                                .rounded(px(3.))
                                .bg(colors[k]),
                        );
                        legend = legend.child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(div().size(px(7.)).rounded_full().bg(colors[k]))
                                .child(format!("{label} {}", size(bytes))),
                        )
                    }
                }
                card = card.child(bar).child(
                    legend
                        .child(div().flex_1())
                        .ui_text(format!("{} 个文件", row.stats.files)),
                );
            }
            content = content.child(card);
        }
        content
    }
}

