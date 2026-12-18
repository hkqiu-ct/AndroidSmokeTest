//! adb 与 android CLI 封装层。
//! 执行阶段的所有设备控制只从这里发出（只写脚本、跑工具，不手敲 adb 控制命令）。

use anyhow::{anyhow, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// adb 路径（可用环境变量 ADB_PATH 覆盖）
pub fn adb_path() -> PathBuf {
    std::env::var_os("ADB_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(
                "C:/Users/Administrator/AppData/Local/Android/Sdk/platform-tools/adb.exe",
            )
        })
}

/// android CLI 路径（可用环境变量 ANDROID_CLI 覆盖）
pub fn android_cli_path() -> PathBuf {
    std::env::var_os("ANDROID_CLI")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(
                "C:/Program Files/Google.AndroidCLI_Microsoft.Winget.Source_8wekyb3d8bbwe/android.exe",
            )
        })
}

/// 执行一条 adb 命令并返回 stdout（utf-8 容错解码）
pub fn adb(serial: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(adb_path())
        .arg("-s")
        .arg(serial)
        .args(args)
        .output()
        .with_context(|| format!("adb {args:?} 启动失败"))?;
    let s = String::from_utf8_lossy(&out.stdout).to_string();
    if !out.status.success() && out.stderr_is_fatal(&s) {
        return Err(anyhow!("adb {:?} 失败: {}", args, s));
    }
    Ok(s)
}

trait StderrFatal {
    fn stderr_is_fatal(&self, _stdout: &str) -> bool {
        true
    }
}
impl StderrFatal for std::process::Output {}

/// 列出当前处于 device 状态的序列号
pub fn list_devices() -> Result<Vec<String>> {
    let out = Command::new(adb_path()).arg("devices").output()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut serials = Vec::new();
    for line in text.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() == 2 && parts[1] == "device" {
            serials.push(parts[0].to_string());
        }
    }
    Ok(serials)
}

/// 设备型号
pub fn device_model(serial: &str) -> Result<String> {
    Ok(adb(serial, &["shell", "getprop", "ro.product.model"])?.trim().to_string())
}

/// Android 系统版本
pub fn device_version(serial: &str) -> Result<String> {
    Ok(adb(serial, &["shell", "getprop", "ro.build.version.release"])?.trim().to_string())
}

/// 点击坐标
pub fn tap(serial: &str, x: i32, y: i32) -> Result<()> {
    adb(serial, &["shell", "input", "tap", &x.to_string(), &y.to_string()])?;
    Ok(())
}

/// 拖动：从 (x1,y1) 滑动到 (x2,y2)，duration_ms 控制速度
pub fn swipe(serial: &str, x1: i32, y1: i32, x2: i32, y2: i32, duration_ms: u64) -> Result<()> {
    adb(
        serial,
        &[
            "shell", "input", "swipe",
            &x1.to_string(), &y1.to_string(),
            &x2.to_string(), &y2.to_string(),
            &duration_ms.to_string(),
        ],
    )?;
    Ok(())
}

/// 向当前焦点输入框输入文本（空格按 adb input 约定转义为 %s）
pub fn input_text(serial: &str, text: &str) -> Result<()> {
    let safe = text.replace(' ', "%s");
    adb(serial, &["shell", "input", "text", &safe])?;
    Ok(())
}

/// 系统返回键
pub fn press_back(serial: &str) -> Result<()> {
    adb(serial, &["shell", "input", "keyevent", "4"])?;
    Ok(())
}

/// 回系统桌面
pub fn press_home(serial: &str) -> Result<()> {
    adb(serial, &["shell", "input", "keyevent", "3"])?;
    Ok(())
}

/// 查询应用进程 PID（进程不存在返回 None，用于崩溃检测）
pub fn get_pid(serial: &str, package: &str) -> Result<Option<String>> {
    let out = adb(serial, &["shell", "pidof", "-s", package])?;
    let pid = out.trim();
    if pid.is_empty() || pid == "null" {
        Ok(None)
    } else {
        Ok(Some(pid.to_string()))
    }
}

