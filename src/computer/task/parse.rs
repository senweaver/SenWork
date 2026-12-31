// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::BTreeMap;

use super::step::{ScrollDir, StepAction, TargetSpec, TaskPlan, TaskStep};
use crate::computer::perception::element::clip;

const DEFAULT_SCROLL_AMOUNT: i32 = 3;
const EDGE_SCROLL_AMOUNT: i32 = 15;
const MAX_SCROLL_AMOUNT: i32 = 50;
const DEFAULT_WAIT_FOR_MS: u64 = 15_000;
const MAX_WAIT_MS: u64 = 120_000;
const GOAL_LIMIT: usize = 400;
const TRIM_CHARS: &[char] = &[
    ' ', '\t', '，', ',', '。', '.', '；', ';', '！', '!', '？', '?', '、', ':', '：',
];

static PLACEHOLDER: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\{\{\s*([^{}\s]+)\s*\}\}").expect("placeholder regex"));
static LIST_MARKER: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^\s*(?:(?:第\s*\d+\s*步|步骤\s*\d+|step\s*\d+)\s*[:：.、]?|\d+\s*[.、)）:：]|[（(]\d+[)）]|[-*•·●▪]\s|[①-⑳])\s*")
        .expect("list marker regex")
});
static LEADING_ADVERB: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:首先|先|然后|接着|再|最后|并且|并|请|随后|之后|first|then|next|finally|and|please)\s*[,，]?\s*")
        .expect("adverb regex")
});
static HEADING: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:步骤|操作步骤|执行步骤|任务|steps?|task)\s*[:：]?$").expect("heading regex")
});
static QUOTED: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"[“"'「『‘`]([^”"'」』’`]+)[”"'」』’`]"#).expect("quote regex")
});
static URL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(https?://[^\s，。；;“”]+|www\.[^\s，。；;“”]+|\b[a-z0-9-]+(?:\.[a-z0-9-]+)*\.(?:com|cn|net|org|io|dev|ai|edu|gov|app|me|info|co)(?:/[^\s，。；;“”]*)?)")
        .expect("url regex")
});
static ENGLISH_THEN: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\s*,?\s*(?:and\s+)?then\s+").expect("then regex"));
static WAIT_SECONDS: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:等待|等|暂停|停顿|wait|sleep|pause)\s*(?:for\s*)?(\d+(?:\.\d+)?)\s*(毫秒|ms|秒钟|秒|s|sec|secs|seconds?|分钟|min|mins|minutes?)?$")
        .expect("wait regex")
});
static WAIT_FOR: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:等待|等到|直到|wait\s+(?:for|until))\s*(.+?)\s*(?:出现|显示|加载完成|加载出来|打开|appears?|shows?\s+up|is\s+visible|loads?)?$")
        .expect("wait for regex")
});
static CLOSE_WINDOW: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:关闭|关掉)\s*(?:当前|这个)?\s*(?:窗口|程序|应用)$|^close\s+(?:the\s+)?(?:current\s+)?(?:window|app|application)$")
        .expect("close regex")
});
static DRAG_CN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:把|将)?\s*(.+?)\s*(?:拖动|拖拽|拖放|拖)\s*(?:到|至)\s*(.+)$").expect("drag regex")
});
static DRAG_EN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^drag\s+(.+?)\s+(?:to|onto|into)\s+(.+)$").expect("drag en regex")
});
static TYPE_IN_CN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^在\s*(.+?)\s*(?:中|里|内|上|处)?\s*(?:输入|键入|填写|填入|写入|录入)\s*(.+)$")
        .expect("type in regex")
});
static FILL_CN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:将|把)\s*(.+?)\s*(?:输入|填入|填写|写入|键入)(?:到|至|进)?\s*(.+)$")
        .expect("fill regex")
});
static TYPE_TO_CN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:输入|键入|填写|填入|写入|录入)\s*(.+?)\s*(?:到|至|进)\s*(.+)$")
        .expect("type to regex")
});
static TYPE_INTO_EN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:type|enter|input|write|fill\s+in)\s+(.+?)\s+(?:into|in)\s+(?:the\s+)?(.+)$")
        .expect("type into regex")
});
static TYPE_PLAIN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:输入|键入|填写|填入|写入|录入|type|enter|input|write)\s*[:：]?\s*(.+)$")
        .expect("type regex")
});
static KEY: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:按下|按|敲击|敲|使用快捷键|快捷键|press|hit|tap)\s*(.+)$").expect("key regex")
});
static SCROLL: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:向?\s*(上|下|左|右)\s*(?:滚动|滑动|翻动|翻页)|(?:滚动|滑动|翻动)\s*(?:页面|屏幕|列表)?\s*(?:到|向|至)?\s*(上|下|左|右|顶部|底部|最上面|最下面)?|scroll\s*(?:to\s+the\s+)?(up|down|left|right|top|bottom)?)\s*(\d+)?\s*(?:次|下|格|页|times)?$")
        .expect("scroll regex")
});
static DOUBLE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:双击|double[\s-]?click)\s*(?:on\s+)?(.+)$").expect("double regex")
});
static RIGHT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:右键(?:点击|单击)?|右击|right[\s-]?click)\s*(?:on\s+)?(.+)$").expect("right regex")
});
static OPEN: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:打开|启动|运行|开启|open|launch|start|run)\s*(.+)$").expect("open regex")
});
static SWITCH: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:切换到|切换至|切到|切回到?|回到|switch\s+(?:back\s+)?to|focus(?:\s+on)?|activate|bring\s+up)\s*(?:the\s+)?(.+)$")
        .expect("switch regex")
});
static VISIT: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:访问|浏览|前往|进入|转到|go\s+to|visit|navigate\s+to|browse\s+to)\s*(.+)$")
        .expect("visit regex")
});
static CLICK: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)^(?:点击|单击|点选|点一下|点按|轻点|点|选择|选中|勾选|取消勾选|click|tap|select|choose|check|uncheck)\s*(?:on\s+)?(?:the\s+)?(.+)$")
        .expect("click regex")
});
static F_KEY: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)^f(?:[1-9]|1[0-2])$").expect("f key regex"));

