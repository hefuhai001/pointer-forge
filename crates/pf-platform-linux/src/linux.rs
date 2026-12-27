use crate::common::{
    DesktopKind, SessionKind, detect_desktop_from, detect_session_from, parse_gsettings_string,
    parse_gsettings_u32, sanitize_theme_name,
};
use pf_core::{AppPaths, RoleId, Theme};
use pf_platform::{
    ApplyOptions, ApplyReport, BackendCapability, BackendError, CursorBackend, PlatformKind,
    SupportLevel, SystemSnapshot, VerifyReport, now_unix,
};
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Serialize, Deserialize)]
struct LinuxSnapshot {
    session: SessionKind,
    desktop: DesktopKind,
    previous_theme: Option<String>,
    previous_size: Option<u32>,
    existing_pointerforge_dirs: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct LinuxApplyData {
    theme_id: String,
    theme_name: String,
    theme_dir: String,
    session: SessionKind,
    desktop: DesktopKind,
    size_px: u32,
    adapter_applied: bool,
}

#[derive(Debug)]
struct AdapterOutcome {
    applied: bool,
    warnings: Vec<String>,
}

pub struct LinuxBackend {
    _paths: AppPaths,
}

impl LinuxBackend {
    pub fn new(paths: AppPaths) -> Self {
        Self { _paths: paths }
    }

    fn session(&self) -> SessionKind {
        detect_session_from(
            std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
            std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
            std::env::var("DISPLAY").ok().as_deref(),
        )
    }

    fn desktop(&self) -> DesktopKind {
        detect_desktop_from(std::env::var("XDG_CURRENT_DESKTOP").ok().as_deref())
    }

    fn platform(&self) -> PlatformKind {
        match self.session() {
            SessionKind::X11 => PlatformKind::LinuxX11,
            SessionKind::Wayland => PlatformKind::LinuxWayland,
            SessionKind::Unknown => PlatformKind::Unknown,
        }
    }

