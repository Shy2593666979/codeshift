#[path = "typography.rs"] mod typography;
use typography::UiText;
#[path = "migration.rs"] mod migration;
#[path = "schedule_page.rs"]
mod schedule_page;
#[path = "trigger.rs"]
mod trigger;
#[path = "cli_page.rs"]
mod cli_page;
#[path="agy_page.rs"] mod agy_page;
use schedule_page::SchedulePage;
use crate::db::{Account, AccountDraft, Database, TotpDraft, TotpEntry};
use crate::palette::{self, ApplePalette};
use crate::provider::{self, AgentProvider, ParsedAuthMeta, ProviderDiskState};
use crate::quota::{self, AccountQuota, QuotaWindow};
use crate::totp::{self, ParsedTotpInput};
use crate::{LOGO_2FA, LOGO_CLAUDE_CODE, LOGO_CODEX, LOGO_OPENCODE};
use chrono::Utc;
use gpui_kit::assets::IconName as LucideIcon;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    notification::Notification,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::rc::Rc;
use std::time::{Duration, Instant};

const SETTING_THEME_MODE: &str = "theme_mode";
const SIDEBAR_WIDTH: f32 = 196.;

// Keep text sizes independent of the rem scale used for spacing and controls.
mod type_scale {
    pub const PAGE_TITLE: f32 = 24.;
    pub const NAV: f32 = 15.;
    pub const NAV_ICON: f32 = 19.;
    pub const BODY: f32 = 14.;
    pub const CAPTION: f32 = 13.;
    pub const BADGE: f32 = 12.;
}
const QUOTA_REFRESH_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
struct CachedQuota {
    content_hash: String,
    quota: Option<AccountQuota>,
    requested_at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavPage {
    Agent(AgentProvider),
    Totp,
    Schedule,
    Trigger,
    Cli,
    Migration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AccountFilter {
    All,
    Primary,
    Secondary,
}

pub struct CodeSwitcherApp {
    db: Database,
    schedule: SchedulePage,
    trigger: trigger::Page,
    migration: migration::Page,
    cli: cli_page::Page,
    agy: agy_page::Page,
    page: NavPage,
    last_agent: AgentProvider,
    sidebar_open: bool,
    accounts_by_provider: HashMap<AgentProvider, Vec<Account>>,
    disk_by_provider: HashMap<AgentProvider, ProviderDiskState>,
    quotas: HashMap<i64, CachedQuota>,
    codex_busy: Option<i64>,
    codex_verified: Option<String>,
    codex_failed: Option<i64>,
    codex_notice: Option<String>,
    quota_inflight: HashSet<i64>,
    totps: Vec<TotpEntry>,
    revealed_totps: HashSet<i64>,
    search_input: Entity<InputState>,
    search_query: String,
    filter: AccountFilter,
    is_dark: bool,
    _subscriptions: Vec<Subscription>,
    _ticker: Task<()>,
}

impl CodeSwitcherApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let db = Database::open().unwrap_or_else(|err| {
            rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error)
                .set_title("无法打开 CodeShift 数据库")
                .set_description(format!("请确认使用原来的 Windows 用户，并检查数据目录权限。\n{err}"))
                .show();
            std::process::exit(1)
        });
        crate::demo::seed_if_requested(&db);
        let mut is_dark = db
            .get_setting(SETTING_THEME_MODE)
            .map(|v| v == "dark")
            .unwrap_or(false);
        // Visual-QA overrides (never persisted).
        match std::env::var("CODESWITCHER_THEME").ok().as_deref() {
            Some("dark") => is_dark = true,
            Some("light") => is_dark = false,
            _ => {}
        }
        let start_page = match std::env::var("CODESWITCHER_PAGE").ok().as_deref() {
            Some("migration") => NavPage::Migration,
            Some("cli") => NavPage::Cli,
            Some("trigger") => NavPage::Trigger,
            Some("schedule") => NavPage::Schedule,
            Some("totp") => NavPage::Totp,
            Some("claude-code") | Some("claude") | Some("cc") => {
                NavPage::Agent(AgentProvider::ClaudeCode)
            }
            Some("agy")=>NavPage::Agent(AgentProvider::Agy),Some("opencode") => NavPage::Agent(AgentProvider::OpenCode),
            _ => NavPage::Agent(AgentProvider::Codex),
        };
        let last_agent = match start_page {
            NavPage::Agent(p) => p,
            NavPage::Totp | NavPage::Schedule | NavPage::Trigger | NavPage::Migration | NavPage::Cli => AgentProvider::Codex,
        };

        palette::apply_theme(is_dark, Some(window), cx);

