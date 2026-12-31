// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::net::IpAddr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, bail, Context};
use futures_util::StreamExt;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Attempt;
use reqwest::Url;

use super::parse;
use crate::tools::web::fetch::{is_private_or_local_host, looks_like_anti_bot_page};

const MAX_PAGE_BYTES: usize = 8 * 1024 * 1024;
const FETCH_TIMEOUT_SECS: u64 = 20;
const CONNECT_TIMEOUT_SECS: u64 = 5;
const MAX_REDIRECTS: usize = 5;
const BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/127.0.0.0 Safari/537.36 Edg/127.0.0.0";

#[derive(Debug, Clone)]
pub struct WebPage {
    pub url: String,
    pub title: String,
    pub text: String,
}

#[derive(Debug)]
struct PublicOnlyResolver;

impl Resolve for PublicOnlyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|error| -> Box<dyn std::error::Error + Send + Sync> { Box::new(error) })?
                .collect::<Vec<_>>();
            if addrs.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::AddrNotAvailable,
                    format!("host `{host}` resolved to no addresses"),
                )) as Box<dyn std::error::Error + Send + Sync>);
            }
            let mut public = Vec::with_capacity(addrs.len());
            for addr in addrs {
                if !is_public_ip(addr.ip()) {
                    return Err(Box::new(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        format!("host `{host}` resolved to non-public address {}", addr.ip()),
                    )) as Box<dyn std::error::Error + Send + Sync>);
                }
                public.push(addr);
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}

fn is_public_ip(ip: IpAddr) -> bool {
    !is_private_or_local_host(&ip.to_string())
}

fn validate_host(host: &str) -> anyhow::Result<()> {
    let bare = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host);
    if is_private_or_local_host(bare) {
        bail!("local or private host `{bare}` is not allowed");
    }
    if bare.parse::<IpAddr>().is_ok() {
        return Ok(());
    }
    crate::tools::web::fetch::validate_resolved_host_is_public(bare)
        .map_err(|error| anyhow!("{error:#}"))
}

fn validate_url(url: &Url) -> anyhow::Result<()> {
    if url.scheme() != "http" && url.scheme() != "https" {
        bail!("only http:// and https:// URLs are allowed");
    }
    if !url.username().is_empty() || url.password().is_some() {
        bail!("URL userinfo is not allowed");
    }
    let host = url
        .host_str()
        .ok_or_else(|| anyhow!("URL must include a host"))?;
    validate_host(host)
}

fn parse_url(raw: &str) -> anyhow::Result<Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("URL cannot be empty");
    }
    let candidate = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let url = Url::parse(&candidate).map_err(|error| anyhow!("invalid URL `{raw}`: {error}"))?;
    validate_url(&url)?;
    Ok(url)
}

fn validate_redirect_url(url: &Url) -> Result<(), std::io::Error> {
    validate_url(url).map_err(|error| {
        std::io::Error::new(std::io::ErrorKind::PermissionDenied, error.to_string())
    })
}

fn http_client() -> anyhow::Result<reqwest::Client> {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client.clone());
    }
    let redirect = reqwest::redirect::Policy::custom(|attempt: Attempt<'_>| {
        if attempt.previous().len() >= MAX_REDIRECTS {
            return attempt.error(std::io::Error::other("too many redirects"));
        }
        if let Err(error) = validate_redirect_url(attempt.url()) {
            return attempt.error(error);
        }
        attempt.follow()
    });
    let builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(FETCH_TIMEOUT_SECS))
        .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
        .redirect(redirect)
        .user_agent(BROWSER_USER_AGENT)
        .dns_resolver(Arc::new(PublicOnlyResolver));
    let builder = match crate::services::try_get_services() {
        Some(services) => services
            .proxy_runtime()
            .apply_to_builder(builder, "knowledge_base.web"),
        None => builder,
    };
    let built = builder
        .build()
        .context("failed to build web fetch client")?;
    let _ = CLIENT.set(built.clone());
    Ok(CLIENT.get().cloned().unwrap_or(built))
}