const CLAUSE_SEPARATORS: &[&str] = &["然后", "接着", "随后", "；", ";", "。", "->", "→"];
const SOFT_SEPARATORS: &[&str] = &["并且", "并", "再", "，", ",", "、", " and "];
const VERB_PREFIXES: &[&str] = &[
    "按", "点击", "单击", "双击", "右键", "右击", "输入", "键入", "填写", "填入", "写入", "录入",
    "打开", "启动", "运行", "关闭", "退出", "等待", "等到", "滚动", "滑动", "翻页", "拖动", "拖拽",
    "选择", "选中", "勾选", "取消", "访问", "浏览", "前往", "进入", "切换", "切到", "回到", "返回",
    "回车", "保存", "另存", "搜索", "查找", "发送", "提交", "确认", "登录", "复制", "粘贴", "剪切",
    "删除", "上传", "下载", "刷新", "新建", "创建", "添加", "最大化", "最小化", "在", "把", "将",
    "press", "click", "double", "right", "type", "enter", "input", "fill", "write", "open",
    "launch", "start", "run", "close", "quit", "exit", "wait", "scroll", "drag", "select",
    "choose", "check", "uncheck", "visit", "go", "navigate", "browse", "switch", "focus", "save",
    "search", "find", "send", "submit", "confirm", "login", "log", "sign", "copy", "paste", "cut",
    "delete", "upload", "download", "refresh", "create", "add", "tap", "hit",
];
const CN_KEY_PREFIXES: &[&str] = &["回车", "空格", "退格"];
const SWITCH_ITEM_WORDS: &[&str] = &[
    "选项卡", "标签页", "标签", "页签", "页面", "面板", "视图", "菜单", "tab", "page", "panel",
    "view", "menu",
];
const WINDOW_SUFFIXES: &[&str] = &[
    "的窗口", "窗口", "的界面", "界面", "应用程序", "应用", "程序", " window", " application", " app",
];