        let search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("搜索")
                .clean_on_escape()
        });

        let sub = cx.subscribe(&search_input, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.search_query = state.read(cx).value().to_string();
                cx.notify();
            }
        });

        let mut accounts_by_provider = HashMap::new();
        let mut disk_by_provider = HashMap::new();
        for agent in AgentProvider::ALL {
            accounts_by_provider.insert(agent, db.list_accounts(agent.id()).unwrap_or_default());
            disk_by_provider.insert(agent, provider::read_disk_auth(agent));
        }
        let totps = db.list_totp_entries().unwrap_or_default();

        // Check cached deadlines without parsing credentials on every tick.
        let ticker = cx.spawn(async move |weak, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let keep_going = weak
                .update(cx, |this, cx| {
                    if this.migration.moving { return; }
                    this.poll_schedule(cx);
                    if this.page==NavPage::Agent(AgentProvider::Agy){this.poll_agy(cx);}
                    this.poll_trigger(cx);
                    match this.page {
                        NavPage::Totp if !this.revealed_totps.is_empty() => cx.notify(),
                        NavPage::Agent(agent) => {
                            let due = this.accounts_for(agent).iter().any(|account| {
                                !this.quota_inflight.contains(&account.id)
                                    && this.quotas.get(&account.id).is_some_and(|cached| {
                                        cached.requested_at.elapsed() >= QUOTA_REFRESH_INTERVAL
                                    })
                            });
                            if due {
                                this.refresh_quotas_for(agent, cx);
                            }
                        }
                        _ => {}
                    }
                })
                .is_ok();
            if !keep_going {
                break;
            }
        });

        if std::env::var("CODESWITCHER_OPEN").is_ok() {
            cx.spawn_in(window, async move |weak, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(700))
                    .await;
                let _ = weak.update_in(cx, |this, window, cx| this.debug_start(window, cx));
            })
            .detach();
        }

        let mut app = Self {
            migration: migration::Page::default(),
            trigger: trigger::Page::new(&db),
            agy: agy_page::Page::new(window,cx),cli: cli_page::Page::new(&db, window, cx),
            schedule: SchedulePage::new(window, cx),
            db,
            page: start_page,
            last_agent,
            sidebar_open: true,
            accounts_by_provider,
            disk_by_provider,
            quotas: HashMap::new(),
            codex_busy: None,
            codex_verified: None,
            codex_failed: None,
            codex_notice: None,
            quota_inflight: HashSet::new(),
            totps,
            revealed_totps: HashSet::new(),
            search_input,
            search_query: String::new(),
            filter: AccountFilter::All,
            is_dark,
            _subscriptions: vec![sub],
            _ticker: ticker,
        };
        if let Err(err) = app.db.recover_jobs() {
            app.schedule.error = err.to_string();
        }
        if start_page == NavPage::Migration { app.scan_storage(cx); }
        if start_page == NavPage::Schedule {
            app.load_sessions(cx);
        }
        if let NavPage::Agent(agent) = start_page {
            app.refresh_quotas_for(agent, cx);if agent==AgentProvider::Agy{app.poll_agy(cx);}
        }
        if let Some(acc) = app.matched_active_account(AgentProvider::Codex).cloned() {
            app.sync_codex(acc, false, cx);
        }
        app
    }

    /// Visual-QA only: open a given dialog / state from `CODESWITCHER_OPEN` without any mouse input.
    fn debug_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let what = std::env::var("CODESWITCHER_OPEN").unwrap_or_default();
        let active_agent = match self.page {
            NavPage::Agent(p) => p,
            NavPage::Totp | NavPage::Schedule | NavPage::Trigger | NavPage::Migration | NavPage::Cli => self.last_agent,
        };
        match what.as_str() {
            "account" => self.open_account_dialog(active_agent, None, None, window, cx),
            "account_filled" => {
                if let Some(acc) = self.accounts_for(active_agent).first().cloned() {
                    self.open_account_dialog(
                        active_agent,
                        Some(acc.id),
                        Some(AccountDraft {
                            name: acc.name,
                            notes: acc.notes,
                            auth_json: acc.auth_json,
                        }),
                        window,
                        cx,
                    );
                }
            }
            "totp" => self.open_totp_dialog(None, None, window, cx),
            "totp_filled" => {
                if let Some(t) = self.totps.first().cloned() {
                    self.open_totp_dialog(
                        Some(t.id),
                        Some(TotpDraft {
                            name: t.name,
                            secret: t.secret,
                            note: t.note,
                        }),
                        window,
                        cx,
                    );
                }
            }
            "delete_account" => {
                if let Some(acc) = self
                    .matched_active_account(active_agent)
                    .cloned()
                    .or_else(|| self.accounts_for(active_agent).first().cloned())
                {
                    self.open_delete_account_confirm(active_agent, acc, window, cx);
                }
            }
            "delete_totp" => {
                if let Some(t) = self.totps.first().cloned() {
                    self.open_delete_totp_confirm(t, window, cx);
                }
            }
            "reveal" => {
                self.revealed_totps = self.totps.iter().take(1).map(|t| t.id).collect();
                cx.notify();
            }
            "toast" => {
                window.push_notification(Notification::success("已切换到账号「主力账号」"), cx);
            }
            _ => {}
        }
    }

    fn palette(&self) -> ApplePalette {
        ApplePalette::for_mode(self.is_dark)
    }

    fn accounts_for(&self, provider: AgentProvider) -> &[Account] {
        self.accounts_by_provider
            .get(&provider)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    fn disk_for(&self, provider: AgentProvider) -> &ProviderDiskState {
        self.disk_by_provider
            .get(&provider)
            .expect("all providers initialized")
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let mut valid_account_ids = HashSet::new();
        for agent in AgentProvider::ALL {
            let accounts = self.db.list_accounts(agent.id()).unwrap_or_default();
            for acc in &accounts {
                valid_account_ids.insert(acc.id);
            }
            self.accounts_by_provider.insert(agent, accounts);
            self.disk_by_provider
                .insert(agent, provider::read_disk_auth(agent));
        }
        self.quotas.retain(|id, _| valid_account_ids.contains(id));
        self.quota_inflight
            .retain(|id| valid_account_ids.contains(id));
        self.totps = self.db.list_totp_entries().unwrap_or_default();
        let valid_ids: HashSet<i64> = self.totps.iter().map(|t| t.id).collect();
        self.revealed_totps.retain(|id| valid_ids.contains(id));
        if let NavPage::Agent(agent) = self.page {
            self.refresh_quotas_for(agent, cx);
        }
        cx.notify();
    }

    fn set_page(&mut self, page: NavPage, cx: &mut Context<Self>) {
        if self.migration.moving { return; }
        if self.page != page {
            if page == NavPage::Migration { self.scan_storage(cx); }
            self.page = page;
            if page == NavPage::Schedule { self.load_sessions(cx); }
            if page == NavPage::Trigger { self.refresh_quotas_for(AgentProvider::Codex,cx); }
            if let NavPage::Agent(agent) = page {
                self.last_agent = agent; if agent==AgentProvider::Agy {self.poll_agy(cx);}
                self.filter = AccountFilter::All;
                self.refresh_quotas_for(agent, cx);
            }
            cx.notify();
        }
    }

    fn quota_for(&self, account: &Account) -> Option<&AccountQuota> {
        let cached = self.quotas.get(&account.id)?;
        if cached.content_hash != account.content_hash {
            return None;
        }
        cached.quota.as_ref().filter(|q| !q.is_empty())
    }

    fn refresh_quotas_for(
        &mut self,
        provider: AgentProvider,
        cx: &mut Context<Self>,
    ) {
        let accounts = self.accounts_for(provider).to_vec();
        if quota::is_demo_mode() {
            let now = Instant::now();
            for acc in accounts {
                let sample = quota::demo_quota_for(provider, &acc.name, &acc.auth_json);
                self.quotas.insert(
                    acc.id,
                    CachedQuota {
                        content_hash: acc.content_hash,
                        quota: sample,
                        requested_at: now,
                    },
                );
            }
            cx.notify();
            return;
        }

        for acc in accounts {
            if self.probing_trigger(acc.id) || self.quota_inflight.contains(&acc.id)
                || self.quotas.get(&acc.id).is_some_and(|cached| {
                    cached.content_hash == acc.content_hash
                        && cached.requested_at.elapsed() < QUOTA_REFRESH_INTERVAL
                })
            {
                continue;
            }
            if !quota::supports_quota(provider, &acc.auth_json) {
                self.quotas.remove(&acc.id);
                continue;
            }

            let requested_at = Instant::now();
            let account_id = acc.id;
            let content_hash = acc.content_hash.clone();
            let auth_json = acc.auth_json.clone();
            self.quota_inflight.insert(account_id);

            cx.spawn(async move |weak, cx| {
                let fetched = cx
                    .background_executor()
                    .spawn(async move { quota::fetch_account_quota(provider, &auth_json) })
                    .await;

                let _ = weak.update(cx, |this, cx| {
                    this.quota_inflight.remove(&account_id);
                    let still_matches = this
                        .accounts_for(provider)
                        .iter()
                        .any(|a| a.id == account_id && a.content_hash == content_hash);
                    if !still_matches {
                        return;
                    }
                    this.quotas.insert(
                        account_id,
                        CachedQuota {
                            content_hash,
                            quota: fetched,
                            requested_at,
                        },
                    );
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn set_theme_mode(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_dark == dark {
            return;
        }
        self.is_dark = dark;
        palette::apply_theme(dark, Some(window), cx);
        let _ = self
            .db
            .set_setting(SETTING_THEME_MODE, if dark { "dark" } else { "light" });
        cx.notify();
    }

    fn set_filter(&mut self, filter: AccountFilter, cx: &mut Context<Self>) {
        if self.filter != filter {
            self.filter = filter;
            cx.notify();
        }
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        cx.notify();
    }

    fn handle_shortcut(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == NavPage::Migration && event.keystroke.key == "escape" {
            self.cancel_review(cx);
            return;
        }
        if self.page == NavPage::Cli && self.cli_modal_open() {
            if event.keystroke.key == "escape" { self.close_cli(cx); }
            return;
        }
        if self.page == NavPage::Schedule && self.schedule.confirming.is_some() {
            if event.keystroke.key == "escape" {
                self.schedule.confirming=None;
                cx.notify();
            }
            return;
        }
        if self.page == NavPage::Schedule && self.schedule.editing {
            if event.keystroke.key == "escape" {
                self.close_picker_or_editor(cx);
            }
            return;
        }
        if !(event.keystroke.modifiers.control || event.keystroke.modifiers.platform) {
            return;
        }
        match event.keystroke.key.as_str() {
            "1" => self.set_page(NavPage::Agent(AgentProvider::Codex), cx),
            "2" => self.set_page(NavPage::Agent(AgentProvider::ClaudeCode), cx),
            "3" => self.set_page(NavPage::Agent(AgentProvider::OpenCode), cx),
            "8" => self.set_page(NavPage::Migration, cx),
            "7" => self.set_page(NavPage::Cli, cx),
            "6" => self.set_page(NavPage::Trigger, cx),
            "5" => self.set_page(NavPage::Schedule, cx),
            "4" => self.set_page(NavPage::Totp, cx),
            "b" => self.toggle_sidebar(cx),
            "f" if !matches!(self.page, NavPage::Trigger | NavPage::Migration | NavPage::Cli) => {
                let focus = if self.page == NavPage::Schedule {
                    self.schedule.filter.focus_handle(cx)
                } else {
                    self.search_input.focus_handle(cx)
                };
                focus.focus(window, cx);
                cx.notify();
            }
            "n" => match self.page {
                NavPage::Agent(agent) => self.open_account_dialog(agent, None, None, window, cx),
                NavPage::Cli => self.edit_cli(None, window, cx),
                NavPage::Migration | NavPage::Trigger => {},
                NavPage::Schedule => self.show_editor(window, cx),
                NavPage::Totp => self.open_totp_dialog(None, None, window, cx),
            },
            _ => {}
        }
    }

    fn is_account_active(&self, provider: AgentProvider, account: &Account) -> bool {
        self.disk_for(provider).matches_hash(&account.content_hash)
    }

    fn matched_active_account(&self, provider: AgentProvider) -> Option<&Account> {
        let disk = self.disk_for(provider);
        self.accounts_for(provider)
            .iter()
            .find(|a| disk.matches_hash(&a.content_hash))
    }

    fn sync_codex(&mut self, account: Account, write: bool, cx: &mut Context<Self>) {
        if self.codex_busy.is_some() { return; }
        let id = account.id;
        let hash = account.content_hash.clone();
        let ambiguous = account.email.as_ref().is_some_and(|email| {
            self.accounts_for(AgentProvider::Codex).iter().any(|other|
                other.id != id && other.email.as_ref().is_some_and(|s| s.eq_ignore_ascii_case(email)))
        });
        let backup = self.db.backup_dir().to_owned();
        self.codex_busy = Some(id);
        self.codex_failed = None;
        if write { self.codex_verified = None; }
        self.codex_notice = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let result = cx.background_executor().spawn(async move {
                crate::codex_switch::apply(&account, &backup, ambiguous, write)
            }).await;
            let _ = weak.update(cx, |this, cx| {
                this.codex_busy = None;
                this.codex_notice = match result {
                    Ok(crate::codex_switch::Outcome::Verified) => {
                        this.codex_verified = Some(hash);
                        if write { let _ = this.db.mark_last_used(id); }
                        None
                    }
                    Ok(crate::codex_switch::Outcome::Pending(msg)) => Some(msg.into()),
                    Err(err) => {
                        if write { this.codex_failed = Some(id); }
                        Some(err.to_string())
                    }
                };
                this.reload(cx);
            });
        }).detach();
    }

    fn switch_to_account(
        &mut self,
        provider: AgentProvider,
        account_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self
            .accounts_for(provider)
            .iter()
            .find(|a| a.id == account_id)
            .cloned()
        else {
            window.push_notification(Notification::error("目标账号不存在"), cx);
            return;
        };

        if provider == AgentProvider::Codex {
            self.sync_codex(account, true, cx);
            return;
        }
        match provider::write_disk_auth(provider, &account.auth_json, self.db.backup_dir()) {
            Ok(_) => {
                let _ = self.db.mark_last_used(account.id);
                self.reload(cx);
                window.push_notification(
                    Notification::success(format!(
                        "已切换 {} 到「{}」",
                        provider.display_name(),
                        account.name
                    )),
                    cx,
                );
            }
            Err(err) => {
                window.push_notification(Notification::error(format!("切换失败：{err}")), cx);
            }
        }
    }

    fn copy_account_json(
        &mut self,
        provider: AgentProvider,
        account_id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(account) = self
            .accounts_for(provider)
            .iter()
            .find(|a| a.id == account_id)
        {
            cx.write_to_clipboard(ClipboardItem::new_string(account.auth_json.clone()));
            window.push_notification(
                Notification::info(format!("已复制「{}」的配置 JSON", account.name)),
                cx,
            );
        }
    }

    // ---------- Custom Apple HIG Destructive Confirmation Sheet ----------

    fn open_destructive_confirm(
        &self,
        title: String,
        description: String,
        warning_note: Option<String>,
        confirm_label: &'static str,
        on_confirm: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = self.palette();
        let on_confirm = Rc::new(on_confirm);

        window.open_dialog(cx, move |dialog, _, _| {
            let on_confirm = on_confirm.clone();
            let title = title.clone();
            let description = description.clone();
            let warning_note = warning_note.clone();

            let sheet = v_flex()
                .w_full()
                .rounded(px(13.))
                .overflow_hidden()
                .bg(p.modal_bg)
                .child(
                    v_flex()
                        .w_full()
                        .px_6()
                        .pt_6()
                        .pb_5()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .size(px(46.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(12.))
                                .bg(p.system_red_soft_bg)
                                .text_color(p.system_red)
                                .child(Icon::new(LucideIcon::Trash).size(px(20.))),
                        )
                        .child(
                            v_flex()
                                .w_full()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_base()
                                        .font_semibold()
                                        .text_color(p.label_primary)
                                        .text_center()
                                        .ui_text(title),
                                )
                                .child(
                                    div()
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(p.label_secondary)
                                        .text_center()
                                        .line_height(px(18.))
                                        .child(description),
                                ),
                        )
                        .when_some(warning_note, |el, note| {
                            el.child(
                                h_flex()
                                    .w_full()
                                    .mt_1()
                                    .px_3()
                                    .py_2p5()
                                    .gap_2()
                                    .items_start()
                                    .rounded(px(9.))
                                    .bg(p.system_orange_soft_bg)
                                    .border_1()
                                    .border_color(p.system_orange.opacity(0.24))
                                    .text_size(px(type_scale::CAPTION))
                                    .line_height(px(17.))
                                    .text_color(p.system_orange_text)
                                    .child(
                                        div()
                                            .pt(px(2.))
                                            .flex_shrink_0()
                                            .child(Icon::new(IconName::Info).size(px(13.))),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .whitespace_normal()
                                            .ui_text(note),
                                    ),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .w_full()
                        .px_6()
                        .py_3p5()
                        .gap_2p5()
                        .bg(p.modal_bg)
                        .border_t_1()
                        .border_color(p.hairline)
                        .child(
                            div()
                                .id("confirm-cancel")
                                .flex_1()
                                .h(px(34.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(8.))
                                .cursor_pointer()
                                .bg(p.group_bg)
                                .border_1()
                                .border_color(p.input_border)
                                .text_size(px(type_scale::BODY))
                                .font_medium()
                                .text_color(p.label_primary)
                                .hover(move |s| s.bg(p.secondary_fill))
                                .active(|s| s.opacity(0.8))
                                .ui_text("取消")
                                .on_click(|_, window, cx| {
                                    window.close_dialog(cx);
                                }),
                        )
                        .child(
                            div()
                                .id("confirm-delete")
                                .flex_1()
                                .h(px(34.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(8.))
                                .cursor_pointer()
                                .bg(p.red_fill)
                                .text_size(px(type_scale::BODY))
                                .font_semibold()
                                .text_color(rgb(0xFFFFFF))
                                .hover(move |s| s.bg(p.red_fill_hover))
                                .active(|s| s.opacity(0.84))
                                .child(confirm_label)
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    on_confirm(window, cx);
                                }),
                        ),
                );

            dialog
                .w(px(416.))
                .centered()
                .close_button(false)
                .p_0()
                .overflow_hidden()
                .bg(p.modal_bg)
                .border_1()
                .border_color(p.modal_border)
                .rounded(px(14.))
                .shadow(p.modal_shadow())
                .child(sheet)
        });
    }

    fn open_delete_account_confirm(
        &mut self,
        provider: AgentProvider,
        account: Account,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_entity = cx.entity();
        let account_id = account.id;
        let account_name = account.name.clone();
        let is_active = self.is_account_active(provider, &account);

        let desc = format!("删除「{account_name}」后将无法恢复。");
        let warning = if provider==AgentProvider::Agy {Some("仅移除账号记录，独立登录文件和会话仍保留在本机。请先在 agy 中退出登录。".into())} else if is_active {
            Some("当前正在使用该配置，删除仅移除列表记录，不影响磁盘文件。".to_string())
        } else {
            None
        };

        self.open_destructive_confirm(
            format!("删除 {} 账号", provider.display_name()),
            desc,
            warning,
            "确认删除",
            move |window, cx| {
                app_entity.update(cx, |this, cx| match this.db.delete_account(account_id) {
                    Ok(_) => {
                        this.reload(cx);
                        window.push_notification(
                            Notification::success(format!("已删除账号「{account_name}」")),
                            cx,
                        );
                    }
                    Err(err) => {
                        window.push_notification(
                            Notification::error(format!("删除失败：{err}")),
                            cx,
                        );
                    }
                });
            },
            window,
            cx,
        );
    }

    // ---------- Custom Apple HIG Add / Edit Agent Account Sheet ----------

    fn open_account_dialog(
        &mut self,
        provider: AgentProvider,
        editing_id: Option<i64>,
        initial_draft: Option<AccountDraft>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if provider==AgentProvider::Agy {self.agy_dialog(editing_id,window,cx);return;}
        let app_entity = cx.entity();
        let is_dark = self.is_dark;
        let p = ApplePalette::for_mode(is_dark);
        let is_editing = editing_id.is_some();
        let title_text = if is_editing {
            format!("编辑 {} 账号", provider.display_name())
        } else {
            format!("添加 {} 账号", provider.display_name())
        };

        let form = cx.new(|cx| AccountFormView::new(provider, initial_draft, is_dark, window, cx));
        let initial_focus = Cell::new(true);

        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                let focus_handle = form.read(cx).initial_focus_handle(cx);
                focus_handle.focus(window, cx);
            }

            let form_save = form.clone();
            let app_save = app_entity.clone();

            let sheet = v_flex()
                .w_full()
                .rounded(px(16.))
                .overflow_hidden()
                .bg(p.modal_bg)
                // Apple Sheet Header
                .child(
                    h_flex()
                        .w_full()
                        .px_6()
                        .py_4()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(p.hairline)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2p5()
                                .child(render_agent_solid_badge(provider, 32., 18., &p))
                                .child(
                                    div()
                                        .text_size(px(18.))
                                        .font_semibold()
                                        .text_color(p.label_primary)
                                        .child(title_text.clone()),
                                ),
                        )
                        .child(
                            div()
                                .id("account-sheet-close")
                                .size(px(28.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(999.))
                                .cursor_pointer()
                                .text_color(p.label_secondary)
                                .hover(move |s| {
                                    s.bg(p.secondary_fill).text_color(p.label_primary)
                                })
                                .child(Icon::new(IconName::Close).size(px(14.)))
                                .on_click(|_, window, cx| {
                                    window.close_dialog(cx);
                                }),
                        ),
                )
                // Body
                .child(div().w_full().px_6().py_5().child(form.clone()))
                // Clean Apple Sheet Footer
                .child(
                    h_flex()
                        .w_full()
                        .px_6()
                        .py_3p5()
                        .items_center()
                        .justify_end()
                        .bg(p.modal_bg)
                        .border_t_1()
                        .border_color(p.hairline)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("dialog-cancel")
                                        .px_3p5()
                                        .h(px(36.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(8.))
                                        .cursor_pointer()
                                        .bg(p.group_bg)
                                        .border_1()
                                        .border_color(p.input_border)
                                        .text_size(px(type_scale::BODY))
                                        .font_medium()
                                        .text_color(p.label_primary)
                                        .hover(move |s| s.bg(p.secondary_fill))
                                        .active(|s| s.opacity(0.8))
                                        .ui_text("取消")
                                        .on_click(|_, window, cx| {
                                            window.close_dialog(cx);
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .id("dialog-save")
                                        .px_4()
                                        .h(px(36.))
                                        .gap_1p5()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(8.))
                                        .cursor_pointer()
                                        .bg(p.accent_fill)
                                        .text_size(px(type_scale::BODY))
                                        .font_semibold()
                                        .text_color(rgb(0xFFFFFF))
                                        .hover(move |s| s.bg(p.accent_fill_hover))
                                        .active(|s| s.opacity(0.84))
                                        .child(Icon::new(IconName::Check).size(px(13.)))
                                        .ui_text("保存")
                                        .on_click(move |_, window, cx| {
                                            let draft = form_save.read(cx).draft(cx);
                                            if let Err(err) =
                                                provider::parse_auth_json(provider, &draft.auth_json)
                                            {
                                                window.push_notification(
                                                    Notification::error(err.to_string()),
                                                    cx,
                                                );
                                                return;
                                            }

                                            let result = app_save.update(cx, |this, cx| {
                                                let saved = match editing_id {
                                                    Some(id) => this.db.update_account(id, &draft),
                                                    None => {
                                                        this.db.create_account(provider.id(), &draft)
                                                    }
                                                };
                                                match saved {
                                                    Ok(account) => {
                                                        this.reload(cx);
                                                        if editing_id.is_some() {
                                                            Ok(format!("已更新「{}」", account.name))
                                                        } else {
                                                            Ok(format!("已添加「{}」", account.name))
                                                        }
                                                    }
                                                    Err(err) => Err(err.to_string()),
                                                }
                                            });

                                            match result {
                                                Ok(msg) => {
                                                    window.close_dialog(cx);
                                                    window.push_notification(
                                                        Notification::success(msg),
                                                        cx,
                                                    );
                                                }
                                                Err(msg) => {
                                                    window.push_notification(
                                                        Notification::error(msg),
                                                        cx,
                                                    );
                                                }
                                            }
                                        }),
                                ),
                        ),
                );

            dialog
                .w(px(610.))
                .centered()
                .overlay_closable(false)
                .close_button(false)
                .p_0()
                .overflow_hidden()
                .bg(p.modal_bg)
                .border_1()
                .border_color(p.modal_border)
                .rounded(px(14.))
                .shadow(p.modal_shadow())
                .child(sheet)
        });
    }

    // ---------- 2FA TOTP Actions ----------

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

    fn open_totp_dialog(
        &mut self,
        editing_id: Option<i64>,
        initial_draft: Option<TotpDraft>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_entity = cx.entity();
        let is_dark = self.is_dark;
        let p = ApplePalette::for_mode(is_dark);
        let title_text = if editing_id.is_some() {
            "编辑 2FA 密钥"
        } else {
            "添加 2FA 密钥"
        };

        let form = cx.new(|cx| TotpFormView::new(initial_draft, is_dark, window, cx));
        let initial_focus = Cell::new(true);

        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                let focus_handle = form.read(cx).initial_focus_handle(cx);
                focus_handle.focus(window, cx);
            }

            let form_save = form.clone();
            let app_save = app_entity.clone();

            let sheet = v_flex()
                .w_full()
                .rounded(px(16.))
                .overflow_hidden()
                .bg(p.modal_bg)
                .child(
                    h_flex()
                        .w_full()
                        .px_6()
                        .py_4()
                        .items_center()
                        .justify_between()
                        .border_b_1()
                        .border_color(p.hairline)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2p5()
                                .child(
                                    div()
                                        .size(px(28.))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(8.))
                                        .bg(p.icon_totp_bg)
                                        .text_color(rgb(0xFFFFFF))
                                        .child(Icon::default().path(LOGO_2FA).size(px(16.))),
                                )
                                .child(
                                    div()
                                        .text_size(px(18.))
                                        .font_semibold()
                                        .text_color(p.label_primary)
                                        .child(title_text),
                                ),
                        )
                        .child(
                            div()
                                .id("totp-sheet-close")
                                .size(px(28.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(999.))
                                .cursor_pointer()
                                .text_color(p.label_secondary)
                                .hover(move |s| {
                                    s.bg(p.secondary_fill).text_color(p.label_primary)
                                })
                                .child(Icon::new(IconName::Close).size(px(14.)))
                                .on_click(|_, window, cx| {
                                    window.close_dialog(cx);
                                }),
                        ),
                )
                .child(div().w_full().px_6().py_5().child(form.clone()))
                .child(
                    h_flex()
                        .w_full()
                        .px_6()
                        .py_3p5()
                        .items_center()
                        .justify_end()
                        .bg(p.modal_bg)
                        .border_t_1()
                        .border_color(p.hairline)
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id("totp-dialog-cancel")
                                        .px_3p5()
                                        .h(px(36.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(8.))
                                        .cursor_pointer()
                                        .bg(p.group_bg)
                                        .border_1()
                                        .border_color(p.input_border)
                                        .text_size(px(type_scale::BODY))
                                        .font_medium()
                                        .text_color(p.label_primary)
                                        .hover(move |s| s.bg(p.secondary_fill))
                                        .active(|s| s.opacity(0.8))
                                        .ui_text("取消")
                                        .on_click(|_, window, cx| {
                                            window.close_dialog(cx);
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .id("totp-dialog-save")
                                        .px_4()
                                        .h(px(36.))
                                        .gap_1p5()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(8.))
                                        .cursor_pointer()
                                        .bg(p.accent_fill)
                                        .text_size(px(type_scale::BODY))
                                        .font_semibold()
                                        .text_color(rgb(0xFFFFFF))
                                        .hover(move |s| s.bg(p.accent_fill_hover))
                                        .active(|s| s.opacity(0.84))
                                        .child(Icon::new(IconName::Check).size(px(13.)))
                                        .ui_text("保存")
                                        .on_click(move |_, window, cx| {
                                            let draft = form_save.read(cx).draft(cx);
                                            if let Err(err) = totp::parse_totp_secret(&draft.secret) {
                                                window.push_notification(
                                                    Notification::error(err.to_string()),
                                                    cx,
                                                );
                                                return;
                                            }

                                            let result = app_save.update(cx, |this, cx| {
                                                let res = match editing_id {
                                                    Some(id) => this.db.update_totp_entry(id, &draft),
                                                    None => this.db.create_totp_entry(&draft),
                                                };
                                                match res {
                                                    Ok(entry) => {
                                                        this.reload(cx);
                                                        if editing_id.is_some() {
                                                            Ok(format!("已更新 2FA「{}」", entry.name))
                                                        } else {
                                                            Ok(format!("已添加 2FA「{}」", entry.name))
                                                        }
                                                    }
                                                    Err(err) => Err(err.to_string()),
                                                }
                                            });

                                            match result {
                                                Ok(msg) => {
                                                    window.close_dialog(cx);
                                                    window.push_notification(
                                                        Notification::success(msg),
                                                        cx,
                                                    );
                                                }
                                                Err(msg) => {
                                                    window.push_notification(
                                                        Notification::error(msg),
                                                        cx,
                                                    );
                                                }
                                            }
                                        }),
                                ),
                        ),
                );

            dialog
                .w(px(500.))
                .centered()
                .overlay_closable(false)
                .close_button(false)
                .p_0()
                .overflow_hidden()
                .bg(p.modal_bg)
                .border_1()
                .border_color(p.modal_border)
                .rounded(px(14.))
                .shadow(p.modal_shadow())
                .child(sheet)
        });
    }

    fn open_delete_totp_confirm(
        &mut self,
        entry: TotpEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app_entity = cx.entity();
        let id = entry.id;
        let name = entry.name.clone();

        self.open_destructive_confirm(
            "删除 2FA 密钥".to_string(),
            format!("删除「{name}」后将无法恢复。"),
            None,
            "确认删除",
            move |window, cx| {
                app_entity.update(cx, |this, cx| match this.db.delete_totp_entry(id) {
                    Ok(_) => {
                        this.reload(cx);
                        window.push_notification(
                            Notification::success(format!("已删除 2FA「{name}」")),
                            cx,
                        );
                    }
                    Err(err) => {
                        window.push_notification(
                            Notification::error(format!("删除失败：{err}")),
                            cx,
                        );
                    }
                });
            },
            window,
            cx,
        );
    }

    // ---------- Filtering & Active-First Sorting ----------

    fn mode_counts(&self, provider: AgentProvider) -> (usize, usize, usize) {
        let list = self.accounts_for(provider);
        let total = list.len();
        let primary = list
            .iter()
            .filter(|a| provider.matches_primary_filter(&a.auth_mode))
            .count();
        let secondary = list
            .iter()
            .filter(|a| provider.matches_secondary_filter(&a.auth_mode))
            .count();
        (total, primary, secondary)
    }

    fn filtered_accounts(&self, provider: AgentProvider) -> Vec<Account> {
        let query = self.search_query.trim().to_lowercase();
        self.accounts_for(provider)
            .iter()
            .filter(|acc| match self.filter {
                AccountFilter::All => true,
                AccountFilter::Primary => provider.matches_primary_filter(&acc.auth_mode),
                AccountFilter::Secondary => provider.matches_secondary_filter(&acc.auth_mode),
            })
            .filter(|acc| {
                if query.is_empty() {
                    return true;
                }
                acc.name.to_lowercase().contains(&query)
                    || acc
                        .email
                        .as_deref()
                        .unwrap_or("")
                        .to_lowercase()
                        .contains(&query)
                    || acc
                        .plan_type
                        .as_deref()
                        .unwrap_or("")
                        .to_lowercase()
                        .contains(&query)
                    || acc.auth_mode.to_lowercase().contains(&query)
                    || acc.notes.to_lowercase().contains(&query)
            })
            .cloned()
            .collect()
    }

    fn filtered_totps(&self) -> Vec<TotpEntry> {
        let query = self.search_query.trim().to_lowercase();
        if query.is_empty() {
            return self.totps.clone();
        }
        self.totps
            .iter()
            .filter(|t| {
                t.name.to_lowercase().contains(&query) || t.note.to_lowercase().contains(&query)
            })
            .cloned()
            .collect()
    }

    // ---------- Scheme A: macOS Sequoia Floating Inset Card Sidebar ----------

    fn render_sidebar_agent_item(
        &self,
        agent: AgentProvider,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette();
        let selected = self.page == NavPage::Agent(agent);
        let count = self.accounts_for(agent).len();
        let id = match agent {
            AgentProvider::Codex => "nav-codex",
            AgentProvider::ClaudeCode => "nav-claude-code",
            AgentProvider::OpenCode => "nav-opencode",AgentProvider::Agy=>"nav-agy",
        };
        let icon_fg = match agent {
            AgentProvider::Codex => p.icon_codex_fg,
            AgentProvider::ClaudeCode => p.icon_claude_fg,
            AgentProvider::OpenCode => p.icon_opencode_fg,AgentProvider::Agy=>rgb(0x4385ed).into(),
        };

        h_flex()
            .id(id)
            .w_full()
            .h(px(42.))
            .px_2p5()
            .items_center()
            .justify_between()
            .rounded(px(9.))
            .cursor_pointer()
            .when(selected, |el| {
                el.bg(p.system_blue_soft_bg)
            })
            .when(!selected, |el| el.hover(move |s| s.bg(p.nav_hover_bg)))
            .active(|s| s.opacity(0.84))
            .child(
                h_flex()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .size(px(type_scale::NAV_ICON))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(if selected { p.system_blue_soft_text } else { icon_fg })
                            .child(Icon::default().path(agent_logo_path(agent)).size(px(type_scale::NAV_ICON))),
                    )
                    .child(
                        div()
                            .text_size(px(type_scale::NAV))
                            .when(selected, |t| t.font_bold())
                            .when(!selected, |t| t.font_medium())
                            .text_color(if selected {
                                p.system_blue_soft_text
                            } else {
                                p.label_primary
                            })
                            .child(agent.display_name()),
                    ),
            )
            .when(count > 0, |el| {
                el.child(
                    div()
                        .when(selected, |b| {
                            b.px_1p5()
                                .py(px(1.))
                                .rounded(px(999.))
                                .bg(p.system_blue_soft_bg)
                                .text_size(px(type_scale::BADGE))
                                .font_semibold()
                                .text_color(p.system_blue_soft_text)
                        })
                        .when(!selected, |b| {
                            b.pr_0p5()
                                .text_size(px(type_scale::CAPTION))
                                .font_semibold()
                                .text_color(p.label_tertiary)
                        })
                        .child(count.to_string()),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_page(NavPage::Agent(agent), cx);
            }))
    }

    fn render_sidebar(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let is_dark = self.is_dark;
        let totp_selected = self.page == NavPage::Totp;
        let totp_count = self.totps.len();
        let synced_agents = AgentProvider::ALL
            .iter()
            .filter(|&&agent| self.matched_active_account(agent).is_some_and(|account| {
                agent != AgentProvider::Codex || self.codex_verified.as_ref() == Some(&account.content_hash)
            }))
            .count();
        let total_accounts: usize = AgentProvider::ALL
            .iter()
            .map(|&agent| self.accounts_for(agent).len())
            .sum();
        let status_text = if synced_agents > 0 {
            format!("已同步 {synced_agents} 项")
        } else if total_accounts > 0 {
            format!("共 {total_accounts} 个账号")
        } else {
            "本机就绪".to_string()
        };

        let nav_codex = self.render_sidebar_agent_item(AgentProvider::Codex, cx);
        let nav_claude = self.render_sidebar_agent_item(AgentProvider::ClaudeCode, cx);
        let nav_agy = self.render_sidebar_agent_item(AgentProvider::Agy, cx);
        let nav_opencode = self.render_sidebar_agent_item(AgentProvider::OpenCode, cx);

        // Flush edge-to-edge full-height sidebar integrated directly into the window
        v_flex()
            .w(px(SIDEBAR_WIDTH))
            .flex_shrink_0()
            .h_full()
            .bg(p.sidebar_bg)
            .border_r_1()
            .border_color(p.sidebar_divider)
            .px(px(12.))
            .pt(px(if compact { 12. } else { 22. }))
            .pb(px(if compact { 8. } else { 12. }))
            .justify_between()
            .child(
                v_flex().flex_1().min_h_0().overflow_y_scrollbar()
                    // Brand Header (draggable)
                    .child(
                        h_flex()
                            .w_full()
                            .px_2()
                            .pb(px(if compact { 8. } else { 24. }))
                            .items_center()
                            .gap_2()
                            .window_control_area(WindowControlArea::Drag)
                            .child(
                                Icon::default()
                                    .path(crate::LOGO_APP)
                                    .size(px(28.))
                                    .text_color(if p.is_dark {
                                        p.label_primary
                                    } else {
                                        rgb(0x111032).into()
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_bold()
                                    .text_color(p.label_primary)
                                    .child("CodeShift"),
                            ),
                    )
                    // Group 1: Agents
                    .child(
                        v_flex()
                            .gap(px(if compact { 1. } else { 4. }))
                            .child(
                                div()
                                    .px_2p5()
                                    .pt_1()
                                    .pb_1()
                                    .text_size(px(type_scale::CAPTION))
                                    .font_semibold()
                                    .text_color(p.label_tertiary)
                                    .ui_text("账号管理"),
                            )
                            .child(nav_codex)
                            .child(nav_claude)
                            .child(nav_agy)
                            .child(nav_opencode),
                    )
                    // Group 2: 工具
                    .child(
                        v_flex()
                            .mt(px(if compact { 10. } else { 24. }))
                            .gap(px(if compact { 1. } else { 4. }))
                            .child(
                                div()
                                    .px_2p5()
                                    .pt_1()
                                    .pb_1()
                                    .text_size(px(type_scale::CAPTION))
                                    .font_semibold()
                                    .text_color(p.label_tertiary)
                                    .ui_text("工具"),
                            )
                            .child(
                                h_flex()
                                    .id("nav-totp")
                                    .w_full()
                                    .h(px(42.))
                                    .px_2p5()
                                    .items_center()
                                    .justify_between()
                                    .rounded(px(9.))
                                    .cursor_pointer()
                                    .when(totp_selected, |el| {
                                        el.bg(p.system_blue_soft_bg)
                                    })
                                    .when(!totp_selected, |el| {
                                        el.hover(move |s| s.bg(p.nav_hover_bg))
                                    })
                                    .active(|s| s.opacity(0.84))
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_2p5()
                                            .child(
                                                div()
                                                    .size(px(type_scale::NAV_ICON))
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_color(if totp_selected {
                                                        p.system_blue_soft_text
                                                    } else {
                                                        p.system_blue_soft_text
                                                    })
                                                    .child(
                                                        Icon::default()
                                                            .path(LOGO_2FA)
                                                            .size(px(type_scale::NAV_ICON)),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(type_scale::NAV))
                                                    .when(totp_selected, |t| t.font_semibold())
                                                    .text_color(if totp_selected {
                                                        p.system_blue_soft_text
                                                    } else {
                                                        p.label_primary
                                                    })
                                                    .ui_text("2FA 验证码"),
                                            ),
                                    )
                                    .when(totp_count > 0, |el| {
                                        el.child(
                                            div()
                                                .when(totp_selected, |b| {
                                                    b.px_1p5()
                                                        .py(px(1.))
                                                        .rounded(px(999.))
                                                        .bg(p.system_blue_soft_bg)
                                                        .text_size(px(type_scale::BADGE))
                                                        .font_semibold()
                                                        .text_color(p.system_blue_soft_text)
                                                })
                                                .when(!totp_selected, |b| {
                                                    b.pr_0p5()
                                                        .text_size(px(type_scale::CAPTION))
                                                        .font_semibold()
                                                        .text_color(p.label_tertiary)
                                                })
                                                .child(totp_count.to_string()),
                                        )
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_page(NavPage::Totp, cx);
                                    })),
                            )
                            .child(self.schedule_nav(cx))
                            .child(self.trigger_nav(cx))
                            .child(self.cli_nav(cx))
                            .child(self.migration_nav(cx)),
                    ),
            )
            // Bottom Status + Compact Theme Icon Button
            .child(
                h_flex()
                    .w_full()
                    .pt_2p5()
                    .px_1p5()
                    .border_t_1()
                    .border_color(p.hairline)
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .size(px(6.))
                                    .rounded(px(999.))
                                    .bg(if synced_agents > 0 {
                                        p.system_green
                                    } else {
                                        p.label_tertiary
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(type_scale::BADGE))
                                    .font_medium()
                                    .text_color(p.label_secondary)
                                    .ui_text(status_text),
                            ),
                    )
                    .child(
                        div()
                            .id("theme-toggle-btn")
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(7.))
                            .cursor_pointer()
                            .text_color(p.label_secondary)
                            .hover(move |s| s.bg(p.secondary_fill).text_color(p.label_primary))
                            .active(|s| s.opacity(0.75))
                            .child(
                                Icon::new(if is_dark {
                                    IconName::Sun
                                } else {
                                    IconName::Moon
                                })
                                .size(px(14.)),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_theme_mode(!is_dark, window, cx);
                            })),
                    ),
            )
    }

    fn render_inline_search(&self, width: f32) -> impl IntoElement + use<> {
        let p = self.palette();
        h_flex()
            .w(px(width))
            .h(px(36.))
            .px_2p5()
            .items_center()
            .rounded(px(9.))
            .bg(p.group_bg)
            .border_1()
            .border_color(p.group_border)
            .child(
                Input::new(&self.search_input)
                    .w_full()
                    .small()
                    .appearance(false)
                    .bordered(false)
                    .prefix(
                        Icon::new(IconName::Search)
                            .size(px(15.))
                            .text_color(p.label_tertiary),
                    )
                    .cleanable(true),
            )
    }

    // ---------- Right Pane Seamless Window TitleBar (Drag + Win Controls Only) ----------

    fn render_right_titlebar(&self, window: &Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let is_maximized = window.is_maximized();
        let hover_bg = p.secondary_fill;
        let close_hover_bg = p.red_fill;

        h_flex()
            .w_full()
            .h(px(36.))
            .flex_shrink_0()
            .bg(p.canvas_bg)
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                h_flex()
                    .h_full()
                    .flex_shrink_0()
                    .items_center()
                    .child(
                        div()
                            .id("win-min")
                            .w(px(44.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.label_secondary)
                            .hover(move |s| s.bg(hover_bg).text_color(p.label_primary))
                            .window_control_area(WindowControlArea::Min)
                            .child(Icon::new(IconName::WindowMinimize).size(px(12.))),
                    )
                    .child(
                        div()
                            .id("win-max")
                            .w(px(44.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.label_secondary)
                            .hover(move |s| s.bg(hover_bg).text_color(p.label_primary))
                            .window_control_area(WindowControlArea::Max)
                            .child(
                                Icon::new(if is_maximized {
                                    IconName::WindowRestore
                                } else {
                                    IconName::WindowMaximize
                                })
                                .size(px(12.)),
                            ),
                    )
                    .child(
                        div()
                            .id("win-close")
                            .w(px(44.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(p.label_secondary)
                            .hover(move |s| s.bg(close_hover_bg).text_color(rgb(0xFFFFFF)))
                            .window_control_area(WindowControlArea::Close)
                            .child(Icon::new(IconName::WindowClose).size(px(12.))),
                    ),
            )
    }

    // ---------- Unified Agent Page (Codex / Claude Code / OpenCode) ----------

    fn render_filter_pill(
        &self,
        id: &'static str,
        label: &'static str,
        count: usize,
        target: AccountFilter,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette();
        let active = self.filter == target;

        h_flex()
            .id(id)
            .px_3p5()
            .h_full()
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
            .active(|s| s.opacity(0.8))
            .ui_text(label)
            .when(count > 0, |el| {
                el.child(
                    div()
                        .text_size(px(type_scale::BADGE))
                        .font_medium()
                        .text_color(if active {
                            p.label_secondary
                        } else {
                            p.label_tertiary
                        })
                        .child(count.to_string()),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_filter(target, cx);
            }))
    }

    fn render_agent_page(
        &self,
        agent: AgentProvider,
        pane_width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette();

        // Reserve space for account details and actions before splitting the quota column.
        let wide = pane_width >= 1040.;
        let quota_width = if wide {
            (pane_width * 0.44).round()
        } else {
            (pane_width * 0.27).round().max(184.)
        };
        let meter_width = if wide { (quota_width - 24.) / 2. } else { quota_width };
        let search_width = (pane_width * 0.32).clamp(196., 380.);

        let filtered = self.filtered_accounts(agent);
        let has_filter_or_query =
            !self.search_query.trim().is_empty() || self.filter != AccountFilter::All;
        let (all_count, primary_count, secondary_count) = self.mode_counts(agent);
        let (primary_label, secondary_label) = agent.filter_labels();

        let seg_all =
            self.render_filter_pill("filter-all", "全部", all_count, AccountFilter::All, cx);
        let seg_primary = self.render_filter_pill(
            "filter-primary",
            primary_label,
            primary_count,
            AccountFilter::Primary,
            cx,
        );
        let seg_secondary = self.render_filter_pill(
            "filter-secondary",
            secondary_label,
            secondary_count,
            AccountFilter::Secondary,
            cx,
        );
        let show_quota = filtered.iter().any(|account| self.quota_for(account).is_some());

        let mut account_rows: Vec<AnyElement> = Vec::with_capacity(filtered.len());
        for (idx, account) in filtered.into_iter().enumerate() {
            let is_active = self.is_account_active(agent, &account);
            let account_id = account.id;
            let codex = agent == AgentProvider::Codex;
            let verified = is_active && (!codex || self.codex_verified.as_ref() == Some(&account.content_hash));
            let action = if codex && self.codex_busy == Some(account_id) { "切换中" }
                else if codex && self.codex_failed == Some(account_id) { "切换失败" }
                else if is_active { "待生效" } else { "切换" };
            let acc_edit = account.clone();
            let acc_delete = account.clone();


            let display_name = clean_display_name(&account.name, account.plan_type.as_deref());
            let mut meta_parts: Vec<String> = Vec::new();
            if let Some(email) = &account.email {
                if !display_name
                    .to_lowercase()
                    .contains(&email.to_lowercase())
                {
                    meta_parts.push(email.clone());
                }
            } else if let Ok(parsed) = provider::parse_auth_json(agent, &account.auth_json) {
                if let Some(key) = parsed.api_key_preview {
                    if !display_name.contains(&key) {
                        meta_parts.push(key);
                    }
                }
            }
            let trimmed_note = account.notes.trim();
            if !trimmed_note.is_empty() && !is_auto_import_note(trimmed_note) {
                meta_parts.push(trimmed_note.to_string());
            }
            let split_note = pane_width < 800. && meta_parts.len() > 1;
            let extra_note = if split_note { meta_parts.pop() } else { None };
            let meta_line = meta_parts.join(" · ");

            let tier_label = match agent {
                AgentProvider::ClaudeCode => {
                    if account.auth_mode.eq_ignore_ascii_case("oauth") {
                        account
                            .plan_type
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| "OAuth".to_string())
                    } else {
                        "API Key".to_string()
                    }
                }
                AgentProvider::Agy|AgentProvider::OpenCode => account.auth_mode.clone(),
                AgentProvider::Codex => account
                    .plan_type
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| account.auth_mode.clone()),
            };
            let (tier_bg, tier_fg) = tier_badge_colors(&tier_label, &account.auth_mode, &p);


            let quota = self.quota_for(&account).cloned();
            let now_ts = Utc::now().timestamp();

            let initial = account.email.as_deref().unwrap_or(&display_name)
                .chars().next().unwrap_or('?').to_uppercase().to_string();
            let is_key = account.auth_mode.eq_ignore_ascii_case("api key");
            let row = v_flex()
                .w_full()
                .when(idx > 0, |el| {
                    el.child(div().mx_4().h(px(1.)).bg(p.hairline))
                })
                .child(
                    h_flex()
                        .id(ElementId::Name(format!("agent-row-{account_id}").into()))
                        .w_full()
                        .px_4()
                        .py(px(if pane_width < 800. { 10. } else { 16. }))
                        .min_h(px(86.))
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .when(pane_width >= 800., |row| {
                            row.child(div().size(px(38.)).flex_shrink_0().rounded_full()
                                .flex().items_center().justify_center()
                                .text_size(px(16.)).font_semibold()
                                .bg(tier_bg).text_color(tier_fg)
                                .child(if is_key {
                                    Icon::new(LucideIcon::KeyRound).size(px(18.)).into_any_element()
                                } else {
                                    div().child(initial).into_any_element()
                                }))
                        })
                        .when(verified, |el| el.bg(p.row_active_bg))
                        .hover(move |s| s.bg(p.row_hover_bg))
                        .child(
                            v_flex()
                                .min_w_0()
                                .flex_1()
                                .gap_1()
                                .child(
                                    h_flex()
                                        .min_w_0()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_size(px(15.))
                                                .font_semibold()
                                                .text_color(p.label_primary)
                                                .truncate()
                                                .ui_text(display_name),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .px_2()
                                                .py(px(1.5))
                                                .rounded(px(6.))
                                                .bg(tier_bg)
                                                .text_size(px(type_scale::BADGE))
                                                .font_semibold()
                                                .text_color(tier_fg)
                                                .child(tier_label),
                                        ),
                                )
                                .when(!meta_line.is_empty(), |col| {
                                    col.child(
                                        div()
                                            .text_size(px(type_scale::BODY))
                                            .text_color(p.label_secondary)
                                            .truncate()
                                            .ui_text(meta_line),
                                    )
                                })
                                .when_some(extra_note, |col, note| {
                                    col.child(div().text_size(px(type_scale::CAPTION)).text_color(p.label_tertiary).truncate().ui_text(note))
                                }),
                        )
                        .when(show_quota, |row| {
                            let windows = quota.as_ref().map(|q| q.windows()).unwrap_or_default();
                            row.child(
                                div()
                                    .flex()
                                    .when(wide, |el| el.flex_row().gap_6().items_center())
                                    .when(!wide, |el| el.flex_col().gap_1())
                                    .w(px(quota_width))
                                    .flex_shrink_0()
                                    .when(windows.is_empty(), |col| {
                                        col.child(div().text_size(px(type_scale::CAPTION)).text_color(p.label_tertiary).ui_text("暂无额度数据"))
                                    })
                                    .children(windows.into_iter().map(|w| render_quota_window(w, now_ts, meter_width, &p))),
                            )
                        })
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .w(px(78.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(if verified {
                                            h_flex()
                                                .h(px(30.))
                                                .w(px(70.))
                                                .gap_1()
                                                .items_center()
                                                .justify_center()
                                                .rounded(px(6.))
                                                .bg(p.system_green_soft_bg)
                                                .text_size(px(type_scale::CAPTION))
                                                .font_semibold()
                                                .text_color(p.system_green_soft_text)
                                                .child(div().size(px(6.)).rounded_full().bg(p.system_green))
                                                .ui_text("使用中")
                                                .into_any_element()
                                        } else {
                                            div()
                                                .id(ElementId::Name(
                                                    format!("agent-switch-{account_id}").into(),
                                                ))
                                                .h(px(30.))
                                                .w(px(70.))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .rounded(px(8.))
                                                .cursor_pointer()
                                                .bg(p.system_blue_soft_bg)
                                                .text_size(px(type_scale::CAPTION))
                                                .font_semibold()
                                                .text_color(if action == "切换失败" { p.system_red } else { p.system_blue_soft_text })
                                                .hover(move |s| s.bg(p.system_blue_soft_hover))
                                                .active(|s| s.opacity(0.78))
                                                .child(action)
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.switch_to_account(
                                                            agent, account_id, window, cx,
                                                        );
                                                    },
                                                ))
                                                .into_any_element()
                                        }),
                                )
                                .child(div().mx_0p5().w(px(1.)).h(px(14.)).bg(p.hairline))
                                .child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("agent-copy-{account_id}").into(),
                                        ))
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
                                        .active(|s| s.opacity(0.75))
                                        .child(Icon::new(IconName::Copy).size(px(15.)))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.copy_account_json(agent, account_id, window, cx);
                                        })),
                                )
                                .child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("agent-edit-{account_id}").into(),
                                        ))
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
                                        .active(|s| s.opacity(0.75))
                                        .child(Icon::new(LucideIcon::Pencil).size(px(15.)))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_account_dialog(
                                                agent,
                                                Some(acc_edit.id),
                                                Some(AccountDraft {
                                                    name: acc_edit.name.clone(),
                                                    notes: acc_edit.notes.clone(),
                                                    auth_json: acc_edit.auth_json.clone(),
                                                }),
                                                window,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("agent-del-{account_id}").into(),
                                        ))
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
                                        .active(|s| s.opacity(0.75))
                                        .child(Icon::new(LucideIcon::Trash).size(px(15.)))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_delete_account_confirm(
                                                agent,
                                                acc_delete.clone(),
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                )
                .into_any_element();

            account_rows.push(row);
        }

        v_flex()
            .w_full()
            .px_7()
            .pt_4()
            .pb_6()
            .gap_5()
            // Page Header with Agent Brand Logo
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
                            .child(render_agent_solid_badge(agent, 34., 19., &p))
                            .child(
                                div()
                                    .text_size(px(type_scale::PAGE_TITLE))
                                    .font_bold()
                                    .text_color(p.label_primary)
                                    .child(agent.display_name()),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("agent-add-account")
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
                            .ui_text("添加账号")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_account_dialog(agent, None, None, window, cx);
                            })),
                    ),
            )
            // Apple Inset Grouped Section: 已保存账号
            .child(
                v_flex()
                    .gap_3p5()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(self.render_inline_search(search_width))
                                    .child(
                                        h_flex()
                                            .h(px(36.))
                                            .p(px(3.))
                                            .gap(px(2.))
                                            .items_center()
                                            .rounded(px(8.))
                                            .bg(p.segmented_trough)
                                            .child(seg_all)
                                            .child(seg_primary)
                                            .child(seg_secondary),
                                    ),
                    )
                    .child(if account_rows.is_empty() {
                        v_flex()
                            .w_full()
                            .py_12()
                            .px_6()
                            .items_center()
                            .justify_center()
                            .gap_2p5()
                            .rounded(px(12.))
                            .bg(p.group_bg)
                            .border_1()
                            .border_color(p.group_border)
                            .shadow(p.group_shadow())
                            .child(render_agent_soft_badge(agent, 48., 24., &p))
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_semibold()
                                    .text_color(p.label_primary)
                                    .ui_text(if has_filter_or_query {
                                        "无匹配账号".to_string()
                                    } else {
                                        format!("暂无 {} 账号", agent.display_name())
                                    }),
                            )
                            .when(!has_filter_or_query, |el| {
                                el.child(
                                    div()
                                        .text_size(px(type_scale::CAPTION))
                                        .text_color(p.label_secondary)
                                        .ui_text("点击右上角的「添加账号」开始"),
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
                             .child(
                                h_flex()
                                    .h(px(40.))
                                    .px_4()
                                    .items_center()
                                    .gap_4()
                                    .bg(p.code_bg)
                                    .border_b_1()
                                    .border_color(p.hairline)
                                    .text_size(px(type_scale::CAPTION))
                                    .font_medium()
                                    .text_color(p.label_secondary)
                                    .child(div().flex_1().ui_text("账号信息"))
                                    .when(show_quota, |el| el.child(div().w(px(quota_width)).flex_shrink_0().ui_text("剩余额度 / 重置时间")))
                                    .child(div().w(px(191.)).pl_5().ui_text("操作")),
                            )
                            .children(account_rows)
                            .into_any_element()
                    }),
            )
            .when(agent == AgentProvider::Codex && self.codex_busy.is_none(), |el| {
                el.when_some(self.codex_notice.clone(), |el, msg| {
                    el.child(div().text_size(px(type_scale::CAPTION)).text_color(p.system_orange_text).ui_text(msg))
                })
            })
    }

    // ---------- Page 2: 工具 -> 2FA 验证码 (Apple Passwords Inspired) ----------

    fn render_totp_page(&self, pane_width: f32, cx: &mut Context<Self>) -> impl IntoElement {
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

impl Render for CodeSwitcherApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let pane_width = f32::from(window.viewport_size().width)
            - if self.sidebar_open { SIDEBAR_WIDTH } else { 0. };
        let page_content: AnyElement = match self.page {
            NavPage::Agent(AgentProvider::Agy)=>self.render_agy(cx).into_any_element(),NavPage::Agent(agent) => self.render_agent_page(agent, pane_width, cx).into_any_element(),
            NavPage::Migration => self.render_storage(f32::from(window.viewport_size().height) < 620., cx).into_any_element(),
            NavPage::Cli => self.render_cli(cx).into_any_element(),
            NavPage::Trigger => self.render_trigger(cx).into_any_element(),
            NavPage::Schedule => self.render_schedule(pane_width, f32::from(window.viewport_size().height), cx).into_any_element(),
            NavPage::Totp => self.render_totp_page(pane_width, cx).into_any_element(),
        };

        h_flex()
            .relative()
            .size_full()
            .font(palette::ui_font())
            .bg(p.canvas_bg)
            .text_color(p.label_primary)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_shortcut(event, window, cx);
            }))
            .when(self.sidebar_open, |el| el.child(self.render_sidebar(f32::from(window.viewport_size().height) < 624., cx)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .bg(p.canvas_bg)
                    .child(self.render_right_titlebar(window, cx))
                    .child(if self.page == NavPage::Migration && self.review_open() {
                        div().flex_1().min_h_0().w_full().child(page_content).into_any_element()
                    } else {
                        div().flex_1().min_h_0().w_full().overflow_y_scrollbar().child(page_content).into_any_element()
                    }),
            )
            .when(self.page == NavPage::Cli && self.cli_modal_open(), |root| {
                root.child(self.cli_modal(f32::from(window.viewport_size().height), cx))
            })
            .when(self.page==NavPage::Schedule && self.schedule.editing, |root| {
                root.child(self.render_schedule_editor(f32::from(window.viewport_size().height),cx))
            })
            .when(self.page == NavPage::Schedule, |root| {
                root.when_some(self.schedule.confirming.clone(), |root, job| {
                    root.child(self.render_job_confirm(job, cx))
                })
            })
    }
}

