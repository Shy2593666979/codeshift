pub mod agy;
pub mod agy_env;
pub mod codex;
pub mod codex_switch;

use anyhow::{Context, Result, bail};
use chrono::Local;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

pub use crate::codex::ParsedAuthMeta;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentProvider {
    Codex,
    ClaudeCode,
    OpenCode,
    Agy,
}

impl AgentProvider {
    pub const ALL: [AgentProvider; 4] = [
        AgentProvider::Codex,
        AgentProvider::ClaudeCode,
        AgentProvider::OpenCode,
        AgentProvider::Agy,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::ClaudeCode => "claude-code",
            Self::OpenCode => "opencode", Self::Agy=>"agy",
        }
    }

    pub fn from_id(id: &str) -> Self {
        match id {
            "claude-code" | "claude" | "cc" => Self::ClaudeCode,
            "opencode" => Self::OpenCode, "agy"=>Self::Agy,
            _ => Self::Codex,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::ClaudeCode => "Claude Code",
            Self::OpenCode => "OpenCode", Self::Agy=>"Antigravity",
        }
    }

    pub fn file_label(self) -> &'static str {
        match self {
            Self::Codex => "auth.json",
            Self::ClaudeCode => "配置 JSON",
            Self::OpenCode => "auth.json",Self::Agy=>"登录环境",
        }
    }

    pub fn display_path(self) -> &'static str {
        match self {
            Self::Codex => "~/.codex/auth.json",
            Self::ClaudeCode => "~/.claude/settings.json",
            Self::Agy=>"~/.gemini/antigravity-cli",Self::OpenCode => "~/.local/share/opencode/auth.json",
        }
    }

    pub fn filter_labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Agy => ("本机", "独立"),
            _ => ("OAuth", "API Key"),
        }
    }

    pub fn matches_primary_filter(self, auth_mode: &str) -> bool {
        match self {
            Self::Codex => auth_mode.eq_ignore_ascii_case("chatgpt") || auth_mode.eq_ignore_ascii_case("oauth"),
            Self::ClaudeCode => auth_mode.eq_ignore_ascii_case("oauth"),
            Self::Agy => auth_mode == "本机",
            Self::OpenCode => auth_mode.eq_ignore_ascii_case("oauth") || auth_mode == "混合",
        }
    }

    pub fn matches_secondary_filter(self, auth_mode: &str) -> bool {
        match self {
            Self::Codex => auth_mode.eq_ignore_ascii_case("api key"),
            Self::ClaudeCode => auth_mode == "API / 中转" || auth_mode.eq_ignore_ascii_case("api key"),
            Self::Agy => auth_mode == "独立",
            Self::OpenCode => auth_mode.eq_ignore_ascii_case("api key") || auth_mode == "混合",
        }
    }
}

/// Extended disk state that can represent providers with multiple possible auth files
/// (e.g. Claude Code has both `settings.json` for API/proxy and `.credentials.json` for OAuth).
#[derive(Debug, Clone)]
pub struct ProviderDiskState {
    #[allow(dead_code)]
    pub exists: bool,
    #[allow(dead_code)]
    pub display_path: String,
    pub raw_json: Option<String>,
    pub active_hashes: Vec<String>,
    pub error: Option<String>,
}

impl ProviderDiskState {
    pub fn matches_hash(&self, hash: &str) -> bool {
        self.active_hashes.iter().any(|h| h == hash)
    }
}

// ---------- Directory Resolution ----------

pub fn provider_dir(provider: AgentProvider) -> Result<PathBuf> {
    match provider {
        AgentProvider::Codex => codex::codex_dir(),
        AgentProvider::ClaudeCode => claude_dir(),
        AgentProvider::OpenCode => opencode_dir(), AgentProvider::Agy=>crate::agy::default_dir(),
    }
}

pub fn claude_dir() -> Result<PathBuf> {
    if let Ok(dir) = std::env::var("CLAUDE_CONFIG_DIR") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    let home = dirs::home_dir().context("无法获取当前用户主目录")?;
    Ok(home.join(".claude"))
}