const ROLE_SUFFIXES: &[(&str, &str, bool)] = &[
    ("菜单项", "menu item", true),
    ("下拉菜单", "combo box", true),
    ("下拉框", "combo box", true),
    ("下拉列表", "combo box", true),
    ("复选框", "check box", true),
    ("勾选框", "check box", true),
    ("单选按钮", "check box", true),
    ("单选框", "check box", true),
    ("输入框", "edit", true),
    ("文本框", "edit", true),
    ("编辑框", "edit", true),
    ("搜索框", "edit", false),
    ("地址栏", "edit", false),
    ("按钮", "button", true),
    ("菜单", "menu item", true),
    ("超链接", "link", true),
    ("链接", "link", true),
    ("选项卡", "tab", true),
    ("标签页", "tab", true),
    ("图标", "icon", true),
    ("列表项", "list item", true),
    ("选项", "list item", true),
    (" menu item", "menu item", true),
    (" button", "button", true),
    (" menu", "menu item", true),
    (" link", "link", true),
    (" tab", "tab", true),
    (" field", "edit", true),
    (" text box", "edit", true),
    (" textbox", "edit", true),
    (" input", "edit", true),
    (" search box", "edit", false),
    (" box", "edit", true),
    (" icon", "icon", true),
    (" checkbox", "check box", true),
    (" check box", "check box", true),
    (" dropdown", "combo box", true),
    (" option", "list item", true),
];

const UI_WORDS: &[&str] = &[
    "菜单", "按钮", "选项卡", "标签页", "链接", "对话框", "面板", "侧边栏", "文件夹", "输入框", "menu",
    "button", "tab", "link", "dialog", "panel", "sidebar", "folder",
];

pub fn substitute_values(text: &str, values: &BTreeMap<String, String>) -> String {
    if values.is_empty() {
        return text.to_string();
    }
    PLACEHOLDER
        .replace_all(text, |caps: &regex::Captures| {
            values
                .get(&caps[1])
                .cloned()
                .unwrap_or_else(|| caps[0].to_string())
        })
        .into_owned()
}

fn quotes(text: &str) -> Vec<String> {
    QUOTED
        .captures_iter(text)
        .filter_map(|c| c.get(1).map(|m| m.as_str().trim().to_string()))
        .filter(|s| !s.is_empty())
        .collect()
}

fn quote_mask(chars: &[char]) -> Vec<bool> {
    let mut mask = vec![false; chars.len()];
    let mut closing: Option<char> = None;
    for (i, c) in chars.iter().enumerate() {
        match closing {
            Some(close) => {
                mask[i] = true;
                if *c == close {
                    closing = None;
                }
            }
            None => {
                let close = match c {
                    '“' => Some('”'),
                    '「' => Some('」'),
                    '『' => Some('』'),
                    '‘' => Some('’'),
                    '"' => Some('"'),
                    '`' => Some('`'),
                    _ => None,
                };
                if let Some(close) = close {
                    let has_close = chars[i + 1..].contains(&close);
                    if has_close {
                        mask[i] = true;
                        closing = Some(close);
                    }
                }
            }
        }
    }
    mask
}

fn starts_with_at(chars: &[char], at: usize, pattern: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    if at + pattern.len() > chars.len() {
        return false;
    }
    chars[at..at + pattern.len()]
        .iter()
        .zip(pattern.iter())
        .all(|(a, b)| a.to_lowercase().eq(b.to_lowercase()))
}