// ---------- Brand Icon Helpers ----------

fn agent_logo_path(agent: AgentProvider) -> &'static str {
    match agent {
        AgentProvider::Codex => LOGO_CODEX,
        AgentProvider::ClaudeCode => LOGO_CLAUDE_CODE,
        AgentProvider::OpenCode => LOGO_OPENCODE,AgentProvider::Agy=>"icons/agy.svg",
    }
}

fn render_agent_solid_badge(
    agent: AgentProvider,
    box_size: f32,
    icon_size: f32,
    p: &ApplePalette,
) -> Div {
    let bg = match agent {
        AgentProvider::Codex => p.icon_codex_bg,
        AgentProvider::ClaudeCode => p.icon_claude_bg,
        AgentProvider::Agy=>rgb(0x4285ee).into(),AgentProvider::OpenCode => p.icon_opencode_bg,
    };
    let radius = (box_size * 0.26).clamp(6., 11.);
    div()
        .size(px(box_size))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius))
        .bg(bg)
        .text_color(rgb(0xFFFFFF))
        .child(Icon::default().path(agent_logo_path(agent)).size(px(icon_size)))
}

fn render_agent_soft_badge(
    agent: AgentProvider,
    box_size: f32,
    icon_size: f32,
    p: &ApplePalette,
) -> Div {
    let (bg, fg) = match agent {
        AgentProvider::Codex => (p.icon_codex_soft_bg, p.icon_codex_fg),
        AgentProvider::ClaudeCode => (p.icon_claude_soft_bg, p.icon_claude_fg),
        AgentProvider::Agy=>(p.system_blue_soft_bg,p.system_blue_soft_text),AgentProvider::OpenCode => (p.icon_opencode_soft_bg, p.icon_opencode_fg),
    };
    let radius = (box_size * 0.26).clamp(6., 12.);
    div()
        .size(px(box_size))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius))
        .bg(bg)
        .text_color(fg)
        .child(Icon::default().path(agent_logo_path(agent)).size(px(icon_size)))
}

