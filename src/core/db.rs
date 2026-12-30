use crate::provider::{self, AgentProvider, ParsedAuthMeta};
use crate::totp;
use anyhow::{Context, Result, bail};
use chrono::Local;
use rusqlite::{Connection, OptionalExtension, params};
use std::fs;
use std::path::{Path, PathBuf};

pub const PROVIDER_CODEX: &str = "codex";

#[derive(Debug, Clone)]
pub struct Account {
    pub id: i64,
    pub provider: String,
    pub name: String,
    pub email: Option<String>,
    pub plan_type: Option<String>,
    pub auth_mode: String,
    pub auth_json: String,
    pub content_hash: String,
    pub notes: String,
    #[allow(dead_code)]
    pub created_at: String,
    #[allow(dead_code)]
    pub updated_at: String,
    #[allow(dead_code)]
    pub last_used_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AccountDraft {
    pub name: String,
    pub notes: String,
    pub auth_json: String,
}

#[derive(Debug, Clone)]
pub struct TotpEntry {
    pub id: i64,
    pub name: String,
    pub secret: String,
    pub note: String,
    pub digits: u32,
    pub period: u64,
    #[allow(dead_code)]
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct TotpDraft {
    pub name: String,
    pub secret: String,
    pub note: String,
}

pub struct Database {
    pub(crate) conn: Connection,
    backup_dir: PathBuf,
}

impl Database {
    pub fn open() -> Result<Self> {
        // Redirectable data dir (used by the offscreen visual-QA harness so real data is never touched).
        for var in ["CODESHIFT_DATA_DIR", "CODESWITCHER_DATA_DIR"] {
            if let Ok(dir) = std::env::var(var) {
                if !dir.trim().is_empty() {
                    return Self::open_in_dir(PathBuf::from(dir));
                }
            }
        }
        let base_dir = dirs::data_dir()
            .or_else(dirs::home_dir)
            .context("无法定位应用数据目录")?;
        let legacy_dir = base_dir.join("CodeSwitcher");
        let data_dir = if legacy_dir.exists() {
            legacy_dir
        } else {
            base_dir.join("CodeShift")
        };
        Self::open_in_dir(data_dir)
    }

    pub fn open_in_dir(data_dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&data_dir)
            .with_context(|| format!("创建数据目录失败: {}", data_dir.display()))?;
        let backup_dir = data_dir.join("backups");
        let legacy_db = data_dir.join("codeswitcher.db");
        let db_path = if legacy_db.exists() {
            legacy_db
        } else {
            data_dir.join("codeshift.db")
        };

        let conn = Connection::open(&db_path)
            .with_context(|| format!("打开 SQLite 数据库失败: {}", db_path.display()))?;

        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;

        let mut db = Self { conn, backup_dir };
        db.init_schema()?;
        crate::vault::migrate(&mut db.conn)?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        let upgrade:bool=self.conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='scheduled_jobs' AND instr(sql, '''agy''')=0)",[],|r|r.get(0))?;
        let tx=self.conn.unchecked_transaction()?;
        if upgrade {tx.execute_batch("DROP INDEX IF EXISTS jobs_due; ALTER TABLE scheduled_jobs RENAME TO scheduled_jobs_v1;")?;}
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS accounts (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                provider TEXT NOT NULL DEFAULT 'codex',
                name TEXT NOT NULL,
                email TEXT,
                plan_type TEXT,
                auth_mode TEXT NOT NULL DEFAULT 'ChatGPT',
                auth_json TEXT NOT NULL,
                content_hash TEXT NOT NULL,
                notes TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                last_used_at TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_accounts_provider
                ON accounts(provider);

            CREATE INDEX IF NOT EXISTS idx_accounts_provider_hash
                ON accounts(provider, content_hash);

            CREATE TABLE IF NOT EXISTS scheduled_jobs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                agent TEXT NOT NULL CHECK(agent IN ('codex','claude-code','opencode','agy')),
                sid TEXT NOT NULL, title TEXT NOT NULL, cwd TEXT NOT NULL,
                due INTEGER NOT NULL, prompt TEXT NOT NULL, demo INTEGER NOT NULL,
                status TEXT NOT NULL DEFAULT '等待中', detail TEXT NOT NULL DEFAULT ''
            );
            CREATE INDEX IF NOT EXISTS jobs_due ON scheduled_jobs(status, due);

