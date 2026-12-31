// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use super::AppState;
use super::workspace_files::{self, FsError};
use axum::{
    Router,
    body::Body,
    extract::{ConnectInfo, Path, Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Json, Response},
    routing::get,
};
use base64::Engine as _;
use hmac::{Hmac, Mac};
use serde_json::json;
use sha2::Sha256;
use std::io::{Read, Seek, SeekFrom};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Component, Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime};

const ROUTE_PREFIX: &str = "/preview/";
const SCOPE_ROOT_ROUTE: &str = "/preview/{grant}/";
const SCOPED_PATH_ROUTE: &str = "/preview/{grant}/{*path}";
const GRANT_CONTEXT: &str = "artifact-preview:v1";
const MAX_GRANT_BYTES: usize = 8 * 1024;
const MAX_DOCUMENT_BYTES: u64 = 64 * 1024 * 1024;
const STREAM_CHUNK_BYTES: u64 = 256 * 1024;
const ENCODING_PRESCAN_BYTES: usize = 4096;
const ROOT_INDEX_LIFETIME: Duration = Duration::from_secs(5);
const INDEX_DOCUMENT: &str = "index.html";
const DOCUMENT_MEDIA_TYPE: &str = "text/html";
const DOCUMENT_CONTENT_TYPE: &str = "text/html; charset=utf-8";
const BRIDGE_SOURCE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/artifact-preview/bridge.js"
));
const MAX_GRANTED_DIRECTORIES: usize = 128;
const PROXY_FORWARDING_HEADERS: [&str; 9] = [
    "forwarded",
    "via",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-proto",
    "x-forwarded-port",
    "x-real-ip",
    "cf-connecting-ip",
    "true-client-ip",
];

static ROOT_INDEX: Mutex<Option<RootIndex>> = Mutex::new(None);
static GRANTED_DIRECTORIES: Mutex<Vec<(String, PathBuf)>> = Mutex::new(Vec::new());

struct PreviewGrant {
    raw_id: String,
    scope: String,
}

enum PreviewFailure {
    Forbidden(&'static str),
    NotFound,
    TooLarge,
    Internal,
}

struct PreviewLookup {
    grant: PreviewGrant,
    segments: Vec<String>,
    directory_requested: bool,
    range: RangeRequest,
    head_only: bool,
}

struct AssetSource {
    path: PathBuf,
    length: u64,
    modified: Option<SystemTime>,
}

struct PreviewAsset {
    source: Arc<AssetSource>,
    media_type: &'static str,
    range: ByteRange,
    first_chunk: Vec<u8>,
}

enum PreviewTarget {
    Redirect,
    Document(String),
    Asset(PreviewAsset),
}

#[derive(Clone, Copy)]
enum RangeRequest {
    Whole,
    From { start: u64, end: Option<u64> },
    Suffix(u64),
}

#[derive(Clone, Copy)]
enum ByteRange {
    Full,
    Partial { start: u64, end: u64 },
    Unsatisfiable,
}

struct ChunkCursor {
    source: Arc<AssetSource>,
    offset: u64,
    remaining: u64,
    buffered: Option<Vec<u8>>,
}

struct RootIndex {
    owner: usize,
    built_at: Instant,
    roots: Vec<(String, PathBuf)>,
}

impl RootIndex {
    fn root(&self, raw_id: &str) -> Option<PathBuf> {
        self.roots
            .iter()
            .find(|(id, _)| id.as_str() == raw_id)
            .map(|(_, root)| root.clone())
    }
}

impl ByteRange {
    fn window(self, length: u64) -> Option<(u64, u64)> {
        match self {
            Self::Full => Some((0, length)),
            Self::Partial { start, end } => Some((start, end - start + 1)),
            Self::Unsatisfiable => None,
        }
    }
}

impl From<FsError> for PreviewFailure {
    fn from(error: FsError) -> Self {
        match error {
            FsError::NotFound | FsError::InvalidName | FsError::RootUnresolved => Self::NotFound,
            FsError::OutsideRoot | FsError::InvalidRoot => {
                Self::Forbidden("path is outside the preview scope")
            }
            FsError::TooLarge(_) => Self::TooLarge,
            FsError::Io(error) => Self::from(error),
        }
    }
}

impl From<std::io::Error> for PreviewFailure {
    fn from(error: std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => Self::NotFound,
            std::io::ErrorKind::PermissionDenied => {
                Self::Forbidden("access to the file was denied")
            }
            _ => {
                tracing::warn!(
                    target: "gateway.preview",
                    error = %error,
                    "artifact preview file access failed"
                );
                Self::Internal
            }
        }
    }
}

