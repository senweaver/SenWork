// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

const DEVICE_IDENTITY_FILE: &str = "device_identity.json";
const DEVICE_CODE_LEN: usize = 12;

#[derive(Debug, Default, Serialize, Deserialize)]
struct DeviceIdentityFile {
    #[serde(default)]
    code: String,
}

fn local_machine_name() -> String {
    hostname::get()
        .ok()
        .and_then(|name| name.into_string().ok())
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .or_else(|| {
            std::env::var("COMPUTERNAME")
                .or_else(|_| std::env::var("HOSTNAME"))
                .ok()
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty())
        })
        .unwrap_or_else(|| "SenWork".to_string())
}

fn normalize_device_code(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_uppercase())
        .take(DEVICE_CODE_LEN)
        .collect();
    (cleaned.len() >= 6).then_some(cleaned)
}

fn generate_device_code() -> String {
    let raw = uuid::Uuid::new_v4().simple().to_string().to_ascii_uppercase();
    raw.chars().take(DEVICE_CODE_LEN).collect()
}

fn device_identity_path() -> std::path::PathBuf {
    crate::config::schema::resolved_sen_dir_sync().join(DEVICE_IDENTITY_FILE)
}

fn load_or_create_device_code() -> String {
    let path = device_identity_path();
    if let Ok(raw) = std::fs::read_to_string(&path) {
        if let Ok(file) = serde_json::from_str::<DeviceIdentityFile>(&raw) {
            if let Some(code) = normalize_device_code(&file.code) {
                return code;
            }
        }
    }
    let code = generate_device_code();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(serialized) = serde_json::to_string_pretty(&DeviceIdentityFile { code: code.clone() }) {
        let _ = crate::util::atomic_write(&path, serialized.as_bytes());
    }
    code
}

pub fn local_device_label() -> String {
    static LABEL: OnceLock<String> = OnceLock::new();
    LABEL
        .get_or_init(|| {
            let machine = local_machine_name();
            let code = load_or_create_device_code();
            format!("{machine}-{code}")
        })
        .clone()
}
