use crate::db::{Account, Database};
use crate::provider::AgentProvider;
use crate::quota;
use chrono::{Local, Utc};
use rusqlite::params;
use std::{
    fs,
    os::windows::process::CommandExt,
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

pub fn default_minute(db: &Database) -> i64 {
    db.get_setting(setting())
        .and_then(|v| v.parse().ok())
        .filter(|m| (0..1440).contains(m))
        .unwrap_or(420)
}
pub fn setting() -> &'static str {
    if quota::is_demo_mode() {
        "demo_trigger_minute"
    } else {
        "trigger_minute"
    }
}
pub fn time(m: i64) -> String {
    let m = m.rem_euclid(1440);
    format!("{:02}:{:02}", m / 60, m % 60)
}
pub fn eligible(a: &Account) -> bool {
    a.provider == "codex"
        && (a.auth_mode.eq_ignore_ascii_case("chatgpt")
            || a.auth_mode.eq_ignore_ascii_case("oauth"))
        && a.plan_type
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case("plus"))
        && quota::supports_quota(AgentProvider::Codex, &a.auth_json)
}
pub const WINDOW: i64 = 5 * 3600;
pub const GRACE: i64 = 60;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Cycle {
    pub reset: i64,
    pub verified: bool,
    pub attempted: i64,
    pub revision: i64,
}

#[derive(Clone, Copy)]
pub struct Clock {
    pub now: i64,
    pub midnight: i64,
    pub first: i64,
    pub tomorrow: i64,
    pub next_first: i64,
}
impl Clock {
    pub fn local(minute: i64) -> Self {
        use chrono::TimeZone;
        let now = Local::now();
        let date = now.date_naive();
        let at = |day: chrono::NaiveDate, m: i64| {
            let naive = day
                .and_hms_opt((m / 60) as u32, (m % 60) as u32, 0)
                .unwrap();
            // A local clock change may skip the configured minute.
            (0..=180)
                .find_map(|n| {
                    Local
                        .from_local_datetime(&(naive + chrono::Duration::minutes(n)))
                        .earliest()
                })
                .map_or_else(|| now.timestamp(), |d| d.timestamp())
        };
        let next = date.succ_opt().unwrap();
        Self {
            now: now.timestamp(),
            midnight: at(date, 0),
            first: at(date, minute),
            tomorrow: at(next, 0),
            next_first: at(next, minute),
        }
    }
    pub fn next(self, c: Cycle) -> i64 {
        // Only a window opened today replaces today's initial time. Never
        // interrupt a window still running from yesterday.
        let after = c.reset + GRACE;
        let due = if c.reset - WINDOW >= self.midnight {
            after
        } else {
            self.first.max(after)
        };
        if due >= self.tomorrow {
            self.next_first.max(due)
        } else {
            due
        }
    }
    pub fn should_probe_early(self, c: Cycle) -> bool {
        c.verified
            && c.reset > self.now
            && c.reset - WINDOW >= self.midnight
            && self.now >= c.attempted + 120
    }
}