fn render_quota_window(window: &QuotaWindow, now_ts: i64, meter_width: f32, p: &ApplePalette) -> impl IntoElement {
    let pct = window.remaining_pct.min(100);
    let (bar_color, pct_color) = match pct {
        50.. => (p.system_green, p.system_green_soft_text),
        20..=49 if p.is_dark => (rgb(0xFACC15).into(), rgb(0xFDE047).into()),
        20..=49 => (rgb(0xEABF00).into(), rgb(0x826600).into()),
        _ => (p.system_red, p.system_red),
    };
    let track_w = meter_width - 134.;
    let fill_w = if pct == 0 {
        0.0
    } else {
        (track_w * pct as f32 / 100.0).max(4.0)
    };
    let reset_hint = window.reset_hint(now_ts);

    h_flex()
        .w(px(meter_width))
        .items_center()
        .gap_1p5()
        .child(
            div()
                .text_size(px(type_scale::CAPTION))
                .font_medium()
                .text_color(p.label_tertiary)
                .w(px(23.))
                .ui_text(window.label.clone()),
        )
        .child(
            div()
                .w(px(track_w))
                .h(px(6.))
                .rounded(px(999.))
                .bg(p.progress_track)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(px(fill_w))
                        .rounded(px(999.))
                        .bg(bar_color),
                ),
        )
        .child(
            div()
                .text_size(px(type_scale::CAPTION))
                .font_medium()
                .w(px(40.))
                .text_color(pct_color)
                .child(format!("{pct}%")),
        )
        .when_some(reset_hint, |el, hint| {
            el.child(
                div()
                    .text_size(px(type_scale::CAPTION))
                    .text_color(p.label_tertiary)
                    .ui_text(hint),
            )
        })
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