pub fn opencode_dir() -> Result<PathBuf> {
    if let Ok(dir) = std::env::var("OPENCODE_DATA_DIR") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed).join("opencode"));
        }
    }
    let home = dirs::home_dir().context("无法获取当前用户主目录")?;
    Ok(home.join(".local").join("share").join("opencode"))
}

// ---------- Unified Parse / Suggest / Read / Write ----------

pub fn parse_auth_json(provider: AgentProvider, raw: &str) -> Result<ParsedAuthMeta> {
    match provider {
        AgentProvider::Codex => codex::parse_auth_json(raw),
        AgentProvider::ClaudeCode => parse_claude_json(raw),
        AgentProvider::OpenCode => parse_opencode_json(raw),AgentProvider::Agy=>crate::agy::meta(raw),
    }
}

pub fn suggest_account_name(provider: AgentProvider, meta: &ParsedAuthMeta) -> String {
    match provider {
        AgentProvider::Agy=>"Antigravity".into(),AgentProvider::Codex => codex::suggest_account_name(meta),
        AgentProvider::ClaudeCode => {
            if let Some(host_or_email) = &meta.email {
                return host_or_email.clone();
            }
            if let Some(plan) = &meta.plan_type {
                return format!("Claude {plan}");
            }
            if let Some(key) = &meta.api_key_preview {
                return format!("Claude ({key})");
            }
            format!("Claude Code {}", Local::now().format("%m-%d %H:%M"))
        }
        AgentProvider::OpenCode => {
            if let Some(providers) = &meta.email {
                return format!("OpenCode ({providers})");
            }
            if let Some(plan) = &meta.plan_type {
                return format!("OpenCode {plan}");
            }
            format!("OpenCode {}", Local::now().format("%m-%d %H:%M"))
        }
    }
}

pub fn read_disk_auth(provider: AgentProvider) -> ProviderDiskState {
    match provider {
        AgentProvider::Codex => {
            let d = codex::read_disk_auth();
            let hashes = d
                .meta
                .as_ref()
                .map(|m| vec![m.canonical_hash.clone()])
                .unwrap_or_default();
            ProviderDiskState {
                exists: d.exists,
                display_path: "~/.codex/auth.json".to_string(),
                raw_json: d.raw_json,
                active_hashes: hashes,
                error: d.error,
            }
        }
        AgentProvider::ClaudeCode => read_claude_disk(),
        AgentProvider::OpenCode => read_opencode_disk(),AgentProvider::Agy=>ProviderDiskState{exists:false,display_path:provider.display_path().into(),raw_json:None,active_hashes:vec![],error:None},
    }
}

pub fn write_disk_auth(
    provider: AgentProvider,
    raw_json: &str,
    backup_root: &Path,
) -> Result<ParsedAuthMeta> {
    match provider {
        AgentProvider::Agy=>bail!("请通过 agy 官方登录"),AgentProvider::Codex => codex::write_disk_auth(raw_json, backup_root),
        AgentProvider::ClaudeCode => {
            write_claude_disk(raw_json, &backup_root.join("claude-code"))
        }
        AgentProvider::OpenCode => write_opencode_disk(raw_json, &backup_root.join("opencode")),
    }
}

// ---------- Claude Code Implementation ----------

const CLAUDE_AUTH_ENV_KEYS: &[&str] = &[
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_BASE_URL",
];

fn is_claude_oauth_value(value: &Value) -> bool {
    value
        .get("claudeAiOauth")
        .and_then(|v| v.as_object())
        .is_some()
        || (value.get("accessToken").and_then(|v| v.as_str()).is_some()
            && value.get("refreshToken").and_then(|v| v.as_str()).is_some())
}

/// Normalize flat `{ "ANTHROPIC_API_KEY": "...", "ANTHROPIC_BASE_URL": "..." }` into `{ "env": { ... } }`
/// while leaving standard `settings.json` (`{ "env": { ... }, "model": "..." }`) intact.
fn normalize_claude_settings_value(value: &Value) -> Value {
    let Some(map) = value.as_object() else {
        return value.clone();
    };
    if map.contains_key("env") {
        return value.clone();
    }
    let has_flat_env = map
        .keys()
        .any(|k| k.starts_with("ANTHROPIC_") || k.starts_with("CLAUDE_"));
    if !has_flat_env {
        return value.clone();
    }
    let mut env_obj = Map::new();
    let mut root = Map::new();
    for (k, v) in map {
        if k.starts_with("ANTHROPIC_") || k.starts_with("CLAUDE_") {
            env_obj.insert(k.clone(), v.clone());
        } else {
            root.insert(k.clone(), v.clone());
        }
    }
    root.insert("env".to_string(), Value::Object(env_obj));
    Value::Object(root)
}

