//! CLI `solarix-c`: transpiles `.rsx` files into `.rs` files.
//!
//! Canonical usage:
//!
//! ```text
//! solarix-c --target client input.rsx -o src/generated/input.rs
//! solarix-c --target ssr input.rsx -o src/generated/input_ssr.rs
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

use solarix_compiler::{Target, compile_artifact_at};

const USAGE: &str = "usage: solarix-c --target <client|ssr> <input.rsx> -o <output.rs> [--check]";

struct Args {
    target: Target,
    input: PathBuf,
    output: Option<PathBuf>,
    check: bool,
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut target: Option<Target> = None;
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut check = false;
    let mut args = args.peekable();

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--target" => {
                let value = args.next().ok_or("--target requires a value")?;
                target = Some(value.parse::<Target>().map_err(|error| error.to_string())?);
            }
            "-o" | "--output" => {
                let value = args.next().ok_or("-o/--output requires a path")?;
                output = Some(PathBuf::from(value));
            }
            "--check" => check = true,
            "-h" | "--help" => return Err(USAGE.to_owned()),
            other if other.starts_with('-') => {
                return Err(format!("unknown option `{other}`\n{USAGE}"));
            }
            other => {
                if input.is_some() {
                    return Err(format!("unexpected extra argument `{other}`\n{USAGE}"));
                }
                input = Some(PathBuf::from(other));
            }
        }
    }

    let target = target.ok_or_else(|| format!("missing required --target\n{USAGE}"))?;
    let input = input.ok_or_else(|| format!("missing input .rsx path\n{USAGE}"))?;
    if !check && output.is_none() {
        return Err(format!("missing required -o/--output path\n{USAGE}"));
    }
    Ok(Args {
        target,
        input,
        output,
        check,
    })
}

fn run() -> Result<(), ExitCode> {
    let args = parse_args(std::env::args().skip(1)).map_err(|message| {
        eprintln!("solarix-c: {message}");
        ExitCode::from(2)
    })?;

    let source = std::fs::read_to_string(&args.input).map_err(|error| {
        eprintln!("solarix-c: cannot read `{}`: {error}", args.input.display());
        ExitCode::from(1)
    })?;
    let file = args.input.display().to_string();
    let base = args.input.parent();

    let artifact = match compile_artifact_at(&source, &file, base, args.target) {
        Ok(artifact) => artifact,
        Err(diagnostics) => {
            for diagnostic in diagnostics {
                eprintln!("{diagnostic}");
            }
            return Err(ExitCode::from(1));
        }
    };

    if args.check {
        return Ok(());
    }
    let output_path = args.output.expect("checked by parse_args");
    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        eprintln!(
            "solarix-c: cannot create output directory `{}`: {error}",
            parent.display()
        );
        return Err(ExitCode::from(1));
    }
    let temp_path = output_path.with_extension(format!(
        "{}.tmp",
        output_path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("rs")
    ));
    if let Err(error) = std::fs::write(&temp_path, artifact.code) {
        eprintln!("solarix-c: cannot write `{}`: {error}", temp_path.display());
        return Err(ExitCode::from(1));
    }
    if let Err(error) = std::fs::rename(&temp_path, &output_path) {
        let _ = std::fs::remove_file(&temp_path);
        eprintln!(
            "solarix-c: cannot move output into `{}`: {error}",
            output_path.display()
        );
        return Err(ExitCode::from(1));
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(code) => code,
    }
}