fn clean_display_name(name: &str, plan_type: Option<&str>) -> String {
    let trimmed = name.trim();
    if let Some(plan) = plan_type {
        let suffix = format!(" ({plan})");
        if let Some(start) = trimmed.len().checked_sub(suffix.len()) {
            if let Some(tail) = trimmed.get(start..) {
                if tail.eq_ignore_ascii_case(&suffix) {
                    return trimmed[..start].trim_end().to_string();
                }
            }
        }
    }
    trimmed.to_string()
}

fn is_auto_import_note(note: &str) -> bool {
    note.starts_with("从本机 ") && note.ends_with(" 导入")
}

fn tier_badge_colors(label: &str, auth_mode: &str, p: &ApplePalette) -> (Hsla, Hsla) {
    let lower = label.to_ascii_lowercase();
    if lower == "pro" || lower == "max" || lower.contains("opus") {
        (p.system_purple_soft_bg, p.system_purple_text)
    } else if lower == "plus" || lower == "oauth" || lower.contains("sonnet") {
        (p.system_blue_soft_bg, p.system_blue_soft_text)
    } else if lower == "team" || lower == "enterprise" {
        (p.system_teal_soft_bg, p.system_teal_text)
    } else if lower == "api key"
        || lower.contains("api")
        || auth_mode.eq_ignore_ascii_case("api key")
        || auth_mode == "API / 中转"
    {
        (p.system_orange_soft_bg, p.system_orange_text)
    } else if lower == "混合" || lower.contains("供应商") {
        (p.system_teal_soft_bg, p.system_teal_text)
    } else {
        (p.secondary_fill, p.label_secondary)
    }
}