/// Extract the auth-relevant fingerprint slice of Claude Code `settings.json` so toggling
/// unrelated UI fields like `theme` or `effortLevel` never breaks active-account matching.
fn claude_settings_fingerprint_value(value: &Value) -> Value {
    let Some(map) = value.as_object() else {
        return value.clone();
    };
    let mut slice = Map::new();
    if let Some(env_val) = map.get("env") {
        slice.insert("env".to_string(), env_val.clone());
    }
    if let Some(model_val) = map.get("model") {
        slice.insert("model".to_string(), model_val.clone());
    }
    if slice.is_empty() {
        value.clone()
    } else {
        Value::Object(slice)
    }
}

fn parse_claude_json(raw: &str) -> Result<ParsedAuthMeta> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Claude Code 配置内容不能为空");
    }
    let parsed: Value =
        serde_json::from_str(trimmed).map_err(|e| anyhow::anyhow!("JSON 格式无效: {e}"))?;
    if !parsed.is_object() {
        bail!("配置必须是有效的 JSON 对象（以 {{ 开头）");
    }

    if is_claude_oauth_value(&parsed) {
        let canonical_hash = hash_with_prefix("cc-oauth:", &parsed)?;
        let pretty_json = serde_json::to_string_pretty(&parsed)?;

        let oauth = parsed.get("claudeAiOauth").unwrap_or(&parsed);
        let plan_type = oauth
            .get("subscriptionType")
            .and_then(|v| v.as_str())
            .or_else(|| oauth.get("rateLimitTier").and_then(|v| v.as_str()))
            .map(format_title_word)
            .filter(|s| !s.is_empty());

        let email = oauth
            .get("email")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let api_key_preview = oauth
            .get("accessToken")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(mask_secret);

        let token_expires_at = oauth.get("expiresAt").and_then(|v| v.as_i64());

        return Ok(ParsedAuthMeta {
            canonical_hash,
            pretty_json,
            auth_mode: "OAuth".to_string(),
            email,
            plan_type,
            account_id: None,
            api_key_preview,
            token_expires_at,
        });
    }

    let normalized = normalize_claude_settings_value(&parsed);
    let fingerprint = claude_settings_fingerprint_value(&normalized);
    let canonical_hash = hash_with_prefix("cc-settings:", &fingerprint)?;
    let pretty_json = serde_json::to_string_pretty(&normalized)?;

    let env_map = normalized.get("env").and_then(|v| v.as_object());

    let base_url_host = env_map
        .and_then(|m| m.get("ANTHROPIC_BASE_URL"))
        .and_then(|v| v.as_str())
        .and_then(extract_url_host);

    let api_key_preview = env_map
        .and_then(|m| {
            m.get("ANTHROPIC_AUTH_TOKEN")
                .or_else(|| m.get("ANTHROPIC_API_KEY"))
        })
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(mask_secret);

    Ok(ParsedAuthMeta {
        canonical_hash,
        pretty_json,
        auth_mode: "API Key".to_string(),
        email: base_url_host,
        plan_type: None,
        account_id: None,
        api_key_preview,
        token_expires_at: None,
    })
}

fn claude_settings_has_auth(val: &Value) -> bool {
    let Some(env) = val.get("env").and_then(|v| v.as_object()) else {
        return false;
    };
    CLAUDE_AUTH_ENV_KEYS
        .iter()
        .any(|k| env.get(*k).and_then(|v| v.as_str()).map(|s| !s.trim().is_empty()).unwrap_or(false))
}

fn read_claude_disk() -> ProviderDiskState {
    let dir = match claude_dir() {
        Ok(d) => d,
        Err(err) => {
            return ProviderDiskState {
                exists: false,
                display_path: "~/.claude/settings.json".to_string(),
                raw_json: None,
                active_hashes: Vec::new(),
                error: Some(err.to_string()),
            };
        }
    };

    read_claude_dir(&dir)
}

