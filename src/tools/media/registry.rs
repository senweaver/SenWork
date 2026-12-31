// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaSurface {
    Image,
    Video,
    Audio,
}

impl MediaSurface {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "image" => Some(Self::Image),
            "video" => Some(Self::Video),
            "audio" => Some(Self::Audio),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
        }
    }

    pub fn extension(&self, _audio_kind: Option<&str>) -> &'static str {
        match self {
            Self::Image => "png",
            Self::Video => "mp4",
            Self::Audio => "mp3",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownModel {
    pub id: &'static str,
    pub label: &'static str,
    pub provider: &'static str,
    pub surface: MediaSurface,
    pub image_input: bool,
    pub max_seconds: u32,
}

const fn model(
    id: &'static str,
    label: &'static str,
    provider: &'static str,
    surface: MediaSurface,
    image_input: bool,
    max_seconds: u32,
) -> KnownModel {
    KnownModel {
        id,
        label,
        provider,
        surface,
        image_input,
        max_seconds,
    }
}

pub const KNOWN_MODELS: &[KnownModel] = &[
    model("gpt-image-1", "GPT Image", "openai", MediaSurface::Image, true, 0),
    model("dall-e-3", "DALL-E 3", "openai", MediaSurface::Image, false, 0),
    model("gemini-2.5-flash-image", "Gemini 2.5 Flash Image", "gemini", MediaSurface::Image, true, 0),
    model("wan2.2-t2i-flash", "通义万相 2.2 Flash", "dashscope", MediaSurface::Image, false, 0),
    model("wan2.2-t2i-plus", "通义万相 2.2 Plus", "dashscope", MediaSurface::Image, false, 0),
    model("qwen-image", "通义千问 Qwen-Image", "dashscope", MediaSurface::Image, false, 0),
    model("doubao-seedream-4-0-250828", "豆包 Seedream 4.0", "volcengine", MediaSurface::Image, true, 0),
    model("doubao-seedream-3-0-t2i-250415", "豆包 Seedream 3.0", "volcengine", MediaSurface::Image, false, 0),
    model("doubao-seededit-3-0-i2i-250628", "豆包 SeedEdit 3.0", "volcengine", MediaSurface::Image, true, 0),
    model("kling-v2", "可灵 图像 v2", "kling", MediaSurface::Image, true, 0),
    model("kling-v1-5", "可灵 图像 v1.5", "kling", MediaSurface::Image, true, 0),
    model("image-01", "MiniMax Image-01", "minimax", MediaSurface::Image, true, 0),
    model("cogview-4-250304", "智谱 CogView-4", "zhipu", MediaSurface::Image, false, 0),
    model("cogview-3-flash", "智谱 CogView-3 Flash", "zhipu", MediaSurface::Image, false, 0),
    model("fal-ai/flux/schnell", "FLUX schnell (fal)", "fal", MediaSurface::Image, true, 0),
    model("fal-ai/flux-pro/v1.1-ultra", "FLUX 1.1 Ultra (fal)", "fal", MediaSurface::Image, false, 0),
    model("wan2.2-t2v-plus", "通义万相 2.2 文生视频", "dashscope", MediaSurface::Video, false, 5),
    model("wan2.2-i2v-plus", "通义万相 2.2 图生视频", "dashscope", MediaSurface::Video, true, 5),
    model("wanx2.1-t2v-turbo", "通义万相 2.1 Turbo", "dashscope", MediaSurface::Video, false, 5),
    model("doubao-seedance-1-0-pro-250528", "豆包 Seedance 1.0 Pro", "volcengine", MediaSurface::Video, true, 10),
    model("doubao-seedance-1-0-lite-t2v-250428", "豆包 Seedance 1.0 Lite", "volcengine", MediaSurface::Video, false, 10),
    model("doubao-seedance-1-0-lite-i2v-250428", "豆包 Seedance 1.0 Lite 图生视频", "volcengine", MediaSurface::Video, true, 10),
    model("kling-v2-1-master", "可灵 2.1 大师版", "kling", MediaSurface::Video, true, 10),
    model("kling-v1-6", "可灵 1.6", "kling", MediaSurface::Video, true, 10),
    model("MiniMax-Hailuo-02", "海螺 Hailuo-02", "minimax", MediaSurface::Video, true, 10),
    model("T2V-01-Director", "海螺 T2V-01 Director", "minimax", MediaSurface::Video, false, 6),
    model("cogvideox-3", "智谱 CogVideoX-3", "zhipu", MediaSurface::Video, true, 10),
    model("cogvideox-flash", "智谱 CogVideoX Flash", "zhipu", MediaSurface::Video, true, 10),
    model("fal-ai/veo3", "Veo 3 (fal)", "fal", MediaSurface::Video, false, 8),
    model("fal-ai/bytedance/seedance/v1/pro", "Seedance Pro (fal)", "fal", MediaSurface::Video, false, 10),
    model("gpt-4o-mini-tts", "OpenAI TTS", "openai", MediaSurface::Audio, false, 0),
    model("speech-02-hd", "MiniMax Speech-02 HD", "minimax", MediaSurface::Audio, false, 0),
    model("elevenlabs-tts", "ElevenLabs TTS", "elevenlabs", MediaSurface::Audio, false, 0),
    model("elevenlabs-sfx", "ElevenLabs SFX", "elevenlabs", MediaSurface::Audio, false, 22),
];

pub fn known_models(surface: MediaSurface) -> impl Iterator<Item = &'static KnownModel> {
    KNOWN_MODELS.iter().filter(move |m| m.surface == surface)
}