    fn apply_adapter(
        &self,
        desktop: DesktopKind,
        theme_name: &str,
        size: u32,
    ) -> Result<AdapterOutcome, BackendError> {
        let size_string = size.to_string();
        match desktop {
            DesktopKind::Gnome => {
                run_command(
                    "gsettings",
                    &[
                        "set",
                        "org.gnome.desktop.interface",
                        "cursor-theme",
                        theme_name,
                    ],
                )?;
                run_command(
                    "gsettings",
                    &[
                        "set",
                        "org.gnome.desktop.interface",
                        "cursor-size",
                        size_string.as_str(),
                    ],
                )?;
                Ok(AdapterOutcome {
                    applied: true,
                    warnings: Vec::new(),
                })
            }
            DesktopKind::Kde => {
                if run_command(
                    "plasma-apply-cursortheme",
                    &[theme_name, "--size", size_string.as_str()],
                )
                .is_ok()
                {
                    return Ok(AdapterOutcome {
                        applied: true,
                        warnings: vec![
                            "KDE Plasma may require a restart or re-login for all apps to use the new cursor theme.".into(),
                        ],
                    });
                }
                let mut last_error = None;
                for program in ["kwriteconfig6", "kwriteconfig5"] {
                    let theme_result = run_command(
                        program,
                        &[
                            "--file",
                            "kcminputrc",
                            "--group",
                            "Mouse",
                            "--key",
                            "cursorTheme",
                            theme_name,
                        ],
                    );
                    let size_result = run_command(
                        program,
                        &[
                            "--file",
                            "kcminputrc",
                            "--group",
                            "Mouse",
                            "--key",
                            "cursorSize",
                            size_string.as_str(),
                        ],
                    );
                    match (theme_result, size_result) {
                        (Ok(_), Ok(_)) => {
                            return Ok(AdapterOutcome {
                                applied: true,
                                warnings: vec![
                                    "KDE Plasma may require a restart or re-login for all apps to use the new cursor theme.".into(),
                                ],
                            });
                        }
                        (Err(err), _) | (_, Err(err)) => last_error = Some(err),
                    }
                }
                Err(last_error.unwrap_or_else(|| {
                    BackendError::Platform("no KDE cursor configuration tool is available".into())
                }))
            }
            DesktopKind::Xfce => {
                run_command(
                    "xfconf-query",
                    &[
                        "-c",
                        "xsettings",
                        "-p",
                        "/Gtk/CursorThemeName",
                        "-s",
                        theme_name,
                    ],
                )?;
                run_command(
                    "xfconf-query",
                    &[
                        "-c",
                        "xsettings",
                        "-p",
                        "/Gtk/CursorThemeSize",
                        "-s",
                        size_string.as_str(),
                    ],
                )?;
                Ok(AdapterOutcome {
                    applied: true,
                    warnings: Vec::new(),
                })
            }
            DesktopKind::Sway => run_command(
                "swaymsg",
                &[
                    "seat",
                    "seat0",
                    "xcursor_theme",
                    theme_name,
                    size_string.as_str(),
                ],
            )
            .map(|_| AdapterOutcome {
                applied: true,
                warnings: vec![
                    "Sway may need a config reload and running apps may need a restart.".into(),
                ],
            })
            .map_err(|err| {
                BackendError::Platform(format!(
                    "could not update Sway automatically: {err}; add 'seat seat0 xcursor_theme {theme_name} {size}' to your Sway config"
                ))
            }),
            DesktopKind::Hyprland => run_command(
                "hyprctl",
                &["setcursor", theme_name, size_string.as_str()],
            )
            .map(|_| AdapterOutcome {
                applied: true,
                warnings: vec![
                    "Hyprland may require restarting apps to pick up the new cursor theme.".into(),
                ],
            })
            .map_err(|err| {
                BackendError::Platform(format!(
                    "could not update Hyprland automatically: {err}; run 'hyprctl setcursor {theme_name} {size}' manually"
                ))
            }),
            DesktopKind::Other => Err(BackendError::Unavailable(
                "the detected desktop environment has no supported cursor adapter".into(),
            )),
        }
    }