fn grant_signature(raw_id: &str, scope: &str) -> Option<String> {
    let key = super::loopback_auth::loopback_token().as_bytes();
    let mut mac = Hmac::<Sha256>::new_from_slice(key).ok()?;
    mac.update(GRANT_CONTEXT.as_bytes());
    mac.update(b"\n");
    mac.update(raw_id.as_bytes());
    mac.update(b"\n");
    mac.update(scope.as_bytes());
    Some(hex::encode(mac.finalize().into_bytes()))
}

pub fn preview_base(raw_id: &str, scope: &str) -> Option<String> {
    let signature = grant_signature(raw_id, scope)?;
    let encoded_scope = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(scope.as_bytes());
    Some(format!("{ROUTE_PREFIX}{raw_id}.{encoded_scope}.{signature}/"))
}

pub(super) fn grant_directory(dir: &FsPath) -> Option<String> {
    let canonical = dir
        .canonicalize()
        .map(crate::util::strip_verbatim_prefix)
        .ok()
        .filter(|path| path.is_dir())?;
    let raw_id = workspace_files::raw_id_for_root(&canonical);
    {
        let mut granted = GRANTED_DIRECTORIES
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        granted.retain(|(id, _)| id != &raw_id);
        granted.push((raw_id.clone(), canonical));
        let overflow = granted.len().saturating_sub(MAX_GRANTED_DIRECTORIES);
        if overflow > 0 {
            granted.drain(..overflow);
        }
    }
    preview_base(&raw_id, "")
}

fn granted_directory(raw_id: &str) -> Option<PathBuf> {
    GRANTED_DIRECTORIES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|(id, _)| id == raw_id)
        .map(|(_, path)| path.clone())
}

pub(super) fn owns_path(path: &str) -> bool {
    path.strip_prefix(ROUTE_PREFIX)
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(grant, _)| !grant.is_empty())
}

fn verify_grant(grant: &str) -> Option<PreviewGrant> {
    if grant.len() > MAX_GRANT_BYTES {
        return None;
    }
    let mut parts = grant.split('.');
    let raw_id = parts.next()?;
    let encoded_scope = parts.next()?;
    let signature = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if raw_id.is_empty() || !raw_id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let scope = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(encoded_scope)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())?;
    let expected = grant_signature(raw_id, &scope)?;
    if !crate::security::pairing::constant_time_eq(&expected, signature) {
        return None;
    }
    Some(PreviewGrant {
        raw_id: raw_id.to_string(),
        scope,
    })
}

fn is_device_name(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let mut chars = stem.chars();
    let family: String = chars.by_ref().take(3).collect();
    matches!(family.as_str(), "COM" | "LPT")
        && matches!(
            (chars.next(), chars.next()),
            (Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'), None)
        )
}

fn is_plain_segment(segment: &str) -> bool {
    if segment.is_empty() || segment == "." || segment == ".." {
        return false;
    }
    if segment
        .chars()
        .any(|c| c.is_control() || c == '/' || c == '\\')
    {
        return false;
    }
    !(cfg!(windows)
        && (segment.contains(':')
            || segment.ends_with(['.', ' '])
            || is_device_name(segment)))
}

pub(super) fn normalize_scope(raw: &str) -> Option<String> {
    let unified = raw.trim().replace('\\', "/");
    if unified.starts_with('/') {
        return None;
    }
    let mut segments: Vec<&str> = Vec::new();
    for segment in unified.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if !is_plain_segment(segment) {
            return None;
        }
        segments.push(segment);
    }
    Some(segments.join("/"))
}

