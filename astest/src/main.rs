//! astest —— YAML 脚本驱动的 Android 冒烟测试执行器。
//!
//! 用法：
//!   astest probe <script.yaml> [serial]   首次执行：边走链路边用 android layout 探测控件坐标，
//!                                          写入 <script>.probe.yaml（脚本本体不动，注释不丢失）
//!   astest run <script.yaml> [serial] [--resolve]
//!                                        按脚本执行用例。控件默认按当前页面实时匹配
//!                                        （id 优先，跨设备通用）；匹配不到才降级用坐标。
//!                                        --resolve 强制只用实时匹配，匹配失败即判失败。
//!   astest devices                        列出在线设备
//!
//! 执行阶段约定：只负责写脚本与运行本工具，不直接发 adb 控制命令。

mod device;
mod engine;
mod layout;
mod model;
mod report;

use anyhow::{anyhow, Result};
use std::path::PathBuf;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("devices") => {
            for s in device::list_devices()? {
                println!("{s}");
            }
            Ok(())
        }
        Some("probe") => {
            let script = args.get(2).ok_or_else(|| anyhow!("用法: astest probe <script.yaml> [serial]"))?;
            engine::probe(&PathBuf::from(script), args.get(3).map(|s| s.as_str()))
        }
        Some("run") => {
            let script = args.get(2).ok_or_else(|| anyhow!("用法: astest run <script.yaml> [serial] [--resolve]"))?;
            let resolve = args.iter().any(|a| a == "--resolve");
            let serial = args
                .get(3)
                .filter(|s| !s.starts_with("--"))
                .map(|s| s.as_str());
            engine::run(&PathBuf::from(script), serial, resolve)
        }
        _ => {
            eprintln!(
                "astest —— YAML 脚本驱动的 Android 冒烟测试执行器\n\n\
                 用法:\n  astest probe <script.yaml> [serial]      首次: 探测坐标写入 <script>.probe.yaml\n  \
                 astest run <script.yaml> [serial] [--resolve]  执行用例(默认实时匹配控件)\n             \
                 astest devices                               列出在线设备"
            );
            Err(anyhow!("缺少子命令"))
        }
    }
}