impl Database {
    pub fn enable_daily(&self, a: &Account, on: bool) -> anyhow::Result<()> {
        anyhow::ensure!(eligible(a), "仅支持 Codex Plus");
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("INSERT INTO daily_triggers(account,demo,enabled,fingerprint) VALUES(?,?,?,?)
            ON CONFLICT(account,demo) DO UPDATE SET enabled=excluded.enabled,fingerprint=excluded.fingerprint",
            params![a.id,quota::is_demo_mode(),on,a.content_hash])?;
        tx.execute("INSERT INTO trigger_cycles(account,demo,fingerprint) VALUES(?,?,?)
            ON CONFLICT(account,demo) DO UPDATE SET revision=revision+1,fingerprint=excluded.fingerprint,
            reset_ts=CASE WHEN fingerprint=excluded.fingerprint THEN reset_ts ELSE 0 END,
            attempted=CASE WHEN fingerprint=excluded.fingerprint THEN attempted ELSE 0 END,
            verified=CASE WHEN fingerprint=excluded.fingerprint THEN verified ELSE 0 END,
            result=CASE WHEN fingerprint=excluded.fingerprint THEN result END",
            params![a.id,quota::is_demo_mode(),a.content_hash])?;
        tx.commit()?;
        Ok(())
    }
    pub fn trigger_cycle(&self, a: &Account) -> rusqlite::Result<Option<(Cycle, Option<String>)>> {
        use rusqlite::OptionalExtension;
        self.conn.query_row("SELECT reset_ts,verified,attempted,revision,c.result FROM trigger_cycles c
            JOIN daily_triggers d USING(account,demo,fingerprint) JOIN accounts a ON a.id=c.account
            WHERE c.account=? AND c.demo=? AND c.fingerprint=? AND d.enabled=1 AND a.content_hash=c.fingerprint",
            params![a.id,quota::is_demo_mode(),a.content_hash],|r|Ok((Cycle{reset:r.get(0)?,verified:r.get(1)?,attempted:r.get(2)?,revision:r.get(3)?},r.get(4)?))).optional()
    }
    // The version check makes a window claim atomic across processes, toggles and stale probes.
    pub fn save_cycle(&self, a: &Account, c: Cycle, result: Option<&str>) -> rusqlite::Result<bool> {
        Ok(self.conn.execute("UPDATE trigger_cycles SET reset_ts=?1,verified=?2,attempted=?3,revision=revision+1,result=COALESCE(?4,result)
            WHERE account=?5 AND demo=?6 AND fingerprint=?7 AND revision=?8
            AND EXISTS(SELECT 1 FROM daily_triggers d JOIN accounts a ON a.id=d.account
            WHERE d.account=?5 AND d.demo=?6 AND d.enabled=1 AND d.fingerprint=?7 AND a.content_hash=?7)",
            params![c.reset,c.verified,c.attempted,result,a.id,quota::is_demo_mode(),a.content_hash,c.revision])?==1)
    }
}
// A reset timestamp can be a moving placeholder while the account is idle.
// A full percentage alone does not prove that a five-hour window ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Observation {
    Empty,
    Rolling(i64),
    Active(i64),
    Unknown,
}

pub fn observe_window(v: &serde_json::Value, now: i64) -> Observation {
    use Observation::*;
    if v["plan_type"]
        .as_str()
        .is_none_or(|p| !p.eq_ignore_ascii_case("plus"))
        || v.pointer("/rate_limit/allowed").and_then(|x| x.as_bool()) != Some(true)
        || v.pointer("/rate_limit/limit_reached")
            .and_then(|x| x.as_bool())
            == Some(true)
        || v.pointer("/rate_limit/secondary_window/used_percent")
            .and_then(|x| x.as_f64())
            .is_some_and(|v| v >= 100.)
    {
        return Unknown;
    }
    let Some(w) = v.pointer("/rate_limit/primary_window") else {
        return Unknown;
    };
    if w.is_null() {
        return Empty;
    }
    if w["limit_window_seconds"].as_i64() != Some(18000) {
        return Unknown;
    }
    let Some(used) = w["used_percent"]
        .as_f64()
        .filter(|u| (0.0..=100.0).contains(u))
    else {
        return Unknown;
    };
    if used == 0.
        && w["reset_after_seconds"].as_i64().is_some_and(|t| t > 0)
        && reset_at(v).is_none_or(|t| t <= now)
    {
        return Unknown;
    }
    match reset_at(v) {
        Some(t) if used == 0. && t <= now && t >= 0 => Empty,
        Some(t) if used == 0. && t.abs_diff(now + 18000) <= 5 => Rolling(t),
        Some(t) if t > now && t <= now + 18090 => Active(t),
        None if used == 0.
            && w.get("reset_at").is_some_and(|x| x.is_null())
            && w["reset_after_seconds"].as_i64() == Some(0) =>
        {
            Empty
        }
        _ => Unknown,
    }
}
pub fn can_recover(first: Observation, second: Observation, deadline: i64, now: i64) -> bool {
    now < deadline
        && match (first, second) {
            (Observation::Empty, Observation::Empty) => true,
            (Observation::Rolling(a), Observation::Rolling(b)) => b >= a + 6 && b > deadline + 90,
            _ => false,
        }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Wait,
    Track(i64),
    Send,
    Recover,
    Unavailable,
}
pub fn decide(clock: Clock, c: Cycle, first: Observation, second: Observation) -> Action {
    use Observation::*;
    match second {
        Active(reset) => Action::Track(reset),
        Unknown => Action::Unavailable,
        _ if clock.should_probe_early(c) && can_recover(first, second, c.reset, clock.now) => {
            Action::Recover
        }
        _ if clock.now < clock.next(c) => Action::Wait,
        Empty if first == Empty => Action::Send,
        Rolling(b) if matches!(first,Rolling(a) if b>=a+6) => Action::Send,
        _ => Action::Wait,
    }
}

