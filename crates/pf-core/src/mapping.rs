use crate::role::RoleId;

pub fn windows_scheme_order() -> &'static [RoleId] {
    &RoleId::ALL
}

pub fn xcursor_names_for_role(role: RoleId) -> &'static [&'static str] {
    role.xcursor_names()
}

pub fn xcursor_role_for_name(name: &str) -> Option<RoleId> {
    RoleId::from_xcursor_name(name)
}

pub fn macos_family_for_role(role: RoleId) -> &'static [&'static str] {
    role.macos_family()
}

pub fn role_for_macos_family(name: &str) -> Option<RoleId> {
    RoleId::from_macos_family(name)
}

pub fn windows_registry_value(role: RoleId) -> &'static str {
    role.windows_registry_value()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_order_matches_registry_order() {
        let values: Vec<&str> = windows_scheme_order()
            .iter()
            .map(|role| windows_registry_value(*role))
            .collect();
        assert_eq!(
            values,
            vec![
                "Arrow",
                "Help",
                "AppStarting",
                "Wait",
                "Crosshair",
                "IBeam",
                "NWPen",
                "No",
                "SizeNS",
                "SizeWE",
                "SizeNWSE",
                "SizeNESW",
                "SizeAll",
                "UpArrow",
                "Hand",
                "Pin",
                "Person",
            ]
        );
    }

    #[test]
    fn maps_xcursor_and_macos_names() {
        assert_eq!(xcursor_role_for_name("default"), Some(RoleId::Arrow));
        assert_eq!(xcursor_role_for_name("hand2"), Some(RoleId::Link));
        assert_eq!(role_for_macos_family("ArrowCtx"), Some(RoleId::Arrow));
        assert_eq!(role_for_macos_family("IBeamS"), Some(RoleId::Text));
    }
}