fn starts_with_verb(rest: &str) -> bool {
    let lowered = rest.trim_start().to_lowercase();
    VERB_PREFIXES.iter().any(|verb| {
        if !lowered.starts_with(verb) {
            return false;
        }
        if !verb.is_ascii() {
            return true;
        }
        lowered[verb.len()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphanumeric())
    })
}

fn split_on(text: &str, separators: &[&str], require_verb: bool) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mask = quote_mask(&chars);
    let mut parts: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut i = 0usize;
    while i < chars.len() {
        if !mask[i] {
            let hit = separators.iter().find(|sep| {
                let len = sep.chars().count();
                starts_with_at(&chars, i, sep)
                    && (i..(i + len).min(chars.len())).all(|k| !mask[k])
                    && (!require_verb || {
                        let rest: String = chars[i + len..].iter().collect();
                        starts_with_verb(&rest)
                    })
            });
            if let Some(sep) = hit {
                if !current.trim().is_empty() {
                    parts.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
                i += sep.chars().count();
                continue;
            }
        }
        current.push(chars[i]);
        i += 1;
    }
    if !current.trim().is_empty() {
        parts.push(current);
    }
    parts
}

fn clean(text: &str) -> String {
    text.trim().trim_matches(TRIM_CHARS).trim().to_string()
}

fn strip_quotes(text: &str) -> String {
    let trimmed = clean(text);
    if let Some(c) = QUOTED.captures(&trimmed) {
        if let Some(m) = c.get(0) {
            if m.start() == 0 && m.end() == trimmed.len() {
                return c[1].trim().to_string();
            }
        }
    }
    trimmed
}

fn value_text(raw: &str) -> String {
    let found = quotes(raw);
    if let Some(first) = found.first() {
        return first.clone();
    }
    strip_quotes(raw)
}

pub fn target_spec(raw: &str) -> TargetSpec {
    let text = clean(raw);
    if let Some(c) = QUOTED.captures(&text) {
        let inner = c[1].trim().to_string();
        let rest = text.replacen(&c[0], " ", 1);
        let role = ROLE_SUFFIXES
            .iter()
            .find(|(suffix, _, _)| rest.to_lowercase().contains(suffix.trim()))
            .map(|(_, role, _)| role.to_string());
        return TargetSpec { text: inner, role };
    }
    let lowered = text.to_lowercase();
    for (suffix, role, strip) in ROLE_SUFFIXES {
        if lowered.ends_with(suffix) || (suffix.starts_with(' ') && lowered == suffix.trim()) {
            let keep = if *strip {
                let total = text.chars().count();
                let drop = suffix.trim_start().chars().count().min(total);
                text.chars().take(total - drop).collect::<String>()
            } else {
                text.clone()
            };
            let keep = clean(
                keep.trim_end_matches(['的', ' '])
                    .trim_start_matches("the ")
                    .trim_start_matches("The "),
            );
            return TargetSpec {
                text: keep,
                role: Some(role.to_string()),
            };
        }
    }
    TargetSpec {
        text: clean(text.trim_start_matches("the ").trim_start_matches("The ")),
        role: None,
    }
}

fn key_token(token: &str) -> Option<(&'static str, bool)> {
    let t = token
        .trim()
        .trim_end_matches('键')
        .trim()
        .to_lowercase();
    let mapped = match t.as_str() {
        "ctrl" | "control" | "ctl" | "⌃" => ("ctrl", true),
        "alt" | "option" | "⌥" => ("alt", true),
        "shift" | "⇧" | "上档" => ("shift", true),
        "win" | "windows" | "徽标" | "windows徽标" | "meta" | "super" | "cmd" | "command" | "⌘" => {
            ("win", true)
        }
        "enter" | "return" | "回车" | "↵" => ("enter", false),
        "tab" | "制表" | "制表符" => ("tab", false),
        "esc" | "escape" | "退出" => ("esc", false),
        "space" | "spacebar" | "空格" => ("space", false),
        "backspace" | "退格" => ("backspace", false),
        "delete" | "del" | "删除" => ("delete", false),
        "up" | "上" | "向上" | "上箭头" | "↑" | "arrowup" => ("up", false),
        "down" | "下" | "向下" | "下箭头" | "↓" | "arrowdown" => ("down", false),
        "left" | "左" | "向左" | "左箭头" | "←" | "arrowleft" => ("left", false),
        "right" | "右" | "向右" | "右箭头" | "→" | "arrowright" => ("right", false),
        "home" => ("home", false),
        "end" => ("end", false),
        "pageup" | "pgup" | "上一页" | "向上翻页" => ("pageup", false),
        "pagedown" | "pgdn" | "下一页" | "向下翻页" => ("pagedown", false),
        _ => return None,
    };
    Some(mapped)
}

