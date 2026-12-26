use std::path::Path;
use std::process::Command;

fn pf(data_dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_pf"))
        .arg("--data-dir")
        .arg(data_dir)
        .args(args)
        .output()
        .expect("run pf")
}

fn pf_json(data_dir: &Path, args: &[&str]) -> serde_json::Value {
    let output = pf(data_dir, args);
    assert!(
        output.status.success(),
        "pf {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("valid json output")
}

#[test]
fn sample_list_export_import_and_delete_workflow() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let out_dir = dir.path().join("export");

    let sample = pf_json(&data_dir, &["--json", "sample"]);
    let theme_id = sample["id"].as_str().unwrap().to_string();
    assert_eq!(theme_id, "com.pointerforge.aurora");
    assert_eq!(sample["role_count"], 4);

    let list = pf_json(&data_dir, &["--json", "list"]);
    assert_eq!(list.as_array().unwrap().len(), 1);

    let exported = pf_json(
        &data_dir,
        &[
            "--json",
            "export",
            &theme_id,
            out_dir.to_str().unwrap(),
            "--format",
            "all",
        ],
    );
    assert!(!exported.as_array().unwrap().is_empty());
    assert!(out_dir.join("theme.pforge").is_file());
    assert!(out_dir.join("win/arrow.cur").is_file());
    assert!(out_dir.join("win/busy.ani").is_file());
    assert!(out_dir.join("xcursor/cursors/left_ptr").is_file());

    let imported = pf_json(
        &data_dir,
        &[
            "--json",
            "import",
            out_dir.join("win/arrow.cur").to_str().unwrap(),
        ],
    );
    assert_eq!(imported["summary"]["role_count"], 1);

    let deleted = pf_json(&data_dir, &["--json", "delete", &theme_id]);
    assert_eq!(deleted["deleted"], theme_id);
    let list = pf_json(&data_dir, &["--json", "list"]);
    assert_eq!(list.as_array().unwrap().len(), 1);
}

#[test]
fn builtins_command_saves_all_builtin_themes() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let builtins = pf_json(&data_dir, &["--json", "builtins"]);
    let list = builtins.as_array().unwrap();
    assert_eq!(list.len(), 6);
    let ids: Vec<&str> = list
        .iter()
        .map(|summary| summary["id"].as_str().unwrap())
        .collect();
    for expected in [
        "com.pointerforge.aurora",
        "com.pointerforge.neon",
        "com.pointerforge.sakura",
        "com.pointerforge.mecha",
        "com.pointerforge.pixel",
        "com.pointerforge.ghost",
    ] {
        assert!(ids.contains(&expected), "missing {expected}");
    }
    let listed = pf_json(&data_dir, &["--json", "list"]);
    assert_eq!(listed.as_array().unwrap().len(), 6);
}

#[test]
fn probe_reports_a_backend() {
    let dir = tempfile::tempdir().unwrap();
    let capability = pf_json(dir.path(), &["--json", "probe"]);
    assert!(capability["backend_name"].is_string());
    assert!(capability["level"].is_string());
    assert!(capability["platform"].is_string());
}

#[test]
fn pending_is_empty_on_a_fresh_data_dir() {
    let dir = tempfile::tempdir().unwrap();
    let output = pf(dir.path(), &["pending"]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("No pending apply"));
}
