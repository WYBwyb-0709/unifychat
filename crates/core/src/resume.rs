//! 跳回原工具：LaunchSpec 执行（新终端窗口 / GUI）
use crate::providers::LaunchSpec;
use std::process::{Command, Stdio};

/// 校验命令是否存在（Windows: where，其他: which）
pub fn check_command(exe: &str) -> bool {
    if exe.contains('\\') || exe.contains('/') {
        return std::path::Path::new(exe).exists();
    }
    let cmd = if cfg!(windows) { "where" } else { "which" };
    Command::new(cmd)
        .arg(exe)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LaunchMode {
    Terminal,
    Direct,
    Gui,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct LaunchResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<LaunchMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// 执行 LaunchSpec。needs_terminal 时在 Windows 上开新 cmd 窗口保证 TUI 可交互。
pub fn launch(spec: &LaunchSpec) -> LaunchResult {
    if spec.exe.is_empty() {
        return LaunchResult { ok: false, mode: None, error: Some("无可用的启动命令（工具未安装或未配置路径）".into()) };
    }
    // GUI 应用（Trae）：直接 spawn（不进终端）
    if spec.gui_only {
        match Command::new(&spec.exe).args(&spec.args).spawn() {
            Ok(_) => LaunchResult { ok: true, mode: Some(LaunchMode::Gui), error: None },
            Err(e) => LaunchResult { ok: false, mode: None, error: Some(format!("启动失败：{}", e)) },
        }
    } else if spec.needs_terminal && cfg!(windows) {
        // Windows：cmd /c start "UnifyChat" cmd /k "cd /d <cwd> && exe args"
        let args_str = spec.args.join(" ");
        let inner = match &spec.cwd {
            Some(cwd) => format!("cd /d \"{}\" && {} {}", cwd, spec.exe, args_str),
            None => format!("{} {}", spec.exe, args_str),
        };
        match Command::new("cmd").args(["/c", "start", "UnifyChat", "cmd", "/k", &inner]).spawn() {
            Ok(_) => LaunchResult { ok: true, mode: Some(LaunchMode::Terminal), error: None },
            Err(e) => LaunchResult { ok: false, mode: None, error: Some(format!("启动失败：{}", e)) },
        }
    } else if spec.needs_terminal {
        // 非 Windows：直接 detached spawn（由调用方决定包装进终端模拟器）
        match Command::new(&spec.exe).args(&spec.args).spawn() {
            Ok(_) => LaunchResult { ok: true, mode: Some(LaunchMode::Direct), error: None },
            Err(e) => LaunchResult { ok: false, mode: None, error: Some(format!("启动失败：{}", e)) },
        }
    } else {
        match Command::new(&spec.exe).args(&spec.args).spawn() {
            Ok(_) => LaunchResult { ok: true, mode: Some(LaunchMode::Direct), error: None },
            Err(e) => LaunchResult { ok: false, mode: None, error: Some(format!("启动失败：{}", e)) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn launch_stub() {
        // 用临时 stub 验证 spawn 通路（跨平台：unix 用 sh 脚本，Windows 用 cmd.exe 内建）
        #[cfg(unix)]
        let (exe, args) = {
            let dir = tempfile::tempdir().unwrap();
            let stub = dir.path().join("stub.sh");
            let mut f = std::fs::File::create(&stub).unwrap();
            writeln!(f, "#!/bin/sh\nexit 0").unwrap();
            drop(f);
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
            // tempdir 在 launch 结束前不能被回收：泄漏句柄
            std::mem::forget(dir);
            (stub.display().to_string(), vec![])
        };
        #[cfg(windows)]
        let (exe, args) = ("cmd.exe".to_string(), vec!["/c".to_string(), "exit 0".to_string()]);
        let spec = LaunchSpec {
            exe,
            args,
            cwd: None,
            needs_terminal: false,
            gui_only: false,
            session_title: None,
            stdin: None,
        };
        let r = launch(&spec);
        assert!(r.ok);
    }
}
