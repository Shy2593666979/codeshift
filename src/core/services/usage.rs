use crate::{codex, provider::AgentProvider, quota};
use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone, Utc};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TimeRange {
    Days7,
    Days30,
    All,
}

impl TimeRange {
    pub const ALL: [Self; 3] = [Self::Days7, Self::Days30, Self::All];

    pub fn label(self) -> &'static str {
        match self {
            Self::Days7 => "近 7 天",
            Self::Days30 => "近 30 天",
            Self::All => "全部",
        }
    }

    pub fn cutoff_date(self, today: NaiveDate) -> Option<NaiveDate> {
        match self {
            Self::Days7 => Some(today - Duration::days(6)),
            Self::Days30 => Some(today - Duration::days(29)),
            Self::All => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TokenCounts {
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
    pub reasoning: u64,
    pub cost_usd: f64,
    pub turns: u64,
}

impl TokenCounts {
    pub fn total_input(&self) -> u64 {
        self.input
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
    }

    pub fn total(&self) -> u64 {
        self.total_input().saturating_add(self.output)
    }

    pub fn cache_hit_rate(&self) -> Option<f64> {
        let input = self.total_input();
        if input == 0 {
            None
        } else {
            Some((self.cache_read as f64 / input as f64).clamp(0.0, 1.0))
        }
    }

    pub fn add_assign(&mut self, other: &Self) {
        self.input = self.input.saturating_add(other.input);
        self.cache_read = self.cache_read.saturating_add(other.cache_read);
        self.cache_write = self.cache_write.saturating_add(other.cache_write);
        self.output = self.output.saturating_add(other.output);
        self.reasoning = self.reasoning.saturating_add(other.reasoning);
        self.cost_usd += other.cost_usd;
        self.turns = self.turns.saturating_add(other.turns);
    }
}

#[derive(Debug, Clone)]
pub struct UsageBucket {
    pub date: NaiveDate,
    pub agent: AgentProvider,
    pub model: String,
    pub project: String,
    pub tokens: TokenCounts,
}

#[derive(Debug, Clone)]
pub struct UsageReport {
    pub buckets: Vec<UsageBucket>,
    pub sessions_by_day_agent: HashMap<(NaiveDate, AgentProvider), u64>,
}

#[derive(Debug, Clone)]
pub struct DailyPoint {
    pub date: NaiveDate,
    pub total: TokenCounts,
    pub codex: u64,
    pub claude: u64,
    pub opencode: u64,
    pub agy: u64,
    pub sessions: u64,
}

#[derive(Debug, Clone)]
pub struct ModelStat {
    pub agent: AgentProvider,
    pub model: String,
    pub tokens: TokenCounts,
}

#[derive(Debug, Clone)]
pub struct ProjectStat {
    pub agent: AgentProvider,
    pub name: String,
    pub tokens: TokenCounts,
}

pub const AGENT_ORDER: [AgentProvider; 4] = [
    AgentProvider::Codex,
    AgentProvider::ClaudeCode,
    AgentProvider::Agy,
    AgentProvider::OpenCode,
];

#[derive(Debug, Clone)]
pub struct AgentBreakdown {
    pub agent: AgentProvider,
    pub tokens: TokenCounts,
}

#[derive(Debug, Clone)]
pub struct FilteredUsage {
    pub total: TokenCounts,
    pub total_sessions: u64,
    pub daily: Vec<DailyPoint>,
    pub models: Vec<ModelStat>,
    pub projects: Vec<ProjectStat>,
    pub agents: Vec<AgentBreakdown>,
}

impl UsageReport {
    pub fn filter(&self, range: TimeRange, agent_filter: Option<AgentProvider>) -> FilteredUsage {
        let today = Local::now().date_naive();
        let cutoff = range.cutoff_date(today);

        let mut total = TokenCounts::default();
        let mut total_sessions = 0u64;

        let mut daily_map: BTreeMap<NaiveDate, DailyPoint> = BTreeMap::new();
        let mut model_map: HashMap<(AgentProvider, String), TokenCounts> = HashMap::new();
        let mut project_map: HashMap<(AgentProvider, String), TokenCounts> = HashMap::new();
        let mut agent_tokens: HashMap<AgentProvider, TokenCounts> = HashMap::new();

        // Pre-populate continuous day slots for 7-day and 30-day ranges so the chart has no date gaps.
        if let Some(start) = cutoff {
            let mut d = start;
            while d <= today {
                daily_map.insert(
                    d,
                    DailyPoint {
                        date: d,
                        total: TokenCounts::default(),
                        codex: 0,
                        claude: 0,
                        opencode: 0,
                        agy: 0,
                        sessions: 0,
                    },
                );
                d += Duration::days(1);
            }
        }

        for b in &self.buckets {
            if cutoff.is_some_and(|c| b.date < c) {
                continue;
            }
            agent_tokens
                .entry(b.agent)
                .or_default()
                .add_assign(&b.tokens);
            if agent_filter.is_some_and(|a| a != b.agent) {
                continue;
            }
            total.add_assign(&b.tokens);

            let dp = daily_map.entry(b.date).or_insert(DailyPoint {
                date: b.date,
                total: TokenCounts::default(),
                codex: 0,
                claude: 0,
                opencode: 0,
                agy: 0,
                sessions: 0,
            });
            dp.total.add_assign(&b.tokens);
            match b.agent {
                AgentProvider::Codex => dp.codex = dp.codex.saturating_add(b.tokens.total()),
                AgentProvider::ClaudeCode => dp.claude = dp.claude.saturating_add(b.tokens.total()),
                AgentProvider::OpenCode => {
                    dp.opencode = dp.opencode.saturating_add(b.tokens.total())
                }
                AgentProvider::Agy => dp.agy = dp.agy.saturating_add(b.tokens.total()),
            }

            model_map
                .entry((b.agent, b.model.clone()))
                .or_default()
                .add_assign(&b.tokens);
            if !b.project.is_empty() {
                project_map
                    .entry((b.agent, b.project.clone()))
                    .or_default()
                    .add_assign(&b.tokens);
            }
        }

        for (&(date, agent), &count) in &self.sessions_by_day_agent {
            if cutoff.is_some_and(|c| date < c) {
                continue;
            }
            if agent_filter.is_some_and(|a| a != agent) {
                continue;
            }
            total_sessions += count;
            if let Some(dp) = daily_map.get_mut(&date) {
                dp.sessions += count;
            }
        }

        // For "All", keep up to last 30 active/covered days in the bar chart so bars remain legible.
        let mut daily: Vec<DailyPoint> = daily_map.into_values().collect();
        if range == TimeRange::All && daily.len() > 30 {
            let keep_from = daily.len() - 30;
            daily = daily.split_off(keep_from);
        }

        let mut models: Vec<ModelStat> = model_map
            .into_iter()
            .map(|((agent, model), tokens)| ModelStat {
                agent,
                model,
                tokens,
            })
            .collect();
        models.sort_by(|a, b| {
            b.tokens
                .total()
                .cmp(&a.tokens.total())
                .then_with(|| a.model.cmp(&b.model))
        });

        let mut projects: Vec<ProjectStat> = project_map
            .into_iter()
            .map(|((agent, name), tokens)| ProjectStat {
                agent,
                name,
                tokens,
            })
            .collect();
        projects.sort_by(|a, b| {
            b.tokens
                .total()
                .cmp(&a.tokens.total())
                .then_with(|| a.name.cmp(&b.name))
        });

        let agents = AGENT_ORDER
            .into_iter()
            .map(|agent| AgentBreakdown {
                agent,
                tokens: agent_tokens.get(&agent).copied().unwrap_or_default(),
            })
            .collect();

        FilteredUsage {
            total,
            total_sessions,
            daily,
            models,
            projects,
            agents,
        }
    }
}

pub fn scan_all(cli_root: &Path) -> UsageReport {
    if quota::is_demo_mode() {
        return demo_report();
    }
    let mut bucket_map: HashMap<(NaiveDate, AgentProvider, String, String), TokenCounts> =
        HashMap::new();
    let mut sessions_by_day_agent: HashMap<(NaiveDate, AgentProvider), u64> = HashMap::new();

    scan_codex(cli_root, &mut bucket_map, &mut sessions_by_day_agent);
    scan_claude(&mut bucket_map, &mut sessions_by_day_agent);
    scan_opencode(&mut bucket_map, &mut sessions_by_day_agent);
    scan_agy(cli_root, &mut bucket_map, &mut sessions_by_day_agent);

    let buckets = bucket_map
        .into_iter()
        .map(|((date, agent, model, project), tokens)| UsageBucket {
            date,
            agent,
            model,
            project,
            tokens,
        })
        .collect();

    UsageReport {
        buckets,
        sessions_by_day_agent,
    }
}

// ---------- Formatting Helpers ----------

pub fn format_tokens(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.2}B", n as f64 / 1_000_000_000.0)
    } else if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub fn format_usd(cost: f64) -> String {
    if cost <= 0.0001 {
        "$0.00".to_string()
    } else if cost < 0.01 {
        format!("${cost:.4}")
    } else if cost < 100.0 {
        format!("${cost:.2}")
    } else if cost < 1000.0 {
        format!("${cost:.1}")
    } else {
        format!("${cost:.0}")
    }
}

// ---------- Model Pricing Table (USD per 1M tokens) ----------

#[derive(Clone, Copy)]
struct ModelPrice {
    input: f64,
    cache_read: f64,
    cache_write: f64,
    output: f64,
}

fn price_for_model(agent: AgentProvider, model: &str) -> ModelPrice {
    let m = model.to_ascii_lowercase();
    if m.contains("opus") {
        ModelPrice {
            input: 15.0,
            cache_read: 1.5,
            cache_write: 18.75,
            output: 75.0,
        }
    } else if m.contains("sonnet") {
        ModelPrice {
            input: 3.0,
            cache_read: 0.30,
            cache_write: 3.75,
            output: 15.0,
        }
    } else if m.contains("haiku") {
        ModelPrice {
            input: 0.80,
            cache_read: 0.08,
            cache_write: 1.0,
            output: 4.0,
        }
    } else if m.contains("o3-mini") || m.contains("o4-mini") || m.contains("gpt-5-mini") || m.contains("mini") {
        ModelPrice {
            input: 0.25,
            cache_read: 0.025,
            cache_write: 0.25,
            output: 2.0,
        }
    } else if m.contains("o3") || m.contains("o1") {
        ModelPrice {
            input: 2.0,
            cache_read: 0.50,
            cache_write: 2.0,
            output: 8.0,
        }
    } else if m.contains("gpt-5") || m.contains("gpt-6") || m.contains("codex") || m.contains("astra") {
        ModelPrice {
            input: 1.25,
            cache_read: 0.125,
            cache_write: 1.25,
            output: 10.0,
        }
    } else if m.contains("gpt-4.1") || m.contains("gpt-4o") {
        ModelPrice {
            input: 2.0,
            cache_read: 0.50,
            cache_write: 2.0,
            output: 8.0,
        }
    } else if m.contains("gemini")
        && (m.contains("flash") || m.contains("helium") || m.contains("hydrogen"))
    {
        ModelPrice {
            input: 0.15,
            cache_read: 0.0375,
            cache_write: 0.15,
            output: 0.60,
        }
    } else if m.contains("gemini") || m.contains("neon") || m.contains("carbon") {
        ModelPrice {
            input: 1.25,
            cache_read: 0.125,
            cache_write: 1.25,
            output: 10.0,
        }
    } else if m.contains("deepseek") {
        ModelPrice {
            input: 0.27,
            cache_read: 0.07,
            cache_write: 0.27,
            output: 1.10,
        }
    } else {
        match agent {
            AgentProvider::ClaudeCode => ModelPrice {
                input: 3.0,
                cache_read: 0.30,
                cache_write: 3.75,
                output: 15.0,
            },
            _ => ModelPrice {
                input: 1.25,
                cache_read: 0.125,
                cache_write: 1.25,
                output: 10.0,
            },
        }
    }
}

pub fn estimate_cost_usd(agent: AgentProvider, model: &str, t: &TokenCounts) -> f64 {
    let p = price_for_model(agent, model);
    const M: f64 = 1_000_000.0;
    (t.input as f64 / M) * p.input
        + (t.cache_read as f64 / M) * p.cache_read
        + (t.cache_write as f64 / M) * p.cache_write
        + (t.output as f64 / M) * p.output
}

// ---------- Path & Timestamp Helpers ----------

fn project_name_from_cwd(cwd: &str) -> String {
    let trimmed = cwd.trim().trim_end_matches(['/', '\\']);
    if trimmed.is_empty() {
        return String::new();
    }
    Path::new(trimmed)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(trimmed)
        .to_string()
}

fn parse_rfc3339_local_date(raw: &str) -> Option<NaiveDate> {
    let trimmed = raw.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.with_timezone(&Local).date_naive());
    }
    // SQLite / Go timestamps often separate date and time with a space:
    // "2026-12-30 08:22:52.20954+00:00"
    if trimmed.len() >= 19 && trimmed.as_bytes().get(10) == Some(&b' ') {
        let mut normalized = trimmed.to_string();
        normalized.replace_range(10..11, "T");
        if let Ok(dt) = DateTime::parse_from_rfc3339(&normalized) {
            return Some(dt.with_timezone(&Local).date_naive());
        }
    }
    if trimmed.len() >= 10 {
        if let Ok(d) = NaiveDate::parse_from_str(&trimmed[..10], "%Y-%m-%d") {
            return Some(d);
        }
    }
    None
}

