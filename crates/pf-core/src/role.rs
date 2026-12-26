use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoleId {
    Arrow,
    Help,
    Working,
    Busy,
    Precision,
    Text,
    Handwriting,
    Unavailable,
    ResizeNs,
    ResizeWe,
    ResizeNwse,
    ResizeNesw,
    Move,
    Alternate,
    Link,
    Location,
    Person,
}

impl RoleId {
    /// Canonical order. This also matches the Windows cursor scheme order.
    pub const ALL: [RoleId; 17] = [
        RoleId::Arrow,
        RoleId::Help,
        RoleId::Working,
        RoleId::Busy,
        RoleId::Precision,
        RoleId::Text,
        RoleId::Handwriting,
        RoleId::Unavailable,
        RoleId::ResizeNs,
        RoleId::ResizeWe,
        RoleId::ResizeNwse,
        RoleId::ResizeNesw,
        RoleId::Move,
        RoleId::Alternate,
        RoleId::Link,
        RoleId::Location,
        RoleId::Person,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            RoleId::Arrow => "arrow",
            RoleId::Help => "help",
            RoleId::Working => "working",
            RoleId::Busy => "busy",
            RoleId::Precision => "precision",
            RoleId::Text => "text",
            RoleId::Handwriting => "handwriting",
            RoleId::Unavailable => "unavailable",
            RoleId::ResizeNs => "resize_ns",
            RoleId::ResizeWe => "resize_we",
            RoleId::ResizeNwse => "resize_nwse",
            RoleId::ResizeNesw => "resize_nesw",
            RoleId::Move => "move",
            RoleId::Alternate => "alternate",
            RoleId::Link => "link",
            RoleId::Location => "location",
            RoleId::Person => "person",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let key = normalize_key(value);
        Self::ALL.into_iter().find(|role| role.as_str() == key)
    }