    fn read_previous_theme(&self, desktop: DesktopKind) -> Option<String> {
        match desktop {
            DesktopKind::Gnome => try_command(
                "gsettings",
                &["get", "org.gnome.desktop.interface", "cursor-theme"],
            )
            .and_then(|output| parse_gsettings_string(&output)),
            DesktopKind::Kde => try_command(
                "kreadconfig6",
                &[
                    "--file",
                    "kcminputrc",
                    "--group",
                    "Mouse",
                    "--key",
                    "cursorTheme",
                ],
            )
            .or_else(|| {
                try_command(
                    "kreadconfig5",
                    &[
                        "--file",
                        "kcminputrc",
                        "--group",
                        "Mouse",
                        "--key",
                        "cursorTheme",
                    ],
                )
            })
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty()),
            DesktopKind::Xfce => try_command(
                "xfconf-query",
                &["-c", "xsettings", "-p", "/Gtk/CursorThemeName"],
            )
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty()),
            DesktopKind::Sway => try_command("swaymsg", &["-t", "get_seats", "-r"])
                .and_then(|output| parse_sway_seat_string(&output, "xcursor_theme")),
            DesktopKind::Hyprland => try_command("hyprctl", &["getoption", "cursor:theme", "-j"])
                .and_then(|output| parse_hypr_string_option(&output)),
            DesktopKind::Other => None,
        }
    }

    fn read_previous_size(&self, desktop: DesktopKind) -> Option<u32> {
        match desktop {
            DesktopKind::Gnome => try_command(
                "gsettings",
                &["get", "org.gnome.desktop.interface", "cursor-size"],
            )
            .and_then(|output| parse_gsettings_u32(&output)),
            DesktopKind::Kde => try_command(
                "kreadconfig6",
                &[
                    "--file",
                    "kcminputrc",
                    "--group",
                    "Mouse",
                    "--key",
                    "cursorSize",
                ],
            )
            .or_else(|| {
                try_command(
                    "kreadconfig5",
                    &[
                        "--file",
                        "kcminputrc",
                        "--group",
                        "Mouse",
                        "--key",
                        "cursorSize",
                    ],
                )
            })
            .and_then(|value| value.trim().parse::<u32>().ok()),
            DesktopKind::Xfce => try_command(
                "xfconf-query",
                &["-c", "xsettings", "-p", "/Gtk/CursorThemeSize"],
            )
            .and_then(|value| value.trim().parse::<u32>().ok()),
            DesktopKind::Sway => try_command("swaymsg", &["-t", "get_seats", "-r"])
                .and_then(|output| parse_sway_seat_u32(&output, "xcursor_size")),
            DesktopKind::Hyprland => try_command("hyprctl", &["getoption", "cursor:size", "-j"])
                .and_then(|output| parse_hypr_integer_option(&output)),
            DesktopKind::Other => None,
        }
    }

    fn data_home(&self) -> Result<PathBuf, BackendError> {
        if let Some(value) = std::env::var_os("XDG_DATA_HOME") {
            if !value.is_empty() {
                return Ok(PathBuf::from(value));
            }
        }
        let home = std::env::var_os("HOME")
            .ok_or_else(|| BackendError::Platform("HOME is not set".into()))?;
        Ok(PathBuf::from(home).join(".local").join("share"))
    }

    fn icons_dir(&self) -> Result<PathBuf, BackendError> {
        Ok(self.data_home()?.join("icons"))
    }

    fn theme_dir(&self, theme_name: &str) -> Result<PathBuf, BackendError> {
        Ok(self.icons_dir()?.join(theme_name))
    }

    fn existing_pointerforge_dirs(&self) -> Vec<String> {
        let Ok(icons) = self.icons_dir() else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(icons) else {
            return Vec::new();
        };
        let mut dirs = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.join(".pointerforge").is_file() {
                if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                    dirs.push(name.to_string());
                }
            }
        }
        dirs.sort();
        dirs
    }

    fn verify_adapter(
        &self,
        desktop: DesktopKind,
        theme_name: &str,
        size: u32,
        verify: &mut VerifyReport,
    ) {
        match desktop {
            DesktopKind::Gnome => {
                let theme_ok = try_command(
                    "gsettings",
                    &["get", "org.gnome.desktop.interface", "cursor-theme"],
                )
                .and_then(|output| parse_gsettings_string(&output))
                .map(|value| value == theme_name)
                .unwrap_or(false);
                verify.push(
                    "GNOME cursor-theme",
                    theme_ok,
                    format!("expected {theme_name}"),
                );
                let size_ok = try_command(
                    "gsettings",
                    &["get", "org.gnome.desktop.interface", "cursor-size"],
                )
                .and_then(|output| parse_gsettings_u32(&output))
                .map(|value| value == size)
                .unwrap_or(false);
                verify.push("GNOME cursor-size", size_ok, format!("expected {size}"));
            }
            DesktopKind::Kde => {
                let theme_ok = try_command(
                    "kreadconfig6",
                    &[
                        "--file",
                        "kcminputrc",
                        "--group",
                        "Mouse",
                        "--key",
                        "cursorTheme",
                    ],
                )
                .or_else(|| {
                    try_command(
                        "kreadconfig5",
                        &[
                            "--file",
                            "kcminputrc",
                            "--group",
                            "Mouse",
                            "--key",
                            "cursorTheme",
                        ],
                    )
                })
                .map(|value| value.trim() == theme_name)
                .unwrap_or(false);
                verify.push(
                    "KDE cursorTheme",
                    theme_ok,
                    format!("expected {theme_name}"),
                );
            }
            DesktopKind::Xfce => {
                let theme_ok = try_command(
                    "xfconf-query",
                    &["-c", "xsettings", "-p", "/Gtk/CursorThemeName"],
                )
                .map(|value| value.trim() == theme_name)
                .unwrap_or(false);
                verify.push(
                    "Xfce CursorThemeName",
                    theme_ok,
                    format!("expected {theme_name}"),
                );
            }
            DesktopKind::Sway | DesktopKind::Hyprland => {
                let current_theme = self.read_previous_theme(desktop);
                let theme_ok = current_theme.as_deref() == Some(theme_name);
                verify.push(
                    format!("{} cursor theme", desktop.display_name()),
                    theme_ok,
                    current_theme
                        .unwrap_or_else(|| format!("expected {theme_name}, but read-back failed")),
                );
                let current_size = self.read_previous_size(desktop);
                let size_ok = current_size == Some(size);
                verify.push(
                    format!("{} cursor size", desktop.display_name()),
                    size_ok,
                    current_size
                        .map(|value| value.to_string())
                        .unwrap_or_else(|| format!("expected {size}, but read-back failed")),
                );
            }
            DesktopKind::Other => {
                verify.push(
                    "desktop adapter",
                    false,
                    "the desktop environment has no supported cursor adapter",
                );
            }
        }
    }
}