pub fn check_usage(a: &Account, c: Cycle, minute: i64) -> Option<(Action, serde_json::Value)> {
    let mut v = quota::codex_usage(&a.auth_json)?;
    let clock = Clock::local(minute);
    let first = observe_window(&v, clock.now);
    // Even a fully used window has a real deadline. Track it while blocked,
    // without treating the account as eligible for a model request.
    if first == Observation::Unknown
        && v["plan_type"]
            .as_str()
            .is_some_and(|p| p.eq_ignore_ascii_case("plus"))
        && v.pointer("/rate_limit/primary_window/used_percent")
            .and_then(|x| x.as_f64())
            == Some(100.)
        && let Some(t) = reset_at(&v).filter(|t| *t > clock.now && *t <= clock.now + WINDOW)
    {
        return Some((Action::Track(t), v));
    }
    // If launched during the one-minute grace period, honor the just-expired
    // timestamp even if this window was not observed while the app was open.
    if first == Observation::Empty
        && let Some(t) = reset_at(&v).filter(|t| *t > c.reset && *t + GRACE > clock.now)
    {
        return Some((Action::Track(t), v));
    }
    if matches!(first, Observation::Empty | Observation::Rolling(_))
        && (clock.should_probe_early(c)
            || (matches!(first, Observation::Rolling(_)) && clock.now >= clock.next(c)))
    {
        thread::sleep(Duration::from_secs(12));
        v = quota::codex_usage(&a.auth_json)?;
        let checked = Clock::local(minute);
        let second = observe_window(&v, checked.now);
        return Some((decide(checked, c, first, second), v));
    }
    Some((decide(clock, c, first, first), v))
}
// Retain only a fixed diagnostic category, never CLI output or credentials.
#[derive(Default)]
pub struct Progress {
    started: bool,
    sent: bool,
    done: bool,
    failed: bool,
    reason: Option<&'static str>,
}

impl Progress {
    fn observe(&mut self, line: &str, json: bool) {
        if json {
            let Ok(event) = serde_json::from_str::<serde_json::Value>(line) else {
                return;
            };
            match event["type"].as_str() {
                Some("thread.started") => {
                    self.started = true;
                    return;
                }
                Some("turn.started") => {
                    self.sent = true;
                    self.reason = None;
                    return;
                }
                Some("turn.completed") => {
                    self.done = true;
                    return;
                }
                Some("turn.failed") => self.failed = true,
                Some("error") => {}
                _ => return,
            }
        }
        let msg = line.to_ascii_lowercase();
        let any = |keys: &[&str]| keys.iter().any(|k| msg.contains(k));
        let reason = if any(&[
            "401 unauthorized",
            "invalid_token",
            "token expired",
            "token has expired",
            "refresh_token_reused",
            "login required",
            "not logged in",
        ]) {
            "登录失效，请更新凭证"
        } else if any(&[
            "routing discovery",
            "selected workspace",
            "workspace not found",
        ]) {
            "工作区连接失败"
        } else if any(&["429 too many", "usage limit", "rate limit exceeded"]) {
            "触发频率或额度受限"
        } else if any(&[
            "unexpected argument",
            "unrecognized option",
            "unknown feature",
        ]) {
            "CLI 版本不兼容"
        } else if !self.sent && msg.contains("failed to refresh available models") {
            "模型列表加载失败"
        } else if json
            && any(&[
                "reconnecting",
                "timed out",
                "connection",
                "stream disconnected",
                "network",
            ])
        {
            "网络连接超时"
        } else {
            return;
        };
        if json || self.reason.is_none() {
            self.reason = Some(reason)
        }
    }
    fn message(&self, timeout: bool) -> &'static str {
        self.reason
            .unwrap_or(match (timeout, self.started, self.sent) {
                (false, _, _) => "CLI 执行失败",
                (true, _, true) => "等待模型回复超时",
                (true, true, _) => "会话初始化超时",
                _ => "CLI 启动超时",
            })
    }
}

