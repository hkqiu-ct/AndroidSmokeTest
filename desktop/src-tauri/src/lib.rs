//! SmokeDesk —— astest 冒烟测试的 Tauri 2 桌面后端。
//!
//! 职责：
//!   1. 扫描 <包名>/scripts/*.yaml 生成可多选的脚本清单
//!   2. 串行启动 astest（run / probe），逐行解析 stdout 并通过 `run-event` 推送到前端
//!   3. 支持随时取消（taskkill /T /F 终止进程树）
//!   4. 列出 / 读取 reports/ 下的 Markdown 报告
//!
//! 所有设备控制仍由 astest 内部发出，本后端只负责进程与文件。

use serde::Serialize;
use std::io::BufRead;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};

// ---------------------------------------------------------------------------
// 数据模型
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub package: String,
    pub serial: String,
    pub model: String,
    pub android_version: String,
    pub steps: usize,
    pub has_probe: bool,
    pub steps_detail: Vec<StepInfo>,
}

/// 单个步骤的可读摘要（供 UI 展示"具体执行步骤"）。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepInfo {
    pub index: usize,
    pub action: String,
    pub desc: String,
    pub control: String,
    pub detail: String,
}

fn yaml_display(v: &serde_yaml::Value) -> String {
    match v {
        serde_yaml::Value::String(s) => s.clone(),
        serde_yaml::Value::Number(n) => n.to_string(),
        serde_yaml::Value::Bool(b) => b.to_string(),
        serde_yaml::Value::Sequence(seq) => {
            let inside = seq.iter().map(yaml_display).collect::<Vec<_>>().join(", ");
            format!("[{inside}]")
        }
        _ => String::new(),
    }
}