fn read_claude_dir(dir: &Path) -> ProviderDiskState {
    let settings_path = dir.join("settings.json");
    let creds_path = dir.join(".credentials.json");

    let mut active_hashes = Vec::new();
    let mut primary_raw: Option<String> = None;
    let mut primary_meta: Option<ParsedAuthMeta> = None;
    let mut primary_display = "~/.claude/settings.json".to_string();
    let mut first_err: Option<String> = None;

    if settings_path.exists() {
        match fs::read_to_string(&settings_path) {
            Ok(raw) => match serde_json::from_str::<Value>(&raw) {
                Ok(val) => {
                    if claude_settings_has_auth(&val) {
                        // Extract clean importable auth slice `{ env, model }` so importing current
                        // doesn't drag unrelated UI prefs into the stored profile.
                        let slice = claude_settings_fingerprint_value(&val);
                        let slice_raw = serde_json::to_string_pretty(&slice).unwrap_or(raw);
                        match parse_claude_json(&slice_raw) {
                            Ok(meta) => {
                                active_hashes.push(meta.canonical_hash.clone());
                                primary_raw = Some(slice_raw);
                                primary_meta = Some(meta);
                                primary_display = "~/.claude/settings.json".to_string();
                            }
                            Err(e) => first_err = Some(e.to_string()),
                        }
                    }
                }
                Err(e) => first_err = Some(format!("settings.json 解析失败: {e}")),
            },
            Err(e) => first_err = Some(format!("读取 settings.json 失败: {e}")),
        }
    }

    // Saved OAuth credentials are dormant while settings override authentication.
    if primary_meta.is_none() && creds_path.exists() {
        match fs::read_to_string(&creds_path) {
            Ok(raw) => match parse_claude_json(&raw) {
                Ok(meta) => {
                    active_hashes.push(meta.canonical_hash.clone());
                    if primary_meta.is_none() {
                        primary_raw = Some(raw);
                        primary_meta = Some(meta);
                        primary_display = "~/.claude/.credentials.json".to_string();
                    }
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e.to_string());
                    }
                }
            },
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(format!("读取 .credentials.json 失败: {e}"));
                }
            }
        }
    }

    let exists = primary_meta.is_some() || settings_path.exists() || creds_path.exists();
    let error = if active_hashes.is_empty() {
        first_err
    } else {
        None
    };
    ProviderDiskState {
        exists,
        display_path: primary_display,
        raw_json: primary_raw,
        active_hashes,
        error,
    }
}

fn write_claude_disk(raw_json: &str, backup_dir: &Path) -> Result<ParsedAuthMeta> {
    write_claude_dir(&claude_dir()?, raw_json, backup_dir)
}

fn write_claude_dir(dir: &Path, raw_json: &str, backup_dir: &Path) -> Result<ParsedAuthMeta> {
    let meta = parse_claude_json(raw_json)?;
    let incoming: Value = serde_json::from_str(&meta.pretty_json)?;
    let target = dir.join("settings.json");
    let mut merged: Map<String, Value> = if target.try_exists()? {
        serde_json::from_str(&fs::read_to_string(&target)?)
            .context("settings.json 格式有误，已保留原文件")?
    } else {
        Map::new()
    };

    if is_claude_oauth_value(&incoming) {
        // Keep preferences and model choices. Only remove API routing and credentials.
        let mut changed = false;
        if let Some(env) = merged.get_mut("env") {
            let vars = env.as_object_mut().context("settings.json 中的 env 必须是对象")?;
            for key in CLAUDE_AUTH_ENV_KEYS {
                changed |= vars.remove(*key).is_some();
            }
        }
        atomic_write_json(&dir.join(".credentials.json"), &meta.pretty_json, backup_dir, "credentials")?;
        if changed {
            atomic_write_json(&target, &serde_json::to_string_pretty(&merged)?, backup_dir, "settings")?;
        }
        return Ok(meta);
    }

    if let Some(incoming_map) = incoming.as_object() {
        for (k, v) in incoming_map {
            merged.insert(k.clone(), v.clone());
        }
    }

    let final_pretty = serde_json::to_string_pretty(&Value::Object(merged))?;
    atomic_write_json(&target, &final_pretty, backup_dir, "settings")?;
    Ok(meta)
}

