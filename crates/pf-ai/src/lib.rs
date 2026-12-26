#![forbid(unsafe_code)]

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use pf_core::{Frame, Role, RoleId, Theme, Variant};
use pf_render::{decode_image_bytes, fit_within, rasterize_svg_at};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

const DEFAULT_BASE_URL: &str = "https://api.openai.com/v1";
const DEFAULT_MODEL: &str = "gpt-4o-mini";
const MAX_REFERENCE_DIMENSION: u32 = 1024;
const MAX_SVG_BYTES: usize = 24_000;
const MAX_AI_FRAMES: usize = 12;
const GENERATION_TIMEOUT_SECS: u64 = 180;
const TEST_TIMEOUT_SECS: u64 = 30;

const SYSTEM_PROMPT: &str = r##"You are PointerForge's cursor designer. Create a bold, playful, anime-inspired original mouse cursor theme as SVG artwork. Think of each cursor as a tiny chibi illustration, not a generic system arrow.

Return ONLY a JSON object (no markdown, no prose) with this exact shape:
{
  "name": "Short theme name",
  "description": "One sentence describing the theme",
  "roles": {
    "arrow": {"svg": "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"32\" height=\"32\" viewBox=\"0 0 32 32\">...</svg>", "hotspot": [3, 2]},
    "text": {"svg": "<svg ...>...</svg>", "hotspot": [16, 16]},
    "link": {"svg": "<svg ...>...</svg>", "hotspot": [13, 5]},
    "busy": {"frames": ["<svg ...>...</svg>", "<svg ...>...</svg>", "<svg ...>...</svg>", "<svg ...>...</svg>"], "delay_ms": 100, "hotspot": [16, 16]},
    "precision": {"svg": "<svg ...>...</svg>", "hotspot": [16, 16]},
    "unavailable": {"svg": "<svg ...>...</svg>", "hotspot": [16, 16]}
  }
}

Design rules:
- Every SVG must be self-contained, 32x32 viewBox, with no external images, fonts, scripts, filters, or CSS animations.
- Use the full 32x32 canvas. Make the main silhouette large (roughly 75-95% of the canvas) and readable at 32px on both light and dark backgrounds.
- ARROW GEOMETRY: start from this clean classic arrow silhouette and keep its straight edges, sharp tip, and proportions clean (you may scale or translate it, but do not warp it or make it wobbly):
  M3 2 L3 25 L9.5 19.5 L14 29 L18 27 L13.5 18 L22 18 Z
  The pointer tip must stay near (3,2). Do not replace the arrow with an abstract or distorted shape.
- ANIME CHARACTER: place a cute chibi/anime character (the uploaded reference character if provided) directly ON TOP of the arrow, with its head above the arrow's top edge and its paws/hands resting on the arrow, like a mascot riding the pointer. Do not place the character only in a corner or beside the arrow. Give it big sparkling eyes with highlights, blush, a small mouth, ears/hair/accessories, and a tail/ribbon that can curl around the arrow. The character should be large and clearly visible, not a tiny smiley dot.
- If reference images contain a character, mascot, or object, recreate a simplified chibi version and make it the star of the cursor design.
- Give every role its own personality: the text cursor can be an I-beam with the character holding or peeking over it; the link cursor can be a character paw, glove, or hand; the busy cursor is a 4-frame loop of the character spinning, bouncing, or waving; precision is a themed crosshair with the character; unavailable is a themed "no" sign with a character expression.
- Use bold shapes, thick clean outlines, vibrant colors, soft shading, and strong contrast. Avoid thin lines, tiny details, generic flat arrows, and wobbly geometry.
- Keep the theme cohesive: same palette, outline weight, and character across all roles.
- Do not include unrelated third-party logos or copyrighted characters; focus on the user's reference and description.
- Output valid JSON only."##;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiConfig {
    #[serde(default = "default_base_url")]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_model")]
    pub model: String,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            base_url: default_base_url(),
            api_key: String::new(),
            model: default_model(),
        }
    }
}

fn default_base_url() -> String {
    DEFAULT_BASE_URL.to_string()
}

fn default_model() -> String {
    DEFAULT_MODEL.to_string()
}