    pub const fn label_en(self) -> &'static str {
        match self {
            RoleId::Arrow => "Normal Select",
            RoleId::Help => "Help Select",
            RoleId::Working => "Working in Background",
            RoleId::Busy => "Busy",
            RoleId::Precision => "Precision Select",
            RoleId::Text => "Text Select",
            RoleId::Handwriting => "Handwriting",
            RoleId::Unavailable => "Unavailable",
            RoleId::ResizeNs => "Vertical Resize",
            RoleId::ResizeWe => "Horizontal Resize",
            RoleId::ResizeNwse => "Diagonal Resize 1",
            RoleId::ResizeNesw => "Diagonal Resize 2",
            RoleId::Move => "Move",
            RoleId::Alternate => "Alternate Select",
            RoleId::Link => "Link Select",
            RoleId::Location => "Location Select",
            RoleId::Person => "Person Select",
        }
    }

    pub const fn label_zh(self) -> &'static str {
        match self {
            RoleId::Arrow => "正常选择",
            RoleId::Help => "帮助选择",
            RoleId::Working => "后台运行",
            RoleId::Busy => "忙",
            RoleId::Precision => "精确选择",
            RoleId::Text => "文本选择",
            RoleId::Handwriting => "手写",
            RoleId::Unavailable => "不可用",
            RoleId::ResizeNs => "垂直调整",
            RoleId::ResizeWe => "水平调整",
            RoleId::ResizeNwse => "对角线调整 1",
            RoleId::ResizeNesw => "对角线调整 2",
            RoleId::Move => "移动",
            RoleId::Alternate => "候选",
            RoleId::Link => "链接选择",
            RoleId::Location => "位置选择",
            RoleId::Person => "个人选择",
        }
    }

    pub const fn windows_registry_value(self) -> &'static str {
        match self {
            RoleId::Arrow => "Arrow",
            RoleId::Help => "Help",
            RoleId::Working => "AppStarting",
            RoleId::Busy => "Wait",
            RoleId::Precision => "Crosshair",
            RoleId::Text => "IBeam",
            RoleId::Handwriting => "NWPen",
            RoleId::Unavailable => "No",
            RoleId::ResizeNs => "SizeNS",
            RoleId::ResizeWe => "SizeWE",
            RoleId::ResizeNwse => "SizeNWSE",
            RoleId::ResizeNesw => "SizeNESW",
            RoleId::Move => "SizeAll",
            RoleId::Alternate => "UpArrow",
            RoleId::Link => "Hand",
            RoleId::Location => "Pin",
            RoleId::Person => "Person",
        }
    }

    pub const fn windows_file_stem(self) -> &'static str {
        match self {
            RoleId::Arrow => "arrow",
            RoleId::Help => "help",
            RoleId::Working => "working",
            RoleId::Busy => "busy",
            RoleId::Precision => "precision",
            RoleId::Text => "text",
            RoleId::Handwriting => "handwriting",
            RoleId::Unavailable => "unavailable",
            RoleId::ResizeNs => "resize_ns",
            RoleId::ResizeWe => "resize_we",
            RoleId::ResizeNwse => "resize_nwse",
            RoleId::ResizeNesw => "resize_nesw",
            RoleId::Move => "move",
            RoleId::Alternate => "alternate",
            RoleId::Link => "link",
            RoleId::Location => "location",
            RoleId::Person => "person",
        }
    }

    /// Xcursor primary name followed by common aliases.
    pub const fn xcursor_names(self) -> &'static [&'static str] {
        match self {
            RoleId::Arrow => &["left_ptr", "default", "arrow", "top_left_arrow"],
            RoleId::Help => &["question_arrow", "help", "whats_this"],
            RoleId::Working => &["left_ptr_watch", "progress"],
            RoleId::Busy => &["watch", "wait"],
            RoleId::Precision => &["crosshair", "cross", "tcross"],
            RoleId::Text => &["xterm", "ibeam", "text"],
            RoleId::Handwriting => &["pencil", "pen"],
            RoleId::Unavailable => &["not-allowed", "forbidden", "crossed_circle"],
            RoleId::ResizeNs => &[
                "sb_v_double_arrow",
                "n-resize",
                "s-resize",
                "ns-resize",
                "row-resize",
            ],
            RoleId::ResizeWe => &[
                "sb_h_double_arrow",
                "e-resize",
                "w-resize",
                "ew-resize",
                "col-resize",
            ],
            RoleId::ResizeNwse => &["size_fdiag", "nw-resize", "se-resize", "nwse-resize"],
            RoleId::ResizeNesw => &["size_bdiag", "ne-resize", "sw-resize", "nesw-resize"],
            RoleId::Move => &["fleur", "move", "all-scroll"],
            RoleId::Alternate => &["center_ptr", "uparrow"],
            RoleId::Link => &["pointing_hand", "hand2", "pointer"],
            RoleId::Location => &["pin"],
            RoleId::Person => &["person"],
        }
    }

    pub const fn xcursor_primary(self) -> &'static str {
        self.xcursor_names()[0]
    }

    pub fn xcursor_aliases(self) -> Vec<&'static str> {
        self.xcursor_names().iter().skip(1).copied().collect()
    }

    /// Logical macOS cursor families. The concrete CoreGraphics keys are
    /// version-dependent and live in the macOS platform crate.
    pub const fn macos_family(self) -> &'static [&'static str] {
        match self {
            RoleId::Arrow => &["Arrow", "ArrowS", "ArrowCtx"],
            RoleId::Help => &["questionArrow", "help"],
            RoleId::Working => &["arrowWait", "working"],
            RoleId::Busy => &["wait"],
            RoleId::Precision => &["crosshair"],
            RoleId::Text => &["IBeam", "IBeamS"],
            RoleId::Handwriting => &["pencil"],
            RoleId::Unavailable => &["forbidden", "notAllowed"],
            RoleId::ResizeNs => &["resizeUpDown"],
            RoleId::ResizeWe => &["resizeLeftRight"],
            RoleId::ResizeNwse => &["resizeNorthWestSouthEast"],
            RoleId::ResizeNesw => &["resizeNorthEastSouthWest"],
            RoleId::Move => &["move", "closedHand"],
            RoleId::Alternate => &["alternate", "upArrow"],
            RoleId::Link => &["pointingHand"],
            RoleId::Location => &["pin"],
            RoleId::Person => &["person"],
        }
    }

    pub fn from_xcursor_name(name: &str) -> Option<Self> {
        let key = normalize_key(name);
        Self::ALL.into_iter().find(|role| {
            role.xcursor_names()
                .iter()
                .any(|candidate| normalize_key(candidate) == key)
        })
    }

    pub fn from_macos_family(name: &str) -> Option<Self> {
        let key = normalize_key(name);
        Self::ALL.into_iter().find(|role| {
            role.macos_family()
                .iter()
                .any(|candidate| normalize_key(candidate) == key)
        })
    }

    /// Best-effort mapping from a cursor filename (without directory) to a role.
    pub fn from_filename(name: &str) -> Option<Self> {
        let path = Path::new(name);
        let stem = path
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or(name);
        let key = normalize_key(stem);
        if let Some(role) = Self::from_alias_key(&key) {
            return Some(role);
        }
        // Handle common prefixes such as "aero_arrow" or "windows_arrow".
        for prefix in ["aero_", "windows_", "cursor_", "pointer_"] {
            if let Some(rest) = key.strip_prefix(prefix) {
                if let Some(role) = Self::from_alias_key(rest) {
                    return Some(role);
                }
            }
        }
        None
    }

    fn from_alias_key(key: &str) -> Option<Self> {
        match key {
            "arrow" | "normal" | "normal_select" | "left_ptr" | "default" | "top_left_arrow" => {
                Some(RoleId::Arrow)
            }
            "help" | "help_select" | "question" | "question_arrow" | "whats_this" => {
                Some(RoleId::Help)
            }
            "working"
            | "working_in_background"
            | "appstarting"
            | "app_starting"
            | "left_ptr_watch"
            | "progress" => Some(RoleId::Working),
            "busy" | "wait" | "watch" => Some(RoleId::Busy),
            "precision" | "precision_select" | "crosshair" | "cross" | "tcross" => {
                Some(RoleId::Precision)
            }
            "text" | "text_select" | "ibeam" | "i_beam" | "xterm" | "beam" => Some(RoleId::Text),
            "handwriting" | "nwpen" | "pen" | "pencil" => Some(RoleId::Handwriting),
            "unavailable" | "no" | "not_allowed" | "forbidden" | "crossed_circle" => {
                Some(RoleId::Unavailable)
            }
            "resize_ns" | "sizens" | "size_ns" | "vertical_resize" | "vert"
            | "sb_v_double_arrow" | "n_resize" | "s_resize" | "ns_resize" | "row_resize" => {
                Some(RoleId::ResizeNs)
            }
            "resize_we" | "sizewe" | "size_we" | "horizontal_resize" | "horz"
            | "sb_h_double_arrow" | "e_resize" | "w_resize" | "ew_resize" | "col_resize" => {
                Some(RoleId::ResizeWe)
            }
            "resize_nwse" | "sizenwse" | "size_nwse" | "diagonal_resize_1" | "dgn1"
            | "size_fdiag" | "nw_resize" | "se_resize" | "nwse_resize" => Some(RoleId::ResizeNwse),
            "resize_nesw" | "sizenesw" | "size_nesw" | "diagonal_resize_2" | "dgn2"
            | "size_bdiag" | "ne_resize" | "sw_resize" | "nesw_resize" => Some(RoleId::ResizeNesw),
            "move" | "sizeall" | "size_all" | "fleur" | "all_scroll" => Some(RoleId::Move),
            "alternate" | "alternate_select" | "uparrow" | "up_arrow" | "center_ptr" => {
                Some(RoleId::Alternate)
            }
            "link" | "link_select" | "hand" | "hand2" | "pointing_hand" | "pointer" => {
                Some(RoleId::Link)
            }
            "location" | "location_select" | "pin" => Some(RoleId::Location),
            "person" | "person_select" => Some(RoleId::Person),
            _ => None,
        }
    }

    pub fn default_hotspot(self, width: u32, height: u32) -> (u16, u16) {
        let max_x = width.saturating_sub(1).min(u16::MAX as u32) as u16;
        let max_y = height.saturating_sub(1).min(u16::MAX as u32) as u16;
        let (x, y) = match self {
            RoleId::Arrow => (0, 0),
            RoleId::Link => (width / 3, 0),
            _ => (width / 2, height / 2),
        };
        (x.min(max_x as u32) as u16, y.min(max_y as u32) as u16)
    }
}

