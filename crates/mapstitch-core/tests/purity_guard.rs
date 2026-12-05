//! Guard (D2, AGENTS.md): `mapstitch-core` stays pure. No OS, UI, file-system,
//! network or real-clock access; only ports. These tests read files, which is fine
//! here: integration tests are not part of the core library.

use std::fs;
use std::path::{Path, PathBuf};

const CRATE_DIR: &str = env!("CARGO_MANIFEST_DIR");

/// Every crate the core may depend on. Adding one needs the owner's OK (decisions.md).
const ALLOWED_DEPS: &[&str] = &["serde", "thiserror"];

/// Text that must never appear in core source.
const FORBIDDEN_SOURCE: &[&str] = &[
    "std::fs",
    "std::net",
    "std::env",
    "std::process",
    "std::thread::sleep",
    "SystemTime::now",
    "Instant::now",
    "windows::",
    "tauri",
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read src dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn core_depends_only_on_allowed_crates() {
    let toml = fs::read_to_string(Path::new(CRATE_DIR).join("Cargo.toml")).expect("Cargo.toml");
    let mut in_deps = false;
    let mut offenders = Vec::new();
    for line in toml.lines().map(str::trim) {
        if line.starts_with('[') {
            // [dependencies], [build-dependencies], [target.'cfg(..)'.dependencies]; not dev-deps.
            in_deps = line.contains("dependencies") && !line.contains("dev-dependencies");
            continue;
        }
        if !in_deps || line.is_empty() || line.starts_with('#') {
            continue;
        }
        let name = line
            .split(['=', '.'])
            .next()
            .unwrap_or_default()
            .trim()
            .trim_matches('"');
        if !ALLOWED_DEPS.contains(&name) {
            offenders.push(name.to_string());
        }
    }
    assert!(
        offenders.is_empty(),
        "mapstitch-core has dependencies outside the allow-list: {offenders:?}"
    );
}

#[test]
fn core_source_has_no_io_or_host_access() {
    let mut files = Vec::new();
    rust_files(&Path::new(CRATE_DIR).join("src"), &mut files);
    assert!(!files.is_empty(), "no source files found");
    let mut offenders = Vec::new();
    for file in &files {
        let src = fs::read_to_string(file).expect("read source");
        for (n, line) in src.lines().enumerate() {
            for bad in FORBIDDEN_SOURCE {
                if line.contains(bad) {
                    offenders.push(format!("{}:{}: {bad}", file.display(), n + 1));
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "impure core source:\n{}",
        offenders.join("\n")
    );
}