// ---------- OpenCode Implementation ----------

fn parse_opencode_json(raw: &str) -> Result<ParsedAuthMeta> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("OpenCode auth.json 内容不能为空");
    }
    let parsed: Value =
        serde_json::from_str(trimmed).map_err(|e| anyhow::anyhow!("JSON 格式无效: {e}"))?;
    let Some(map) = parsed.as_object() else {
        bail!("auth.json 必须是有效的 JSON 对象（以 {{ 开头）");
    };

    let canonical_hash = hash_with_prefix("opencode:", &parsed)?;
    let pretty_json = serde_json::to_string_pretty(&parsed)?;

    let mut providers: Vec<String> = map.keys().cloned().collect();
    providers.sort();

    let mut has_oauth = false;
    let mut has_api = false;
    let mut key_preview: Option<String> = None;

    for key in &providers {
        if let Some(entry) = map.get(key).and_then(|v| v.as_object()) {
            match entry.get("type").and_then(|v| v.as_str()) {
                Some(t) if t.eq_ignore_ascii_case("oauth") => has_oauth = true,
                Some(t) if t.eq_ignore_ascii_case("api") => has_api = true,
                _ => {
                    if entry.contains_key("refresh") || entry.contains_key("access") {
                        has_oauth = true;
                    } else if entry.contains_key("key") || entry.contains_key("apiKey") {
                        has_api = true;
                    }
                }
            }
            if key_preview.is_none() {
                key_preview = entry
                    .get("key")
                    .or_else(|| entry.get("apiKey"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(mask_secret);
            }
        }
    }

    let auth_mode = match (has_api, has_oauth) {
        (true, true) => "混合".to_string(),
        (false, true) => "OAuth".to_string(),
        (true, false) => "API Key".to_string(),
        (false, false) => "Custom".to_string(),
    };

    let count = providers.len();
    let provider_summary = if count == 0 {
        None
    } else if count <= 3 {
        Some(providers.join(" · "))
    } else {
        Some(format!("{} 等 {} 个", providers[..3].join(" · "), count))
    };

    let plan_type = if count > 0 {
        Some(format!("{count} 个供应商"))
    } else {
        None
    };

    Ok(ParsedAuthMeta {
        canonical_hash,
        pretty_json,
        auth_mode,
        email: provider_summary,
        plan_type,
        account_id: None,
        api_key_preview: key_preview,
        token_expires_at: None,
    })
}

fn read_opencode_disk() -> ProviderDiskState {
    let path = match opencode_dir().map(|d| d.join("auth.json")) {
        Ok(p) => p,
        Err(err) => {
            return ProviderDiskState {
                exists: false,
                display_path: "~/.local/share/opencode/auth.json".to_string(),
                raw_json: None,
                active_hashes: Vec::new(),
                error: Some(err.to_string()),
            };
        }
    };

    if !path.exists() {
        return ProviderDiskState {
            exists: false,
            display_path: "~/.local/share/opencode/auth.json".to_string(),
            raw_json: None,
            active_hashes: Vec::new(),
            error: None,
        };
    }

    match fs::read_to_string(&path) {
        Ok(raw) => match parse_opencode_json(&raw) {
            Ok(meta) => ProviderDiskState {
                exists: true,
                display_path: "~/.local/share/opencode/auth.json".to_string(),
                raw_json: Some(raw),
                active_hashes: vec![meta.canonical_hash.clone()],
                error: None,
            },
            Err(err) => ProviderDiskState {
                exists: true,
                display_path: "~/.local/share/opencode/auth.json".to_string(),
                raw_json: Some(raw),
                active_hashes: Vec::new(),
                error: Some(err.to_string()),
            },
        },
        Err(err) => ProviderDiskState {
            exists: true,
            display_path: "~/.local/share/opencode/auth.json".to_string(),
            raw_json: None,
            active_hashes: Vec::new(),
            error: Some(format!("读取 OpenCode auth.json 失败: {err}")),
        },
    }
}

fn write_opencode_disk(raw_json: &str, backup_dir: &Path) -> Result<ParsedAuthMeta> {
    let meta = parse_opencode_json(raw_json)?;
    let dir = opencode_dir()?;
    fs::create_dir_all(&dir)
        .with_context(|| format!("创建 OpenCode 数据目录失败: {}", dir.display()))?;
    let target = dir.join("auth.json");
    atomic_write_json(&target, &meta.pretty_json, backup_dir, "auth")?;
    Ok(meta)
}

// ---------- Remote Model List Fetching (API Key / Relay) ----------

fn model_list_urls(provider: AgentProvider, base_url: &str) -> Result<Vec<String>> {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(match provider {
            AgentProvider::ClaudeCode => vec!["https://api.anthropic.com/v1/models".to_string()],
            _ => vec!["https://api.openai.com/v1/models".to_string()],
        });
    }
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        bail!("Base URL 请以 http:// 或 https:// 开头");
    }
    let lower = trimmed.to_ascii_lowercase();
    let has_version_suffix = lower
        .rsplit('/')
        .next()
        .is_some_and(|seg| {
            seg.starts_with('v')
                && seg.len() >= 2
                && seg.as_bytes()[1].is_ascii_digit()
        });
    if lower.ends_with("/models") {
        Ok(vec![trimmed.to_string()])
    } else if has_version_suffix {
        Ok(vec![format!("{trimmed}/models")])
    } else {
        Ok(vec![
            format!("{trimmed}/v1/models"),
            format!("{trimmed}/models"),
        ])
    }
}

