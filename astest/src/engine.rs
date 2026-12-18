//! 执行引擎：probe（首次探测坐标）与 run（按脚本执行链路）。

use crate::device::{self};
use crate::layout::{self, PageSnapshot};
use crate::model::{ProbeFile, Script, Step};
use crate::report;
use anyhow::{anyhow, bail, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

/// 单步骤执行结果
pub struct StepResult {
    pub index: usize,
    pub action: String,
    pub desc: String,
    pub control: String,
    pub coords: Option<(i32, i32)>,
    pub status: Status,
    pub note: String,
    pub screenshot: Option<PathBuf>,
}

pub enum Status {
    Pass,
    Fail,
}

impl Status {
    pub fn as_str(&self) -> &'static str {
        match self {
            Status::Pass => "✅",
            Status::Fail => "❌",
        }
    }
}

/// 探测/执行后的统一收尾：崩溃检查 + 报告
struct Ctx {
    serial: String,
    package: String,
    results: Vec<StepResult>,
    crashed: bool,
}

impl Ctx {
    fn push(&mut self, r: StepResult) {
        println!("  {} #{} {} {} {}", r.status.as_str(), r.index, r.action, r.control, r.note);
        self.results.push(r);
    }
}

fn execute_wait(step: &Step) -> String {
    let duration = step.wait_duration();
    sleep(duration);
    format!("等待 {} ms", duration.as_millis())
}

/// sidecar 文件路径：<脚本>.probe.yaml
pub fn probe_file_path(script_path: &Path) -> PathBuf {
    let mut s = script_path.as_os_str().to_os_string();
    s.push(".probe.yaml");
    PathBuf::from(s)
}

