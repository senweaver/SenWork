// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::agent::coding_mode::CodingMode;
use crate::services::container::SessionContextBinding;

pub const SESSION_KEY_PREFIX: &str = "gw_";

const KNOWLEDGE_CONTEXT_HITS: usize = 4;
const KNOWLEDGE_CONTEXT_CHARS: usize = 700;
const KNOWLEDGE_QUERY_CHARS: usize = 500;
const KNOWLEDGE_CONTEXT_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_MOUNTED_KNOWLEDGE_BASES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scene {
    Work,
    Code,
    Create,
    Computer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Interaction {
    Agent,
    Plan,
    Ask,
    Quick,
    Expert,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Localized {
    pub en: &'static str,
    pub zh: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickAction {
    pub id: &'static str,
    pub icon: &'static str,
    pub title: Localized,
    pub prompt: Localized,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneDescriptor {
    pub id: Scene,
    pub icon: &'static str,
    pub title: Localized,
    pub tagline: Localized,
    pub available: bool,
    pub coding_modes: bool,
    pub default_interaction: Interaction,
    pub interactions: Vec<Interaction>,
    pub tools: Vec<&'static str>,
    pub quick_actions: Vec<QuickAction>,
}

const fn text(en: &'static str, zh: &'static str) -> Localized {
    Localized { en, zh }
}

const fn action(
    id: &'static str,
    icon: &'static str,
    title: Localized,
    prompt: Localized,
) -> QuickAction {
    QuickAction {
        id,
        icon,
        title,
        prompt,
    }
}

const WORK_ACTIONS: [QuickAction; 6] = [
    action(
        "weekly-report",
        "report",
        text("Weekly report", "写周报"),
        text(
            "Help me write this week's work report. Ask me for the key items first, then deliver a well-structured Word document.",
            "帮我写本周工作周报。先问我本周的重点事项，然后输出一份结构清晰的 Word 文档。",
        ),
    ),
    action(
        "presentation",
        "slides",
        text("Make a presentation", "做演示文稿"),
        text(
            "Create a polished presentation about: ",
            "帮我制作一份精美的演示文稿，主题是：",
        ),
    ),
    action(
        "analyze-sheet",
        "sheet",
        text("Analyze a spreadsheet", "分析表格"),
        text(
            "I will attach an Excel or CSV file. Analyze the data, summarize the key findings and produce a summary workbook.",
            "我会附上一个 Excel 或 CSV 文件，请分析数据、总结关键发现，并生成一份汇总表格。",
        ),
    ),
    action(
        "meeting-minutes",
        "minutes",
        text("Meeting minutes", "整理会议纪要"),
        text(
            "Turn these notes into formal meeting minutes with decisions and action items:\n",
            "把下面的记录整理成正式会议纪要，包含决议和待办事项：\n",
        ),
    ),
    action(
        "draft-email",
        "mail",
        text("Draft an email", "起草邮件"),
        text("Draft a professional email: ", "帮我起草一封正式邮件："),
    ),
    action(
        "research-brief",
        "research",
        text("Research brief", "调研简报"),
        text(
            "Research this topic on the web and write a brief with sources: ",
            "上网调研这个主题，并写一份附带来源的简报：",
        ),
    ),
];

const CODE_ACTIONS: [QuickAction; 6] = [
    action(
        "explain-codebase",
        "explain",
        text("Explain this codebase", "讲解代码库"),
        text(
            "Explain the architecture of this codebase: main modules, data flow and entry points.",
            "讲解这个代码库的架构：主要模块、数据流和入口。",
        ),
    ),
    action(
        "fix-bug",
        "bug",
        text("Fix a bug", "修复问题"),
        text("Find and fix this bug: ", "定位并修复这个问题："),
    ),
    action(
        "new-feature",
        "feature",
        text("Build a feature", "实现新功能"),
        text("Implement this feature: ", "实现这个功能："),
    ),
    action(
        "review-changes",
        "review",
        text("Review my changes", "审查改动"),
        text(
            "Review my uncommitted changes for bugs, security issues and style problems.",
            "审查我未提交的改动，找出缺陷、安全问题和风格问题。",
        ),
    ),
    action(
        "refactor",
        "refactor",
        text("Refactor code", "重构代码"),
        text(
            "Refactor this code for readability and maintainability without changing behavior: ",
            "在不改变行为的前提下重构这段代码，提升可读性和可维护性：",
        ),
    ),
    action(
        "web-page",
        "web",
        text("Build a web page", "做一个网页"),
        text(
            "Build a responsive single-page website for: ",
            "做一个响应式单页网站，内容是：",
        ),
    ),
];

const CREATE_ACTIONS: [QuickAction; 6] = [
    action(
        "image",
        "image",
        text("Generate an image", "生成图片"),
        text("Generate an image: ", "生成一张图片："),
    ),
    action(
        "video",
        "video",
        text("Make a short video", "生成短视频"),
        text(
            "Make a 5-second video clip: ",
            "生成一段 5 秒的视频：",
        ),
    ),
    action(
        "poster",
        "poster",
        text("Design a poster", "设计海报"),
        text(
            "Design a poster with a clear headline and strong visual for: ",
            "设计一张标题醒目、视觉突出的海报，主题是：",
        ),
    ),
    action(
        "voice",
        "voice",
        text("Text to speech", "文字转语音"),
        text(
            "Read this text aloud with a natural voice and save the audio:\n",
            "用自然的声音朗读下面的文字并保存为音频：\n",
        ),
    ),
    action(
        "product-shot",
        "product",
        text("Product photos", "商品图"),
        text(
            "Create e-commerce product photos (white background and lifestyle scene) for: ",
            "为这个商品生成电商主图（白底图和场景图）：",
        ),
    ),
    action(
        "storyboard",
        "storyboard",
        text("Storyboard", "分镜脚本"),
        text(
            "Write a shot-by-shot storyboard and generate key frames for: ",
            "写一份分镜脚本并生成关键帧画面，内容是：",
        ),
    ),
];

const COMPUTER_ACTIONS: [QuickAction; 4] = [
    action(
        "tidy-desktop",
        "folder",
        text("Tidy my files", "整理文件"),
        text(
            "Sort the files in my Downloads folder into sub-folders by type and tell me what you moved.",
            "把我的下载文件夹里的文件按类型分到子文件夹，并告诉我移动了哪些文件。",
        ),
    ),
    action(
        "fill-form",
        "form",
        text("Fill a web form", "填写网页表单"),
        text(
            "Open this page and fill the form with the details I give you: ",
            "打开这个网页，用我提供的信息填写表单：",
        ),
    ),
    action(
        "batch-rename",
        "rename",
        text("Batch rename", "批量重命名"),
        text(
            "Batch rename the files in this folder following this rule: ",
            "按以下规则批量重命名这个文件夹里的文件：",
        ),
    ),
    action(
        "collect-info",
        "collect",
        text("Collect information", "收集网页信息"),
        text(
            "Visit these websites, collect the information I need and save it into a spreadsheet: ",
            "访问这些网站，收集我需要的信息并保存到表格：",
        ),
    ),
];

impl Scene {
    pub const ALL: [Scene; 4] = [Scene::Work, Scene::Code, Scene::Create, Scene::Computer];

    pub fn as_str(self) -> &'static str {
        match self {
            Scene::Work => "work",
            Scene::Code => "code",
            Scene::Create => "create",
            Scene::Computer => "computer",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "work" | "office" => Some(Scene::Work),
            "code" | "coding" | "dev" => Some(Scene::Code),
            "create" | "creative" | "studio" => Some(Scene::Create),
            "computer" | "computer-use" | "desktop" => Some(Scene::Computer),
            _ => None,
        }
    }

    pub fn available(self) -> bool {
        self != Scene::Computer || cfg!(feature = "computer-use")
    }

    pub fn default_interaction(self) -> Interaction {
        Interaction::Agent
    }

    pub fn uses_coding_modes(self) -> bool {
        matches!(self, Scene::Code)
    }

    pub fn interactions(self) -> Vec<Interaction> {
        match self {
            Scene::Code | Scene::Computer => Vec::new(),
            Scene::Work | Scene::Create => Interaction::ALL.to_vec(),
        }
    }

    pub fn tools(self) -> Vec<&'static str> {
        let mut tools: Vec<&'static str> = match self {
            Scene::Work => vec![
                "web_search_tool",
                "web_fetch",
                "knowledge_search",
                "library_search",
                "media_generate",
            ],
            Scene::Code => vec![
                "file_edit",
                "shell",
                "content_search",
                "lsp",
                "code_review",
                "spawn_workers",
            ],
            Scene::Create => vec!["media_generate", "library_search", "web_search_tool"],
            Scene::Computer => vec!["browser", "shell", "file_read"],
        };
        if matches!(self, Scene::Work) && cfg!(feature = "office-docs") {
            tools.splice(
                0..0,
                [
                    "document_convert",
                    "docx_edit",
                    "xlsx_edit",
                    "pptx_edit",
                    "deck_compile",
                    "presentation_create",
                    "pdf_ops",
                ],
            );
        }
        if matches!(self, Scene::Create) && cfg!(feature = "tool-image") {
            tools.push("image_gen");
        }
        tools
    }

    pub fn quick_actions(self) -> Vec<QuickAction> {
        match self {
            Scene::Work => WORK_ACTIONS.to_vec(),
            Scene::Code => CODE_ACTIONS.to_vec(),
            Scene::Create => CREATE_ACTIONS.to_vec(),
            Scene::Computer => COMPUTER_ACTIONS.to_vec(),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Scene::Work => "briefcase",
            Scene::Code => "code",
            Scene::Create => "palette",
            Scene::Computer => "monitor",
        }
    }

    pub fn title(self) -> Localized {
        match self {
            Scene::Work => text("Office", "办公"),
            Scene::Code => text("Coding", "编程"),
            Scene::Create => text("Create", "创作"),
            Scene::Computer => text("Computer", "电脑操控"),
        }
    }

    pub fn tagline(self) -> Localized {
        match self {
            Scene::Work => text(
                "Documents, spreadsheets, slides, research and email — delivered as real files.",
                "文档、表格、演示文稿、调研和邮件，直接交付成品文件。",
            ),
            Scene::Code => text(
                "Plan, write, debug and review code with every coding mode.",
                "规划、编写、调试和审查代码，支持全部编码模式。",
            ),
            Scene::Create => text(
                "Images, video, voice and posters with leading generation models.",
                "调用主流生成模型创作图片、视频、语音和海报。",
            ),
            Scene::Computer => text(
                "Let the assistant operate your desktop and applications.",
                "让助手操作你的桌面和应用程序。",
            ),
        }
    }

    pub fn descriptor(self) -> SceneDescriptor {
        SceneDescriptor {
            id: self,
            icon: self.icon(),
            title: self.title(),
            tagline: self.tagline(),
            available: self.available(),
            coding_modes: self.uses_coding_modes(),
            default_interaction: self.default_interaction(),
            interactions: self.interactions(),
            tools: self.tools(),
            quick_actions: self.quick_actions(),
        }
    }

    pub fn prompt_fragment(self) -> Option<String> {
        match self {
            Scene::Code => None,
            Scene::Work => Some(work_fragment()),
            Scene::Create => Some(
                "\n\n## Scene: Creative studio\n\n\
                 The user is in the creative scene: images, video, voice and music, posters, \
                 illustrations, product photos, storyboards and copywriting.\n\
                 - Generate with `media_generate` (image, video, audio). Use the provider or model \
                 the user names; otherwise use the configured default. Ask about aspect ratio, \
                 duration, style or voice only when it matters and was not given.\n\
                 - Write a rich generation prompt (subject, composition, lighting, style, lens, \
                 mood, text to render) and show the user the final prompt you used.\n\
                 - Generated files are saved in the working folder and appear in the user's library \
                 gallery; report every saved path.\n\
                 - For iterations reuse the previous output as the reference image when the model \
                 supports editing, and keep a consistent character or product across variants.\n\
                 - For copywriting deliver several distinct options, then refine the one the user \
                 picks."
                    .to_string(),
            ),
            Scene::Computer => Some(
                "\n\n## Scene: Computer control\n\n\
                 The user wants you to operate the desktop, files and applications on their behalf.\n\
                 - Prefer the browser, computer-use, shell and file tools; describe each step in one \
                 short line before doing it.\n\
                 - Confirm with the user before irreversible actions: sending messages, payments, \
                 deleting or overwriting data, submitting forms.\n\
                 - Stop and ask when a login, captcha, two-factor prompt or permission dialog \
                 appears.\n\
                 - Finish with a concise summary of what changed and where."
                    .to_string(),
            ),
        }
    }
}

fn work_fragment() -> String {
    let mut out = String::from(
        "\n\n## Scene: Office work\n\n\
         The user is in the office scene: documents, spreadsheets, slides, PDFs, reports, meeting \
         notes, emails, research and data analysis.\n\
         - When the user asks for a document, sheet or deck, deliver a real file and report each \
         saved path; deliverables appear in the user's library automatically.\n",
    );
    if cfg!(feature = "office-docs") {
        out.push_str(
            "- Word: write the content as Markdown and convert it with `document_convert` (format \
             docx, with headings, table of contents, header/footer when useful); change an \
             existing .docx with `docx_edit`.\n\
             - Excel: create or update workbooks with `xlsx_edit` (cells, formulas, sheets, \
             column widths); use the shell or code tools for heavy calculations.\n\
             - PowerPoint: a designed deck with themes and charts goes through `deck_compile`; a \
             quick outline deck through `presentation_create`; change an existing .pptx with \
             `pptx_edit`.\n\
             - PDF: `pdf_ops` merges, splits, extracts and rotates pages.\n",
        );
    }
    out.push_str(
        "- Use `library_search` to find files the user produced or uploaded before, and \
         `knowledge_search` for facts from their knowledge bases (cite passages as [n]).\n\
         - Keep a professional tone and follow the user's language and locale conventions for \
         dates, currency and numbers.\n\
         - When the user asks directly for an image, video, audio clip, poster, illustration or \
         UI/UX visual design, produce a real file with `media_generate` (image/video/audio). Use \
         the provider or model the user names, otherwise the default configured model of that \
         media type; derive aspect ratio and duration from the request and pick sensible defaults \
         (16:9 for video, 1:1 for image) when unspecified. For UI/UX visual work use the image \
         surface, and add a self-contained HTML prototype when an interactive deliverable is \
         needed. If no image-generation or video-generation model is configured, tell the user \
         which provider or model type to configure in Settings → Providers instead of fabricating \
         media or replying with text only. Report every saved file path and show the result.",
    );
    out
}

impl Interaction {
    pub const ALL: [Interaction; 5] = [
        Interaction::Agent,
        Interaction::Plan,
        Interaction::Ask,
        Interaction::Quick,
        Interaction::Expert,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Interaction::Agent => "agent",
            Interaction::Plan => "plan",
            Interaction::Ask => "ask",
            Interaction::Quick => "quick",
            Interaction::Expert => "expert",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "agent" | "execute" => Some(Interaction::Agent),
            "plan" => Some(Interaction::Plan),
            "ask" => Some(Interaction::Ask),
            "quick" | "fast" => Some(Interaction::Quick),
            "expert" => Some(Interaction::Expert),
            _ => None,
        }
    }

    pub fn coding_mode(self) -> CodingMode {
        match self {
            Interaction::Agent | Interaction::Expert => CodingMode::Agent,
            Interaction::Plan => CodingMode::Plan,
            Interaction::Ask => CodingMode::Ask,
            Interaction::Quick => CodingMode::Quick,
        }
    }
}