fn request_segments(path: &str) -> Option<Vec<String>> {
    let mut segments = Vec::new();
    for segment in path.split('/') {
        if segment.is_empty() {
            continue;
        }
        if segment.starts_with('.') || !is_plain_segment(segment) {
            return None;
        }
        segments.push(segment.to_string());
    }
    Some(segments)
}

fn insert_shared_headers(headers: &mut HeaderMap) {
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("Accept-Ranges, Content-Range"),
    );
    headers.insert(
        HeaderName::from_static("cross-origin-resource-policy"),
        HeaderValue::from_static("cross-origin"),
    );
}

async fn apply_shared_headers(mut response: Response) -> Response {
    insert_shared_headers(response.headers_mut());
    response
}

fn host_port(text: &str) -> Option<u16> {
    if text.is_empty() || text.len() > 5 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse::<u16>().ok().filter(|port| *port != 0)
}

fn loopback_origin(headers: &HeaderMap) -> Option<String> {
    let host = headers.get(header::HOST)?.to_str().ok()?.trim();
    let (name, port) = match host.rsplit_once(':') {
        Some((name, port)) => (name, Some(host_port(port)?)),
        None => (host, None),
    };
    let name = if name.eq_ignore_ascii_case("localhost") {
        "localhost".to_string()
    } else {
        name.parse::<Ipv4Addr>()
            .ok()
            .filter(|address| address.is_loopback())?
            .to_string()
    };
    Some(match port {
        Some(port) => format!("http://{name}:{port}"),
        None => format!("http://{name}"),
    })
}

fn names_loopback_host(headers: &HeaderMap) -> bool {
    if loopback_origin(headers).is_some() {
        return true;
    }
    headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .and_then(|host| host.trim().strip_prefix('['))
        .and_then(|rest| rest.split_once(']'))
        .is_some_and(|(address, port)| {
            address
                .parse::<Ipv6Addr>()
                .is_ok_and(|address| address.to_canonical().is_loopback())
                && (port.is_empty() || port.strip_prefix(':').and_then(host_port).is_some())
        })
}

fn is_local_client(request: &Request) -> bool {
    let headers = request.headers();
    let peer_is_loopback = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|info| info.0.ip().to_canonical().is_loopback());
    peer_is_loopback
        && names_loopback_host(headers)
        && !PROXY_FORWARDING_HEADERS
            .iter()
            .any(|name| headers.contains_key(*name))
}

async fn admit_local_clients(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    if state.exposed && !is_local_client(&request) {
        tracing::debug!(
            target: "gateway.preview",
            "rejected artifact preview request from a non-local client"
        );
        return failure_response(PreviewFailure::Forbidden(
            "artifact previews are only served to local clients",
        ));
    }
    next.run(request).await
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route(
            SCOPE_ROOT_ROUTE,
            get(serve_scope_root).options(answer_preflight),
        )
        .route(
            SCOPED_PATH_ROUTE,
            get(serve_scoped_path).options(answer_preflight),
        )
        .layer(middleware::from_fn_with_state(
            state.clone(),
            admit_local_clients,
        ))
        .layer(middleware::map_response(apply_shared_headers))
        .with_state(state)
}

fn failure_response(failure: PreviewFailure) -> Response {
    let (status, message) = match failure {
        PreviewFailure::Forbidden(message) => (StatusCode::FORBIDDEN, message),
        PreviewFailure::NotFound => (StatusCode::NOT_FOUND, "Not found"),
        PreviewFailure::TooLarge => (
            StatusCode::PAYLOAD_TOO_LARGE,
            "HTML document is too large to preview",
        ),
        PreviewFailure::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "Preview failed"),
    };
    (status, Json(json!({ "error": message }))).into_response()
}

async fn answer_preflight(headers: HeaderMap) -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    let out = response.headers_mut();
    out.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, HEAD, OPTIONS"),
    );
    let allowed_headers = headers
        .get(header::ACCESS_CONTROL_REQUEST_HEADERS)
        .cloned()
        .unwrap_or_else(|| HeaderValue::from_static("*"));
    out.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, allowed_headers);
    out.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static("600"),
    );
    let private_network = headers
        .get("access-control-request-private-network")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"));
    if private_network {
        out.insert(
            HeaderName::from_static("access-control-allow-private-network"),
            HeaderValue::from_static("true"),
        );
    }
    response
}

