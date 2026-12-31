pub(crate) use crate::db::{Account, AccountDraft, Database, TotpDraft, TotpEntry};
pub(crate) use crate::palette::{self, ApplePalette};
pub(crate) use crate::provider::{self, AgentProvider, ParsedAuthMeta, ProviderDiskState};
pub(crate) use crate::quota::{self, AccountQuota, QuotaWindow};
pub(crate) use crate::totp::{self, ParsedTotpInput};
pub(crate) use crate::ui::theme::typography::UiText;
pub(crate) use crate::{
    LOGO_2FA, LOGO_AGY, LOGO_CLAUDE_CODE, LOGO_CODEX, LOGO_OPENCODE, LOGO_OPENCODE_DARK,
};
pub(crate) use chrono::Utc;
pub(crate) use gpui_kit::assets::IconName as LucideIcon;
pub(crate) use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    notification::Notification,
    scroll::ScrollableElement as _,
    v_flex,
};
pub(crate) use gpui_kit::prelude::FluentBuilder as _;
pub(crate) use gpui_kit::*;
pub(crate) use std::cell::Cell;
pub(crate) use std::collections::{HashMap, HashSet};
pub(crate) use std::fs;
pub(crate) use std::rc::Rc;
pub(crate) use std::time::{Duration, Instant};

pub(crate) use crate::ui::pages::agent::{
    clean_display_name, render_agent_logo, render_agent_soft_badge, render_agent_solid_badge,
    tier_badge_colors,
};
use crate::ui::pages::{
    agy as agy_page, cli as cli_page, migration, schedule::SchedulePage, settings, trigger,
    usage as usage_page,
};
const SETTING_THEME_MODE: &str = "theme_mode";
pub(crate) const SETTING_PREVENT_SLEEP: &str = "prevent_sleep";
pub(crate) const SETTING_CLOSE_TO_TRAY: &str = "close_to_tray";
pub(crate) const SIDEBAR_WIDTH: f32 = 196.;

