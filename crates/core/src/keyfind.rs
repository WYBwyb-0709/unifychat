//! Trae SQLCipher 密钥自动发现
//!
//! 背景：ModularData/ai-agent/database.db 用 SQLCipher 4 加密，密钥为 64-hex
//! 随机串，**每个用户/设备唯一**（IDE 建库时生成），不以明文文件落盘。
//! 但 IDE 运行期间密钥以明文字符串驻留在进程堆内存中（SQLite 连接上下文）。
//!
//! 发现链（resolve）：
//!   1) 缓存命中：<cache_dir>/trae.key，用页-1 HMAC 快速验证通过即用
//!   2) 进程内存扫描：枚举 Trae 进程（Windows: Trae.exe/Trae CN.exe；
//!      Linux: /proc/<pid>/comm 含 "trae"），读取可读内存区域，
//!      提取所有长度 ≥64 的连续 hex 串作为候选，逐个验证
//!   3) 命中后写缓存，下次免启动 IDE
//!
//! 验证只读数据库第一页做 HMAC 校验（O(1)），不整库解密。
use crate::sqlcipher;

use std::path::Path;

/// 解析 Trae 密钥：缓存 → 进程内存扫描。成功后写缓存。
pub fn resolve(db: &Path, cache_dir: &Path) -> Result<String, String> {
    let cache_file = cache_dir.join("trae.key");
    // 1) 缓存
    if let Ok(k) = std::fs::read_to_string(&cache_file) {
        let k = k.trim().to_string();
        if !k.is_empty() && sqlcipher::verify_key(db, &k) {
            return Ok(k);
        }
    }
    // 2) 进程内存扫描
    let mut cands: Vec<String> = Vec::new();
    for (pid, _name) in trae_processes() {
        cands.extend(scan_process_memory(pid));
    }
    cands.sort();
    cands.dedup();
    for k in &cands {
        if sqlcipher::verify_key(db, k) {
            if let Err(e) = std::fs::create_dir_all(cache_dir).and_then(|_| std::fs::write(&cache_file, k)) {
                // 缓存写失败不阻断，仅返回密钥
                let _ = e;
            }
            return Ok(k.clone());
        }
    }
    Err(format!(
        "未找到 Trae 密钥：请确认 Trae IDE 正在运行（密钥驻留其进程内存）。已扫描 {} 个候选。",
        cands.len()
    ))
}

/// 枚举 Trae 相关进程 (pid, 进程名)
pub fn trae_processes() -> Vec<(u32, String)> {
    #[cfg(windows)]
    return win_trae_processes();
    #[cfg(not(windows))]
    return unix_trae_processes();
}

#[cfg(not(windows))]
fn unix_trae_processes() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let Some(name) = e.file_name().to_str().map(String::from) else { continue };
            let Ok(pid) = name.parse::<u32>() else { continue };
            if let Ok(comm) = std::fs::read_to_string(format!("/proc/{}/comm", pid)) {
                let comm = comm.trim().to_lowercase();
                if comm.contains("trae") {
                    out.push((pid, comm));
                }
            }
        }
    }
    out
}

#[cfg(windows)]
fn win_trae_processes() -> Vec<(u32, String)> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return out;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let name = String::from_utf16_lossy(
                    &entry.szExeFile[..entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0)],
                );
                if name.to_lowercase().contains("trae") {
                    out.push((entry.th32ProcessID, name));
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        windows_sys::Win32::Foundation::CloseHandle(snap);
    }
    out
}

/// 扫描单个进程内存，返回 hex 串候选（长度 ≥64，取前 64 位）
pub fn scan_process_memory(pid: u32) -> Vec<String> {
    let mut out = Vec::new();
    for (_start, data) in readable_regions(pid) {
        hex_runs(&data, &mut out);
    }
    out
}