impl CursorBackend for LinuxBackend {
    fn probe(&self) -> BackendCapability {
        let session = self.session();
        let desktop = self.desktop();
        let platform = self.platform();
        let mut capability = match session {
            SessionKind::Unknown => BackendCapability {
                platform: PlatformKind::Unknown,
                backend_name: "linux-xcursor".into(),
                level: SupportLevel::L3,
                available: false,
                needs_helper: false,
                needs_permission: false,
                limitations: vec!["No X11 or Wayland session was detected.".into()],
                supported_roles: Vec::new(),
                details: "Run PointerForge inside a graphical Linux session.".into(),
            },
            SessionKind::X11 => BackendCapability {
                platform,
                backend_name: "linux-xcursor".into(),
                level: SupportLevel::L1,
                available: true,
                needs_helper: false,
                needs_permission: false,
                limitations: vec![
                    "Xcursor themes are loaded when apps start; already-running apps may need a restart.".into(),
                    "Flatpak/Snap apps may not see themes installed under ~/.local/share/icons.".into(),
                ],
                supported_roles: RoleId::ALL.to_vec(),
                details: format!(
                    "Installs an Xcursor theme under ~/.local/share/icons and applies it through {}.",
                    desktop.display_name()
                ),
            },
            SessionKind::Wayland => BackendCapability {
                platform,
                backend_name: "linux-xcursor".into(),
                level: SupportLevel::L2,
                available: true,
                needs_helper: false,
                needs_permission: false,
                limitations: vec![
                    "Wayland compositors own the cursor; PointerForge installs an Xcursor theme and requests a compositor setting.".into(),
                    "Some apps need a restart or re-login; global takeover or overlay is not supported on Wayland.".into(),
                    "Flatpak/Snap apps may not see themes installed under ~/.local/share/icons.".into(),
                ],
                supported_roles: RoleId::ALL.to_vec(),
                details: format!(
                    "Installs an Xcursor theme and applies it through {} on Wayland.",
                    desktop.display_name()
                ),
            },
        };
        if matches!(desktop, DesktopKind::Other) && !matches!(session, SessionKind::Unknown) {
            capability.level = SupportLevel::L3;
            capability.available = false;
            capability.limitations.push(
                "The detected desktop environment has no supported cursor adapter; system application is disabled.".into(),
            );
            capability.details =
                "PointerForge can export themes, but cannot apply them to this desktop environment."
                    .into();
        }
        capability
    }

