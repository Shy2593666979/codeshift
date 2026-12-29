use crate::ui::app::*;

impl CodeShiftApp {
    fn toggle_totp_reveal(&mut self, id: i64, cx: &mut Context<Self>) {
        if !self.revealed_totps.remove(&id) {
            self.revealed_totps.insert(id);
        }
        cx.notify();
    }

    fn copy_totp_code(&mut self, entry: &TotpEntry, window: &mut Window, cx: &mut Context<Self>) {
        match totp::generate_now(&entry.secret, entry.digits, entry.period) {
            Ok(code) => {
                cx.write_to_clipboard(ClipboardItem::new_string(code.raw_code.clone()));
                window.push_notification(
                    Notification::success(format!(
                        "已复制「{}」的验证码：{}",
                        entry.name, code.raw_code
                    )),
                    cx,
                );
            }
            Err(err) => {
                window.push_notification(Notification::error(format!("生成失败：{err}")), cx);
            }
        }
    }

    pub(crate) fn render_totp_page(&self, pane_width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let mono_font = cx.theme().mono_font_family.clone();
        let filtered = self.filtered_totps();
        let total = self.totps.len();
        let has_query = !self.search_query.trim().is_empty();

        let mut rows: Vec<AnyElement> = Vec::with_capacity(filtered.len());
        for (idx, entry) in filtered.into_iter().enumerate() {
            let id = entry.id;
            let is_revealed = self.revealed_totps.contains(&id);
            let entry_for_copy = entry.clone();
            let entry_for_edit = entry.clone();
            let entry_for_del = entry.clone();

            let row_content = if is_revealed {
                let code_res = totp::generate_now(&entry.secret, entry.digits, entry.period);
                let (formatted_code, rem_secs, period, is_expiring) = match code_res {
                    Ok(c) => (
                        c.formatted_code,
                        c.remaining_secs,
                        c.period,
                        c.remaining_secs <= 5,
                    ),
                    Err(_) => ("密钥无效".to_string(), 0, 30, true),
                };
                let ratio = if period > 0 {
                    (rem_secs as f32 / period as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let bar_color = if is_expiring {
                    p.system_orange
                } else {
                    p.system_blue
                };
                let code_ink = if is_expiring {
                    p.system_orange
                } else {
                    p.code_text_primary
                };

                v_flex()
                    .w_full()
                    .px_4()
                    .py_4()
                    .gap_3()
                    .bg(p.row_revealed_bg)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                h_flex()
                                    .min_w_0()
                                    .flex_1()
                                    .items_center()
                                    .gap_3()
                                    .child(render_totp_badge(&entry.name, &p))
                                    .child(
                                        v_flex()
                                            .min_w_0()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .text_size(px(type_scale::BODY))
                                                    .font_semibold()
                                                    .text_color(p.label_primary)
                                                    .truncate()
                                                    .ui_text(entry.name.clone()),
                                            )
                                            .when(!entry.note.is_empty(), |el| {
                                                el.child(
                                                    div()
                                                        .text_size(px(type_scale::CAPTION))
                                                        .text_color(p.label_secondary)
                                                        .truncate()
                                                        .child(entry.note.clone()),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        h_flex()
                                            .id(ElementId::Name(format!("totp-hide-{id}").into()))
                                            .h(px(28.))
                                            .px_3()
                                            .gap_1()
                                            .items_center()
                                            .rounded(px(999.))
                                            .cursor_pointer()
                                            .bg(p.secondary_fill)
                                            .text_size(px(type_scale::CAPTION))
                                            .font_medium()
                                            .text_color(p.label_secondary)
                                            .hover(move |s| {
                                                s.bg(p.secondary_fill_hover)
                                                    .text_color(p.label_primary)
                                            })
                                            .child(Icon::new(IconName::EyeOff).size(px(12.)))
                                            .ui_text("隐藏")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_totp_reveal(id, cx);
                                            })),
                                    )
                                    .child(div().mx_1().w(px(1.)).h(px(14.)).bg(p.hairline))
                                    .child(
                                        div()
                                            .id(ElementId::Name(format!("totp-edit-{id}").into()))
                                            .size(px(28.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .text_color(p.label_secondary)
                                            .hover(move |s| {
                                                s.bg(p.secondary_fill).text_color(p.label_primary)
                                            })
                                            .child(Icon::new(LucideIcon::Pencil).size(px(15.)))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_totp_dialog(
                                                    Some(entry_for_edit.id),
                                                    Some(TotpDraft {
                                                        name: entry_for_edit.name.clone(),
                                                        secret: entry_for_edit.secret.clone(),
                                                        note: entry_for_edit.note.clone(),
                                                    }),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id(ElementId::Name(format!("totp-del-{id}").into()))
                                            .size(px(28.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .text_color(p.label_secondary)
                                            .hover(move |s| {
                                                s.bg(p.system_red_soft_bg)
                                                    .text_color(p.system_red)
                                            })
                                            .child(Icon::new(LucideIcon::Trash).size(px(15.)))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_delete_totp_confirm(
                                                    entry_for_del.clone(),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        v_flex()
                            .ml(px(46.))
                            .px_4()
                            .py_3()
                            .gap_2p5()
                            .rounded(px(10.))
                            .bg(p.code_panel_bg)
                            .border_1()
                            .border_color(p.hairline)
                            .shadow(p.group_shadow())
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .text_size(px(26.))
                                                    .font_bold()
                                                    .font_family(mono_font.clone())
                                                    .text_color(code_ink)
                                                    .child(formatted_code),
                                            )
                                            .child(
                                                h_flex()
                                                    .px_2()
                                                    .py(px(2.))
                                                    .gap_1()
                                                    .items_center()
                                                    .rounded(px(999.))
                                                    .bg(if is_expiring {
                                                        p.system_orange_soft_bg
                                                    } else {
                                                        p.secondary_fill
                                                    })
                                                    .child(
                                                        div()
                                                            .size(px(6.))
                                                            .rounded(px(999.))
                                                            .bg(bar_color),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(type_scale::CAPTION))
                                                            .font_family(mono_font.clone())
                                                            .font_medium()
                                                            .text_color(if is_expiring {
                                                                p.system_orange_text
                                                            } else {
                                                                p.label_secondary
                                                            })
                                                            .child(format!("{rem_secs}s")),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .id(ElementId::Name(format!("totp-copy-{id}").into()))
                                            .h(px(28.))
                                            .px_3p5()
                                            .gap_1p5()
                                            .items_center()
                                            .rounded(px(8.))
                                            .cursor_pointer()
                                            .bg(p.accent_fill)
                                            .text_size(px(type_scale::CAPTION))
                                            .font_semibold()
                                            .text_color(rgb(0xFFFFFF))
                                            .hover(move |s| s.bg(p.accent_fill_hover))
                                            .active(|s| s.opacity(0.84))
                                            .child(Icon::new(IconName::Copy).size(px(12.)))
                                            .ui_text("复制验证码")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.copy_totp_code(&entry_for_copy, window, cx);
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(px(4.))
                                    .rounded(px(999.))
                                    .overflow_hidden()
                                    .bg(p.progress_track)
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(ratio))
                                            .rounded(px(999.))
                                            .bg(bar_color),
                                    ),
                            ),
                    )
                    .into_any_element()
            } else {
                h_flex()
                    .id(ElementId::Name(format!("totp-row-{id}").into()))
                    .w_full()
                    .px_4()
                    .py_3p5()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .hover(move |s| s.bg(p.row_hover_bg))
                    .child(
                        h_flex()
                            .min_w_0()
                            .flex_1()
                            .items_center()
                            .gap_3()
                            .child(render_totp_badge(&entry.name, &p))
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(px(type_scale::BODY))
                                                    .font_semibold()
                                                    .text_color(p.label_primary)
                                                    .truncate()
                                                    .ui_text(entry.name.clone()),
                                            )
                                            .when(!entry.note.is_empty(), |r| {
                                                r.child(
                                                    div()
                                                        .text_size(px(type_scale::CAPTION))
                                                        .text_color(p.label_tertiary)
                                                        .truncate()
                                                        .child(entry.note.clone()),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(type_scale::BODY))
                                            .font_family(mono_font.clone())
                                            .text_color(p.label_tertiary)
                                            .child("••• •••"),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .child(
                                h_flex()
                                    .id(ElementId::Name(format!("totp-reveal-{id}").into()))
                                    .h(px(28.))
                                    .px_3p5()
                                    .gap_1p5()
                                    .items_center()
                                    .rounded(px(999.))
                                    .cursor_pointer()
                                    .bg(p.system_blue_soft_bg)
                                    .text_size(px(type_scale::CAPTION))
                                    .font_semibold()
                                    .text_color(p.system_blue_soft_text)
                                    .hover(move |s| s.bg(p.system_blue_soft_hover))
                                    .child(Icon::new(IconName::Eye).size(px(15.)))
                                    .ui_text("查看验证码")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_totp_reveal(id, cx);
                                    })),
                            )
                            .child(div().mx_1().w(px(1.)).h(px(14.)).bg(p.hairline))
                            .child(
                                div()
                                    .id(ElementId::Name(format!("totp-edit-m-{id}").into()))
                                    .size(px(28.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .text_color(p.label_secondary)
                                    .hover(move |s| {
                                        s.bg(p.secondary_fill).text_color(p.label_primary)
                                    })
                                    .child(Icon::new(LucideIcon::Pencil).size(px(15.)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_totp_dialog(
                                            Some(entry_for_edit.id),
                                            Some(TotpDraft {
                                                name: entry_for_edit.name.clone(),
                                                secret: entry_for_edit.secret.clone(),
                                                note: entry_for_edit.note.clone(),
                                            }),
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                div()
                                    .id(ElementId::Name(format!("totp-del-m-{id}").into()))
                                    .size(px(28.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .text_color(p.label_secondary)
                                    .hover(move |s| {
                                        s.bg(p.system_red_soft_bg).text_color(p.system_red)
                                    })
                                    .child(Icon::new(LucideIcon::Trash).size(px(15.)))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_delete_totp_confirm(
                                            entry_for_del.clone(),
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .into_any_element()
            };

            rows.push(
                v_flex()
                    .w_full()
                    .when(idx > 0, |el| {
                        el.child(div().ml(px(62.)).h(px(1.)).bg(p.hairline))
                    })
                    .child(row_content)
                    .into_any_element(),
            );
        }

        v_flex()
            .w_full()
            .px_7()
            .pt_4()
            .pb_6()
            .gap_5()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .size(px(34.))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(9.))
                                    .bg(p.icon_totp_bg)
                                    .text_color(rgb(0xFFFFFF))
                                    .shadow(p.group_shadow())
                                    .child(Icon::default().path(LOGO_2FA).size(px(19.))),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::PAGE_TITLE))
                                    .font_semibold()
                                    .text_color(p.label_primary)
                                    .ui_text("2FA 验证码"),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("totp-add-btn")
                            .h(px(36.))
                            .px_4()
                            .gap_1p5()
                            .items_center()
                            .rounded(px(8.))
                            .cursor_pointer()
                            .bg(p.accent_fill)
                            .text_size(px(type_scale::BODY))
                            .font_semibold()
                            .text_color(rgb(0xFFFFFF))
                            .hover(move |s| s.bg(p.accent_fill_hover))
                            .active(|s| s.opacity(0.84))
                            .child(Icon::new(IconName::Plus).size(px(15.)))
                            .ui_text("添加密钥")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_totp_dialog(None, None, window, cx);
                            })),
                    ),
            )
            .child(
                v_flex()
                    .gap_3p5()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .pl_1()
                                    .text_size(px(type_scale::CAPTION))
                                    .font_semibold()
                                    .text_color(p.label_secondary)
                                    .ui_text(format!("已保存 {total} 个密钥")),
                            )
                            .child(self.render_inline_search((pane_width * 0.28).clamp(196., 420.))),
                    )
                    .child(if rows.is_empty() {
                        v_flex()
                            .w_full()
                            .py_12()
                            .px_6()
                            .items_center()
                            .justify_center()
                            .gap_3()
                            .rounded(px(12.))
                            .bg(p.group_bg)
                            .border_1()
                            .border_color(p.group_border)
                            .shadow(p.group_shadow())
                            .child(
                                div()
                                    .size(px(50.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(14.))
                                    .bg(p.icon_totp_bg)
                                    .text_color(rgb(0xFFFFFF))
                                    .shadow(p.group_shadow())
                                    .child(Icon::default().path(LOGO_2FA).size(px(26.))),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_semibold()
                                    .text_color(p.label_primary)
                                    .ui_text(if has_query {
                                        "无匹配密钥"
                                    } else {
                                        "暂无 2FA 密钥"
                                    }),
                            )
                            .when(!has_query, |el| {
                                el.child(
                                    h_flex()
                                        .id("totp-empty-add")
                                        .mt_1()
                                        .h(px(32.))
                                        .px_4()
                                        .gap_1p5()
                                        .items_center()
                                        .rounded(px(999.))
                                        .cursor_pointer()
                                        .bg(p.accent_fill)
                                        .text_size(px(type_scale::BODY))
                                        .font_semibold()
                                        .text_color(rgb(0xFFFFFF))
                                        .hover(move |s| s.bg(p.accent_fill_hover))
                                        .active(|s| s.opacity(0.84))
                                        .child(Icon::new(IconName::Plus).size(px(15.)))
                                        .ui_text("添加密钥")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_totp_dialog(None, None, window, cx);
                                        })),
                                )
                            })
                            .into_any_element()
                    } else {
                        v_flex()
                            .w_full()
                            .overflow_hidden()
                            .rounded(px(14.))
                            .bg(p.group_bg)
                            .border_1()
                            .border_color(p.group_border)
                            .shadow(p.group_shadow())
                            .children(rows)
                            .into_any_element()
                    }),
            )
    }
}

