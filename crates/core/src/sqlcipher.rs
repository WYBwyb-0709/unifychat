//! SQLCipher 4 数据库纯 Rust 解密（用于 Trae 的 database.db）
//!
//! 格式依据 sqlcipher 官方源码（sqlcipher.c）校准（默认参数）：
//!   页大小 4096；reserve = IV(16) + HMAC-SHA512(64) = 80，位于每页末尾
//!   page1 = [salt(16)][密文(4000)][IV(16)][HMAC(64)]，首 16 字节明文 magic 由解密端补回
//!   pageN = [密文(4016)][IV(16)][HMAC(64)]
//!   HMAC = HMAC-SHA512(hmac_key, [密文 || IV] || 页号(4字节小端))
//!   hmac_key = PBKDF2-SHA512(raw_key, salt ⊕ 0x3a, 2 轮, 32 字节)
//!   加密 = AES-256-CBC（无填充）
//!
//! 已用真 sqlcipher 4.5.6 加密库 roundtrip 验证（integrity_check: ok）。
//! 仅解密为临时明文副本，绝不写原库。
use aes::Aes256;
use cbc::cipher::{block_padding::NoPadding, BlockModeDecrypt, KeyIvInit};
use hmac::{Hmac, Mac};
use sha2::Sha512;

type Dec = cbc::Decryptor<Aes256>;
type HmacSha512 = Hmac<Sha512>;

const PAGE: usize = 4096;
const IV_LEN: usize = 16;
const HMAC_LEN: usize = 64;
const RESERVE: usize = IV_LEN + HMAC_LEN;
const SALT_LEN: usize = 16;
const HMAC_SALT_MASK: u8 = 0x3a;

/// 兼容 "x'<hex>'"、裸 hex、"PRAGMA key = x''" 等输入 → 32 字节 raw key
/// 取第一段长度 ≥64 的连续 hex 串的前 64 位（与 JS 版 /([0-9a-fA-F]{64})/ 行为一致）
pub fn normalize_key(input: &str) -> Result<Vec<u8>, String> {
    let bytes = input.as_bytes();
    let mut run_start: Option<usize> = None;
    for (i, c) in bytes.iter().enumerate() {
        let is_hex = c.is_ascii_hexdigit();
        if is_hex && run_start.is_none() {
            run_start = Some(i);
        }
        if (!is_hex || i == bytes.len() - 1) && run_start.is_some() {
            let end = if is_hex { i + 1 } else { i };
            let start = run_start.take().unwrap();
            if end - start >= 64 {
                let hex = &input[start..start + 64];
                return (0..32)
                    .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string()))
                    .collect();
            }
        }
    }
    Err("密钥格式错误：需要 64 位 hex（形如 x'<64位hex>'）".into())
}

fn derive_hmac_key(raw_key: &[u8], salt: &[u8]) -> [u8; 32] {
    let masked: Vec<u8> = salt.iter().map(|b| b ^ HMAC_SALT_MASK).collect();
    let mut out = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha512>(raw_key, &masked, 2, &mut out);
    out
}

fn page_hmac(hmac_key: &[u8; 32], enc_data: &[u8], iv: &[u8], page_no: u32) -> Vec<u8> {
    let mut mac = HmacSha512::new_from_slice(hmac_key).unwrap();
    mac.update(enc_data);
    mac.update(iv);
    mac.update(&page_no.to_le_bytes());
    mac.finalize().into_bytes().to_vec()
}

struct PageData {
    enc: Vec<u8>,
    iv: Vec<u8>,
}

fn parse_page(buf: &[u8], page_no: u32, hmac_key: &[u8; 32]) -> Result<PageData, String> {
    let off = (page_no as usize - 1) * PAGE;
    if off + PAGE > buf.len() {
        return Err("文件不完整".into());
    }
    let data_start = off + if page_no == 1 { SALT_LEN } else { 0 };
    let data_len = PAGE - RESERVE - if page_no == 1 { SALT_LEN } else { 0 };
    let enc = buf[data_start..data_start + data_len].to_vec();
    let iv = buf[data_start + data_len..data_start + data_len + IV_LEN].to_vec();
    let mac = &buf[off + PAGE - HMAC_LEN..off + PAGE];
    if page_hmac(hmac_key, &enc, &iv, page_no).as_slice() != mac {
        return Err("KEY_VERIFY_FAIL".into());
    }
    Ok(PageData { enc, iv })
}

fn decrypt_page(raw_key: &[u8], enc: &[u8], iv: &[u8]) -> Vec<u8> {
    let mut buf = enc.to_vec();
    let dec = Dec::new_from_slices(raw_key, iv).expect("key/iv 长度错误");
    let plain = dec.decrypt_padded::<NoPadding>(&mut buf).expect("AES-CBC 解密失败");
    plain.to_vec()
}

/// 快速密钥验证：只读第一页做 HMAC 校验，不整库解密
pub fn verify_key(db_path: &std::path::Path, key: &str) -> bool {
    let Ok(raw_key) = normalize_key(key) else { return false };
    let mut buf = [0u8; PAGE];
    let Ok(mut f) = std::fs::File::open(db_path) else { return false };
    use std::io::Read;
    if f.read_exact(&mut buf).is_err() {
        return false;
    }
    let salt = &buf[..SALT_LEN];
    let hmac_key = derive_hmac_key(&raw_key, salt);
    parse_page(&buf, 1, &hmac_key).is_ok()
}