async fn serve_scope_root(
    State(state): State<AppState>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    Path(grant): Path<String>,
) -> Response {
    serve(state, method, uri, headers, grant, String::new()).await
}

async fn serve_scoped_path(
    State(state): State<AppState>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    Path((grant, path)): Path<(String, String)>,
) -> Response {
    serve(state, method, uri, headers, grant, path).await
}

async fn serve(
    state: AppState,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    grant: String,
    path: String,
) -> Response {
    let Some(grant) = verify_grant(&grant) else {
        tracing::debug!(
            target: "gateway.preview",
            "rejected artifact preview request with an invalid grant"
        );
        return failure_response(PreviewFailure::Forbidden("invalid preview grant"));
    };
    let Some(segments) = request_segments(&path) else {
        return failure_response(PreviewFailure::Forbidden(
            "hidden or malformed path segments are not served",
        ));
    };
    let head_only = method == Method::HEAD;
    let lookup = PreviewLookup {
        grant,
        segments,
        directory_requested: uri.path().ends_with('/'),
        range: requested_range(&headers),
        head_only,
    };
    let located = tokio::task::spawn_blocking(move || locate(&state, &lookup)).await;
    let target = match located {
        Ok(Ok(target)) => target,
        Ok(Err(failure)) => return failure_response(failure),
        Err(error) => {
            tracing::warn!(
                target: "gateway.preview",
                error = %error,
                "artifact preview lookup task failed"
            );
            return failure_response(PreviewFailure::Internal);
        }
    };
    match target {
        PreviewTarget::Redirect => directory_redirect(&uri),
        PreviewTarget::Document(document) => document_response(document, &headers, head_only),
        PreviewTarget::Asset(asset) => asset_response(asset, &headers, head_only),
    }
}

fn allowed_root(state: &AppState, raw_id: &str) -> Option<PathBuf> {
    if let Some(granted) = granted_directory(raw_id) {
        return Some(granted);
    }
    let owner = Arc::as_ptr(&state.config).addr();
    let mut index = ROOT_INDEX.lock().unwrap_or_else(PoisonError::into_inner);
    let known = index
        .as_ref()
        .filter(|cached| {
            cached.owner == owner && cached.built_at.elapsed() < ROOT_INDEX_LIFETIME
        })
        .and_then(|cached| cached.root(raw_id));
    if known.is_some() {
        return known;
    }
    let rebuilt = RootIndex {
        owner,
        built_at: Instant::now(),
        roots: workspace_files::all_allowed_canonicals_blocking(state)
            .into_iter()
            .map(|root| (workspace_files::raw_id_for_root(&root), root))
            .collect(),
    };
    let found = rebuilt.root(raw_id);
    *index = Some(rebuilt);
    found
}

fn ensure_servable(base: &FsPath, target: &FsPath) -> Result<(), PreviewFailure> {
    let visible = crate::util::path_relative_to(target, base).is_some_and(|relative| {
        relative.components().all(|component| match component {
            Component::Normal(name) => !name.to_string_lossy().starts_with('.'),
            _ => false,
        })
    });
    if visible {
        Ok(())
    } else {
        Err(PreviewFailure::Forbidden("hidden paths are not served"))
    }
}

