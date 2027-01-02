//! Host-side artifact and diagnostic types used by the CLI.
//!
//! The v0.3.0 workflow mirrors `.rs` files verbatim and lets `rsx!` expand in
//! `rustc`. These types describe the mirrored units and the Rust diagnostic
//! spans that the CLI remaps back to authored `.rs` files.

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub offset: usize,
    pub len: usize,
    pub code: &'static str,
    pub message: String,
    pub source_line: Option<String>,
}

/// A generated-Rust span mapped back to the originating source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceMapEntry {
    pub generated_start_line: usize,
    pub generated_start_column: usize,
    pub generated_end_line: usize,
    pub generated_end_column: usize,
    pub source_file: String,
    pub source_start_line: usize,
    pub source_start_column: usize,
    pub source_end_line: usize,
    pub source_end_column: usize,
    pub kind: String,
}

/// Mirrored source unit and its line-level source map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompileArtifact {
    pub code: String,
    pub source_map: Vec<SourceMapEntry>,
    pub modules: Vec<ModuleDecl>,
    pub styles: Vec<StyleEntry>,
}

/// A top-level module declaration discovered in a `.rs` source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleDecl {
    pub name: String,
    pub line: usize,
    pub column: usize,
}

/// A stylesheet entry reserved for host tooling metadata.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleEntry {
    pub key: String,
    pub content: String,
    pub line: usize,
    pub column: usize,
}