    fn snapshot(&self) -> Result<SystemSnapshot, BackendError> {
        let session = self.session();
        let desktop = self.desktop();
        // A timed-out read must not become an unusable rollback snapshot.
        let previous_theme = self.read_previous_theme(desktop).ok_or_else(|| {
            BackendError::Platform(format!(
                "could not read the current {} cursor theme",
                desktop.display_name()
            ))
        })?;
        let previous_size = self.read_previous_size(desktop).ok_or_else(|| {
            BackendError::Platform(format!(
                "could not read the current {} cursor size",
                desktop.display_name()
            ))
        })?;
        let snapshot = LinuxSnapshot {
            session,
            desktop,
            previous_theme: Some(previous_theme),
            previous_size: Some(previous_size),
            existing_pointerforge_dirs: self.existing_pointerforge_dirs(),
        };
        Ok(SystemSnapshot::new(
            self.platform(),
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

        let theme_name = sanitize_theme_name(&theme.id);
        let target_dir = self.theme_dir(&theme_name)?;
        remove_owned_theme_dir(&target_dir, &theme.id)?;
        if let Some(parent) = target_dir.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if let Err(err) = pf_format::write_xcursor_theme(theme, &target_dir, &theme_name) {
            let _ = std::fs::remove_dir_all(&target_dir);
            return Err(BackendError::Platform(format!(
                "install Xcursor theme: {err}"
            )));
        }

        let size = options.size_px.unwrap_or(32).clamp(16, 128) as u32;
        let desktop = self.desktop();
        let outcome = match self.apply_adapter(desktop, &theme_name, size) {
            Ok(outcome) => outcome,
            Err(err) => {
                let _ = std::fs::remove_dir_all(&target_dir);
                return Err(err);
            }
        };

        let data = LinuxApplyData {
            theme_id: theme.id.clone(),
            theme_name: theme_name.clone(),
            theme_dir: target_dir.to_string_lossy().to_string(),
            session: self.session(),
            desktop,
            size_px: size,
            adapter_applied: outcome.applied,
        };
        let mut warnings = outcome.warnings;
        warnings.push(
            "Some already-running apps may keep the old cursor until restarted or until you log in again."
                .into(),
        );
        let mut report = ApplyReport {
            backend: capability.backend_name,
            platform: self.platform(),
            level: capability.level,
            theme_id: theme.id.clone(),
            theme_name: theme.name.clone(),
            installed_paths: vec![target_dir.clone()],
            changed_items: vec![
                format!("theme directory {}", target_dir.display()),
                format!("desktop adapter {}", desktop.display_name()),
            ],
            warnings,
            requires_restart: true,
            verification: VerifyReport::new(),
            platform_data: serde_json::to_value(&data)?,
            applied_at_unix: now_unix(),
        };
        let verification = self.verify(&report);
        report.verification = verification.clone();
        if !verification.ok {
            let _ = self.restore(snapshot);
            return Err(BackendError::VerificationFailed(format!(
                "{} of {} Linux checks failed",
                verification.checks.iter().filter(|check| !check.ok).count(),
                verification.checks.len()
            )));
        }
        Ok(report)
    }

    fn verify(&self, report: &ApplyReport) -> VerifyReport {
        let mut verify = VerifyReport::new();
        let data: LinuxApplyData = match serde_json::from_value(report.platform_data.clone()) {
            Ok(data) => data,
            Err(err) => return VerifyReport::failed(format!("invalid report data: {err}")),
        };
        let theme_dir = PathBuf::from(&data.theme_dir);
        verify.push(
            "Xcursor primary cursor",
            theme_dir.join("cursors").join("left_ptr").is_file(),
            theme_dir
                .join("cursors")
                .join("left_ptr")
                .display()
                .to_string(),
        );
        verify.push(
            "Xcursor index.theme",
            theme_dir.join("index.theme").is_file(),
            theme_dir.join("index.theme").display().to_string(),
        );
        let marker_ok = std::fs::read_to_string(theme_dir.join(".pointerforge"))
            .map(|value| value == data.theme_id)
            .unwrap_or(false);
        verify.push(
            "PointerForge ownership marker",
            marker_ok,
            data.theme_dir.clone(),
        );
        if data.adapter_applied {
            self.verify_adapter(data.desktop, &data.theme_name, data.size_px, &mut verify);
        } else {
            verify.push(
                "desktop adapter",
                false,
                "the desktop setting was not applied; no active theme is reported",
            );
        }
        verify.finish()
    }

    fn restore(&self, snapshot: &SystemSnapshot) -> Result<(), BackendError> {
        let snapshot: LinuxSnapshot = serde_json::from_value(snapshot.data.clone())
            .map_err(|err| BackendError::Platform(format!("invalid Linux snapshot: {err}")))?;
        let adapter_desktop = matches!(
            snapshot.desktop,
            DesktopKind::Gnome
                | DesktopKind::Kde
                | DesktopKind::Xfce
                | DesktopKind::Sway
                | DesktopKind::Hyprland
        );
        let previous_theme = if adapter_desktop {
            Some(snapshot.previous_theme.as_deref().ok_or_else(|| {
                BackendError::Platform(format!(
                    "cannot restore {} because its previous cursor theme could not be read",
                    snapshot.desktop.display_name()
                ))
            })?)
        } else {
            None
        };
        let previous_size = if matches!(snapshot.desktop, DesktopKind::Sway | DesktopKind::Hyprland)
        {
            Some(snapshot.previous_size.ok_or_else(|| {
                BackendError::Platform(format!(
                    "cannot restore {} because its previous cursor size could not be read",
                    snapshot.desktop.display_name()
                ))
            })?)
        } else {
            snapshot.previous_size
        };

        if let Some(previous_theme) = previous_theme {
            let size = previous_size.unwrap_or(32);
            self.apply_adapter(snapshot.desktop, previous_theme, size)?;
            verify_adapter_state(self, snapshot.desktop, previous_theme, size)?;
        }

        let existing: std::collections::BTreeSet<&str> = snapshot
            .existing_pointerforge_dirs
            .iter()
            .map(String::as_str)
            .collect();
        let icons_dir = self.icons_dir()?;
        if icons_dir.is_dir() {
            for entry in std::fs::read_dir(&icons_dir)? {
                let entry = entry?;
                let path = entry.path();
                if !path.is_dir() || !path.join(".pointerforge").is_file() {
                    continue;
                }
                let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                if !existing.contains(name) {
                    std::fs::remove_dir_all(&path)?;
                }
            }
        }
        Ok(())
    }
}

fn remove_owned_theme_dir(target_dir: &Path, theme_id: &str) -> Result<(), BackendError> {
    if !target_dir.exists() {
        return Ok(());
    }
    let marker = target_dir.join(".pointerforge");
    let owner = std::fs::read_to_string(&marker).map_err(|err| {
        BackendError::Platform(format!(
            "read PointerForge ownership marker {}: {err}",
            marker.display()
        ))
    })?;
    if owner.trim() != theme_id {
        return Err(BackendError::Platform(format!(
            "{} is owned by a different PointerForge theme",
            target_dir.display()
        )));
    }
    std::fs::remove_dir_all(target_dir)?;
    Ok(())
}

fn verify_adapter_state(
    backend: &LinuxBackend,
    desktop: DesktopKind,
    expected_theme: &str,
    expected_size: u32,
) -> Result<(), BackendError> {
    let actual_theme = backend.read_previous_theme(desktop).ok_or_else(|| {
        BackendError::Platform(format!(
            "could not read back the restored {} cursor theme",
            desktop.display_name()
        ))
    })?;
    if actual_theme != expected_theme {
        return Err(BackendError::Platform(format!(
            "{} cursor theme read-back was '{actual_theme}', expected '{expected_theme}'",
            desktop.display_name()
        )));
    }
    let actual_size = backend.read_previous_size(desktop).ok_or_else(|| {
        BackendError::Platform(format!(
            "could not read back the restored {} cursor size",
            desktop.display_name()
        ))
    })?;
    if actual_size != expected_size {
        return Err(BackendError::Platform(format!(
            "{} cursor size read-back was {actual_size}, expected {expected_size}",
            desktop.display_name()
        )));
    }
    Ok(())
}

fn run_command(program: &str, args: &[&str]) -> Result<String, BackendError> {
    run_command_with_timeout(program, args, COMMAND_TIMEOUT)
}

fn run_command_with_timeout(
    program: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<String, BackendError> {
    // Pipes can fill before exit, or remain open in a desktop helper's descendants.
    let stdout = tempfile::tempfile()?;
    let stderr = tempfile::tempfile()?;
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        .spawn()
        .map_err(|err| BackendError::Platform(format!("{program}: {err}")))?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        let error = match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
                continue;
            }
            Ok(None) => format!("{program} timed out after {} ms", timeout.as_millis()),
            Err(err) => format!("{program}: {err}"),
        };
        let _ = child.kill();
        let _ = child.wait();
        return Err(BackendError::Platform(error));
    };