pub fn known_model(id: &str) -> Option<&'static KnownModel> {
    KNOWN_MODELS
        .iter()
        .find(|m| m.id.eq_ignore_ascii_case(id.trim()))
}

pub fn provider_for_known_model(surface: MediaSurface, id: &str) -> Option<String> {
    let id = id.trim();
    if let Some(found) = known_models(surface).find(|m| m.id.eq_ignore_ascii_case(id)) {
        return Some(found.provider.to_string());
    }
    let lower = id.to_ascii_lowercase();
    let provider = if lower.starts_with("wan") || lower.starts_with("qwen-image") {
        "dashscope"
    } else if lower.starts_with("doubao-") {
        "volcengine"
    } else if lower.starts_with("kling-") {
        "kling"
    } else if lower.starts_with("cogview") || lower.starts_with("cogvideo") {
        "zhipu"
    } else if lower.starts_with("minimax-") || lower == "image-01" || lower.starts_with("t2v-01") || lower.starts_with("i2v-01") || lower.starts_with("speech-0") {
        "minimax"
    } else {
        return None;
    };
    Some(provider.to_string())
}

pub const SUPPORTED_ASPECTS: &[&str] = &["1:1", "16:9", "9:16", "4:3", "3:4"];

pub fn normalize_aspect(raw: &str) -> Option<&'static str> {
    let key = raw.trim().to_ascii_lowercase().replace(['x', '/', '：'], ":");
    match key.as_str() {
        "" | "1:1" | "square" | "auto" => Some("1:1"),
        "16:9" | "landscape" | "wide" | "widescreen" => Some("16:9"),
        "9:16" | "portrait" | "tall" | "vertical" => Some("9:16"),
        "4:3" => Some("4:3"),
        "3:4" => Some("3:4"),
        _ => None,
    }
}

pub fn openai_image_size(model: &str, aspect: &str) -> &'static str {
    let model = model.trim().to_ascii_lowercase();
    if model == "dall-e-2" {
        return "1024x1024";
    }
    if model == "dall-e-3" {
        return match aspect {
            "16:9" | "4:3" => "1792x1024",
            "9:16" | "3:4" => "1024x1792",
            _ => "1024x1024",
        };
    }
    match aspect {
        "16:9" | "4:3" => "1536x1024",
        "9:16" | "3:4" => "1024x1536",
        _ => "1024x1024",
    }
}

pub fn openai_video_size(aspect: &str) -> &'static str {
    match aspect {
        "9:16" | "3:4" => "720x1280",
        _ => "1280x720",
    }
}

