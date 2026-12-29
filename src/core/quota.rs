use crate::provider::AgentProvider;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;

const CODEX_USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";
const CLAUDE_USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotaWindow {
    /// Short label such as "5H" or "周"
    pub label: String,
    /// Remaining quota percentage (0..=100)
    pub remaining_pct: u8,
    /// Optional Unix timestamp in seconds when this window resets
    pub reset_at: Option<i64>,
}

impl QuotaWindow {
    pub fn reset_hint(&self, now_ts: i64) -> Option<String> {
        let reset_at = self.reset_at?;
        let diff = reset_at - now_ts;
        if diff <= 0 {
            return None;
        }
        if diff < 3600 {
            Some(format!("{}m后", (diff / 60).max(1)))
        } else if diff < 86_400 {
            Some(format!("{}h后", (diff + 1800) / 3600))
        } else {
            Some(format!("{}天后", (diff + 43_200) / 86_400))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountQuota {
    pub primary: Option<QuotaWindow>,
    pub secondary: Option<QuotaWindow>,
}

impl AccountQuota {
    pub fn is_empty(&self) -> bool {
        self.primary.is_none() && self.secondary.is_none()
    }

    pub fn windows(&self) -> Vec<&QuotaWindow> {
        let mut out = Vec::with_capacity(2);
        if let Some(w) = &self.primary {
            out.push(w);
        }
        if let Some(w) = &self.secondary {
            out.push(w);
        }
        out
    }
}

pub fn is_demo_mode() -> bool {
    std::env::var("CODESWITCHER_DEMO").ok().as_deref() == Some("1")
}

/// Fast offline check: returns true only when this saved credential has an OAuth token
/// that can query a 5H / weekly quota endpoint (Codex ChatGPT OAuth or Claude Code OAuth).
pub fn supports_quota(provider: AgentProvider, auth_json: &str) -> bool {
    match provider {
        AgentProvider::Codex => extract_codex_oauth(auth_json).is_some(),
        AgentProvider::ClaudeCode => extract_claude_oauth_token(auth_json).is_some(),
        AgentProvider::Agy | AgentProvider::OpenCode => false,
    }
}

/// Sample quotas for offscreen visual QA (`CODESWITCHER_DEMO=1` only).
/// Never used in normal runs.
pub fn demo_quota_for(
    provider: AgentProvider,
    account_name: &str,
    auth_json: &str,
) -> Option<AccountQuota> {
    if !is_demo_mode() || !supports_quota(provider, auth_json) {
        return None;
    }
    let now = Utc::now().timestamp();
    match provider {
        AgentProvider::Codex => {
            if account_name.contains("主力") {
                Some(AccountQuota {
                    primary: Some(QuotaWindow {
                        label: "5H".to_string(),
                        remaining_pct: 86,
                        reset_at: Some(now + 3 * 3600 + 20 * 60),
                    }),
                    secondary: Some(QuotaWindow {
                        label: "周".to_string(),
                        remaining_pct: 72,
                        reset_at: Some(now + 4 * 86_400),
                    }),
                })
            } else if account_name.contains("备用") {
                Some(AccountQuota {
                    primary: Some(QuotaWindow {
                        label: "5H".to_string(),
                        remaining_pct: 38,
                        reset_at: Some(now + 2 * 3600),
                    }),
                    secondary: Some(QuotaWindow {
                        label: "周".to_string(),
                        remaining_pct: 61,
                        reset_at: Some(now + 5 * 86_400),
                    }),
                })
            } else {
                Some(AccountQuota {
                    primary: Some(QuotaWindow {
                        label: "5H".to_string(),
                        remaining_pct: 12,
                        reset_at: Some(now + 42 * 60),
                    }),
                    secondary: Some(QuotaWindow {
                        label: "周".to_string(),
                        remaining_pct: 29,
                        reset_at: Some(now + 2 * 86_400),
                    }),
                })
            }
        }
        AgentProvider::ClaudeCode => Some(AccountQuota {
            primary: Some(QuotaWindow {
                label: "5H".to_string(),
                remaining_pct: 76,
                reset_at: Some(now + 4 * 3600),
            }),
            secondary: Some(QuotaWindow {
                label: "周".to_string(),
                remaining_pct: 54,
                reset_at: Some(now + 3 * 86_400),
            }),
        }),
        AgentProvider::Agy | AgentProvider::OpenCode => None,
    }
}

fn http_client() -> Option<&'static reqwest::blocking::Client> {
    static CLIENT: OnceLock<Option<reqwest::blocking::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::blocking::Client::builder()
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(10))
                .pool_idle_timeout(Duration::from_secs(30))
                .build()
                .ok()
        })
        .as_ref()
}