// ---------- Add / Edit Agent Account Form ----------

struct AccountFormView {
    provider: AgentProvider,
    name_input: Entity<InputState>,
    notes_input: Entity<InputState>,
    json_input: Entity<TextareaState>,
    parsed_preview: Option<Result<ParsedAuthMeta, String>>,
    is_dark: bool,
    _subscriptions: Vec<Subscription>,
}

impl AccountFormView {
    fn new(
        provider: AgentProvider,
        initial: Option<AccountDraft>,
        is_dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_name = initial
            .as_ref()
            .map(|d| d.name.clone())
            .unwrap_or_default();
        let initial_notes = initial
            .as_ref()
            .map(|d| d.notes.clone())
            .unwrap_or_default();
        let initial_json = initial
            .as_ref()
            .map(|d| d.auth_json.clone())
            .unwrap_or_default();

        let name_input = cx.new(|cx| {
            let s = InputState::new(window, cx).placeholder("留空自动识别");
            if initial_name.is_empty() {
                s
            } else {
                s.default_value(initial_name)
            }
        });

        let notes_input = cx.new(|cx| {
            let s = InputState::new(window, cx).placeholder("选填");
            if initial_notes.is_empty() {
                s
            } else {
                s.default_value(initial_notes)
            }
        });

        let json_input = cx.new(|cx| {
            let s = TextareaState::new(window, cx)
                .placeholder("在这里粘贴 JSON，或从上方导入配置")
                .rows(9)
                .soft_wrap(true);
            if initial_json.is_empty() {
                s
            } else {
                s.default_value(initial_json.clone())
            }
        });

        let parsed_preview = parse_json_preview(provider, &initial_json);
        let sub = cx.subscribe(&json_input, move |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = state.read(cx).value().to_string();
                this.parsed_preview = parse_json_preview(this.provider, &text);
                cx.notify();
            }
        });

        Self {
            provider,
            name_input,
            notes_input,
            json_input,
            parsed_preview,
            is_dark,
            _subscriptions: vec![sub],
        }
    }

    fn initial_focus_handle(&self, cx: &App) -> FocusHandle {
        self.name_input.focus_handle(cx)
    }

    fn draft(&self, cx: &App) -> AccountDraft {
        AccountDraft {
            name: self.name_input.read(cx).value().to_string(),
            notes: self.notes_input.read(cx).value().to_string(),
            auth_json: self.json_input.read(cx).value().to_string(),
        }
    }

    fn apply_json_content(&mut self, raw: String, window: &mut Window, cx: &mut Context<Self>) {
        let preview = parse_json_preview(self.provider, &raw);
        let text_to_set = match &preview {
            Some(Ok(meta)) => {
                if self.name_input.read(cx).value().trim().is_empty() {
                    let suggested = provider::suggest_account_name(self.provider, meta);
                    self.name_input.update(cx, |state, cx| {
                        state.set_value(suggested, window, cx);
                    });
                }
                meta.pretty_json.clone()
            }
            _ => raw,
        };

        self.json_input.update(cx, |state, cx| {
            state.set_value(text_to_set, window, cx);
        });
        self.parsed_preview = preview;
        cx.notify();
    }

    fn import_from_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let provider = self.provider;
        let start_dir = provider::provider_dir(provider).ok().filter(|d| d.exists());
        let dialog_title = format!("选择 {} 配置文件", provider.file_label());
        let window_handle = window.window_handle();

        cx.spawn(async move |weak, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move {
                    let mut dialog = rfd::FileDialog::new()
                        .set_title(dialog_title)
                        .add_filter("JSON 或加密备份", &["json", "dpapi"]);
                    if let Some(dir) = start_dir {
                        dialog = dialog.set_directory(dir);
                    }
                    dialog.pick_file().map(|path| crate::vault::open(&fs::read_to_string(path)?))
                })
                .await;

            if let Some(read_res) = picked {
                let _ = window_handle.update(cx, |_, window, cx| {
                    let _ = weak.update(cx, |this, cx| match read_res {
                        Ok(content) => this.apply_json_content(content, window, cx),
                        Err(err) => {
                            window.push_notification(
                                Notification::error(format!("读取失败：{err}")),
                                cx,
                            );
                        }
                    });
                });
            }
        })
        .detach();
    }

    fn load_from_current_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let disk = provider::read_disk_auth(self.provider);
        if let Some(raw) = disk.raw_json {
            self.apply_json_content(raw, window, cx);
        } else {
            let msg = disk.error.unwrap_or_else(|| {
                format!("本机未检测到 {}", self.provider.display_path())
            });
            window.push_notification(Notification::warning(msg), cx);
        }
    }

    fn paste_from_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            if text.trim().is_empty() {
                window.push_notification(Notification::warning("剪贴板内容为空"), cx);
            } else {
                self.apply_json_content(text, window, cx);
            }
        } else {
            window.push_notification(Notification::warning("剪贴板中没有文本"), cx);
        }
    }

    fn format_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.json_input.read(cx).value().to_string();
        match provider::parse_auth_json(self.provider, &raw) {
            Ok(meta) => self.apply_json_content(meta.pretty_json, window, cx),
            Err(err) => window.push_notification(Notification::error(err.to_string()), cx),
        }
    }
}

