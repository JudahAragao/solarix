//! Compile-fail fixture tests for invalid `rsx!` markup.
//!
//! Each case invokes `rustc` against the freshly built proc-macro dylib and
//! asserts that expansion fails with the expected diagnostic code.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_dylib(dir: &Path, best: &mut Option<(std::time::SystemTime, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            find_dylib(&path, best);
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dylib = (name.starts_with("libsolarix_macros")
            && (name.ends_with(".so") || name.ends_with(".dylib")))
            || (name.starts_with("solarix_macros") && name.ends_with(".dll"));
        if !is_dylib {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        if best.as_ref().is_none_or(|(current, _)| modified > *current) {
            *best = Some((modified, path));
        }
    }
}

fn macro_dylib() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut best = None;
    for target in [
        manifest.join("../../target/debug"),
        manifest.join("../../target/release"),
    ] {
        find_dylib(&target, &mut best);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        find_dylib(parent, &mut best);
    }
    best.map(|(_, path)| path)
        .expect("could not locate the solarix_macros proc-macro dylib")
}

fn compile_case(name: &str, source: &str) -> String {
    let dylib = macro_dylib();
    let dir = std::env::temp_dir().join(format!("solarix-rsx-cf-{}-{name}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let input = dir.join("case.rs");
    let output = dir.join("case.rmeta");
    fs::write(&input, source).expect("write fixture");
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());
    let result = Command::new(rustc)
        .arg("--edition=2024")
        .arg("--crate-type=lib")
        .arg("--emit=metadata")
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--extern")
        .arg(format!("solarix_macros={}", dylib.to_string_lossy()))
        .output()
        .expect("run rustc");
    let stderr = String::from_utf8_lossy(&result.stderr).into_owned();
    let _ = fs::remove_dir_all(&dir);
    assert!(
        !result.status.success(),
        "case `{name}` unexpectedly compiled"
    );
    stderr
}

#[test]
fn compile_fail_cases_report_macro_errors() {
    let cases = [
        (
            "unclosed_tag",
            "use solarix_macros::rsx; pub fn f() { let _ = rsx! { <div>Hello }; }",
            "E-UNTERMINATED_TAG",
        ),
        (
            "mismatched_close",
            "use solarix_macros::rsx; pub fn f() { let _ = rsx! { <div>Hello</span> }; }",
            "E-MISMATCHED_TAG",
        ),
        (
            "duplicate_attr",
            "use solarix_macros::rsx; pub fn f() { let _ = rsx! { <div class=\"a\" class=\"b\"></div> }; }",
            "E-DUPLICATE_ATTR",
        ),
        (
            "empty_slot",
            "use solarix_macros::rsx; pub fn f() { let _ = rsx! { <div>{}</div> }; }",
            "E-UNSUPPORTED_EXPR",
        ),
        (
            "void_children",
            "use solarix_macros::rsx; pub fn f() { let x = 1; let _ = rsx! { <input>{x}</input> }; }",
            "E-VOID_CHILDREN",
        ),
    ];
    for (name, source, expected) in cases {
        let stderr = compile_case(name, source);
        assert!(
            stderr.contains(expected),
            "case `{name}` should report {expected}, got:\n{stderr}"
        );
    }
}

#[test]
fn proc_macro_dylib_is_locatable() {
    assert!(Path::new(&macro_dylib()).exists());
}
