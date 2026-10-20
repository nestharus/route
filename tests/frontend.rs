use std::process::Command;
#[test]
fn configured_empty_index_is_a_routing_result() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-fixtures/empty");
    std::fs::create_dir_all(&root).unwrap();
    let index = root.join("index.json");
    std::fs::write(&index, "{\"manifests\":[]}").unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_route"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let output = cmd
        .args(["image", "--json"])
        .env("ROUTE_INDEX", index)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["artifact_type"], "image");
    assert_eq!(result["assemblers"], serde_json::json!([]));
    assert!(result.get("layer").unwrap().is_null());
    assert!(result.get("limits").is_some());
}
#[test]
fn slash_prefix_is_not_a_string_prefix() {
    assert!(artifact_route::matches("image/photo", "image"));
    assert!(!artifact_route::matches("image", "imagery"));
}