pub fn parse_key_phrase(raw: &str) -> Option<String> {
    let cleaned = strip_quotes(raw)
        .replace('＋', "+")
        .replace("组合键", "")
        .replace("快捷键", "")
        .replace("按键", "");
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        return None;
    }
    let tokens: Vec<String> = if cleaned.contains('+') {
        cleaned
            .split('+')
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect()
    } else {
        cleaned
            .split_whitespace()
            .map(str::to_string)
            .collect()
    };
    if tokens.is_empty() || tokens.len() > 4 {
        return None;
    }
    let mut modifiers: Vec<&'static str> = Vec::new();
    let mut primary: Option<String> = None;
    for token in &tokens {
        if let Some((name, is_modifier)) = key_token(token) {
            if is_modifier {
                if !modifiers.contains(&name) {
                    modifiers.push(name);
                }
                continue;
            }
            if primary.is_some() {
                return None;
            }
            primary = Some(name.to_string());
            continue;
        }
        let lower = token.trim().trim_end_matches('键').to_lowercase();
        if F_KEY.is_match(&lower) {
            if primary.is_some() {
                return None;
            }
            primary = Some(lower);
            continue;
        }
        let mut chars = lower.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if c.is_ascii_alphanumeric() => {
                if primary.is_some() {
                    return None;
                }
                primary = Some(c.to_string());
            }
            _ => return None,
        }
    }
    let order = ["ctrl", "alt", "shift", "win"];
    modifiers.sort_by_key(|m| order.iter().position(|o| o == m).unwrap_or(order.len()));
    match primary {
        Some(key) => {
            let mut parts: Vec<String> = modifiers.iter().map(|m| m.to_string()).collect();
            parts.push(key);
            Some(parts.join("+"))
        }
        None if modifiers.len() == 1 => Some(modifiers[0].to_string()),
        None => None,
    }
}

fn leading_key_phrase(raw: &str) -> Option<String> {
    if let Some(combo) = parse_key_phrase(raw) {
        return Some(combo);
    }
    let cleaned = strip_quotes(raw);
    let tokens: Vec<&str> = cleaned.split_whitespace().collect();
    for n in (1..tokens.len()).rev() {
        if has_ui_word(&tokens[n..].join(" ")) {
            continue;
        }
        if let Some(combo) = parse_key_phrase(&tokens[..n].join(" ")) {
            return Some(combo);
        }
    }
    let ascii: String = cleaned
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | ' '))
        .collect();
    let rest = &cleaned[ascii.len()..];
    let ascii = ascii.trim();
    if !ascii.is_empty() && !rest.is_empty() && !has_ui_word(rest) {
        if let Some(combo) = parse_key_phrase(ascii) {
            return Some(combo);
        }
    }
    if let Some(pos) = cleaned.find('键') {
        if let Some(combo) = parse_key_phrase(&cleaned[..pos + '键'.len_utf8()]) {
            return Some(combo);
        }
    }
    CN_KEY_PREFIXES
        .iter()
        .find(|prefix| cleaned.starts_with(*prefix))
        .and_then(|prefix| parse_key_phrase(prefix))
}