fn parse_charset_from_content_type(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    let key = "charset=";
    let idx = lower.find(key)?;
    let rest = &value[idx + key.len()..];
    let ended = rest
        .split(|c: char| c == ';' || c.is_whitespace())
        .next()?;
    let trimmed = ended
        .trim_matches(|c: char| c == '"' || c == '\'')
        .trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn parse_charset_from_html_meta(bytes: &[u8]) -> Option<String> {
    let head_len = bytes.len().min(8 * 1024);
    let head = String::from_utf8_lossy(&bytes[..head_len]);
    let lower = head.to_ascii_lowercase();
    let idx = lower.find("charset=")?;
    let rest = &head[idx + "charset=".len()..];
    let ended = rest
        .split(|c: char| {
            c == '"' || c == '\'' || c == ';' || c == '/' || c == '>' || c.is_whitespace()
        })
        .next()
        .unwrap_or("");
    let trimmed = ended.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn decode_bytes(bytes: &[u8], charset_hint: Option<&str>) -> String {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        let (cow, _, _) = encoding.decode(bytes);
        return cow.trim_start_matches('\u{feff}').to_string();
    }
    let charset = charset_hint
        .map(str::to_string)
        .or_else(|| parse_charset_from_html_meta(bytes));
    let trimmed = charset
        .as_deref()
        .map(|value| value.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if trimmed.is_empty() || trimmed == "utf-8" || trimmed == "utf8" {
        return String::from_utf8_lossy(bytes)
            .trim_start_matches('\u{feff}')
            .to_string();
    }
    if let Some(encoding) = encoding_rs::Encoding::for_label(trimmed.as_bytes()) {
        let (cow, _, _) = encoding.decode(bytes);
        return cow.trim_start_matches('\u{feff}').to_string();
    }
    String::from_utf8_lossy(bytes)
        .trim_start_matches('\u{feff}')
        .to_string()
}

fn extract_title(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let Some(start) = lower.find("<title") else {
        return String::new();
    };
    let Some(open_end) = lower[start..].find('>') else {
        return String::new();
    };
    let content_start = start + open_end + 1;
    let Some(close) = lower[content_start..].find("</title") else {
        return String::new();
    };
    let raw = &html[content_start..content_start + close];
    parse::decode_entities(raw)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_head(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let Some(start) = lower.find("<head") else {
        return html.to_string();
    };
    let Some(open_end) = lower[start..].find('>') else {
        return html.to_string();
    };
    let body_start = start + open_end + 1;
    let Some(close) = lower[body_start..].find("</head") else {
        return html.to_string();
    };
    let after = body_start + close;
    let Some(close_end) = lower[after..].find('>') else {
        return html.to_string();
    };
    let end = after + close_end + 1;
    let mut out = String::with_capacity(html.len().saturating_sub(end - start));
    out.push_str(&html[..start]);
    out.push_str(&html[end..]);
    out
}

fn html_to_page(url: &Url, html: &str) -> WebPage {
    let title = extract_title(html);
    let body = parse::html_to_text(&strip_head(html));
    let title = if title.is_empty() {
        fallback_title(url)
    } else {
        title
    };
    WebPage {
        url: url.to_string(),
        title,
        text: body,
    }
}

fn fallback_title(url: &Url) -> String {
    let host = url.host_str().unwrap_or("web");
    let path = url.path().trim_matches('/');
    if path.is_empty() {
        return host.to_string();
    }
    let leaf = path.rsplit('/').next().unwrap_or(path);
    let decoded = urlencoding::decode(leaf)
        .map(|value| value.into_owned())
        .unwrap_or_else(|_| leaf.to_string());
    format!("{host} - {decoded}")
}

fn is_textual_content_type(content_type: &str) -> bool {
    let lower = content_type.to_ascii_lowercase();
    lower.is_empty()
        || lower.starts_with("text/")
        || lower.contains("html")
        || lower.contains("xml")
        || lower.contains("json")
        || lower.contains("markdown")
}

async fn fetch_direct(url: &Url) -> anyhow::Result<WebPage> {
    let client = http_client()?;
    let response = client
        .get(url.clone())
        .header(
            reqwest::header::ACCEPT,
            "text/html,application/xhtml+xml,text/plain;q=0.9,text/markdown;q=0.8,application/json;q=0.6,*/*;q=0.1",
        )
        .send()
        .await
        .with_context(|| format!("failed to fetch {url}"))?;
    let final_url = response.url().clone();
    validate_url(&final_url)?;
    let status = response.status();
    if !status.is_success() {
        bail!("HTTP {}", status.as_u16());
    }
    if let Some(length) = response.content_length() {
        if length > MAX_PAGE_BYTES as u64 {
            bail!("response exceeds {} MiB", MAX_PAGE_BYTES / (1024 * 1024));
        }
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    if !is_textual_content_type(&content_type) {
        let mime = content_type
            .split(';')
            .next()
            .unwrap_or(&content_type)
            .trim()
            .to_string();
        bail!("unsupported content type `{mime}`");
    }
    let charset = parse_charset_from_content_type(&content_type);
    let mut stream = response.bytes_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.context("failed to read response body")?;
        if bytes.len().saturating_add(chunk.len()) > MAX_PAGE_BYTES {
            bail!("response exceeds {} MiB", MAX_PAGE_BYTES / (1024 * 1024));
        }
        bytes.extend_from_slice(&chunk);
    }
    if bytes.is_empty() {
        bail!("empty response");
    }
    let raw = decode_bytes(&bytes, charset.as_deref());
    let looks_html =
        content_type.to_ascii_lowercase().contains("html") || raw.trim_start().starts_with('<');
    let page = if looks_html {
        html_to_page(&final_url, &raw)
    } else {
        WebPage {
            url: final_url.to_string(),
            title: fallback_title(&final_url),
            text: raw.trim().to_string(),
        }
    };
    if page.text.trim().is_empty() {
        bail!("no extractable text was found on this page");
    }
    Ok(page)
}

async fn fetch_via_controller(url: &Url) -> anyhow::Result<WebPage> {
    let controller = crate::tools::web::fetch::fetch_controller()
        .ok_or_else(|| anyhow!("desktop webview fetch is unavailable"))?;
    let page = controller
        .fetch(url.as_str(), Duration::from_secs(FETCH_TIMEOUT_SECS))
        .await
        .context("desktop webview fetch failed")?;
    let final_url = parse_url(&page.url)?;
    let text = page.text.trim().to_string();
    if text.is_empty() {
        bail!("empty page");
    }
    let title = page.title.trim();
    Ok(WebPage {
        url: final_url.to_string(),
        title: if title.is_empty() {
            fallback_title(&final_url)
        } else {
            title.to_string()
        },
        text,
    })
}

fn usable(page: &WebPage) -> bool {
    !page.text.trim().is_empty() && !looks_like_anti_bot_page(&page.text)
}

pub async fn fetch_page(raw_url: &str) -> anyhow::Result<WebPage> {
    let url = parse_url(raw_url)?;
    let direct = fetch_direct(&url).await;
    if let Ok(page) = direct.as_ref() {
        if usable(page) {
            return Ok(page.clone());
        }
    }
    if let Ok(page) = fetch_via_controller(&url).await {
        if usable(&page) {
            return Ok(page);
        }
        bail!("web page is empty or requires human verification");
    }
    match direct {
        Ok(_) => bail!("web page is empty or requires human verification"),
        Err(error) => Err(error),
    }
}
