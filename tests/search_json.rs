//! `vinosearch search --json` prints one JSON document on stdout. A query
//! of filters alone needs no model, so this runs without OpenVINO.

use std::process::Command;

#[test]
fn no_matches_is_an_empty_list_and_success() {
    let home = std::env::temp_dir().join(format!("vinosearch-search-json-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vinosearch"))
        .args(["search", "--json", "pdfs over 5 mb"])
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("VINOSEARCH_OPENVINO_DIR", home.join("no-runtime"))
        .env_remove("VINOSEARCH_CONFIG")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&home);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("Documents aren't indexed."), "{said}");
    let got: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(got["results"], serde_json::json!([]));
    assert_eq!(got["names"], serde_json::json!([]));
    assert_eq!(got["filters"].as_array().unwrap().len(), 2);
}