pub fn standard_image_pixels(aspect: &str) -> (u32, u32) {
    match aspect {
        "16:9" => (1280, 720),
        "9:16" => (720, 1280),
        "4:3" => (1152, 864),
        "3:4" => (864, 1152),
        _ => (1024, 1024),
    }
}

pub fn provider_size_note(
    family: &str,
    model: &str,
    aspect: &str,
    resolution: Option<&str>,
) -> Option<String> {
    let (w, h) = match family {
        "dashscope" | "dashscope-intl" => super::adapters::providers::dashscope::image_size(model, aspect),
        "volcengine" => super::adapters::providers::volcengine::image_size(model, aspect, resolution),
        "zhipu" | "zai" => super::adapters::providers::zhipu::image_size(aspect),
        "kling" | "minimax" | "minimax-intl" => return Some(format!("aspect {aspect}")),
        _ => return None,
    };
    Some(format!("size {w}x{h}"))
}

pub fn model_type_for(surface: MediaSurface, audio_kind: &str) -> &'static str {
    match surface {
        MediaSurface::Image => "image-generation",
        MediaSurface::Video => "video-generation",
        MediaSurface::Audio if audio_kind == "music" => "music-generation",
        MediaSurface::Audio => "audio-generation",
    }
}

pub fn sniff_media_extension(bytes: &[u8]) -> Option<&'static str> {
    let starts = |sig: &[u8]| bytes.starts_with(sig);
    let at = |offset: usize, sig: &[u8]| bytes.get(offset..offset + sig.len()) == Some(sig);
    if starts(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("png");
    }
    if starts(&[0xFF, 0xD8, 0xFF]) {
        return Some("jpg");
    }
    if starts(b"GIF87a") || starts(b"GIF89a") {
        return Some("gif");
    }
    if starts(b"RIFF") && at(8, b"WEBP") {
        return Some("webp");
    }
    if starts(b"RIFF") && at(8, b"WAVE") {
        return Some("wav");
    }
    if at(4, b"ftyp") {
        if at(8, b"M4A ") || at(8, b"M4B ") {
            return Some("m4a");
        }
        if at(8, b"qt  ") {
            return Some("mov");
        }
        if at(8, b"avif") || at(8, b"avis") {
            return Some("avif");
        }
        return Some("mp4");
    }
    if starts(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some("webm");
    }
    if starts(b"OggS") {
        return Some("ogg");
    }
    if starts(b"fLaC") {
        return Some("flac");
    }
    if starts(b"ID3") || (bytes.len() > 1 && bytes[0] == 0xFF && bytes[1] & 0xE0 == 0xE0) {
        return Some("mp3");
    }
    None
}

pub fn looks_like_text_payload(bytes: &[u8]) -> bool {
    let head: Vec<u8> = bytes
        .iter()
        .copied()
        .skip_while(|b| b.is_ascii_whitespace())
        .take(1)
        .collect();
    matches!(head.first(), Some(b'{') | Some(b'[') | Some(b'<'))
}

pub fn aspect_to_fal_size(aspect: &str) -> &'static str {
    match aspect {
        "16:9" => "landscape_16_9",
        "4:3" => "landscape_4_3",
        "9:16" => "portrait_16_9",
        "3:4" => "portrait_4_3",
        _ => "square_hd",
    }
}

pub fn aspect_to_pixels(aspect: &str, resolution: &str) -> Option<(u32, u32)> {
    let long: u32 = match resolution {
        "2k" => 2048,
        "4k" => 4096,
        _ => return None,
    };
    let (w_ratio, h_ratio): (u32, u32) = match aspect {
        "16:9" => (16, 9),
        "9:16" => (9, 16),
        "4:3" => (4, 3),
        "3:4" => (3, 4),
        _ => (1, 1),
    };
    if w_ratio >= h_ratio {
        Some((long, (long * h_ratio / w_ratio / 8) * 8))
    } else {
        Some(((long * w_ratio / h_ratio / 8) * 8, long))
    }
}

pub fn is_fal_model(model: &str) -> bool {
    model.starts_with("fal-ai/")
}

pub fn is_gemini_image_model(model: &str) -> bool {
    model.trim().to_ascii_lowercase().starts_with("gemini")
}
