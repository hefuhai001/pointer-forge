use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionKind {
    X11,
    Wayland,
    Unknown,
}

impl SessionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SessionKind::X11 => "x11",
            SessionKind::Wayland => "wayland",
            SessionKind::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.to_ascii_lowercase().as_str() {
            "x11" => SessionKind::X11,
            "wayland" => SessionKind::Wayland,
            _ => SessionKind::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DesktopKind {
    Gnome,
    Kde,
    Xfce,
    Sway,
    Hyprland,
    Other,
}

impl DesktopKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DesktopKind::Gnome => "gnome",
            DesktopKind::Kde => "kde",
            DesktopKind::Xfce => "xfce",
            DesktopKind::Sway => "sway",
            DesktopKind::Hyprland => "hyprland",
            DesktopKind::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value.to_ascii_lowercase().as_str() {
            "gnome" => DesktopKind::Gnome,
            "kde" => DesktopKind::Kde,
            "xfce" => DesktopKind::Xfce,
            "sway" => DesktopKind::Sway,
            "hyprland" => DesktopKind::Hyprland,
            _ => DesktopKind::Other,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            DesktopKind::Gnome => "GNOME",
            DesktopKind::Kde => "KDE Plasma",
            DesktopKind::Xfce => "Xfce",
            DesktopKind::Sway => "Sway",
            DesktopKind::Hyprland => "Hyprland",
            DesktopKind::Other => "Other desktop",
        }
    }
}

pub fn detect_session_from(
    session_type: Option<&str>,
    wayland_display: Option<&str>,
    display: Option<&str>,
) -> SessionKind {
    if let Some(value) = session_type {
        match value.to_ascii_lowercase().as_str() {
            "wayland" => return SessionKind::Wayland,
            "x11" => return SessionKind::X11,
            _ => {}
        }
    }
    if wayland_display
        .map(|value| !value.is_empty())
        .unwrap_or(false)
    {
        return SessionKind::Wayland;
    }
    if display.map(|value| !value.is_empty()).unwrap_or(false) {
        return SessionKind::X11;
    }
    SessionKind::Unknown
}

pub fn detect_desktop_from(current_desktop: Option<&str>) -> DesktopKind {
    let Some(value) = current_desktop else {
        return DesktopKind::Other;
    };
    let upper = value.to_ascii_uppercase();
    if upper.contains("GNOME") || upper.contains("UNITY") || upper.contains("CINNAMON") {
        DesktopKind::Gnome
    } else if upper.contains("KDE") {
        DesktopKind::Kde
    } else if upper.contains("XFCE") {
        DesktopKind::Xfce
    } else if upper.contains("SWAY") {
        DesktopKind::Sway
    } else if upper.contains("HYPRLAND") {
        DesktopKind::Hyprland
    } else {
        DesktopKind::Other
    }
}

pub fn parse_gsettings_string(output: &str) -> Option<String> {
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return None;
    }
    let unquoted = trimmed
        .strip_prefix('\'')
        .and_then(|value| value.strip_suffix('\''))
        .or_else(|| {
            trimmed
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
        })
        .unwrap_or(trimmed);
    if unquoted.is_empty() {
        None
    } else {
        Some(unquoted.to_string())
    }
}

pub fn parse_gsettings_u32(output: &str) -> Option<u32> {
    output.trim().parse::<u32>().ok()
}

pub fn sanitize_theme_name(id: &str) -> String {
    const MAX_NAME_LEN: usize = 64;
    const HASH_LEN: usize = 16;
    let mut prefix = String::from("pforge-");
    for ch in id.chars() {
        if ch.is_ascii_alphanumeric() {
            prefix.push(ch.to_ascii_lowercase());
        } else if !prefix.ends_with('-') && !prefix.ends_with('_') {
            prefix.push('-');
        }
    }
    let prefix = prefix.trim_end_matches(['-', '_']);
    let prefix_len = MAX_NAME_LEN - HASH_LEN - 1;
    let prefix: String = prefix.chars().take(prefix_len).collect();
    let hash = hash_theme_id(id);
    format!("{prefix}-{hash:016x}")
}

fn hash_theme_id(id: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_sessions_and_desktops() {
        assert_eq!(
            detect_session_from(Some("wayland"), None, Some(":0")),
            SessionKind::Wayland
        );
        assert_eq!(
            detect_session_from(None, None, Some(":0")),
            SessionKind::X11
        );
        assert_eq!(detect_session_from(None, None, None), SessionKind::Unknown);
        assert_eq!(
            detect_desktop_from(Some("ubuntu:GNOME")),
            DesktopKind::Gnome
        );
        assert_eq!(detect_desktop_from(Some("KDE")), DesktopKind::Kde);
        assert_eq!(detect_desktop_from(Some("XFCE")), DesktopKind::Xfce);
        assert_eq!(detect_desktop_from(Some("sway")), DesktopKind::Sway);
        assert_eq!(detect_desktop_from(Some("Hyprland")), DesktopKind::Hyprland);
        assert_eq!(detect_desktop_from(Some("i3")), DesktopKind::Other);
    }

    #[test]
    fn parses_gsettings_values() {
        assert_eq!(
            parse_gsettings_string("'Adwaita'\n"),
            Some("Adwaita".into())
        );
        assert_eq!(parse_gsettings_string("\"Breeze\""), Some("Breeze".into()));
        assert_eq!(parse_gsettings_string("''"), None);
        assert_eq!(parse_gsettings_u32("32\n"), Some(32));
        assert_eq!(parse_gsettings_u32("nope"), None);
    }

    #[test]
    fn sanitizes_theme_names_without_collisions_from_normalization() {
        let dotted = sanitize_theme_name("com.example.aurora");
        let dashed = sanitize_theme_name("com-example-aurora");
        assert!(dotted.starts_with("pforge-com-example-aurora-"));
        assert!(dashed.starts_with("pforge-com-example-aurora-"));
        assert_ne!(dotted, dashed);
        assert!(dotted.len() <= 64);
        assert!(sanitize_theme_name("../../evil").starts_with("pforge-evil-"));
        assert!(sanitize_theme_name("").starts_with("pforge-"));

        let long_a = sanitize_theme_name("abcdefghijklmnopqrstuvwxyz-0123456789-a");
        let long_b = sanitize_theme_name("abcdefghijklmnopqrstuvwxyz-0123456789-b");
        assert_ne!(long_a, long_b);
    }
}
