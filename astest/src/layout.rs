//! layout 采集与控件匹配：调用 android CLI 获取视图树，按 id / content 定位控件坐标。

use crate::device::android_layout;
use crate::model::Control;
use anyhow::{anyhow, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// layout JSON 中的窗口节点
#[derive(Debug, Deserialize)]
struct Window {
    #[serde(rename = "type", default)]
    window_type: String,
    #[serde(rename = "window-title", default)]
    window_title: String,
    #[serde(default)]
    content: Vec<RawNode>,
}

/// layout JSON 中的元素节点（--flat 扁平列表）
#[derive(Debug, Deserialize, Clone)]
struct RawNode {
    #[serde(rename = "class", default)]
    class: String,
    #[serde(rename = "resource-id", default)]
    resource_id: String,
    #[serde(rename = "text", default)]
    text: String,
    #[serde(rename = "content-desc", default)]
    content_desc: String,
    #[serde(rename = "center", default)]
    center: String,
    #[serde(default)]
    #[allow(dead_code)] // layout 原始数据保留字段：后续可用于「仅点击 CLICKABLE 节点」校验
    interactions: Vec<String>,
}

/// 解析后的元素（对外简化视图）
#[derive(Debug, Clone)]
pub struct Element {
    pub class: String,
    pub resource_id: String,
    pub text: String,
    pub content_desc: String,
    pub center: (i32, i32),
}

/// 一次页面采集结果
pub struct PageSnapshot {
    pub elements: Vec<Element>,
    #[allow(dead_code)] // 窗口标题：报告/诊断备用
    pub window_title: String,
}

impl PageSnapshot {
    /// 页面签名：全部节点的 id|class 有序序列做长度敏感哈希（FNV，足够去重）
    pub fn signature(&self) -> u64 {
        let mut hash: u64 = 0xcbf29ce484222325;
        for e in &self.elements {
            for part in [&e.class, &e.resource_id] {
                for b in part.as_bytes() {
                    hash ^= *b as u64;
                    hash = hash.wrapping_mul(0x100000001b3);
                }
                hash ^= b'|' as u64;
                hash = hash.wrapping_mul(0x100000001b3);
            }
        }
        hash
    }

    /// 控件匹配：id 精确匹配优先；无 id 或未命中时按 content 匹配（先 text/desc 精确，后包含）。
    /// 返回匹配元素的坐标与展示名。
    pub fn find(&self, control: &Control) -> Option<((i32, i32), String)> {
        // 1) id 精确
        if let Some(id) = control.id.as_deref().filter(|s| !s.is_empty()) {
            if let Some(e) = self.elements.iter().find(|e| e.resource_id == id) {
                return Some((e.center, display(e)));
            }
        }
        // 2) content 精确（text 或 content-desc）
        if let Some(content) = control.content.as_deref().filter(|s| !s.is_empty()) {
            if let Some(e) = self.elements.iter().find(|e| {
                e.text == content || e.content_desc == content
            }) {
                return Some((e.center, display(e)));
            }
            // 3) content 包含
            if let Some(e) = self
                .elements
                .iter()
                .find(|e| e.text.contains(content) || e.content_desc.contains(content))
            {
                return Some((e.center, display(e)));
            }
        }
        None
    }
}

fn display(e: &Element) -> String {
    let rid = if e.resource_id.is_empty() {
        "(无id)".to_string()
    } else {
        e.resource_id.rsplit(":id/").next().unwrap_or("").to_string()
    };
    let label = if !e.text.is_empty() {
        format!("「{}」", e.text)
    } else if !e.content_desc.is_empty() {
        format!("「{}」", e.content_desc)
    } else {
        String::new()
    };
    format!("{}[{}]{}", e.class.rsplit('.').next().unwrap_or(""), rid, label)
}

/// 解析 center 字段 "[x,y]"
fn parse_center(s: &str) -> Option<(i32, i32)> {
    let inner = s.trim().trim_start_matches('[').trim_end_matches(']');
    let mut it = inner.split(',');
    let x = it.next()?.trim().parse().ok()?;
    let y = it.next()?.trim().parse().ok()?;
    Some((x, y))
}

/// 采集当前页面（调用 android CLI，输出临时 json 后解析）
pub fn fetch_layout(serial: &str, tmp_dir: &Path) -> Result<PageSnapshot> {
    let out_path: PathBuf = tmp_dir.join(format!("layout_{}.json", std::process::id()));
    android_layout(serial, &out_path)?;
    let text = std::fs::read_to_string(&out_path)
        .map_err(|e| anyhow!("读取 layout 输出失败: {e}"))?;
    let _ = std::fs::remove_file(&out_path);
    let data: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| anyhow!("layout JSON 解析失败: {e}"))?;

    let windows: Vec<Window> = if data.is_array() {
        serde_json::from_value(data).map_err(|e| anyhow!("窗口解析失败: {e}"))?
    } else {
        vec![serde_json::from_value(data).map_err(|e| anyhow!("窗口解析失败: {e}"))?]
    };

    let multi = windows.len() > 1;
    let mut elements = Vec::new();
    let mut window_title = String::new();
    for w in windows {
        if w.window_type == "SYSTEM" && multi {
            continue; // 多窗口时跳过系统窗口
        }
        window_title = w.window_title;
        for n in w.content {
            if let Some(center) = parse_center(&n.center) {
                elements.push(Element {
                    class: n.class,
                    resource_id: n.resource_id,
                    text: n.text,
                    content_desc: n.content_desc,
                    center,
                });
            }
        }
    }
    Ok(PageSnapshot { elements, window_title })
}

/// 等待页面稳定：连续两次采集签名一致（超时返回最后一次结果）
pub fn wait_page_stable(serial: &str, tmp_dir: &Path, timeout_sec: u64) -> Result<Option<PageSnapshot>> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_sec);
    let mut last: Option<PageSnapshot> = None;
    while std::time::Instant::now() < deadline {
        match fetch_layout(serial, tmp_dir) {
            Ok(cur) => {
                if let Some(prev) = &last {
                    if prev.signature() == cur.signature() {
                        return Ok(Some(cur));
                    }
                }
                last = Some(cur);
            }
            Err(e) => eprintln!("[warn] layout 采集失败: {e}"),
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    Ok(last)
}