fn parse_json_preview(
    provider: AgentProvider,
    raw: &str,
) -> Option<Result<ParsedAuthMeta, String>> {
    if raw.trim().is_empty() {
        return None;
    }
    Some(provider::parse_auth_json(provider, raw).map_err(|e| e.to_string()))
}

impl Render for AccountFormView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = ApplePalette::for_mode(self.is_dark);
        let mono_font = cx.theme().mono_font_family.clone();
        let field_label = self.provider.file_label();

        v_flex()
            .w_full()
            .gap_4()
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_semibold()
                                    .text_color(p.label_primary)
                                    .ui_text("名称"),
                            )
                            .child(
                                h_flex()
                                    .h(px(36.))
                                    .px_2()
                                    .items_center()
                                    .rounded(px(9.))
                                    .bg(p.input_bg)
                                    .border_1()
                                    .border_color(p.input_border)
                                    .child(
                                        Input::new(&self.name_input)
                                            .w_full()
                                            .small()
                                            .appearance(false)
                                            .bordered(false),
                                    ),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_semibold()
                                    .text_color(p.label_primary)
                                    .ui_text("备注"),
                            )
                            .child(
                                h_flex()
                                    .h(px(36.))
                                    .px_2()
                                    .items_center()
                                    .rounded(px(9.))
                                    .bg(p.input_bg)
                                    .border_1()
                                    .border_color(p.input_border)
                                    .child(
                                        Input::new(&self.notes_input)
                                            .w_full()
                                            .small()
                                            .appearance(false)
                                            .bordered(false),
                                    ),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(type_scale::BODY))
                                    .font_semibold()
                                    .text_color(p.label_primary)
                                    .child(field_label),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .id("form-pick-file")
                                            .px_2p5()
                                            .h(px(28.))
                                            .flex()
                                            .items_center()
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .bg(p.system_blue_soft_bg)
                                            .text_size(px(type_scale::CAPTION))
                                            .font_medium()
                                            .text_color(p.system_blue_soft_text)
                                            .hover(move |s| s.bg(p.system_blue_soft_hover))
                                            .active(|s| s.opacity(0.78))
                                            .ui_text("选择文件")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.import_from_file(window, cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("form-load-disk")
                                            .px_2p5()
                                            .h(px(28.))
                                            .flex()
                                            .items_center()
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .bg(p.system_blue_soft_bg)
                                            .text_size(px(type_scale::CAPTION))
                                            .font_medium()
                                            .text_color(p.system_blue_soft_text)
                                            .hover(move |s| s.bg(p.system_blue_soft_hover))
                                            .active(|s| s.opacity(0.78))
                                            .ui_text("读取本机配置")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.load_from_current_disk(window, cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("form-paste")
                                            .px_2p5()
                                            .h(px(28.))
                                            .flex()
                                            .items_center()
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .bg(p.system_blue_soft_bg)
                                            .text_size(px(type_scale::CAPTION))
                                            .font_medium()
                                            .text_color(p.system_blue_soft_text)
                                            .hover(move |s| s.bg(p.system_blue_soft_hover))
                                            .active(|s| s.opacity(0.78))
                                            .ui_text("粘贴")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.paste_from_clipboard(window, cx);
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("form-format")
                                            .px_2p5()
                                            .h(px(28.))
                                            .flex()
                                            .items_center()
                                            .rounded(px(7.))
                                            .cursor_pointer()
                                            .bg(p.system_blue_soft_bg)
                                            .text_size(px(type_scale::CAPTION))
                                            .font_medium()
                                            .text_color(p.system_blue_soft_text)
                                            .hover(move |s| s.bg(p.system_blue_soft_hover))
                                            .active(|s| s.opacity(0.78))
                                            .ui_text("格式化")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.format_json(window, cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .overflow_hidden()
                            .px_2p5()
                            .py_2()
                            .rounded(px(10.))
                            .bg(p.code_bg)
                            .border_1()
                            .border_color(p.input_border)
                            .child(
                                Textarea::new(&self.json_input)
                                    .h(px(176.))
                                    .appearance(false)
                                    .bordered(false)
                                    .font_family(mono_font)
                                    .text_size(px(type_scale::CAPTION)),
                            ),
                    ),
            )
            .when_some(self.parsed_preview.clone(), |el, preview| {
                el.child(match preview {
                    Ok(meta) => {
                        let mut parts = vec![meta.auth_mode];
                        if let Some(email) = meta.email {
                            parts.push(email);
                        }
                        if let Some(plan) = meta.plan_type {
                            parts.push(plan);
                        }
                        if let Some(key) = meta.api_key_preview {
                            parts.push(key);
                        }
                        h_flex()
                            .w_full()
                            .px_3()
                            .py_2p5()
                            .rounded(px(9.))
                            .bg(p.system_green_soft_bg)
                            .border_1()
                            .border_color(p.system_green.opacity(0.24))
                            .items_center()
                            .gap_2()
                            .text_size(px(type_scale::CAPTION))
                            .font_medium()
                            .text_color(p.system_green_soft_text)
                            .child(Icon::new(IconName::CircleCheck).size(px(14.)))
                            .child(div().truncate().child(parts.join(" · ")))
                    }
                    Err(err) => h_flex()
                        .w_full()
                        .px_3()
                        .py_2p5()
                        .rounded(px(9.))
                        .bg(p.system_red_soft_bg)
                        .border_1()
                        .border_color(p.system_red.opacity(0.24))
                        .items_center()
                        .gap_2()
                        .text_size(px(type_scale::CAPTION))
                        .font_medium()
                        .text_color(p.system_red)
                        .child(Icon::new(IconName::CircleX).size(px(14.)))
                        .child(div().truncate().child(err)),
                })
            })
    }
}