/// Fetches real live quota for an account. Returns `None` silently if the account
/// doesn't support quota, token is expired/invalid, or the network request fails.
pub fn fetch_account_quota(provider: AgentProvider, auth_json: &str) -> Option<AccountQuota> {
    if is_demo_mode() {
        return None;
    }
    match provider {
        AgentProvider::Codex => fetch_codex_quota(auth_json),
        AgentProvider::ClaudeCode => fetch_claude_quota(auth_json),
        AgentProvider::Agy | AgentProvider::OpenCode => None,
    }
}

fn fetch_codex_quota(auth_json: &str) -> Option<AccountQuota> {
    parse_codex_usage_response(&codex_usage(auth_json)?, Utc::now().timestamp())
}

pub(crate) fn codex_usage(auth_json: &str) -> Option<Value> {
    let (access_token, account_id) = extract_codex_oauth(auth_json)?;
    let client = http_client()?;

    let mut req = client
        .get(CODEX_USAGE_URL)
        .header("Authorization", format!("Bearer {access_token}"))
        .header("Accept", "application/json")
        .header("User-Agent", "codex-cli/0.1.0");

    if let Some(acc_id) = account_id {
        req = req.header("ChatGPT-Account-Id", acc_id);
    }

    let resp = req.send().ok()?;
    if !resp.status().is_success() {
        return None;
    }

    resp.json().ok()
}

fn fetch_claude_quota(auth_json: &str) -> Option<AccountQuota> {
    let access_token = extract_claude_oauth_token(auth_json)?;
    let client = http_client()?;

    let resp = client
        .get(CLAUDE_USAGE_URL)
        .header("Authorization", format!("Bearer {access_token}"))
        .header("anthropic-beta", "oauth-2025-04-20")
        .header("Accept", "application/json")
        .header("User-Agent", "claude-code/1.0")
        .send()
        .ok()?;

    if !resp.status().is_success() {
        return None;
    }

    let payload: Value = resp.json().ok()?;
    parse_claude_usage_response(&payload)
}