fn locate(state: &AppState, lookup: &PreviewLookup) -> Result<PreviewTarget, PreviewFailure> {
    let root = allowed_root(state, &lookup.grant.raw_id)
        .ok_or(PreviewFailure::Forbidden("unknown preview grant"))?;
    let base = workspace_files::resolve_within(&root, &lookup.grant.scope, true)?;
    let relative = lookup.segments.join("/");
    let mut target = if relative.is_empty() {
        base.clone()
    } else {
        workspace_files::resolve_within(&base, &relative, true)?
    };
    ensure_servable(&base, &target)?;
    if std::fs::metadata(&target)?.is_dir() {
        let index = if relative.is_empty() {
            INDEX_DOCUMENT.to_string()
        } else {
            format!("{relative}/{INDEX_DOCUMENT}")
        };
        target = workspace_files::resolve_within(&base, &index, true)?;
        ensure_servable(&base, &target)?;
        if !std::fs::metadata(&target)?.is_file() {
            return Err(PreviewFailure::NotFound);
        }
        if !lookup.directory_requested {
            return Ok(PreviewTarget::Redirect);
        }
    } else if lookup.directory_requested {
        return Err(PreviewFailure::NotFound);
    }
    let media_type = media_type_for(&target);
    let mut file = std::fs::File::open(&target)?;
    let opened = file.metadata()?;
    if !opened.is_file() {
        return Err(PreviewFailure::NotFound);
    }
    let length = opened.len();
    if media_type == DOCUMENT_MEDIA_TYPE {
        return read_document(file, length).map(PreviewTarget::Document);
    }
    let range = resolve_range(lookup.range, length);
    let first_chunk = match range.window(length) {
        Some((start, body_length)) if !lookup.head_only && body_length > 0 => {
            read_span(&mut file, start, body_length.min(STREAM_CHUNK_BYTES))?
        }
        _ => Vec::new(),
    };
    Ok(PreviewTarget::Asset(PreviewAsset {
        source: Arc::new(AssetSource {
            path: target,
            length,
            modified: opened.modified().ok(),
        }),
        media_type,
        range,
        first_chunk,
    }))
}

fn read_document(file: std::fs::File, length: u64) -> Result<String, PreviewFailure> {
    if length > MAX_DOCUMENT_BYTES {
        return Err(PreviewFailure::TooLarge);
    }
    let mut bytes = Vec::with_capacity(usize::try_from(length).unwrap_or(0));
    file.take(MAX_DOCUMENT_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_DOCUMENT_BYTES {
        return Err(PreviewFailure::TooLarge);
    }
    Ok(inject_bridge(&decode_document(bytes)))
}

fn read_span(file: &mut std::fs::File, start: u64, wanted: u64) -> std::io::Result<Vec<u8>> {
    if start > 0 {
        file.seek(SeekFrom::Start(start))?;
    }
    let mut chunk = Vec::with_capacity(usize::try_from(wanted).unwrap_or(0));
    file.take(wanted).read_to_end(&mut chunk)?;
    if chunk.len() as u64 != wanted {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "file ended before the announced length",
        ));
    }
    Ok(chunk)
}

fn read_chunk(source: &AssetSource, start: u64, wanted: u64) -> std::io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(&source.path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file()
        || metadata.len() != source.length
        || metadata.modified().ok() != source.modified
    {
        return Err(std::io::Error::other(
            "file changed while it was being served",
        ));
    }
    read_span(&mut file, start, wanted)
}

fn chunked_body(cursor: ChunkCursor) -> Body {
    Body::from_stream(futures_util::stream::unfold(
        cursor,
        |mut cursor| async move {
            if let Some(chunk) = cursor.buffered.take() {
                return Some((Ok(chunk), cursor));
            }
            if cursor.remaining == 0 {
                return None;
            }
            let wanted = cursor.remaining.min(STREAM_CHUNK_BYTES);
            let source = Arc::clone(&cursor.source);
            let offset = cursor.offset;
            let read = tokio::task::spawn_blocking(move || read_chunk(&source, offset, wanted))
                .await
                .unwrap_or_else(|error| Err(std::io::Error::other(error)));
            match read {
                Ok(chunk) => {
                    cursor.offset += wanted;
                    cursor.remaining -= wanted;
                    Some((Ok(chunk), cursor))
                }
                Err(error) => {
                    cursor.remaining = 0;
                    Some((Err(error), cursor))
                }
            }
        },
    ))
}

fn directory_redirect(uri: &Uri) -> Response {
    let last = uri.path().rsplit('/').next().unwrap_or_default();
    let mut location = format!("./{last}/");
    if let Some(query) = uri.query() {
        location.push('?');
        location.push_str(query);
    }
    let Ok(location) = HeaderValue::from_str(&location) else {
        return failure_response(PreviewFailure::NotFound);
    };
    let mut response = StatusCode::FOUND.into_response();
    response.headers_mut().insert(header::LOCATION, location);
    response
}