            CREATE TABLE IF NOT EXISTS daily_triggers (
                account INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                demo INTEGER NOT NULL, enabled INTEGER NOT NULL, fingerprint TEXT NOT NULL,
                last_day TEXT, result TEXT, PRIMARY KEY(account,demo)
            );
            CREATE TABLE IF NOT EXISTS trigger_cycles (
                account INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                demo INTEGER NOT NULL, fingerprint TEXT NOT NULL,
                reset_ts INTEGER NOT NULL DEFAULT 0, verified INTEGER NOT NULL DEFAULT 0,
                attempted INTEGER NOT NULL DEFAULT 0, revision INTEGER NOT NULL DEFAULT 0,
                result TEXT,
                PRIMARY KEY(account,demo)
            );
            INSERT OR IGNORE INTO trigger_cycles(account,demo,fingerprint)
                SELECT account,demo,fingerprint FROM daily_triggers;
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS totp_entries (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                secret TEXT NOT NULL,
                note TEXT NOT NULL DEFAULT '',
                digits INTEGER NOT NULL DEFAULT 6,
                period INTEGER NOT NULL DEFAULT 30,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            ",
        )?;
        if upgrade {tx.execute_batch("INSERT INTO scheduled_jobs SELECT * FROM scheduled_jobs_v1; DROP TABLE scheduled_jobs_v1;")?;}
        tx.commit()?;
        Ok(())
    }

    pub fn data_dir(&self) -> PathBuf {
        self.backup_dir
            .parent()
            .unwrap_or(&self.backup_dir)
            .to_path_buf()
    }

    pub fn cli_root(&self) -> PathBuf {
        self.backup_dir.with_file_name("cli")
    }

    pub fn backup_dir(&self) -> &Path {
        &self.backup_dir
    }

    pub fn list_accounts(&self, provider: &str) -> Result<Vec<Account>> {
        let mut stmt = self.conn.prepare(
            "
            SELECT id, provider, name, email, plan_type, auth_mode,
                   auth_json, content_hash, notes, created_at, updated_at, last_used_at
            FROM accounts
            WHERE provider = ?1
            ORDER BY created_at ASC, id ASC
            ",
        )?;

        let rows = stmt.query_map(params![provider], row_to_account)?;
        let mut accounts = Vec::new();
        for row in rows {
            accounts.push(row?);
        }
        Ok(accounts)
    }

