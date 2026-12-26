use pf_core::{AppPaths, RoleId, Theme};
use pf_platform::{
    ApplyOptions, ApplyReport, BackendCapability, BackendError, CursorBackend, PlatformKind,
    SupportLevel, SystemSnapshot, VerifyReport, now_unix, now_unix_millis,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use winreg::RegKey;
use winreg::RegValue;
use winreg::enums::*;

const CURSORS_KEY: &str = "Control Panel\\Cursors";
const SCHEMES_SUBKEY: &str = "Control Panel\\Cursors\\Schemes";
const ACCESSIBILITY_KEY: &str = "Software\\Microsoft\\Accessibility";
const SCHEME_PREFIX: &str = "PointerForge - ";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct RegValueSnapshot {
    name: String,
    vtype: u32,
    bytes: Vec<u8>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct WindowsSnapshot {
    cursor_values: Vec<RegValueSnapshot>,
    pointerforge_schemes: Vec<RegValueSnapshot>,
    accessibility_cursor_size: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct WindowsApplyData {
    role_paths: BTreeMap<String, String>,
    scheme_name: String,
    size_px: Option<u16>,
    install_dir: String,
}

pub struct WindowsBackend {
    paths: AppPaths,
}

impl WindowsBackend {
    pub fn new(paths: AppPaths) -> Self {
        Self { paths }
    }

    fn apply_registry(
        &self,
        theme: &Theme,
        role_paths: &BTreeMap<RoleId, PathBuf>,
        options: &ApplyOptions,
    ) -> Result<Vec<String>, BackendError> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (cursors, _) = hkcu
            .create_subkey(CURSORS_KEY)
            .map_err(|err| BackendError::Platform(format!("open {CURSORS_KEY}: {err}")))?;
        let mut changed = Vec::new();

        for (role, path) in role_paths {
            let path_string = path.to_string_lossy().to_string();
            cursors
                .set_raw_value(
                    role.windows_registry_value(),
                    &string_value(&path_string, RegType::REG_EXPAND_SZ),
                )
                .map_err(|err| {
                    BackendError::Platform(format!(
                        "write cursor role {}: {err}",
                        role.windows_registry_value()
                    ))
                })?;
            changed.push(format!(
                "HKCU\\{CURSORS_KEY}\\{}",
                role.windows_registry_value()
            ));
        }

        let scheme_name = format!("{SCHEME_PREFIX}{}", theme.name);
        let scheme_string = build_scheme_string(role_paths);
        let (schemes, _) = hkcu
            .create_subkey(SCHEMES_SUBKEY)
            .map_err(|err| BackendError::Platform(format!("open {SCHEMES_SUBKEY}: {err}")))?;
        schemes
            .set_raw_value(&scheme_name, &string_value(&scheme_string, RegType::REG_SZ))
            .map_err(|err| BackendError::Platform(format!("write cursor scheme: {err}")))?;
        changed.push(format!("HKCU\\{SCHEMES_SUBKEY}\\{scheme_name}"));

        cursors
            .set_raw_value("", &string_value(&scheme_name, RegType::REG_SZ))
            .map_err(|err| BackendError::Platform(format!("write default scheme name: {err}")))?;
        cursors
            .set_raw_value("Scheme Source", &dword_value(1))
            .map_err(|err| BackendError::Platform(format!("write Scheme Source: {err}")))?;
        changed.push(format!("HKCU\\{CURSORS_KEY}\\(Default)"));
        changed.push(format!("HKCU\\{CURSORS_KEY}\\Scheme Source"));

        if let Some(size) = options.size_px {
            let size = size.clamp(32, 256);
            cursors
                .set_raw_value("CursorBaseSize", &dword_value(size as u32))
                .map_err(|err| BackendError::Platform(format!("write CursorBaseSize: {err}")))?;
            let (accessibility, _) = hkcu.create_subkey(ACCESSIBILITY_KEY).map_err(|err| {
                BackendError::Platform(format!("open {ACCESSIBILITY_KEY}: {err}"))
            })?;
            let level = cursor_size_level(size);
            accessibility
                .set_raw_value("CursorSize", &dword_value(level))
                .map_err(|err| {
                    BackendError::Platform(format!("write Accessibility CursorSize: {err}"))
                })?;
            changed.push(format!("HKCU\\{CURSORS_KEY}\\CursorBaseSize"));
            changed.push(format!("HKCU\\{ACCESSIBILITY_KEY}\\CursorSize"));
        }

        notify_system_cursors()?;
        Ok(changed)
    }

    fn verify_restored(&self, snapshot: &WindowsSnapshot) -> Result<(), BackendError> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let cursors = hkcu
            .open_subkey_with_flags(CURSORS_KEY, KEY_READ)
            .map_err(|err| BackendError::Platform(format!("open {CURSORS_KEY}: {err}")))?;
        for expected in &snapshot.cursor_values {
            let actual = cursors.get_raw_value(&expected.name).map_err(|err| {
                BackendError::VerificationFailed(format!(
                    "restored value {} is missing: {err}",
                    expected.name
                ))
            })?;
            if actual.bytes.as_ref() != expected.bytes.as_slice()
                || reg_type_to_u32(&actual.vtype) != expected.vtype
            {
                return Err(BackendError::VerificationFailed(format!(
                    "restored value {} does not match the snapshot",
                    expected.name
                )));
            }
        }
        Ok(())
    }
}

impl CursorBackend for WindowsBackend {
    fn probe(&self) -> BackendCapability {
        BackendCapability {
            platform: PlatformKind::Windows,
            backend_name: "windows-registry".into(),
            level: SupportLevel::L1,
            available: true,
            needs_helper: false,
            needs_permission: false,
            limitations: vec![
                "UAC secure desktop, sign-in/lock screen, some fullscreen games, remote desktop sessions, and apps that draw their own cursor are not affected.".into(),
                "Windows 11 accessibility pointer color/size settings may override or reset a custom scheme.".into(),
                "Only the current user's HKCU cursor scheme is modified; no administrator rights are required.".into(),
            ],
            supported_roles: RoleId::ALL.to_vec(),
            details: "Writes the 17 cursor roles under HKCU\\Control Panel\\Cursors and calls SystemParametersInfoW(SPI_SETCURSORS).".into(),
        }
    }

    fn snapshot(&self) -> Result<SystemSnapshot, BackendError> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let cursors = hkcu
            .open_subkey_with_flags(CURSORS_KEY, KEY_READ)
            .map_err(|err| BackendError::Platform(format!("open {CURSORS_KEY}: {err}")))?;
        let cursor_values = read_all_values(&cursors)?;
        let pointerforge_schemes = read_pointerforge_schemes(&hkcu)?;
        let accessibility_cursor_size = read_accessibility_cursor_size(&hkcu)?;
        let snapshot = WindowsSnapshot {
            cursor_values,
            pointerforge_schemes,
            accessibility_cursor_size,
        };
        Ok(SystemSnapshot::new(
            PlatformKind::Windows,
            serde_json::to_value(snapshot)?,
        ))
    }

    fn apply(
        &self,
        theme: &Theme,
        options: &ApplyOptions,
        snapshot: &SystemSnapshot,
    ) -> Result<ApplyReport, BackendError> {
        let capability = self.probe();
        if !capability.available {
            return Err(BackendError::Unavailable(capability.details));
        }
        theme
            .validate()
            .map_err(|err| BackendError::InvalidTheme(err.to_string()))?;

        let revision = now_unix_millis().to_string();
        let install_dir = self
            .paths
            .installed_theme_dir(&theme.id)
            .join(&revision)
            .join("win");
        let exported = pf_format::export_cur_ani(theme, &install_dir)
            .map_err(|err| BackendError::Platform(format!("export cursor files: {err}")))?;

        let mut role_paths: BTreeMap<RoleId, PathBuf> = BTreeMap::new();
        for role in theme.roles.keys() {
            let stem = role.windows_file_stem();
            let cur = install_dir.join(format!("{stem}.cur"));
            let ani = install_dir.join(format!("{stem}.ani"));
            if cur.is_file() {
                role_paths.insert(*role, cur);
            } else if ani.is_file() {
                role_paths.insert(*role, ani);
            }
        }
        if role_paths.is_empty() {
            return Err(BackendError::Platform(
                "no cursor files were generated for this theme".into(),
            ));
        }

        let changed = match self.apply_registry(theme, &role_paths, options) {
            Ok(changed) => changed,
            Err(err) => {
                let _ = self.restore(snapshot);
                return Err(err);
            }
        };

        let scheme_name = format!("{SCHEME_PREFIX}{}", theme.name);
        let data = WindowsApplyData {
            role_paths: role_paths
                .iter()
                .map(|(role, path)| {
                    (
                        role.as_str().to_string(),
                        path.to_string_lossy().to_string(),
                    )
                })
                .collect(),
            scheme_name,
            size_px: options.size_px.map(|size| size.clamp(32, 256)),
            install_dir: install_dir.to_string_lossy().to_string(),
        };
        let mut report = ApplyReport {
            backend: capability.backend_name,
            platform: PlatformKind::Windows,
            level: SupportLevel::L1,
            theme_id: theme.id.clone(),
            theme_name: theme.name.clone(),
            installed_paths: exported,
            changed_items: changed,
            warnings: vec![
                "UAC secure desktop, lock screen, games, remote desktop, and custom-drawn cursors are not affected.".into(),
            ],
            requires_restart: false,
            verification: VerifyReport::new(),
            platform_data: serde_json::to_value(&data)?,
            applied_at_unix: now_unix(),
        };
        let verification = self.verify(&report);
        report.verification = verification.clone();
        if !verification.ok {
            let _ = self.restore(snapshot);
            return Err(BackendError::VerificationFailed(format!(
                "{} of {} Windows checks failed",
                verification.checks.iter().filter(|check| !check.ok).count(),
                verification.checks.len()
            )));
        }
        Ok(report)
    }

    fn verify(&self, report: &ApplyReport) -> VerifyReport {
        let mut verify = VerifyReport::new();
        let data: WindowsApplyData = match serde_json::from_value(report.platform_data.clone()) {
            Ok(data) => data,
            Err(err) => return VerifyReport::failed(format!("invalid report data: {err}")),
        };
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let cursors = match hkcu.open_subkey_with_flags(CURSORS_KEY, KEY_READ) {
            Ok(key) => key,
            Err(err) => return VerifyReport::failed(format!("open {CURSORS_KEY}: {err}")),
        };

        for (role_name, path) in &data.role_paths {
            let Some(role) = RoleId::parse(role_name) else {
                verify.push(format!("role {role_name}"), false, "unknown role");
                continue;
            };
            let registry_ok = cursors
                .get_raw_value(role.windows_registry_value())
                .map(|value| decode_utf16(&value.bytes) == *path)
                .unwrap_or(false);
            verify.push(
                format!("registry {}", role.windows_registry_value()),
                registry_ok,
                if registry_ok {
                    path.clone()
                } else {
                    format!("expected {path}")
                },
            );
            let file_ok = PathBuf::from(path).is_file();
            verify.push(
                format!("file {}", role.windows_file_stem()),
                file_ok,
                path.clone(),
            );
        }

        let default_ok = cursors
            .get_raw_value("")
            .map(|value| decode_utf16(&value.bytes) == data.scheme_name)
            .unwrap_or(false);
        verify.push("default scheme name", default_ok, data.scheme_name.clone());

        let source_ok = cursors
            .get_raw_value("Scheme Source")
            .ok()
            .and_then(|value| read_dword(&value.bytes))
            .map(|value| value == 1)
            .unwrap_or(false);
        verify.push("Scheme Source", source_ok, "expected 1 (user scheme)");

        let scheme_ok = hkcu
            .open_subkey_with_flags(SCHEMES_SUBKEY, KEY_READ)
            .ok()
            .and_then(|schemes| schemes.get_raw_value(&data.scheme_name).ok())
            .map(|value| !decode_utf16(&value.bytes).is_empty())
            .unwrap_or(false);
        verify.push("scheme registration", scheme_ok, data.scheme_name.clone());

        if let Some(size) = data.size_px {
            let base_ok = cursors
                .get_raw_value("CursorBaseSize")
                .ok()
                .and_then(|value| read_dword(&value.bytes))
                .map(|value| value == size as u32)
                .unwrap_or(false);
            verify.push("CursorBaseSize", base_ok, format!("expected {size}"));
            let level = cursor_size_level(size);
            let accessibility_ok = hkcu
                .open_subkey_with_flags(ACCESSIBILITY_KEY, KEY_READ)
                .ok()
                .and_then(|key| key.get_raw_value("CursorSize").ok())
                .and_then(|value| read_dword(&value.bytes))
                .map(|value| value == level)
                .unwrap_or(false);
            verify.push(
                "Accessibility CursorSize",
                accessibility_ok,
                format!("expected {level}"),
            );
        }
        verify.finish()
    }

    fn restore(&self, snapshot: &SystemSnapshot) -> Result<(), BackendError> {
        let snapshot: WindowsSnapshot = serde_json::from_value(snapshot.data.clone())
            .map_err(|err| BackendError::Platform(format!("invalid Windows snapshot: {err}")))?;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (cursors, _) = hkcu
            .create_subkey(CURSORS_KEY)
            .map_err(|err| BackendError::Platform(format!("open {CURSORS_KEY}: {err}")))?;

        let snapshot_names: BTreeSet<&str> = snapshot
            .cursor_values
            .iter()
            .map(|value| value.name.as_str())
            .collect();
        for value in &snapshot.cursor_values {
            cursors
                .set_raw_value(&value.name, &raw_value(value.vtype, value.bytes.clone()))
                .map_err(|err| {
                    BackendError::Platform(format!("restore cursor value {}: {err}", value.name))
                })?;
        }
        for name in known_cursor_value_names() {
            if !snapshot_names.contains(name.as_str()) {
                match cursors.delete_value(&name) {
                    Ok(()) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                    Err(err) => {
                        return Err(BackendError::Platform(format!(
                            "delete cursor value {name}: {err}"
                        )));
                    }
                }
            }
        }

        let (schemes, _) = hkcu
            .create_subkey(SCHEMES_SUBKEY)
            .map_err(|err| BackendError::Platform(format!("open {SCHEMES_SUBKEY}: {err}")))?;
        let mut existing_schemes = Vec::new();
        for item in schemes.enum_values() {
            let (name, _) = item?;
            if name.starts_with(SCHEME_PREFIX) {
                existing_schemes.push(name);
            }
        }
        for name in existing_schemes {
            let _ = schemes.delete_value(&name);
        }
        for value in &snapshot.pointerforge_schemes {
            schemes
                .set_raw_value(&value.name, &raw_value(value.vtype, value.bytes.clone()))
                .map_err(|err| {
                    BackendError::Platform(format!("restore scheme {}: {err}", value.name))
                })?;
        }

        let (accessibility, _) = hkcu
            .create_subkey(ACCESSIBILITY_KEY)
            .map_err(|err| BackendError::Platform(format!("open {ACCESSIBILITY_KEY}: {err}")))?;
        match snapshot.accessibility_cursor_size {
            Some(level) => {
                accessibility
                    .set_raw_value("CursorSize", &dword_value(level))
                    .map_err(|err| {
                        BackendError::Platform(format!("restore Accessibility CursorSize: {err}"))
                    })?;
            }
            None => match accessibility.delete_value("CursorSize") {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    return Err(BackendError::Platform(format!(
                        "delete Accessibility CursorSize: {err}"
                    )));
                }
            },
        }

        notify_system_cursors()?;
        self.verify_restored(&snapshot)
    }
}