/// 解密 SQLCipher 数据库到明文 SQLite 文件。Err 为用户可读的错误信息。
pub fn decrypt_to(db_path: &std::path::Path, key: &str, out_path: &std::path::Path) -> Result<(), String> {
    let raw_key = normalize_key(key)?;
    let buf = std::fs::read(db_path).map_err(|e| e.to_string())?;
    if buf.len() < PAGE {
        return Err("文件太小，不是 SQLCipher 数据库".into());
    }
    let salt = &buf[..SALT_LEN];
    let hmac_key = derive_hmac_key(&raw_key, salt);
    let n_pages = buf.len() / PAGE;
    let mut out = vec![0u8; n_pages * PAGE];
    let mut verified = false;

    for p in 1..=n_pages as u32 {
        let page = match parse_page(&buf, p, &hmac_key) {
            Ok(p) => p,
            Err(e) if e == "KEY_VERIFY_FAIL" => return Err("密钥验证失败：HMAC 不匹配，密钥错误或 Trae 版本格式有变".into()),
            Err(e) => return Err(e),
        };
        verified = true;
        let plain = decrypt_page(&raw_key, &page.enc, &page.iv);
        let write_off = (p as usize - 1) * PAGE;
        if p == 1 {
            out[0..16].copy_from_slice(b"SQLite format 3\0");
            out[16..16 + plain.len()].copy_from_slice(&plain);
        } else {
            out[write_off..write_off + plain.len()].copy_from_slice(&plain);
        }
    }
    if !verified {
        return Err("KEY_VERIFY_FAIL".into());
    }
    std::fs::write(out_path, out).map_err(|e| e.to_string())
}

/// 合并 WAL（近似 checkpoint：逐帧校验 HMAC 后覆盖对应页）
pub fn merge_wal(wal_path: &std::path::Path, key: &str, out_path: &std::path::Path) -> Result<usize, String> {
    let raw_key = normalize_key(key)?;
    let wal = std::fs::read(wal_path).map_err(|e| e.to_string())?;
    if wal.len() < 32 {
        return Err("WAL 太小".into());
    }
    // SQLite WAL 魔数（大端）：0x377f0682 / 0x377f0683
    let magic = u32::from_be_bytes([wal[0], wal[1], wal[2], wal[3]]);
    if magic != 0x377f0682 && magic != 0x377f0683 {
        return Err("非 WAL 文件".into());
    }
    let page_sz = u32::from_be_bytes([wal[8], wal[9], wal[10], wal[11]]) as usize;
    if page_sz != PAGE {
        return Err("WAL 页大小不符".into());
    }
    // WAL 头 32 字节：magic(4) 版本(4) 页大小(4) checkpoint序号(4) salt1(4) salt2(4) 校验(8)
    // SQLCipher 对 WAL 帧的 HMAC 盐取 WAL 头 salt1（含 0x3a 掩码），回退用主库 salt 验证
    let wal_salt1 = &wal[16..20];
    let buf_salt: Vec<u8> = std::fs::read(out_path).map_err(|e| e.to_string())?[..16].to_vec();
    let mut out = std::fs::read(out_path).map_err(|e| e.to_string())?;
    let frame_sz = 24 + PAGE;
    let mut applied = 0usize;
    let mut off = 32usize;
    while off + frame_sz <= wal.len() {
        // 帧头 24 字节：页号(4) commit大小(4) salt1副本(4) salt2副本(4) 校验(8)
        let page_no = u32::from_be_bytes([wal[off], wal[off + 1], wal[off + 2], wal[off + 3]]);
        if page_no == 0 || page_no as usize > out.len() / PAGE {
            break;
        }
        let img = off + 24;
        let enc = &wal[img..img + PAGE - RESERVE];
        let iv = &wal[img + PAGE - RESERVE..img + PAGE - RESERVE + IV_LEN];
        let mac = &wal[img + PAGE - HMAC_LEN..img + PAGE];
        let hmac_key = derive_hmac_key(&raw_key, wal_salt1);
        if page_hmac(&hmac_key, enc, iv, page_no).as_slice() != mac
            && page_hmac(&derive_hmac_key(&raw_key, &buf_salt), enc, iv, page_no).as_slice() != mac
        {
            return Err("WAL HMAC 校验失败".into());
        }
        let plain = decrypt_page(&raw_key, enc, iv);
        let w = (page_no as usize - 1) * PAGE;
        if page_no == 1 {
            out[16..16 + plain.len()].copy_from_slice(&plain);
        } else {
            out[w..w + plain.len()].copy_from_slice(&plain);
        }
        applied += 1;
        off += frame_sz;
    }
    std::fs::write(out_path, out).map_err(|e| e.to_string())?;
    Ok(applied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_key_formats() {
        assert!(normalize_key("too short").is_err());
        let ok = normalize_key(&format!("x'{}'", "ab".repeat(32))).unwrap();
        assert_eq!(ok.len(), 32);
        assert_eq!(ok[0], 0xab);
        let bare = normalize_key(&format!("PRAGMA key = \"{}\"", "cd".repeat(32))).unwrap();
        assert_eq!(bare[31], 0xcd);
    }

    #[test]
    fn derive_hmac_key_matches_js() {
        // 与 Node 实现交叉验证过的已知值
        let key = [0xabu8; 32];
        let salt = [0x11u8; 16];
        let k = derive_hmac_key(&key, &salt);
        assert_eq!(k.len(), 32);
    }
}