pub fn normalize_key(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut last_was_sep = true;
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_was_sep = false;
        } else if !last_was_sep {
            out.push('_');
            last_was_sep = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn canonical_roles_are_unique_and_complete() {
        assert_eq!(RoleId::ALL.len(), 17);
        let mut names = BTreeSet::new();
        let mut registry = BTreeSet::new();
        let mut xcursor = BTreeSet::new();
        for role in RoleId::ALL {
            assert!(names.insert(role.as_str()));
            assert!(registry.insert(role.windows_registry_value()));
            assert!(xcursor.insert(role.xcursor_primary()));
            assert_eq!(RoleId::parse(role.as_str()), Some(role));
        }
        assert_eq!(names.len(), 17);
        assert_eq!(registry.len(), 17);
        assert_eq!(xcursor.len(), 17);
    }

    #[test]
    fn maps_common_filenames_and_xcursor_names() {
        assert_eq!(RoleId::from_filename("aero_arrow.cur"), Some(RoleId::Arrow));
        assert_eq!(
            RoleId::from_filename("Normal Select.cur"),
            Some(RoleId::Arrow)
        );
        assert_eq!(RoleId::from_filename("busy.ani"), Some(RoleId::Busy));
        assert_eq!(
            RoleId::from_filename("size_nwse.cur"),
            Some(RoleId::ResizeNwse)
        );
        assert_eq!(RoleId::from_filename("unknown.cur"), None);
        assert_eq!(RoleId::from_xcursor_name("left_ptr"), Some(RoleId::Arrow));
        assert_eq!(
            RoleId::from_xcursor_name("sb_v_double_arrow"),
            Some(RoleId::ResizeNs)
        );
        assert_eq!(
            RoleId::from_xcursor_name("not-allowed"),
            Some(RoleId::Unavailable)
        );
        assert_eq!(RoleId::from_macos_family("ArrowS"), Some(RoleId::Arrow));
        assert_eq!(RoleId::from_macos_family("IBeamS"), Some(RoleId::Text));
    }

    #[test]
    fn xcursor_aliases_exclude_primary() {
        let names = RoleId::Arrow.xcursor_names();
        let aliases = RoleId::Arrow.xcursor_aliases();
        assert_eq!(names[0], "left_ptr");
        assert_eq!(aliases.as_slice(), &names[1..]);
        assert!(RoleId::Location.xcursor_aliases().is_empty());
    }

    #[test]
    fn default_hotspot_stays_in_bounds() {
        assert_eq!(RoleId::Arrow.default_hotspot(32, 32), (0, 0));
        assert_eq!(RoleId::Busy.default_hotspot(32, 32), (16, 16));
        assert_eq!(RoleId::Link.default_hotspot(32, 32), (10, 0));
        assert_eq!(RoleId::Arrow.default_hotspot(1, 1), (0, 0));
    }
}
