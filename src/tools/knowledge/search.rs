// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use async_trait::async_trait;
use serde_json::{json, Value};

use super::super::traits::{Tool, ToolResult};

const DEFAULT_LIMIT: usize = 6;
const EXCERPT_CHARS: usize = 900;

pub struct KnowledgeSearchTool;

impl KnowledgeSearchTool {
    pub fn new() -> Self {
        Self
    }
}

impl Default for KnowledgeSearchTool {
    fn default() -> Self {
        Self::new()
    }
}

fn failure(message: impl Into<String>) -> ToolResult {
    ToolResult {
        success: false,
        output: String::new(),
        error: Some(message.into()),
    }
}

#[async_trait]
impl Tool for KnowledgeSearchTool {
    fn name(&self) -> &str {
        "knowledge_search"
    }

    fn effect(&self) -> crate::tools::ToolEffect {
        crate::tools::ToolEffect::ReadOnly
    }

    fn description(&self) -> &str {
        "Search the user's knowledge bases (documents they uploaded: PDF, Word, PowerPoint, Excel, \
         Markdown, web pages…) with hybrid keyword + semantic retrieval and return the most relevant \
         passages with numbered citations. Without `knowledge_base_ids` it searches the knowledge \
         bases mounted on this conversation (or its project / expert); when none are mounted it \
         searches every knowledge base. Quote facts from the passages and cite them as [n] with the \
         document name. Use `list=true` to see the available knowledge bases."
    }

    fn parameters_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "What to look for — a question or key phrases in the user's language."
                },
                "knowledge_base_ids": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Optional knowledge base ids to search; defaults to the mounted ones."
                },
                "limit": {
                    "type": "integer",
                    "description": "Number of passages to return (1-20, default 6)."
                },
                "list": {
                    "type": "boolean",
                    "description": "Return the list of knowledge bases instead of searching."
                }
            }
        })
    }

    async fn execute(&self, args: Value) -> anyhow::Result<ToolResult> {
        let manager = crate::knowledge_base::global();
        if args.get("list").and_then(Value::as_bool) == Some(true) {
            let bases = tokio::task::spawn_blocking(move || crate::knowledge_base::global().list())
                .await
                .unwrap_or_default();
            if bases.is_empty() {
                return Ok(ToolResult {
                    success: true,
                    output: "The user has no knowledge bases yet.".to_string(),
                    error: None,
                });
            }
            let mounted = crate::agent::scene::effective_knowledge_bases();
            let lines: Vec<String> = bases
                .iter()
                .map(|kb| {
                    format!(
                        "- `{}` {}{} — {} documents, {} passages{}",
                        kb.meta.id,
                        kb.meta.name,
                        if mounted.contains(&kb.meta.id) { " (mounted)" } else { "" },
                        kb.stats.document_count,
                        kb.stats.chunk_count,
                        if kb.meta.description.is_empty() {
                            String::new()
                        } else {
                            format!(" · {}", kb.meta.description)
                        }
                    )
                })
                .collect();
            return Ok(ToolResult {
                success: true,
                output: format!("Knowledge bases:\n{}", lines.join("\n")),
                error: None,
            });
        }
        let Some(query) = args
            .get("query")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|q| !q.is_empty())
        else {
            return Ok(failure("Missing required parameter: 'query'"));
        };
        let requested: Vec<String> = args
            .get("knowledge_base_ids")
            .and_then(Value::as_array)
            .map(|ids| {
                ids.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let targets = if requested.is_empty() {
            crate::agent::scene::effective_knowledge_bases()
        } else {
            requested
        };
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .map(|n| n as usize)
            .unwrap_or(DEFAULT_LIMIT)
            .clamp(1, 20);
        let hits = manager.search(&targets, query, limit).await;
        if hits.is_empty() {
            let scope = if targets.is_empty() {
                "any knowledge base".to_string()
            } else {
                format!("knowledge bases {}", targets.join(", "))
            };
            return Ok(ToolResult {
                success: true,
                output: format!(
                    "No passages in {scope} matched `{query}`. Try other keywords or synonyms, or tell the user the knowledge base does not cover it."
                ),
                error: None,
            });
        }
        let body = crate::knowledge_base::format_hits_for_prompt(&hits, EXCERPT_CHARS, query);
        Ok(ToolResult {
            success: true,
            output: format!(
                "{} passages for `{query}` (cite as [n] with the document name):\n\n{body}",
                hits.len()
            ),
            error: None,
        })
    }
}
