use dioxus::prelude::*;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use wasm_bindgen::{closure::Closure, JsCast};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Storage, Window};

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct ScriptInfo {
    id: String,
    name: String,
    description: String,
    package: String,
    serial: String,
    model: String,
    android_version: String,
    steps: usize,
    has_probe: bool,
    steps_detail: Vec<StepInfo>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct StepInfo {
    index: usize,
    action: String,
    desc: String,
    control: String,
    detail: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct ReportInfo {
    id: String,
    file_name: String,
    name: String,
    mode: String,
    timestamp: String,
    size: u64,
    verdict: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunEvent {
    run_id: String,
    script: String,
    kind: String,
    step: Option<usize>,
    action: String,
    status: String,
    message: String,
    raw: String,
}

#[derive(Clone, Debug, PartialEq)]
struct LogLine {
    kind: String,
    status: String,
    icon: String,
    text: String,
    raw: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Editor {
    id: String,
    content: String,
    original: String,
    is_new: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct Toast {
    message: String,
    is_error: bool,
}

#[derive(Clone, Debug, PartialEq)]
struct AppState {
    scripts: Vec<ScriptInfo>,
    selected: Vec<String>,
    reports: Vec<ReportInfo>,
    devices: Vec<String>,
    mode: String,
    running: bool,
    run_id: Option<String>,
    total_steps: usize,
    done_steps: usize,
    script_total: usize,
    script_done: usize,
    logs: Vec<LogLine>,
    status_kind: String,
    status_text: String,
    run_summary: String,
    report_id: Option<String>,
    report_content: String,
    editor: Option<Editor>,
    packages: Vec<String>,
    new_package: String,
    new_name: String,
    new_link: String,
    new_desc: String,
    show_new_script: bool,
    theme: String,
    toast: Option<Toast>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            scripts: Vec::new(),
            selected: Vec::new(),
            reports: Vec::new(),
            devices: Vec::new(),
            mode: "run".to_string(),
            running: false,
            run_id: None,
            total_steps: 0,
            done_steps: 0,
            script_total: 0,
            script_done: 0,
            logs: Vec::new(),
            status_kind: "idle".to_string(),
            status_text: "空闲".to_string(),
            run_summary: "就绪 · 选择脚本后开始".to_string(),
            report_id: None,
            report_content: String::new(),
            editor: None,
            packages: Vec::new(),
            new_package: String::new(),
            new_name: String::new(),
            new_link: String::new(),
            new_desc: String::new(),
            show_new_script: false,
            theme: "dark".to_string(),
            toast: None,
        }
    }
}

fn main() {
    dioxus::launch(app);
}

fn app() -> Element {
    let mut state = use_signal(AppState::default);

    use_effect(move || {
        let theme = load_theme();
        state.with_mut(|s| s.theme = theme.clone());
        apply_theme(&theme);
        let callback = Closure::<dyn FnMut(wasm_bindgen::JsValue)>::new(move |event| {
            match serde_wasm_bindgen::from_value::<TauriEvent<RunEvent>>(
                js_sys::Reflect::get(&event, &"payload".into()).unwrap_or_default(),
            ) {
                Ok(envelope) => on_run_event(state, envelope.payload),
                Err(error) => show_toast(state, format!("运行事件解析失败: {error}"), true),
            }
        });
        spawn(async move {
            match listen_run_events(&callback).await {
                Ok(()) => {
                    callback.forget();
                    refresh_all(state);
                }
                Err(error) => show_toast(state, error, true),
            }
        });
    });

    use_effect(move || {
        let log_count = state.read().logs.len();
        if log_count > 0 {
            if let Some(log) = window()
                .and_then(|window| window.document())
                .and_then(|document| document.get_element_by_id("run-log"))
                .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok())
            {
                log.set_scroll_top(log.scroll_height());
            }
        }
    });

    let view = state.read().clone();
    let selected_count = view.selected.len();
    let selected_scripts: Vec<ScriptInfo> = view
        .scripts
        .iter()
        .filter(|script| view.selected.contains(&script.id))
        .cloned()
        .collect();
    let total_selected_steps: usize = selected_scripts.iter().map(|script| script.steps).sum();
    let device_text = if view.devices.is_empty() {
        "无在线设备".to_string()
    } else {
        view.devices.join(" · ")
    };
    let passed_reports = view
        .reports
        .iter()
        .filter(|report| report.verdict == "pass")
        .count();
    let progress = if view.total_steps == 0 {
        0.0
    } else {
        (view.done_steps as f64 / view.total_steps as f64 * 100.0).min(100.0)
    };
    rsx! {
        document::Stylesheet { href: "/styles.css" }
        div {
            class: "app-shell",
            onkeydown: move |event| {
                let key = event.key().to_string();
                if key == "Escape" {
                    state.with_mut(|s| {
                        s.report_id = None;
                        s.editor = None;
                        s.show_new_script = false;
                    });
                } else if key.eq_ignore_ascii_case("s") && event.modifiers().ctrl() {
                    event.prevent_default();
                    save_editor(state);
                }
            },
            header {
                class: "top-app-bar",
                div { class: "brand",
                    span { class: "brand-mark", "✓" }
                    div { class: "brand-text",
                        h1 { "冒烟测试台" }
                        span { class: "brand-sub", "SmokeDesk · astest · Dioxus" }
                    }
                }
                div { class: "top-actions",
                    span {
                        class: if view.devices.is_empty() { "device-chip offline" } else { "device-chip online" },
                        title: "在线设备",
                        span { class: "chip-dot" }
                        span { "{device_text}" }
                    }
                    button {
                        class: "icon-btn",
                        title: "切换明暗主题",
                        aria_label: "切换主题",
                        onclick: move |_| toggle_theme(state),
                        if view.theme == "dark" { "☼" } else { "☾" }
                    }
                    button {
                        class: "icon-btn",
                        title: "刷新脚本与报告",
                        aria_label: "刷新",
                        onclick: move |_| refresh_all(state),
                        "↻"
                    }
                }
            }
            main { class: "workspace",
                section { class: "panel scripts-panel",
                    div { class: "panel-head",
                        div {
                            h2 { class: "panel-title", "可执行冒烟" }
                            p { class: "panel-hint", "共 {view.scripts.len()} 条 · 已选 {selected_count} 条" }
                        }
                        div { class: "head-actions",
                            button { class: "text-btn", onclick: move |_| open_new_script(state), "＋ 新建" }
                            button {
                                class: "text-btn",
                                disabled: view.running,
                                onclick: move |_| select_all(state),
                                "全选"
                            }
                            button {
                                class: "text-btn",
                                disabled: view.running,
                                onclick: move |_| state.with_mut(|s| s.selected.clear()),
                                "清空"
                            }
                        }
                    }
                    div { class: "segmented", role: "tablist", "aria-label": "执行模式",
                        button {
                            class: if view.mode == "run" { "segment is-active" } else { "segment" },
                            role: "tab",
                            disabled: view.running,
                            onclick: move |_| state.with_mut(|s| s.mode = "run".to_string()),
                            "执行 run"
                        }
                        button {
                            class: if view.mode == "probe" { "segment is-active" } else { "segment" },
                            role: "tab",
                            disabled: view.running,
                            onclick: move |_| state.with_mut(|s| s.mode = "probe".to_string()),
                            "探测 probe"
                        }
                    }
                    div { class: "script-list",
                        if view.scripts.is_empty() {
                            div { class: "empty-state", "没有发现脚本" }
                        } else {
                            for script in view.scripts.iter() {
                                ScriptCard { script: script.clone(), state }
                            }
                        }
                    }
                    div { class: "launch-bar",
                        button {
                            class: "filled-btn",
                            disabled: view.running || selected_count == 0,
                            onclick: move |_| start_run(state),
                            "▶ 开始运行"
                        }
                        button {
                            class: "outlined-btn danger",
                            disabled: !view.running,
                            onclick: move |_| cancel_run(state),
                            "■ 取消"
                        }
                    }
                }
                section { class: "panel steps-panel",
                    div { class: "panel-head",
                        div {
                            h2 { class: "panel-title", "执行步骤" }
                            p { class: "panel-hint",
                                if selected_scripts.is_empty() {
                                    "选中脚本查看详情"
                                } else {
                                    "{selected_scripts.len()} 条脚本 · 共 {total_selected_steps} 步"
                                }
                            }
                        }
                    }
                    div { class: "steps-detail",
                        if selected_scripts.is_empty() {
                            div { class: "empty-state", "在左侧选中脚本查看具体执行步骤" }
                        } else {
                            for script in selected_scripts.iter() {
                                StepsGroup { script: script.clone() }
                            }
                        }
                    }
                }
                section { class: "panel run-panel",
                    div { class: "panel-head",
                        div {
                            h2 { class: "panel-title", "运行状态" }
                            p { class: "panel-hint", "{view.run_summary}" }
                        }
                        span { class: "status-chip {view.status_kind}", "{view.status_text}" }
                    }
                    div { class: "progress-block",
                        div { class: "progress-meta",
                            span { "总进度 · {view.script_done}/{view.script_total} 条脚本" }
                            span { "{view.done_steps} / {view.total_steps}" }
                        }
                        div { class: "linear-progress",
                            div { class: "progress-bar", style: "width: {progress}%" }
                        }
                    }
                    div { id: "run-log", class: "run-log", aria_live: "polite",
                        if view.logs.is_empty() {
                            div { class: "log-placeholder", "运行日志将在这里实时显示" }
                        } else {
                            for (index, line) in view.logs.iter().enumerate() {
                                div {
                                    key: "{index}",
                                    class: "{log_class(line)}",
                                    span { class: "log-icon", "{line.icon}" }
                                    span { class: "log-text", "{line.text}" }
                                }
                            }
                        }
                    }
                }
                section { class: "panel reports-panel",
                    div { class: "panel-head",
                        div {
                            h2 { class: "panel-title", "测试报告" }
                            p { class: "panel-hint", "共 {view.reports.len()} 份 · 通过 {passed_reports} 份" }
                        }
                        button {
                            class: "icon-btn small",
                            title: "刷新报告",
                            aria_label: "刷新报告",
                            onclick: move |_| load_reports(state),
                            "↻"
                        }
                    }
                    div { class: "report-list",
                        if view.reports.is_empty() {
                            div { class: "empty-state", "暂无报告" }
                        } else {
                            for report in view.reports.iter() {
                                ReportCard { report: report.clone(), state }
                            }
                        }
                    }
                }
            }
            if let Some(report_id) = view.report_id.as_ref() {
                ReportDialog { report_id: report_id.clone(), content: view.report_content.clone(), state }
            }
            if let Some(editor) = view.editor.as_ref() {
                EditorDialog { editor: editor.clone(), state }
            }
            if view.show_new_script {
                NewScriptDialog { state, view: view.clone() }
            }
            if let Some(toast) = view.toast.as_ref() {
                div {
                    class: if toast.is_error { "snackbar show error" } else { "snackbar show" },
                    role: "status",
                    onclick: move |_| state.with_mut(|s| s.toast = None),
                    "{toast.message}"
                }
            }
        }
    }
}

#[component]
fn ScriptCard(script: ScriptInfo, state: Signal<AppState>) -> Element {
    let selected = state.read().selected.contains(&script.id);
    let script_id = script.id.clone();
    let edit_id = script.id.clone();
    let title = if script.name.is_empty() {
        script
            .id
            .rsplit('/')
            .next()
            .unwrap_or(&script.id)
            .to_string()
    } else {
        script.name.clone()
    };
    let serial = if script.serial.is_empty() {
        "未指定设备"
    } else {
        &script.serial
    };
    rsx! {
        div { class: if selected { "script-card is-selected" } else { "script-card" },
            button {
                class: "md-checkbox",
                aria_label: "选择 {title}",
                disabled: state.read().running,
                onclick: move |_| toggle_script(state, &script_id),
            }
            div { class: "script-body",
                div { class: "script-name", "{title}" }
                div { class: "script-desc", title: "{script.description}",
                    if script.description.is_empty() { "（无说明）" } else { "{script.description}" }
                }
                div { class: "script-meta",
                    span { class: "mini-chip", "{script.steps} 步" }
                    span { class: "mini-chip", "{serial}" }
                    span {
                        class: if script.has_probe { "mini-chip probe-yes" } else { "mini-chip probe-no" },
                        if script.has_probe { "坐标已探测" } else { "未探测 · 需 probe" }
                    }
                    button {
                        class: "mini-chip edit-script",
                        disabled: state.read().running,
                        onclick: move |_| open_editor(state, edit_id.clone(), false),
                        "编辑 ✎"
                    }
                }
            }
        }
    }
}

#[component]
fn StepsGroup(script: ScriptInfo) -> Element {
    let title = if script.name.is_empty() {
        script
            .id
            .rsplit('/')
            .next()
            .unwrap_or(&script.id)
            .to_string()
    } else {
        script.name.clone()
    };
    rsx! {
        div { class: "steps-group",
            div { class: "steps-group-title", "{title} ", span { "({script.steps_detail.len()} 步)" } }
            if script.steps_detail.is_empty() {
                div { class: "empty-state", "该脚本无步骤详情" }
            } else {
                for step in script.steps_detail.iter() {
                    div { class: "step-detail-card",
                        div { class: "step-detail-top",
                            span { class: "step-detail-index", "#{step.index}" }
                            span { class: "step-detail-action", "{step.action}" }
                        }
                        if !step.desc.is_empty() {
                            div { class: "step-detail-desc", "{step.desc}" }
                        }
                        if !step.control.is_empty() && step.control != "id= content=「」" {
                            div { class: "step-detail-meta", "{step.control}" }
                        }
                        if !step.detail.is_empty() {
                            div { class: "step-detail-meta", "{step.detail}" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ReportCard(report: ReportInfo, state: Signal<AppState>) -> Element {
    let id = report.id.clone();
    let icon = match report.verdict.as_str() {
        "pass" => "✅",
        "fail" => "❌",
        _ => "📄",
    };
    let verdict_class = match report.verdict.as_str() {
        "pass" => "pass",
        "fail" => "fail",
        _ => "",
    };
    let size_kb = format!("{:.1}", report.size as f64 / 1024.0);
    rsx! {
        button {
            class: "report-card",
            onclick: move |_| open_report(state, id.clone()),
            span { class: "report-icon {verdict_class}", "{icon}" }
            span { class: "report-body",
                span { class: "report-name", "{report.name}" }
                span { class: "report-sub", "{report.timestamp} · {size_kb} KB" }
            }
            span { class: "mode-badge {report.mode}", "{report.mode}" }
        }
    }
}

fn log_class(line: &LogLine) -> String {
    if line.raw {
        format!("log-row kind-{} status-{} is-raw", line.kind, line.status)
    } else {
        format!("log-row kind-{} status-{}", line.kind, line.status)
    }
}

#[component]
fn ReportDialog(report_id: String, content: String, state: Signal<AppState>) -> Element {
    let info = state
        .read()
        .reports
        .iter()
        .find(|r| r.id == report_id)
        .cloned();
    let title = info
        .as_ref()
        .map(|r| r.name.clone())
        .unwrap_or_else(|| "报告".to_string());
    let subtitle = info
        .as_ref()
        .map(|r| format!("{} · {} · {}", r.mode, r.timestamp, r.file_name))
        .unwrap_or(report_id);
    rsx! {
        div { class: "dialog-backdrop",
            div { class: "dialog", role: "dialog", aria_modal: "true",
                div { class: "dialog-head",
                div { h2 { "{title}" } span { class: "dialog-sub", "{subtitle}" } }
                    button { class: "icon-btn", aria_label: "关闭", onclick: move |_| state.with_mut(|s| s.report_id = None), "×" }
                }
                article { class: "markdown",
                    for block in parse_markdown(&content) {
                        match block {
                            MarkdownBlock::Heading(level, text) => match level {
                                1 => rsx! { h1 { InlineText { text } } },
                                2 => rsx! { h2 { InlineText { text } } },
                                _ => rsx! { h3 { InlineText { text } } },
                            },
                            MarkdownBlock::Paragraph(text) => rsx! { p { InlineText { text } } },
                            MarkdownBlock::List(items) => rsx! {
                                ul { for item in items { li { InlineText { text: item } } } }
                            },
                            MarkdownBlock::Code(text) => rsx! { pre { code { "{text}" } } },
                            MarkdownBlock::Table(headers, rows) => rsx! {
                                table {
                                    thead { tr { for header in headers { th { InlineText { text: header } } } } }
                                    tbody {
                                        for row in rows {
                                            tr { for cell in row { td { InlineText { text: cell } } } }
                                        }
                                    }
                                }
                            },
                        }
                    }
                }
            }
        }
    }
}

#[derive(Debug)]
enum InlineToken {
    Text(String),
    Strong(String),
    Code(String),
}

#[component]
fn InlineText(text: String) -> Element {
    let tokens = inline_tokens(&text);
    rsx! {
        for token in tokens {
            match token {
                InlineToken::Text(value) => rsx! { "{value}" },
                InlineToken::Strong(value) => rsx! { strong { "{value}" } },
                InlineToken::Code(value) => rsx! { code { "{value}" } },
            }
        }
    }
}

#[component]
fn EditorDialog(editor: Editor, state: Signal<AppState>) -> Element {
    let changed = editor.content != editor.original || editor.is_new;
    rsx! {
        div { class: "dialog-backdrop",
            div { class: "dialog dialog-editor", role: "dialog", aria_modal: "true",
                div { class: "dialog-head",
                    div {
                        h2 { if editor.is_new { "编辑新脚本" } else { "编辑脚本" } }
                        span { class: "dialog-sub",
                            if editor.is_new { "在应用内编写 YAML，保存后生效" } else { "纯文本编辑，保存后刷新脚本清单与步骤" }
                        }
                    }
                    button { class: "icon-btn", aria_label: "关闭", onclick: move |_| state.with_mut(|s| s.editor = None), "×" }
                }
                div { class: "editor-toolbar",
                    span { class: "editor-path", "{editor.id}" }
                    span { class: if changed { "editor-status modified" } else { "editor-status" },
                        if changed { "有未保存修改" } else { "已加载" }
                    }
                }
                textarea {
                    class: "editor-text",
                    spellcheck: "false",
                    autocomplete: "off",
                    autocapitalize: "off",
                    value: "{editor.content}",
                    placeholder: "在此编写 YAML 脚本…",
                    oninput: move |event| {
                        let value = event.value();
                        state.with_mut(|s| {
                            if let Some(editor) = s.editor.as_mut() {
                                editor.content = value;
                            }
                        });
                    }
                }
                div { class: "editor-actions",
                    button { class: "outlined-btn", onclick: move |_| state.with_mut(|s| s.editor = None), "取消" }
                    button { class: "filled-btn", onclick: move |_| save_editor(state), "保存" }
                }
            }
        }
    }
}

#[component]
fn NewScriptDialog(state: Signal<AppState>, view: AppState) -> Element {
    rsx! {
        div { class: "dialog-backdrop",
            div { class: "dialog dialog-form", role: "dialog", aria_modal: "true",
                div { class: "dialog-head",
                    div { h2 { "新建脚本" } span { class: "dialog-sub", "创建后进入应用内编辑器" } }
                    button { class: "icon-btn", aria_label: "关闭", onclick: move |_| state.with_mut(|s| s.show_new_script = false), "×" }
                }
                div { class: "form-body",
                    label { class: "field",
                        span { class: "field-label", "所属应用包名目录" }
                        select {
                            class: "field-input",
                            value: "{view.new_package}",
                            oninput: move |event| state.with_mut(|s| s.new_package = event.value()),
                            for package in view.packages.iter() {
                                option { value: "{package}", "{package}" }
                            }
                        }
                    }
                    label { class: "field",
                        span { class: "field-label", "脚本文件名" }
                        input {
                            class: "field-input",
                            value: "{view.new_name}",
                            placeholder: "例如 05_new_flow",
                            oninput: move |event| state.with_mut(|s| s.new_name = event.value())
                        }
                    }
                    label { class: "field",
                        span { class: "field-label", "链路名称 name" }
                        input {
                            class: "field-input",
                            value: "{view.new_link}",
                            placeholder: "例如 new_flow",
                            oninput: move |event| state.with_mut(|s| s.new_link = event.value())
                        }
                    }
                    label { class: "field",
                        span { class: "field-label", "链路说明 description" }
                        input {
                            class: "field-input",
                            value: "{view.new_desc}",
                            placeholder: "这条链路验证什么",
                            oninput: move |event| state.with_mut(|s| s.new_desc = event.value())
                        }
                    }
                    p { class: "form-hint",
                        "将生成含 meta、示例步骤及各 action 注释写法的 YAML 模板，随后在应用内编辑器打开。设备信息留空，按实际填写；坐标由 astest probe 生成。"
                    }
                    div { class: "form-actions",
                        button { class: "outlined-btn", onclick: move |_| state.with_mut(|s| s.show_new_script = false), "取消" }
                        button { class: "filled-btn", onclick: move |_| create_script(state), "创建并编辑" }
                    }
                }
            }
        }
    }
}

#[derive(Deserialize)]
struct TauriEvent<T> {
    payload: T,
}

async fn invoke_raw(command: &str, args: Value) -> Result<wasm_bindgen::JsValue, String> {
    let js_args = serde_wasm_bindgen::to_value(&args)
        .map_err(|error| format!("{command} 参数转换失败: {error}"))?;
    let tauri = js_sys::Reflect::get(&js_sys::global(), &"__TAURI__".into()).map_err(js_error)?;
    let core = js_sys::Reflect::get(&tauri, &"core".into()).map_err(js_error)?;
    let invoke = js_sys::Reflect::get(&core, &"invoke".into())
        .map_err(js_error)?
        .dyn_into::<js_sys::Function>()
        .map_err(js_error)?;
    let parameters = js_sys::Array::new();
    parameters.push(&command.into());
    parameters.push(&js_args);
    let promise = invoke
        .apply(&core, &parameters)
        .map_err(js_error)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error)?;
    JsFuture::from(promise).await.map_err(js_error)
}

async fn invoke<T: DeserializeOwned>(command: &str, args: Value) -> Result<T, String> {
    let result = invoke_raw(command, args).await?;
    serde_wasm_bindgen::from_value(result)
        .map_err(|error| format!("{command} 返回值解析失败: {error}"))
}

async fn listen_run_events(
    callback: &Closure<dyn FnMut(wasm_bindgen::JsValue)>,
) -> Result<(), String> {
    let tauri = js_sys::Reflect::get(&js_sys::global(), &"__TAURI__".into()).map_err(js_error)?;
    let event_api = js_sys::Reflect::get(&tauri, &"event".into()).map_err(js_error)?;
    let listen = js_sys::Reflect::get(&event_api, &"listen".into())
        .map_err(js_error)?
        .dyn_into::<js_sys::Function>()
        .map_err(js_error)?;
    let parameters = js_sys::Array::new();
    parameters.push(&"run-event".into());
    parameters.push(callback.as_ref());
    let promise = listen
        .apply(&event_api, &parameters)
        .map_err(js_error)?
        .dyn_into::<js_sys::Promise>()
        .map_err(js_error)?;
    JsFuture::from(promise).await.map_err(js_error)?;
    Ok(())
}

fn js_error(error: wasm_bindgen::JsValue) -> String {
    error.as_string().unwrap_or_else(|| format!("{error:?}"))
}

fn refresh_all(state: Signal<AppState>) {
    load_devices(state);
    load_scripts(state);
    load_reports(state);
}

fn load_devices(mut state: Signal<AppState>) {
    spawn(async move {
        match invoke::<Vec<String>>("list_devices", json!({})).await {
            Ok(devices) => state.with_mut(|s| s.devices = devices),
            Err(error) => show_toast(state, error, true),
        }
    });
}

fn load_scripts(mut state: Signal<AppState>) {
    spawn(async move {
        match invoke::<Vec<ScriptInfo>>("list_scripts", json!({})).await {
            Ok(scripts) => state.with_mut(|s| {
                let valid: HashSet<String> =
                    scripts.iter().map(|script| script.id.clone()).collect();
                s.selected.retain(|id| valid.contains(id));
                s.scripts = scripts;
            }),
            Err(error) => show_toast(state, error, true),
        }
    });
}

fn load_reports(mut state: Signal<AppState>) {
    spawn(async move {
        match invoke::<Vec<ReportInfo>>("list_reports", json!({})).await {
            Ok(reports) => state.with_mut(|s| s.reports = reports),
            Err(error) => show_toast(state, error, true),
        }
    });
}

fn show_toast(mut state: Signal<AppState>, message: String, is_error: bool) {
    state.with_mut(|s| s.toast = Some(Toast { message, is_error }));
}

fn toggle_script(mut state: Signal<AppState>, id: &str) {
    state.with_mut(|s| {
        if s.running {
            return;
        }
        if let Some(index) = s.selected.iter().position(|selected| selected == id) {
            s.selected.remove(index);
        } else {
            s.selected.push(id.to_string());
        }
    });
}

fn select_all(mut state: Signal<AppState>) {
    state.with_mut(|s| {
        if !s.running {
            s.selected = s.scripts.iter().map(|script| script.id.clone()).collect();
        }
    });
}

fn start_run(mut state: Signal<AppState>) {
    let (ids, mode, total_steps) = {
        let current = state.read();
        if current.running || current.selected.is_empty() {
            return;
        }
        let ids = current.selected.clone();
        let total_steps = ids
            .iter()
            .filter_map(|id| current.scripts.iter().find(|script| &script.id == id))
            .map(|script| script.steps)
            .sum();
        (ids, current.mode.clone(), total_steps)
    };

    state.with_mut(|s| {
        s.running = true;
        s.run_id = None;
        s.total_steps = total_steps;
        s.done_steps = 0;
        s.script_total = ids.len();
        s.script_done = 0;
        s.logs.clear();
        s.status_kind = "running".to_string();
        s.status_text = "运行中".to_string();
        s.run_summary = format!("正在执行 {} 条脚本（{mode}）…", ids.len());
    });
    spawn(async move {
        match invoke::<String>("run_scripts", json!({ "ids": ids, "mode": mode })).await {
            Ok(run_id) => state.with_mut(|s| s.run_id = Some(run_id)),
            Err(error) => {
                state.with_mut(|s| {
                    s.running = false;
                    s.status_kind = "idle".to_string();
                    s.status_text = "空闲".to_string();
                });
                show_toast(state, error, true);
            }
        }
    });
}

fn cancel_run(state: Signal<AppState>) {
    spawn(async move {
        match invoke::<bool>("cancel_run", json!({})).await {
            Ok(true) => show_toast(state, "已发送取消指令".to_string(), false),
            Ok(false) => show_toast(state, "当前没有可取消的进程".to_string(), false),
            Err(error) => show_toast(state, error, true),
        }
    });
}

fn on_run_event(mut state: Signal<AppState>, event: RunEvent) {
    let current_id = state.read().run_id.clone();
    if current_id.as_ref().is_some_and(|id| id != &event.run_id) {
        return;
    }
    let script = event.script.rsplit('/').next().unwrap_or(&event.script);
    let (icon, text, raw) = match event.kind.as_str() {
        "script-start" => ("▶", event.message.clone(), false),
        "step-start" => (
            "·",
            format!(
                "#{} {} {}",
                event.step.map_or("?".to_string(), |n| n.to_string()),
                event.action,
                event.message
            ),
            false,
        ),
        "step-done" => {
            state.with_mut(|s| s.done_steps += 1);
            (
                if event.status == "pass" { "✓" } else { "✗" },
                format!(
                    "#{} {} {}",
                    event.step.map_or("?".to_string(), |n| n.to_string()),
                    event.action,
                    event.message
                ),
                false,
            )
        }
        "log" => ("›", event.message.clone(), true),
        "report" => ("📄", event.message.clone(), false),
        "summary" => (
            if event.status == "pass" { "✔" } else { "✖" },
            event.message.clone(),
            false,
        ),
        "script-done" => {
            state.with_mut(|s| s.script_done += 1);
            ("■", format!("{script} {}", event.message), false)
        }
        "cancelled" => ("■", format!("{script} {}", event.message), false),
        "error" => ("!", event.message.clone(), false),
        "all-done" => {
            state.with_mut(|s| {
                s.running = false;
                let cancelled = s.logs.iter().any(|line| line.kind == "cancelled");
                let failed = s
                    .logs
                    .iter()
                    .any(|line| line.status == "fail" || line.kind == "error");
                if cancelled {
                    s.status_kind = "cancelled".to_string();
                    s.status_text = "已取消".to_string();
                    s.run_summary = "运行已取消".to_string();
                } else if failed {
                    s.status_kind = "failed".to_string();
                    s.status_text = "有失败".to_string();
                    s.run_summary = "运行结束 · 存在失败步骤，请查看日志与报告".to_string();
                } else {
                    s.status_kind = "passed".to_string();
                    s.status_text = "全部通过".to_string();
                    s.run_summary = "运行结束 · 全部通过".to_string();
                }
            });
            load_reports(state);
            ("●", "全部任务结束".to_string(), false)
        }
        _ => (
            "›",
            if event.raw.is_empty() {
                event.message.clone()
            } else {
                event.raw.clone()
            },
            false,
        ),
    };
    state.with_mut(|s| {
        s.logs.push(LogLine {
            kind: event.kind,
            status: event.status,
            icon: icon.to_string(),
            text,
            raw,
        });
    });
}

fn open_report(mut state: Signal<AppState>, id: String) {
    let command_id = id.clone();
    spawn(async move {
        match invoke::<String>("read_report", json!({ "id": command_id })).await {
            Ok(content) => state.with_mut(|s| {
                s.report_content = content;
                s.report_id = Some(id);
            }),
            Err(error) => show_toast(state, error, true),
        }
    });
}

fn open_editor(mut state: Signal<AppState>, id: String, is_new: bool) {
    let command_id = id.clone();
    spawn(async move {
        match invoke::<String>("read_script", json!({ "id": command_id })).await {
            Ok(content) => state.with_mut(|s| {
                s.editor = Some(Editor {
                    id,
                    content: content.clone(),
                    original: content,
                    is_new,
                });
            }),
            Err(error) => show_toast(state, error, true),
        }
    });
}

fn save_editor(mut state: Signal<AppState>) {
    let Some(editor) = state.read().editor.clone() else {
        return;
    };
    if editor.content.trim().is_empty() {
        show_toast(state, "脚本内容不能为空".to_string(), true);
        return;
    }
    spawn(async move {
        match invoke_raw(
            "save_script",
            json!({ "id": editor.id, "content": editor.content }),
        )
        .await
        {
            Ok(_) => {
                state.with_mut(|s| s.editor = None);
                show_toast(state, format!("已保存 {}", editor.id), false);
                load_scripts(state);
            }
            Err(error) => show_toast(state, error, true),
        }
    });
}

fn open_new_script(mut state: Signal<AppState>) {
    spawn(async move {
        match invoke::<Vec<String>>("list_packages", json!({})).await {
            Ok(packages) if packages.is_empty() => {
                show_toast(state, "未找到含 scripts/ 目录的应用包".to_string(), true);
            }
            Ok(packages) => state.with_mut(|s| {
                s.new_package = packages.first().cloned().unwrap_or_default();
                s.new_name.clear();
                s.new_link.clear();
                s.new_desc.clear();
                s.packages = packages;
                s.show_new_script = true;
            }),
            Err(error) => show_toast(state, error, true),
        }
    });
}

fn create_script(mut state: Signal<AppState>) {
    let current = state.read().clone();
    let name = current.new_name.trim().to_string();
    let link = current.new_link.trim().to_string();
    if name.is_empty() || link.is_empty() || current.new_package.is_empty() {
        show_toast(
            state,
            "请填写脚本文件名、链路名称并选择应用包".to_string(),
            true,
        );
        return;
    }
    let description = if current.new_desc.trim().is_empty() {
        format!("TODO 链路说明（{link}）")
    } else {
        current.new_desc.trim().to_string()
    };
    spawn(async move {
        match invoke::<String>(
            "create_script",
            json!({
                "package": current.new_package,
                "name": name,
                "link": link,
                "desc": description
            }),
        )
        .await
        {
            Ok(id) => {
                state.with_mut(|s| s.show_new_script = false);
                load_scripts(state);
                open_editor(state, id, true);
            }
            Err(error) => show_toast(state, error, true),
        }
    });
}

fn toggle_theme(mut state: Signal<AppState>) {
    let theme = if state.read().theme == "dark" {
        "light"
    } else {
        "dark"
    }
    .to_string();
    state.with_mut(|s| s.theme = theme.clone());
    apply_theme(&theme);
    if let Some(storage) = local_storage() {
        let _ = storage.set_item("smokedesk-theme", &theme);
    }
}

fn window() -> Option<Window> {
    web_sys::window()
}

fn local_storage() -> Option<Storage> {
    window()?.local_storage().ok().flatten()
}

fn load_theme() -> String {
    local_storage()
        .and_then(|storage| storage.get_item("smokedesk-theme").ok().flatten())
        .filter(|theme| theme == "dark" || theme == "light")
        .unwrap_or_else(|| "dark".to_string())
}

fn apply_theme(theme: &str) {
    if let Some(document) = window().and_then(|window| window.document()) {
        if let Some(root) = document.document_element() {
            let _ = root.set_attribute("data-theme", theme);
        }
    }
}

#[derive(Debug)]
enum MarkdownBlock {
    Heading(usize, String),
    Paragraph(String),
    List(Vec<String>),
    Code(String),
    Table(Vec<String>, Vec<Vec<String>>),
}

fn parse_markdown(markdown: &str) -> Vec<MarkdownBlock> {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut blocks = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        if line.trim().is_empty() {
            index += 1;
            continue;
        }
        if line.starts_with("```") {
            index += 1;
            let mut code = Vec::new();
            while index < lines.len() && !lines[index].starts_with("```") {
                code.push(lines[index]);
                index += 1;
            }
            index = (index + 1).min(lines.len());
            blocks.push(MarkdownBlock::Code(code.join("\n")));
            continue;
        }
        if line.trim_start().starts_with('|')
            && index + 1 < lines.len()
            && lines[index + 1].chars().all(|c| "|-: \t".contains(c))
        {
            let headers = table_cells(line);
            index += 2;
            let mut rows = Vec::new();
            while index < lines.len() && lines[index].trim_start().starts_with('|') {
                rows.push(table_cells(lines[index]));
                index += 1;
            }
            blocks.push(MarkdownBlock::Table(headers, rows));
            continue;
        }
        if let Some((level, title)) = heading(line) {
            blocks.push(MarkdownBlock::Heading(level, title.to_string()));
            index += 1;
            continue;
        }
        if line.trim_start().starts_with("- ") {
            let mut items = Vec::new();
            while index < lines.len() && lines[index].trim_start().starts_with("- ") {
                items.push(lines[index].trim_start()[2..].to_string());
                index += 1;
            }
            blocks.push(MarkdownBlock::List(items));
            continue;
        }
        blocks.push(MarkdownBlock::Paragraph(line.to_string()));
        index += 1;
    }
    blocks
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line
        .chars()
        .take_while(|character| *character == '#')
        .count();
    if (1..=3).contains(&level) && line.as_bytes().get(level) == Some(&b' ') {
        Some((level, line[level + 1..].trim()))
    } else {
        None
    }
}

fn table_cells(row: &str) -> Vec<String> {
    row.trim()
        .trim_matches('|')
        .split('|')
        .map(|cell| cell.trim().to_string())
        .collect()
}

fn inline_tokens(text: &str) -> Vec<InlineToken> {
    let mut tokens = Vec::new();
    let mut remaining = text;
    while !remaining.is_empty() {
        let bold = remaining.find("**");
        let code = remaining.find('`');
        let next = match (bold, code) {
            (Some(bold), Some(code)) if bold <= code => Some((bold, true)),
            (Some(_), Some(code)) => Some((code, false)),
            (Some(bold), None) => Some((bold, true)),
            (None, Some(code)) => Some((code, false)),
            (None, None) => None,
        };
        let Some((start, is_bold)) = next else {
            tokens.push(InlineToken::Text(remaining.to_string()));
            break;
        };
        if start > 0 {
            tokens.push(InlineToken::Text(remaining[..start].to_string()));
        }
        let (marker, strong) = if is_bold { ("**", true) } else { ("`", false) };
        let value_start = start + marker.len();
        if let Some(end) = remaining[value_start..].find(marker) {
            let value = remaining[value_start..value_start + end].to_string();
            tokens.push(if strong {
                InlineToken::Strong(value)
            } else {
                InlineToken::Code(value)
            });
            remaining = &remaining[value_start + end + marker.len()..];
        } else {
            tokens.push(InlineToken::Text(remaining[..value_start].to_string()));
            remaining = &remaining[value_start..];
        }
    }
    tokens
}