fn parse_models_response(val: &Value) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let arr = val
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| val.get("models").and_then(Value::as_array))
        .or_else(|| val.as_array());

    if let Some(items) = arr {
        for item in items {
            let raw = item
                .as_str()
                .or_else(|| item.get("id").and_then(Value::as_str))
                .or_else(|| item.get("name").and_then(Value::as_str));
            if let Some(s) = raw {
                let clean = s.trim().trim_start_matches("models/");
                if !clean.is_empty() {
                    ids.push(clean.to_string());
                }
            }
        }
    }
    ids.sort();
    ids.dedup();
    ids
}

pub fn fetch_models(provider: AgentProvider, api_key: &str, base_url: &str) -> Result<Vec<String>> {
    let key = api_key.trim();
    if key.is_empty() {
        bail!("请先填写 API Key");
    }
    if crate::quota::is_demo_mode() {
        return Ok(match provider {
            AgentProvider::ClaudeCode => vec![
                "claude-haiku-4-5".into(),
                "claude-opus-4-6".into(),
                "claude-sonnet-4-6".into(),
            ],
            _ => vec![
                "gpt-5-mini".into(),
                "gpt-5.3-codex".into(),
                "o4-mini".into(),
            ],
        });
    }

    let urls = model_list_urls(provider, base_url)?;
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(6))
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .context("无法初始化网络请求")?;

    let mut last_err = String::new();
    for (idx, url) in urls.iter().enumerate() {
        let mut req = client
            .get(url)
            .header("Accept", "application/json")
            .header("Authorization", format!("Bearer {key}"));
        if provider == AgentProvider::ClaudeCode {
            req = req
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01");
        }
        match req.send() {
            Ok(resp) => {
                let status = resp.status();
                if status.is_success() {
                    let body: Value = resp
                        .json()
                        .map_err(|_| anyhow::anyhow!("接口返回的不是有效 JSON"))?;
                    let models = parse_models_response(&body);
                    if models.is_empty() {
                        bail!("接口未返回可用模型");
                    }
                    return Ok(models);
                }
                last_err = format!("HTTP {}", status.as_u16());
                // Only fall back to second URL candidate on 404/405
                if idx + 1 < urls.len() && (status.as_u16() == 404 || status.as_u16() == 405) {
                    continue;
                }
                bail!("获取模型失败（{last_err}）");
            }
            Err(err) => {
                last_err = if err.is_timeout() {
                    "请求超时".to_string()
                } else if err.is_connect() {
                    "无法连接服务器".to_string()
                } else {
                    "网络请求失败".to_string()
                };
            }
        }
    }
    bail!("获取模型失败：{last_err}")
}

// ---------- Shared Helpers ----------