fn document_response(document: String, headers: &HeaderMap, head_only: bool) -> Response {
    let Some(policy) = document_policy(headers) else {
        return failure_response(PreviewFailure::Internal);
    };
    let length = document.len();
    let body = if head_only {
        Body::empty()
    } else {
        Body::from(document)
    };
    let mut response = Response::new(body);
    let out = response.headers_mut();
    out.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(DOCUMENT_CONTENT_TYPE),
    );
    out.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    out.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    out.insert(header::CONTENT_SECURITY_POLICY, policy);
    response
}

fn asset_response(asset: PreviewAsset, headers: &HeaderMap, head_only: bool) -> Response {
    let PreviewAsset {
        source,
        media_type,
        range,
        first_chunk,
    } = asset;
    let policy = if is_scriptable_document(media_type) {
        let Some(policy) = document_policy(headers) else {
            return failure_response(PreviewFailure::Internal);
        };
        Some(policy)
    } else {
        None
    };
    let length = source.length;
    let Some((start, body_length)) = range.window(length) else {
        let mut response = (
            StatusCode::RANGE_NOT_SATISFIABLE,
            Json(json!({ "error": "Requested range is not satisfiable" })),
        )
            .into_response();
        let out = response.headers_mut();
        out.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        if let Ok(value) = HeaderValue::from_str(&format!("bytes */{length}")) {
            out.insert(header::CONTENT_RANGE, value);
        }
        return response;
    };
    let partial = matches!(range, ByteRange::Partial { .. });
    let buffered = first_chunk.len() as u64;
    let body = if head_only || body_length == 0 {
        Body::empty()
    } else if buffered >= body_length {
        Body::from(first_chunk)
    } else {
        chunked_body(ChunkCursor {
            source,
            offset: start + buffered,
            remaining: body_length - buffered,
            buffered: Some(first_chunk),
        })
    };
    let mut response = Response::new(body);
    if partial {
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
    }
    let out = response.headers_mut();
    out.insert(header::CONTENT_TYPE, content_type_header(media_type));
    out.insert(header::CONTENT_LENGTH, HeaderValue::from(body_length));
    out.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if partial {
        let end = start + body_length - 1;
        if let Ok(value) = HeaderValue::from_str(&format!("bytes {start}-{end}/{length}")) {
            out.insert(header::CONTENT_RANGE, value);
        }
    }
    if let Some(policy) = policy {
        out.insert(header::CONTENT_SECURITY_POLICY, policy);
    }
    response
}

fn parse_position(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(text.bytes().fold(0u64, |value, digit| {
        value
            .saturating_mul(10)
            .saturating_add(u64::from(digit - b'0'))
    }))
}

fn requested_range(headers: &HeaderMap) -> RangeRequest {
    if headers.contains_key(header::IF_RANGE) {
        return RangeRequest::Whole;
    }
    let mut values = headers.get_all(header::RANGE).iter();
    let Some(value) = values.next() else {
        return RangeRequest::Whole;
    };
    if values.next().is_some() {
        return RangeRequest::Whole;
    }
    let Some((unit, spec)) = value.to_str().ok().and_then(|value| value.split_once('=')) else {
        return RangeRequest::Whole;
    };
    if !unit.trim().eq_ignore_ascii_case("bytes") {
        return RangeRequest::Whole;
    }
    let Some((first, last)) = spec.split_once('-') else {
        return RangeRequest::Whole;
    };
    let (first, last) = (first.trim(), last.trim());
    if first.is_empty() {
        return parse_position(last).map_or(RangeRequest::Whole, RangeRequest::Suffix);
    }
    let Some(start) = parse_position(first) else {
        return RangeRequest::Whole;
    };
    if last.is_empty() {
        return RangeRequest::From { start, end: None };
    }
    match parse_position(last) {
        Some(end) if end >= start => RangeRequest::From {
            start,
            end: Some(end),
        },
        _ => RangeRequest::Whole,
    }
}