fn yaml_string(v: Option<&serde_yaml::Value>, key: &str) -> String {
    v.and_then(|x| x.get(key)).map(yaml_display).unwrap_or_default()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportInfo {
    pub id: String,
    pub file_name: String,
    pub name: String,
    pub mode: String,
    pub timestamp: String,
    pub size: u64,
    pub verdict: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunEvent {
    pub run_id: String,
    pub script: String,
    pub kind: String,
    pub step: Option<usize>,
    pub action: String,
    pub status: String,
    pub message: String,
    pub raw: String,
}

// ---------------------------------------------------------------------------
// 全局状态
// ---------------------------------------------------------------------------

pub struct AppState {
    running_pid: Mutex<Option<u32>>,
    cancel_requested: Mutex<bool>,
    run_counter: Mutex<u64>,
}

impl AppState {
    fn new() -> Self {
        Self {
            running_pid: Mutex::new(None),
            cancel_requested: Mutex::new(false),
            run_counter: Mutex::new(0),
        }
    }
}

// ---------------------------------------------------------------------------
// 路径探测
// ---------------------------------------------------------------------------

/// 定位 AndroidSmokeTest 项目根。
/// 优先 SMOKE_ROOT 环境变量；其次编译期清单目录的上两级（构建时所在的工作区）；
/// 最后从 cwd / exe 目录向上查找。这样即使 exe 拷贝出工作区也能找到项目。
fn project_root() -> Result<PathBuf, String> {
    if let Ok(v) = std::env::var("SMOKE_ROOT") {
        let p = PathBuf::from(v);
        if p.join("astest").join("Cargo.toml").is_file() {
            return Ok(p);
        }
    }

    // 编译期清单目录：src-tauri 的上两级就是项目根
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    if let Some(root) = manifest_dir.parent().and_then(|p| p.parent()) {
        if root.join("astest").join("Cargo.toml").is_file() {
            return Ok(root.to_path_buf());
        }
    }

    let mut candidates = Vec::new();
    if let Ok(c) = std::env::current_dir() {
        candidates.push(c);
    }
    if let Ok(e) = std::env::current_exe() {
        if let Some(p) = e.parent() {
            candidates.push(p.to_path_buf());
        }
    }
    for mut dir in candidates {
        loop {
            if dir.join("astest").join("Cargo.toml").is_file() {
                return Ok(dir);
            }
            if !dir.pop() {
                break;
            }
        }
    }
    Err("无法定位项目根目录。请设置环境变量 SMOKE_ROOT 指向 AndroidSmokeTest 目录。".into())
}

/// 定位 astest 可执行文件：ASTEST_EXE > ~/.astest/ > 项目内 release 产物。
fn astest_exe() -> Result<PathBuf, String> {
    if let Ok(v) = std::env::var("ASTEST_EXE") {
        let p = PathBuf::from(v);
        if p.is_file() {
            return Ok(p);
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let p = PathBuf::from(home).join(".astest").join("astest.exe");
        if p.is_file() {
            return Ok(p);
        }
    }
    let p = project_root()?
        .join("astest")
        .join("target")
        .join("release")
        .join("astest.exe");
    if p.is_file() {
        return Ok(p);
    }
    Err("未找到 astest.exe。请先在项目根目录运行 ./build.sh".into())
}

// ---------------------------------------------------------------------------
// 事件推送
// ---------------------------------------------------------------------------

fn emit(
    app: &AppHandle,
    run_id: &str,
    script: &str,
    kind: &str,
    step: Option<usize>,
    action: &str,
    status: &str,
    message: &str,
    raw: &str,
) {
    let ev = RunEvent {
        run_id: run_id.to_string(),
        script: script.to_string(),
        kind: kind.to_string(),
        step,
        action: action.to_string(),
        status: status.to_string(),
        message: message.to_string(),
        raw: raw.to_string(),
    };
    let _ = app.emit("run-event", ev);
}

/// 把 astest 的一行 stdout 解析为结构化事件。
fn emit_line(app: &AppHandle, run_id: &str, script: &str, line: &str) {
    let t = line.trim();
    if t.is_empty() {
        return;
    }

    // [run] #0 launch  启动应用进入首页
    if let Some(rest) = t
        .strip_prefix("[run] #")
        .or_else(|| t.strip_prefix("[probe] #"))
    {
        let mut it = rest.splitn(3, char::is_whitespace);
        let step = it.next().unwrap_or("").trim();
        let action = it.next().unwrap_or("").trim();
        let desc = it.next().unwrap_or("").trim();
        emit(
            app,
            run_id,
            script,
            "step-start",
            step.parse().ok(),
            action,
            "",
            desc,
            line,
        );
        return;
    }

    //   ✅ #0 launch  id=... content=... 应用已到前台
    if t.starts_with('✅') || t.starts_with('❌') {
        let status = if t.starts_with('✅') { "pass" } else { "fail" };
        let rest = t
            .trim_start_matches(|c| c == '✅' || c == '❌')
            .trim();
        let mut it = rest.splitn(3, char::is_whitespace);
        let step = it.next().unwrap_or("").trim_start_matches('#');
        let action = it.next().unwrap_or("");
        let note = it.next().unwrap_or("");
        emit(
            app,
            run_id,
            script,
            "step-done",
            step.parse().ok(),
            action,
            status,
            note,
            line,
        );
        return;
    }

    // 报告 / sidecar 路径
    if t.starts_with("[run] 报告")
        || t.starts_with("[probe] 报告")
        || t.starts_with("[probe] 坐标 sidecar")
    {
        emit(app, run_id, script, "report", None, "", "", t, line);
        return;
    }

    // [run] 完成：8 步，失败 0 步
    if t.starts_with("[run] 完成") || t.starts_with("[probe] 完成") {
        let ok = t.contains("失败 0 步");
        emit(
            app,
            run_id,
            script,
            "summary",
            None,
            "",
            if ok { "pass" } else { "fail" },
            t,
            line,
        );
        return;
    }

    // 设备行 / 候选列表 / 告警等一律作为日志
    emit(app, run_id, script, "log", None, "", "", "", line);
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

/// 扫描所有 <包名>/scripts/*.yaml（排除 .probe.yaml sidecar）。
#[tauri::command]
fn list_scripts() -> Result<Vec<ScriptInfo>, String> {
    let root = project_root()?;
    let mut result = Vec::new();

    for entry in std::fs::read_dir(&root)
        .map_err(|e| format!("读取项目目录失败: {e}"))?
        .flatten()
    {
        let scripts_dir = entry.path().join("scripts");
        if !scripts_dir.is_dir() {
            continue;
        }
        let files = match std::fs::read_dir(&scripts_dir) {
            Ok(f) => f,
            Err(_) => continue,
        };
        for f in files.flatten() {
            let path = f.path();
            if !path.is_file() || path.extension().and_then(|s| s.to_str()) != Some("yaml") {
                continue;
            }
            let filename = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            if filename.ends_with(".probe.yaml") {
                continue;
            }

            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("读取 {} 失败: {e}", path.display()))?;
            let val: serde_yaml::Value = serde_yaml::from_str(&text)
                .map_err(|e| format!("解析 {} 失败: {e}", path.display()))?;

            let meta = val.get("meta");
            let device = meta.and_then(|m| m.get("device"));
            let str_at = |m: Option<&serde_yaml::Value>, key: &str| -> String {
                m.and_then(|x| x.get(key))
                    .map(|v| match v {
                        serde_yaml::Value::String(s) => s.clone(),
                        serde_yaml::Value::Number(n) => n.to_string(),
                        _ => String::new(),
                    })
                    .unwrap_or_default()
            };

            let steps_seq = val.get("steps").and_then(|s| s.as_sequence());
            let steps = steps_seq.map(|s| s.len()).unwrap_or(0);
            let steps_detail: Vec<StepInfo> = steps_seq
                .map(|seq| {
                    seq.iter()
                        .enumerate()
                        .map(|(i, step)| {
                            let control = step.get("control").map(|c| {
                                let id = yaml_string(Some(c), "id");
                                let content = yaml_string(Some(c), "content");
                                format!("id={id} content=「{content}」")
                            }).unwrap_or_default();
                            let action = yaml_string(Some(step), "action");
                            let mut bits = Vec::new();
                            if action == "wait" {
                                let milliseconds = step
                                    .get("milliseconds")
                                    .and_then(serde_yaml::Value::as_u64)
                                    .map(u128::from)
                                    .or_else(|| {
                                        step.get("seconds")
                                            .and_then(serde_yaml::Value::as_u64)
                                            .map(|seconds| u128::from(seconds) * 1_000)
                                    })
                                    .unwrap_or(300);
                                bits.push(format!("{milliseconds} ms"));
                            }
                            let text = yaml_string(Some(step), "text");
                            if !text.is_empty() { bits.push(format!("text=「{text}」")); }
                            let to = yaml_string(Some(step), "to");
                            if !to.is_empty() { bits.push(format!("to={to}")); }
                            if step.get("reset").and_then(|v| v.as_bool()).unwrap_or(false) {
                                bits.push("冷启动".to_string());
                            }
                            StepInfo {
                                index: i,
                                action,
                                desc: yaml_string(Some(step), "desc"),
                                control,
                                detail: bits.join(" · "),
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            let id = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let sidecar = PathBuf::from(format!("{}.probe.yaml", path.to_string_lossy()));

            result.push(ScriptInfo {
                id,
                name: str_at(meta, "name"),
                description: str_at(meta, "description"),
                package: str_at(meta, "package"),
                serial: str_at(device, "serial"),
                model: str_at(device, "model"),
                android_version: str_at(device, "android_version"),
                steps,
                has_probe: sidecar.is_file(),
                steps_detail,
            });
        }
    }
    result.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(result)
}

/// 列出在线设备（复用 astest devices）。
#[tauri::command]
fn list_devices() -> Result<Vec<String>, String> {
    let exe = astest_exe()?;
    let out = Command::new(exe)
        .arg("devices")
        .output()
        .map_err(|e| format!("启动 astest 失败: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "astest devices 失败: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect())
}

/// 串行运行多个脚本；立即返回 run_id，实际执行在后台线程，进度用 run-event 推送。
#[tauri::command]
fn run_scripts(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    ids: Vec<String>,
    mode: String,
) -> Result<String, String> {
    {
        let pid = state.running_pid.lock().map_err(|e| e.to_string())?;
        if pid.is_some() {
            return Err("已有任务正在运行，请先取消或等待结束".into());
        }
    }
    if ids.is_empty() {
        return Err("请至少选择一个脚本".into());
    }
    let mode = if mode == "probe" { "probe" } else { "run" };
    *state
        .cancel_requested
        .lock()
        .map_err(|e| e.to_string())? = false;

    let run_id = {
        let mut c = state.run_counter.lock().map_err(|e| e.to_string())?;
        *c += 1;
        format!("{:04}", *c)
    };

    let root = project_root()?;
    let exe = astest_exe()?;
    let st = Arc::clone(&state);
    let run_ids = ids.clone();
    let rid = run_id.clone();

    std::thread::spawn(move || {
        let total = run_ids.len();
        for (i, id) in run_ids.iter().enumerate() {
            if *st.cancel_requested.lock().unwrap() {
                break;
            }
            let script = root.join(id);
            if !script.is_file() {
                emit(
                    &app,
                    &rid,
                    id,
                    "error",
                    None,
                    "",
                    "",
                    &format!("脚本不存在: {}", script.display()),
                    "",
                );
                continue;
            }
            emit(
                &app,
                &rid,
                id,
                "script-start",
                None,
                "",
                "",
                &format!("({}/{}) 开始 {}", i + 1, total, id),
                "",
            );

            let mut cmd = Command::new(&exe);
            cmd.arg(mode)
                .arg(&script)
                .current_dir(&root)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());

            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    emit(
                        &app,
                        &rid,
                        id,
                        "error",
                        None,
                        "",
                        "",
                        &format!("启动 astest 失败: {e}"),
                        "",
                    );
                    continue;
                }
            };
            *st.running_pid.lock().unwrap() = Some(child.id());

            if let Some(out) = child.stdout.take() {
                for line in std::io::BufReader::new(out).lines().flatten() {
                    emit_line(&app, &rid, id, &line);
                    if *st.cancel_requested.lock().unwrap() {
                        break;
                    }
                }
            }
            if let Some(err) = child.stderr.take() {
                for line in std::io::BufReader::new(err).lines().flatten() {
                    if !line.trim().is_empty() {
                        emit(&app, &rid, id, "error", None, "", "", "", &line);
                    }
                }
            }
            let status = child.wait();
            *st.running_pid.lock().unwrap() = None;

            if *st.cancel_requested.lock().unwrap() {
                emit(&app, &rid, id, "cancelled", None, "", "", "已取消", "");
                break;
            }
            let ok = status.map(|s| s.success()).unwrap_or(false);
            emit(
                &app,
                &rid,
                id,
                "script-done",
                None,
                "",
                if ok { "pass" } else { "fail" },
                if ok { "执行完成" } else { "执行失败（详见日志与报告）" },
                "",
            );
        }
        emit(&app, &rid, "", "all-done", None, "", "", "", "");
    });

    Ok(run_id)
}

/// 随时取消：置取消标志 + 终止当前进程及其子进程。
#[tauri::command]
fn cancel_run(state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    *state
        .cancel_requested
        .lock()
        .map_err(|e| e.to_string())? = true;
    let pid = state
        .running_pid
        .lock()
        .map_err(|e| e.to_string())?
        .take();
    if let Some(pid) = pid {
        #[cfg(windows)]
        {
            let _ = Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .output();
        }
        #[cfg(not(windows))]
        {
            let _ = Command::new("kill").arg("-TERM").arg(pid.to_string()).output();
        }
        return Ok(true);
    }
    Ok(false)
}

#[tauri::command]
fn is_running(state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    Ok(state
        .running_pid
        .lock()
        .map_err(|e| e.to_string())?
        .is_some())
}

/// 从文件名解析 run_/probe_<链路>_<YYYYMMDD>_<HHMMSS>.md
fn parse_report_name(name: &str) -> (String, String, String) {
    let stem = name.strip_suffix(".md").unwrap_or(name);
    let mode = if stem.starts_with("run_") {
        "run"
    } else if stem.starts_with("probe_") {
        "probe"
    } else {
        "other"
    };
    let rest = stem
        .strip_prefix("run_")
        .or_else(|| stem.strip_prefix("probe_"))
        .unwrap_or(stem);
    let parts: Vec<&str> = rest.rsplitn(3, '_').collect();
    if parts.len() == 3 && parts[0].len() == 6 && parts[1].len() == 8 {
        (
            mode.to_string(),
            parts[2].to_string(),
            format!("{}_{}", parts[1], parts[0]),
        )
    } else {
        (mode.to_string(), rest.to_string(), String::new())
    }
}

#[tauri::command]
fn list_reports() -> Result<Vec<ReportInfo>, String> {
    let root = project_root()?;
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&root)
        .map_err(|e| format!("读取项目目录失败: {e}"))?
        .flatten()
    {
        let reports = entry.path().join("reports");
        if !reports.is_dir() {
            continue;
        }
        let files = match std::fs::read_dir(&reports) {
            Ok(f) => f,
            Err(_) => continue,
        };
        for f in files.flatten() {
            let path = f.path();
            if !path.is_file() || path.extension().and_then(|s| s.to_str()) != Some("md") {
                continue;
            }
            let filename = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let (mode, name, timestamp) = parse_report_name(&filename);
            let content = std::fs::read_to_string(&path).unwrap_or_default();
            let verdict = if content.contains("❌ 失败") {
                "fail"
            } else if content.contains("✅ 通过") {
                "pass"
            } else {
                "unknown"
            };
            let id = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(ReportInfo {
                id,
                file_name: filename,
                name,
                mode,
                timestamp,
                size: f.metadata().map(|m| m.len()).unwrap_or(0),
                verdict: verdict.to_string(),
            });
        }
    }
    out.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    Ok(out)
}

#[tauri::command]
fn read_report(id: String) -> Result<String, String> {
    let root = project_root()?;
    let path = root.join(&id);
    let canon_root = std::fs::canonicalize(&root).map_err(|e| e.to_string())?;
    let canon = std::fs::canonicalize(&path)
        .map_err(|e| format!("报告不存在: {e}"))?;
    if !canon.starts_with(&canon_root) {
        return Err("非法报告路径".into());
    }
    std::fs::read_to_string(&canon).map_err(|e| e.to_string())
}

/// 列出可作为脚本容器的应用包名目录（项目根下含 scripts/ 的目录）。
#[tauri::command]
fn list_packages() -> Result<Vec<String>, String> {
    let root = project_root()?;
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&root)
        .map_err(|e| format!("读取项目目录失败: {e}"))?
        .flatten()
    {
        if entry.path().join("scripts").is_dir() {
            names.push(entry.file_name().to_string_lossy().to_string());
        }
    }
    names.sort();
    Ok(names)
}

/// 在指定包名目录下新建脚本 YAML 模板，返回相对路径。
#[tauri::command]
fn create_script(package: String, name: String, link: String, desc: String) -> Result<String, String> {
    let root = project_root()?;
    let safe_name: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    if safe_name.is_empty() {
        return Err("脚本文件名不能为空".into());
    }
    if package.contains('/') || package.contains('\\') || package.contains("..") {
        return Err("非法包名目录".into());
    }
    let dir = root.join(&package).join("scripts");
    if !dir.is_dir() {
        return Err(format!("目录不存在: {}", dir.display()));
    }
    let filename = if safe_name.ends_with(".yaml") {
        safe_name
    } else {
        format!("{safe_name}.yaml")
    };
    let path = dir.join(&filename);
    if path.exists() {
        return Err(format!("脚本已存在: {filename}"));
    }

    let template = format!(
        r#"# =============================================================================
# 用例脚本：{link}
# =============================================================================
# 链路：TODO 在此描述完整链路与预期。
# 约定：一条完整链路 = 一个脚本；步骤按执行顺序排列，每步用 desc 写清意图。
# 红线：不执行任何「打印」动作（不进快速打印/扫描打印/远程打印入口）。
# 控件：id（resource-id 优先）与 content（text/content-desc 兜底）至少写一个；
#       坐标由 `astest probe` 探测生成 .probe.yaml，勿手填 coords。
# =============================================================================
meta:
  name: {link}
  description: {desc}
  package: {package}

  # ---- 当前使用设备信息（执行前校验，按实际填写）----
  device:
    serial: TODO_SERIAL
    model: TODO_MODEL
    android_version: "14"

steps:
  # 步骤0：冷启动应用
  - action: launch
    reset: true
    desc: 冷启动应用（清残留状态）

  # ---------- 步骤写法速查：复制所需示例，删掉行首 # 并替换占位值 ----------
  #  步骤x,点击事件
  # - action: tap
  #   control:
  #     id: 控件id
  #     content: 控件文本
  #   desc: 描述
  #
  #  步骤x,输入文本（先点控件获得焦点，再输入；text 仅 ASCII）
  # - action: input
  #   control:
  #     id: 输入框id
  #     content: 输入框提示文本
  #   text: hello
  #   desc: 描述
  #
  #  步骤x,拖动元素（起点为控件中心，to 为绝对终点 [x, y]）
  # - action: swipe
  #   control:
  #     id: 元素id
  #     content: 元素文本
  #   to: [800, 1200]
  #   desc: 描述
  #
  #  步骤x,固定等待（单位为毫秒）
  # - action: wait
  #   milliseconds: 300
  #   desc: 描述
  #
  #  步骤x,返回 / 回桌面（无需 control）
  # - action: back
  #   desc: 描述
  # - action: home
  #   desc: 描述
  #
  #  步骤x,启动应用（reset: true 为冷启动；不写则热启动）
  # - action: launch
  #   reset: true
  #   desc: 描述
  #
  #  步骤x,前台断言（校验 meta.package 仍在前台，通常放链路末尾）
  # - action: assert_package
  #   desc: 描述
  # ---------------------------------------------------------------------------

  # 收口：断言应用仍在前台
  - action: assert_package
    desc: 校验链路结束时应用在前台
"#
    );
    std::fs::write(&path, template)
        .map_err(|e| format!("写入脚本失败: {e}"))?;
    Ok(path
        .strip_prefix(&root)
        .unwrap_or(&path)
        .to_string_lossy()
        .replace('\\', "/"))
}

/// 读取已有脚本原文，供应用内纯文本编辑器加载。
#[tauri::command]
fn read_script(id: String) -> Result<String, String> {
    let root = project_root()?;
    let path = root.join(&id);
    let canon_root = std::fs::canonicalize(&root).map_err(|e| e.to_string())?;
    let canon = std::fs::canonicalize(&path)
        .map_err(|e| format!("脚本不存在: {e}"))?;
    if !canon.starts_with(&canon_root) || canon.extension().and_then(|s| s.to_str()) != Some("yaml") {
        return Err("非法脚本路径".into());
    }
    std::fs::read_to_string(&canon).map_err(|e| e.to_string())
}

/// 保存脚本原文（新建与编辑共用）。
#[tauri::command]
fn save_script(id: String, content: String) -> Result<(), String> {
    let root = project_root()?;
    let path = root.join(&id);
    let canon_root = std::fs::canonicalize(&root).map_err(|e| e.to_string())?;
    let parent = path.parent().ok_or_else(|| "非法脚本路径".to_string())?;
    let canon_parent = std::fs::canonicalize(parent)
        .map_err(|e| format!("目录不存在: {e}"))?;
    if !canon_parent.starts_with(&canon_root) || path.extension().and_then(|s| s.to_str()) != Some("yaml") {
        return Err("非法脚本路径".into());
    }
    std::fs::write(&path, content).map_err(|e| format!("保存脚本失败: {e}"))
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

pub fn run() {
    tauri::Builder::default()
        .manage(Arc::new(AppState::new()))
        .invoke_handler(tauri::generate_handler![
            list_scripts,
            list_devices,
            run_scripts,
            cancel_run,
            is_running,
            list_reports,
            read_report,
            list_packages,
            create_script,
            read_script,
            save_script,
        ])
        .run(tauri::generate_context!())
        .expect("error while running SmokeDesk");
}
