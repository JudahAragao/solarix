//! Module tree handling for v0.3.0 `rsx!` projects.
//!
//! The `rsx!` macro expands inside `rustc`, so the CLI no longer transpiles
//! markup. The tree pass discovers native `mod name;` declarations, mirrors
//! each `.rs` source into `src/generated/{client,ssr}/`, and keeps the output
//! paths used by the development generation and HMR pipeline. Generated files
//! are exact copies of the authored `.rs` source; target selection happens via
//! `#[cfg(target_arch = "wasm32")]` inside the macro expansion.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use crate::types::{CompileArtifact, ModuleDecl, SourceMapEntry};

use crate::{Config, DevError};

#[derive(Debug, Clone)]
pub struct CompiledUnit {
    pub relative: String,
    pub client: CompileArtifact,
    pub ssr: CompileArtifact,
}

#[derive(Debug, Clone)]
pub struct CompiledTree {
    pub units: Vec<CompiledUnit>,
    pub styles: Vec<(String, String)>,
}

/// Compiles (mirrors) the module tree reachable from `config.source`.
pub fn compile_tree(
    root: &Path,
    config: &Config,
    generation: u64,
) -> Result<CompiledTree, DevError> {
    let source_path = root.join(&config.source);

    let entry_relative = config
        .source
        .strip_prefix(".")
        .unwrap_or(&config.source)
        .to_string_lossy()
        .replace('\\', "/");

    let mut stack = vec![(source_path.clone(), entry_relative.clone())];

    let mut visited = HashSet::new();
    let mut units = Vec::new();
    let mut generated: Vec<(String, String)> = Vec::new();

    let source_root = config.source.parent().unwrap_or_else(|| Path::new(""));
    let source_root_str = source_root.to_string_lossy();

    while let Some((file_path, relative_path)) = stack.pop() {
        if !visited.insert(relative_path.clone()) {
            continue;
        }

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

        let modules = scan_module_decls(&source);

        let rel_from_source_root = relative_path
            .strip_prefix(&*source_root_str)
            .unwrap_or(&relative_path);
        let rel_from_source_root = rel_from_source_root.trim_start_matches(['/', '\\']);

        let gen_relative = if relative_path == entry_relative {
            "mod.rs".to_owned()
        } else if relative_path.ends_with("/mod.rs") {
            let stem = rel_from_source_root.trim_end_matches("/mod.rs");
            format!("{}/mod.rs", stem)
        } else {
            let stem = rel_from_source_root.trim_end_matches(".rs");
            format!("{}.rs", stem)
        };

        generated.push((gen_relative, source.clone()));

        let mut children = Vec::new();
        for module_decl in &modules {
            let module_name = &module_decl.name;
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
                module_dir.join(format!("{}.rs", module_name)),
                module_dir.join(module_name).join("mod.rs"),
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
                        "module `{}` declared in {} but neither {}.rs nor {}/mod.rs exists",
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

        let source_map = source
            .lines()
            .enumerate()
            .map(|(index, line)| {
                let line_number = index + 1;
                let width = line.chars().count() + 1;
                SourceMapEntry {
                    generated_start_line: line_number,
                    generated_start_column: 1,
                    generated_end_line: line_number,
                    generated_end_column: width,
                    source_file: relative_path.clone(),
                    source_start_line: line_number,
                    source_start_column: 1,
                    source_end_line: line_number,
                    source_end_column: width,
                    kind: "identity".into(),
                }
            })
            .collect();
        let artifact = CompileArtifact {
            code: source,
            source_map,
            modules,
            styles: Vec::new(),
        };
        units.push(CompiledUnit {
            relative: relative_path.clone(),
            client: artifact.clone(),
            ssr: artifact,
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
        for (gen_relative, code) in &generated {
            let client_gen_path = client_tmp.join(gen_relative);
            let ssr_gen_path = ssr_tmp.join(gen_relative);
            if let Some(parent) = client_gen_path.parent() {
                fs::create_dir_all(parent)?;
            }
            if let Some(parent) = ssr_gen_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&client_gen_path, code.as_bytes())?;
            fs::write(&ssr_gen_path, code.as_bytes())?;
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

    // CSS is authored with native Rust includes now; keep an empty styles table
    // so client and SSR templates keep the same generated module shape.
    let styles_rs_content =
        "#[allow(dead_code)]\npub static SOLARIX_STYLES: &[(&str, &str)] = &[];\n";
    crate::atomic_write(
        &root.join("src/generated/styles.rs"),
        styles_rs_content.as_bytes(),
    )?;

    Ok(CompiledTree {
        units,
        styles: Vec::new(),
    })
}

/// Scans top-level `mod name;` declarations in source order.
fn scan_module_decls(source: &str) -> Vec<ModuleDecl> {
    let mut modules = Vec::new();
    for (index, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        let trimmed = trimmed
            .strip_prefix("pub(crate) ")
            .or_else(|| trimmed.strip_prefix("pub "))
            .unwrap_or(trimmed);
        let Some(rest) = trimmed.strip_prefix("mod ") else {
            continue;
        };
        let Some(name) = rest.strip_suffix(';').map(str::trim) else {
            continue;
        };
        if name.is_empty()
            || !name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        {
            continue;
        }
        let column = line.find("mod ").map_or(1, |offset| offset + 1);
        modules.push(ModuleDecl {
            name: name.to_owned(),
            line: index + 1,
            column,
        });
    }
    modules
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_module_decls_finds_top_level_declarations() {
        let modules =
            scan_module_decls("mod menu;\n// mod ignored;\npub mod nav;\npub(crate) mod util;\n");
        let names: Vec<&str> = modules.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, vec!["menu", "nav", "util"]);
    }
}
