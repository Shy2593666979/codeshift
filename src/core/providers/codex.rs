use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Local;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ParsedAuthMeta {
    pub canonical_hash: String,
    pub pretty_json: String,
    pub auth_mode: String,
    pub email: Option<String>,
    pub plan_type: Option<String>,
    pub account_id: Option<String>,
    pub api_key_preview: Option<String>,
    #[allow(dead_code)]
    pub token_expires_at: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct DiskAuthState {
    #[allow(dead_code)]
    pub path: PathBuf,
    pub exists: bool,
    pub raw_json: Option<String>,
    pub meta: Option<ParsedAuthMeta>,
    pub error: Option<String>,
}

pub fn codex_dir() -> Result<PathBuf> {
    if let Ok(codex_home) = std::env::var("CODEX_HOME") {
        let trimmed = codex_home.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    let home = dirs::home_dir().context("无法获取当前用户主目录")?;
    Ok(home.join(".codex"))
}

pub fn codex_auth_path() -> Result<PathBuf> {
    Ok(codex_dir()?.join("auth.json"))
}

pub fn parse_auth_json(raw: &str) -> Result<ParsedAuthMeta> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("auth.json 内容不能为空");
    }

    let value: Value =
        serde_json::from_str(trimmed).map_err(|e| anyhow::anyhow!("JSON 格式无效: {e}"))?;

    if !value.is_object() {
        bail!("auth.json 必须是有效的 JSON 对象（以 {{ 开头）");
    }

    // Canonicalize recursively by sorting all object keys so hash is independent of
    // formatting, key order, or Cargo's `serde_json/preserve_order` feature unification.
    let mut canonical = String::new();
    write_canonical_json(&value, &mut canonical)?;
    let mut hasher = Sha256::new();
    hasher.update(canonical.as_bytes());
    let canonical_hash = format!("{:x}", hasher.finalize());

    let pretty_json = serde_json::to_string_pretty(&value)?;

    let mut email: Option<String> = None;
    let mut plan_type: Option<String> = None;
    let mut token_expires_at: Option<i64> = None;

    let account_id = value
        .pointer("/tokens/account_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    for token_ptr in ["/tokens/id_token", "/tokens/access_token"] {
        if let Some(jwt) = value.pointer(token_ptr).and_then(|v| v.as_str()) {
            if let Some(claims) = decode_jwt_payload(jwt) {
                if email.is_none() {
                    email = claims
                        .get("email")
                        .and_then(|v| v.as_str())
                        .or_else(|| {
                            claims
                                .pointer("/https:~1~1api.openai.com~1profile/email")
                                .and_then(|v| v.as_str())
                        })
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToString::to_string);
                }
                if plan_type.is_none() {
                    plan_type = claims
                        .pointer("/https:~1~1api.openai.com~1auth/chatgpt_plan_type")
                        .and_then(|v| v.as_str())
                        .map(format_plan_type);
                }
                if token_expires_at.is_none() {
                    token_expires_at = claims.get("exp").and_then(|v| v.as_i64());
                }
            }
        }
    }

    let api_key_preview = value
        .get("OPENAI_API_KEY")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(mask_secret);

    let raw_auth_mode = value
        .get("auth_mode")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let has_tokens = value
        .get("tokens")
        .and_then(|v| v.as_object())
        .map(|m| !m.is_empty())
        .unwrap_or(false);

    let auth_mode = match raw_auth_mode {
        Some(m) if m.eq_ignore_ascii_case("chatgpt") => "ChatGPT".to_string(),
        Some(m) if m.eq_ignore_ascii_case("apikey") || m.eq_ignore_ascii_case("api_key") => {
            "API Key".to_string()
        }
        Some(other) => other.to_string(),
        None if has_tokens => "ChatGPT".to_string(),
        None if api_key_preview.is_some() => "API Key".to_string(),
        None => "Custom".to_string(),
    };

    Ok(ParsedAuthMeta {
        canonical_hash,
        pretty_json,
        auth_mode,
        email,
        plan_type,
        account_id,
        api_key_preview,
        token_expires_at,
    })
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

pub fn read_disk_auth() -> DiskAuthState {
    let path = match codex_auth_path() {
        Ok(p) => p,
        Err(err) => {
            return DiskAuthState {
                path: PathBuf::from(".codex/auth.json"),
                exists: false,
                raw_json: None,
                meta: None,
                error: Some(err.to_string()),
            };
        }
    };

    if !path.exists() {
        return DiskAuthState {
            path,
            exists: false,
            raw_json: None,
            meta: None,
            error: None,
        };
    }

    match fs::read_to_string(&path) {
        Ok(raw) => match parse_auth_json(&raw) {
            Ok(meta) => DiskAuthState {
                path,
                exists: true,
                raw_json: Some(raw),
                meta: Some(meta),
                error: None,
            },
            Err(err) => DiskAuthState {
                path,
                exists: true,
                raw_json: Some(raw),
                meta: None,
                error: Some(err.to_string()),
            },
        },
        Err(err) => DiskAuthState {
            path,
            exists: true,
            raw_json: None,
            meta: None,
            error: Some(format!("读取 auth.json 失败: {err}")),
        },
    }
}