/// 报告输出目录：脚本所在目录的上级 reports/（不存在则创建）
fn report_dir(script_path: &Path) -> PathBuf {
    let base = script_path
        .parent()
        .and_then(|p| p.parent())
        .unwrap_or_else(|| script_path.parent().unwrap_or(Path::new(".")));
    let dir = base.join("reports");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn screenshot_path(dir: &Path, script: &str, idx: usize) -> PathBuf {
    dir.join(format!("shot_{}_step{}.png", script, idx))
}

fn control_label(step: &Step) -> String {
    step.control
        .as_ref()
        .map(|c| {
            let id = c.id.clone().unwrap_or_default();
            let content = c.content.clone().unwrap_or_default();
            format!("id={id} content=「{content}」")
        })
        .unwrap_or_default()
}

/// 校验设备在线，返回实际使用的序列号
fn resolve_serial(script: &Script, override_serial: Option<&str>) -> Result<String> {
    let serial = override_serial
        .map(|s| s.to_string())
        .unwrap_or_else(|| script.meta.device.serial.clone());
    let devices = device::list_devices()?;
    if !devices.contains(&serial) {
        bail!("设备 {serial} 不在线。当前设备：{devices:?}");
    }
    Ok(serial)
}

/// 操作后通用检查：崩溃（进程消失）与前台包名漂移
fn post_op_check(ctx: &mut Ctx, note: &mut String) -> bool {
    if let Some(pid) = device::get_pid(&ctx.serial, &ctx.package).ok().flatten() {
        let _ = pid;
    }
    // pid 消失不一定是崩溃（也可能是被系统页顶掉），崩溃结论以 logcat FATAL 为准
    if ctx.crashed {
        return false;
    }
    if let Ok(Some(pkg)) = device::foreground_package(&ctx.serial) {
        if pkg != ctx.package {
            note.push_str(&format!("（注意：前台已切换到 {pkg}）"));
        }
    }
    true
}

// ============================================================
// probe：首次执行，边走链路边探测坐标，写入 sidecar
// ============================================================
pub fn probe(script_path: &Path, override_serial: Option<&str>) -> Result<()> {
    let text = std::fs::read_to_string(script_path)
        .map_err(|e| anyhow!("读取脚本失败 {}: {e}", script_path.display()))?;
    let script: Script = serde_yaml::from_str(&text)
        .map_err(|e| anyhow!("脚本格式错误: {e}"))?;
    let serial = resolve_serial(&script, override_serial)?;

    let model = device::device_model(&serial).unwrap_or_default();
    let version = device::device_version(&serial).unwrap_or_default();
    println!("[probe] 设备 {}（{} / Android {}），链路：{} —— {}",
        serial, model, version, script.meta.name, script.meta.description);

    let tmp_dir = std::env::temp_dir();
    let rdir = report_dir(script_path);
    let _ = device::clear_logcat(&serial);

    let mut ctx = Ctx {
        serial: serial.clone(),
        package: script.meta.package.clone(),
        results: Vec::new(),
        crashed: false,
    };

    let mut coords: BTreeMap<usize, (i32, i32)> = BTreeMap::new();
    let mut fatal: Option<String> = None;
    'steps: for (i, step) in script.steps.iter().enumerate() {
        let label = control_label(step);
        println!("[probe] #{} {} {} {}", i, step.action, label, step.desc.clone().unwrap_or_default());
        let mut note = String::new();
        match step.action.as_str() {
            "launch" => {
                let ok = device::launch_app(&serial, &script.meta.package)?;
                let _ = layout::wait_page_stable(&serial, &tmp_dir, 8);
                if ok {
                    note.push_str("应用已到前台");
                } else {
                    let fg = device::foreground_package(&serial).unwrap_or_default();
                    note.push_str(&format!("启动后应用不在前台（实际前台: {fg:?}）"));
                }
                let status = if ok { Status::Pass } else { Status::Fail };
                ctx.push(StepResult {
                    index: i, action: step.action.clone(),
                    desc: step.desc.clone().unwrap_or_default(),
                    control: String::new(), coords: None, status, note, screenshot: None,
                });
            }
            "wait" => {
                let note = execute_wait(step);
                ctx.push(StepResult {
                    index: i, action: step.action.clone(),
                    desc: step.desc.clone().unwrap_or_default(),
                    control: String::new(), coords: None,
                    status: Status::Pass, note, screenshot: None,
                });
            }
            "back" | "home" => {
                if step.action == "back" {
                    device::press_back(&serial)?;
                } else {
                    device::press_home(&serial)?;
                }
                sleep(Duration::from_secs(1));
                ctx.push(StepResult {
                    index: i, action: step.action.clone(),
                    desc: step.desc.clone().unwrap_or_default(),
                    control: String::new(), coords: None,
                    status: Status::Pass, note: String::new(), screenshot: None,
                });
            }
            "tap" | "input" | "swipe" => {
                let control = step.control.as_ref().ok_or_else(|| anyhow!("#{} 缺少 control", i))?;
                // 等页面稳定后采集，避免半渲染状态误匹配
                let snap: Option<PageSnapshot> = layout::wait_page_stable(&serial, &tmp_dir, 6)?;
                let snap = match snap {
                    Some(s) => s,
                    None => {
                        let shot = screenshot_path(&rdir, &script.meta.name, i);
                        let _ = device::screenshot(&serial, &shot);
                        ctx.push(StepResult {
                            index: i, action: step.action.clone(),
                            desc: step.desc.clone().unwrap_or_default(),
                            control: label.clone(), coords: None,
                            status: Status::Fail,
                            note: "layout 采集失败".into(), screenshot: Some(shot),
                        });
                        fatal = device::dump_fatal_logcat(&serial).ok().flatten();
                        break 'steps;
                    }
                };
                match snap.find(control) {
                    Some(((x, y), name)) => {
                        coords.insert(i, (x, y));
                        if step.action == "tap" {
                            device::tap(&serial, x, y)?;
                        } else if step.action == "swipe" {
                            let to = step.to.as_ref().ok_or_else(|| anyhow!("#{} swipe 缺少 to 终点坐标", i))?;
                            let (tx, ty) = (to[0], to[1]);
                            device::swipe(&serial, x, y, tx, ty, 800)?;
                            note.push_str(&format!("拖动到 ({tx},{ty})"));
                        } else {
                            device::tap(&serial, x, y)?;
                            sleep(Duration::from_secs(1));
                            let text = step.text.clone().unwrap_or_default();
                            device::input_text(&serial, &text)?;
                        }
                        sleep(Duration::from_secs(2));
                        note.push_str(&format!("匹配到 {name} @({x},{y})"));
                        post_op_check(&mut ctx, &mut note);
                        ctx.push(StepResult {
                            index: i, action: step.action.clone(),
                            desc: step.desc.clone().unwrap_or_default(),
                            control: label.clone(), coords: Some((x, y)),
                            status: Status::Pass, note, screenshot: None,
                        });
                    }
                    None => {
                        // 未匹配：截图取证 + 打印候选，帮助补充脚本
                        let shot = screenshot_path(&rdir, &script.meta.name, i);
                        let _ = device::screenshot(&serial, &shot);
                        println!("[probe] 未找到控件 {}，当前页面候选（前 25 个）：", label);
                        for e in snap.elements.iter().take(25) {
                            let rid = if e.resource_id.is_empty() { "-" } else { &e.resource_id };
                            println!("    {} | {} | 「{}」 @{:?}", e.class, rid, e.text, e.center);
                        }
                        ctx.push(StepResult {
                            index: i, action: step.action.clone(),
                            desc: step.desc.clone().unwrap_or_default(),
                            control: label.clone(), coords: None,
                            status: Status::Fail,
                            note: "控件未匹配（见上方候选列表，请修正脚本 id/content）".into(),
                            screenshot: Some(shot),
                        });
                        break 'steps;
                    }
                }
            }
            "assert_package" => {
                let fg = device::foreground_package(&serial)?;
                let ok = fg.as_deref() == Some(script.meta.package.as_str());
                let note = format!("前台包名: {}", fg.unwrap_or_default());
                ctx.push(StepResult {
                    index: i, action: step.action.clone(),
                    desc: step.desc.clone().unwrap_or_default(),
                    control: String::new(), coords: None,
                    status: if ok { Status::Pass } else { Status::Fail }, note, screenshot: None,
                });
            }
            other => {
                ctx.push(StepResult {
                    index: i, action: step.action.clone(),
                    desc: step.desc.clone().unwrap_or_default(),
                    control: String::new(), coords: None,
                    status: Status::Fail,
                    note: format!("未知 action: {other}"), screenshot: None,
                });
                break 'steps;
            }
        }
        // 崩溃检查
        if device::dump_fatal_logcat(&serial).ok().flatten().is_some() {
            fatal = device::dump_fatal_logcat(&serial).ok().flatten();
            ctx.results.last_mut().map(|r| {
                r.status = Status::Fail;
                r.note.push_str("（检测到 FATAL 崩溃）");
                r
            });
            ctx.crashed = true;
            break 'steps;
        }
    }
    if fatal.is_none() && !ctx.crashed {
        fatal = device::dump_fatal_logcat(&serial).ok().flatten();
    }

    // 写 sidecar（脚本本体不动，注释保得住）
    let probe_file = ProbeFile {
        device: crate::model::DeviceInfo {
            serial: serial.clone(),
            model: Some(model.clone()),
            android_version: Some(version.clone()),
        },
        coords: coords.clone(),
    };
    let sidecar = probe_file_path(script_path);
    let yaml = serde_yaml::to_string(&probe_file)?;
    std::fs::write(&sidecar, format!(
        "# probe 自动生成，勿手改。来源脚本：{}\n# 设备：{}（{} / Android {}）\n{}",
        script_path.file_name().unwrap_or_default().to_string_lossy(),
        serial, model, version, yaml
    ))?;
    println!("[probe] 坐标 sidecar 已写入：{}", sidecar.display());

    // 探测报告
    let ts = device::timestamp_now();
    let path = rdir.join(format!("probe_{}_{}.md", script.meta.name, ts));
    let md = report::render(&script, "probe", &format!("{}（{} / Android {}）", serial, model, version),
        &ctx.results, fatal.as_deref(), Some(&coords));
    std::fs::write(&path, md)?;
    println!("[probe] 报告：{}", path.display());

    let fails = ctx.results.iter().filter(|r| matches!(r.status, Status::Fail)).count();
    println!("[probe] 完成：{} 步，失败 {} 步", ctx.results.len(), fails);
    if fails > 0 {
        Err(anyhow!("probe 存在失败步骤，请按报告修正脚本后重试"))
    } else {
        Ok(())
    }
}