    pub fn get_account(&self, id: i64) -> Result<Option<Account>> {
        self.conn
            .query_row(
                "
                SELECT id, provider, name, email, plan_type, auth_mode,
                       auth_json, content_hash, notes, created_at, updated_at, last_used_at
                FROM accounts
                WHERE id = ?1
                ",
                params![id],
                row_to_account,
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn find_by_hash(&self, provider: &str, content_hash: &str) -> Result<Option<Account>> {
        self.conn
            .query_row(
                "
                SELECT id, provider, name, email, plan_type, auth_mode,
                       auth_json, content_hash, notes, created_at, updated_at, last_used_at
                FROM accounts
                WHERE provider = ?1 AND content_hash = ?2
                LIMIT 1
                ",
                params![provider, content_hash],
                row_to_account,
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn create_account(&self, provider: &str, draft: &AccountDraft) -> Result<Account> {
        let agent = AgentProvider::from_id(provider);
        let meta: ParsedAuthMeta = provider::parse_auth_json(agent, &draft.auth_json)?;

        if let Some(existing) = self.find_by_hash(provider, &meta.canonical_hash)? {
            bail!("该配置已存在，账号名称为「{}」", existing.name);
        }

        let name = {
            let trimmed = draft.name.trim();
            if trimmed.is_empty() {
                provider::suggest_account_name(agent, &meta)
            } else {
                trimmed.to_string()
            }
        };

        let now = now_str();
        self.conn.execute(
            "
            INSERT INTO accounts (
                provider, name, email, plan_type, auth_mode,
                auth_json, content_hash, notes, created_at, updated_at, last_used_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, NULL)
            ",
            params![
                provider,
                name,
                meta.email,
                meta.plan_type,
                meta.auth_mode,
                crate::vault::seal(&meta.pretty_json)?,
                meta.canonical_hash,
                draft.notes.trim(),
                now,
                now,
            ],
        )?;

        let id = self.conn.last_insert_rowid();
        self.get_account(id)?
            .context("保存账号后读取记录失败")
    }

    pub fn update_account(&self, id: i64, draft: &AccountDraft) -> Result<Account> {
        let current = self
            .get_account(id)?
            .context("目标账号不存在")?;
        let agent = AgentProvider::from_id(&current.provider);
        let meta: ParsedAuthMeta = provider::parse_auth_json(agent, &draft.auth_json)?;

        if current.provider == PROVIDER_CODEX && current.content_hash != meta.canonical_hash {
            crate::cli::ensure_unbound(&self.cli_root(), id)?;
        }
        if let Some(existing) = self.find_by_hash(&current.provider, &meta.canonical_hash)? {
            if existing.id != id {
                bail!("修改后的配置与账号「{}」重复", existing.name);
            }
        }

        let name = {
            let trimmed = draft.name.trim();
            if trimmed.is_empty() {
                provider::suggest_account_name(agent, &meta)
            } else {
                trimmed.to_string()
            }
        };

        let now = now_str();
        self.conn.execute(
            "
            UPDATE accounts
            SET name = ?1,
                email = ?2,
                plan_type = ?3,
                auth_mode = ?4,
                auth_json = ?5,
                content_hash = ?6,
                notes = ?7,
                updated_at = ?8
            WHERE id = ?9
            ",
            params![
                name,
                meta.email,
                meta.plan_type,
                meta.auth_mode,
                crate::vault::seal(&meta.pretty_json)?,
                meta.canonical_hash,
                draft.notes.trim(),
                now,
                id,
            ],
        )?;

        self.get_account(id)?
            .context("更新账号后读取记录失败")
    }

    pub fn delete_account(&self, id: i64) -> Result<()> {
        crate::cli::ensure_unbound(&self.cli_root(), id)?;
        if let Some(a)=self.get_account(id)?.filter(|a|a.provider=="agy"){
           let busy:bool=self.conn.query_row("SELECT EXISTS(SELECT 1 FROM scheduled_jobs WHERE agent='agy' AND status IN ('等待中','执行中') AND sid LIKE ?1)",[format!("{}:%",a.auth_json)],|r|r.get(0))?;
           if busy{bail!("请先取消或完成这个账号的定时任务")}
        }
        self.conn
            .execute("DELETE FROM accounts WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn mark_last_used(&self, id: i64) -> Result<()> {
        let now = now_str();
        self.conn.execute(
            "UPDATE accounts SET last_used_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "
            INSERT INTO settings (key, value) VALUES (?1, ?2)
            ON CONFLICT(key) DO UPDATE SET value = excluded.value
            ",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn list_totp_entries(&self) -> Result<Vec<TotpEntry>> {
        let mut stmt = self.conn.prepare(
            "
            SELECT id, name, secret, note, digits, period, created_at
            FROM totp_entries
            ORDER BY created_at ASC, id ASC
            ",
        )?;
        let rows = stmt.query_map([], row_to_totp)?;
        let mut entries = Vec::new();
        for row in rows {
            entries.push(row?);
        }
        Ok(entries)
    }

    pub fn get_totp_entry(&self, id: i64) -> Result<Option<TotpEntry>> {
        self.conn
            .query_row(
                "
                SELECT id, name, secret, note, digits, period, created_at
                FROM totp_entries
                WHERE id = ?1
                ",
                params![id],
                row_to_totp,
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn create_totp_entry(&self, draft: &TotpDraft) -> Result<TotpEntry> {
        let parsed = totp::parse_totp_secret(&draft.secret)?;
        let name = {
            let trimmed = draft.name.trim();
            if !trimmed.is_empty() {
                trimmed.to_string()
            } else if let Some(suggested) = parsed.suggested_name {
                suggested
            } else {
                bail!("请填写 2FA 名称");
            }
        };

        let now = now_str();
        self.conn.execute(
            "
            INSERT INTO totp_entries (name, secret, note, digits, period, created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ",
            params![
                name,
                crate::vault::seal(&parsed.normalized_secret)?,
                draft.note.trim(),
                parsed.digits as i64,
                parsed.period as i64,
                now,
                now,
            ],
        )?;

        let id = self.conn.last_insert_rowid();
        self.get_totp_entry(id)?.context("保存 2FA 后读取失败")
    }

    pub fn update_totp_entry(&self, id: i64, draft: &TotpDraft) -> Result<TotpEntry> {
        let parsed = totp::parse_totp_secret(&draft.secret)?;
        let name = {
            let trimmed = draft.name.trim();
            if !trimmed.is_empty() {
                trimmed.to_string()
            } else if let Some(suggested) = parsed.suggested_name {
                suggested
            } else {
                bail!("请填写 2FA 名称");
            }
        };

        let now = now_str();
        self.conn.execute(
            "
            UPDATE totp_entries
            SET name = ?1, secret = ?2, note = ?3, digits = ?4, period = ?5, updated_at = ?6
            WHERE id = ?7
            ",
            params![
                name,
                crate::vault::seal(&parsed.normalized_secret)?,
                draft.note.trim(),
                parsed.digits as i64,
                parsed.period as i64,
                now,
                id,
            ],
        )?;

        self.get_totp_entry(id)?.context("更新 2FA 后读取失败")
    }

    pub fn delete_totp_entry(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM totp_entries WHERE id = ?1", params![id])?;
        Ok(())
    }
}

fn row_to_totp(row: &rusqlite::Row<'_>) -> rusqlite::Result<TotpEntry> {
    Ok(TotpEntry {
        id: row.get(0)?,
        name: row.get(1)?,
        secret: crate::vault::read(row,2)?,
        note: row.get(3)?,
        digits: row.get::<_, i64>(4)?.clamp(6, 8) as u32,
        period: row.get::<_, i64>(5)?.max(1) as u64,
        created_at: row.get(6)?,
    })
}

fn row_to_account(row: &rusqlite::Row<'_>) -> rusqlite::Result<Account> {
    Ok(Account {
        id: row.get(0)?,
        provider: row.get(1)?,
        name: row.get(2)?,
        email: row.get(3)?,
        plan_type: row.get(4)?,
        auth_mode: row.get(5)?,
        auth_json: crate::vault::read(row,6)?,
        content_hash: row.get(7)?,
        notes: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        last_used_at: row.get(11)?,
    })
}

fn now_str() -> String {
    Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crud_accounts_and_dedup() {
        let tmp = std::env::temp_dir().join(format!(
            "codeswitcher-test-{}",
            Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let db = Database::open_in_dir(tmp.clone()).unwrap();

        let created = db
            .create_account(
                PROVIDER_CODEX,
                &AccountDraft {
                    name: "Work".to_string(),
                    notes: "Main account".to_string(),
                    auth_json: r#"{"OPENAI_API_KEY":"sk-proj-1234567890abcdef"}"#.to_string(),
                },
            )
            .unwrap();
        assert_eq!(created.name, "Work");
        assert_eq!(created.auth_mode, "API Key");

        // Duplicate auth_json should error
        let dup = db.create_account(
            PROVIDER_CODEX,
            &AccountDraft {
                name: "Dup".to_string(),
                notes: "".to_string(),
                auth_json: r#"{ "OPENAI_API_KEY" : "sk-proj-1234567890abcdef" }"#.to_string(),
            },
        );
        assert!(dup.is_err());

        db.mark_last_used(created.id).unwrap();
        let list = db.list_accounts(PROVIDER_CODEX).unwrap();
        assert_eq!(list.len(), 1);
        assert!(list[0].last_used_at.is_some());

        let updated = db
            .update_account(
                created.id,
                &AccountDraft {
                    name: "Work Renamed".to_string(),
                    notes: "Updated".to_string(),
                    auth_json: created.auth_json.clone(),
                },
            )
            .unwrap();
        assert_eq!(updated.name, "Work Renamed");

        db.delete_account(created.id).unwrap();
        assert!(db.list_accounts(PROVIDER_CODEX).unwrap().is_empty());

        // TOTP CRUD
        let t = db
            .create_totp_entry(&TotpDraft {
                name: "OpenAI 主号".to_string(),
                secret: "jbsw y3dp-ehpk 3pxp".to_string(),
                note: "测试".to_string(),
            })
            .unwrap();
        assert_eq!(t.secret, "JBSWY3DPEHPK3PXP");
        assert_eq!(db.list_totp_entries().unwrap().len(), 1);
        let t2 = db
            .update_totp_entry(
                t.id,
                &TotpDraft {
                    name: "OpenAI 改名".to_string(),
                    secret: t.secret.clone(),
                    note: "更新备注".to_string(),
                },
            )
            .unwrap();
        assert_eq!(t2.name, "OpenAI 改名");
        db.delete_totp_entry(t.id).unwrap();
        assert!(db.list_totp_entries().unwrap().is_empty());

        let _ = fs::remove_dir_all(tmp);
    }
}
