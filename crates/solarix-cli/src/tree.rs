//! Module tree compilation for multi-file `.rsx` projects.
//!
//! Discovers all `.rsx` files reachable from the entry point via `mod` declarations,
//! compiles each for both client and SSR targets, mirrors the module structure
//! under `src/generated/{client,ssr}/`, and aggregates styles.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::Path;

use solarix_compiler::{CompileArtifact, Target, compile_artifact_at};

use crate::{Config, DevError, compiler_diagnostics};

#[derive(Debug, Clone)]
pub struct CompiledUnit {
    pub relative: String, // "src/menu.rsx", forward slashes
    pub client: CompileArtifact,
    pub ssr: CompileArtifact,
}

#[derive(Debug, Clone)]
pub struct CompiledTree {
    pub units: Vec<CompiledUnit>,      // entry primeiro, depois descoberta
    pub styles: Vec<(String, String)>, // (key, content) dedup por key, ordem de descoberta
}

/// Compiles the entire module tree reachable from `config.source`.
///
/// Returns a `CompiledTree` with all units and aggregated styles, and writes
/// the generated Rust files to `src/generated/{client,ssr}/` mirroring the
/// source module structure. Also writes `src/generated/styles.rs` with the
/// aggregated styles for client injection.
///
/// All compilation happens in memory first, then the complete output is
/// staged and swapped into place. A compiler error leaves the previous
/// generated tree untouched.
pub fn compile_tree(
    root: &Path,
    config: &Config,
    generation: u64,
) -> Result<CompiledTree, DevError> {
    let source_path = root.join(&config.source);

    // Normalize entry path relative to root
    let entry_relative = config
        .source
        .strip_prefix(".")
        .unwrap_or(&config.source)
        .to_string_lossy()
        .replace('\\', "/");

    // Stack for depth-first discovery: (source_path, relative_path_from_root)
    let mut stack = vec![(source_path.clone(), entry_relative.clone())];

    let mut visited = HashSet::new();
    let mut units = Vec::new();
    let mut styles = Vec::new();
    let mut style_keys = BTreeSet::new();
    let mut generated: Vec<(String, String, String)> = Vec::new();

    let source_root = config.source.parent().unwrap_or_else(|| Path::new(""));
    let source_root_str = source_root.to_string_lossy();

    while let Some((file_path, relative_path)) = stack.pop() {
        // Skip if already compiled
        if !visited.insert(relative_path.clone()) {
            continue;
        }

        // Read source
        let source = fs::read_to_string(&file_path).map_err(|error| {
            DevError::Diagnostics(vec![crate::DiagnosticMessage {
                phase: "build".into(),
                code: "E-SOURCE-READ".into(),
                message: format!("cannot read {}: {error}", relative_path),
                file: Some(relative_path.clone()),
                line: None,
                column: None,
                end_line: None,
                end_column: None,
                source: None,
                generation,
                generated: false,
            }])
        })?;

        // Base directory for this file (for css! resolution)
        let base = file_path.parent().unwrap_or_else(|| Path::new(""));

        // Compile for both targets
        let client = compile_artifact_at(&source, &relative_path, Some(base), Target::Client)
            .map_err(|items| compiler_diagnostics(items, generation))?;
        let ssr = compile_artifact_at(&source, &relative_path, Some(base), Target::Ssr)
            .map_err(|items| compiler_diagnostics(items, generation))?;

        // Collect styles (dedup by key, keep first)
        for style in &client.styles {
            if style_keys.insert(style.key.clone()) {
                styles.push((style.key.clone(), style.content.clone()));
            }
        }

        // Determine generated file paths
        // Entry point always generates mod.rs at the root of generated dir.
        // Directory form (mod.rsx) generates mod.rs in its subdirectory.
        // Other files mirror their relative path with .rs extension, stripped of source root prefix.
        let rel_from_source_root = relative_path
            .strip_prefix(&*source_root_str)
            .unwrap_or(&relative_path);
        // Strip leading separators
        let rel_from_source_root = rel_from_source_root.trim_start_matches(['/', '\\']);

        let gen_relative = if relative_path == entry_relative {
            // Entry point -> mod.rs at root
            "mod.rs".to_owned()
        } else if relative_path.ends_with("/mod.rsx") {
            // Directory form: src/nav/mod.rsx -> nav/mod.rs
            let stem = rel_from_source_root.trim_end_matches("/mod.rsx");
            format!("{}/mod.rs", stem)
        } else {
            // Regular file: src/menu.rsx -> menu.rs
            let stem = rel_from_source_root.trim_end_matches(".rsx");
            format!("{}.rs", stem)
        };

        generated.push((gen_relative, client.code.clone(), ssr.code.clone()));

        // Discover module declarations in source order, pushing them in
        // reverse so the first declared module is processed next (depth-first).
        let modules = client.modules.clone();
        let mut children = Vec::new();
        for module_decl in &modules {
            let module_name = &module_decl.name;
            // The entry point file (config.source) does not create a subdirectory.
            // All other .rsx files create a subdirectory named after their stem.
            let is_entry = relative_path == entry_relative;
            let module_dir = if is_entry {
                file_path
                    .parent()
                    .unwrap_or_else(|| Path::new(""))
                    .to_path_buf()
            } else {
                let file_stem = file_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                file_path
                    .parent()
                    .unwrap_or_else(|| Path::new(""))
                    .join(file_stem)
            };
            let candidates = [
                module_dir.join(format!("{}.rsx", module_name)),
                module_dir.join(module_name).join("mod.rsx"),
            ];

            let mut found = false;
            for candidate in &candidates {
                if candidate.exists() {
                    let candidate_relative = candidate
                        .strip_prefix(root)
                        .unwrap_or(candidate)
                        .to_string_lossy()
                        .replace('\\', "/");
                    children.push((candidate.clone(), candidate_relative));
                    found = true;
                    break;
                }
            }

            if !found {
                return Err(DevError::Diagnostics(vec![crate::DiagnosticMessage {
                    phase: "build".into(),
                    code: "E-MOD-SOURCE".into(),
                    message: format!(
                        "module `{}` declared in {} but neither {}.rsx nor {}/mod.rsx exists",
                        module_name,
                        relative_path,
                        module_dir.join(module_name).display(),
                        module_dir.join(module_name).display()
                    ),
                    file: Some(relative_path.clone()),
                    line: Some(module_decl.line),
                    column: Some(module_decl.column),
                    end_line: Some(module_decl.line),
                    end_column: Some(module_decl.column + module_decl.name.len()),
                    source: None,
                    generation,
                    generated: false,
                }]));
            }
        }
        for child in children.into_iter().rev() {
            stack.push(child);
        }

        units.push(CompiledUnit {
            relative: relative_path.clone(),
            client,
            ssr,
        });
    }

    // Stage every generated file before touching the published directories.
    let generated_root = root.join("src/generated");
    fs::create_dir_all(&generated_root)?;
    let pid = std::process::id();
    let client_tmp = generated_root.join(format!(".client.tmp-{pid}"));
    let ssr_tmp = generated_root.join(format!(".ssr.tmp-{pid}"));
    let client_gen = generated_root.join("client");
    let ssr_gen = generated_root.join("ssr");

    let staged = (|| -> Result<(), DevError> {
        let _ = fs::remove_dir_all(&client_tmp);
        let _ = fs::remove_dir_all(&ssr_tmp);
        fs::create_dir_all(&client_tmp)?;
        fs::create_dir_all(&ssr_tmp)?;
        for (gen_relative, client_code, ssr_code) in &generated {
            let client_gen_path = client_tmp.join(gen_relative);
            let ssr_gen_path = ssr_tmp.join(gen_relative);
            if let Some(parent) = client_gen_path.parent() {
                fs::create_dir_all(parent)?;
            }
            if let Some(parent) = ssr_gen_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&client_gen_path, client_code.as_bytes())?;
            fs::write(&ssr_gen_path, ssr_code.as_bytes())?;
        }
        Ok(())
    })();
    if let Err(error) = staged {
        let _ = fs::remove_dir_all(&client_tmp);
        let _ = fs::remove_dir_all(&ssr_tmp);
        return Err(error);
    }

    let old_client = generated_root.join(format!(".client.old-{pid}"));
    let old_ssr = generated_root.join(format!(".ssr.old-{pid}"));
    let swap = (|| -> Result<(), DevError> {
        let _ = fs::remove_dir_all(&old_client);
        let _ = fs::remove_dir_all(&old_ssr);
        if client_gen.exists() {
            fs::rename(&client_gen, &old_client)?;
        }
        if let Err(error) = fs::rename(&client_tmp, &client_gen) {
            if old_client.exists() {
                let _ = fs::rename(&old_client, &client_gen);
            }
            return Err(error.into());
        }
        if ssr_gen.exists() {
            fs::rename(&ssr_gen, &old_ssr)?;
        }
        if let Err(error) = fs::rename(&ssr_tmp, &ssr_gen) {
            if old_ssr.exists() {
                let _ = fs::rename(&old_ssr, &ssr_gen);
            }
            let _ = fs::remove_dir_all(&client_gen);
            if old_client.exists() {
                let _ = fs::rename(&old_client, &client_gen);
            }
            return Err(error.into());
        }
        let _ = fs::remove_dir_all(&old_client);
        let _ = fs::remove_dir_all(&old_ssr);
        Ok(())
    })();
    if let Err(error) = swap {
        let _ = fs::remove_dir_all(&client_tmp);
        let _ = fs::remove_dir_all(&ssr_tmp);
        return Err(error);
    }

    // Write styles.rs
    let styles_entries: Vec<String> = styles
        .iter()
        .map(|(key, content)| format!("    ({key:?}, {}),", escape_rust_string(content)))
        .collect();
    let styles_rs_content = format!(
        "#[allow(dead_code)]\npub static SOLARIX_STYLES: &[(&str, &str)] = &[\n{}\n];\n",
        styles_entries.join("\n")
    );
    crate::atomic_write(
        &root.join("src/generated/styles.rs"),
        styles_rs_content.as_bytes(),
    )?;

    Ok(CompiledTree { units, styles })
}

fn escape_rust_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => {
                out.push_str(&format!("\\u{{{:04x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_rust_string_basic() {
        assert_eq!(escape_rust_string("hello"), "\"hello\"");
        assert_eq!(escape_rust_string("a\"b"), "\"a\\\"b\"");
        assert_eq!(escape_rust_string("a\nb"), "\"a\\nb\"");
        assert_eq!(escape_rust_string(""), "\"\"");
    }
}