fn render_totp_brand_icon(name: &str, size: f32) -> AnyElement {
    let lower = name.to_ascii_lowercase();
    if lower.contains("openai") || lower.contains("codex") || lower.contains("chatgpt") {
        Icon::default()
            .path(LOGO_CODEX)
            .size(px(size))
            .into_any_element()
    } else if lower.contains("claude") || lower.contains("anthropic") {
        Icon::default()
            .path(LOGO_CLAUDE_CODE)
            .size(px(size))
            .into_any_element()
    } else if lower.contains("opencode") {
        Icon::default()
            .path(LOGO_OPENCODE)
            .size(px(size))
            .into_any_element()
    } else if lower.contains("github") {
        Icon::new(IconName::Github)
            .size(px(size))
            .into_any_element()
    } else {
        Icon::default()
            .path(LOGO_2FA)
            .size(px(size))
            .into_any_element()
    }
}

fn render_totp_badge(name: &str, p: &ApplePalette) -> AnyElement {
    let lower = name.to_ascii_lowercase();
    let (bg, fg, icon_size) =
        if lower.contains("openai") || lower.contains("codex") || lower.contains("chatgpt") {
            (p.icon_codex_soft_bg, p.icon_codex_fg, 18.)
        } else if lower.contains("claude") || lower.contains("anthropic") {
            (p.icon_claude_soft_bg, p.icon_claude_fg, 18.)
        } else if lower.contains("opencode") {
            (p.icon_opencode_soft_bg, p.icon_opencode_fg, 17.)
        } else if lower.contains("github") {
            (p.icon_github_soft_bg, p.icon_github_fg, 17.)
        } else {
            (p.system_blue_soft_bg, p.system_blue_soft_text, 18.)
        };

    div()
        .size(px(34.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(9.))
        .bg(bg)
        .text_color(fg)
        .child(render_totp_brand_icon(name, icon_size))
        .into_any_element()
}

