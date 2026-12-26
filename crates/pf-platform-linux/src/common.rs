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
    let mut out = String::from("pforge-");
    for ch in id.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.ends_with('_') {
            out.push('-');
        }
    }
    let trimmed = out.trim_end_matches(['-', '_']).to_string();
    trimmed.chars().take(48).collect()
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
    fn sanitizes_theme_names() {
        assert_eq!(
            sanitize_theme_name("com.example.aurora"),
            "pforge-com-example-aurora"
        );
        assert_eq!(sanitize_theme_name("../../evil"), "pforge-evil");
        assert_eq!(sanitize_theme_name(""), "pforge");
    }
}