impl AiConfig {
    pub fn is_configured(&self) -> bool {
        !self.base_url.trim().is_empty()
            && !self.api_key.trim().is_empty()
            && !self.model.trim().is_empty()
    }

    pub fn chat_endpoint(&self) -> String {
        let base = self.base_url.trim().trim_end_matches('/');
        if base.ends_with("/chat/completions") {
            base.to_string()
        } else {
            format!("{base}/chat/completions")
        }
    }

    pub fn models_endpoint(&self) -> String {
        let base = self.base_url.trim().trim_end_matches('/');
        if let Some(prefix) = base.strip_suffix("/chat/completions") {
            format!("{prefix}/models")
        } else {
            format!("{base}/models")
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AiError {
    #[error("AI configuration is incomplete: {0}")]
    Config(String),
    #[error("request failed: {0}")]
    Http(String),
    #[error("AI API error: {0}")]
    Api(String),
    #[error("could not parse AI response: {0}")]
    Parse(String),
    #[error("image processing failed: {0}")]
    Image(String),
    #[error("generated theme is invalid: {0}")]
    Theme(String),
}

#[derive(Clone, Debug)]
pub struct PreparedImage {
    pub name: String,
    pub data_url: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub fn prepare_reference_image(path: &Path) -> Result<PreparedImage, AiError> {
    let bytes = std::fs::read(path).map_err(|err| AiError::Image(err.to_string()))?;
    let extension = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default();
    let frames =
        decode_image_bytes(&bytes, extension).map_err(|err| AiError::Image(err.to_string()))?;
    let first = frames
        .into_iter()
        .next()
        .ok_or_else(|| AiError::Image("image contains no frames".into()))?;
    let image = fit_within(&first.image, MAX_REFERENCE_DIMENSION)
        .map_err(|err| AiError::Image(err.to_string()))?;
    let buffer = image::RgbaImage::from_raw(image.width, image.height, image.pixels.clone())
        .ok_or_else(|| AiError::Image("invalid image buffer".into()))?;
    let mut png = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut png);
    image::DynamicImage::ImageRgba8(buffer)
        .write_to(&mut cursor, image::ImageFormat::Png)
        .map_err(|err| AiError::Image(err.to_string()))?;
    let data_url = format!("data:image/png;base64,{}", BASE64.encode(&png));
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("reference")
        .to_string();
    Ok(PreparedImage {
        name,
        data_url,
        width: image.width,
        height: image.height,
        rgba: image.pixels,
    })
}

pub fn test_connection(config: &AiConfig) -> Result<String, AiError> {
    if !config.is_configured() {
        return Err(AiError::Config(
            "fill in the API base URL, API key, and model".into(),
        ));
    }
    let client = build_client(TEST_TIMEOUT_SECS)?;
    let messages = serde_json::json!([
        {"role": "user", "content": "Return a JSON object like {\"ok\": true} and nothing else."}
    ]);
    let value = send_chat_completion(&client, config, &messages, 32, 0.0)?;
    if value.get("choices").is_none() {
        return Err(AiError::Parse(
            "response did not contain a choices array".into(),
        ));
    }
    Ok(format!(
        "Connected to {} with model {}",
        config.base_url.trim(),
        config.model.trim()
    ))
}

pub fn generate_theme(
    config: &AiConfig,
    prompt: &str,
    references: &[PreparedImage],
    bold: bool,
) -> Result<Theme, AiError> {
    if !config.is_configured() {
        return Err(AiError::Config(
            "fill in the API base URL, API key, and model".into(),
        ));
    }
    let prompt = prompt.trim();
    if prompt.is_empty() && references.is_empty() {
        return Err(AiError::Config(
            "describe the style or add a reference image".into(),
        ));
    }
    let user_text = build_user_prompt(prompt, references.len(), bold);
    let content = if references.is_empty() {
        serde_json::Value::String(user_text)
    } else {
        let mut parts = vec![serde_json::json!({"type": "text", "text": user_text})];
        for reference in references {
            parts.push(serde_json::json!({
                "type": "image_url",
                "image_url": {"url": reference.data_url}
            }));
        }
        serde_json::Value::Array(parts)
    };
    let messages = serde_json::json!([
        {"role": "system", "content": SYSTEM_PROMPT},
        {"role": "user", "content": content}
    ]);
    let client = build_client(GENERATION_TIMEOUT_SECS)?;
    let value = send_chat_completion(&client, config, &messages, 8192, 0.7)?;
    let content = extract_content(&value)?;
    let finish_reason = value
        .pointer("/choices/0/finish_reason")
        .and_then(|reason| reason.as_str())
        .unwrap_or("unknown");
    let json = extract_json_object(&content).map_err(|err| match err {
        AiError::Parse(message) => {
            AiError::Parse(format!("{message} (finish_reason: {finish_reason})"))
        }
        other => other,
    })?;
    theme_from_json(json)
}

fn send_chat_completion(
    client: &reqwest::blocking::Client,
    config: &AiConfig,
    messages: &serde_json::Value,
    max_tokens: u32,
    temperature: f64,
) -> Result<serde_json::Value, AiError> {
    let base = serde_json::json!({
        "model": config.model.trim(),
        "messages": messages,
        "temperature": temperature,
        "max_tokens": max_tokens
    });
    let mut variants = Vec::new();
    let mut both = base.clone();
    both["enable_thinking"] = serde_json::Value::Bool(false);
    both["response_format"] = serde_json::json!({"type": "json_object"});
    variants.push(both);
    let mut thinking = base.clone();
    thinking["enable_thinking"] = serde_json::Value::Bool(false);
    variants.push(thinking);
    variants.push(base);
    let mut last_error = None;
    for (index, body) in variants.iter().enumerate() {
        let response = client
            .post(config.chat_endpoint())
            .bearer_auth(config.api_key.trim())
            .json(body)
            .send()
            .map_err(|err| AiError::Http(err.to_string()))?;
        let status = response.status();
        let text = response
            .text()
            .map_err(|err| AiError::Http(err.to_string()))?;
        if status.is_success() {
            return serde_json::from_str(&text).map_err(|err| AiError::Parse(err.to_string()));
        }
        let message = api_error_message(status.as_u16(), &text);
        let lower = text.to_ascii_lowercase();
        let retryable = (status.as_u16() == 400 || status.as_u16() == 422)
            && match index {
                0 => {
                    lower.contains("response_format")
                        || lower.contains("enable_thinking")
                        || lower.contains("unknown")
                        || lower.contains("unrecognized")
                        || lower.contains("invalid_parameter")
                }
                1 => {
                    lower.contains("enable_thinking")
                        || lower.contains("unknown")
                        || lower.contains("unrecognized")
                        || lower.contains("invalid_parameter")
                }
                _ => false,
            };
        if retryable {
            last_error = Some(message);
            continue;
        }
        return Err(AiError::Api(message));
    }
    Err(AiError::Api(
        last_error.unwrap_or_else(|| "request failed".into()),
    ))
}

fn build_client(timeout_secs: u64) -> Result<reqwest::blocking::Client, AiError> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .map_err(|err| AiError::Http(err.to_string()))
}

fn build_user_prompt(prompt: &str, reference_count: usize, bold: bool) -> String {
    let mut text = String::new();
    if prompt.is_empty() {
        text.push_str(
            "Create an original cursor theme inspired by the attached reference image(s).",
        );
    } else {
        text.push_str("Create an original cursor theme based on this description:\n");
        text.push_str(prompt);
    }
    if reference_count > 0 {
        text.push_str(&format!(
            "\n\n{reference_count} reference image(s) are attached. Use their palette, mood, shapes, and details as inspiration. If they contain a character or mascot, include a simplified version of it in the cursor design."
        ));
    }
    if bold {
        text.push_str(
            "\n\nBe bold and anime-inspired: make each cursor a tiny chibi illustration, not a generic system arrow. Use a clean, large classic arrow with the reference character/mascot perched directly on top of the arrow (head above the arrow's top edge, paws resting on the arrow), not just beside it. Give the character big sparkling eyes, blush, and expressive details, and give every role its own character moment.",
        );
    }
    text
}

fn api_error_message(status: u16, body: &str) -> String {
    let parsed = serde_json::from_str::<serde_json::Value>(body).ok();
    let message = parsed
        .as_ref()
        .and_then(|value| value.pointer("/error/message"))
        .and_then(|value| value.as_str())
        .or_else(|| {
            parsed
                .as_ref()
                .and_then(|value| value.get("message"))
                .and_then(|value| value.as_str())
        })
        .map(|message| message.to_string())
        .unwrap_or_else(|| body.chars().take(300).collect());
    format!("HTTP {status}: {message}")
}

fn extract_content(value: &serde_json::Value) -> Result<String, AiError> {
    let finish_reason = value
        .pointer("/choices/0/finish_reason")
        .and_then(|reason| reason.as_str())
        .unwrap_or("unknown");
    let message = value
        .pointer("/choices/0/message")
        .ok_or_else(|| AiError::Parse("response has no choices[0].message".into()))?;
    for key in ["content", "reasoning_content", "reasoning"] {
        let Some(part) = message.get(key) else {
            continue;
        };
        if let Some(text) = part.as_str() {
            if !text.trim().is_empty() {
                return Ok(text.to_string());
            }
        }
        if let Some(parts) = part.as_array() {
            let mut out = String::new();
            for item in parts {
                if let Some(text) = item.get("text").and_then(|text| text.as_str()) {
                    out.push_str(text);
                } else if let Some(text) = item.as_str() {
                    out.push_str(text);
                }
            }
            if !out.trim().is_empty() {
                return Ok(out);
            }
        }
    }
    Err(AiError::Parse(format!(
        "response content is empty (finish_reason: {finish_reason}); the model may have run out of tokens while reasoning"
    )))
}

fn extract_json_object(content: &str) -> Result<&str, AiError> {
    let bytes = content.as_bytes();
    let start = bytes
        .iter()
        .position(|byte| *byte == b'{')
        .ok_or_else(|| AiError::Parse("response did not contain a JSON object".into()))?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (index, byte) in bytes.iter().enumerate().skip(start) {
        if in_string {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match *byte {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Ok(&content[start..=index]);
                }
            }
            _ => {}
        }
    }
    Err(AiError::Parse(
        "response JSON object was not terminated".into(),
    ))
}

#[derive(Debug, Deserialize)]
struct AiThemeResponse {
    #[serde(default)]
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    roles: HashMap<String, AiRoleValue>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum AiRoleValue {
    Svg(String),
    Frames(Vec<String>),
    Object(AiRoleObject),
}

#[derive(Debug, Deserialize)]
struct AiRoleObject {
    #[serde(default)]
    svg: Option<String>,
    #[serde(default)]
    frames: Option<Vec<String>>,
    #[serde(default)]
    hotspot: Option<Vec<f64>>,
    #[serde(default)]
    delay_ms: Option<f64>,
}

pub fn theme_from_json(json: &str) -> Result<Theme, AiError> {
    let response: AiThemeResponse =
        serde_json::from_str(json).map_err(|err| AiError::Parse(err.to_string()))?;
    build_theme(response)
}

fn build_theme(response: AiThemeResponse) -> Result<Theme, AiError> {
    let name = response.name.trim();
    let name = if name.is_empty() {
        "AI Cursor Theme"
    } else {
        name
    };
    let mut theme = Theme::new(theme_id_for_name(name), name);
    theme.version = "1.0.0".into();
    theme.author = Some("PointerForge AI".into());
    theme.license = Some("User-defined".into());
    theme.description = response
        .description
        .map(|description| description.trim().to_string())
        .filter(|description| !description.is_empty());
    let mut roles = Vec::new();
    for (key, value) in response.roles {
        let Some(role_id) = RoleId::parse(&key) else {
            continue;
        };
        let (svgs, hotspot, delay_ms) = match value {
            AiRoleValue::Svg(svg) => (vec![svg], None, None),
            AiRoleValue::Frames(frames) => (frames, None, None),
            AiRoleValue::Object(object) => {
                let svgs = if let Some(frames) = object.frames {
                    frames
                } else if let Some(svg) = object.svg {
                    vec![svg]
                } else {
                    Vec::new()
                };
                let hotspot = object.hotspot.and_then(|values| {
                    if values.len() >= 2 {
                        Some((
                            values[0].round().clamp(0.0, 31.0) as u16,
                            values[1].round().clamp(0.0, 31.0) as u16,
                        ))
                    } else {
                        None
                    }
                });
                let delay_ms = object
                    .delay_ms
                    .map(|delay| delay.round().clamp(0.0, 1000.0) as u16);
                (svgs, hotspot, delay_ms)
            }
        };
        if svgs.is_empty() {
            continue;
        }
        roles.push((role_id, build_role(role_id, &svgs, hotspot, delay_ms)?));
    }
    if roles.is_empty() {
        return Err(AiError::Theme(
            "AI response did not include any cursor roles".into(),
        ));
    }
    if !roles.iter().any(|(role_id, _)| *role_id == RoleId::Arrow) {
        return Err(AiError::Theme(
            "AI response is missing the arrow role".into(),
        ));
    }
    for (role_id, role) in roles {
        theme.roles.insert(role_id, role);
    }
    theme
        .validate()
        .map_err(|err| AiError::Theme(err.to_string()))?;
    Ok(theme)
}

fn build_role(
    role_id: RoleId,
    svgs: &[String],
    hotspot: Option<(u16, u16)>,
    delay_ms: Option<u16>,
) -> Result<Role, AiError> {
    let svgs = if svgs.len() > MAX_AI_FRAMES {
        &svgs[..MAX_AI_FRAMES]
    } else {
        svgs
    };
    let animated = svgs.len() > 1;
    let delay = if animated {
        delay_ms.unwrap_or(100).clamp(20, 1000)
    } else {
        0
    };
    let hotspot_32 = hotspot.unwrap_or_else(|| default_hotspot(role_id));
    let mut variants = Vec::new();
    for (size, scale) in [(32u16, 1.0f32), (64, 2.0)] {
        let mut frames = Vec::new();
        for svg in svgs {
            validate_svg(svg)?;
            let image =
                rasterize_svg_at(svg.as_bytes(), size as u32, size as u32).map_err(|err| {
                    AiError::Theme(format!(
                        "{} artwork failed to render: {err}",
                        role_id.as_str()
                    ))
                })?;
            frames.push(Frame {
                image,
                delay_ms: delay,
            });
        }
        let hotspot = (
            (hotspot_32.0 as u32 * size as u32 / 32).min(size as u32 - 1) as u16,
            (hotspot_32.1 as u32 * size as u32 / 32).min(size as u32 - 1) as u16,
        );
        variants.push(Variant {
            size_px: size,
            scale,
            hotspot,
            frames,
        });
    }
    Ok(Role { variants })
}

fn validate_svg(svg: &str) -> Result<(), AiError> {
    let trimmed = svg.trim();
    if trimmed.len() > MAX_SVG_BYTES {
        return Err(AiError::Theme("SVG artwork is too large".into()));
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.contains("<svg") {
        return Err(AiError::Theme("role artwork is not an SVG".into()));
    }
    for forbidden in [
        "<script",
        "javascript:",
        "<foreignobject",
        "onload=",
        "onerror=",
        "onclick=",
        "href=\"http",
        "href='http",
        "xlink:href=\"http",
        "xlink:href='http",
    ] {
        if lower.contains(forbidden) {
            return Err(AiError::Theme(format!(
                "SVG artwork contains forbidden content: {forbidden}"
            )));
        }
    }
    Ok(())
}

fn default_hotspot(role: RoleId) -> (u16, u16) {
    match role {
        RoleId::Arrow | RoleId::Help | RoleId::Location | RoleId::Person => (3, 2),
        RoleId::Link | RoleId::Alternate => (13, 5),
        _ => (16, 16),
    }
}

pub fn theme_id_for_name(name: &str) -> String {
    let mut slug = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(32).collect();
    if slug.is_empty() {
        "pforge.ai.theme".into()
    } else {
        format!("pforge.ai.{slug}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_json() -> String {
        let arrow = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32"><path d="M3 2 L3 25 L9 20 L13 29 L17 27 L13 18 L21 18 Z" fill="#ffffff" stroke="#111111" stroke-width="2"/></svg>"##;
        let busy_frame = r##"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32"><circle cx="16" cy="16" r="9" fill="none" stroke="#111111" stroke-width="4"/><path d="M16 7 A9 9 0 0 1 25 16" fill="none" stroke="#22d3ee" stroke-width="3"/></svg>"##;
        serde_json::json!({
            "name": "Test AI Theme",
            "description": "A test theme",
            "roles": {
                "arrow": {"svg": arrow, "hotspot": [3, 2]},
                "text": {"svg": arrow, "hotspot": [16, 16]},
                "link": {"svg": arrow, "hotspot": [13, 5]},
                "busy": {"frames": [busy_frame, busy_frame, busy_frame, busy_frame], "delay_ms": 80, "hotspot": [16, 16]},
                "precision": {"svg": arrow, "hotspot": [16, 16]},
                "unavailable": {"svg": arrow, "hotspot": [16, 16]}
            }
        })
        .to_string()
    }

    #[test]
    fn extracts_json_from_markdown_fence() {
        let content = format!(
            "Here is your theme:\n```json\n{}\n```\nEnjoy!",
            sample_json()
        );
        let json = extract_json_object(&content).unwrap();
        let value: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(value["name"], "Test AI Theme");
    }

    #[test]
    fn falls_back_to_reasoning_content_when_content_is_empty() {
        let value = serde_json::json!({
            "choices": [{
                "finish_reason": "stop",
                "message": {
                    "role": "assistant",
                    "content": "",
                    "reasoning_content": "{\"name\":\"Reasoned\"}"
                }
            }]
        });
        let content = extract_content(&value).unwrap();
        assert!(content.contains("Reasoned"));
    }

    #[test]
    fn builds_theme_from_ai_json() {
        let theme = theme_from_json(&sample_json()).unwrap();
        theme.validate().unwrap();
        assert_eq!(theme.name, "Test AI Theme");
        assert_eq!(theme.id, "pforge.ai.test-ai-theme");
        assert_eq!(theme.role_count(), 6);
        assert!(theme.is_animated());
        let arrow = &theme.roles[&RoleId::Arrow];
        assert_eq!(arrow.variants[0].hotspot, (3, 2));
        assert_eq!(arrow.variants[1].hotspot, (6, 4));
        let busy = &theme.roles[&RoleId::Busy];
        assert_eq!(busy.variants[0].frames.len(), 4);
        assert_eq!(busy.variants[0].frames[0].delay_ms, 80);
    }

    #[test]
    fn rejects_unsafe_svg() {
        let json = r##"{
            "name": "Bad",
            "roles": {
                "arrow": {"svg": "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"32\" height=\"32\"><script>alert(1)</script></svg>"}
            }
        }"##;
        let err = theme_from_json(json).unwrap_err();
        assert!(matches!(err, AiError::Theme(_)));
    }

    #[test]
    fn prepares_reference_image_with_downscale() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reference.png");
        let image = image::RgbaImage::from_pixel(2000, 1000, image::Rgba([20, 40, 60, 255]));
        image.save(&path).unwrap();
        let prepared = prepare_reference_image(&path).unwrap();
        assert_eq!(prepared.width, 512);
        assert_eq!(prepared.height, 256);
        assert!(prepared.data_url.starts_with("data:image/png;base64,"));
        assert_eq!(prepared.name, "reference.png");
    }

    #[test]
    fn normalizes_endpoints() {
        let config = AiConfig {
            base_url: "https://example.com/v1/".into(),
            api_key: "key".into(),
            model: "model".into(),
        };
        assert_eq!(
            config.chat_endpoint(),
            "https://example.com/v1/chat/completions"
        );
        assert_eq!(config.models_endpoint(), "https://example.com/v1/models");
        let full = AiConfig {
            base_url: "https://example.com/v1/chat/completions".into(),
            ..config
        };
        assert_eq!(
            full.chat_endpoint(),
            "https://example.com/v1/chat/completions"
        );
        assert_eq!(full.models_endpoint(), "https://example.com/v1/models");
    }
}
