use anyhow::{Result, bail};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_DIGITS: u32 = 6;
pub const DEFAULT_PERIOD: u64 = 30;

#[derive(Debug, Clone)]
pub struct ParsedTotpInput {
    pub normalized_secret: String,
    pub suggested_name: Option<String>,
    pub digits: u32,
    pub period: u64,
}

#[derive(Debug, Clone)]
pub struct TotpCode {
    pub raw_code: String,
    pub formatted_code: String,
    pub remaining_secs: u64,
    pub period: u64,
}

/// Parses either a raw Base32 secret (ignoring spaces, hyphens, lowercase) or an `otpauth://totp/...` URI.
pub fn parse_totp_secret(input: &str) -> Result<ParsedTotpInput> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("2FA 密钥不能为空");
    }

    if trimmed.to_ascii_lowercase().starts_with("otpauth://") {
        return parse_otpauth_uri(trimmed);
    }

    let normalized = normalize_base32(trimmed);
    let bytes = decode_base32(&normalized)?;
    if bytes.is_empty() {
        bail!("2FA 密钥解码后为空，请检查是否为有效的 Base32 密钥");
    }

    Ok(ParsedTotpInput {
        normalized_secret: normalized,
        suggested_name: None,
        digits: DEFAULT_DIGITS,
        period: DEFAULT_PERIOD,
    })
}