pub fn session_key(session_id: &str) -> String {
    if session_id.starts_with(SESSION_KEY_PREFIX) {
        session_id.to_string()
    } else {
        format!("{SESSION_KEY_PREFIX}{session_id}")
    }
}

pub fn binding_for(session_id: &str) -> SessionContextBinding {
    crate::services::try_get_services()
        .map(|svc| svc.session_context(&session_key(session_id)))
        .unwrap_or_default()
}

pub fn current_binding() -> SessionContextBinding {
    crate::session::current_session_context()
        .map(|ctx| binding_for(&ctx.session_id))
        .unwrap_or_default()
}

pub fn current_project() -> Option<crate::projects::Project> {
    let ctx = crate::session::current_session_context()?;
    let dir = ctx.workspace_dir.trim();
    if dir.is_empty() {
        return None;
    }
    crate::projects::project_for_path(Path::new(dir))
}

fn push_unique(target: &mut Vec<String>, ids: impl IntoIterator<Item = String>) {
    for id in ids {
        let trimmed = id.trim();
        if !trimmed.is_empty() && !target.iter().any(|existing| existing == trimmed) {
            target.push(trimmed.to_string());
        }
    }
}

pub fn effective_knowledge_bases() -> Vec<String> {
    let binding = current_binding();
    let mut ids: Vec<String> = Vec::new();
    push_unique(&mut ids, binding.knowledge_base_ids.clone());
    if let Some(project) = current_project() {
        push_unique(&mut ids, project.knowledge_base_ids);
    }
    if let Some(expert) = crate::experts::session_expert() {
        push_unique(&mut ids, expert.manifest.knowledge_base_ids);
    }
    let manager = crate::knowledge_base::global();
    ids.retain(|id| manager.meta(id).is_some());
    ids.truncate(MAX_MOUNTED_KNOWLEDGE_BASES);
    ids
}