fn atomic_write_json(
    target_path: &Path,
    pretty_json: &str,
    backup_dir: &Path,
    backup_prefix: &str,
) -> Result<()> {
    let parent_dir = target_path.parent().context("无法解析目标目录路径")?;
    fs::create_dir_all(parent_dir)
        .with_context(|| format!("创建目录失败: {}", parent_dir.display()))?;

    if target_path.exists() {
        backup_file(target_path, backup_dir, backup_prefix)?;
    }

    let payload = format!("{pretty_json}\n");
    let file_name = target_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config.json");
    let tmp_path = parent_dir.join(format!(
        "{file_name}.codeswitcher-{}.tmp",
        std::process::id()
    ));

    fs::write(&tmp_path, payload.as_bytes())
        .with_context(|| format!("写入临时文件失败: {}", tmp_path.display()))?;

    if let Err(rename_err) = fs::rename(&tmp_path, target_path) {
        let _ = fs::remove_file(&tmp_path);
        fs::write(target_path, payload.as_bytes()).with_context(|| {
            format!("替换 {file_name} 失败（rename: {rename_err}），请确认没有进程独占锁定该文件")
        })?;
    }

    Ok(())
}

fn backup_file(target_path: &Path, backup_dir: &Path, prefix: &str) -> Result<()> {
    fs::create_dir_all(backup_dir)?;
    let timestamp = Local::now().format("%Y%m%d_%H%M%S_%3f");
    let backup_path = backup_dir.join(format!("{prefix}.{timestamp}.json.dpapi"));
    crate::vault::backup(target_path,&backup_path)?;

    let mut entries: Vec<_> = fs::read_dir(backup_dir)?
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_str()
                .map(|n| n.starts_with(&format!("{prefix}.")) && n.ends_with(".json.dpapi"))
                .unwrap_or(false)
        })
        .collect();

    if entries.len() > 20 {
        entries.sort_by_key(|e| e.file_name());
        let remove_count = entries.len() - 20;
        for entry in entries.into_iter().take(remove_count) {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

fn hash_with_prefix(prefix: &str, value: &Value) -> Result<String> {
    let mut canonical = String::new();
    write_canonical_json(value, &mut canonical)?;
    let mut hasher = Sha256::new();
    hasher.update(prefix.as_bytes());
    hasher.update(canonical.as_bytes());
    Ok(format!("{:x}", hasher.finalize()))
}

fn write_canonical_json(value: &Value, out: &mut String) -> Result<()> {
    match value {
        Value::Object(map) => {
            out.push('{');
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for (idx, key) in keys.into_iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key)?);
                out.push(':');
                write_canonical_json(&map[key], out)?;
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                write_canonical_json(item, out)?;
            }
            out.push(']');
        }
        other => {
            out.push_str(&serde_json::to_string(other)?);
        }
    }
    Ok(())
}

fn extract_url_host(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host = without_scheme.split('/').next()?.trim();
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

fn format_title_word(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut chars = trimmed.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
        None => String::new(),
    }
}

