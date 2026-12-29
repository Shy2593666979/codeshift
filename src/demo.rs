//! Demo / visual-QA support. Entirely inert unless `CODESWITCHER_DEMO=1` is set.
//!
//! It seeds a throw-away database (pointed to by `CODESWITCHER_DATA_DIR`) with realistic
//! sample data so every screen can be screenshot without touching the user's real data,
//! the real `~/.codex`, `~/.claude`, `~/.local/share/opencode`, or the mouse.

use crate::db::{AccountDraft, Database, PROVIDER_CODEX, TotpDraft};
use crate::provider::{self, AgentProvider};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

fn jwt(email: &str, plan: &str) -> String {
    let payload = serde_json::json!({
        "email": email,
        "exp": 1_900_000_000u64,
        "https://api.openai.com/auth": { "chatgpt_plan_type": plan }
    });
    format!(
        "{}.{}.sig",
        URL_SAFE_NO_PAD.encode(br#"{"alg":"none"}"#),
        URL_SAFE_NO_PAD.encode(payload.to_string())
    )
}

fn chatgpt_auth(email: &str, plan: &str, account_id: &str) -> String {
    serde_json::json!({
        "OPENAI_API_KEY": null,
        "tokens": {
            "id_token": jwt(email, plan),
            "access_token": jwt(email, plan),
            "refresh_token": "rt_demo_refresh_token",
            "account_id": account_id
        },
        "last_refresh": "2026-12-25T00:00:00Z"
    })
    .to_string()
}

pub fn seed_if_requested(db: &Database) {
    if std::env::var("CODESWITCHER_DEMO").ok().as_deref() != Some("1") {
        return;
    }

    // Seed Codex
    if db.list_accounts(PROVIDER_CODEX).unwrap_or_default().is_empty() {
        let samples = [
            (
                "主力账号",
                "日常开发主力",
                chatgpt_auth("alice@company.com", "pro", "acc_9f82a1c4d7"),
            ),
            (
                "个人备用",
                "个人项目专用",
                chatgpt_auth("me@gmail.com", "plus", "acc_51b7e0aa32"),
            ),
            (
                "团队共享号",
                "代码审查额度",
                chatgpt_auth("team@org.dev", "team", "acc_77c0d93be1"),
            ),
            (
                "自动化脚本",
                "CI 使用",
                serde_json::json!({ "OPENAI_API_KEY": "sk-proj-8f2aXQ91Lm03TzvNc4bEw7" })
                    .to_string(),
            ),
        ];

        let mut created = Vec::new();
        for (name, notes, auth_json) in samples {
            if let Ok(acc) = db.create_account(
                PROVIDER_CODEX,
                &AccountDraft {
                    name: name.to_string(),
                    notes: notes.to_string(),
                    auth_json,
                },
            ) {
                created.push(acc);
            }
        }

        if std::env::var("CODEX_HOME").is_ok() {
            if let Some(first) = created.first() {
                let _ = provider::write_disk_auth(
                    AgentProvider::Codex,
                    &first.auth_json,
                    db.backup_dir(),
                );
                let _ = db.mark_last_used(first.id);
            }
            if let Some(second) = created.get(1) {
                let _ = db.mark_last_used(second.id);
            }
        }
    }

    if db.list_accounts("agy").unwrap_or_default().is_empty(){
        for (key,name) in [("default","本机 agy"),("11111111111111111111111111111111","工作账号")]{
            let _=db.create_account("agy",&AccountDraft{name:name.into(),auth_json:key.into(),notes:String::new()});
        }
    }
    // Seed Claude Code
    if db
        .list_accounts(AgentProvider::ClaudeCode.id())
        .unwrap_or_default()
        .is_empty()
    {
        let cc_samples = [
            (
                "主力中转站",
                "日常编码主力通道",
                serde_json::json!({
                    "env": {
                        "ANTHROPIC_AUTH_TOKEN": "sk-ant-relay-88a1c0de92f44b71",
                        "ANTHROPIC_BASE_URL": "https://relay.codefast.dev/v1",
                        "ANTHROPIC_DEFAULT_SONNET_MODEL": "claude-sonnet-4-5"
                    },
                    "model": "claude-sonnet-4-5"
                })
                .to_string(),
            ),
            (
                "Claude Max 订阅",
                "官方 OAuth 订阅凭证",
                serde_json::json!({
                    "claudeAiOauth": {
                        "accessToken": "sk-ant-oat01-9911aabbccdd4455",
                        "refreshToken": "sk-ant-ort01-demo-refresh",
                        "subscriptionType": "max",
                        "expiresAt": 1_900_000_000u64
                    }
                })
                .to_string(),
            ),
            (
                "官方直连 Key",
                "备用按量计费",
                serde_json::json!({
                    "env": {
                        "ANTHROPIC_API_KEY": "sk-ant-api03-4422ffeeddcc8899",
                        "ANTHROPIC_BASE_URL": "https://api.anthropic.com"
                    },
                    "model": "claude-opus-4-1"
                })
                .to_string(),
            ),
        ];

        let mut created = Vec::new();
        for (name, notes, auth_json) in cc_samples {
            if let Ok(acc) = db.create_account(
                AgentProvider::ClaudeCode.id(),
                &AccountDraft {
                    name: name.to_string(),
                    notes: notes.to_string(),
                    auth_json,
                },
            ) {
                created.push(acc);
            }
        }

        if std::env::var("CLAUDE_CONFIG_DIR").is_ok() {
            if let Some(first) = created.first() {
                let _ = provider::write_disk_auth(
                    AgentProvider::ClaudeCode,
                    &first.auth_json,
                    db.backup_dir(),
                );
                let _ = db.mark_last_used(first.id);
            }
        }
    }

    // Seed OpenCode
    if db
        .list_accounts(AgentProvider::OpenCode.id())
        .unwrap_or_default()
        .is_empty()
    {
        let oc_samples = [
            (
                "主力多模型配置",
                "Anthropic + OpenAI + DeepSeek",
                serde_json::json!({
                    "anthropic": { "type": "oauth", "access": "tok_ant_demo", "refresh": "ref_ant_demo" },
                    "openai": { "type": "api", "key": "sk-proj-9012abcd3456efgh" },
                    "deepseek": { "type": "api", "key": "sk-ds-88442211aabbccdd" }
                })
                .to_string(),
            ),
            (
                "纯 API Key 工作组",
                "OpenRouter + Google",
                serde_json::json!({
                    "openrouter": { "type": "api", "key": "sk-or-v1-445566778899aabb" },
                    "google": { "type": "api", "key": "AIzaSyDemoKey1234567890" }
                })
                .to_string(),
            ),
        ];

        let mut created = Vec::new();
        for (name, notes, auth_json) in oc_samples {
            if let Ok(acc) = db.create_account(
                AgentProvider::OpenCode.id(),
                &AccountDraft {
                    name: name.to_string(),
                    notes: notes.to_string(),
                    auth_json,
                },
            ) {
                created.push(acc);
            }
        }

        if std::env::var("OPENCODE_DATA_DIR").is_ok() {
            if let Some(first) = created.first() {
                let _ = provider::write_disk_auth(
                    AgentProvider::OpenCode,
                    &first.auth_json,
                    db.backup_dir(),
                );
                let _ = db.mark_last_used(first.id);
            }
        }
    }

    // Seed TOTP
    if db.list_totp_entries().unwrap_or_default().is_empty() {
        for (name, secret, note) in [
            ("OpenAI 主号", "JBSWY3DPEHPK3PXP", "主力邮箱二次验证"),
            ("GitHub 工作号", "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", "开发账号"),
            ("团队共享号", "MFRGGZDFMZTWQ2LKNNWG23TPOBYXE43U", "组织管理后台"),
        ] {
            let _ = db.create_totp_entry(&TotpDraft {
                name: name.to_string(),
                secret: secret.to_string(),
                note: note.to_string(),
            });
        }
    }
}
