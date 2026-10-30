use std::path::PathBuf;
use std::process::Command;

struct Fixture(PathBuf);

impl Fixture {
    fn new(row: &str) -> Self {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target/test-fixtures/handoffs")
            .join(format!("{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("index.json"),
            r#"{"manifests":[{"path":"manifest.json"}]}"#,
        )
        .unwrap();
        std::fs::write(
            root.join("manifest.json"),
            format!(
                r#"{{"repo":"fixture","families":[{{"id":"a","kind":"assembler","artifact_types":["image"],"hand_offs":[{row}]}}]}}"#
            ),
        )
        .unwrap();
        Self(root)
    }

    fn index(&self) -> PathBuf {
        self.0.join("index.json")
    }

    fn route(&self) -> artifact_route::Result<artifact_route::value::Value> {
        artifact_route::route("image", None, self.index().to_str().unwrap(), false)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn nonobject_handoff_returns_a_library_error() {
    for row in [r#""draft""#, "true", "17", "[]"] {
        let fixture = Fixture::new(row);
        assert_eq!(fixture.route().unwrap_err(), "hand-off must be object");
    }
}

#[test]
fn nonobject_handoff_uses_the_cli_error_path() {
    for row in [r#""draft""#, "true", "17", "[]"] {
        let fixture = Fixture::new(row);
        let mut command = Command::new(env!("CARGO_BIN_EXE_route"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let output = command
            .args(["image", "--json", "--index"])
            .arg(fixture.index())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty());
        assert_eq!(
            String::from_utf8(output.stderr).unwrap().trim_end(),
            "route: hand-off must be object"
        );
    }
}

#[test]
fn null_and_empty_object_handoffs_keep_their_existing_normalization() {
    for row in ["null", "{}"] {
        let result = Fixture::new(row).route().unwrap();
        let handoff = &result["assemblers"][0]["hand_offs"][0];
        assert_eq!(
            handoff,
            &artifact_route::value::from_slice(br#"{"source":"declared","observers":[]}"#).unwrap()
        );
        assert_eq!(result["limits"].as_array().unwrap().len(), 1);
    }
}

#[test]
fn valid_object_handoffs_preserve_extensions_and_field_order() {
    let result = Fixture::new(r#"{"interim":"draft","judge":"suite","extension":{"z":1,"a":2}}"#)
        .route()
        .unwrap();
    let handoff = &result["assemblers"][0]["hand_offs"][0];
    assert_eq!(
        handoff.pretty(false),
        artifact_route::value::from_slice(
            br#"{"interim":"draft","judge":"suite","extension":{"z":1,"a":2},"source":"declared","observers":[]}"#
        )
        .unwrap()
        .pretty(false)
    );
    assert!(result["limits"].as_array().unwrap().is_empty());
}