pub async fn turn_context(user_message: &str) -> String {
    let mentions = crate::experts::mention_context(user_message);
    let knowledge = knowledge_context(user_message).await;
    match (mentions.is_empty(), knowledge.is_empty()) {
        (true, _) => knowledge,
        (false, true) => mentions,
        (false, false) => format!("{mentions}\n\n{knowledge}"),
    }
}

async fn knowledge_context(user_message: &str) -> String {
    let trimmed = user_message.trim();
    if trimmed.chars().count() < 2 {
        return String::new();
    }
    let ids = effective_knowledge_bases();
    if ids.is_empty() {
        return String::new();
    }
    let query: String = trimmed.chars().take(KNOWLEDGE_QUERY_CHARS).collect();
    let search = crate::knowledge_base::global().search(&ids, &query, KNOWLEDGE_CONTEXT_HITS);
    let hits = match tokio::time::timeout(KNOWLEDGE_CONTEXT_TIMEOUT, search).await {
        Ok(hits) => hits,
        Err(_) => {
            tracing::warn!(
                target: "agent.knowledge",
                "knowledge base retrieval timed out; continuing without excerpts"
            );
            return String::new();
        }
    };
    if hits.is_empty() {
        return String::new();
    }
    format!(
        "[KNOWLEDGE BASE EXCERPTS - passages from the user's mounted knowledge bases that may answer \
         the request; cite them as [n] with the document name and call knowledge_search for more]\n{}",
        crate::knowledge_base::format_hits_for_prompt(&hits, KNOWLEDGE_CONTEXT_CHARS, &query)
    )
}

