use std::process::Command;

#[test]
fn cli_lists_presets_rejects_bad_arguments_and_exports_a_run() {
    let bin = env!("CARGO_BIN_EXE_radar-run");
    let listed = Command::new(bin).arg("list").output().unwrap();
    assert!(listed.status.success());
    assert_eq!(
        String::from_utf8(listed.stdout).unwrap().lines().count(),
        16
    );
    for args in [
        vec!["scenario", "unknown"],
        vec!["seeds", "clean-single", "--seeds", "1"],
        vec!["suite", "--seeds", "1"],
        vec!["scenario", "clean-single", "--output"],
    ] {
        assert_eq!(
            Command::new(bin).args(args).output().unwrap().status.code(),
            Some(1)
        );
    }
    let path = std::env::temp_dir().join(format!("radar-s5-cli-{}.json", std::process::id()));
    let output = Command::new(bin)
        .args(["scenario", "clean-single", "--output"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(value["aggregate"]["passed_runs"], 1);
    assert!(output.stdout.is_empty());
    let failed = Command::new(bin)
        .args(["seeds", "noise-only", "--seeds", "1396965376"])
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(2));
    let value: serde_json::Value = serde_json::from_slice(&failed.stdout).unwrap();
    assert_eq!(value["aggregate"]["failed_runs"], 1);
    assert_eq!(
        value["runs"][0]["validation"]["failures"][0]["reason"],
        "count_exceeded"
    );
}