fn extract_codex_oauth(auth_json: &str) -> Option<(String, Option<String>)> {
    let value: Value = serde_json::from_str(auth_json.trim()).ok()?;
    let access_token = value
        .pointer("/tokens/access_token")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();

    let mut account_id = value
        .pointer("/tokens/account_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    if account_id.is_none() {
        account_id = decode_jwt_payload(&access_token)
            .and_then(|claims| {
                claims
                    .pointer("/https:~1~1api.openai.com~1auth/chatgpt_account_id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
            });
    }

    Some((access_token, account_id))
}

fn extract_claude_oauth_token(auth_json: &str) -> Option<String> {
    let value: Value = serde_json::from_str(auth_json.trim()).ok()?;
    value
        .pointer("/claudeAiOauth/accessToken")
        .or_else(|| value.get("accessToken"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn decode_jwt_payload(jwt: &str) -> Option<Value> {
    let payload_b64 = jwt.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload_b64).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn parse_codex_usage_response(payload: &Value, now_ts: i64) -> Option<AccountQuota> {
    let rate_limit = payload.get("rate_limit").unwrap_or(payload);
    let primary = rate_limit
        .get("primary_window")
        .and_then(|w| parse_codex_window(w, "5H", now_ts));
    let secondary = rate_limit
        .get("secondary_window")
        .and_then(|w| parse_codex_window(w, "周", now_ts));

    let quota = AccountQuota { primary, secondary };
    if quota.is_empty() { None } else { Some(quota) }
}

fn parse_codex_window(window: &Value, fallback_label: &str, now_ts: i64) -> Option<QuotaWindow> {
    if !window.is_object() {
        return None;
    }
    let used_pct = window.get("used_percent").and_then(value_to_f64)?;
    let remaining_pct = ((100.0 - used_pct).round() as i32).clamp(0, 100) as u8;

    let label = match window
        .get("limit_window_seconds")
        .and_then(|v| v.as_i64())
    {
        Some(secs) if secs >= 5 * 86_400 => "周".to_string(),
        Some(secs) if secs >= 3600 && secs <= 24 * 3600 => format!("{}H", (secs + 1800) / 3600),
        _ => fallback_label.to_string(),
    };

    let reset_at = window
        .get("reset_at")
        .and_then(|v| v.as_i64())
        .or_else(|| {
            window
                .get("reset_after_seconds")
                .and_then(|v| v.as_i64())
                .filter(|s| *s > 0)
                .map(|s| now_ts + s)
        });

    Some(QuotaWindow {
        label,
        remaining_pct,
        reset_at,
    })
}

pub fn parse_claude_usage_response(payload: &Value) -> Option<AccountQuota> {
    let primary = payload
        .get("five_hour")
        .and_then(|w| parse_claude_window(w, "5H"));
    let secondary = payload
        .get("seven_day")
        .and_then(|w| parse_claude_window(w, "周"));

    let quota = AccountQuota { primary, secondary };
    if quota.is_empty() { None } else { Some(quota) }
}

fn parse_claude_window(window: &Value, label: &str) -> Option<QuotaWindow> {
    if !window.is_object() {
        return None;
    }
    let utilization = window.get("utilization").and_then(value_to_f64)?;
    let remaining_pct = ((100.0 - utilization).round() as i32).clamp(0, 100) as u8;
    let reset_at = window
        .get("resets_at")
        .and_then(|v| v.as_str())
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.timestamp());

    Some(QuotaWindow {
        label: label.to_string(),
        remaining_pct,
        reset_at,
    })
}

fn value_to_f64(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_i64().map(|n| n as f64))
        .or_else(|| value.as_u64().map(|n| n as f64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_codex_wham_usage_windows() {
        let now = 1_784_500_000;
        let payload = serde_json::json!({
            "plan_type": "plus",
            "rate_limit": {
                "allowed": true,
                "primary_window": {
                    "used_percent": 18,
                    "limit_window_seconds": 18000,
                    "reset_at": now + 7200
                },
                "secondary_window": {
                    "used_percent": 42.6,
                    "limit_window_seconds": 604800,
                    "reset_after_seconds": 259200
                }
            }
        });

        let quota = parse_codex_usage_response(&payload, now).unwrap();
        let p = quota.primary.unwrap();
        let s = quota.secondary.unwrap();
        assert_eq!(p.label, "5H");
        assert_eq!(p.remaining_pct, 82);
        assert_eq!(p.reset_hint(now).as_deref(), Some("2h后"));

        assert_eq!(s.label, "周");
        assert_eq!(s.remaining_pct, 57);
        assert_eq!(s.reset_hint(now).as_deref(), Some("3天后"));
    }

    #[test]
    fn parses_claude_oauth_usage_windows() {
        let payload = serde_json::json!({
            "five_hour": {
                "utilization": 37.0,
                "resets_at": "2026-12-25T14:00:00+00:00"
            },
            "seven_day": {
                "utilization": 65.5,
                "resets_at": "2026-12-30T12:00:00+00:00"
            }
        });

        let quota = parse_claude_usage_response(&payload).unwrap();
        let p = quota.primary.unwrap();
        let s = quota.secondary.unwrap();
        assert_eq!(p.label, "5H");
        assert_eq!(p.remaining_pct, 63);
        assert!(p.reset_at.is_some());

        assert_eq!(s.label, "周");
        assert_eq!(s.remaining_pct, 35);
        assert!(s.reset_at.is_some());
    }

    #[test]
    fn empty_or_invalid_usage_returns_none() {
        assert!(parse_codex_usage_response(&serde_json::json!({}), 1000).is_none());
        assert!(parse_claude_usage_response(&serde_json::json!({"five_hour": null})).is_none());
    }

    #[test]
    fn detects_oauth_vs_api_key_support() {
        let codex_oauth = r#"{"tokens":{"access_token":"tok_123","account_id":"acc_1"}}"#;
        let codex_api = r#"{"OPENAI_API_KEY":"sk-proj-123"}"#;
        let cc_oauth = r#"{"claudeAiOauth":{"accessToken":"sk-ant-oat01-xxx"}}"#;
        let cc_settings = r#"{"env":{"ANTHROPIC_AUTH_TOKEN":"sk-relay"}}"#;

        assert!(supports_quota(AgentProvider::Codex, codex_oauth));
        assert!(!supports_quota(AgentProvider::Codex, codex_api));
        assert!(supports_quota(AgentProvider::ClaudeCode, cc_oauth));
        assert!(!supports_quota(AgentProvider::ClaudeCode, cc_settings));
        assert!(!supports_quota(AgentProvider::OpenCode, codex_oauth));
    }
}