fn parse_unix_ms_local_date(ms: i64) -> Option<NaiveDate> {
    let secs = if ms > 1_000_000_000_000 { ms / 1000 } else { ms };
    Utc.timestamp_opt(secs, 0)
        .single()
        .map(|dt| dt.with_timezone(&Local).date_naive())
}

fn collect_files_recursive(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            collect_files_recursive(&path, ext, out);
        } else if ft.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(ext))
        {
            out.push(path);
        }
    }
}

fn file_mtime_date(path: &Path) -> NaiveDate {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .map(|st| DateTime::<Local>::from(st).date_naive())
        .unwrap_or_else(|| Local::now().date_naive())
}

// ---------- Codex Scanner ----------

fn codex_session_roots(cli_root: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    let mut push_dir = |dir: PathBuf| {
        let sessions = dir.join("sessions");
        if sessions.is_dir() {
            let key = fs::canonicalize(&sessions).unwrap_or_else(|_| sessions.clone());
            if seen.insert(key) {
                roots.push(sessions);
            }
        }
    };

    if let Ok(primary) = codex::codex_dir() {
        push_dir(primary);
    }
    if let Some(home) = dirs::home_dir() {
        push_dir(home.join(".codex"));
        if let Ok(entries) = fs::read_dir(&home) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with(".codex-")
                    && !name.contains(".codeshift-")
                    && !name.contains(".codeswitcher-")
                {
                    push_dir(entry.path());
                }
            }
        }
    }
    let profiles = cli_root.join("profiles");
    if let Ok(entries) = fs::read_dir(&profiles) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                push_dir(entry.path());
            }
        }
    }
    roots
}