fn read_all_values(key: &RegKey) -> Result<Vec<RegValueSnapshot>, BackendError> {
    let mut values = Vec::new();
    for item in key.enum_values() {
        let (name, value) = item?;
        values.push(RegValueSnapshot {
            name,
            vtype: reg_type_to_u32(&value.vtype),
            bytes: value.bytes.into_owned(),
        });
    }
    values.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(values)
}

fn read_pointerforge_schemes(hkcu: &RegKey) -> Result<Vec<RegValueSnapshot>, BackendError> {
    let schemes = match hkcu.open_subkey_with_flags(SCHEMES_SUBKEY, KEY_READ) {
        Ok(key) => key,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(BackendError::Platform(format!(
                "open {SCHEMES_SUBKEY}: {err}"
            )));
        }
    };
    let mut values = Vec::new();
    for item in schemes.enum_values() {
        let (name, value) = item?;
        if name.starts_with(SCHEME_PREFIX) {
            values.push(RegValueSnapshot {
                name,
                vtype: reg_type_to_u32(&value.vtype),
                bytes: value.bytes.into_owned(),
            });
        }
    }
    values.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(values)
}

fn read_accessibility_cursor_size(hkcu: &RegKey) -> Result<Option<u32>, BackendError> {
    let key = match hkcu.open_subkey_with_flags(ACCESSIBILITY_KEY, KEY_READ) {
        Ok(key) => key,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(BackendError::Platform(format!(
                "open {ACCESSIBILITY_KEY}: {err}"
            )));
        }
    };
    match key.get_raw_value("CursorSize") {
        Ok(value) => Ok(read_dword(&value.bytes)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(BackendError::Platform(format!(
            "read Accessibility CursorSize: {err}"
        ))),
    }
}