fn names_window_item(text: &str) -> bool {
    let lowered = text.to_lowercase();
    SWITCH_ITEM_WORDS.iter().any(|w| lowered.contains(w))
}

fn window_target(raw: &str) -> String {
    let text = strip_quotes(raw);
    let lowered = text.to_lowercase();
    for suffix in WINDOW_SUFFIXES {
        if lowered.ends_with(suffix) {
            let total = text.chars().count();
            let drop = suffix.chars().count().min(total);
            let keep = clean(&text.chars().take(total - drop).collect::<String>());
            if !keep.is_empty() {
                return keep;
            }
        }
    }
    text
}

fn normalize_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches(TRIM_CHARS);
    if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    }
}

fn has_ui_word(text: &str) -> bool {
    let lowered = text.to_lowercase();
    UI_WORDS.iter().any(|w| lowered.contains(w))
}

fn wait_ms(amount: &str, unit: Option<&str>) -> u64 {
    let value: f64 = amount.parse().unwrap_or(1.0);
    let factor = match unit.map(str::to_lowercase).as_deref() {
        Some("毫秒") | Some("ms") => 1.0,
        Some("分钟") | Some("min") | Some("mins") | Some("minute") | Some("minutes") => 60_000.0,
        _ => 1_000.0,
    };
    ((value * factor).round().max(0.0) as u64).min(MAX_WAIT_MS)
}

fn scroll_action(caps: &regex::Captures) -> StepAction {
    let word = caps
        .get(1)
        .or_else(|| caps.get(2))
        .or_else(|| caps.get(3))
        .map(|m| m.as_str().to_lowercase())
        .unwrap_or_default();
    let (direction, edge) = match word.as_str() {
        "上" | "up" => (ScrollDir::Up, false),
        "左" | "left" => (ScrollDir::Left, false),
        "右" | "right" => (ScrollDir::Right, false),
        "顶部" | "最上面" | "top" => (ScrollDir::Up, true),
        "底部" | "最下面" | "bottom" => (ScrollDir::Down, true),
        _ => (ScrollDir::Down, false),
    };
    let amount = caps
        .get(4)
        .and_then(|m| m.as_str().parse::<i32>().ok())
        .map(|n| n.clamp(1, MAX_SCROLL_AMOUNT))
        .unwrap_or(if edge {
            EDGE_SCROLL_AMOUNT
        } else {
            DEFAULT_SCROLL_AMOUNT
        });
    StepAction::Scroll {
        direction,
        amount,
        target: None,
    }
}

