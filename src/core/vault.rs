//! Windows user-scoped storage. Only the clients' live files use their native formats.
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, Row, params};
use std::{
    fs,
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};

const PREFIX: &str = "dpapi:v1:";

fn transform(bytes: &[u8], protect: bool) -> Result<Vec<u8>> {
    ensure!(!bytes.is_empty(), "凭证为空");
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into()?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // DPAPI borrows the input only during the call. Its returned allocation belongs
    // to LocalFree, and is copied before it is released.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        ensure!(!out.pbData.is_null(), "DPAPI 未返回数据");
        let data = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(data)
    }
}

pub fn seal(text: &str) -> Result<String> {
    Ok(format!(
        "{PREFIX}{}",
        STANDARD.encode(transform(text.as_bytes(), true)?)
    ))
}

pub fn open(text: &str) -> Result<String> {
    let Some(data) = text.strip_prefix(PREFIX) else {
        return Ok(text.to_owned());
    };
    Ok(String::from_utf8(transform(
        &STANDARD.decode(data)?,
        false,
    )?)?)
}

pub fn read(row: &Row<'_>, idx: usize) -> rusqlite::Result<String> {
    open(&row.get::<_, String>(idx)?).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(idx, rusqlite::types::Type::Text, e.into())
    })
}

pub fn backup(source: &Path, dest: &Path) -> Result<()> {
    let data = seal(&fs::read_to_string(source)?)?;
    use std::io::Write;
    let mut file = fs::File::create_new(dest)?;
    file.write_all(data.as_bytes())?;
    file.sync_all()?;
    Ok(())
}

// Only change legacy rows in a single transaction. Do not re-encrypt protected
// rows on launch, and do not silently fall back to plaintext if DPAPI fails.
pub fn migrate(db: &mut Connection) -> Result<()> {
    db.pragma_update(None, "secure_delete", "ON")?;
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    for (table, col) in [("accounts", "auth_json"), ("totp_entries", "secret")] {
        let mut q = tx.prepare(&format!(
            "SELECT id,{col} FROM {table} WHERE substr({col},1,9) != 'dpapi:v1:'"
        ))?;
        let rows = q
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, val) in rows {
            tx.execute(
                &format!("UPDATE {table} SET {col}=? WHERE id=?"),
                params![seal(&val)?, id],
            )?;
        }
    }
    // Fail visibly if the database was copied from another Windows account.
    for (table, col) in [("accounts", "auth_json"), ("totp_entries", "secret")] {
        let mut stmt = tx.prepare(&format!("SELECT {col} FROM {table}"))?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            read(row, 0)?;
        }
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn migrates_legacy_secrets_once() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE accounts(id INTEGER,auth_json TEXT); CREATE TABLE totp_entries(id INTEGER,secret TEXT);INSERT INTO accounts VALUES(1,'sample'); INSERT INTO totp_entries VALUES(1,'ABC');").unwrap();
        migrate(&mut db).unwrap();
        let stored = || "SELECT auth_json FROM accounts";
        let first: String = db.query_row(stored(), [], |r| r.get(0)).unwrap();
        assert_ne!(first, "sample");
        assert_eq!(open(&first).unwrap(), "sample");
        migrate(&mut db).unwrap();
        assert_eq!(
            db.query_row(stored(), [], |r| r.get::<_, String>(0))
                .unwrap(),
            first
        );
        assert_eq!(
            db.query_row("SELECT secret FROM totp_entries", [], |r| read(r, 0))
                .unwrap(),
            "ABC"
        );
        assert!(open("dpapi:v1:invalid").is_err());
    }
}