fn known_cursor_value_names() -> Vec<String> {
    let mut names = vec![
        String::new(),
        "Scheme Source".to_string(),
        "CursorBaseSize".to_string(),
    ];
    names.extend(
        RoleId::ALL
            .iter()
            .map(|role| role.windows_registry_value().to_string()),
    );
    names
}

fn build_scheme_string(role_paths: &BTreeMap<RoleId, PathBuf>) -> String {
    RoleId::ALL
        .iter()
        .map(|role| {
            role_paths
                .get(role)
                .map(|path| path.to_string_lossy().to_string())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn cursor_size_level(size: u16) -> u32 {
    let size = size.clamp(32, 256) as u32;
    ((size - 32) / 16 + 1).clamp(1, 15)
}

fn string_value(value: &str, vtype: RegType) -> RegValue<'static> {
    raw_value(reg_type_to_u32(&vtype), utf16_bytes(value))
}

fn dword_value(value: u32) -> RegValue<'static> {
    raw_value(4, value.to_le_bytes().to_vec())
}

fn raw_value(vtype: u32, bytes: Vec<u8>) -> RegValue<'static> {
    RegValue {
        bytes: Cow::Owned(bytes),
        vtype: u32_to_reg_type(vtype),
    }
}

fn utf16_bytes(value: &str) -> Vec<u8> {
    value
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn decode_utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .collect();
    let text = String::from_utf16_lossy(&units);
    text.trim_end_matches('\0').to_string()
}

