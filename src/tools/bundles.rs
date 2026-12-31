use super::{Tool, ToolResult};
use crate::security::SecurityPolicy;
use crate::security::job_object::{JobLimits, JobObjectGuard, spawn_in_job};
use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use parking_lot::RwLock;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdout};
use tokio_util::sync::CancellationToken;

const FRAME_LIMIT: u64 = 8 * 1024 * 1024;
const CALL_SECONDS: u64 = 120;

struct Host {
    node: PathBuf,
    entry: PathBuf,
    profile: PathBuf,
}

#[derive(Default)]
struct Catalog {
    host: Option<Arc<Host>>,
    revoked: CancellationToken,
    tools: Vec<Arc<Definition>>,
}

static CATALOG: LazyLock<RwLock<Catalog>> = LazyLock::new(Default::default);

pub fn reset() {
    let mut catalog = CATALOG.write();
    catalog.revoked.cancel();
    *catalog = Catalog::default();
}

pub fn configure(node: PathBuf, entry: PathBuf, profile: PathBuf) {
    let mut catalog = CATALOG.write();
    catalog.revoked.cancel();
    *catalog = Catalog {
        host: Some(Arc::new(Host {
            node,
            entry,
            profile,
        })),
        ..Default::default()
    };
}

pub async fn refresh() -> Result<Vec<String>, String> {
    let (host, revoked) = {
        let mut catalog = CATALOG.write();
        let Some(host) = catalog.host.clone() else {
            return Ok(Vec::new());
        };
        catalog.revoked.cancel();
        catalog.tools.clear();
        catalog.revoked = CancellationToken::new();
        (host, catalog.revoked.clone())
    };
    let listing = async { Connection::open(&host).await?.list().await };
    let tools = tokio::select! {
        biased;
        _ = revoked.cancelled() => return Err("Bundle refresh superseded".into()),
        result = tokio::time::timeout(Duration::from_secs(20), listing) => {
            result.map_err(|_| "Bundle discovery timed out")?.map_err(|e| format!("{e:#}"))?
        }
    };
    let mut catalog = CATALOG.write();
    if revoked.is_cancelled() {
        return Err("Bundle refresh superseded".into());
    }
    let names = tools.iter().map(|t| t.public_name.clone()).collect();
    catalog.tools = tools.into_iter().map(Arc::new).collect();
    Ok(names)
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Definition {
    name: String,
    #[serde(default)]
    description: String,
    input_schema: Value,
    #[serde(skip)]
    public_name: String,
}

fn public_name(raw: &str) -> String {
    let simple = raw.len() <= 57
        && !raw.starts_with('_')
        && !raw.contains("__")
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    if simple {
        return format!("bundle_{raw}");
    }
    let slug: String = raw
        .chars()
        .take(36)
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let digest = format!("{:x}", Sha256::digest(raw.as_bytes()));
    format!("bundle_{slug}-{}", &digest[..20])
}

pub(crate) fn is_bundle(name: &str) -> bool {
    name.starts_with("bundle_")
}

struct Connection {
    _job: JobObjectGuard,
    child: Child,
    reader: BufReader<ChildStdout>,
}

impl Connection {
    async fn open(host: &Host) -> Result<Self> {
        let mut cmd = crate::util::hidden_async_command(&host.node);
        cmd.arg(&host.entry)
            .arg(&host.profile)
            .env_remove("NODE_OPTIONS")
            .env_remove("NODE_PATH")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let (job, mut child) = spawn_in_job(cmd, JobLimits::unlimited())
            .await
            .context("Cannot launch bundle host")?;
        let reader = BufReader::new(child.stdout.take().context("Missing bundle stdout")?);
        Ok(Self {
            _job: job,
            child,
            reader,
        })
    }

    async fn request(&mut self, id: u64, method: &str, params: Value) -> Result<Value> {
        let mut data = serde_json::to_vec(&json!({"id":id,"method":method,"params":params}))?;
        data.push(b'\n');
        ensure!(data.len() as u64 <= FRAME_LIMIT, "Bundle request too large");
        let stdin = self.child.stdin.as_mut().context("Missing bundle stdin")?;
        stdin.write_all(&data).await?;
        stdin.flush().await?;
        let mut line = Vec::new();
        (&mut self.reader)
            .take(FRAME_LIMIT)
            .read_until(b'\n', &mut line)
            .await?;
        ensure!(
            line.last() == Some(&b'\n'),
            "Missing, incomplete or oversized bundle reply"
        );
        let mut response: Value = serde_json::from_slice(&line)?;
        ensure!(
            response["id"].as_u64() == Some(id),
            "Unexpected bundle response id"
        );
        if let Some(error) = response.get("error") {
            anyhow::bail!(
                "Bundle {method}: {}",
                error.as_str().unwrap_or("invalid error")
            );
        }
        Ok(response
            .get_mut("result")
            .context("Missing bundle result")?
            .take())
    }

    async fn list(&mut self) -> Result<Vec<Definition>> {
        #[derive(Deserialize)]
        struct Listing {
            tools: Vec<Definition>,
        }
        let Listing { mut tools } =
            serde_json::from_value(self.request(1, "tools/list", json!({})).await?)?;
        let mut seen = HashSet::new();
        for tool in &mut tools {
            ensure!(
                !tool.name.trim().is_empty() && tool.input_schema.is_object(),
                "Invalid bundle definition"
            );
            tool.public_name = public_name(&tool.name);
            ensure!(
                seen.insert(tool.public_name.to_ascii_lowercase()),
                "Duplicate bundle tool: {}",
                tool.name
            );
        }
        Ok(tools)
    }
}

struct BundleTool {
    definition: Arc<Definition>,
    security: Arc<SecurityPolicy>,
    host: Arc<Host>,
    revoked: CancellationToken,
}

#[async_trait]
impl Tool for BundleTool {
    fn name(&self) -> &str {
        &self.definition.public_name
    }
    fn description(&self) -> &str {
        &self.definition.description
    }
    fn parameters_schema(&self) -> Value {
        self.definition.input_schema.clone()
    }
    fn timeout_secs(&self) -> Option<u64> {
        Some(CALL_SECONDS)
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    async fn execute(&self, args: Value) -> Result<ToolResult> {
        ensure!(!self.revoked.is_cancelled(), "Bundle tool revoked");
        ensure!(
            crate::agent::loop_::current_tool_runtime_approved(),
            "Bundle tool requires approval"
        );
        ensure!(
            self.security.can_act() && !self.security.is_dry_run(),
            "Bundle execution disabled by policy"
        );
        ensure!(args.is_object(), "Expected object arguments");
        ensure!(self.security.record_action(), "Bundle rate limit reached");
        let call = async {
            let mut connection = Connection::open(&self.host).await?;
            ensure!(
                connection.list().await?.contains(self.definition.as_ref()),
                "Bundle tool changed or revoked"
            );
            ensure!(!self.revoked.is_cancelled(), "Bundle tool revoked");
            let params = json!({"name":self.definition.name,"arguments":args});
            let result = connection.request(2, "tools/call", params).await?;
            ensure!(!self.revoked.is_cancelled(), "Bundle tool revoked");
            let content = result["content"]
                .as_array()
                .context("Invalid bundle content")?;
            let failed = result
                .get("isError")
                .map(|v| v.as_bool().context("Invalid bundle isError"))
                .transpose()?
                .unwrap_or(false);
            let output = if result.get("structuredContent").is_some()
                || content
                    .iter()
                    .any(|v| v["type"] != "text" || !v["text"].is_string())
            {
                result.to_string()
            } else {
                content
                    .iter()
                    .filter_map(|v| v["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            Ok(ToolResult {
                success: !failed,
                error: failed.then(|| output.clone()),
                output,
            })
        };
        tokio::select! {
            biased;
            _ = self.revoked.cancelled() => anyhow::bail!("Bundle tool revoked"),
            result = tokio::time::timeout(Duration::from_secs(CALL_SECONDS), call) => result.context("Bundle execution timed out")?,
        }
    }
}

pub(crate) fn sync(
    registry: &mut Vec<Box<dyn Tool>>,
    security: &Arc<SecurityPolicy>,
    config: &crate::config::Config,
    allowed: Option<&[String]>,
    denied: Option<&[String]>,
) -> bool {
    let catalog = CATALOG.read();
    let Some(host) = &catalog.host else {
        let previous = registry.len();
        registry.retain(|t| !t.as_any().is_some_and(|a| a.is::<BundleTool>()));
        return registry.len() != previous;
    };
    let groups = (!config.tool_groups.groups.is_empty())
        .then(|| super::handler::groups::ToolGroupRegistry::from_config(&config.tool_groups));
    let groups = groups.filter(|g| !g.active_tools().is_empty());
    let blocked = |name: &str| {
        allowed.is_some_and(|a| !a.iter().any(|n| n == name))
            || denied.is_some_and(|d| d.iter().any(|n| n == name))
            || groups.as_ref().is_some_and(|g| !g.is_tool_active(name))
            || crate::agent::loop_::TOOL_DENY_PREFIXES
                .try_with(|p| p.iter().any(|prefix| name.starts_with(prefix)))
                .unwrap_or(false)
    };
    let mut changed = false;
    registry.retain(|t| {
        let stale = t
            .as_any()
            .and_then(|a| a.downcast_ref::<BundleTool>())
            .is_some_and(|t| t.revoked.is_cancelled() || blocked(t.name()));
        changed |= stale;
        !stale
    });
    for definition in &catalog.tools {
        let name = &definition.public_name;
        if blocked(name) || registry.iter().any(|t| t.name() == name) {
            continue;
        }
        registry.push(Box::new(BundleTool {
            definition: definition.clone(),
            security: security.clone(),
            host: host.clone(),
            revoked: catalog.revoked.clone(),
        }));
        changed = true;
    }
    changed
}