pub fn parse_clause(clause: &str) -> StepAction {
    let text = clean(clause);
    if let Some(c) = WAIT_SECONDS.captures(&text) {
        return StepAction::Wait {
            ms: wait_ms(&c[1], c.get(2).map(|m| m.as_str())),
        };
    }
    if CLOSE_WINDOW.is_match(&text) {
        return StepAction::Key {
            combo: "alt+f4".to_string(),
        };
    }
    if let Some(c) = WAIT_FOR.captures(&text) {
        let target = clean(&c[1]);
        if !target.is_empty() && target.parse::<f64>().is_err() {
            return StepAction::WaitFor {
                target: target_spec(&target),
                timeout_ms: DEFAULT_WAIT_FOR_MS,
            };
        }
    }
    if let Some(c) = DRAG_CN.captures(&text).or_else(|| DRAG_EN.captures(&text)) {
        return StepAction::Drag {
            from: target_spec(&c[1]),
            to: target_spec(&c[2]),
        };
    }
    if let Some(c) = TYPE_IN_CN.captures(&text) {
        return StepAction::Type {
            text: value_text(&c[2]),
            target: Some(target_spec(&c[1])),
        };
    }
    if let Some(c) = FILL_CN.captures(&text) {
        return StepAction::Type {
            text: value_text(&c[1]),
            target: Some(target_spec(&c[2])),
        };
    }
    if let Some(c) = TYPE_TO_CN.captures(&text) {
        return StepAction::Type {
            text: value_text(&c[1]),
            target: Some(target_spec(&c[2])),
        };
    }
    if let Some(c) = TYPE_INTO_EN.captures(&text) {
        return StepAction::Type {
            text: value_text(&c[1]),
            target: Some(target_spec(&c[2])),
        };
    }
    if let Some(c) = TYPE_PLAIN.captures(&text) {
        let value = value_text(&c[1]);
        if !value.is_empty() {
            return StepAction::Type {
                text: value,
                target: None,
            };
        }
    }
    if let Some(c) = KEY.captures(&text) {
        if let Some(combo) = leading_key_phrase(&c[1]) {
            return StepAction::Key { combo };
        }
        return StepAction::Click {
            target: target_spec(&c[1]),
        };
    }
    if let Some(c) = SCROLL.captures(&text) {
        return scroll_action(&c);
    }
    if let Some(combo) = parse_key_phrase(&text) {
        return StepAction::Key { combo };
    }
    if let Some(c) = SWITCH.captures(&text) {
        let rest = clean(&c[1]);
        if !rest.is_empty() {
            if names_window_item(&rest) {
                return StepAction::Click {
                    target: target_spec(&rest),
                };
            }
            return StepAction::SwitchWindow {
                target: window_target(&rest),
            };
        }
    }
    if let Some(c) = DOUBLE.captures(&text) {
        return StepAction::DoubleClick {
            target: target_spec(&c[1]),
        };
    }
    if let Some(c) = RIGHT.captures(&text) {
        return StepAction::RightClick {
            target: target_spec(&c[1]),
        };
    }
    if let Some(c) = OPEN.captures(&text).or_else(|| VISIT.captures(&text)) {
        let rest = clean(&c[1]);
        if let Some(url) = URL.find(&rest) {
            return StepAction::OpenUrl {
                url: normalize_url(url.as_str()),
            };
        }
        if OPEN.is_match(&text) {
            if has_ui_word(&rest) {
                return StepAction::Click {
                    target: target_spec(&rest),
                };
            }
            let app = strip_quotes(&rest);
            if !app.is_empty() {
                return StepAction::Launch { app };
            }
        }
    }
    if let Some(url) = URL.find(&text) {
        if url.start() == 0 && url.end() == text.len() {
            return StepAction::OpenUrl {
                url: normalize_url(url.as_str()),
            };
        }
    }
    if let Some(c) = CLICK.captures(&text) {
        let target = target_spec(&c[1]);
        if !target.text.is_empty() || target.role.is_some() {
            return StepAction::Click { target };
        }
    }
    StepAction::Goal {
        values: quotes(&text),
        text,
    }
}

pub fn parse_task(text: &str, values: &BTreeMap<String, String>) -> TaskPlan {
    let substituted = substitute_values(text, values);
    let normalized = ENGLISH_THEN.replace_all(&substituted, "；").into_owned();
    let mut steps: Vec<TaskStep> = Vec::new();
    for line in normalized.lines() {
        let line = LIST_MARKER.replace(line.trim(), "").trim().to_string();
        if line.is_empty() || HEADING.is_match(&line) {
            continue;
        }
        for clause in split_on(&line, CLAUSE_SEPARATORS, false) {
            for part in split_on(&clause, SOFT_SEPARATORS, true) {
                let part = clean(&part);
                let part = clean(&LEADING_ADVERB.replace(&part, ""));
                if part.chars().count() < 2 || HEADING.is_match(&part) {
                    continue;
                }
                let action = parse_clause(&part);
                steps.push(TaskStep { raw: part, action });
            }
        }
    }
    TaskPlan {
        goal: clip(&substituted, GOAL_LIMIT),
        steps,
    }
}