fn mask_secret(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() <= 10 {
        return "****".to_string();
    }
    let prefix: String = chars.iter().take(6).collect();
    let suffix: String = chars
        .iter()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{prefix}...{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_switches_between_relay_and_oauth() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let backups = dir.join("backups");
        let settings = dir.join("settings.json");
        let relay = r#"{"theme":"dark","env":{"ANTHROPIC_AUTH_TOKEN":"test","ANTHROPIC_BASE_URL":"https://example.invalid","ANTHROPIC_MODEL":"sample","OTHER":"keep"}}"#;
        let oauth = r#"{"claudeAiOauth":{"accessToken":"mock","refreshToken":"mock"}}"#;
        let api = write_claude_dir(dir, relay, &backups)?;
        let user = write_claude_dir(dir, oauth, &backups)?;
        assert_eq!(read_claude_dir(dir).active_hashes, vec![user.canonical_hash]);
        let val: Value = serde_json::from_str(&fs::read_to_string(&settings)?)?;
        assert_eq!(val["theme"], "dark");
        assert_eq!(val["env"]["OTHER"], "keep");
        assert_eq!(val["env"]["ANTHROPIC_MODEL"], "sample");
        assert!(val["env"].get("ANTHROPIC_BASE_URL").is_none());
        assert!(val["env"].get("ANTHROPIC_AUTH_TOKEN").is_none());
        write_claude_dir(dir, relay, &backups)?;
        assert_eq!(read_claude_dir(dir).active_hashes, vec![api.canonical_hash]);
        assert!(dir.join(".credentials.json").exists());
        fs::write(&settings, "{broken")?;
        assert!(write_claude_dir(dir, oauth, &backups).is_err());
        assert_eq!(fs::read_to_string(settings)?, "{broken");
        Ok(())
    }

    #[test]
    fn parses_claude_settings_and_ignores_ui_prefs_in_hash() {
        let full = serde_json::json!({
            "env": {
                "ANTHROPIC_AUTH_TOKEN": "sk-ant-api03-1234567890abcdef",
                "ANTHROPIC_BASE_URL": "https://relay.example.com/v1"
            },
            "model": "claude-sonnet-4-5",
            "theme": "dark",
            "effortLevel": "high"
        });
        let minimal = serde_json::json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://relay.example.com/v1",
                "ANTHROPIC_AUTH_TOKEN": "sk-ant-api03-1234567890abcdef"
            },
            "model": "claude-sonnet-4-5"
        });

        let m1 = parse_auth_json(AgentProvider::ClaudeCode, &full.to_string()).unwrap();
        let m2 = parse_auth_json(AgentProvider::ClaudeCode, &minimal.to_string()).unwrap();
        assert_eq!(m1.canonical_hash, m2.canonical_hash);
        assert_eq!(m1.auth_mode, "API Key");
        assert_eq!(m1.email.as_deref(), Some("relay.example.com"));
        assert_eq!(m1.plan_type, None);
        assert_eq!(m1.api_key_preview.as_deref(), Some("sk-ant...cdef"));
    }

    #[test]
    fn parses_claude_oauth_credentials() {
        let creds = serde_json::json!({
            "claudeAiOauth": {
                "accessToken": "sk-ant-oat01-abcdef1234567890",
                "refreshToken": "sk-ant-ort01-xyz",
                "subscriptionType": "max",
                "expiresAt": 1900000000
            }
        });
        let meta = parse_auth_json(AgentProvider::ClaudeCode, &creds.to_string()).unwrap();
        assert_eq!(meta.auth_mode, "OAuth");
        assert_eq!(meta.plan_type.as_deref(), Some("Max"));
    }

    #[test]
    fn parses_opencode_multi_provider_auth() {
        let raw = serde_json::json!({
            "anthropic": { "type": "oauth", "access": "tok_a", "refresh": "ref_a" },
            "openai": { "type": "api", "key": "sk-proj-1234567890wxyz" }
        });
        let meta = parse_auth_json(AgentProvider::OpenCode, &raw.to_string()).unwrap();
        assert_eq!(meta.auth_mode, "混合");
        assert_eq!(meta.email.as_deref(), Some("anthropic · openai"));
        assert_eq!(meta.plan_type.as_deref(), Some("2 个供应商"));
    }

    #[test]
    fn resolves_model_list_urls_and_parses_response() {
        assert_eq!(
            model_list_urls(AgentProvider::Codex, "").unwrap(),
            vec!["https://api.openai.com/v1/models"]
        );
        assert_eq!(
            model_list_urls(AgentProvider::ClaudeCode, "https://relay.example.com/").unwrap(),
            vec![
                "https://relay.example.com/v1/models",
                "https://relay.example.com/models"
            ]
        );
        assert_eq!(
            model_list_urls(AgentProvider::Codex, "https://aiapi.icloudsky.com/v1/").unwrap(),
            vec!["https://aiapi.icloudsky.com/v1/models"]
        );
        assert!(model_list_urls(AgentProvider::Codex, "not-a-url").is_err());

        let payload = serde_json::json!({
            "data": [
                { "id": "gpt-5.3-codex" },
                { "id": "gpt-5-mini" },
                { "id": "gpt-5.3-codex" }
            ]
        });
        assert_eq!(
            parse_models_response(&payload),
            vec!["gpt-5-mini".to_string(), "gpt-5.3-codex".to_string()]
        );
    }
}