/// 清空 logcat 缓冲区（每次链路执行前调用，截取增量日志）
pub fn clear_logcat(serial: &str) -> Result<()> {
    adb(serial, &["logcat", "-c"])?;
    Ok(())
}

/// 读取 logcat 中的 FATAL 崩溃栈（无崩溃返回 None）
pub fn dump_fatal_logcat(serial: &str) -> Result<Option<String>> {
    let out = adb(serial, &["logcat", "-d", "-s", "AndroidRuntime:E"])?;
    if out.contains("FATAL EXCEPTION") {
        let lines: Vec<&str> = out.lines().collect();
        let start = lines
            .iter()
            .position(|l| l.contains("FATAL EXCEPTION"))
            .unwrap_or(0);
        let excerpt: Vec<&str> = lines.iter().skip(start).take(40).cloned().collect();
        Ok(Some(excerpt.join("\n")))
    } else {
        Ok(None)
    }
}

/// 当前前台 Activity 包名
pub fn foreground_package(serial: &str) -> Result<Option<String>> {
    let out = adb(serial, &["shell", "dumpsys", "activity", "activities"])?;
    for line in out.lines() {
        let line = line.trim();
        if line.contains("topResumedActivity") || line.contains("ResumedActivity") {
            if let Some(idx) = line.find("u0") {
                // 跳过 "u0" 本身，取其后的第一个 token（形如 com.pkg/.ActivityName）
                let seg = line[idx + 2..].trim_start();
                let pkg = seg.split_whitespace().next().unwrap_or("");
                let pkg = pkg.split('/').next().unwrap_or("");
                if !pkg.is_empty() {
                    return Ok(Some(pkg.to_string()));
                }
            }
        }
    }
    Ok(None)
}

/// 通过 monkey 拉起应用 launcher 入口，返回是否成功到前台
pub fn launch_app(serial: &str, package: &str) -> Result<bool> {
    adb(
        serial,
        &["shell", "monkey", "-p", package, "-c", "android.intent.category.LAUNCHER", "1"],
    )?;
    sleep(Duration::from_secs(3));
    Ok(foreground_package(serial)?.as_deref() == Some(package))
}

/// 截图保存到指定 PNG 路径（失败步骤取证用）
pub fn screenshot(serial: &str, out_path: &Path) -> Result<()> {
    let out = Command::new(adb_path())
        .args(["-s", serial, "exec-out", "screencap", "-p"])
        .output()?;
    if out.status.success() && !out.stdout.is_empty() {
        std::fs::write(out_path, &out.stdout)?;
        Ok(())
    } else {
        Err(anyhow!("截图失败: {}", String::from_utf8_lossy(&out.stderr)))
    }
}

/// 调用 android CLI 采集当前页面视图树（--flat），输出到 json 文件
pub fn android_layout(serial: &str, out_path: &Path) -> Result<()> {
    let out = Command::new(android_cli_path())
        .args(["layout", "--flat", "--pretty", "--device", serial, "--no-idle"])
        .arg("-o")
        .arg(out_path)
        .output()
        .with_context(|| "android layout 启动失败")?;
    if !out.status.success() {
        return Err(anyhow!(
            "android layout 失败: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

/// 当前时间戳（报告命名用）：本地时区 yyyymmdd_HHMMSS
pub fn timestamp_now() -> String {
    // 用 PowerShell 取本地时间，避免手写历法/时区换算出错
    let out = Command::new("powershell")
        .args(["-NoProfile", "-Command", "Get-Date -Format yyyyMMdd_HHmmss"])
        .output();
    if let Ok(o) = out {
        let t = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if t.len() >= 15 {
            return t;
        }
    }
    // 兜底：UTC 秒数（不理想但保证唯一）
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    format!("utc_{secs}")
}