// Keep text sizes independent of the rem scale used for spacing and controls.
pub(crate) mod type_scale {
    pub const PAGE_TITLE: f32 = 24.;
    pub const NAV: f32 = 15.;
    pub const NAV_ICON: f32 = 19.;
    pub const BODY: f32 = 14.;
    pub const CAPTION: f32 = 13.;
    pub const BADGE: f32 = 12.;
}
pub(crate) const QUOTA_REFRESH_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub(crate) struct CachedQuota {
    pub(crate) content_hash: String,
    pub(crate) quota: Option<AccountQuota>,
    pub(crate) requested_at: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NavPage {
    Agent(AgentProvider),
    Usage,
    Totp,
    Schedule,
    Trigger,
    Cli,
    Migration,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AccountFilter {
    All,
    Primary,
    Secondary,
}

pub struct CodeShiftApp {
    pub(crate) db: Database,
    pub(crate) schedule: SchedulePage,
    pub(crate) trigger: trigger::Page,
    pub(crate) migration: migration::Page,
    pub(crate) usage: usage_page::Page,
    pub(crate) update: settings::UpdateState,
    pub(crate) cli: cli_page::Page,
    pub(crate) agy: agy_page::Page,
    pub(crate) sidebar: crate::ui::sidebar::SidebarState,
    pub(crate) page: NavPage,
    pub(crate) last_agent: AgentProvider,
    pub(crate) sidebar_open: bool,
    pub(crate) accounts_by_provider: HashMap<AgentProvider, Vec<Account>>,
    pub(crate) disk_by_provider: HashMap<AgentProvider, ProviderDiskState>,
    pub(crate) quotas: HashMap<i64, CachedQuota>,
    pub(crate) codex_busy: Option<i64>,
    pub(crate) codex_verified: Option<String>,
    pub(crate) codex_failed: Option<i64>,
    pub(crate) codex_notice: Option<String>,
    pub(crate) quota_inflight: HashSet<i64>,
    pub(crate) totps: Vec<TotpEntry>,
    pub(crate) revealed_totps: HashSet<i64>,
    pub(crate) search_input: Entity<InputState>,
    pub(crate) search_query: String,
    pub(crate) filter: AccountFilter,
    pub(crate) is_dark: bool,
    pub(crate) autostart: bool,
    pub(crate) close_to_tray: bool,
    pub(crate) prevent_sleep: bool,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
    _ticker: Task<()>,
}

impl CodeShiftApp {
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
            Some("settings") => NavPage::Settings,
            Some("usage") => NavPage::Usage,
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
            NavPage::Usage
            | NavPage::Totp
            | NavPage::Schedule
            | NavPage::Trigger
            | NavPage::Migration
            | NavPage::Cli
            | NavPage::Settings => AgentProvider::Codex,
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

        let autostart = if quota::is_demo_mode() {
            false
        } else {
            crate::core::services::system::is_autostart_enabled()
        };
        let close_to_tray = db
            .get_setting(SETTING_CLOSE_TO_TRAY)
            .map(|v| v != "0")
            .unwrap_or(true);
        let prevent_sleep = db
            .get_setting(SETTING_PREVENT_SLEEP)
            .map(|v| v == "1")
            .unwrap_or(false);
        if prevent_sleep && !quota::is_demo_mode() {
            let _ = crate::core::services::system::set_prevent_sleep(true);
        }
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        let act_sub = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                if !window.has_active_dialog(cx)
                    && !this.focus_handle.contains_focused(window, cx)
                {
                    this.focus_handle.focus(window, cx);
                }
                this.maybe_auto_check_updates(Duration::from_secs(60), cx);
            }
        });
        let sidebar = crate::ui::sidebar::SidebarState::load(&db);
        let mut app = Self {
            migration: migration::Page::default(),
            usage: usage_page::Page::default(),
            update: settings::UpdateState::default(),
            trigger: trigger::Page::new(&db),
            agy: agy_page::Page::new(window,cx),cli: cli_page::Page::new(&db, window, cx),
            schedule: SchedulePage::new(window, cx),
            sidebar,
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
            autostart,
            close_to_tray,
            prevent_sleep,
            focus_handle,
            _subscriptions: vec![sub, act_sub],
            _ticker: ticker,
        };
        if let Err(err) = app.db.recover_jobs() {
            app.schedule.error = err.to_string();
        }
        if start_page == NavPage::Migration { app.scan_storage(cx); }
        if start_page == NavPage::Usage { app.scan_usage(false, cx); }
        if start_page == NavPage::Schedule {
            app.load_sessions(cx);
        }
        if let NavPage::Agent(agent) = start_page {
            app.refresh_quotas_for(agent, cx);if agent==AgentProvider::Agy{app.poll_agy(cx);}
        }
        if let Some(acc) = app.matched_active_account(AgentProvider::Codex).cloned() {
            app.sync_codex(acc, false, cx);
        }
        if !quota::is_demo_mode() {
            cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(1500))
                    .await;
                loop {
                    let alive = weak
                        .update(cx, |this, cx| {
                            this.maybe_auto_check_updates(Duration::from_secs(300), cx);
                        })
                        .is_ok();
                    if !alive {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_secs(300))
                        .await;
                }
            })
            .detach();
        }
        app
    }

    /// Visual-QA only: open a given dialog / state from `CODESWITCHER_OPEN` without any mouse input.
    fn debug_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let what = std::env::var("CODESWITCHER_OPEN").unwrap_or_default();
        let active_agent = match self.page {
            NavPage::Agent(p) => p,
            NavPage::Usage
            | NavPage::Totp
            | NavPage::Schedule
            | NavPage::Trigger
            | NavPage::Migration
            | NavPage::Cli
            | NavPage::Settings => self.last_agent,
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
            "schedule_editor" => {
                self.show_editor(window, cx);
                cx.notify();
            }
            "schedule_picker" => {
                self.show_editor(window, cx);
                self.schedule.choosing = true;
                cx.notify();
            }
            "migration_cards" => {
                self.migration.set_demo_cards();
                cx.notify();
            }
            "migration_blocked" => {
                self.migration.set_demo_review(false);
                cx.notify();
            }
            "migration_moving" => {
                self.migration.set_demo_review(true);
                cx.notify();
            }
            "update_available" => {
                self.update.set_demo(false);
                cx.notify();
            }
            "update_downloading" => {
                self.update.set_demo(true);
                cx.notify();
            }
            _ => {}
        }
    }

    pub(crate) fn palette(&self) -> ApplePalette {
        ApplePalette::for_mode(self.is_dark)
    }

    pub(crate) fn accounts_for(&self, provider: AgentProvider) -> &[Account] {
        self.accounts_by_provider
            .get(&provider)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub(crate) fn disk_for(&self, provider: AgentProvider) -> &ProviderDiskState {
        self.disk_by_provider
            .get(&provider)
            .expect("all providers initialized")
    }

    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn set_page(&mut self, page: NavPage, cx: &mut Context<Self>) {
        if self.migration.moving { return; }
        if self.page != page {
            if page == NavPage::Settings { self.refresh_settings_state(); }
            if page == NavPage::Migration { self.scan_storage(cx); }
            if page == NavPage::Usage { self.scan_usage(false, cx); }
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

    pub(crate) fn quota_for(&self, account: &Account) -> Option<&AccountQuota> {
        let cached = self.quotas.get(&account.id)?;
        if cached.content_hash != account.content_hash {
            return None;
        }
        cached.quota.as_ref().filter(|q| !q.is_empty())
    }

    pub(crate) fn refresh_quotas_for(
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

    pub(crate) fn set_theme_mode(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_dark == dark {
            return;
        }
        self.is_dark = dark;
        palette::apply_theme(dark, Some(window), cx);
        crate::core::services::tray::set_dark_mode(dark);
        let _ = self
            .db
            .set_setting(SETTING_THEME_MODE, if dark { "dark" } else { "light" });
        cx.notify();
    }

    pub(crate) fn set_filter(&mut self, filter: AccountFilter, cx: &mut Context<Self>) {
        if self.filter != filter {
            self.filter = filter;
            cx.notify();
        }
    }

    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        cx.notify();
    }

    fn handle_shortcut(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            if self.page == NavPage::Migration && self.review_open() {
                self.cancel_review(cx);
                return;
            }
            if self.page == NavPage::Cli && self.cli_modal_open() {
                self.close_cli(cx);
                return;
            }
            if self.page == NavPage::Schedule && self.schedule.confirming.is_some() {
                self.schedule.confirming = None;
                cx.notify();
                return;
            }
            if self.page == NavPage::Schedule && self.schedule.editing {
                self.close_picker_or_editor(cx);
                return;
            }
            if window.has_active_dialog(cx) {
                window.close_dialog(cx);
                return;
            }
            if !quota::is_demo_mode() {
                if self.close_to_tray {
                    crate::core::services::tray::hide_main_window();
                } else {
                    crate::core::services::tray::shutdown();
                    window.remove_window();
                }
            }
            return;
        }
        if self.page == NavPage::Cli && self.cli_modal_open() {
            return;
        }
        if self.page == NavPage::Schedule
            && (self.schedule.confirming.is_some() || self.schedule.editing)
        {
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
            "9" => self.set_page(NavPage::Usage, cx),
            "7" => self.set_page(NavPage::Cli, cx),
            "6" => self.set_page(NavPage::Trigger, cx),
            "5" => self.set_page(NavPage::Schedule, cx),
            "4" => self.set_page(NavPage::Totp, cx),
            "," => self.set_page(NavPage::Settings, cx),
            "b" => self.toggle_sidebar(cx),
            "f" if !matches!(self.page, NavPage::Usage | NavPage::Trigger | NavPage::Migration | NavPage::Cli | NavPage::Settings) => {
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
                NavPage::Usage | NavPage::Migration | NavPage::Trigger | NavPage::Settings => {},
                NavPage::Schedule => self.show_editor(window, cx),
                NavPage::Totp => self.open_totp_dialog(None, None, window, cx),
            },
            _ => {}
        }
    }

    pub(crate) fn is_account_active(&self, provider: AgentProvider, account: &Account) -> bool {
        self.disk_for(provider).matches_hash(&account.content_hash)
    }

    pub(crate) fn matched_active_account(&self, provider: AgentProvider) -> Option<&Account> {
        let disk = self.disk_for(provider);
        self.accounts_for(provider)
            .iter()
            .find(|a| disk.matches_hash(&a.content_hash))
    }

    pub(crate) fn sync_codex(&mut self, account: Account, write: bool, cx: &mut Context<Self>) {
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

    pub(crate) fn switch_to_account(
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

    pub(crate) fn copy_account_json(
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

    pub(crate) fn mode_counts(&self, provider: AgentProvider) -> (usize, usize, usize) {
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

    pub(crate) fn filtered_accounts(&self, provider: AgentProvider) -> Vec<Account> {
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

    pub(crate) fn filtered_totps(&self) -> Vec<TotpEntry> {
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

}

impl Render for CodeShiftApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let pane_width = f32::from(window.viewport_size().width)
            - if self.sidebar_open { SIDEBAR_WIDTH } else { 0. };
        let page_content: AnyElement = match self.page {
            NavPage::Agent(AgentProvider::Agy) => self.render_agy(pane_width, cx).into_any_element(),
            NavPage::Agent(agent) => self.render_agent_page(agent, pane_width, cx).into_any_element(),
            NavPage::Migration => self.render_storage(f32::from(window.viewport_size().height) < 620., cx).into_any_element(),
            NavPage::Usage => self.render_usage(pane_width, cx).into_any_element(),
            NavPage::Cli => self.render_cli(cx).into_any_element(),
            NavPage::Trigger => self.render_trigger(cx).into_any_element(),
            NavPage::Schedule => self.render_schedule(pane_width, f32::from(window.viewport_size().height), cx).into_any_element(),
            NavPage::Totp => self.render_totp_page(pane_width, cx).into_any_element(),
            NavPage::Settings => self.render_settings_page(cx).into_any_element(),
        };

        h_flex()
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .font(palette::ui_font())
            .bg(p.canvas_bg)
            .text_color(p.label_primary)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_shortcut(event, window, cx);
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.handle_sidebar_mouse_move(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.handle_sidebar_mouse_up(cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.handle_sidebar_mouse_up(cx);
                }),
            )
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

