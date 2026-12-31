use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Stdio},
    sync::OnceLock,
};
use parking_lot::Mutex;

struct BridgeProcess {
    profile: PathBuf,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

static BRIDGE: OnceLock<Mutex<Option<BridgeProcess>>> = OnceLock::new();

fn lock() -> parking_lot::MutexGuard<'static, Option<BridgeProcess>> {
    BRIDGE.get_or_init(|| Mutex::new(None)).lock()
}

fn spawn(profile: PathBuf) -> Result<BridgeProcess> {
    let home = crate::BUNDLE_HOME.get().context("未找到插件宿主目录")?;
    let entry = home.join("main.mjs");
    if !entry.is_file() {
        anyhow::bail!("插件宿主入口不存在：{}", entry.display());
    }
    let node = std::env::var_os("SEN_BUNDLE_NODE")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(if cfg!(windows) { "node.exe" } else { "node" }));
    let node = if node.is_absolute() && node.is_file() {
        node.to_string_lossy().into_owned()
    } else {
        "node".to_string()
    };
    let mut command = senweavercoding::util::hidden_sync_command(&node);
    command
        .arg(&entry)
        .arg(&profile)
        .env_remove("NODE_OPTIONS")
        .env_remove("NODE_PATH")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().with_context(|| format!("无法启动插件宿主 {node}"))?;
    let stdin = child.stdin.take().context("插件宿主 stdin 不可用")?;
    let stdout = BufReader::new(child.stdout.take().context("插件宿主 stdout 不可用")?);
    Ok(BridgeProcess {
        profile,
        child,
        stdin,
        stdout,
        next_id: 1,
    })
}

fn exchange(process: &mut BridgeProcess, method: &str, params: Value) -> Result<Value> {
    let id = process.next_id;
    process.next_id += 1;
    let mut line = serde_json::to_vec(&json!({ "id": id, "method": method, "params": params }))?;
    line.push(b'\n');
    process.stdin.write_all(&line)?;
    process.stdin.flush()?;
    let mut response = String::new();
    let read = process.stdout.read_line(&mut response)?;
    anyhow::ensure!(read > 0, "插件宿主已退出");
    anyhow::ensure!(response.len() <= 16 * 1024 * 1024, "插件宿主响应过大");
    let value: Value = serde_json::from_str(&response)?;
    anyhow::ensure!(value["id"].as_u64() == Some(id), "插件宿主响应 ID 不匹配");
    if let Some(error) = value.get("error") {
        anyhow::bail!("{}", error.as_str().unwrap_or("插件宿主调用失败"));
    }
    Ok(value.get("result").cloned().unwrap_or(Value::Null))
}

fn run_request(method: String, params: Value) -> Result<Value> {
    let mut guard = lock();
    let profile = match guard.as_ref() {
        Some(process) => process.profile.clone(),
        None => super::profile_dir().map_err(|error| anyhow::anyhow!(error))?,
    };
    if guard.as_ref().is_none_or(|process| process.profile != profile) {
        if let Some(mut previous) = guard.take() {
            let _ = previous.child.kill();
            let _ = previous.child.wait();
        }
        *guard = Some(spawn(profile.clone())?);
    }
    let first = exchange(guard.as_mut().expect("bridge process"), &method, params.clone());
    if first.is_ok() {
        return first;
    }
    if let Some(mut previous) = guard.take() {
        let _ = previous.child.kill();
        let _ = previous.child.wait();
    }
    *guard = Some(spawn(profile)?);
    exchange(guard.as_mut().expect("bridge process"), &method, params)
}

pub fn reset() {
    let mut guard = lock();
    if let Some(mut process) = guard.take() {
        let _ = process.child.kill();
        let _ = process.child.wait();
    }
}

pub async fn routes() -> Result<Value, String> {
    tokio::task::spawn_blocking(|| run_request("http/routes".to_string(), json!({})))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| format!("{error:#}"))
}

pub async fn request(method: String, path: String, body: String) -> Result<Value, String> {
    let method = method.to_ascii_uppercase();
    if !matches!(method.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE") {
        return Err("不支持的插件请求方法".to_string());
    }
    if path.is_empty() || path.len() > 4096 || !path.starts_with('/') || path.contains("..") || path.chars().any(char::is_control) {
        return Err("插件请求路径无效".to_string());
    }
    if body.len() > 2 * 1024 * 1024 {
        return Err("插件请求体超过 2 MiB".to_string());
    }
    tokio::task::spawn_blocking(move || {
        run_request("http/request".to_string(), json!({ "method": method, "path": path, "body": body }))
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| format!("{error:#}"))
}