fn resolve_range(request: RangeRequest, length: u64) -> ByteRange {
    if length == 0 {
        return ByteRange::Full;
    }
    match request {
        RangeRequest::Whole => ByteRange::Full,
        RangeRequest::Suffix(0) => ByteRange::Unsatisfiable,
        RangeRequest::Suffix(suffix) => ByteRange::Partial {
            start: length.saturating_sub(suffix),
            end: length - 1,
        },
        RangeRequest::From { start, .. } if start >= length => ByteRange::Unsatisfiable,
        RangeRequest::From { start, end } => ByteRange::Partial {
            start,
            end: end.map_or(length - 1, |end| end.min(length - 1)),
        },
    }
}

fn declared_encoding(bytes: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    let head = &bytes[..bytes.len().min(ENCODING_PRESCAN_BYTES)];
    let label_start = head
        .windows(7)
        .position(|window| window.eq_ignore_ascii_case(b"charset"))?
        + 7;
    let rest = head[label_start..]
        .trim_ascii_start()
        .strip_prefix(b"=")?
        .trim_ascii_start();
    let rest = rest
        .strip_prefix(b"\"")
        .or_else(|| rest.strip_prefix(b"'"))
        .unwrap_or(rest);
    let end = rest
        .iter()
        .position(|byte| {
            !(byte.is_ascii_alphanumeric() || matches!(*byte, b'-' | b'_' | b':' | b'.'))
        })
        .unwrap_or(rest.len());
    encoding_rs::Encoding::for_label(&rest[..end])
        .filter(|encoding| *encoding != encoding_rs::UTF_8 && encoding.is_ascii_compatible())
}

fn decode_document(bytes: Vec<u8>) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return encoding_rs::UTF_16LE
            .decode_without_bom_handling(rest)
            .0
            .into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return encoding_rs::UTF_16BE
            .decode_without_bom_handling(rest)
            .0
            .into_owned();
    }
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => {
            let bytes = error.as_bytes();
            match declared_encoding(bytes) {
                Some(encoding) => encoding
                    .decode_without_bom_handling(bytes)
                    .0
                    .into_owned(),
                None => String::from_utf8_lossy(bytes).into_owned(),
            }
        }
    }
}

fn push_inline_script(out: &mut String, source: &str) {
    let bytes = source.as_bytes();
    let mut copied = 0;
    for index in 0..bytes.len() {
        let tail = &bytes[index..];
        let closes_element =
            tail.len() >= 8 && tail.starts_with(b"</") && tail[2..8].eq_ignore_ascii_case(b"script");
        if closes_element || tail.starts_with(b"<!--") {
            out.push_str(&source[copied..=index]);
            out.push('\\');
            copied = index + 1;
        }
    }
    out.push_str(&source[copied..]);
}

fn bridge_snippet() -> &'static str {
    static SNIPPET: OnceLock<String> = OnceLock::new();
    SNIPPET.get_or_init(|| {
        let mut snippet = String::with_capacity(BRIDGE_SOURCE.len() + 32);
        snippet.push_str("<script>");
        push_inline_script(&mut snippet, BRIDGE_SOURCE);
        snippet.push_str("</script>");
        snippet
    })
}

fn is_markup_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0C)
}

fn comment_end(bytes: &[u8], start: usize) -> Option<usize> {
    let body = start + 4;
    let rest = bytes.get(body..)?;
    if rest.starts_with(b">") {
        return Some(body + 1);
    }
    if rest.starts_with(b"->") {
        return Some(body + 2);
    }
    (body..bytes.len()).find_map(|index| {
        let tail = &bytes[index..];
        if tail.starts_with(b"-->") {
            Some(index + 3)
        } else if tail.starts_with(b"--!>") {
            Some(index + 4)
        } else {
            None
        }
    })
}