fn knowledge_section(ids: &[String]) -> Option<String> {
    if ids.is_empty() {
        return None;
    }
    let manager = crate::knowledge_base::global();
    let names: Vec<String> = ids
        .iter()
        .filter_map(|id| manager.meta(id).map(|meta| format!("`{}` {}", meta.id, meta.name)))
        .collect();
    if names.is_empty() {
        return None;
    }
    Some(format!(
        "\n\n## Mounted knowledge bases\n\n{}\nSearch them with `knowledge_search` before answering \
         questions they may cover, and cite passages as [n] with the document name.",
        names.join(", ")
    ))
}

pub fn session_prompt_section(workspace_dir: &Path) -> Option<String> {
    let binding = current_binding();
    let mut out = String::new();
    if let Some(fragment) = binding
        .scene
        .as_deref()
        .and_then(Scene::parse)
        .and_then(Scene::prompt_fragment)
    {
        out.push_str(&fragment);
    }
    let project =
        current_project().or_else(|| crate::projects::project_for_path(workspace_dir));
    if let Some(project) = project.as_ref() {
        out.push_str(&crate::projects::prompt_section(project));
    }
    if let Some(expert) = crate::experts::session_expert() {
        out.push_str(&crate::experts::prompt_section(&expert));
    }
    if let Some(section) = knowledge_section(&effective_knowledge_bases()) {
        out.push_str(&section);
    }
    (!out.is_empty()).then_some(out)
}

pub fn normalize_binding(mut binding: SessionContextBinding) -> SessionContextBinding {
    binding.scene = binding
        .scene
        .as_deref()
        .and_then(Scene::parse)
        .map(|scene| scene.as_str().to_string());
    binding.interaction = binding
        .interaction
        .as_deref()
        .and_then(Interaction::parse)
        .map(|interaction| interaction.as_str().to_string());
    binding.expert_id = binding
        .expert_id
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty());
    let manager = crate::knowledge_base::global();
    let mut ids: Vec<String> = Vec::new();
    push_unique(&mut ids, std::mem::take(&mut binding.knowledge_base_ids));
    ids.retain(|id| manager.meta(id).is_some());
    ids.truncate(MAX_MOUNTED_KNOWLEDGE_BASES);
    binding.knowledge_base_ids = ids;
    binding
}

pub fn descriptors() -> Vec<SceneDescriptor> {
    Scene::ALL.iter().map(|scene| scene.descriptor()).collect()
}
