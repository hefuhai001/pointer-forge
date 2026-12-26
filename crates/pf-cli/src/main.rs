use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use pf_backends::detect_backend;
use pf_core::AppPaths;
use pf_format::ThemeStore;
use pf_platform::{
    ApplyOptions, ApplyReport, BackendCapability, SystemSnapshot, apply_theme, pending_apply,
    restore_latest,
};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser, Debug)]
#[command(name = "pf", version, about = "PointerForge command-line tool")]
struct Cli {
    /// Override the PointerForge data directory (useful for testing).
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    /// Print machine-readable JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Detect the current platform backend and its capabilities.
    Probe,
    /// List themes in the local library.
    List,
    /// Import a cursor pack, Xcursor theme, image, or .pforge package.
    Import { path: PathBuf },
    /// Create and save the built-in original sample theme.
    Sample,
    /// Create and save all built-in cursor themes.
    Builtins,
    /// Apply a theme from the local library.
    Apply {
        theme_id: String,
        /// Optional cursor base size in pixels.
        #[arg(long)]
        size: Option<u16>,
    },
    /// Restore the most recent pre-apply backup.
    Restore,
    /// Show an unfinished apply transaction, if any.
    Pending,
    /// Export a theme as .pforge, Windows .cur/.ani, and/or Xcursor files.
    Export {
        theme_id: String,
        out_dir: PathBuf,
        /// pforge, win, xcursor, or all.
        #[arg(long, default_value = "all")]
        format: String,
    },
    /// Delete a theme from the local library.
    Delete { theme_id: String },
    /// Print the resolved application data directories.
    Path,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let paths = match cli.data_dir {
        Some(dir) => AppPaths::at(dir),
        None => AppPaths::discover()?,
    };
    paths.ensure()?;
    let store = ThemeStore::open(paths.clone())?;