pub fn reset_at(usage: &serde_json::Value) -> Option<i64> {
    let w = usage.pointer("/rate_limit/primary_window")?;
    if w["limit_window_seconds"].as_i64() != Some(18000) {
        return None;
    }
    w["reset_at"].as_i64()
}
pub fn window_started(before: Option<i64>, after: Option<i64>, start: i64, now: i64) -> bool {
    after.is_some_and(|t| Some(t) != before && (start - 90..=now + 90).contains(&(t - 18000)))
}

// This isolated CLI ignores the user's config. Select a dedicated HTTP-only
// provider here so the initial request and retries use the same transport.
const HTTP_PROVIDER: &str = r#"model_providers.openai_http={name="OpenAI",wire_api="responses",requires_openai_auth=true,supports_websockets=false}"#;

pub fn isolated_request(
    a: &Account,
    checked: Option<serde_json::Value>,
) -> anyhow::Result<(&'static str, Option<i64>)> {
    use anyhow::{Context, ensure};
    ensure!(eligible(a), "账号不符合条件");
    if quota::is_demo_mode() {
        return Ok(("已模拟", None));
    }
    let usage = checked
        .or_else(|| quota::codex_usage(&a.auth_json))
        .context("无法核实套餐，请检查登录")?;
    ensure!(
        usage["plan_type"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("plus")),
        "未确认 Plus，已跳过"
    );
    ensure!(
        usage
            .pointer("/rate_limit/allowed")
            .and_then(|v| v.as_bool())
            != Some(false),
        "额度不足，已跳过"
    );
    // Never let the temporary CLI rotate the saved account's refresh token.
    let raw: serde_json::Value = serde_json::from_str(&a.auth_json)?;
    let t = &raw["tokens"];
    let auth = serde_json::json!({"auth_mode":"chatgpt","tokens":{
        "access_token":t["access_token"],"id_token":t["id_token"],"account_id":t["account_id"],"refresh_token":""
    },"last_refresh":Utc::now().to_rfc3339()});
    let dir = tempfile::Builder::new().prefix("codeswitcher-").tempdir()?;
    let home = dir.path().join("home");
    let work = dir.path().join("work");
    fs::create_dir(&home)?;
    fs::create_dir(&work)?;
    fs::write(home.join("auth.json"), serde_json::to_vec(&auth)?)?;
    let mut cmd = crate::scheduler::program(AgentProvider::Codex)?;
    let requested = Utc::now().timestamp();
    let mut child = cmd
        .env("CODEX_HOME", &home)
        .env_remove("OPENAI_API_KEY")
        .env_remove("CODEX_API_KEY")
        .env_remove("CODEX_THREAD_ID")
        .current_dir(&work)
        .args([
            "--no-daemon",
            "exec",
            "--ephemeral",
            "--json",
            "--disable",
            "apps",
            "--disable",
            "plugins",
            "-c",
            "model_reasoning_effort=\"low\"",
            "--ignore-user-config",
            "-c",
            r#"model_provider="openai_http""#,
            "-c",
            HTTP_PROVIDER,
            "--skip-git-repo-check",
            "--sandbox",
            "read-only",
            "Reply only OK. Do not use tools.",
        ])
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("无法启动 Codex")?;
    use std::io::{BufRead, BufReader, Read};
    use std::sync::{Arc, Mutex};
    let state = Arc::new(Mutex::new(Progress::default()));
    let pipes: [Box<dyn Read + Send>; 2] = [
        Box::new(child.stdout.take().unwrap()),
        Box::new(child.stderr.take().unwrap()),
    ];
    let readers = pipes
        .into_iter()
        .enumerate()
        .map(|(i, pipe)| {
            let state = state.clone();
            thread::spawn(move || {
                for line in BufReader::new(pipe)
                    .lines()
                    .map_while(std::result::Result::ok)
                {
                    state.lock().unwrap().observe(&line, i == 0);
                }
            })
        })
        .collect::<Vec<_>>();
    let start = Instant::now();
    let mut completed_at = None;
    let timeout = loop {
        if child.try_wait()?.is_some() {
            break false;
        }
        if state.lock().unwrap().done {
            completed_at.get_or_insert_with(Instant::now);
        }
        let expired = start.elapsed() >= Duration::from_secs(180);
        if expired || completed_at.is_some_and(|t| t.elapsed() >= Duration::from_secs(3)) {
            let _ = child.kill();
            let _ = child.wait();
            break expired;
        }
        thread::sleep(Duration::from_millis(150));
    };
    // A subprocess may inherit pipe handles. Never block the scheduler on join.
    let drain = Instant::now();
    while readers.iter().any(|r| !r.is_finished()) && drain.elapsed() < Duration::from_secs(1) {
        thread::sleep(Duration::from_millis(10));
    }
    let (done, check, reason) = {
        let progress = state.lock().unwrap();
        (
            progress.done && !progress.failed,
            progress.sent || timeout,
            progress.message(timeout),
        )
    };
    if done || check {
        // Check the quota endpoint even after a successful model response.
        for delay in [2, 6] {
            thread::sleep(Duration::from_secs(delay));
            if let Some(after) = quota::codex_usage(&a.auth_json) {
                let now = Utc::now().timestamp();
                if !matches!(observe_window(&after, now), Observation::Active(_)) {
                    continue;
                }
                if window_started(reset_at(&usage), reset_at(&after), requested, now) {
                    return Ok(("新窗口已确认", reset_at(&after)));
                }
                if done
                    && reset_at(&usage)
                        .zip(reset_at(&after))
                        .is_some_and(|(old, new)| old > now && old.abs_diff(new) <= 5)
                {
                    return Ok(("沿用已有窗口", reset_at(&after)));
                }
            }
        }
        if done {
            return Ok((
                "请求完成，窗口未确认",
                Some(
                    reset_at(&usage)
                        .filter(|v| *v > requested)
                        .unwrap_or(requested + 18000)
                        .min(requested + 18000),
                ),
            ));
        }
    }
    anyhow::bail!("{reason}")
}
#[cfg(test)]
mod tests {
    use crate::db::AccountDraft; use super::{Account, Database, default_minute, eligible, time};
    #[test]
    fn daily_trigger_uses_http_with_chatgpt_auth() {
        let config = super::HTTP_PROVIDER.parse::<toml::Table>().unwrap();
        let provider = &config["model_providers"]["openai_http"];
        assert_eq!(provider["supports_websockets"].as_bool(), Some(false));
        assert_eq!(provider["requires_openai_auth"].as_bool(), Some(true));
        assert_eq!(provider["wire_api"].as_str(), Some("responses"));
        assert!(provider.get("base_url").is_none());
    }
    #[test]
    fn progress_reports_only_known_categories() {
        let mut p = super::Progress::default();
        p.observe("failed to refresh available models: secret", false);
        assert_eq!(p.message(true), "模型列表加载失败");
        p.observe(r#"{"type":"turn.started"}"#, true);
        assert_eq!(p.message(true), "等待模型回复超时");
        p.observe(r#"{"type":"error","message":"Reconnecting... (selected workspace missing from routing discovery)"}"#,true);
        assert_eq!(p.message(true), "工作区连接失败");
        assert!(!p.done);
        p.observe(r#"{"type":"turn.completed","usage":{}}"#, true);
        assert!(p.done);
    }
    #[test]
    fn only_new_five_hour_windows_count() {
        assert!(super::window_started(None, Some(19000), 1000, 1180));
        assert!(!super::window_started(Some(19000), Some(19000), 1000, 1180));
        assert!(!super::window_started(None, Some(15000), 1000, 1180));
        assert!(!super::window_started(None, None, 1000, 1180));
    }
    fn clock(h: i64, m: i64) -> super::Clock {
        super::Clock {
            now: h * 3600 + m * 60,
            midnight: 0,
            first: 7 * 3600,
            tomorrow: 86400,
            next_first: 31 * 3600,
        }
    }
    #[test]
    fn manual_six_skips_seven_and_follows_each_window() {
        use super::{Action, Cycle, Observation::*, decide};
        let initial = Cycle::default();
        let end = 11 * 3600;
        assert_eq!(
            decide(clock(7, 0), initial, Active(end), Active(end)),
            Action::Track(end)
        );
        let c = Cycle {
            reset: end,
            verified: true,
            ..initial
        };
        assert_eq!(clock(6, 0).next(c), clock(11, 1).now);
        assert_eq!(decide(clock(11, 0), c, Empty, Empty), Action::Wait);
        assert_eq!(decide(clock(11, 1), c, Empty, Empty), Action::Send);
        let second = Cycle {
            reset: clock(16, 1).now,
            ..c
        };
        assert_eq!(clock(11, 1).next(second), clock(16, 2).now);
        assert_eq!(decide(clock(16, 2), second, Empty, Empty), Action::Send);
        assert_eq!(
            clock(16, 2).next(Cycle {
                reset: clock(21, 2).now,
                ..c
            }),
            clock(21, 3).now
        );
    }
    #[test]
    fn idle_morning_and_manual_restart_during_grace() {
        use super::{Action, Cycle, Observation::*, decide};
        let c = Cycle::default();
        assert_eq!(decide(clock(6, 59), c, Empty, Empty), Action::Wait);
        assert_eq!(decide(clock(7, 0), c, Empty, Empty), Action::Send);
        assert_eq!(
            decide(clock(7, 0), c, Rolling(43200), Rolling(43212)),
            Action::Send
        );
        let first = Cycle {
            reset: clock(12, 0).now,
            verified: true,
            ..c
        };
        assert_eq!(clock(7, 0).next(first), clock(12, 1).now);
        assert_eq!(
            decide(clock(12, 1), first, Empty, Active(61200)),
            Action::Track(61200)
        );
        assert_eq!(
            clock(12, 1).next(Cycle {
                reset: 61200,
                ..first
            }),
            clock(17, 1).now
        );
        assert_eq!(
            decide(clock(12, 1), first, Unknown, Unknown),
            Action::Unavailable
        );
        assert_eq!(
            decide(clock(12, 1), first, Rolling(61260), Rolling(61260)),
            Action::Wait
        );
        assert_eq!(decide(clock(8, 0), first, Empty, Empty), Action::Recover);
        assert_eq!(
            decide(
                clock(8, 0),
                Cycle {
                    verified: false,
                    ..first
                },
                Empty,
                Empty
            ),
            Action::Wait
        );
    }
    #[test]
    fn midnight_uses_new_daily_start_except_for_overlapping_windows() {
        use super::Cycle;
        let evening = Cycle {
            reset: clock(26, 3).now,
            ..Cycle::default()
        };
        assert_eq!(clock(21, 3).next(evening), clock(31, 0).now);
        let next = super::Clock {
            midnight: 86400,
            first: clock(31, 0).now,
            tomorrow: 172800,
            next_first: 198000,
            ..clock(25, 0)
        };
        assert_eq!(next.next(evening), clock(31, 0).now);
        assert_eq!(
            next.next(Cycle {
                reset: clock(35, 0).now,
                ..evening
            }),
            clock(35, 1).now
        );
        assert_eq!(
            super::Clock {
                first: clock(25, 0).now,
                ..next
            }
            .next(evening),
            clock(26, 4).now
        );
    }
    #[test]
    fn window_times_wrap() {
        assert_eq!(
            [time(420), time(720), time(1020)],
            ["07:00", "12:00", "17:00"]
        );
        assert_eq!(time(-15), "23:45");
        assert_eq!(time(1710), "04:30");
    }
    #[test]
    fn early_reset_requires_two_consistent_checks() {
        use super::{Observation::*, can_recover, observe_window};
        let sample = |reset: i64, used: f64| serde_json::json!({"plan_type":"plus","rate_limit":{"allowed":true,"primary_window":{"limit_window_seconds":18000,"used_percent":used,"reset_at":reset}}});
        let now = 8 * 3600;
        let deadline = 12 * 3600;
        let first = observe_window(&sample(now + 18000, 0.), now);
        let second = observe_window(&sample(now + 18012, 0.), now + 12);
        assert!(can_recover(first, second, deadline, now + 12));
        assert!(can_recover(Empty, Empty, deadline, now));
        assert!(!can_recover(Empty, Empty, deadline, deadline));
        assert!(!can_recover(
            first,
            observe_window(&sample(now + 18000, 0.), now + 12),
            deadline,
            now + 12
        ));
        assert!(!can_recover(
            first,
            observe_window(&sample(now + 18012, 1.), now + 12),
            deadline,
            now + 12
        ));
        assert!(!can_recover(Unknown, Empty, deadline, now));
        assert_eq!(observe_window(&sample(deadline, 0.), now), Active(deadline));
        assert_eq!(observe_window(&serde_json::json!({}), now), Unknown);
        let mut invalid = sample(0, 0.);
        invalid["rate_limit"]["primary_window"]["reset_after_seconds"] = 120.into();
        assert_eq!(observe_window(&invalid, now), Unknown);
        let mut cleared = sample(deadline, 0.);
        cleared["rate_limit"]["primary_window"] = serde_json::Value::Null;
        assert_eq!(observe_window(&cleared, now), Empty);
        cleared["rate_limit"]["allowed"] = false.into();
        assert_eq!(observe_window(&cleared, now), Unknown);
        cleared["rate_limit"]["allowed"] = true.into();
        cleared["plan_type"] = "free".into();
        assert_eq!(observe_window(&cleared, now), Unknown);
    }
    #[test]
    fn independent_cycles_persist_and_reject_duplicate_claims() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open_in_dir(dir.path().to_owned()).unwrap();
        let make = |name: &str| {
            use base64::Engine;
            let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(br#"{"https://api.openai.com/auth":{"chatgpt_plan_type":"plus"}}"#);
            let auth_json=serde_json::json!({"tokens":{"access_token":name,"id_token":format!("a.{claims}.c")}}).to_string();
            db.create_account(
                "codex",
                &AccountDraft {
                    name: name.into(),
                    notes: String::new(),
                    auth_json,
                },
            )
            .unwrap()
        };
        let mut a = make("one");
        let b = make("two");
        assert_eq!(default_minute(&db), 420);
        let read = |a: &Account| db.trigger_cycle(a).unwrap().map(|x| x.0);
        assert!(read(&a).is_none());
        db.enable_daily(&a, true).unwrap();
        let initial = read(&a).unwrap();
        assert!(read(&b).is_none());
        let sent = super::Cycle {
            reset: 43200,
            attempted: 25200,
            ..initial
        };
        assert!(db.save_cycle(&a, sent, Some("sent")).unwrap());
        assert!(!db.save_cycle(&a, sent, None).unwrap());
        let reopened = Database::open_in_dir(dir.path().to_owned()).unwrap();
        let saved = reopened.trigger_cycle(&a).unwrap().unwrap().0;
        assert_eq!(clock(9, 0).next(saved), clock(12, 1).now);
        assert!(!reopened.save_cycle(&a, sent, None).unwrap());
        assert!(
            db.save_cycle(
                &a,
                super::Cycle {
                    reset: 61260,
                    attempted: 43260,
                    ..saved
                },
                None
            )
            .unwrap()
        );
        assert_eq!(clock(13, 0).next(read(&a).unwrap()), clock(17, 2).now);
        let prior = read(&a).unwrap();
        db.enable_daily(&a, false).unwrap();
        assert!(read(&a).is_none());
        assert!(!db.save_cycle(&a, prior, None).unwrap());
        db.enable_daily(&a, true).unwrap();
        assert!(!db.save_cycle(&a, prior, None).unwrap());
        assert_eq!(read(&a).unwrap().reset, 61260);
        a.plan_type = Some("Pro".into());
        assert!(!eligible(&a));
        a.plan_type = Some("Plus".into());
        a.provider = "claude-code".into();
        assert!(!eligible(&a));
    }
}