    const MAX_OUTPUT: u64 = 1024 * 1024;
    let mut stream = if status.success() { stdout } else { stderr };
    stream.rewind()?;
    let mut bytes = Vec::new();
    stream.take(MAX_OUTPUT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_OUTPUT {
        return Err(BackendError::Platform(format!(
            "{program} output exceeds {MAX_OUTPUT} bytes"
        )));
    }
    let output = String::from_utf8_lossy(&bytes);
    if !status.success() {
        return Err(BackendError::Platform(format!(
            "{program} exited with {status}: {}",
            output.trim()
        )));
    }
    Ok(output.trim().to_string())
}

fn try_command(program: &str, args: &[&str]) -> Option<String> {
    run_command(program, args).ok()
}

fn parse_sway_seat(output: &str) -> Option<serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(output)
        .ok()?
        .as_array()?
        .iter()
        .find(|seat| seat.get("name").and_then(serde_json::Value::as_str) == Some("seat0"))
        .cloned()
}

fn parse_sway_seat_string(output: &str, key: &str) -> Option<String> {
    let value = parse_sway_seat(output)?
        .get(key)?
        .as_str()?
        .trim()
        .to_string();
    (!value.is_empty()).then_some(value)
}

fn parse_sway_seat_u32(output: &str, key: &str) -> Option<u32> {
    let seat = parse_sway_seat(output)?;
    let value = seat.get(key)?;
    value
        .as_u64()
        .and_then(|value| u32::try_from(value).ok())
        .or_else(|| value.as_str()?.trim().parse::<u32>().ok())
}