    match cli.command {
        Commands::Probe => {
            let backend = detect_backend(paths.clone());
            let capability = backend.probe();
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&capability)?);
            } else {
                print_capability(&capability);
            }
        }
        Commands::List => {
            let summaries = store.list()?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&summaries)?);
            } else if summaries.is_empty() {
                println!(
                    "No themes in the library. Run `pf builtins`, `pf sample`, or `pf import <path>`."
                );
            } else {
                println!(
                    "{:<32} {:<24} {:>6} {:>7}  {}",
                    "ID", "NAME", "ROLES", "FRAMES", "ANIMATED"
                );
                for summary in summaries {
                    println!(
                        "{:<32} {:<24} {:>6} {:>7}  {}",
                        summary.id,
                        truncate(&summary.name, 24),
                        summary.role_count,
                        summary.frame_count,
                        if summary.animated { "yes" } else { "no" }
                    );
                }
            }
        }
        Commands::Import { path } => {
            let result = pf_format::import_path(&path)
                .with_context(|| format!("import {}", path.display()))?;
            let summary = store.save(&result.theme)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "summary": summary,
                        "warnings": result.warnings,
                    }))?
                );
            } else {
                println!(
                    "Imported '{}' ({}) with {} roles and {} frames.",
                    summary.name, summary.id, summary.role_count, summary.frame_count
                );
                for warning in &result.warnings {
                    println!("warning: {warning}");
                }
            }
        }
        Commands::Sample => {
            let theme = pf_render::sample_theme();
            let summary = store.save(&theme)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&summary)?);
            } else {
                println!(
                    "Saved sample theme '{}' ({}). Apply it with: pf apply {}",
                    summary.name, summary.id, summary.id
                );
            }
        }
        Commands::Builtins => {
            let mut summaries = Vec::new();
            for theme in pf_render::builtin_themes() {
                summaries.push(store.save(&theme)?);
            }
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&summaries)?);
            } else {
                println!("Saved {} built-in themes:", summaries.len());
                for summary in &summaries {
                    println!("  {} ({})", summary.name, summary.id);
                }
            }
        }
        Commands::Apply { theme_id, size } => {
            let theme = store.load(&theme_id)?;
            let backend = detect_backend(paths.clone());
            let options = ApplyOptions { size_px: size };
            let outcome = apply_theme(backend.as_ref(), &paths, &theme, &options)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "report": outcome.report,
                        "backup_path": outcome.backup_path,
                    }))?
                );
            } else {
                print_report(&outcome.report);
                println!("Backup: {}", outcome.backup_path.display());
            }
        }
        Commands::Restore => {
            let backend = detect_backend(paths.clone());
            let snapshot = restore_latest(backend.as_ref(), &paths)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&snapshot)?);
            } else {
                print_snapshot(&snapshot);
                println!("Restored the most recent pre-apply backup.");
            }
        }
        Commands::Pending => {
            let pending = pending_apply(&paths)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&pending)?);
            } else if let Some(pending) = pending {
                println!(
                    "Unfinished apply: theme '{}' ({}) via {} at phase '{}'. Run `pf restore` to roll back.",
                    pending.theme_name, pending.theme_id, pending.backend, pending.phase
                );
            } else {
                println!("No pending apply transaction.");
            }
        }
        Commands::Export {
            theme_id,
            out_dir,
            format,
        } => {
            let theme = store.load(&theme_id)?;
            std::fs::create_dir_all(&out_dir)?;
            let format = format.to_ascii_lowercase();
            let mut written = Vec::new();
            if format == "all" || format == "pforge" {
                let path = out_dir.join("theme.pforge");
                pf_format::export_pforge(&theme, &path)?;
                written.push(path);
            }
            if format == "all" || format == "win" {
                let dir = out_dir.join("win");
                let files = pf_format::export_cur_ani(&theme, &dir)?;
                written.extend(files);
            }
            if format == "all" || format == "xcursor" {
                let dir = out_dir.join("xcursor");
                let name = format!("pforge-{}", theme.id.replace('.', "-"));
                pf_format::export_xcursor_theme(&theme, &dir, &name)?;
                written.push(dir);
            }
            if !matches!(format.as_str(), "all" | "pforge" | "win" | "xcursor") {
                anyhow::bail!(
                    "unknown export format '{format}' (use pforge, win, xcursor, or all)"
                );
            }
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&written)?);
            } else {
                println!("Exported {} item(s):", written.len());
                for path in written {
                    println!("  {}", path.display());
                }
            }
        }
        Commands::Delete { theme_id } => {
            store.delete(&theme_id)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({ "deleted": theme_id }))?
                );
            } else {
                println!("Deleted theme '{theme_id}'.");
            }
        }
        Commands::Path => {
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "root": paths.root(),
                        "config": paths.config_root(),
                    }))?
                );
            } else {
                println!("Data:   {}", paths.root().display());
                println!("Config: {}", paths.config_root().display());
            }
        }
    }
    Ok(())
}

fn print_capability(capability: &BackendCapability) {
    println!("Platform:    {}", capability.platform.display_name());
    println!("Backend:     {}", capability.backend_name);
    println!(
        "Level:       {} ({})",
        capability.level.label(),
        capability.level.description()
    );
    println!("Available:   {}", capability.available);
    println!("Details:     {}", capability.details);
    if capability.needs_helper {
        println!("Helper:      required");
    }
    if capability.needs_permission {
        println!("Permission:  required");
    }
    if !capability.limitations.is_empty() {
        println!("Limitations:");
        for limitation in &capability.limitations {
            println!("  - {limitation}");
        }
    }
}

fn print_report(report: &ApplyReport) {
    println!(
        "Applied '{}' ({}) via {}.",
        report.theme_name, report.theme_id, report.backend
    );
    println!("Level: {}", report.level.label());
    println!("Changed items:");
    for item in &report.changed_items {
        println!("  - {item}");
    }
    if report.requires_restart {
        println!("Note: some apps may need a restart or re-login.");
    }
    for warning in &report.warnings {
        println!("warning: {warning}");
    }
    println!(
        "Verification: {}",
        if report.verification.ok {
            "passed"
        } else {
            "FAILED"
        }
    );
    for check in &report.verification.checks {
        println!(
            "  [{}] {}: {}",
            if check.ok { "ok" } else { "FAIL" },
            check.name,
            check.detail
        );
    }
}

fn print_snapshot(snapshot: &SystemSnapshot) {
    println!(
        "Snapshot platform: {} (created at unix {})",
        snapshot.platform.display_name(),
        snapshot.created_at_unix
    );
}

fn truncate(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        value.to_string()
    } else {
        let mut out: String = value.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}