fn parse_otpauth_uri(uri: &str) -> Result<ParsedTotpInput> {
    let rest = uri
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or(uri);

    let (path_part, query_part) = rest
        .split_once('?')
        .ok_or_else(|| anyhow::anyhow!("otpauth 链接缺少参数（需要包含 secret=...）"))?;

    let mut label = path_part
        .split_once('/')
        .map(|(_, l)| percent_decode(l))
        .filter(|s| !s.trim().is_empty());

    let mut secret: Option<String> = None;
    let mut issuer: Option<String> = None;
    let mut digits = DEFAULT_DIGITS;
    let mut period = DEFAULT_PERIOD;

    for pair in query_part.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            let key = k.trim().to_ascii_lowercase();
            let val = percent_decode(v.trim());
            match key.as_str() {
                "secret" => secret = Some(val),
                "issuer" if !val.trim().is_empty() => issuer = Some(val),
                "digits" => {
                    if let Ok(d) = val.parse::<u32>() {
                        if (6..=8).contains(&d) {
                            digits = d;
                        }
                    }
                }
                "period" => {
                    if let Ok(p) = val.parse::<u64>() {
                        if (10..=120).contains(&p) {
                            period = p;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let raw_secret = secret.ok_or_else(|| anyhow::anyhow!("otpauth 链接中未找到 secret 参数"))?;
    let normalized = normalize_base32(&raw_secret);
    let bytes = decode_base32(&normalized)?;
    if bytes.is_empty() {
        bail!("otpauth 中的 secret 无效");
    }

    if label.is_none() {
        label = issuer;
    }

    Ok(ParsedTotpInput {
        normalized_secret: normalized,
        suggested_name: label,
        digits,
        period,
    })
}

/// Generates the current RFC 6238 TOTP code using HMAC-SHA1.
pub fn generate_now(secret: &str, digits: u32, period: u64) -> Result<TotpCode> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    generate_at(secret, digits, period, now)
}

pub fn generate_at(secret: &str, digits: u32, period: u64, unix_secs: u64) -> Result<TotpCode> {
    let period = period.max(1);
    let digits = digits.clamp(6, 8);
    let key = decode_base32(&normalize_base32(secret))?;
    if key.is_empty() {
        bail!("无效的 2FA 密钥");
    }

    let counter = unix_secs / period;
    let remaining_secs = period - (unix_secs % period);

    let hash = hmac_sha1(&key, &counter.to_be_bytes());
    let offset = (hash[19] & 0x0f) as usize;
    let binary = (((hash[offset] & 0x7f) as u32) << 24)
        | ((hash[offset + 1] as u32) << 16)
        | ((hash[offset + 2] as u32) << 8)
        | (hash[offset + 3] as u32);

    let modulo = 10u32.pow(digits);
    let otp = binary % modulo;
    let raw_code = format!("{:0width$}", otp, width = digits as usize);
    let formatted_code = format_code(&raw_code);

    Ok(TotpCode {
        raw_code,
        formatted_code,
        remaining_secs,
        period,
    })
}

fn format_code(code: &str) -> String {
    if code.len() == 6 {
        format!("{} {}", &code[..3], &code[3..])
    } else if code.len() == 8 {
        format!("{} {}", &code[..4], &code[4..])
    } else {
        code.to_string()
    }
}

fn normalize_base32(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '=')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn decode_base32(input: &str) -> Result<Vec<u8>> {
    if input.is_empty() {
        bail!("Base32 密钥不能为空");
    }

    let mut out = Vec::with_capacity(input.len() * 5 / 8);
    let mut buffer: u32 = 0;
    let mut bits_left: u8 = 0;

    for ch in input.chars() {
        let val: u32 = match ch {
            'A'..='Z' => (ch as u32) - ('A' as u32),
            '2'..='7' => (ch as u32) - ('2' as u32) + 26,
            _ => bail!("密钥包含非 Base32 字符「{ch}」（有效字符为 A-Z 与 2-7）"),
        };

        buffer = (buffer << 5) | val;
        bits_left += 5;

        if bits_left >= 8 {
            bits_left -= 8;
            out.push(((buffer >> bits_left) & 0xff) as u8);
        }
    }

    Ok(out)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Pure-Rust RFC 2104 HMAC-SHA1.
fn hmac_sha1(key: &[u8], message: &[u8]) -> [u8; 20] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = sha1(key);
        key_block[..20].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Vec::with_capacity(BLOCK_SIZE + message.len());
    inner.extend_from_slice(&ipad);
    inner.extend_from_slice(message);
    let inner_hash = sha1(&inner);

    let mut outer = Vec::with_capacity(BLOCK_SIZE + 20);
    outer.extend_from_slice(&opad);
    outer.extend_from_slice(&inner_hash);
    sha1(&outer)
}

/// Pure-Rust FIPS 180-4 SHA-1.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0x00);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in msg.chunks_exact(64) {
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6238_sha1_test_vectors() {
        // RFC 6238 Appendix B secret = "12345678901234567890" -> Base32 "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
        let secret = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        assert_eq!(generate_at(secret, 8, 30, 59).unwrap().raw_code, "94287082");
        assert_eq!(
            generate_at(secret, 8, 30, 1_111_111_109).unwrap().raw_code,
            "07081804"
        );
        assert_eq!(
            generate_at(secret, 8, 30, 1_234_567_890).unwrap().raw_code,
            "89005924"
        );
        // Standard 6-digit check
        let code6 = generate_at(secret, 6, 30, 59).unwrap();
        assert_eq!(code6.raw_code, "287082");
        assert_eq!(code6.formatted_code, "287 082");
        assert_eq!(code6.remaining_secs, 1);
    }

    #[test]
    fn parses_base32_with_spaces_and_otpauth_uri() {
        let p = parse_totp_secret("jbsw y3dp-ehpk 3pxp").unwrap();
        assert_eq!(p.normalized_secret, "JBSWY3DPEHPK3PXP");
        assert_eq!(p.digits, 6);
        assert_eq!(p.period, 30);

        let uri = "otpauth://totp/OpenAI:alice%40example.com?secret=JBSWY3DPEHPK3PXP&issuer=OpenAI";
        let u = parse_totp_secret(uri).unwrap();
        assert_eq!(u.normalized_secret, "JBSWY3DPEHPK3PXP");
        assert_eq!(u.suggested_name.as_deref(), Some("OpenAI:alice@example.com"));
    }
}
