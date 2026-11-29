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

#[test]
fn dispatch_requires_complete_manifests_and_an_active_observer() {
    let fixture = Fixture::new(r#"{"judge":"suite"}"#);
    let manifest = fixture.0.join("manifest.json");
    let write = |kind: &str, status: &str, named: &str| {
        std::fs::write(
            &manifest,
            format!(
                r#"{{"repo":"fixture","families":[
                {{"id":"a","kind":"assembler","artifact_types":["image"],
                  "hand_offs":[{{"interim":"draft","observers":["fixture/{named}"]}}]}},
                {{"id":"candidate","kind":"{kind}","status":"{status}","path":"observer.md"}}
            ]}}"#
            ),
        )
        .unwrap();
    };
    let dispatch = |id: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_route"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        command
            .args(["image", "--index"])
            .arg(fixture.index())
            .args(["--dispatch-observer", id])
            .output()
            .unwrap()
    };
    write("observer", "active", "candidate");
    let output = dispatch("fixture/candidate");
    assert!(output.status.success(), "{output:?}");
    let receipt: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(receipt["schema"], "artifact-route/observer-dispatch/v1");
    assert_eq!(receipt["completion"], "complete");
    assert_eq!(receipt["observer"]["id"], "fixture/candidate");
    assert_eq!(receipt["observer"]["kind"], "observer");

    let refused = |id: &str, reason: &str| {
        let output = dispatch(id);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(reason),
            "{output:?}"
        );
    };
    refused("fixture/unknown", "selected observer is not eligible");
    write("producer", "active", "candidate");
    assert!(
        fixture.route().unwrap()["observers"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    refused("fixture/candidate", "whose kind is not observer");
    write("observer", "reference", "candidate");
    refused("fixture/candidate", "reference family");
    write("observer", "placeholder", "candidate");
    refused("fixture/candidate", "selected observer is not eligible");
    write("observer", "active", "missing");
    refused("fixture/candidate", "which is not in the index");

    write("observer", "active", "candidate");
    std::fs::write(
        fixture.index(),
        r#"{"manifests":[{"path":"manifest.json"},{"path":"other.json"}]}"#,
    )
    .unwrap();
    assert_eq!(
        fixture.route().unwrap()["observers"][0]["id"],
        "fixture/candidate"
    );
    refused("fixture/candidate", "manifest not found");
    std::fs::write(fixture.0.join("other.json"), "{").unwrap();
    refused("fixture/candidate", "manifest unreadable");
    std::fs::write(fixture.0.join("other.json"), "{}").unwrap();
    refused("fixture/candidate", "manifest families must be an array");
    std::fs::write(
        fixture.0.join("other.json"),
        r#"{"families":[{"kind":"observer","status":"active"}]}"#,
    )
    .unwrap();
    refused("fixture/candidate", "manifest family has no nonempty string ID");
    let other = fixture.0.join("other.json");
    std::fs::write(
        &other,
        r#"{"repo":"fixture","families":[{"id":"candidate","kind":"observer","status":"active","path":"different.md"}]}"#,
    )
    .unwrap();
    assert!(
        fixture.route().unwrap()["observers"][0]["path"]
            .as_pystr()
            .unwrap()
            .to_string()
            .ends_with("different.md")
    );
    refused("fixture/candidate", "manifest declares a duplicate family ID");

    std::fs::write(other, r#"{"families":[]}"#).unwrap();
    assert!(dispatch("fixture/candidate").status.success());
}