fn read_dword(bytes: &[u8]) -> Option<u32> {
    let bytes = bytes.get(0..4)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn reg_type_to_u32(vtype: &RegType) -> u32 {
    match vtype {
        RegType::REG_SZ => 1,
        RegType::REG_EXPAND_SZ => 2,
        RegType::REG_BINARY => 3,
        RegType::REG_DWORD => 4,
        RegType::REG_MULTI_SZ => 7,
        RegType::REG_QWORD => 11,
        _ => 0,
    }
}

fn u32_to_reg_type(vtype: u32) -> RegType {
    match vtype {
        1 => RegType::REG_SZ,
        2 => RegType::REG_EXPAND_SZ,
        3 => RegType::REG_BINARY,
        4 => RegType::REG_DWORD,
        7 => RegType::REG_MULTI_SZ,
        11 => RegType::REG_QWORD,
        _ => RegType::REG_NONE,
    }
}

fn notify_system_cursors() -> Result<(), BackendError> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SPI_SETCURSORS, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
        SendMessageTimeoutW, SystemParametersInfoW, WM_SETTINGCHANGE,
    };

    let ok = unsafe {
        SystemParametersInfoW(
            SPI_SETCURSORS,
            0,
            std::ptr::null_mut(),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
    };
    if ok == 0 {
        return Err(BackendError::Platform(format!(
            "SystemParametersInfoW(SPI_SETCURSORS) failed: {}",
            std::io::Error::last_os_error()
        )));
    }

    let parameter = utf16_bytes("Control Panel\\Cursors");
    let mut result: usize = 0;
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            parameter.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            1000,
            &mut result,
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheme_string_has_seventeen_ordered_slots() {
        let mut paths = BTreeMap::new();
        paths.insert(RoleId::Arrow, PathBuf::from("C:\\cursors\\arrow.cur"));
        paths.insert(RoleId::Busy, PathBuf::from("C:\\cursors\\busy.ani"));
        let scheme = build_scheme_string(&paths);
        let parts: Vec<&str> = scheme.split(',').collect();
        assert_eq!(parts.len(), 17);
        assert_eq!(parts[0], "C:\\cursors\\arrow.cur");
        assert_eq!(parts[3], "C:\\cursors\\busy.ani");
        assert!(parts[1].is_empty());
    }

    #[test]
    fn utf16_and_dword_roundtrip() {
        let text = "C:\\Users\\测试\\arrow.cur";
        assert_eq!(decode_utf16(&utf16_bytes(text)), text);
        assert_eq!(read_dword(&dword_value(42).bytes), Some(42));
        assert_eq!(cursor_size_level(32), 1);
        assert_eq!(cursor_size_level(48), 2);
        assert_eq!(cursor_size_level(256), 15);
    }

    #[test]
    fn snapshot_roundtrips_json() {
        let snapshot = WindowsSnapshot {
            cursor_values: vec![RegValueSnapshot {
                name: "Arrow".into(),
                vtype: 2,
                bytes: utf16_bytes("C:\\cursors\\arrow.cur"),
            }],
            pointerforge_schemes: Vec::new(),
            accessibility_cursor_size: Some(1),
        };
        let json = serde_json::to_value(&snapshot).unwrap();
        let parsed: WindowsSnapshot = serde_json::from_value(json).unwrap();
        assert_eq!(parsed.cursor_values[0].name, "Arrow");
        assert_eq!(parsed.accessibility_cursor_size, Some(1));
    }

    #[test]
    fn probe_reports_native_windows_backend() {
        let dir = tempfile::tempdir().unwrap();
        let backend = WindowsBackend::new(AppPaths::at(dir.path()));
        let capability = backend.probe();
        assert!(capability.available);
        assert_eq!(capability.level, SupportLevel::L1);
        assert_eq!(capability.supported_roles.len(), 17);
    }

    #[test]
    fn snapshot_reads_current_user_cursor_key() {
        let dir = tempfile::tempdir().unwrap();
        let backend = WindowsBackend::new(AppPaths::at(dir.path()));
        let snapshot = backend.snapshot().unwrap();
        assert_eq!(snapshot.platform, PlatformKind::Windows);
        let data: WindowsSnapshot = serde_json::from_value(snapshot.data).unwrap();
        assert!(!data.cursor_values.is_empty());
    }
}