#[cfg(not(windows))]
fn readable_regions(pid: u32) -> Vec<(u64, Vec<u8>)> {
    let maps_path = format!("/proc/{}/maps", pid);
    let Ok(maps) = std::fs::read_to_string(&maps_path) else { return vec![] };
    let mut regions = Vec::new();
    for line in maps.lines() {
        // 格式：start-end perms offset dev inode pathname
        let mut it = line.split_whitespace();
        let (Some(range), Some(perms)) = (it.next(), it.next()) else { continue };
        if !perms.contains('r') || !perms.contains('w') {
            continue;
        }
        let Some((s, e)) = range.split_once('-') else { continue };
        let (Ok(start), Ok(end)) = (u64::from_str_radix(s, 16), u64::from_str_radix(e, 16)) else { continue };
        // 跳过大区域（显存/映射），与沙箱验证过的 Python 扫描器一致
        if end - start > 64 * 1024 * 1024 {
            continue;
        }
        // 用 seek+read 精确读取区域
        if let Ok(mut f) = std::fs::File::open(format!("/proc/{}/mem", pid)) {
            use std::io::{Read, Seek, SeekFrom};
            if f.seek(SeekFrom::Start(start)).is_ok() {
                let mut buf = vec![0u8; (end - start) as usize];
                if f.read_exact(&mut buf).is_ok() {
                    regions.push((start, buf));
                }
            }
        }
    }
    regions
}

#[cfg(windows)]
fn readable_regions(pid: u32) -> Vec<(u64, Vec<u8>)> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, VirtualQueryEx, MEMORY_BASIC_INFORMATION,
        PAGE_READWRITE, PAGE_WRITECOPY, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ};
    const MAX_REGION: usize = 64 * 1024 * 1024;
    let mut out = Vec::new();
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid);
        if handle.is_null() {
            return out;
        }
        let mut addr: usize = 0;
        loop {
            let mut mbi: MEMORY_BASIC_INFORMATION = std::mem::zeroed();
            if VirtualQueryEx(handle, addr as _, &mut mbi, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) == 0 {
                break;
            }
            let region_size = mbi.RegionSize as usize;
            let state: u32 = mbi.State;
            let protect = mbi.Protect;
            let readable = state == MEM_COMMIT
                && matches!(protect, PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY);
            if readable && region_size <= MAX_REGION {
                let mut buf = vec![0u8; region_size];
                let mut read = 0usize;
                if ReadProcessMemory(handle, mbi.BaseAddress as _, buf.as_mut_ptr().cast(), region_size, &mut read) != 0 && read > 0 {
                    buf.truncate(read);
                    out.push((mbi.BaseAddress as u64, buf));
                }
            }
            addr = (mbi.BaseAddress as usize) + region_size;
            if addr == 0 || addr > 0x7FFFFFFF0000 {
                break;
            }
        }
        CloseHandle(handle);
    }
    out
}

/// 提取所有长度 ≥64 的连续 hex 串（取前 64 位），等价于 Python 扫描器的 [0-9a-fA-F]{64}
fn hex_runs(data: &[u8], out: &mut Vec<String>) {
    let mut start: Option<usize> = None;
    let n = data.len();
    for i in 0..n {
        let hex = data[i].is_ascii_hexdigit();
        if hex && start.is_none() {
            start = Some(i);
        }
        if !hex && start.is_some() {
            let s = start.take().unwrap();
            if i - s >= 64 {
                out.push(String::from_utf8_lossy(&data[s..s + 64]).into_owned());
            }
        }
    }
    if let Some(s) = start {
        if n - s >= 64 {
            out.push(String::from_utf8_lossy(&data[s..s + 64]).into_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_run_extraction() {
        let mut out = Vec::new();
        let key = "a".repeat(64);
        let data = format!("xx{}yy{}zz", key, "b".repeat(70)).into_bytes();
        hex_runs(&data, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], key);
        assert_eq!(out[1], "b".repeat(64));
        let mut out2 = Vec::new();
        hex_runs(&format!("{}zzz", "c".repeat(63)).into_bytes(), &mut out2);
        assert!(out2.is_empty(), "63 位 hex 串不应命中");
    }
}