pub fn write_disk_auth(raw_json: &str, backup_dir: &Path) -> Result<ParsedAuthMeta> {
    let meta = parse_auth_json(raw_json)?;
    let target_path = codex_auth_path()?;
    let parent_dir = target_path
        .parent()
        .context("无法解析 .codex 目录路径")?;

    fs::create_dir_all(parent_dir)
        .with_context(|| format!("创建目录失败: {}", parent_dir.display()))?;

    // Backup existing auth.json before overwriting
    if target_path.exists() {
        backup_existing_auth(&target_path,backup_dir).context("备份失败，已保留原凭证")?;
    }

    let payload = format!("{}\n", meta.pretty_json);
    let tmp_path = parent_dir.join(format!(
        "auth.json.codeswitcher-{}.tmp",
        std::process::id()
    ));

    fs::write(&tmp_path, payload.as_bytes())
        .with_context(|| format!("写入临时文件失败: {}", tmp_path.display()))?;

    if let Err(rename_err) = fs::rename(&tmp_path, &target_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(rename_err).context("无法原子替换 auth.json，已保留原凭证");
    }

    Ok(meta)
}

fn backup_existing_auth(target_path: &Path, backup_dir: &Path) -> Result<()> {
    fs::create_dir_all(backup_dir)?;
    let timestamp = Local::now().format("%Y%m%d_%H%M%S_%3f");
    let backup_path = backup_dir.join(format!("auth.{timestamp}.json.dpapi"));
    crate::vault::backup(target_path,&backup_path)?;

    // Keep only the latest 20 backups
    let mut entries: Vec<_> = fs::read_dir(backup_dir)?
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_str()
                .map(|n| n.starts_with("auth.") && n.ends_with(".json.dpapi"))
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

pub fn suggest_account_name(meta: &ParsedAuthMeta) -> String {
    if let Some(email) = &meta.email {
        return email.clone();
    }
    if let Some(key) = &meta.api_key_preview {
        return format!("API Key ({key})");
    }
    if let Some(id) = &meta.account_id {
        let short: String = id.chars().take(8).collect();
        return format!("Codex {short}");
    }
    format!("Codex {}", Local::now().format("%m-%d %H:%M"))
}

#[allow(dead_code)]
pub fn open_codex_folder() -> Result<()> {
    let dir = codex_dir()?;
    fs::create_dir_all(&dir)?;
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer.exe")
            .arg(&dir)
            .spawn()
            .context("无法打开资源管理器")?;
    }
    Ok(())
}

fn decode_jwt_payload(jwt: &str) -> Option<Value> {
    let mut parts = jwt.split('.');
    let _header = parts.next()?;
    let payload_b64 = parts.next()?.trim_end_matches('=');
    let bytes = URL_SAFE_NO_PAD.decode(payload_b64).ok()?;
    serde_json::from_slice::<Value>(&bytes).ok()
}

fn format_plan_type(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "plus" => "Plus".to_string(),
        "pro" => "Pro".to_string(),
        "team" => "Team".to_string(),
        "enterprise" => "Enterprise".to_string(),
        "free" => "Free".to_string(),
        "edu" => "Edu".to_string(),
        other if !other.is_empty() => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        }
        _ => String::new(),
    }
}

fn mask_secret(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() <= 10 {
        return "****".to_string();
    }
    let prefix: String = chars.iter().take(6).collect();
    let suffix: String = chars.iter().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    format!("{prefix}...{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_hash_ignores_whitespace_and_key_order() {
        let a = r#"{"b": 2, "a": 1}"#;
        let b = "{\n  \"a\": 1,\n  \"b\": 2\n}";
        let ma = parse_auth_json(a).unwrap();
        let mb = parse_auth_json(b).unwrap();
        assert_eq!(ma.canonical_hash, mb.canonical_hash);
    }

    #[test]
    fn parses_jwt_email_and_plan() {
        let payload = serde_json::json!({
            "email": "alice@example.com",
            "exp": 1900000000,
            "https://api.openai.com/auth": {
                "chatgpt_plan_type": "pro"
            }
        });
        let encoded = URL_SAFE_NO_PAD.encode(payload.to_string().as_bytes());
        let jwt = format!("eyJhbGciOiJub25lIn0.{encoded}.sig");
        let auth = serde_json::json!({
            "OPENAI_API_KEY": null,
            "tokens": {
                "id_token": jwt,
                "account_id": "acc_1234567890"
            }
        });

        let meta = parse_auth_json(&auth.to_string()).unwrap();
        assert_eq!(meta.email.as_deref(), Some("alice@example.com"));
        assert_eq!(meta.plan_type.as_deref(), Some("Pro"));
        assert_eq!(meta.auth_mode, "ChatGPT");
        assert_eq!(meta.token_expires_at, Some(1900000000));
    }

    #[test]
    fn parses_api_key_mode() {
        let auth = r#"{"OPENAI_API_KEY": "sk-proj-1234567890abcdef"}"#;
        let meta = parse_auth_json(auth).unwrap();
        assert_eq!(meta.auth_mode, "API Key");
        assert_eq!(meta.api_key_preview.as_deref(), Some("sk-pro...cdef"));
    }
}