// ---------- Add / Edit 2FA TOTP Form ----------

struct TotpFormView {
    name_input: Entity<InputState>,
    secret_input: Entity<InputState>,
    note_input: Entity<InputState>,
    parsed: Option<Result<ParsedTotpInput, String>>,
    is_dark: bool,
    _subscriptions: Vec<Subscription>,
}

impl TotpFormView {
    fn new(
        initial: Option<TotpDraft>,
        is_dark: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let init_name = initial.as_ref().map(|d| d.name.clone()).unwrap_or_default();
        let init_secret = initial
            .as_ref()
            .map(|d| d.secret.clone())
            .unwrap_or_default();
        let init_note = initial.as_ref().map(|d| d.note.clone()).unwrap_or_default();

        let name_input = cx.new(|cx| {
            let s = InputState::new(window, cx).placeholder("如 OpenAI");
            if init_name.is_empty() {
                s
            } else {
                s.default_value(init_name)
            }
        });

        let secret_input = cx.new(|cx| {
            let s = InputState::new(window, cx).placeholder("Base32 或 otpauth://");
            if init_secret.is_empty() {
                s
            } else {
                s.default_value(init_secret.clone())
            }
        });

        let note_input = cx.new(|cx| {
            let s = InputState::new(window, cx).placeholder("选填");
            if init_note.is_empty() {
                s
            } else {
                s.default_value(init_note)
            }
        });

        let parsed = parse_totp_preview(&init_secret);
        let sub = cx.subscribe(&secret_input, |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = state.read(cx).value().to_string();
                this.parsed = parse_totp_preview(&text);
                cx.notify();
            }
        });

        Self {
            name_input,
            secret_input,
            note_input,
            parsed,
            is_dark,
            _subscriptions: vec![sub],
        }
    }

    fn initial_focus_handle(&self, cx: &App) -> FocusHandle {
        self.name_input.focus_handle(cx)
    }

    fn draft(&self, cx: &App) -> TotpDraft {
        TotpDraft {
            name: self.name_input.read(cx).value().to_string(),
            secret: self.secret_input.read(cx).value().to_string(),
            note: self.note_input.read(cx).value().to_string(),
        }
    }

    fn paste_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
            let trimmed = text.trim().to_string();
            if trimmed.is_empty() {
                window.push_notification(Notification::warning("剪贴板为空"), cx);
                return;
            }
            let parsed = parse_totp_preview(&trimmed);
            if let Some(Ok(p)) = &parsed {
                if self.name_input.read(cx).value().trim().is_empty() {
                    if let Some(suggested) = &p.suggested_name {
                        self.name_input.update(cx, |s, cx| {
                            s.set_value(suggested.clone(), window, cx);
                        });
                    }
                }
            }
            self.secret_input.update(cx, |s, cx| {
                s.set_value(trimmed, window, cx);
            });
            self.parsed = parsed;
            cx.notify();
        } else {
            window.push_notification(Notification::warning("剪贴板中没有文本"), cx);
        }
    }
}

fn parse_totp_preview(raw: &str) -> Option<Result<ParsedTotpInput, String>> {
    if raw.trim().is_empty() {
        return None;
    }
    Some(totp::parse_totp_secret(raw).map_err(|e| e.to_string()))
}

impl Render for TotpFormView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = ApplePalette::for_mode(self.is_dark);
        let mono_font = cx.theme().mono_font_family.clone();

        v_flex()
            .w_full()
            .gap_4()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .font_semibold()
                            .text_color(p.label_secondary)
                            .ui_text("名称"),
                    )
                    .child(
                        h_flex()
                            .h(px(36.))
                            .px_2()
                            .items_center()
                            .rounded(px(9.))
                            .bg(p.input_bg)
                            .border_1()
                            .border_color(p.input_border)
                            .child(
                                Input::new(&self.name_input)
                                    .w_full()
                                    .small()
                                    .appearance(false)
                                    .bordered(false),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(type_scale::CAPTION))
                                    .font_semibold()
                                    .text_color(p.label_secondary)
                                    .ui_text("密钥"),
                            )
                            .child(
                                div()
                                    .id("totp-form-paste")
                                    .px_2p5()
                                    .h(px(28.))
                                    .flex()
                                    .items_center()
                                    .rounded(px(7.))
                                    .cursor_pointer()
                                    .bg(p.secondary_fill)
                                    .text_size(px(type_scale::CAPTION))
                                    .font_medium()
                                    .text_color(p.label_primary)
                                    .hover(move |s| s.bg(p.secondary_fill_hover))
                                    .active(|s| s.opacity(0.78))
                                    .ui_text("粘贴")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.paste_secret(window, cx);
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .h(px(36.))
                            .px_2()
                            .items_center()
                            .rounded(px(9.))
                            .bg(p.input_bg)
                            .border_1()
                            .border_color(p.input_border)
                            .child(
                                Input::new(&self.secret_input)
                                    .w_full()
                                    .small()
                                    .appearance(false)
                                    .bordered(false)
                                    .font_family(mono_font.clone()),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(type_scale::CAPTION))
                            .font_semibold()
                            .text_color(p.label_secondary)
                            .ui_text("备注"),
                    )
                    .child(
                        h_flex()
                            .h(px(36.))
                            .px_2()
                            .items_center()
                            .rounded(px(9.))
                            .bg(p.input_bg)
                            .border_1()
                            .border_color(p.input_border)
                            .child(
                                Input::new(&self.note_input)
                                    .w_full()
                                    .small()
                                    .appearance(false)
                                    .bordered(false),
                            ),
                    ),
            )
            .when_some(self.parsed.clone(), |el, parsed| {
                el.child(match parsed {
                    Ok(parsed) => {
                        match totp::generate_now(
                            &parsed.normalized_secret,
                            parsed.digits,
                            parsed.period,
                        ) {
                            Ok(c) => h_flex()
                                .w_full()
                                .px_3p5()
                                .py_3()
                                .rounded(px(10.))
                                .bg(p.system_green_soft_bg)
                                .border_1()
                                .border_color(p.system_green.opacity(0.24))
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .text_size(px(type_scale::CAPTION))
                                        .font_medium()
                                        .text_color(p.system_green_soft_text)
                                        .child(Icon::new(IconName::CircleCheck).size(px(15.)))
                                        .ui_text("实时预览"),
                                )
                                .child(
                                    h_flex()
                                        .items_baseline()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_lg()
                                                .font_bold()
                                                .font_family(mono_font.clone())
                                                .text_color(p.code_text_primary)
                                                .child(c.formatted_code),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(type_scale::CAPTION))
                                                .font_family(mono_font)
                                                .text_color(p.label_secondary)
                                                .child(format!("{}s", c.remaining_secs)),
                                        ),
                                )
                                .into_any_element(),
                            Err(e) => h_flex()
                                .w_full()
                                .px_3()
                                .py_2p5()
                                .rounded(px(9.))
                                .bg(p.system_red_soft_bg)
                                .border_1()
                                .border_color(p.system_red.opacity(0.24))
                                .items_center()
                                .gap_2()
                                .text_size(px(type_scale::CAPTION))
                                .font_medium()
                                .text_color(p.system_red)
                                .child(Icon::new(IconName::CircleX).size(px(14.)))
                                .child(div().truncate().ui_text(format!("校验失败：{e}")))
                                .into_any_element(),
                        }
                    }
                    Err(err) => h_flex()
                        .w_full()
                        .px_3()
                        .py_2p5()
                        .rounded(px(9.))
                        .bg(p.system_red_soft_bg)
                        .border_1()
                        .border_color(p.system_red.opacity(0.24))
                        .items_center()
                        .gap_2()
                        .text_size(px(type_scale::CAPTION))
                        .font_medium()
                        .text_color(p.system_red)
                        .child(Icon::new(IconName::CircleX).size(px(14.)))
                        .child(div().truncate().child(err))
                        .into_any_element(),
                })
            })
    }
}