fn skip_prolog(bytes: &[u8], from: usize) -> (usize, Option<usize>) {
    let mut cursor = from;
    let mut doctype_end = None;
    loop {
        while bytes
            .get(cursor)
            .is_some_and(|byte| is_markup_space(*byte))
        {
            cursor += 1;
        }
        let rest = &bytes[cursor..];
        if rest.starts_with(b"<!--") {
            let Some(end) = comment_end(bytes, cursor) else {
                break;
            };
            cursor = end;
        } else if rest.starts_with(b"<!") || rest.starts_with(b"<?") {
            let Some(close) = rest.iter().position(|byte| *byte == b'>') else {
                break;
            };
            let end = cursor + close + 1;
            if rest.len() >= 9 && rest[2..9].eq_ignore_ascii_case(b"doctype") {
                doctype_end = Some(end);
            }
            cursor = end;
        } else {
            break;
        }
    }
    (cursor, doctype_end)
}

fn opening_tag_end(bytes: &[u8], at: usize, name: &[u8]) -> Option<usize> {
    let rest = bytes.get(at..)?;
    let after_name = 1 + name.len();
    if rest.len() <= after_name
        || rest[0] != b'<'
        || !rest[1..after_name].eq_ignore_ascii_case(name)
    {
        return None;
    }
    let boundary = rest[after_name];
    if !(is_markup_space(boundary) || boundary == b'/' || boundary == b'>') {
        return None;
    }
    let mut quote: Option<u8> = None;
    for (offset, byte) in rest.iter().enumerate().skip(after_name) {
        match quote {
            Some(open) => {
                if *byte == open {
                    quote = None;
                }
            }
            None => match *byte {
                b'"' | b'\'' => quote = Some(*byte),
                b'>' => return Some(at + offset + 1),
                _ => {}
            },
        }
    }
    None
}

fn injection_offset(document: &str) -> usize {
    let bytes = document.as_bytes();
    let (mut cursor, doctype_end) = skip_prolog(bytes, 0);
    let mut fallback = doctype_end.unwrap_or(0);
    if let Some(end) = opening_tag_end(bytes, cursor, b"html") {
        fallback = end;
        cursor = skip_prolog(bytes, end).0;
    }
    opening_tag_end(bytes, cursor, b"head").unwrap_or(fallback)
}

fn inject_bridge(document: &str) -> String {
    let offset = injection_offset(document);
    let snippet = bridge_snippet();
    let mut out = String::with_capacity(document.len() + snippet.len());
    out.push_str(&document[..offset]);
    out.push_str(snippet);
    out.push_str(&document[offset..]);
    out
}

fn document_policy(headers: &HeaderMap) -> Option<HeaderValue> {
    let own = match loopback_origin(headers) {
        Some(origin) => format!("'self' {origin}"),
        None => "'self'".to_string(),
    };
    let policy = format!(
        "default-src 'none'; \
         script-src {own} 'unsafe-inline' 'unsafe-eval' https: blob:; \
         style-src {own} 'unsafe-inline' https:; \
         img-src {own} data: blob: https:; \
         font-src {own} data: https:; \
         media-src {own} data: blob: https:; \
         connect-src {own}; \
         worker-src {own} blob:; \
         frame-src {own}; \
         form-action 'none'; \
         base-uri {own}"
    );
    HeaderValue::from_str(&policy).ok()
}

fn media_type_for(path: &FsPath) -> &'static str {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match extension.as_str() {
        "xhtml" | "xht" => "application/xhtml+xml",
        "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "wasm" => "application/wasm",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "eot" => "application/vnd.ms-fontobject",
        "vtt" => "text/vtt",
        "apng" => "image/apng",
        "jxl" => "image/jxl",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "cur" => "image/x-icon",
        "weba" => "audio/webm",
        "m3u8" => "application/vnd.apple.mpegurl",
        "mpd" => "application/dash+xml",
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        _ => workspace_files::mime_from_extension(path),
    }
}

fn is_scriptable_document(media_type: &str) -> bool {
    matches!(
        media_type,
        "image/svg+xml" | "text/xml" | "application/xml" | "application/xhtml+xml"
    )
}

fn content_type_header(media_type: &'static str) -> HeaderValue {
    let textual = (media_type.starts_with("text/") && media_type != "text/xml")
        || matches!(media_type, "application/json" | "application/manifest+json");
    if textual {
        return HeaderValue::from_str(&format!("{media_type}; charset=utf-8"))
            .unwrap_or_else(|_| HeaderValue::from_static(media_type));
    }
    HeaderValue::from_static(media_type)
}