#[derive(Default, Clone, Copy)]
struct CodexRawTotal {
    input: u64,
    cached_input: u64,
    cache_write: u64,
    output: u64,
    reasoning: u64,
    total: u64,
}

fn parse_codex_usage_obj(v: &Value) -> CodexRawTotal {
    CodexRawTotal {
        input: v.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
        cached_input: v
            .get("cached_input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        cache_write: v
            .get("cache_write_input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        output: v.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
        reasoning: v
            .get("reasoning_output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        total: v.get("total_tokens").and_then(Value::as_u64).unwrap_or(0),
    }
}

fn scan_codex(
    cli_root: &Path,
    bucket_map: &mut HashMap<(NaiveDate, AgentProvider, String, String), TokenCounts>,
    sessions_by_day_agent: &mut HashMap<(NaiveDate, AgentProvider), u64>,
) {
    let mut files = Vec::new();
    for root in codex_session_roots(cli_root) {
        collect_files_recursive(&root, "jsonl", &mut files);
    }
    let mut seen_files = HashSet::new();
    for path in files {
        let canon = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen_files.insert(canon) {
            continue;
        }
        parse_codex_jsonl(&path, bucket_map, sessions_by_day_agent);
    }
}

fn parse_codex_jsonl(
    path: &Path,
    bucket_map: &mut HashMap<(NaiveDate, AgentProvider, String, String), TokenCounts>,
    sessions_by_day_agent: &mut HashMap<(NaiveDate, AgentProvider), u64>,
) {
    let Ok(file) = File::open(path) else {
        return;
    };
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut line = String::new();
    let mut current_model = String::from("codex");
    let mut project = String::new();
    let mut prev_total: Option<CodexRawTotal> = None;
    let mut session_date: Option<NaiveDate> = None;
    let mut had_usage = false;

    loop {
        line.clear();
        let Ok(n) = reader.read_line(&mut line) else {
            break;
        };
        if n == 0 {
            break;
        }
        let interesting = line.contains("\"token_count\"")
            || line.contains("\"turn_context\"")
            || line.contains("\"session_meta\"");
        if !interesting {
            continue;
        }
        let Ok(obj) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(kind) = obj.get("type").and_then(Value::as_str) else {
            continue;
        };
        match kind {
            "session_meta" => {
                if let Some(p) = obj.get("payload") {
                    if let Some(cwd) = p.get("cwd").and_then(Value::as_str) {
                        project = project_name_from_cwd(cwd);
                    }
                    if session_date.is_none() {
                        session_date = obj
                            .get("timestamp")
                            .or_else(|| p.get("timestamp"))
                            .and_then(Value::as_str)
                            .and_then(parse_rfc3339_local_date);
                    }
                }
            }
            "turn_context" => {
                if let Some(p) = obj.get("payload") {
                    if let Some(model) = p.get("model").and_then(Value::as_str) {
                        if !model.trim().is_empty() {
                            current_model = model.trim().to_string();
                        }
                    }
                    if project.is_empty() {
                        if let Some(cwd) = p.get("cwd").and_then(Value::as_str) {
                            project = project_name_from_cwd(cwd);
                        }
                    }
                }
            }
            "event_msg" => {
                let Some(payload) = obj.get("payload") else {
                    continue;
                };
                if payload.get("type").and_then(Value::as_str) != Some("token_count") {
                    continue;
                }
                let Some(info) = payload.get("info") else {
                    continue;
                };
                let delta_raw = if let Some(tot_val) = info.get("total_token_usage") {
                    let cur = parse_codex_usage_obj(tot_val);
                    let delta = match prev_total {
                        Some(prev) if cur.total == prev.total && cur.input == prev.input && cur.output == prev.output => {
                            // Duplicate heartbeat event with identical cumulative counters
                            continue;
                        }
                        Some(prev) if cur.total >= prev.total && cur.input >= prev.input && cur.output >= prev.output => {
                            CodexRawTotal {
                                input: cur.input.saturating_sub(prev.input),
                                cached_input: cur.cached_input.saturating_sub(prev.cached_input),
                                cache_write: cur.cache_write.saturating_sub(prev.cache_write),
                                output: cur.output.saturating_sub(prev.output),
                                reasoning: cur.reasoning.saturating_sub(prev.reasoning),
                                total: cur.total.saturating_sub(prev.total),
                            }
                        }
                        Some(_) => info
                            .get("last_token_usage")
                            .map(parse_codex_usage_obj)
                            .unwrap_or(cur),
                        None => cur,
                    };
                    prev_total = Some(cur);
                    delta
                } else if let Some(last_val) = info.get("last_token_usage") {
                    parse_codex_usage_obj(last_val)
                } else {
                    continue;
                };

                if delta_raw.input == 0 && delta_raw.output == 0 {
                    continue;
                }

                let date = obj
                    .get("timestamp")
                    .and_then(Value::as_str)
                    .and_then(parse_rfc3339_local_date)
                    .or(session_date)
                    .unwrap_or_else(|| file_mtime_date(path));
                if session_date.is_none() {
                    session_date = Some(date);
                }

                let mut tc = TokenCounts {
                    input: delta_raw.input.saturating_sub(delta_raw.cached_input),
                    cache_read: delta_raw.cached_input,
                    cache_write: delta_raw.cache_write,
                    output: delta_raw.output,
                    reasoning: delta_raw.reasoning,
                    cost_usd: 0.0,
                    turns: 1,
                };
                tc.cost_usd = estimate_cost_usd(AgentProvider::Codex, &current_model, &tc);
                bucket_map
                    .entry((
                        date,
                        AgentProvider::Codex,
                        current_model.clone(),
                        project.clone(),
                    ))
                    .or_default()
                    .add_assign(&tc);
                had_usage = true;
            }
            _ => {}
        }
    }

    if had_usage {
        let d = session_date.unwrap_or_else(|| file_mtime_date(path));
        *sessions_by_day_agent
            .entry((d, AgentProvider::Codex))
            .or_default() += 1;
    }
}

// ---------- Claude Code Scanner ----------

fn scan_claude(
    bucket_map: &mut HashMap<(NaiveDate, AgentProvider, String, String), TokenCounts>,
    sessions_by_day_agent: &mut HashMap<(NaiveDate, AgentProvider), u64>,
) {
    let Some(home) = dirs::home_dir() else {
        return;
    };
    let mut files = Vec::new();
    for base in [
        home.join(".claude").join("projects"),
        home.join(".config").join("claude").join("projects"),
    ] {
        if base.is_dir() {
            collect_files_recursive(&base, "jsonl", &mut files);
        }
    }
    let mut seen_files = HashSet::new();
    for path in files {
        let canon = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if !seen_files.insert(canon) {
            continue;
        }
        parse_claude_jsonl(&path, bucket_map, sessions_by_day_agent);
    }
}

struct ClaudeTurn {
    date: NaiveDate,
    model: String,
    project: String,
    tokens: TokenCounts,
}

fn parse_claude_jsonl(
    path: &Path,
    bucket_map: &mut HashMap<(NaiveDate, AgentProvider, String, String), TokenCounts>,
    sessions_by_day_agent: &mut HashMap<(NaiveDate, AgentProvider), u64>,
) {
    let Ok(file) = File::open(path) else {
        return;
    };
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut line = String::new();
    let mut turns_by_id: HashMap<String, ClaudeTurn> = HashMap::new();
    let mut anonymous_turns: Vec<ClaudeTurn> = Vec::new();
    let mut session_date: Option<NaiveDate> = None;

    loop {
        line.clear();
        let Ok(n) = reader.read_line(&mut line) else {
            break;
        };
        if n == 0 {
            break;
        }
        if !line.contains("\"usage\"") {
            continue;
        }
        let Ok(obj) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(msg) = obj.get("message") else {
            continue;
        };
        let Some(usage) = msg.get("usage") else {
            continue;
        };

        let input = usage
            .get("input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cache_read = usage
            .get("cache_read_input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let cache_write = usage
            .get("cache_creation_input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let output = usage
            .get("output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let reasoning = usage
            .get("output_tokens_details")
            .and_then(|d| d.get("thinking_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0);
        if input == 0 && cache_read == 0 && cache_write == 0 && output == 0 {
            continue;
        }

        let model = msg
            .get("model")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("claude")
            .to_string();
        let project = obj
            .get("cwd")
            .and_then(Value::as_str)
            .map(project_name_from_cwd)
            .unwrap_or_default();
        let date = obj
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339_local_date)
            .unwrap_or_else(|| file_mtime_date(path));
        if session_date.is_none() {
            session_date = Some(date);
        }

        let mut tokens = TokenCounts {
            input,
            cache_read,
            cache_write,
            output,
            reasoning,
            cost_usd: 0.0,
            turns: 1,
        };
        tokens.cost_usd = estimate_cost_usd(AgentProvider::ClaudeCode, &model, &tokens);

        let turn = ClaudeTurn {
            date,
            model,
            project,
            tokens,
        };

        let dedup_key = msg
            .get("id")
            .and_then(Value::as_str)
            .or_else(|| obj.get("requestId").and_then(Value::as_str));

        if let Some(key) = dedup_key {
            turns_by_id
                .entry(key.to_string())
                .and_modify(|existing| {
                    if turn.tokens.output >= existing.tokens.output
                        && turn.tokens.total() >= existing.tokens.total()
                    {
                        *existing = ClaudeTurn {
                            date: turn.date,
                            model: turn.model.clone(),
                            project: if turn.project.is_empty() {
                                existing.project.clone()
                            } else {
                                turn.project.clone()
                            },
                            tokens: turn.tokens,
                        };
                    }
                })
                .or_insert(turn);
        } else {
            anonymous_turns.push(turn);
        }
    }

    let total_turns = turns_by_id.len() + anonymous_turns.len();
    for t in turns_by_id.into_values().chain(anonymous_turns) {
        bucket_map
            .entry((t.date, AgentProvider::ClaudeCode, t.model, t.project))
            .or_default()
            .add_assign(&t.tokens);
    }

    if total_turns > 0 {
        let d = session_date.unwrap_or_else(|| file_mtime_date(path));
        *sessions_by_day_agent
            .entry((d, AgentProvider::ClaudeCode))
            .or_default() += 1;
    }
}

// ---------- OpenCode Scanner ----------

fn scan_opencode(
    bucket_map: &mut HashMap<(NaiveDate, AgentProvider, String, String), TokenCounts>,
    sessions_by_day_agent: &mut HashMap<(NaiveDate, AgentProvider), u64>,
) {
    let Some(home) = dirs::home_dir() else {
        return;
    };
    let root = home.join(".local").join("share").join("opencode");
    if !root.is_dir() {
        return;
    }

    let mut seen_msg_ids: HashSet<String> = HashSet::new();
    let mut seen_sessions: HashMap<String, NaiveDate> = HashMap::new();

    // 1. SQLite format: opencode.db
    let db_path = root.join("opencode.db");
    if db_path.is_file() {
        if let Ok(conn) = Connection::open_with_flags(
            &db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) {
            if let Ok(mut stmt) = conn.prepare("SELECT id, session_id, time_created, data FROM message") {
                if let Ok(rows) = stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0).unwrap_or_default(),
                        row.get::<_, String>(1).unwrap_or_default(),
                        row.get::<_, i64>(2).unwrap_or(0),
                        row.get::<_, String>(3).unwrap_or_default(),
                    ))
                }) {
                    for row in rows.flatten() {
                        let (id, session_id, ts_ms, data_str) = row;
                        if !id.is_empty() && !seen_msg_ids.insert(id) {
                            continue;
                        }
                        if let Ok(val) = serde_json::from_str::<Value>(&data_str) {
                            ingest_opencode_message(
                                &val,
                                if ts_ms > 0 { Some(ts_ms) } else { None },
                                &session_id,
                                bucket_map,
                                &mut seen_sessions,
                            );
                        }
                    }
                }
            }
        }
    }

    // 2. Legacy file storage format: storage/message/**/*.json
    let msg_dir = root.join("storage").join("message");
    if msg_dir.is_dir() {
        let mut files = Vec::new();
        collect_files_recursive(&msg_dir, "json", &mut files);
        for path in files {
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(val) = serde_json::from_str::<Value>(&raw) else {
                continue;
            };
            let id = val
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            if !id.is_empty() && !seen_msg_ids.insert(id) {
                continue;
            }
            let session_id = val
                .get("sessionID")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            ingest_opencode_message(&val, None, &session_id, bucket_map, &mut seen_sessions);
        }
    }

    for (_, date) in seen_sessions {
        *sessions_by_day_agent
            .entry((date, AgentProvider::OpenCode))
            .or_default() += 1;
    }
}

fn ingest_opencode_message(
    val: &Value,
    fallback_ts_ms: Option<i64>,
    session_id: &str,
    bucket_map: &mut HashMap<(NaiveDate, AgentProvider, String, String), TokenCounts>,
    seen_sessions: &mut HashMap<String, NaiveDate>,
) {
    if val.get("role").and_then(Value::as_str) != Some("assistant") {
        return;
    }
    let Some(tokens_val) = val.get("tokens") else {
        return;
    };
    let input = tokens_val
        .get("input")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output = tokens_val
        .get("output")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let reasoning = tokens_val
        .get("reasoning")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache = tokens_val.get("cache");
    let cache_read = cache
        .and_then(|c| c.get("read"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_write = cache
        .and_then(|c| c.get("write"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if input == 0 && output == 0 && cache_read == 0 && cache_write == 0 {
        return;
    }

    let model = val
        .get("modelID")
        .and_then(Value::as_str)
        .or_else(|| {
            val.get("model")
                .and_then(|m| m.get("modelID"))
                .and_then(Value::as_str)
        })
        .unwrap_or("opencode")
        .to_string();
    let project = val
        .get("path")
        .and_then(|p| p.get("cwd"))
        .and_then(Value::as_str)
        .map(project_name_from_cwd)
        .unwrap_or_default();

    let ts_ms = val
        .get("time")
        .and_then(|t| t.get("completed").or_else(|| t.get("created")))
        .and_then(Value::as_i64)
        .or(fallback_ts_ms);
    let date = ts_ms
        .and_then(parse_unix_ms_local_date)
        .unwrap_or_else(|| Local::now().date_naive());

    let recorded_cost = val.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
    let mut tc = TokenCounts {
        input,
        cache_read,
        cache_write,
        output,
        reasoning,
        cost_usd: recorded_cost,
        turns: 1,
    };
    if tc.cost_usd <= 0.0 {
        tc.cost_usd = estimate_cost_usd(AgentProvider::OpenCode, &model, &tc);
    }

    bucket_map
        .entry((date, AgentProvider::OpenCode, model, project))
        .or_default()
        .add_assign(&tc);
    if !session_id.is_empty() {
        seen_sessions.entry(session_id.to_string()).or_insert(date);
    }
}

// ---------- Antigravity Token, Model & Project Scanner ----------

fn decode_varint(buf: &[u8], idx: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    while *idx < buf.len() && shift < 64 {
        let b = buf[*idx];
        *idx += 1;
        val |= ((b & 0x7f) as u64) << shift;
        if b & 0x80 == 0 {
            return Some(val);
        }
        shift += 7;
    }
    None
}

enum ProtoVal<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Skipped,
}

fn next_proto_field<'a>(buf: &'a [u8], idx: &mut usize) -> Option<(u32, ProtoVal<'a>)> {
    if *idx >= buf.len() {
        return None;
    }
    let tag = decode_varint(buf, idx)?;
    let field_num = (tag >> 3) as u32;
    let wire_type = (tag & 7) as u8;
    match wire_type {
        0 => Some((field_num, ProtoVal::Varint(decode_varint(buf, idx)?))),
        1 => {
            *idx = idx.checked_add(8)?;
            if *idx > buf.len() {
                return None;
            }
            Some((field_num, ProtoVal::Skipped))
        }
        2 => {
            let len = decode_varint(buf, idx)? as usize;
            let end = idx.checked_add(len)?;
            if end > buf.len() {
                return None;
            }
            let slice = &buf[*idx..end];
            *idx = end;
            Some((field_num, ProtoVal::Bytes(slice)))
        }
        5 => {
            *idx = idx.checked_add(4)?;
            if *idx > buf.len() {
                return None;
            }
            Some((field_num, ProtoVal::Skipped))
        }
        _ => None,
    }
}

struct ParsedAgyGen {
    model: String,
    request_id: Option<String>,
    last_step_index: Option<u64>,
    input: u64,
    cache_read: u64,
    cache_write: u64,
    output: u64,
    reasoning: u64,
}

fn parse_agy_gen_metadata(blob: &[u8]) -> Option<ParsedAgyGen> {
    let mut i = 0;
    let mut f3_model: Option<String> = None;
    let mut f19_model: Option<String> = None;
    let mut f21_model: Option<String> = None;
    let mut request_id: Option<String> = None;
    let mut last_step_index: Option<u64> = None;
    let mut has_usage = false;
    let mut input = 0u64;
    let mut output = 0u64;
    let mut cache_read = 0u64;
    let mut cache_write = 0u64;
    let mut reasoning = 0u64;

    while let Some((fnum, val)) = next_proto_field(blob, &mut i) {
        match (fnum, val) {
            (3, ProtoVal::Bytes(sub)) => {
                let mut j = 0;
                while let Some((sf, sval)) = next_proto_field(sub, &mut j) {
                    if sf == 28 {
                        if let ProtoVal::Bytes(b) = sval {
                            if let Ok(s) = std::str::from_utf8(b) {
                                if !s.trim().is_empty() {
                                    f3_model = Some(s.trim().to_string());
                                }
                            }
                        }
                    }
                }
            }
            (1, ProtoVal::Bytes(sub)) => {
                let mut j = 0;
                while let Some((sf, sval)) = next_proto_field(sub, &mut j) {
                    match (sf, sval) {
                        (17, ProtoVal::Bytes(uwrap)) => {
                            let mut k = 0;
                            while let Some((uf, uval)) = next_proto_field(uwrap, &mut k) {
                                if uf == 2 {
                                    if let ProtoVal::Bytes(umsg) = uval {
                                        let mut m = 0;
                                        while let Some((kf, kval)) = next_proto_field(umsg, &mut m)
                                        {
                                            if let ProtoVal::Varint(v) = kval {
                                                match kf {
                                                    2 => {
                                                        input = v;
                                                        has_usage = true;
                                                    }
                                                    3 => {
                                                        output = v;
                                                        has_usage = true;
                                                    }
                                                    5 => {
                                                        cache_read = v;
                                                        has_usage = true;
                                                    }
                                                    6 => {
                                                        cache_write = v;
                                                        has_usage = true;
                                                    }
                                                    10 => {
                                                        reasoning = v;
                                                    }
                                                    _ => {}
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        (19, ProtoVal::Bytes(b)) => {
                            if let Ok(s) = std::str::from_utf8(b) {
                                if !s.trim().is_empty() {
                                    f19_model = Some(s.trim().to_string());
                                }
                            }
                        }
                        (21, ProtoVal::Bytes(b)) => {
                            if let Ok(s) = std::str::from_utf8(b) {
                                if !s.trim().is_empty() {
                                    f21_model = Some(s.trim().to_string());
                                }
                            }
                        }
                        (20, ProtoVal::Bytes(kv)) => {
                            let mut k = 0;
                            let mut key: Option<&str> = None;
                            let mut val_str: Option<&str> = None;
                            while let Some((kf, kval)) = next_proto_field(kv, &mut k) {
                                if let ProtoVal::Bytes(b) = kval {
                                    if kf == 1 {
                                        key = std::str::from_utf8(b).ok();
                                    } else if kf == 2 {
                                        val_str = std::str::from_utf8(b).ok();
                                    }
                                }
                            }
                            match (key, val_str) {
                                (Some("request_id"), Some(v)) if !v.is_empty() => {
                                    request_id = Some(v.to_string());
                                }
                                (Some("last_step_index"), Some(v)) => {
                                    if let Ok(step) = v.parse::<u64>() {
                                        last_step_index = Some(step);
                                    }
                                }
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    if !has_usage || (input == 0 && output == 0 && cache_read == 0 && cache_write == 0) {
        return None;
    }
    let model = f21_model
        .or(f19_model)
        .or(f3_model)
        .unwrap_or_else(|| "antigravity".to_string());
    Some(ParsedAgyGen {
        model,
        request_id,
        last_step_index,
        input,
        cache_read,
        cache_write,
        output,
        reasoning,
    })
}

fn parse_agy_step_timestamp(meta: &[u8]) -> Option<NaiveDate> {
    let mut i = 0;
    while let Some((fnum, val)) = next_proto_field(meta, &mut i) {
        if fnum == 1 {
            if let ProtoVal::Bytes(ts_msg) = val {
                let mut j = 0;
                while let Some((sf, sval)) = next_proto_field(ts_msg, &mut j) {
                    if sf == 1 {
                        if let ProtoVal::Varint(secs) = sval {
                            if (1_600_000_000..=2_200_000_000).contains(&secs) {
                                return parse_unix_ms_local_date(secs as i64);
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn project_from_workspace_uris(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let first_uri = if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(trimmed) {
        arr.first()
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    } else {
        trimmed.to_string()
    };
    let clean = first_uri
        .trim_start_matches("file:///")
        .trim_start_matches("file://")
        .replace("%3A", ":")
        .replace("%3a", ":")
        .replace("%20", " ");
    project_name_from_cwd(&clean)
}

fn agy_data_roots(cli_root: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut seen = HashSet::new();
    let mut push_root = |dir: PathBuf| {
        if dir.is_dir() {
            let key = fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
            if seen.insert(key) {
                roots.push(dir);
            }
        }
    };

    if let Some(home) = dirs::home_dir() {
        push_root(home.join(".gemini").join("antigravity"));
    }
    if let Ok(default_dir) = crate::agy::default_dir() {
        push_root(default_dir);
    }
    let agy_root = cli_root.join("agy");
    if let Ok(entries) = fs::read_dir(&agy_root) {
        for entry in entries.flatten() {
            push_root(entry.path().join(".gemini").join("antigravity-cli"));
            push_root(entry.path().join(".gemini").join("antigravity"));
        }
    }
    roots
}

fn scan_agy(
    cli_root: &Path,
    bucket_map: &mut HashMap<(NaiveDate, AgentProvider, String, String), TokenCounts>,
    sessions_by_day_agent: &mut HashMap<(NaiveDate, AgentProvider), u64>,
) {
    let roots = agy_data_roots(cli_root);

    // 1. Load conversation_id -> (project, fallback_date) from conversation_summaries.db
    let mut conv_meta: HashMap<String, (String, NaiveDate)> = HashMap::new();
    for root in &roots {
        let sum_db = root.join("conversation_summaries.db");
        if !sum_db.is_file() {
            continue;
        }
        let Ok(conn) = Connection::open_with_flags(
            &sum_db,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        ) else {
            continue;
        };
        let _ = conn.busy_timeout(std::time::Duration::from_millis(500));
        let Ok(mut stmt) = conn.prepare(
            "SELECT conversation_id, COALESCE(workspace_uris, ''), CAST(last_modified_time AS TEXT) FROM conversation_summaries",
        ) else {
            continue;
        };
        let Ok(rows) = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0).unwrap_or_default(),
                row.get::<_, String>(1).unwrap_or_default(),
                row.get::<_, String>(2).unwrap_or_default(),
            ))
        }) else {
            continue;
        };
        for row in rows.flatten() {
            let (id, uris, ts) = row;
            if id.is_empty() {
                continue;
            }
            let project = project_from_workspace_uris(&uris);
            let date = parse_rfc3339_local_date(&ts)
                .or_else(|| ts.parse::<i64>().ok().and_then(parse_unix_ms_local_date))
                .unwrap_or_else(|| Local::now().date_naive());
            conv_meta.entry(id).or_insert((project, date));
        }
    }

    // 2. Scan each per-conversation SQLite DB (gen_metadata + steps timestamps)
    let mut seen_requests: HashSet<String> = HashSet::new();
    let mut seen_session_days: HashSet<(String, NaiveDate)> = HashSet::new();

    for root in &roots {
        let conv_dir = root.join("conversations");
        let Ok(entries) = fs::read_dir(&conv_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("db") {
                continue;
            }
            let conv_id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            let Ok(conn) = Connection::open_with_flags(
                &path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            ) else {
                continue;
            };
            let _ = conn.busy_timeout(std::time::Duration::from_millis(500));

            // Map step idx -> local date (sorted BTreeMap for nearest-step fallback)
            let mut step_dates: BTreeMap<u64, NaiveDate> = BTreeMap::new();
            if let Ok(mut stmt) = conn.prepare("SELECT idx, metadata FROM steps WHERE metadata IS NOT NULL") {
                if let Ok(rows) = stmt.query_map([], |row| {
                    Ok((
                        row.get::<_, i64>(0).unwrap_or(-1),
                        row.get::<_, Vec<u8>>(1).unwrap_or_default(),
                    ))
                }) {
                    for row in rows.flatten() {
                        if row.0 >= 0 {
                            if let Some(d) = parse_agy_step_timestamp(&row.1) {
                                step_dates.insert(row.0 as u64, d);
                            }
                        }
                    }
                }
            }

            let (project, fallback_date) = conv_meta
                .get(&conv_id)
                .cloned()
                .unwrap_or_else(|| (String::new(), file_mtime_date(&path)));

            let Ok(mut stmt) = conn.prepare("SELECT idx, data FROM gen_metadata") else {
                continue;
            };
            let Ok(rows) = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0).unwrap_or(0),
                    row.get::<_, Vec<u8>>(1).unwrap_or_default(),
                ))
            }) else {
                continue;
            };

            for row in rows.flatten() {
                let (gen_idx, blob) = row;
                let Some(parsed) = parse_agy_gen_metadata(&blob) else {
                    continue;
                };
                let dedup_key = parsed
                    .request_id
                    .unwrap_or_else(|| format!("{conv_id}:{gen_idx}"));
                if !seen_requests.insert(dedup_key) {
                    continue;
                }

                let date = parsed
                    .last_step_index
                    .and_then(|s| {
                        step_dates
                            .get(&s)
                            .copied()
                            .or_else(|| step_dates.range(..=s).next_back().map(|(_, &d)| d))
                            .or_else(|| step_dates.range(s..).next().map(|(_, &d)| d))
                    })
                    .unwrap_or(fallback_date);

                let mut tc = TokenCounts {
                    input: parsed.input,
                    cache_read: parsed.cache_read,
                    cache_write: parsed.cache_write,
                    output: parsed.output,
                    reasoning: parsed.reasoning,
                    cost_usd: 0.0,
                    turns: 1,
                };
                tc.cost_usd = estimate_cost_usd(AgentProvider::Agy, &parsed.model, &tc);

                bucket_map
                    .entry((date, AgentProvider::Agy, parsed.model, project.clone()))
                    .or_default()
                    .add_assign(&tc);

                if seen_session_days.insert((conv_id.clone(), date)) {
                    *sessions_by_day_agent
                        .entry((date, AgentProvider::Agy))
                        .or_default() += 1;
                }
            }
        }
    }
}

// ---------- Demo Data for Visual QA (`CODESWITCHER_DEMO=1`) ----------

fn demo_report() -> UsageReport {
    let today = Local::now().date_naive();
    let mut buckets = Vec::new();
    let mut sessions = HashMap::new();

    let patterns: [(u64, u64, u64, u64); 24] = [
        (11_200_000, 3_400_000, 800_000, 6_400_000),
        (16_500_000, 4_800_000, 1_200_000, 9_200_000),
        (9_800_000, 2_100_000, 0, 5_100_000),
        (22_400_000, 6_200_000, 1_600_000, 14_300_000),
        (14_900_000, 5_100_000, 950_000, 8_700_000),
        (19_300_000, 4_400_000, 1_450_000, 11_200_000),
        (7_600_000, 1_900_000, 450_000, 4_300_000),
        (26_100_000, 7_800_000, 2_100_000, 18_500_000),
        (13_400_000, 4_200_000, 700_000, 7_900_000),
        (20_700_000, 6_100_000, 1_300_000, 12_800_000),
        (18_400_000, 5_200_000, 1_100_000, 13_500_000),
        (12_100_000, 8_600_000, 900_000, 8_900_000),
        (24_800_000, 4_100_000, 2_300_000, 16_200_000),
        (9_500_000, 3_400_000, 0, 6_100_000),
        (31_200_000, 9_800_000, 1_900_000, 21_400_000),
        (15_600_000, 6_500_000, 1_400_000, 10_800_000),
        (21_900_000, 7_300_000, 2_100_000, 15_400_000),
        (14_200_000, 2_800_000, 850_000, 8_200_000),
        (27_500_000, 11_400_000, 3_200_000, 19_600_000),
        (19_800_000, 6_900_000, 1_750_000, 14_100_000),
        (8_400_000, 4_500_000, 600_000, 5_800_000),
        (34_600_000, 10_200_000, 2_800_000, 24_500_000),
        (22_400_000, 8_900_000, 1_650_000, 17_300_000),
        (16_900_000, 7_400_000, 1_300_000, 13_900_000),
    ];

    for (idx, &(codex_t, claude_t, opencode_t, agy_t)) in patterns.iter().enumerate() {
        let date = today - Duration::days((patterns.len() - 1 - idx) as i64);
        let mk = |agent: AgentProvider, model: &str, total: u64, cache_ratio: f64| {
            let output = (total as f64 * 0.032) as u64;
            let total_in = total.saturating_sub(output);
            let cache_read = (total_in as f64 * cache_ratio) as u64;
            let cache_write = if agent == AgentProvider::ClaudeCode {
                (total_in as f64 * 0.06) as u64
            } else {
                0
            };
            let input = total_in.saturating_sub(cache_read + cache_write);
            let mut tc = TokenCounts {
                input,
                cache_read,
                cache_write,
                output,
                reasoning: output / 3,
                cost_usd: 0.0,
                turns: (total / 420_000).max(2),
            };
            tc.cost_usd = estimate_cost_usd(agent, model, &tc);
            tc
        };

        buckets.push(UsageBucket {
            date,
            agent: AgentProvider::Codex,
            model: "gpt-5.3-codex".into(),
            project: if idx % 2 == 0 {
                "CodeShift".into()
            } else {
                "AgentX".into()
            },
            tokens: mk(AgentProvider::Codex, "gpt-5.3-codex", codex_t, 0.91),
        });
        sessions.insert((date, AgentProvider::Codex), (idx as u64 % 3) + 2);

        buckets.push(UsageBucket {
            date,
            agent: AgentProvider::ClaudeCode,
            model: if idx % 3 == 0 {
                "claude-opus-4-6".into()
            } else {
                "claude-sonnet-4-6".into()
            },
            project: if idx % 3 == 0 {
                "CodeShift".into()
            } else {
                "web-dashboard".into()
            },
            tokens: mk(
                AgentProvider::ClaudeCode,
                if idx % 3 == 0 {
                    "claude-opus-4-6"
                } else {
                    "claude-sonnet-4-6"
                },
                claude_t,
                0.86,
            ),
        });
        sessions.insert((date, AgentProvider::ClaudeCode), (idx as u64 % 2) + 1);

        if opencode_t > 0 {
            buckets.push(UsageBucket {
                date,
                agent: AgentProvider::OpenCode,
                model: "deepseek-r1".into(),
                project: "scripts".into(),
                tokens: mk(AgentProvider::OpenCode, "deepseek-r1", opencode_t, 0.72),
            });
            sessions.insert((date, AgentProvider::OpenCode), 1);
        }

        let agy_model = if idx % 4 == 0 {
            "Claude Sonnet 5.5 (Medium)"
        } else {
            "Gemini Neon (High)"
        };
        buckets.push(UsageBucket {
            date,
            agent: AgentProvider::Agy,
            model: agy_model.into(),
            project: "CodeShift".into(),
            tokens: mk(AgentProvider::Agy, agy_model, agy_t, 0.93),
        });
        sessions.insert((date, AgentProvider::Agy), (idx as u64 % 2) + 1);
    }

    UsageReport {
        buckets,
        sessions_by_day_agent: sessions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_jsonl_dedups_identical_cumulative_totals() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("rollout-test.jsonl");
        let content = concat!(
            r#"{"timestamp":"2026-12-30T02:00:00Z","type":"session_meta","payload":{"cwd":"D:\\proj\\Alpha"}}"#, "\n",
            r#"{"timestamp":"2026-12-30T02:00:01Z","type":"turn_context","payload":{"model":"gpt-5.3-codex"}}"#, "\n",
            r#"{"timestamp":"2026-12-30T02:00:05Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":10000,"cached_input_tokens":8000,"output_tokens":500,"reasoning_output_tokens":100,"total_tokens":10500}}}}"#, "\n",
            // Duplicate cumulative snapshot (should be ignored!)
            r#"{"timestamp":"2026-12-30T02:00:06Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":10000,"cached_input_tokens":8000,"output_tokens":500,"reasoning_output_tokens":100,"total_tokens":10500}}}}"#, "\n",
            // Second turn adds delta: +5000 input (+4000 cached), +200 output
            r#"{"timestamp":"2026-12-30T02:00:15Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":15000,"cached_input_tokens":12000,"output_tokens":700,"reasoning_output_tokens":150,"total_tokens":15700}}}}"#, "\n",
        );
        fs::write(&file, content).unwrap();

        let mut buckets = HashMap::new();
        let mut sessions = HashMap::new();
        parse_codex_jsonl(&file, &mut buckets, &mut sessions);

        assert_eq!(buckets.len(), 1);
        let tc = buckets.values().next().unwrap();
        assert_eq!(tc.input, 3000);
        assert_eq!(tc.cache_read, 12000);
        assert_eq!(tc.output, 700);
        assert_eq!(tc.total(), 15700);
        assert_eq!(tc.turns, 2);
        assert_eq!(sessions.values().sum::<u64>(), 1);
    }

    #[test]
    fn claude_jsonl_dedups_repeated_message_id_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("claude-test.jsonl");
        let content = concat!(
            r#"{"timestamp":"2026-12-30T03:00:00Z","cwd":"D:\\proj\\Beta","message":{"id":"msg_1","model":"claude-sonnet-4-6","usage":{"input_tokens":100,"cache_creation_input_tokens":500,"cache_read_input_tokens":2000,"output_tokens":50}}}"#, "\n",
            // Same message id with final higher output_tokens (streaming/multi-block)
            r#"{"timestamp":"2026-12-30T03:00:01Z","cwd":"D:\\proj\\Beta","message":{"id":"msg_1","model":"claude-sonnet-4-6","usage":{"input_tokens":100,"cache_creation_input_tokens":500,"cache_read_input_tokens":2000,"output_tokens":320}}}"#, "\n",
            // Second distinct message
            r#"{"timestamp":"2026-12-30T03:00:10Z","cwd":"D:\\proj\\Beta","message":{"id":"msg_2","model":"claude-sonnet-4-6","usage":{"input_tokens":50,"cache_creation_input_tokens":0,"cache_read_input_tokens":2500,"output_tokens":180}}}"#, "\n",
        );
        fs::write(&file, content).unwrap();

        let mut buckets = HashMap::new();
        let mut sessions = HashMap::new();
        parse_claude_jsonl(&file, &mut buckets, &mut sessions);

        assert_eq!(buckets.len(), 1);
        let tc = buckets.values().next().unwrap();
        assert_eq!(tc.input, 150);
        assert_eq!(tc.cache_write, 500);
        assert_eq!(tc.cache_read, 4500);
        assert_eq!(tc.output, 500);
        assert_eq!(tc.turns, 2);
        assert!(tc.cost_usd > 0.0);
    }

    #[test]
    fn formats_tokens_and_usd_cleanly() {
        assert_eq!(format_tokens(512), "512");
        assert_eq!(format_tokens(12_450), "12.4K");
        assert_eq!(format_tokens(55_093_177), "55.1M");
        assert_eq!(format_tokens(1_250_000_000), "1.25B");
        assert_eq!(format_usd(0.0), "$0.00");
        assert_eq!(format_usd(12.345), "$12.35");
        assert!(parse_rfc3339_local_date("2026-12-30 08:22:52.20954+00:00").is_some());
        assert_eq!(
            project_from_workspace_uris(r#"["file:///D:/open-source/CodeSwitcher"]"#),
            "CodeSwitcher"
        );
    }

    #[test]
    fn agy_gen_metadata_protobuf_parses_model_and_tokens() {
        fn enc_varint(mut v: u64, out: &mut Vec<u8>) {
            loop {
                let mut b = (v & 0x7f) as u8;
                v >>= 7;
                if v != 0 {
                    b |= 0x80;
                }
                out.push(b);
                if v == 0 {
                    break;
                }
            }
        }
        fn enc_field_varint(f: u32, v: u64, out: &mut Vec<u8>) {
            enc_varint(((f as u64) << 3) | 0, out);
            enc_varint(v, out);
        }
        fn enc_field_bytes(f: u32, b: &[u8], out: &mut Vec<u8>) {
            enc_varint(((f as u64) << 3) | 2, out);
            enc_varint(b.len() as u64, out);
            out.extend_from_slice(b);
        }

        let mut umsg = Vec::new();
        enc_field_varint(2, 2441, &mut umsg);
        enc_field_varint(3, 912, &mut umsg);
        enc_field_varint(5, 204637, &mut umsg);
        enc_field_varint(6, 24, &mut umsg);
        enc_field_varint(10, 720, &mut umsg);

        let mut uwrap = Vec::new();
        enc_field_bytes(2, &umsg, &mut uwrap);

        let mut kv_req = Vec::new();
        enc_field_bytes(1, b"request_id", &mut kv_req);
        enc_field_bytes(2, b"req-123", &mut kv_req);

        let mut kv_step = Vec::new();
        enc_field_bytes(1, b"last_step_index", &mut kv_step);
        enc_field_bytes(2, b"42", &mut kv_step);

        let mut f1 = Vec::new();
        enc_field_bytes(17, &uwrap, &mut f1);
        enc_field_bytes(19, b"gemini-4-neon", &mut f1);
        enc_field_bytes(20, &kv_req, &mut f1);
        enc_field_bytes(20, &kv_step, &mut f1);
        enc_field_bytes(21, b"Gemini Neon (High)", &mut f1);

        let mut blob = Vec::new();
        enc_field_bytes(1, &f1, &mut blob);

        let parsed = parse_agy_gen_metadata(&blob).expect("should parse");
        assert_eq!(parsed.model, "Gemini Neon (High)");
        assert_eq!(parsed.request_id.as_deref(), Some("req-123"));
        assert_eq!(parsed.last_step_index, Some(42));
        assert_eq!(parsed.input, 2441);
        assert_eq!(parsed.output, 912);
        assert_eq!(parsed.cache_read, 204637);
        assert_eq!(parsed.cache_write, 24);
        assert_eq!(parsed.reasoning, 720);
    }
}