// ============================================================
// run：按脚本执行。控件定位默认按当前页面实时匹配（id 优先，设备无关）；
//      无 id / 无文本匹配不到时才降级用坐标（脚本手填 > probe sidecar）。
//      --resolve 强制只用实时匹配，匹配不到即判失败，不走坐标兜底。
// ============================================================
pub fn run(script_path: &Path, override_serial: Option<&str>, resolve: bool) -> Result<()> {
    let text = std::fs::read_to_string(script_path)
        .map_err(|e| anyhow!("读取脚本失败 {}: {e}", script_path.display()))?;
    let script: Script = serde_yaml::from_str(&text)
        .map_err(|e| anyhow!("脚本格式错误: {e}"))?;
    let serial = resolve_serial(&script, override_serial)?;

    // 加载 sidecar：仅作为无 id 无文本控件的坐标降级兜底
    let sidecar_path = probe_file_path(script_path);
    let probe_file: Option<ProbeFile> = if sidecar_path.exists() {
        let t = std::fs::read_to_string(&sidecar_path)?;
        Some(serde_yaml::from_str(&t).map_err(|e| anyhow!("sidecar 解析失败: {e}"))?)
    } else {
        None
    };
    for (i, step) in script.steps.iter().enumerate() {
        if matches!(step.action.as_str(), "tap" | "input" | "swipe") {
            // 控件只要带 id 或 content 就能实时匹配，无需坐标；
            // 两者都为空的控件只能靠坐标定位，此时必须已有坐标。
            let live_matchable = step.control.as_ref().map_or(false, |c| {
                c.id.as_deref().map_or(false, |v| !v.is_empty())
                    || c.content.as_deref().map_or(false, |v| !v.is_empty())
            });
            let has_coord = step.coords.is_some()
                || probe_file.as_ref().map_or(false, |p| p.coords.contains_key(&i));
            if !live_matchable && !has_coord {
                bail!(
                    "步骤 #{i} 的控件既无 id/content 可供实时匹配，也无坐标：\
                     补全 control 或先执行 astest probe {} 探测",
                    script_path.display()
                );
            }
        }
    }
    // 设备一致性校验
    let model = device::device_model(&serial).unwrap_or_default();
    let version = device::device_version(&serial).unwrap_or_default();
    if let Some(pf) = &probe_file {
        if let Some(pm) = &pf.device.model {
            if !pm.is_empty() && *pm != model {
                println!("[run] ⚠️ 设备型号不一致：脚本探测于 {}，当前 {}（仅无 id 控件的降级坐标可能漂移）", pm, model);
            }
        }
    }
    println!("[run] 设备 {}（{} / Android {}），链路：{} —— {}",
        serial, model, version, script.meta.name, script.meta.description);

    let tmp_dir = std::env::temp_dir();
    let rdir = report_dir(script_path);
    let _ = device::clear_logcat(&serial);
    let coords_map = probe_file.map(|p| p.coords).unwrap_or_default();

    let mut ctx = Ctx {
        serial: serial.clone(),
        package: script.meta.package.clone(),
        results: Vec::new(),
        crashed: false,
    };
    let mut fatal: Option<String> = None;
    let mut stop = false;

    for (i, step) in script.steps.iter().enumerate() {
        if stop {
            break;
        }
        let label = control_label(step);
        println!("[run] #{} {} {} {}", i, step.action, label, step.desc.clone().unwrap_or_default());
        let mut note = String::new();
        let mut coords: Option<(i32, i32)> = None;
        let mut status = Status::Pass;
        let mut shot: Option<PathBuf> = None;

        match step.action.as_str() {
            "launch" => {
                let ok = device::launch_app(&serial, &script.meta.package)?;
                let _ = layout::wait_page_stable(&serial, &tmp_dir, 8);
                if !ok {
                    status = Status::Fail;
                    note.push_str("启动后应用不在前台");
                }
            }
            "wait" => {
                note = execute_wait(step);
            }
            "back" | "home" => {
                if step.action == "back" {
                    device::press_back(&serial)?;
                } else {
                    device::press_home(&serial)?;
                }
                sleep(Duration::from_secs(1));
            }
            "tap" | "input" | "swipe" => {
                // 定位优先级：控件实时匹配（id > content，设备无关，默认）
                //             > 脚本手填坐标 > probe sidecar 坐标（降级兜底）。
                // 有 id 的控件每次按当前页面实时取坐标，跨设备不漂移；
                // 无 id 无文本的控件（Compose 图标按钮等）匹配不到才降级用坐标。
                if let Some(control) = step.control.as_ref() {
                    let snap = layout::wait_page_stable(&serial, &tmp_dir, 6)?;
                    match snap.and_then(|s| s.find(control)) {
                        Some(((x, y), name)) => {
                            coords = Some((x, y));
                            note.push_str(&format!("实时匹配 {name}"));
                        }
                        None => {
                            note.push_str("控件实时匹配失败");
                        }
                    }
                }
                // --resolve 严格模式禁止坐标兜底；默认模式下匹配失败再降级到坐标。
                if coords.is_none() && !resolve {
                    coords = step.coords.as_ref().and_then(|c| {
                        match (c.first(), c.get(1)) {
                            (Some(x), Some(y)) => Some((*x, *y)),
                            _ => None,
                        }
                    });
                    if coords.is_some() {
                        note.push_str("降级用手填坐标");
                    }
                    if coords.is_none() {
                        if let Some(c) = coords_map.get(&i) {
                            coords = Some(*c);
                            note.push_str("降级用 probe 坐标");
                        }
                    }
                }
                match coords {
                    Some((x, y)) => {
                        if step.action == "swipe" {
                            let to = step.to.as_ref().and_then(|t| {
                                match (t.first(), t.get(1)) {
                                    (Some(tx), Some(ty)) => Some((*tx, *ty)),
                                    _ => None,
                                }
                            });
                            match to {
                                Some((tx, ty)) => device::swipe(&serial, x, y, tx, ty, 800)?,
                                None => {
                                    status = Status::Fail;
                                    note.push_str("swipe 缺少 to 终点坐标");
                                }
                            }
                        } else {
                            device::tap(&serial, x, y)?;
                            if step.action == "input" {
                                sleep(Duration::from_secs(1));
                                let t = step.text.clone().unwrap_or_default();
                                device::input_text(&serial, &t)?;
                            }
                        }
                        sleep(Duration::from_secs(2));
                        post_op_check(&mut ctx, &mut note);
                    }
                    None => {
                        status = Status::Fail;
                        note.push_str("无可用坐标（先 probe）");
                        let sp = screenshot_path(&rdir, &script.meta.name, i);
                        let _ = device::screenshot(&serial, &sp);
                        shot = Some(sp);
                        stop = true;
                    }
                }
            }
            "assert_package" => {
                let fg = device::foreground_package(&serial)?;
                if fg.as_deref() != Some(script.meta.package.as_str()) {
                    status = Status::Fail;
                }
                note.push_str(&format!("前台包名: {}", fg.unwrap_or_default()));
            }
            other => {
                status = Status::Fail;
                note.push_str(&format!("未知 action: {other}"));
                stop = true;
            }
        }

        // 崩溃检查（每步之后）
        if !stop {
            if let Some(f) = device::dump_fatal_logcat(&serial).ok().flatten() {
                fatal = Some(f);
                status = Status::Fail;
                note.push_str("（检测到 FATAL 崩溃）");
                ctx.crashed = true;
                let sp = screenshot_path(&rdir, &script.meta.name, i);
                let _ = device::screenshot(&serial, &sp);
                shot = Some(sp);
                stop = true;
            }
        }
        if matches!(status, Status::Fail) && shot.is_none() && step.action != "assert_package" {
            let sp = screenshot_path(&rdir, &script.meta.name, i);
            let _ = device::screenshot(&serial, &sp);
            shot = Some(sp);
        }
        ctx.push(StepResult {
            index: i,
            action: step.action.clone(),
            desc: step.desc.clone().unwrap_or_default(),
            control: label,
            coords,
            status,
            note,
            screenshot: shot,
        });
    }

    if fatal.is_none() && !ctx.crashed {
        fatal = device::dump_fatal_logcat(&serial).ok().flatten();
        if fatal.is_some() {
            if let Some(r) = ctx.results.last_mut() {
                r.status = Status::Fail;
                r.note.push_str("（检测到 FATAL 崩溃）");
            }
        }
    }

    let ts = device::timestamp_now();
    let path = rdir.join(format!("run_{}_{}.md", script.meta.name, ts));
    let md = report::render(&script, "run", &format!("{}（{} / Android {}）", serial, model, version),
        &ctx.results, fatal.as_deref(), None);
    std::fs::write(&path, md)?;
    println!("[run] 报告：{}", path.display());

    let fails = ctx.results.iter().filter(|r| matches!(r.status, Status::Fail)).count();
    println!("[run] 完成：{} 步，失败 {} 步", ctx.results.len(), fails);
    if fails > 0 {
        Err(anyhow!("用例存在失败步骤，详见报告"))
    } else {
        Ok(())
    }
}