fn parse_hypr_option(output: &str) -> Option<serde_json::Value> {
    serde_json::from_str(output).ok()
}

fn parse_hypr_string_option(output: &str) -> Option<String> {
    let value = parse_hypr_option(output)?
        .get("str")
        .and_then(serde_json::Value::as_str)?
        .trim()
        .to_string();
    (!value.is_empty()).then_some(value)
}

fn parse_hypr_integer_option(output: &str) -> Option<u32> {
    let option = parse_hypr_option(output)?;
    let value = option.get("int")?;
    value
        .as_i64()
        .and_then(|value| u32::try_from(value).ok())
        .or_else(|| value.as_str()?.trim().parse::<u32>().ok())
}

#[allow(dead_code)]
fn path_is_inside(path: &Path, root: &Path) -> bool {
    path.starts_with(root)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pf_core::AppPaths;

    #[test]
    fn refuses_to_remove_theme_owned_by_another_id() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("pforge-collision");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join(".pointerforge"), "com.example.first").unwrap();

        let error = remove_owned_theme_dir(&target, "com-example-first").unwrap_err();
        assert!(error.to_string().contains("owned by a different"));
        assert!(target.is_dir());
    }

    #[test]
    fn unsupported_desktop_adapter_returns_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LinuxBackend::new(AppPaths::at(dir.path()));
        let error = backend
            .apply_adapter(DesktopKind::Other, "pforge-test", 32)
            .unwrap_err();
        assert!(matches!(error, BackendError::Unavailable(_)));
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn command_timeout_kills_a_stuck_process() {
        #[cfg(unix)]
        let (program, args) = ("sleep", &["5"]);
        #[cfg(windows)]
        let (program, args) = (
            "cmd.exe",
            &["/d", "/c", "for /L %i in (1,1,10000000) do @rem wait"],
        );
        let started = Instant::now();
        let error = run_command_with_timeout(program, args, Duration::from_millis(50)).unwrap_err();
        assert!(error.to_string().contains("timed out"));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn large_command_output_does_not_block_exit() {
        #[cfg(unix)]
        let output = run_command("sh", &["-c", "printf '%0200000d' 1"]);
        #[cfg(windows)]
        let output = run_command(
            "cmd.exe",
            &[
                "/d",
                "/c",
                "for /L %i in (1,1,5000) do @echo 012345678901234567890123456789",
            ],
        );
        assert!(output.unwrap().len() > 128 * 1024);
    }

    #[test]
    fn parses_sway_cursor_settings_from_seat_zero() {
        let output = r#"[{"name":"seat0","xcursor_theme":"Adwaita","xcursor_size":24}]"#;
        assert_eq!(
            parse_sway_seat_string(output, "xcursor_theme").as_deref(),
            Some("Adwaita")
        );
        assert_eq!(parse_sway_seat_u32(output, "xcursor_size"), Some(24));
        assert!(
            parse_sway_seat_string(
                r#"[{"name":"seat1","xcursor_theme":"Other"}]"#,
                "xcursor_theme"
            )
            .is_none()
        );
    }

    #[test]
    fn parses_hyprland_cursor_settings() {
        assert_eq!(
            parse_hypr_string_option(r#"{"str":"Breeze","set":true}"#).as_deref(),
            Some("Breeze")
        );
        assert_eq!(
            parse_hypr_integer_option(r#"{"int":32,"set":true}"#),
            Some(32)
        );
    }

    #[test]
    fn restore_rejects_sway_snapshot_without_previous_settings() {
        let dir = tempfile::tempdir().unwrap();
        let backend = LinuxBackend::new(AppPaths::at(dir.path()));
        let snapshot = SystemSnapshot::new(
            PlatformKind::LinuxWayland,
            serde_json::to_value(LinuxSnapshot {
                session: SessionKind::Wayland,
                desktop: DesktopKind::Sway,
                previous_theme: None,
                previous_size: None,
                existing_pointerforge_dirs: Vec::new(),
            })
            .unwrap(),
        );

        let error = backend.restore(&snapshot).unwrap_err();
        assert!(error.to_string().contains("cannot restore Sway"));
    }

    #[test]
    fn an_unapplied_desktop_adapter_cannot_verify_successfully() {
        let dir = tempfile::tempdir().unwrap();
        let theme_dir = dir.path().join("pforge-test");
        std::fs::create_dir_all(theme_dir.join("cursors")).unwrap();
        std::fs::write(theme_dir.join("cursors/left_ptr"), b"cursor").unwrap();
        std::fs::write(theme_dir.join("index.theme"), b"[Icon Theme]").unwrap();
        std::fs::write(theme_dir.join(".pointerforge"), "com.example.test").unwrap();

        let backend = LinuxBackend::new(AppPaths::at(dir.path()));
        let data = LinuxApplyData {
            theme_id: "com.example.test".into(),
            theme_name: "pforge-test".into(),
            theme_dir: theme_dir.to_string_lossy().into_owned(),
            session: SessionKind::Wayland,
            desktop: DesktopKind::Other,
            size_px: 32,
            adapter_applied: false,
        };
        let report = ApplyReport {
            backend: "linux-xcursor".into(),
            platform: PlatformKind::LinuxWayland,
            level: SupportLevel::L2,
            theme_id: data.theme_id.clone(),
            theme_name: "Test".into(),
            installed_paths: vec![theme_dir],
            changed_items: Vec::new(),
            warnings: Vec::new(),
            requires_restart: false,
            verification: VerifyReport::new(),
            platform_data: serde_json::to_value(data).unwrap(),
            applied_at_unix: now_unix(),
        };

        let verification = backend.verify(&report);
        assert!(!verification.ok);
        assert!(
            verification
                .checks
                .iter()
                .any(|check| check.name == "desktop adapter" && !check.ok)
        );
    }
}
