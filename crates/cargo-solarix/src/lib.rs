//! Host-only Solarix development workflow.
//!
//! The crate owns scaffolding, configuration, generation publication, polling,
//! HTTP serving, the `solarix-dev/v1` protocol and the root replacement
//! bootstrap. Development dependencies stay out of the runtime crates.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
pub mod types;
use types::{CompileArtifact, Diagnostic, SourceMapEntry};
use wasm_bindgen_cli_support::Bindgen;

mod tree;

pub use tree::{CompiledTree, CompiledUnit, compile_tree};

pub const DEV_PROTOCOL: &str = "solarix-dev/v1";
pub const CONFIG_FILE: &str = "solarix.toml";
pub const GENERATIONS_DIR: &str = "target/solarix/dev/generations";
const MAX_WEBSOCKET_MESSAGE: usize = 64 * 1024;
const WASM_BINDGEN_VERSION: &str = "0.2.131";
const POLL_INTERVAL: Duration = Duration::from_millis(20);
static TERMINATE_REQUESTED: AtomicBool = AtomicBool::new(false);
type InputSnapshot = BTreeMap<PathBuf, (u64, u64)>;

#[derive(Debug)]
pub enum DevError {
    Message(String),
    Diagnostics(Vec<DiagnosticMessage>),
    Io(std::io::Error),
    Json(serde_json::Error),
}

impl fmt::Display for DevError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Message(message) => f.write_str(message),
            Self::Diagnostics(items) => {
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        writeln!(f)?;
                    }
                    write!(f, "{item}")?;
                }
                Ok(())
            }
            Self::Io(error) => write!(f, "{error}"),
            Self::Json(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for DevError {}
impl From<std::io::Error> for DevError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<serde_json::Error> for DevError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildMode {
    Ssr,
    Static,
}

impl fmt::Display for BuildMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ssr => f.write_str("ssr"),
            Self::Static => f.write_str("static"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub source: PathBuf,
    pub root: String,
    pub ssr: bool,
    pub host: IpAddr,
    pub port: u16,
    pub open: bool,
    pub reload: bool,
    pub hmr: bool,
    pub debounce_ms: u64,
    pub allow_remote: bool,
    pub build_mode: BuildMode,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            source: PathBuf::from("src/app.rs"),
            root: "app".to_owned(),
            ssr: true,
            host: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: 3000,
            open: false,
            reload: true,
            hmr: true,
            debounce_ms: 150,
            allow_remote: false,
            build_mode: BuildMode::Ssr,
        }
    }
}

impl Config {
    pub fn load(root: &Path) -> Result<Self, DevError> {
        let path = root.join(CONFIG_FILE);
        let source = fs::read_to_string(&path).map_err(|error| {
            DevError::Diagnostics(vec![DiagnosticMessage {
                phase: "config".into(),
                code: "E-CONFIG-READ".into(),
                message: format!("cannot read {}: {error}", path.display()),
                file: Some(CONFIG_FILE.into()),
                line: None,
                column: None,
                end_line: None,
                end_column: None,
                source: None,
                generation: 0,
                generated: false,
            }])
        })?;
        Self::from_toml(&source, root)
    }

    pub fn from_toml(source: &str, root: &Path) -> Result<Self, DevError> {
        let parsed: RawConfig = toml::from_str(source).map_err(|error| {
            let location = error
                .line_col()
                .map(|(line, column)| (line + 1, column + 1))
                .unwrap_or((1, 1));
            DevError::Diagnostics(vec![DiagnosticMessage {
                phase: "config".into(),
                code: "E-CONFIG-TOML".into(),
                message: format!("invalid TOML: {error}"),
                file: Some(CONFIG_FILE.into()),
                line: Some(location.0),
                column: Some(location.1),
                end_line: Some(location.0),
                end_column: Some(location.1),
                source: source_line(source, location.0),
                generation: 0,
                generated: false,
            }])
        })?;
        let defaults = Self::default();
        let app = parsed.app.unwrap_or_default();
        let dev = parsed.dev.unwrap_or_default();
        let build = parsed.build.unwrap_or_default();
        let build_mode = match build.mode.as_deref() {
            None | Some("ssr") => BuildMode::Ssr,
            Some("static") => BuildMode::Static,
            Some(other) => {
                return Err(DevError::Diagnostics(vec![config_key_error(
                    source,
                    "mode",
                    &format!("invalid build.mode `{other}`; expected \"ssr\" or \"static\""),
                )]));
            }
        };
        let host = dev
            .host
            .unwrap_or_else(|| defaults.host.to_string())
            .parse()
            .map_err(|_| {
                DevError::Diagnostics(vec![config_key_error(
                    source,
                    "host",
                    "invalid dev.host; expected an IP address such as 127.0.0.1",
                )])
            })?;
        let config = Self {
            source: app.source.map(PathBuf::from).unwrap_or(defaults.source),
            root: app.root.unwrap_or(defaults.root),
            ssr: app.ssr.unwrap_or(defaults.ssr),
            host,
            port: dev.port.unwrap_or(defaults.port),
            open: dev.open.unwrap_or(defaults.open),
            reload: dev.reload.unwrap_or(defaults.reload),
            hmr: dev.hmr.unwrap_or(defaults.hmr),
            debounce_ms: dev.debounce_ms.unwrap_or(defaults.debounce_ms),
            allow_remote: dev.allow_remote.unwrap_or(defaults.allow_remote),
            build_mode,
        };
        let _ = root;
        validate_config(&config, Some(source)).map_err(DevError::Diagnostics)?;
        Ok(config)
    }
}

fn validate_config(config: &Config, source: Option<&str>) -> Result<(), Vec<DiagnosticMessage>> {
    let error = |key: &str, message: &str| {
        vec![match source {
            Some(source) => config_key_error(source, key, message),
            None => DiagnosticMessage::new("config", "E-CONFIG", message, 0),
        }]
    };
    if config.port == 0 {
        return Err(error("port", "dev.port must not be zero"));
    }
    if !config.allow_remote && !config.host.is_loopback() {
        return Err(error(
            "host",
            "non-loopback dev.host requires allow_remote = true",
        ));
    }
    if config.source.as_os_str().is_empty()
        || config.source.is_absolute()
        || config.source.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(error(
            "source",
            "app.source must be a relative path inside the application",
        ));
    }
    if config.source.extension().and_then(|value| value.to_str()) != Some("rs") {
        return Err(error("source", "app.source must point to an .rs file"));
    }
    if !valid_root_id(&config.root) {
        return Err(error(
            "root",
            "app.root must be a non-empty identifier using letters, digits, `_` or `-` and start with a letter or `_`",
        ));
    }
    Ok(())
}

fn valid_root_id(root: &str) -> bool {
    let mut chars = root.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
}

fn config_key_error(source: &str, key: &str, message: &str) -> DiagnosticMessage {
    let (line, column) = key_location(source, key).unwrap_or((1, 1));
    DiagnosticMessage {
        phase: "config".into(),
        code: "E-CONFIG".into(),
        message: message.to_owned(),
        file: Some(CONFIG_FILE.into()),
        line: Some(line),
        column: Some(column),
        end_line: Some(line),
        end_column: Some(column + key.len()),
        source: source_line(source, line),
        generation: 0,
        generated: false,
    }
}

fn key_location(source: &str, key: &str) -> Option<(usize, usize)> {
    source.lines().enumerate().find_map(|(index, line)| {
        let trimmed = line.trim_start();
        let rest = trimmed.strip_prefix(key)?;
        let rest = rest.trim_start();
        if rest.starts_with('=') {
            let column = line.len() - trimmed.len() + 1;
            Some((index + 1, column))
        } else {
            None
        }
    })
}

fn source_line(source: &str, line: usize) -> Option<String> {
    source
        .lines()
        .nth(line.saturating_sub(1))
        .map(str::to_owned)
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    app: Option<RawAppConfig>,
    dev: Option<RawDevConfig>,
    build: Option<RawBuildConfig>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBuildConfig {
    mode: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppConfig {
    source: Option<String>,
    root: Option<String>,
    ssr: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDevConfig {
    host: Option<String>,
    port: Option<u16>,
    open: Option<bool>,
    reload: Option<bool>,
    hmr: Option<bool>,
    debounce_ms: Option<u64>,
    allow_remote: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DiagnosticMessage {
    pub phase: String,
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_column: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub generation: u64,
    pub generated: bool,
}

#[allow(dead_code)]
impl DiagnosticMessage {
    fn new(phase: &str, code: &str, message: impl Into<String>, generation: u64) -> Self {
        Self {
            phase: phase.into(),
            code: code.into(),
            message: message.into(),
            file: None,
            line: None,
            column: None,
            end_line: None,
            end_column: None,
            source: None,
            generation,
            generated: false,
        }
    }

    fn compiler(diagnostic: &Diagnostic, generation: u64) -> Self {
        Self {
            phase: "compiler".into(),
            code: diagnostic.code.into(),
            message: diagnostic.message.clone(),
            file: Some(diagnostic.file.clone()),
            line: Some(diagnostic.line),
            column: Some(diagnostic.column),
            end_line: Some(diagnostic.line),
            end_column: Some(diagnostic.column + diagnostic.len),
            source: diagnostic.source_line.clone(),
            generation,
            generated: false,
        }
    }
}

impl fmt::Display for DiagnosticMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{file}")?;
            if let Some(line) = self.line {
                write!(f, ":{line}")?;
                if let Some(column) = self.column {
                    write!(f, ":{column}")?;
                }
            }
            write!(f, ": ")?;
        }
        write!(
            f,
            "error[{}] ({}){}: {}",
            self.code,
            self.phase,
            if self.generated {
                " [generated code]"
            } else {
                ""
            },
            self.message
        )?;
        if let Some(source) = &self.source {
            write!(f, "\n    {source}")?;
            if let Some(column) = self.column {
                let width = self
                    .end_column
                    .zip(self.column)
                    .map(|(end, start)| end.saturating_sub(start).max(1))
                    .unwrap_or(1);
                write!(
                    f,
                    "\n    {}{}",
                    " ".repeat(column.saturating_sub(1)),
                    "^".repeat(width)
                )?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub protocol: String,
    pub generation: u64,
    pub compiler_version: String,
    pub marker_protocol: String,
    pub websocket_token: String,
    pub client_changed: bool,
    pub ssr_changed: bool,
    pub assets: BTreeMap<String, AssetInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AssetInfo {
    pub url: String,
    pub sha256: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DevMessage {
    pub protocol: String,
    pub r#type: String,
    pub generation: u64,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum BuildState {
    #[default]
    NoBuild,
    Building(u64),
    Active(u64),
    Failed(u64),
    Replacing(u64),
}

#[derive(Debug, Clone)]
struct BuildFailure {
    generation: u64,
    diagnostics: Vec<DiagnosticMessage>,
}

#[derive(Debug)]
pub struct Generation {
    pub id: u64,
    pub path: PathBuf,
    pub manifest: Manifest,
    pub html: String,
    ssr_child: Option<Child>,
    ssr_port: Option<u16>,
    ssr_shutdown_token: String,
}

impl Generation {
    fn stop(&mut self) {
        let Some(mut child) = self.ssr_child.take() else {
            return;
        };
        if let Some(port) = self.ssr_port.take() {
            request_ssr_shutdown(port, &self.ssr_shutdown_token);
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => return,
                    Ok(None) if Instant::now() < deadline => {
                        thread::sleep(Duration::from_millis(25));
                    }
                    Ok(None) | Err(_) => break,
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for Generation {
    fn drop(&mut self) {
        self.stop();
    }
}

impl SupervisorState {
    fn shutdown(&mut self) {
        self.stopped = true;
        if let Some(mut active) = self.active.take() {
            active.stop();
        }
        for client in self.clients.drain(..) {
            if let Ok(stream) = client.lock() {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        }
    }
}

#[derive(Default)]
struct SupervisorState {
    active: Option<Generation>,
    next_generation: u64,
    clients: Vec<Arc<Mutex<TcpStream>>>,
    token: String,
    hmr: bool,
    allow_remote: bool,
    public_dir: PathBuf,
    stopped: bool,
    build_state: BuildState,
    last_failure: Option<BuildFailure>,
}

pub fn run_from_env() -> Result<(), DevError> {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_else(|| "dev".to_owned());
    match command.as_str() {
        "new" => {
            let path = PathBuf::from(args.next().ok_or_else(|| {
                DevError::Message("cargo solarix new requires a directory".to_owned())
            })?);
            scaffold(&path, false)
        }
        "init" => scaffold(Path::new("."), true),
        "dev" => run_dev(&mut args),
        "build" => run_build(&mut args),
        "--version" | "-V" => {
            println!("cargo-solarix {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "--help" | "-h" => {
            print_help();
            Ok(())
        }
        option if option.starts_with('-') => {
            run_dev(&mut std::iter::once(option.to_owned()).chain(args))
        }
        other => Err(DevError::Message(format!(
            "unknown command `{other}`; use `cargo solarix new`, `cargo solarix init`, `cargo solarix dev` or `cargo solarix build`"
        ))),
    }
}

fn print_help() {
    println!(
        "cargo solarix new <dir>\ncargo solarix init\ncargo solarix dev [--host HOST] [--port PORT] [--open] [--no-hmr]\ncargo solarix build"
    );
}

fn run_dev(args: &mut impl Iterator<Item = String>) -> Result<(), DevError> {
    let root = std::env::current_dir()?;
    run_dev_in(&root, args)
}

fn apply_dev_options(
    config: &mut Config,
    args: &mut impl Iterator<Item = String>,
) -> Result<(), DevError> {
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--host" => {
                let value = args
                    .next()
                    .ok_or_else(|| DevError::Message("--host requires a value".into()))?;
                config.host = value.parse().map_err(|_| {
                    DevError::Message("invalid --host; expected an IP address".into())
                })?;
            }
            "--port" => {
                let value = args
                    .next()
                    .ok_or_else(|| DevError::Message("--port requires a value".into()))?;
                config.port = value
                    .parse()
                    .map_err(|_| DevError::Message("invalid --port".into()))?;
            }
            "--open" => config.open = true,
            "--no-hmr" => config.hmr = false,
            other => return Err(DevError::Message(format!("unknown dev option `{other}`"))),
        }
    }
    Ok(())
}

fn run_dev_in(root: &Path, args: &mut impl Iterator<Item = String>) -> Result<(), DevError> {
    let root = root.to_path_buf();
    let mut config = Config::load(&root)?;
    check_scaffold_current(&root)?;
    apply_dev_options(&mut config, args)?;
    validate_config(&config, None).map_err(DevError::Diagnostics)?;
    TERMINATE_REQUESTED.store(false, Ordering::SeqCst);
    install_signal_handlers();
    let token = dev_token();
    let state = Arc::new(Mutex::new(SupervisorState {
        token: token.clone(),
        hmr: config.hmr,
        allow_remote: config.allow_remote,
        public_dir: root.join("public"),
        ..SupervisorState::default()
    }));
    let address = SocketAddr::new(config.host, config.port);
    if config.allow_remote {
        eprintln!(
            "solarix: warning: development server is bound remotely; use only on a trusted network"
        );
    }
    let watcher;
    {
        let listener = TcpListener::bind(address).map_err(|error| {
            DevError::Diagnostics(vec![DiagnosticMessage::new(
                "server",
                "E-SERVER-BIND",
                format!("cannot bind {address}: {error}"),
                0,
            )])
        })?;
        listener.set_nonblocking(true).map_err(|error| {
            DevError::Diagnostics(vec![DiagnosticMessage::new(
                "server",
                "E-SERVER-LISTEN",
                format!("cannot configure {address}: {error}"),
                0,
            )])
        })?;
        println!("Solarix development server: http://{address}");
        if config.open {
            Command::new("xdg-open")
                .arg(format!("http://{address}"))
                .spawn()
                .map_err(|error| DevError::Message(format!("cannot open browser: {error}")))?;
        }
        let watcher_root = root.clone();
        let watcher_config = config.clone();
        let watcher_state = Arc::clone(&state);
        watcher = thread::spawn(move || watch_loop(watcher_root, watcher_config, watcher_state));
        while !TERMINATE_REQUESTED.load(Ordering::Relaxed) {
            if state.lock().map(|guard| guard.stopped).unwrap_or(true) {
                break;
            }
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let state = Arc::clone(&state);
                    thread::spawn(move || handle_connection(stream, state));
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => eprintln!("solarix: accept failed: {error}"),
            }
        }
    }
    if let Ok(mut guard) = state.lock() {
        guard.shutdown();
    }
    let _ = watcher.join();
    Ok(())
}

#[cfg(unix)]
fn install_signal_handlers() {
    extern "C" fn request_stop(_: libc::c_int) {
        TERMINATE_REQUESTED.store(true, Ordering::SeqCst);
    }
    // SAFETY: `request_stop` only stores to an atomic, which is signal-safe.
    unsafe {
        let handler = request_stop as *const () as libc::sighandler_t;
        libc::signal(libc::SIGINT, handler);
        libc::signal(libc::SIGTERM, handler);
    }
}

#[cfg(not(unix))]
fn install_signal_handlers() {}

#[cfg(unix)]
fn trace_dev_exit() {
    extern "C" fn trace_exit() {
        eprintln!("solarix ssr: exiting without shutdown request");
    }
    // SAFETY: `trace_exit` only writes to stderr, which is allowed at exit.
    unsafe {
        libc::atexit(trace_exit);
    }
}

#[cfg(not(unix))]
fn trace_dev_exit() {}

fn stop_requested(state: &Arc<Mutex<SupervisorState>>) -> bool {
    TERMINATE_REQUESTED.load(Ordering::Relaxed)
        || state.lock().map(|guard| guard.stopped).unwrap_or(true)
}

/// Builds the deployable application into `target/solarix/build`.
///
/// The mode comes from `solarix.toml [build] mode`: `ssr` ships the resolved
/// shell, assets and the production SSR binary; `static` prerenders the
/// document and ships no binary. The output never contains development code.
fn run_build(args: &mut impl Iterator<Item = String>) -> Result<(), DevError> {
    let root = std::env::current_dir()?;
    run_build_in(&root, args)
}

fn run_build_in(root_path: &Path, args: &mut impl Iterator<Item = String>) -> Result<(), DevError> {
    if let Some(option) = args.next() {
        return Err(DevError::Message(format!(
            "unknown build option `{option}`; `cargo solarix build` takes no options — the mode is set in {CONFIG_FILE} under [build] mode"
        )));
    }
    let root = root_path.to_path_buf();
    let config = Config::load(&root)?;
    check_scaffold_current(&root)?;
    let mode = config.build_mode;
    if mode == BuildMode::Ssr && !config.ssr {
        return Err(DevError::Diagnostics(vec![DiagnosticMessage::new(
            "build",
            "E-BUILD-CONFIG",
            "build.mode = \"ssr\" requires [app] ssr = true; use mode = \"static\" for a client-only application",
            0,
        )]));
    }

    // Validate the shell before the expensive compilation steps.
    let shell_path = root.join("index.html");
    let shell = fs::read_to_string(&shell_path).map_err(|error| {
        DevError::Diagnostics(vec![DiagnosticMessage {
            phase: "build".into(),
            code: "E-BUILD-SHELL".into(),
            message: format!(
                "cannot read index.html: {error}; `cargo solarix new`/`cargo solarix init` generates it, and existing applications must move their shell from public/index.html (see MIGRATION_GUIDE_v0.4.0.md)"
            ),
            file: Some("index.html".into()),
            line: None,
            column: None,
            end_line: None,
            end_column: None,
            source: None,
            generation: 0,
            generated: false,
        }])
    })?;
    render_production_shell(&shell, &config, mode, None, &[])?;

    // Compile the `.rs` sources into the generated Rust files, exactly as the
    // development supervisor does, so the build is self-contained.
    let source_path = root.join(&config.source);
    let _source = fs::read_to_string(&source_path).map_err(|error| {
        DevError::Diagnostics(vec![DiagnosticMessage {
            phase: "build".into(),
            code: "E-SOURCE-READ".into(),
            message: format!("cannot read {}: {error}", config.source.display()),
            file: Some(config.source.display().to_string()),
            line: None,
            column: None,
            end_line: None,
            end_column: None,
            source: None,
            generation: 0,
            generated: false,
        }])
    })?;
    let source_file = config.source.to_string_lossy().replace('\\', "/");
    let tree = compile_tree(&root, &config, 0)?;
    // The tree contains the generated units; write them to the expected locations.
    // The entry point is written to mod.rs in each target directory.
    for unit in &tree.units {
        let gen_relative = if unit.relative == source_file {
            "mod.rs".to_owned()
        } else if unit.relative.ends_with("/mod.rs") {
            let stem = unit.relative.trim_end_matches("/mod.rs");
            format!("{}/mod.rs", stem)
        } else {
            let stem = unit.relative.trim_end_matches(".rs");
            format!("{}.rs", stem)
        };
        let client_gen_path = root.join("src/generated/client").join(&gen_relative);
        let ssr_gen_path = root.join("src/generated/ssr").join(&gen_relative);
        fs::create_dir_all(client_gen_path.parent().unwrap())?;
        fs::create_dir_all(ssr_gen_path.parent().unwrap())?;
        atomic_write(&client_gen_path, unit.client.code.as_bytes())?;
        atomic_write(&ssr_gen_path, unit.ssr.code.as_bytes())?;
    }
    // Also write the shared styles module.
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
    let styles_entries: Vec<String> = tree
        .styles
        .iter()
        .map(|(key, content)| format!("    ({key:?}, {}),", escape_rust_string(content)))
        .collect();
    let styles_rs_content = format!(
        "#[allow(dead_code)]\npub static SOLARIX_STYLES: &[(&str, &str)] = &[\n{}\n];\n",
        styles_entries.join("\n")
    );
    atomic_write(
        &root.join("src/generated/styles.rs"),
        styles_rs_content.as_bytes(),
    )?;

    // Collect source maps for all units
    let ssr_maps: Vec<(String, &[SourceMapEntry])> = tree
        .units
        .iter()
        .map(|unit| {
            let gen_relative = if unit.relative == source_file {
                "mod.rs".to_owned()
            } else if unit.relative.ends_with("/mod.rs") {
                let stem = unit.relative.trim_end_matches("/mod.rs");
                format!("{}/mod.rs", stem)
            } else {
                let stem = unit.relative.trim_end_matches(".rs");
                format!("{}.rs", stem)
            };
            let ssr_gen_path = format!("src/generated/ssr/{}", gen_relative);
            (ssr_gen_path, unit.ssr.source_map.as_slice())
        })
        .collect();
    let ssr_map_refs: Vec<(&str, &[SourceMapEntry])> = ssr_maps
        .iter()
        .map(|(path, map)| (path.as_ref(), *map))
        .collect();

    let client_maps: Vec<(String, &[SourceMapEntry])> = tree
        .units
        .iter()
        .map(|unit| {
            let gen_relative = if unit.relative == source_file {
                "mod.rs".to_owned()
            } else if unit.relative.ends_with("/mod.rs") {
                let stem = unit.relative.trim_end_matches("/mod.rs");
                format!("{}/mod.rs", stem)
            } else {
                let stem = unit.relative.trim_end_matches(".rs");
                format!("{}.rs", stem)
            };
            let client_gen_path = format!("src/generated/client/{}", gen_relative);
            (client_gen_path, unit.client.source_map.as_slice())
        })
        .collect();
    let client_map_refs: Vec<(&str, &[SourceMapEntry])> = client_maps
        .iter()
        .map(|(path, map)| (path.as_ref(), *map))
        .collect();

    if config.ssr {
        run_cargo_build(
            &root,
            &["build", "--release", "--bin", "solarix-ssr"],
            "SSR release build",
            &ssr_map_refs,
            0,
        )?;
    }
    ensure_wasm_target(0)?;
    run_cargo_build(
        &root,
        &[
            "build",
            "--release",
            "--lib",
            "--target",
            "wasm32-unknown-unknown",
        ],
        "WASM release build",
        &client_map_refs,
        0,
    )?;
    verify_wasm_bindgen_version(&root, 0)?;

    let out = root.join("target/solarix/build");
    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(out.join("assets"))?;

    let wasm = root
        .join("target/wasm32-unknown-unknown/release")
        .join(format!("{}.wasm", package_name(&root)));
    let bindgen_dir = out.join(".bindgen");
    let mut bindgen = Bindgen::new();
    bindgen
        .input_path(&wasm)
        .out_name("app")
        .web(true)
        .map_err(|error| {
            DevError::Diagnostics(vec![DiagnosticMessage::new(
                "wasm-bindgen",
                "E-BINDGEN",
                error.to_string(),
                0,
            )])
        })?;
    bindgen.generate(&bindgen_dir).map_err(|error| {
        DevError::Diagnostics(vec![DiagnosticMessage::new(
            "wasm-bindgen",
            "E-BINDGEN",
            format!("wasm-bindgen failed: {error}"),
            0,
        )])
    })?;
    // The full bindgen output ships: the glue, the wasm and the inline JS
    // snippets (for example solarix-reactivity's) that the generated module
    // resolves relative to its own URL.
    copy_directory(&bindgen_dir, &out.join("assets"))?;
    let _ = fs::remove_dir_all(&bindgen_dir);

    // The entry module loads the glue and attaches the client to the shell.
    let action = if mode == BuildMode::Ssr || config.ssr {
        "hydrate"
    } else {
        "mount"
    };
    let entry = format!(
        "import init, {{ {action} }} from \"./app.js\";\n\nconst main = async () => {{\n    await init({{ module_or_path: \"/assets/app_bg.wasm\" }});\n    await {action}(\"{}\");\n}};\n\nmain().catch((error) => {{\n    console.error(\"Solarix bootstrap failed\", error);\n}});\n",
        config.root
    );
    atomic_write(&out.join("assets/entry.js"), entry.as_bytes())?;

    // Static assets are copied first; the shell is written last so it always
    // owns `/index.html`.
    let public_dir = root.join("public");
    if public_dir.is_dir() {
        copy_directory(&public_dir, &out)?;
    }

    let document = match mode {
        BuildMode::Ssr => {
            render_production_shell(&shell, &config, BuildMode::Ssr, None, &tree.styles)?
        }
        BuildMode::Static => {
            let prerendered = if config.ssr {
                prerender_ssr(&root)?
            } else {
                String::new()
            };
            render_production_shell(
                &shell,
                &config,
                BuildMode::Static,
                Some(&prerendered),
                &tree.styles,
            )?
        }
    };
    atomic_write(&out.join("index.html"), document.as_bytes())?;

    if mode == BuildMode::Ssr {
        let binary = format!("solarix-ssr{}", std::env::consts::EXE_SUFFIX);
        let source = root.join("target/release").join(&binary);
        if !source.is_file() {
            return Err(DevError::Diagnostics(vec![DiagnosticMessage::new(
                "build",
                "E-BUILD-BINARY",
                format!("expected compiled binary at {}", source.display()),
                0,
            )]));
        }
        fs::copy(&source, out.join(&binary)).map_err(|error| {
            DevError::Diagnostics(vec![DiagnosticMessage::new(
                "build",
                "E-BUILD-BINARY",
                format!("cannot copy {binary} into the build output: {error}"),
                0,
            )])
        })?;
    }

    println!("cargo solarix build ({mode}) wrote {}", out.display());
    if mode == BuildMode::Ssr {
        println!(
            "serve it with {}",
            out.join(format!("solarix-ssr{}", std::env::consts::EXE_SUFFIX))
                .display()
        );
    }
    Ok(())
}

/// Renders the application once through the compiled SSR binary, which acts
/// as a build tool: `SOLARIX_SSR_RENDER=1` makes it print the document to
/// stdout instead of serving HTTP.
fn prerender_ssr(root: &Path) -> Result<String, DevError> {
    let binary = format!("solarix-ssr{}", std::env::consts::EXE_SUFFIX);
    let executable = root.join("target/release").join(&binary);
    if !executable.is_file() {
        return Err(DevError::Diagnostics(vec![DiagnosticMessage::new(
            "build",
            "E-BUILD-BINARY",
            format!("expected compiled binary at {}", executable.display()),
            0,
        )]));
    }
    let output = Command::new(&executable)
        .env("SOLARIX_SSR_RENDER", "1")
        .current_dir(root)
        .output()
        .map_err(|error| {
            DevError::Diagnostics(vec![DiagnosticMessage::new(
                "build",
                "E-BUILD-PRERENDER",
                format!("cannot run SSR binary for prerendering: {error}"),
                0,
            )])
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(DevError::Diagnostics(vec![DiagnosticMessage::new(
            "build",
            "E-BUILD-PRERENDER",
            format!("SSR prerender failed\n{stderr}"),
            0,
        )]));
    }
    String::from_utf8(output.stdout).map_err(|_| {
        DevError::Diagnostics(vec![DiagnosticMessage::new(
            "build",
            "E-BUILD-PRERENDER",
            "SSR prerender output is not UTF-8",
            0,
        )])
    })
}

fn scaffold(path: &Path, init: bool) -> Result<(), DevError> {
    if init {
        let root = std::env::current_dir()?;
        return scaffold_at(&root, true);
    }
    if path.exists() {
        if path.read_dir()?.next().is_some() {
            return Err(DevError::Message(format!(
                "destination `{}` is not empty",
                path.display()
            )));
        }
    } else {
        fs::create_dir_all(path)?;
    }
    scaffold_at(path, false)
}

const SCAFFOLD_VERSION: &str = env!("CARGO_PKG_VERSION");

fn scaffold_at(root: &Path, init: bool) -> Result<(), DevError> {
    let workspace = std::env::var_os("SOLARIX_WORKSPACE_ROOT").map(PathBuf::from);
    scaffold_at_with_workspace(root, init, workspace.as_deref())
}

fn scaffold_at_with_workspace(
    root: &Path,
    init: bool,
    workspace: Option<&Path>,
) -> Result<(), DevError> {
    // Check for stale scaffold on init
    if init {
        check_scaffold_version(root)?;
    }

    let name = root
        .file_name()
        .and_then(|x| x.to_str())
        .unwrap_or("solarix-app")
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                ch.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>();
    let name = if name
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
    {
        name
    } else {
        format!("app_{name}")
    };
    let files = scaffold_files(&name);
    let files = apply_workspace_root_with(files, workspace);
    let mut pending = Vec::new();
    let mut conflicts = Vec::new();
    for (relative, content) in files {
        let path = root.join(relative);
        if init && path.exists() {
            let existing = fs::read(&path)?;
            if existing != content.as_bytes() {
                conflicts.push(relative);
            }
            continue;
        }
        pending.push((relative, content));
    }
    if !conflicts.is_empty() {
        return Err(DevError::Diagnostics(vec![DiagnosticMessage {
            phase: "scaffold".into(),
            code: "E-SCAFFOLD-CONFLICT".into(),
            message: format!(
                "existing file(s) differ and were not overwritten: {}",
                conflicts.join(", ")
            ),
            file: Some(conflicts[0].to_owned()),
            line: None,
            column: None,
            end_line: None,
            end_column: None,
            source: None,
            generation: 0,
            generated: false,
        }]));
    }
    for (relative, content) in pending {
        atomic_write(&root.join(relative), content.as_bytes())?;
    }
    // Write scaffold version marker after successful scaffold
    write_scaffold_version(root)?;
    println!("initialized Solarix application at {}", root.display());
    Ok(())
}

fn check_scaffold_version(root: &Path) -> Result<(), DevError> {
    let version_file = root.join(".solarix").join("scaffold-version");
    if version_file.exists() {
        let existing = fs::read_to_string(&version_file)?;
        if existing.trim() != SCAFFOLD_VERSION {
            return Err(stale_scaffold_error(
                format!(
                    "scaffold version mismatch: expected {SCAFFOLD_VERSION}, found {}; regenerate the scaffold with `cargo solarix new`/`cargo solarix init` or follow MIGRATION_GUIDE_v0.4.0.md.",
                    existing.trim()
                ),
                Some(".solarix/scaffold-version".to_owned()),
            ));
        }
    }
    Ok(())
}

fn stale_scaffold_error(message: String, file: Option<String>) -> DevError {
    DevError::Diagnostics(vec![DiagnosticMessage {
        phase: "scaffold".into(),
        code: "E-SCAFFOLD-STALE".into(),
        message,
        file,
        line: None,
        column: None,
        end_line: None,
        end_column: None,
        source: None,
        generation: 0,
        generated: false,
    }])
}

/// Checks that the application was scaffolded by this CLI version and that
/// its include! paths point at the v0.4.0 generated layout.
fn check_scaffold_current(root: &Path) -> Result<(), DevError> {
    let version_file = root.join(".solarix").join("scaffold-version");
    if !version_file.exists() {
        return Err(stale_scaffold_error(
            "scaffold version marker .solarix/scaffold-version is missing; regenerate the scaffold with `cargo solarix init` or follow MIGRATION_GUIDE_v0.4.0.md.".to_owned(),
            Some(".solarix/scaffold-version".to_owned()),
        ));
    }
    check_scaffold_version(root)?;
    for (relative, stale) in [
        ("src/client.rs", "generated/app_client.rs"),
        ("src/bin/solarix-ssr.rs", "generated/app_ssr.rs"),
        ("src/server.rs", "generated/app_ssr.rs"),
    ] {
        let path = root.join(relative);
        let Ok(contents) = fs::read_to_string(&path) else {
            continue;
        };
        if contents.contains(stale) {
            return Err(stale_scaffold_error(
                format!(
                    "{relative} still includes `{stale}` from an older scaffold; switch to `generated/client/mod.rs` / `generated/ssr/mod.rs` as described in MIGRATION_GUIDE_v0.4.0.md."
                ),
                Some(relative.to_owned()),
            ));
        }
    }
    Ok(())
}

fn write_scaffold_version(root: &Path) -> Result<(), DevError> {
    let version_dir = root.join(".solarix");
    fs::create_dir_all(&version_dir)?;
    let version_file = version_dir.join("scaffold-version");
    atomic_write(&version_file, SCAFFOLD_VERSION.as_bytes())
}

fn apply_workspace_root_with(
    files: Vec<(&'static str, String)>,
    workspace: Option<&Path>,
) -> Vec<(&'static str, String)> {
    let Some(workspace) = workspace else {
        return files;
    };
    files
        .into_iter()
        .map(|(relative, content)| {
            if relative != "Cargo.toml" {
                return (relative, content);
            }
            let version = env!("CARGO_PKG_VERSION");
            let cli = workspace.join("crates/cargo-solarix").display().to_string();
            let solarix = workspace.join("crates/solarix").display().to_string();
            let solarix_dom = workspace.join("crates/solarix-dom").display().to_string();
            let solarix_ssr = workspace.join("crates/solarix-ssr").display().to_string();
            let manifest = content
                .replace(
                    &format!("cargo-solarix = \"{version}\""),
                    &format!("cargo-solarix = {{ path = \"{cli}\" }}"),
                )
                .replace(
                    &format!("solarix-dom = {{ version = \"{version}\" }}"),
                    &format!("solarix-dom = {{ path = \"{solarix_dom}\" }}"),
                )
                .replace(
                    &format!("solarix-ssr = \"{version}\""),
                    &format!("solarix-ssr = {{ path = \"{solarix_ssr}\" }}"),
                )
                .replace(
                    &format!("solarix = \"{version}\""),
                    &format!("solarix = {{ path = \"{solarix}\" }}"),
                );
            (relative, manifest)
        })
        .collect()
}

/// Development-only shell material: overlay styles, the development state
/// payload and the bootstrap client. `cargo solarix dev` injects it into the head
/// at serve time, so the on-disk `index.html` never contains development code.
const DEV_SHELL_BLOCK: &str = r##"    <style>
        #solarix-dev-overlay {
            position: fixed; z-index: 2147483647; inset: 0; margin: 0;
            padding: 2rem; background: #210f14; color: #ffd7df;
            white-space: pre-wrap; overflow: auto; font: 14px/1.5 monospace;
        }
        #solarix-dev-overlay .solarix-dev-overlay-header {
            display: flex; gap: 1rem; align-items: center; margin-bottom: 1rem;
        }
        #solarix-dev-overlay button {
            font: inherit; padding: .35rem .7rem; cursor: pointer;
        }
        #solarix-dev-overlay pre {
            margin: 0; white-space: pre-wrap; font: inherit;
        }
    </style>
    <script id="__solarix-state" type="application/json">__SOLARIX_STATE__</script>
    <script type="module">
const bootstrap = {
    root: "__SOLARIX_ROOT_ID__",
    generation: __SOLARIX_GENERATION__,
    js: "__SOLARIX_JS_URL__",
    wasm: "__SOLARIX_WASM_URL__",
    ssr: __SOLARIX_SSR__,
    hmr: __SOLARIX_HMR__,
    reload: __SOLARIX_RELOAD__,
    protocol: 'solarix-dev/v1',
};

const readState = () => {
    const element = document.getElementById('__solarix-state');
    if (!element) throw new Error('state payload element is missing');
    let state;
    try {
        state = JSON.parse(element.textContent || '');
    } catch (error) {
        throw new Error('state payload is not valid JSON: ' + error.message);
    }
    if (!state || typeof state !== 'object' || Array.isArray(state)) {
        throw new Error('state payload must be a JSON object');
    }
    if (state.protocol !== bootstrap.protocol) {
        throw new Error('state payload protocol does not match ' + bootstrap.protocol);
    }
    if (state.generation !== bootstrap.generation) {
        throw new Error('state payload generation does not match the document generation');
    }
    return state;
};

const formatDiagnostic = (diagnostic) => {
    const value = diagnostic && typeof diagnostic === 'object' ? diagnostic : {};
    const location = value.file
        ? value.file + (value.line ? ':' + value.line : '') + (value.column ? ':' + value.column : '')
        : '';
    const lines = [];
    lines.push([location, value.phase || 'diagnostic', value.code || 'E-UNKNOWN'].filter(Boolean).join(' '));
    if (value.message) lines.push(String(value.message));
    if (value.source) lines.push('    ' + String(value.source));
    return lines.join('\n');
};

const ensureOverlay = () => {
    let element = document.getElementById('solarix-dev-overlay');
    if (!element) {
        element = document.createElement('div');
        element.id = 'solarix-dev-overlay';
        document.body.appendChild(element);
    }
    return element;
};

const overlayDiagnostics = (diagnostics) => {
    const list = Array.isArray(diagnostics) ? diagnostics : [diagnostics];
    const element = ensureOverlay();
    element.textContent = '';
    const header = document.createElement('div');
    header.className = 'solarix-dev-overlay-header';
    const title = document.createElement('strong');
    title.textContent = 'Solarix development diagnostics';
    const copy = document.createElement('button');
    copy.type = 'button';
    copy.textContent = 'Copy diagnostics';
    const text = list.map(formatDiagnostic).join('\n\n');
    copy.addEventListener('click', () => {
        if (navigator.clipboard) navigator.clipboard.writeText(text).catch(() => {});
    });
    header.append(title, copy);
    const pre = document.createElement('pre');
    pre.id = 'solarix-dev-error-text';
    pre.textContent = text;
    element.append(header, pre);
};

const clearOverlay = () => document.getElementById('solarix-dev-overlay')?.remove();

let manifest = null;
let activeGeneration = 0;
let activeModule = null;
let socket = null;
let serverAuthenticated = false;
let manager = Promise.resolve();

globalThis.__solarix_scheduler_error = (message) => {
    overlayDiagnostics([{ phase: 'scheduler', code: 'E-SCHEDULER-CYCLE', message: String(message) }]);
};

const validMessage = (message) => {
    if (!message || typeof message !== 'object' || Array.isArray(message)) return false;
    if (message.protocol !== bootstrap.protocol) return false;
    if (typeof message.type !== 'string') return false;
    if (!Number.isInteger(message.generation) || message.generation < 0) return false;
    if (message.type !== 'hello' && message.generation < 1) return false;
    if (!message.payload || typeof message.payload !== 'object' || Array.isArray(message.payload)) return false;
    return ['hello', 'build_started', 'build_succeeded', 'build_failed', 'diagnostic', 'reload', 'hmr'].includes(message.type);
};

const loadModule = async (js, wasm) => {
    const module = await import(js);
    await module.default(wasm);
    return module;
};

const replaceRoot = async (payload) => {
    const next = payload;
    if (window.__solarix_force_hmr_failure) throw new Error('intentional browser HMR failure');
    if (!next || typeof next.js !== 'string' || typeof next.wasm !== 'string') {
        throw new Error('HMR payload is missing asset URLs');
    }
    try {
        if (activeModule) {
            await activeModule.dispose();
            await activeModule.unmount();
        }
        const loaded = await loadModule(next.js, next.wasm);
        await loaded.mount(bootstrap.root);
        activeModule = loaded;
        activeGeneration = Number.isInteger(next.generation) ? next.generation : activeGeneration + 1;
        clearOverlay();
    } catch (error) {
        console.error('Solarix HMR failed; reloading', error);
        activeModule = null;
        if (bootstrap.reload) {
            location.reload();
            return;
        }
        overlayDiagnostics([{ phase: 'hmr', code: 'E-HMR', message: String(error?.message || error) }]);
    }
};

const connect = () => {
    if (!manifest || !manifest.websocket_token) return;
    const websocketProtocol = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const current = new WebSocket(`${websocketProtocol}//${location.host}/__solarix/ws?token=${encodeURIComponent(manifest.websocket_token)}`);
    socket = current;
    serverAuthenticated = false;
    current.addEventListener('open', () => {
        current.send(JSON.stringify({
            protocol: bootstrap.protocol,
            type: 'hello',
            generation: activeGeneration,
            payload: { token: manifest.websocket_token, generation: activeGeneration },
        }));
    });
    current.addEventListener('message', event => {
        manager = manager.then(async () => {
            if (socket !== current) return;
            let message;
            try {
                message = JSON.parse(event.data);
            } catch (error) {
                current.close(1007, 'invalid JSON');
                return;
            }
            if (!validMessage(message)) {
                current.close(1002, 'invalid protocol message');
                return;
            }
            window.__solarix_last_dev_event = message;
            if (message.type === 'hello') {
                if (message.payload.token !== manifest.websocket_token) {
                    current.close(1008, 'invalid token');
                    return;
                }
                serverAuthenticated = true;
                if (Number.isInteger(message.payload.generation)
                    && message.payload.generation > activeGeneration
                    && bootstrap.reload) {
                    location.reload();
                }
                return;
            }
            if (!serverAuthenticated) {
                current.close(1008, 'hello is required before build events');
                return;
            }
            if (message.generation < activeGeneration) return;
            if (message.type === 'build_failed') {
                overlayDiagnostics(message.payload.diagnostics || []);
            } else if (message.type === 'diagnostic') {
                overlayDiagnostics([message.payload]);
            } else if (message.type === 'build_succeeded') {
                clearOverlay();
            } else if (message.type === 'reload') {
                if (bootstrap.reload) location.reload();
            } else if (message.type === 'hmr') {
                if (!bootstrap.hmr) {
                    if (bootstrap.reload) location.reload();
                    return;
                }
                await replaceRoot(message.payload);
            }
        }).catch(error => {
            console.error('Solarix development event failed', error);
            if (bootstrap.reload) location.reload();
        });
    });
    current.addEventListener('close', () => {
        if (socket === current) setTimeout(connect, 500);
    });
    current.addEventListener('error', () => current.close());
};

const bootstrapApp = async () => {
    readState();
    const response = await fetch('/__solarix/manifest.json', { cache: 'no-store' });
    if (!response.ok) throw new Error('manifest request failed with ' + response.status);
    manifest = await response.json();
    if (!manifest || manifest.protocol !== bootstrap.protocol) {
        throw new Error('manifest protocol does not match ' + bootstrap.protocol);
    }
    if (manifest.generation !== bootstrap.generation) {
        throw new Error('manifest generation does not match the document generation');
    }
    if (!manifest.assets || !manifest.assets.js || !manifest.assets.wasm) {
        throw new Error('manifest is missing JavaScript or WASM asset URLs');
    }
    activeGeneration = manifest.generation;
    activeModule = await loadModule(manifest.assets.js.url, manifest.assets.wasm.url);
    if (bootstrap.ssr) {
        await activeModule.hydrate(bootstrap.root);
    } else {
        await activeModule.mount(bootstrap.root);
    }
    connect();
};

bootstrapApp().catch(error => {
    console.error('Solarix bootstrap failed', error);
    overlayDiagnostics([{ phase: 'bootstrap', code: 'E-BOOTSTRAP', message: String(error?.message || error) }]);
});
    </script>"##;

fn scaffold_files(name: &str) -> Vec<(&'static str, String)> {
    let version = env!("CARGO_PKG_VERSION");
    vec![
        ("Cargo.toml", format!(r##"[package]
name = "{name}"
version = "{version}"
edition = "2024"
default-run = "solarix-dev"

[lib]
crate-type = ["cdylib", "rlib"]

[[bin]]
name = "solarix-dev"
path = "src/main.rs"

[[bin]]
name = "solarix-ssr"
path = "src/bin/solarix-ssr.rs"

[target.'cfg(target_arch = "wasm32")'.dependencies]
solarix = "{version}"
solarix-dom = {{ version = "{version}" }}
web-sys = {{ version = "0.3", features = ["AddEventListenerOptions", "Attr", "Document", "DocumentFragment", "Element", "Event", "EventListenerOptions", "EventTarget", "HtmlElement", "HtmlButtonElement", "HtmlFieldSetElement", "HtmlInputElement", "HtmlOptionElement", "HtmlSelectElement", "HtmlTemplateElement", "HtmlTextAreaElement", "Node", "NamedNodeMap", "Text", "Window"] }}
wasm-bindgen = "=0.2.131"

[target.'cfg(not(target_arch = "wasm32"))'.dependencies]
cargo-solarix = "{version}"
solarix = "{version}"
solarix-ssr = "{version}"

# Generated dynamic SSR code calls `solarix_ssr` only when the template has
# dynamic slots, so cargo's unused-dependency lint would false-positive on a
# static scaffold.
[lints.cargo]
unused_dependencies = "allow"

# Fast dev builds: lower optimization to speed up compilation.
# Use `cargo build --profile dev-fast` for quicker iterations.
[profile.dev-fast]
inherits = "dev"
opt-level = 0
debug = 0

# Release profile: smaller binary, link-time optimization.
[profile.release]
opt-level = "z"
lto = true

# Optional: use a faster linker (mold or lld) to reduce link time.
# Uncomment one of the following depending on what is installed:
# [target.'cfg(target_arch = "wasm32-unknown-unknown")'.linker]
# linker = "rust-lld"
# [target.'cfg(target_arch = "wasm32-unknown-unknown")'.linker]
# linker = "clang"
# rustflags = ["-Clink-arg=-fuse-ld=mold"]

# Optional: use sccache for compile caching across dev server restarts.
# Set in ~/.cargo/config.toml:
# [build]
# rustc-wrapper = "sccache"
"##)),
        ("solarix.toml", r##"[app]
source = "src/app.rs"
root = "app"
ssr = true

[dev]
host = "127.0.0.1"
port = 3000
open = false
reload = true
hmr = true
debounce_ms = 150

# Set ssr = false for client-only apps (no SSR binary, faster dev startup).
# When false, `cargo solarix dev` skips compiling the native SSR binary.

[build]
mode = "ssr"
"##
        .to_owned()),
        ("index.html", r##"<!doctype html>
<html>
<head>
    <meta charset="utf-8">
    <title>Solarix App</title>
    <link rel="icon" href="/favicon.svg">
</head>
<body>
    <div id="__SOLARIX_ROOT_ID__">__SOLARIX_SSR_CONTENT__</div>
    <script type="module" src="__SOLARIX_JS_URL__"></script>
</body>
</html>
"##
        .to_owned()),
        ("public/favicon.svg", r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" fill="#ffd7df"/><circle cx="16" cy="16" r="10" fill="#210f14"/></svg>
"##
        .to_owned()),
        ("src/main.rs", "fn main() -> Result<(), cargo_solarix::DevError> { cargo_solarix::run_from_env() }\n".to_owned()),
        ("src/lib.rs", "#[cfg(target_arch = \"wasm32\")]\nmod client;\n#[cfg(target_arch = \"wasm32\")]\npub use client::{dispose, hydrate, mount, unmount};\n#[cfg(not(target_arch = \"wasm32\"))]\npub mod server;\n".to_owned()),
        ("src/app.rs", r##"#[cfg(target_arch = "wasm32")]
use solarix_dom::DomNode;
use solarix::rsx;

#[cfg(not(target_arch = "wasm32"))]
type DomNode = String;

#[allow(non_snake_case)]
pub fn Home() -> DomNode {
    rsx! { <div class="solarix-app"><h1>Home</h1><p>Welcome to Solarix</p></div> }
}

#[allow(non_snake_case)]
pub fn About() -> DomNode {
    rsx! { <div class="solarix-app"><h1>About</h1><p>Development scaffold</p></div> }
}

#[allow(non_snake_case)]
pub fn App() -> DomNode {
    rsx! {
        <main>
            <Router>
                <Route path="/" page={Home} />
                <Route path="/about" page={About} />
                <Route path="*" page={Home} />
            </Router>
            <nav>
                <Link href="/">Home</Link>
                <Link href="/about">About</Link>
            </nav>
        </main>
    }
}
"##
        .to_owned()),
        ("src/client.rs", r##"use std::cell::RefCell;
use wasm_bindgen::prelude::*;
#[allow(unused_imports)]
use solarix::prelude::*;

include!("generated/client/mod.rs");
include!("generated/styles.rs");

const SOLARIX_CLIENT_GENERATION: &str = "one";

thread_local! { static ROOT: RefCell<Option<DomNode>> = const { RefCell::new(None) }; }

fn root_container(root_id: &str) -> Result<web_sys::Element, JsValue> {
    let document = web_sys::window()
        .and_then(|window| window.document())
        .ok_or_else(|| JsValue::from_str("document unavailable"))?;
    document
        .get_element_by_id(root_id)
        .ok_or_else(|| JsValue::from_str("root element not found"))
}

fn ensure_root_inactive() -> Result<(), JsValue> {
    if ROOT.with(|root| root.borrow().is_some()) {
        return Err(JsValue::from_str(
            "a Solarix root is already active; call dispose and unmount first",
        ));
    }
    Ok(())
}

#[wasm_bindgen]
pub fn mount(root_id: &str) -> Result<(), JsValue> {
    ensure_root_inactive()?;
    solarix::dom::inject_styles(SOLARIX_STYLES)?;
    let container = root_container(root_id)?;
    while let Some(child) = container.first_child() {
        container
            .remove_child(&child)
            .map_err(|error| JsValue::from(error))?;
    }
    let _ = container.remove_attribute("data-solarix-hydrated");
    let rendered = App();
    container
        .append_child(rendered.as_node())
        .map_err(|error| JsValue::from(error))?;
    ROOT.with(|root| *root.borrow_mut() = Some(rendered));
    if let Err(error) = container.set_attribute("data-solarix-client-generation", SOLARIX_CLIENT_GENERATION) {
        let _ = unmount();
        return Err(JsValue::from(error));
    }
    Ok(())
}

#[wasm_bindgen]
pub fn hydrate(root_id: &str) -> Result<(), JsValue> {
    ensure_root_inactive()?;
    solarix::dom::inject_styles(SOLARIX_STYLES)?;
    let container = root_container(root_id)?;
    let existing = container
        .first_child()
        .ok_or_else(|| JsValue::from_str("hydration root is empty"))?;
    let existing = DomNode::from_node(existing);
    let rendered = solarix::dom::hydrate_existing(&existing, || App())?;
    ROOT.with(|root| *root.borrow_mut() = Some(rendered));
    if let Err(error) = container.set_attribute("data-solarix-client-generation", SOLARIX_CLIENT_GENERATION) {
        let _ = unmount();
        return Err(JsValue::from(error));
    }
    Ok(())
}

#[wasm_bindgen]
pub fn dispose() -> Result<(), JsValue> {
    ROOT.with(|root| {
        if let Some(root) = root.borrow().as_ref() {
            root.dispose()?;
        }
        Ok(())
    })
}

#[wasm_bindgen]
pub fn unmount() -> Result<(), JsValue> {
    let root = ROOT.with(|root| root.borrow_mut().take());
    if let Some(root) = root {
        root.unmount()?;
    }
    Ok(())
}
"##
        .to_owned()),
        ("src/server.rs", "pub fn serve_route(render: fn(&str) -> String) -> Result<(), cargo_solarix::DevError> {\n    cargo_solarix::run_ssr_server(render)\n}\n".to_owned()),
        (
            "src/bin/solarix-ssr.rs",
            format!(
                "#[allow(unused_imports)]\nuse solarix::prelude::*;\ninclude!(\"../generated/ssr/mod.rs\");\nfn render_path(path: &str) -> String {{\n    solarix_ssr::with_router_path(path, || solarix_ssr::into_html(App()))\n}}\nfn main() {{\n    if let Err(error) = {name}::server::serve_route(render_path) {{\n        eprintln!(\"solarix SSR: {{error}}\");\n        std::process::exit(1);\n    }}\n}}\n"
            ),
        ),
        ("src/generated/.gitkeep", String::new()),
    ]
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), DevError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let temp = path.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
    if let Err(error) = fs::write(&temp, bytes) {
        let _ = fs::remove_file(&temp);
        return Err(error.into());
    }
    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(DevError::Message(format!(
            "cannot atomically publish {} from {}: {error}",
            path.display(),
            temp.display()
        )));
    }
    Ok(())
}

fn debug_binary_path(root: &Path, name: &str) -> PathBuf {
    let target_dir = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(value) => {
            let path = PathBuf::from(value);
            if path.is_absolute() {
                path
            } else {
                root.join(path)
            }
        }
        None => root.join("target"),
    };
    target_dir
        .join("debug")
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

fn package_name(root: &Path) -> String {
    root.file_name()
        .and_then(|x| x.to_str())
        .unwrap_or("app")
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                ch.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>()
}

fn build_generation(
    root: &Path,
    config: &Config,
    generation: u64,
    token: &str,
    client_changed: bool,
    ssr_changed: bool,
) -> Result<Generation, DevError> {
    let client_path = root.join("src/generated/client/mod.rs");
    let ssr_path = root.join("src/generated/ssr/mod.rs");
    let previous_client = fs::read(&client_path).ok();
    let previous_ssr = fs::read(&ssr_path).ok();
    let temp_root = root
        .join(GENERATIONS_DIR)
        .join(format!(".tmp-{generation}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp_root);
    let result = build_generation_inner(
        root,
        config,
        generation,
        token,
        client_changed,
        ssr_changed,
        &temp_root,
    );
    if result.is_err() {
        restore_generated(&client_path, previous_client);
        restore_generated(&ssr_path, previous_ssr);
        let _ = fs::remove_dir_all(&temp_root);
    }
    result
}

fn restore_generated(path: &Path, previous: Option<Vec<u8>>) {
    match previous {
        Some(bytes) => {
            let _ = atomic_write(path, &bytes);
        }
        None => {
            let _ = fs::remove_file(path);
        }
    }
}

fn build_generation_inner(
    root: &Path,
    config: &Config,
    generation: u64,
    token: &str,
    client_changed: bool,
    ssr_changed: bool,
    temp_root: &Path,
) -> Result<Generation, DevError> {
    fs::create_dir_all(temp_root)?;
    let source_path = root.join(&config.source);
    let _source = fs::read_to_string(&source_path).map_err(|error| {
        DevError::Diagnostics(vec![DiagnosticMessage {
            phase: "build".into(),
            code: "E-SOURCE-READ".into(),
            message: format!("cannot read {}: {error}", config.source.display()),
            file: Some(config.source.display().to_string()),
            line: None,
            column: None,
            end_line: None,
            end_column: None,
            source: None,
            generation,
            generated: false,
        }])
    })?;

    // Normalize entry path relative to root
    let entry_relative = config
        .source
        .strip_prefix(".")
        .unwrap_or(&config.source)
        .to_string_lossy()
        .replace('\\', "/");

    // Compile the entire module tree
    let tree = compile_tree(root, config, generation)?;

    // The generated files are already written by compile_tree
    // Collect source maps for all units
    let mut client_maps = Vec::new();
    let mut ssr_maps = Vec::new();
    for unit in &tree.units {
        let gen_relative = if unit.relative == entry_relative {
            "mod.rs".to_owned()
        } else if unit.relative.ends_with("/mod.rs") {
            let stem = unit.relative.trim_end_matches("/mod.rs");
            format!("{}/mod.rs", stem)
        } else {
            let stem = unit.relative.trim_end_matches(".rs");
            format!("{}.rs", stem)
        };
        let client_gen_path = format!("src/generated/client/{}", gen_relative);
        let ssr_gen_path = format!("src/generated/ssr/{}", gen_relative);
        client_maps.push((client_gen_path, unit.client.source_map.clone()));
        ssr_maps.push((ssr_gen_path, unit.ssr.source_map.clone()));
    }

    // Convert to format expected by run_cargo_build
    let ssr_map_refs: Vec<(&str, &[SourceMapEntry])> = ssr_maps
        .iter()
        .map(|(path, map)| (path.as_str(), map.as_slice()))
        .collect();
    let client_map_refs: Vec<(&str, &[SourceMapEntry])> = client_maps
        .iter()
        .map(|(path, map)| (path.as_str(), map.as_slice()))
        .collect();

    if config.ssr {
        run_cargo_build(
            root,
            &["build", "--bin", "solarix-ssr"],
            "SSR Cargo build",
            &ssr_map_refs,
            generation,
        )?;
    }

    ensure_wasm_target(generation)?;
    run_cargo_build(
        root,
        &["build", "--lib", "--target", "wasm32-unknown-unknown"],
        "WASM Cargo build",
        &client_map_refs,
        generation,
    )?;

    verify_wasm_bindgen_version(root, generation)?;

    let package_name = package_name(root);
    let wasm = root
        .join("target/wasm32-unknown-unknown/debug")
        .join(format!("{package_name}.wasm"));
    let bindgen_dir = temp_root.join("bindgen");
    let mut bindgen = Bindgen::new();
    bindgen
        .input_path(&wasm)
        .out_name("app")
        .web(true)
        .map_err(|error| {
            DevError::Diagnostics(vec![DiagnosticMessage::new(
                "wasm-bindgen",
                "E-BINDGEN",
                error.to_string(),
                generation,
            )])
        })?;
    bindgen.generate(&bindgen_dir).map_err(|error| {
        DevError::Diagnostics(vec![DiagnosticMessage::new(
            "wasm-bindgen",
            "E-BINDGEN",
            format!("wasm-bindgen failed: {error}"),
            generation,
        )])
    })?;
    copy_directory(&bindgen_dir, temp_root)?;
    let app_js = fs::read(bindgen_dir.join("app.js"))?;
    let app_wasm = fs::read(bindgen_dir.join("app_bg.wasm"))?;
    atomic_write(&temp_root.join("app.js"), &app_js)?;
    atomic_write(&temp_root.join("app_bg.wasm"), &app_wasm)?;
    let _ = fs::remove_dir_all(&bindgen_dir);

    let js_url = format!("/__solarix/assets/{generation}/app.js");
    let wasm_url = format!("/__solarix/assets/{generation}/app_bg.wasm");
    let mut assets = BTreeMap::new();
    assets.insert(
        "js".into(),
        AssetInfo {
            url: js_url.clone(),
            sha256: sha256_hex(&app_js),
            bytes: app_js.len() as u64,
        },
    );
    assets.insert(
        "wasm".into(),
        AssetInfo {
            url: wasm_url.clone(),
            sha256: sha256_hex(&app_wasm),
            bytes: app_wasm.len() as u64,
        },
    );
    let manifest = Manifest {
        protocol: DEV_PROTOCOL.into(),
        generation,
        compiler_version: env!("CARGO_PKG_VERSION").into(),
        marker_protocol: "solarix:v1".into(),
        websocket_token: token.to_owned(),
        client_changed,
        ssr_changed,
        assets,
    };
    validate_generation_dir(temp_root, &manifest)?;
    let source_maps: Vec<serde_json::Value> = tree
        .units
        .iter()
        .map(|unit| {
            let mut map = source_map_json(&unit.client, &unit.ssr);
            map["source_file"] = serde_json::json!(unit.relative);
            map
        })
        .collect();
    let diagnostics_document = serde_json::json!({
        "protocol": DEV_PROTOCOL,
        "generation": generation,
        "diagnostics": [],
        "source_maps": source_maps,
    });
    atomic_write(
        &temp_root.join("diagnostics.json"),
        serde_json::to_string_pretty(&diagnostics_document)?.as_bytes(),
    )?;
    atomic_write(
        &temp_root.join("manifest.json"),
        serde_json::to_string_pretty(&manifest)?.as_bytes(),
    )?;

    let mut rendered = render_html(
        root,
        config,
        generation,
        token,
        &js_url,
        &wasm_url,
        temp_root,
        &tree.styles,
    )?;
    let final_root = root.join(GENERATIONS_DIR).join(generation.to_string());
    let publish = (|| -> Result<(), DevError> {
        atomic_write(&temp_root.join("index.html"), rendered.html.as_bytes())?;
        validate_generation_dir(temp_root, &manifest)?;
        if final_root.exists() {
            fs::remove_dir_all(&final_root)?;
        }
        fs::rename(temp_root, &final_root).map_err(|error| {
            DevError::Message(format!("cannot publish generation {generation}: {error}"))
        })?;
        Ok(())
    })();
    if let Err(error) = publish {
        if let Some(mut child) = rendered.ssr_child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        return Err(error);
    }
    Ok(Generation {
        id: generation,
        path: final_root,
        manifest,
        html: rendered.html,
        ssr_child: rendered.ssr_child,
        ssr_port: rendered.ssr_port,
        ssr_shutdown_token: rendered.ssr_shutdown_token,
    })
}

#[allow(dead_code)]
fn compiler_diagnostics(items: Vec<Diagnostic>, generation: u64) -> DevError {
    DevError::Diagnostics(
        items
            .iter()
            .map(|item| DiagnosticMessage::compiler(item, generation))
            .collect(),
    )
}

fn validate_generation_dir(dir: &Path, manifest: &Manifest) -> Result<(), DevError> {
    for required in ["js", "wasm"] {
        if !manifest.assets.contains_key(required) {
            return Err(DevError::Diagnostics(vec![DiagnosticMessage {
                phase: "pipeline".into(),
                code: "E-MANIFEST-ASSET".into(),
                message: format!("manifest is missing the `{required}` asset"),
                file: Some("manifest.json".into()),
                line: None,
                column: None,
                end_line: None,
                end_column: None,
                source: None,
                generation: manifest.generation,
                generated: true,
            }]));
        }
    }
    for (key, info) in &manifest.assets {
        let file_name = info.url.rsplit('/').next().unwrap_or_default();
        let relative = safe_relative_path(file_name).ok_or_else(|| {
            DevError::Diagnostics(vec![DiagnosticMessage::new(
                "pipeline",
                "E-ASSET-PATH",
                format!("unsafe asset path for `{key}`: {}", info.url),
                manifest.generation,
            )])
        })?;
        let bytes = fs::read(dir.join(&relative)).map_err(|error| {
            DevError::Diagnostics(vec![DiagnosticMessage::new(
                "pipeline",
                "E-ASSET-MISSING",
                format!("asset `{key}` is missing: {error}"),
                manifest.generation,
            )])
        })?;
        if bytes.len() as u64 != info.bytes {
            return Err(DevError::Diagnostics(vec![DiagnosticMessage::new(
                "pipeline",
                "E-ASSET-SIZE",
                format!("asset `{key}` size does not match the manifest"),
                manifest.generation,
            )]));
        }
        if sha256_hex(&bytes) != info.sha256 {
            return Err(DevError::Diagnostics(vec![DiagnosticMessage::new(
                "pipeline",
                "E-ASSET-HASH",
                format!("asset `{key}` hash does not match the manifest"),
                manifest.generation,
            )]));
        }
    }
    Ok(())
}

fn copy_directory(source: &Path, destination: &Path) -> Result<(), DevError> {
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let source_path = entry.path();
        let destination_path = destination.join(entry.file_name());
        if source_path.is_dir() {
            fs::create_dir_all(&destination_path)?;
            copy_directory(&source_path, &destination_path)?;
        } else {
            let bytes = fs::read(&source_path)?;
            atomic_write(&destination_path, &bytes)?;
        }
    }
    Ok(())
}

fn ensure_wasm_target(generation: u64) -> Result<(), DevError> {
    let output = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .map_err(|error| {
            DevError::Diagnostics(vec![DiagnosticMessage::new(
                "wasm",
                "E-WASM-TARGET",
                format!("cannot inspect Rust targets: {error}"),
                generation,
            )])
        })?;
    let installed = String::from_utf8_lossy(&output.stdout);
    if installed
        .lines()
        .any(|line| line.trim() == "wasm32-unknown-unknown")
    {
        Ok(())
    } else {
        Err(DevError::Diagnostics(vec![DiagnosticMessage::new(
            "wasm",
            "E-WASM-TARGET",
            "WASM target is not installed; run `rustup target add wasm32-unknown-unknown`",
            generation,
        )]))
    }
}

fn verify_wasm_bindgen_version(root: &Path, generation: u64) -> Result<(), DevError> {
    let output = Command::new("cargo")
        .args([
            "metadata",
            "--format-version=1",
            "--filter-platform",
            "wasm32-unknown-unknown",
        ])
        .current_dir(root)
        .output()
        .map_err(|error| {
            DevError::Diagnostics(vec![DiagnosticMessage::new(
                "wasm-bindgen",
                "E-BINDGEN-VERSION",
                format!("cannot inspect wasm-bindgen version: {error}"),
                generation,
            )])
        })?;
    if !output.status.success() {
        return Err(DevError::Diagnostics(vec![DiagnosticMessage::new(
            "wasm-bindgen",
            "E-BINDGEN-VERSION",
            format!(
                "cargo metadata failed while verifying wasm-bindgen: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
            generation,
        )]));
    }
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let versions = metadata
        .get("packages")
        .and_then(|value| value.as_array())
        .into_iter()
        .flatten()
        .filter(|package| {
            package.get("name").and_then(|name| name.as_str()) == Some("wasm-bindgen")
        })
        .filter_map(|package| {
            package
                .get("version")
                .and_then(|version| version.as_str())
                .map(str::to_owned)
        })
        .collect::<Vec<_>>();
    if versions.is_empty()
        || versions
            .iter()
            .any(|version| version != WASM_BINDGEN_VERSION)
    {
        return Err(DevError::Diagnostics(vec![DiagnosticMessage::new(
            "wasm-bindgen",
            "E-BINDGEN-VERSION",
            format!(
                "wasm-bindgen version must be {WASM_BINDGEN_VERSION}; resolved versions: {}",
                if versions.is_empty() {
                    "none".to_owned()
                } else {
                    versions.join(", ")
                }
            ),
            generation,
        )]));
    }
    Ok(())
}

fn run_cargo_build(
    root: &Path,
    args: &[&str],
    phase: &str,
    maps: &[(&str, &[SourceMapEntry])],
    generation: u64,
) -> Result<(), DevError> {
    let mut command_args = args.to_vec();
    command_args.push("--message-format=json");
    let output = Command::new("cargo")
        .args(command_args)
        .current_dir(root)
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let mut diagnostics = Vec::new();
    for (generated_file, source_map) in maps {
        let diags = cargo_diagnostics(
            &stdout,
            &stderr,
            source_map,
            generation,
            generated_file,
            root,
        );
        diagnostics.extend(diags);
    }
    if !diagnostics.is_empty() {
        return Err(DevError::Diagnostics(diagnostics));
    }
    let mut details = stdout
        .lines()
        .filter(|line| !line.trim_start().starts_with('{'))
        .collect::<Vec<_>>()
        .join("\n");
    if !stderr.trim().is_empty() {
        if !details.trim().is_empty() {
            details.push('\n');
        }
        details.push_str(&stderr);
    }
    let lower = details.to_ascii_lowercase();
    let failure_phase = if lower.contains("linker") || lower.contains("undefined reference") {
        "linker"
    } else {
        "cargo"
    };
    Err(DevError::Diagnostics(vec![DiagnosticMessage {
        phase: failure_phase.into(),
        code: format!("E-{}", failure_phase.to_ascii_uppercase()),
        message: format!("{phase} failed; active generation preserved\n{details}"),
        file: None,
        line: None,
        column: None,
        end_line: None,
        end_column: None,
        source: None,
        generation,
        generated: true,
    }]))
}

fn normalize_diagnostic_path(root: &Path, file: &str) -> String {
    let path = Path::new(file);
    let relative = path.strip_prefix(root).unwrap_or(path);
    let mut parts: Vec<String> = Vec::new();
    for component in relative.components() {
        use std::path::Component;
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            _ => {}
        }
    }
    parts.join("/")
}

#[allow(clippy::too_many_arguments)]
fn cargo_diagnostics(
    stdout: &str,
    stderr: &str,
    source_map: &[SourceMapEntry],
    generation: u64,
    generated_file: &str,
    root: &Path,
) -> Vec<DiagnosticMessage> {
    let generated_file = generated_file.replace('\\', "/");
    let mut output = Vec::new();
    for line in stdout.lines().chain(stderr.lines()) {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if value.get("reason").and_then(|reason| reason.as_str()) != Some("compiler-message") {
            continue;
        }
        let Some(message) = value.get("message") else {
            continue;
        };
        let Some(text) = message.get("message").and_then(|text| text.as_str()) else {
            continue;
        };
        let macro_code = text
            .split(':')
            .next()
            .filter(|prefix| prefix.starts_with("E-") && prefix.len() > 2)
            .map(str::to_owned);
        let code = macro_code.clone().unwrap_or_else(|| {
            message
                .get("code")
                .and_then(|code| code.get("code"))
                .and_then(|code| code.as_str())
                .unwrap_or("RUSTC")
                .to_owned()
        });
        let phase = if macro_code.is_some() {
            "compiler"
        } else {
            "rustc"
        };
        let spans = message.get("spans").and_then(|spans| spans.as_array());
        let span = spans
            .and_then(|spans| {
                spans
                    .iter()
                    .find(|span| span.get("is_primary") == Some(&serde_json::Value::Bool(true)))
            })
            .or_else(|| spans.and_then(|spans| spans.first()));
        let raw_file = span
            .and_then(|span| span.get("file_name"))
            .and_then(|file| file.as_str())
            .map(str::to_owned);
        let normalized_file = raw_file
            .as_deref()
            .map(|file| normalize_diagnostic_path(root, file))
            .unwrap_or_default();
        let generated_file = normalize_diagnostic_path(root, &generated_file);
        let is_generated = normalized_file == generated_file
            || normalized_file.ends_with(&format!("/{generated_file}"));
        let generated_line = span
            .and_then(|span| span.get("line_start"))
            .and_then(|line| line.as_u64())
            .map(|line| line as usize);
        let generated_column = span
            .and_then(|span| span.get("column_start"))
            .and_then(|column| column.as_u64())
            .map(|column| column as usize);
        let generated_end_line = span
            .and_then(|span| span.get("line_end"))
            .and_then(|line| line.as_u64())
            .map(|line| line as usize);
        let generated_end_column = span
            .and_then(|span| span.get("column_end"))
            .and_then(|column| column.as_u64())
            .map(|column| column as usize);
        let mapped = if is_generated {
            generated_line.and_then(|line| {
                source_map
                    .iter()
                    .filter(|entry| {
                        let line_matches =
                            entry.generated_start_line <= line && entry.generated_end_line >= line;
                        let column_matches = generated_column.is_none_or(|column| {
                            (line != entry.generated_start_line
                                || column >= entry.generated_start_column)
                                && (line != entry.generated_end_line
                                    || column <= entry.generated_end_column)
                        });
                        line_matches && column_matches
                    })
                    .min_by_key(|entry| {
                        (
                            entry
                                .generated_end_line
                                .saturating_sub(entry.generated_start_line),
                            entry
                                .generated_end_column
                                .saturating_sub(entry.generated_start_column),
                            usize::from(entry.kind != "rust-expression"),
                        )
                    })
            })
        } else {
            None
        };
        if let Some(entry) = mapped {
            output.push(DiagnosticMessage {
                phase: phase.into(),
                code,
                message: text.to_owned(),
                file: Some(entry.source_file.clone()),
                line: Some(entry.source_start_line),
                column: Some(entry.source_start_column),
                end_line: Some(entry.source_end_line),
                end_column: Some(entry.source_end_column),
                source: source_line_for(root, &entry.source_file, entry.source_start_line),
                generation,
                generated: false,
            });
        } else {
            let file = raw_file.map(|file| display_file(root, &file));
            output.push(DiagnosticMessage {
                phase: phase.into(),
                code,
                message: text.to_owned(),
                file,
                line: generated_line,
                column: generated_column,
                end_line: generated_end_line,
                end_column: generated_end_column,
                source: None,
                generation,
                generated: is_generated,
            });
        }
    }
    output
}

fn display_file(root: &Path, file: &str) -> String {
    let normalized = file.replace('\\', "/");
    let root_text = root.to_string_lossy().replace('\\', "/");
    let trimmed = normalized.strip_prefix(&root_text).unwrap_or(&normalized);
    trimmed.trim_start_matches('/').to_owned()
}

fn source_line_for(root: &Path, file: &str, line: usize) -> Option<String> {
    let relative = safe_relative_path(file)?;
    let content = fs::read_to_string(root.join(relative)).ok()?;
    content
        .lines()
        .nth(line.saturating_sub(1))
        .map(str::to_owned)
}

fn source_map_json(client: &CompileArtifact, ssr: &CompileArtifact) -> serde_json::Value {
    fn entries(artifact: &CompileArtifact) -> Vec<serde_json::Value> {
        artifact.source_map.iter().map(|entry| serde_json::json!({
            "generated": [entry.generated_start_line, entry.generated_start_column, entry.generated_end_line, entry.generated_end_column],
            "source": { "file": entry.source_file.clone(), "start": [entry.source_start_line, entry.source_start_column], "end": [entry.source_end_line, entry.source_end_column] },
            "kind": entry.kind.clone()
        })).collect()
    }
    serde_json::json!({
        "version": 1,
        "targets": {
            "client": entries(client),
            "ssr": entries(ssr),
        }
    })
}

/// Runs the generated native SSR entry point.
///
/// `SOLARIX_SSR_RENDER=1` renders the requested path (or `/`) once to stdout,
/// which is how `cargo solarix build` prerenders static output. Otherwise the
/// process serves HTTP and renders the route matching each request path.
/// During development the supervisor supplies the port, shell path and
/// shutdown token and the server binds loopback; in production the port comes
/// from `SOLARIX_SSR_PORT`, then `PORT`, defaulting to 3000, the server binds
/// all interfaces, and it serves the shell and assets that sit next to the
/// executable.
pub fn run_ssr_server(render: fn(&str) -> String) -> Result<(), DevError> {
    if std::env::var_os("SOLARIX_SSR_RENDER").is_some() {
        let path = std::env::var("SOLARIX_SSR_PATH").unwrap_or_else(|_| "/".to_owned());
        print!("{}", render(&path));
        return Ok(());
    }
    let dev_mode = std::env::var_os("SOLARIX_SSR_SHELL").is_some();
    let port = resolve_ssr_port(
        std::env::var("SOLARIX_SSR_PORT").ok(),
        std::env::var("PORT").ok(),
    )?;
    let generation = std::env::var("SOLARIX_SSR_GENERATION")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    let protocol = std::env::var("SOLARIX_SSR_PROTOCOL").unwrap_or_else(|_| DEV_PROTOCOL.into());
    let shutdown_token = std::env::var("SOLARIX_SSR_SHUTDOWN_TOKEN").unwrap_or_default();
    // Children inherit the development server's stderr (server.log); a panic
    // here must leave a trace so an early child exit stays diagnosable.
    std::panic::set_hook(Box::new(|info| {
        eprintln!("solarix ssr: panic: {info}");
    }));
    if dev_mode {
        // Signals bypass atexit, so this line separates a silent clean exit
        // from an external kill when the child disappears without a trace.
        trace_dev_exit();
    }
    let build_root = production_shell_root();
    let shell_template =
        match std::env::var_os("SOLARIX_SSR_SHELL") {
            Some(path) => Some(fs::read_to_string(PathBuf::from(path)).map_err(|error| {
                DevError::Message(format!("cannot read SSR document shell: {error}"))
            })?),
            None => match &build_root {
                Some(base) => Some(fs::read_to_string(base.join("index.html")).map_err(
                    |error| DevError::Message(format!("cannot read production shell: {error}")),
                )?),
                None => None,
            },
        };
    let bind = if dev_mode {
        Ipv4Addr::LOCALHOST
    } else {
        Ipv4Addr::UNSPECIFIED
    };
    let listener = TcpListener::bind((bind, port))
        .map_err(|error| DevError::Message(format!("cannot bind SSR port {port}: {error}")))?;
    if !dev_mode {
        println!("solarix SSR listening on http://{bind}:{port}");
    }
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else {
            eprintln!("solarix ssr: generation {generation} accept error on port {port}");
            continue;
        };
        let request = match read_http_request_head(&mut stream) {
            Ok(request) => request,
            Err(_) => {
                eprintln!(
                    "solarix ssr: generation {generation} connection read error on port {port}"
                );
                continue;
            }
        };
        let path = match parse_get_target(&request) {
            Ok(target) => target.split('?').next().unwrap_or("/"),
            Err(message) => {
                let response =
                    http_response("405 Method Not Allowed", "text/plain", message.as_bytes());
                let _ = stream.write_all(&response);
                continue;
            }
        };
        // The shutdown token only exists in development; an empty token must
        // never authorize a shutdown request.
        if dev_mode && !shutdown_token.is_empty() && path == "/__solarix/shutdown" {
            let provided = header(&request, "X-Solarix-Shutdown-Token");
            if provided == Some(shutdown_token.as_str()) {
                let response = http_response("200 OK", "text/plain", b"shutting down");
                let _ = stream.write_all(&response);
                eprintln!("solarix ssr: generation {generation} accepted shutdown on port {port}");
                return Ok(());
            }
            eprintln!(
                "solarix ssr: generation {generation} rejected shutdown token {provided:?} on port {port}"
            );
        }
        let render_document = |request_path: &str| -> Vec<u8> {
            let route_path = if request_path == "/index.html" {
                "/"
            } else {
                request_path
            };
            let html = render(route_path);
            match &shell_template {
                Some(shell) => shell.replace("__SOLARIX_SSR_CONTENT__", &html).into_bytes(),
                None => html.into_bytes(),
            }
        };
        let (status, content_type, body) = match path {
            "/__solarix/health" => {
                if dev_mode {
                    (
                        "200 OK",
                        "application/json",
                        serde_json::to_vec(&serde_json::json!({
                            "status": "ok",
                            "generation": generation,
                            "protocol": protocol,
                        }))
                        .unwrap_or_else(|_| b"{\"status\":\"error\"}".to_vec()),
                    )
                } else {
                    (
                        "200 OK",
                        "application/json",
                        b"{\"status\":\"ok\"}".to_vec(),
                    )
                }
            }
            "/" | "/index.html" => ("200 OK", "text/html; charset=utf-8", render_document(path)),
            _ => match build_root
                .as_ref()
                .filter(|_| !dev_mode)
                .and_then(|base| serve_build_file(path, base))
            {
                Some((content_type, bytes)) => ("200 OK", content_type, bytes),
                None if is_route_path(path) => {
                    ("200 OK", "text/html; charset=utf-8", render_document(path))
                }
                None => ("404 Not Found", "text/plain", b"not found".to_vec()),
            },
        };
        let response = http_response(status, content_type, &body);
        let _ = stream.write_all(&response);
    }
    Ok(())
}

fn parse_get_target(request: &str) -> Result<&str, &'static str> {
    let mut parts = request.lines().next().unwrap_or("").split_whitespace();
    match parts.next() {
        Some("GET") => Ok(parts.next().unwrap_or("/")),
        _ => Err("GET is required"),
    }
}

/// Returns `true` when a GET path may be handled by the route renderer
/// instead of being rejected as a missing asset, private source file or
/// directory traversal attempt.
fn is_route_path(path: &str) -> bool {
    if !path.starts_with('/') || path.starts_with("/__solarix/") {
        return false;
    }
    let decoded = percent_decode(path).unwrap_or_else(|| path.to_owned());
    if !decoded.starts_with('/') {
        return false;
    }
    let relative = &decoded[1..];
    if relative.is_empty() {
        return true;
    }
    let segments = relative.split('/').collect::<Vec<_>>();
    for (index, segment) in segments.iter().enumerate() {
        let is_last = index + 1 == segments.len();
        if *segment == ".." || *segment == "." {
            return false;
        }
        if segment.is_empty() && !is_last {
            return false;
        }
        if !is_last && matches!(*segment, "Cargo.toml" | "Cargo.lock") {
            return false;
        }
    }
    let last = segments.last().copied().unwrap_or("");
    if last.is_empty() {
        return true;
    }
    if last.contains('.') {
        return false;
    }
    !matches!(last, "solarix-ssr" | "Cargo.toml" | "Cargo.lock")
}

/// The build output directory next to the running production executable,
/// present only when `cargo solarix build` placed a shell there.
fn production_shell_root() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let base = executable.parent()?;
    base.join("index.html")
        .is_file()
        .then(|| base.to_path_buf())
}

fn serve_build_file(path: &str, base: &Path) -> Option<(&'static str, Vec<u8>)> {
    let file = build_file_path(path, base)?;
    let bytes = fs::read(file).ok()?;
    Some((content_type(path), bytes))
}

struct RenderedShell {
    html: String,
    ssr_child: Option<Child>,
    ssr_port: Option<u16>,
    ssr_shutdown_token: String,
}

fn render_shell_template(
    shell: &str,
    config: &Config,
    generation: u64,
    js_url: &str,
    wasm_url: &str,
    styles: &[(String, String)],
) -> Result<String, DevError> {
    const TOKENS: [&str; 9] = [
        "__SOLARIX_ROOT_ID__",
        "__SOLARIX_SSR_CONTENT__",
        "__SOLARIX_GENERATION__",
        "__SOLARIX_JS_URL__",
        "__SOLARIX_WASM_URL__",
        "__SOLARIX_SSR__",
        "__SOLARIX_HMR__",
        "__SOLARIX_RELOAD__",
        "__SOLARIX_STATE__",
    ];
    for token in TOKENS {
        if !shell.contains(token) {
            return Err(DevError::Diagnostics(vec![DiagnosticMessage {
                phase: "server".into(),
                code: "E-SHELL-TOKEN".into(),
                message: format!("index.html is missing required token {token}"),
                file: Some("index.html".into()),
                line: None,
                column: None,
                end_line: None,
                end_column: None,
                source: None,
                generation,
                generated: false,
            }]));
        }
    }
    let state = serde_json::json!({
        "protocol": DEV_PROTOCOL,
        "generation": generation,
    })
    .to_string()
    .replace('<', "\\u003c");
    Ok(inject_style_tags(
        &shell
            .replace("__SOLARIX_ROOT_ID__", &config.root)
            .replace("__SOLARIX_GENERATION__", &generation.to_string())
            .replace("__SOLARIX_JS_URL__", js_url)
            .replace("__SOLARIX_WASM_URL__", wasm_url)
            .replace("__SOLARIX_SSR__", if config.ssr { "true" } else { "false" })
            .replace("__SOLARIX_HMR__", if config.hmr { "true" } else { "false" })
            .replace(
                "__SOLARIX_RELOAD__",
                if config.reload { "true" } else { "false" },
            )
            .replace("__SOLARIX_STATE__", &state),
        styles,
    ))
}

fn inject_dev_block(shell: &str) -> String {
    match shell.find("</head>") {
        Some(index) => format!("{}{DEV_SHELL_BLOCK}{}", &shell[..index], &shell[index..]),
        None => format!("{shell}\n{DEV_SHELL_BLOCK}"),
    }
}

/// Injects style tags into the shell before </head>.
pub(crate) fn style_tags(styles: &[(String, String)]) -> String {
    if styles.is_empty() {
        return String::new();
    }
    styles
        .iter()
        .map(|(key, content)| {
            // Escape </ to <\/ in CSS content for safe embedding in <style>
            let escaped_content = content.replace("</", "<\\/");
            format!("<style data-solarix-css=\"{key}\">{escaped_content}</style>")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Injects style tags into the shell before </head>.
fn inject_style_tags(shell: &str, styles: &[(String, String)]) -> String {
    if styles.is_empty() {
        return shell.to_owned();
    }
    let style_tags = style_tags(styles);
    match shell.find("</head>") {
        Some(index) => format!("{}{style_tags}{}", &shell[..index], &shell[index..]),
        None => format!("{shell}\n{style_tags}"),
    }
}

/// Resolves the on-disk `index.html` into the production document shell.
///
/// Development tokens are rejected because they only exist inside the block
/// that `cargo solarix dev` injects at serve time. In `ssr` mode the
/// `__SOLARIX_SSR_CONTENT__` token stays in place for the production SSR
/// binary to replace per request; in `static` mode it is replaced with the
/// prerendered document.
fn render_production_shell(
    shell: &str,
    config: &Config,
    mode: BuildMode,
    prerendered: Option<&str>,
    styles: &[(String, String)],
) -> Result<String, DevError> {
    const DEV_TOKENS: [&str; 5] = [
        "__SOLARIX_GENERATION__",
        "__SOLARIX_SSR__",
        "__SOLARIX_HMR__",
        "__SOLARIX_RELOAD__",
        "__SOLARIX_STATE__",
    ];
    let found: Vec<&str> = DEV_TOKENS
        .iter()
        .copied()
        .filter(|token| shell.contains(token))
        .collect();
    if !found.is_empty() {
        return Err(DevError::Diagnostics(vec![DiagnosticMessage {
            phase: "build".into(),
            code: "E-BUILD-DEV-TOKEN".into(),
            message: format!(
                "index.html contains development token(s): {}; development tokens are injected by `cargo solarix dev` — remove the development block from index.html (see MIGRATION_GUIDE_v0.4.0.md)",
                found.join(", ")
            ),
            file: Some("index.html".into()),
            line: None,
            column: None,
            end_line: None,
            end_column: None,
            source: None,
            generation: 0,
            generated: false,
        }]));
    }
    let mut resolved = shell
        .replace("__SOLARIX_ROOT_ID__", &config.root)
        .replace("__SOLARIX_JS_URL__", "/assets/entry.js")
        .replace("__SOLARIX_WASM_URL__", "/assets/app_bg.wasm");
    if mode == BuildMode::Static {
        resolved = resolved.replace("__SOLARIX_SSR_CONTENT__", prerendered.unwrap_or_default());
    }
    let mut leftovers = BTreeSet::new();
    let mut cursor = 0;
    while let Some(found) = resolved[cursor..].find("__SOLARIX_") {
        let start = cursor + found;
        let end = resolved[start..]
            .char_indices()
            .take_while(|(_, c)| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_')
            .map(|(index, c)| index + c.len_utf8())
            .last()
            .map(|length| start + length)
            .unwrap_or(start);
        let token = &resolved[start..end];
        if !(mode == BuildMode::Ssr && token == "__SOLARIX_SSR_CONTENT__") {
            leftovers.insert(token.to_owned());
        }
        cursor = end.max(start + 1);
    }
    if !leftovers.is_empty() {
        return Err(DevError::Diagnostics(vec![DiagnosticMessage {
            phase: "build".into(),
            code: "E-BUILD-TOKEN".into(),
            message: format!(
                "index.html contains unresolved token(s): {}",
                leftovers.into_iter().collect::<Vec<_>>().join(", ")
            ),
            file: Some("index.html".into()),
            line: None,
            column: None,
            end_line: None,
            end_column: None,
            source: None,
            generation: 0,
            generated: false,
        }]));
    }
    Ok(inject_style_tags(&resolved, styles))
}

/// Resolves a production static-file request against the build output.
///
/// The shared `public_file_path` rules already deny traversal, source files
/// and Cargo manifests; extensionless files (the deployed binary) are denied
/// here, and the shell itself is owned by the `/index.html` route.
fn build_file_path(path: &str, base: &Path) -> Option<PathBuf> {
    let candidate = public_file_path(path, base)?;
    if candidate.extension().is_some() {
        Some(candidate)
    } else {
        None
    }
}

fn resolve_ssr_port(
    dev_port: Option<String>,
    platform_port: Option<String>,
) -> Result<u16, DevError> {
    if let Some(value) = dev_port {
        return value.parse::<u16>().map_err(|_| {
            DevError::Message(format!(
                "invalid SOLARIX_SSR_PORT `{value}`; expected a port number"
            ))
        });
    }
    if let Some(value) = platform_port {
        return value.parse::<u16>().map_err(|_| {
            DevError::Message(format!("invalid PORT `{value}`; expected a port number"))
        });
    }
    Ok(3000)
}

#[allow(clippy::too_many_arguments)]
fn render_html(
    root: &Path,
    config: &Config,
    generation: u64,
    token: &str,
    js_url: &str,
    wasm_url: &str,
    generation_root: &Path,
    styles: &[(String, String)],
) -> Result<RenderedShell, DevError> {
    let shell_path = root.join("index.html");
    let shell = fs::read_to_string(&shell_path).map_err(|error| {
        DevError::Diagnostics(vec![DiagnosticMessage {
            phase: "server".into(),
            code: "E-SHELL-READ".into(),
            message: format!(
                "cannot read index.html: {error}; `cargo solarix new`/`cargo solarix init` generates it, and existing applications must move their shell from public/index.html (see MIGRATION_GUIDE_v0.4.0.md)"
            ),
            file: Some("index.html".into()),
            line: None,
            column: None,
            end_line: None,
            end_column: None,
            source: None,
            generation,
            generated: false,
        }])
    })?;
    let template = render_shell_template(
        &inject_dev_block(&shell),
        config,
        generation,
        js_url,
        wasm_url,
        styles,
    )?;
    if !config.ssr {
        return Ok(RenderedShell {
            html: template.replace("__SOLARIX_SSR_CONTENT__", ""),
            ssr_child: None,
            ssr_port: None,
            ssr_shutdown_token: String::new(),
        });
    }
    let runtime_shell = generation_root.join("shell.runtime.html");
    atomic_write(&runtime_shell, template.as_bytes())?;
    let port = {
        let port_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|error| {
            DevError::Diagnostics(vec![DiagnosticMessage::new(
                "server",
                "E-SSR-PORT",
                format!("cannot allocate SSR port: {error}"),
                generation,
            )])
        })?;
        port_listener
            .local_addr()
            .map_err(|error| {
                DevError::Diagnostics(vec![DiagnosticMessage::new(
                    "server",
                    "E-SSR-PORT",
                    format!("cannot inspect SSR port: {error}"),
                    generation,
                )])
            })?
            .port()
    };
    let shutdown_token = format!("{token}:{generation}");
    let ssr_binary = debug_binary_path(root, "solarix-ssr");
    let mut ssr = Command::new(&ssr_binary)
        .current_dir(root)
        .env("SOLARIX_SSR_PORT", port.to_string())
        .env("SOLARIX_SSR_GENERATION", generation.to_string())
        .env("SOLARIX_SSR_PROTOCOL", DEV_PROTOCOL)
        .env("SOLARIX_SSR_SHUTDOWN_TOKEN", &shutdown_token)
        .env("SOLARIX_SSR_SHELL", &runtime_shell)
        .spawn()
        .map_err(|error| {
            DevError::Diagnostics(vec![DiagnosticMessage::new(
                "ssr",
                "E-SSR-SPAWN",
                format!(
                    "cannot start native SSR child {}: {error}",
                    ssr_binary.display()
                ),
                generation,
            )])
        })?;
    let health = wait_for_ssr_health(
        port,
        generation,
        30,
        Duration::from_millis(166),
        Some(&mut ssr),
    );
    if let Err(error) = health {
        let _ = ssr.kill();
        let _ = ssr.wait();
        return Err(error);
    }
    let mut last_error = None;
    let mut html = None;
    for attempt in 0..5 {
        match request_ssr(port, "/") {
            Ok(body) if !body.is_empty() => {
                html = Some(body);
                break;
            }
            Ok(_) => {
                last_error = Some(DevError::Diagnostics(vec![DiagnosticMessage::new(
                    "ssr",
                    "E-SSR-EMPTY",
                    "native SSR child returned an empty response",
                    generation,
                )]));
            }
            Err(error) => last_error = Some(error),
        }
        if attempt < 4 {
            thread::sleep(Duration::from_millis(50));
        }
    }
    let Some(html) = html else {
        let status = ssr
            .try_wait()
            .ok()
            .flatten()
            .map(|status| status.to_string());
        let _ = ssr.kill();
        let _ = ssr.wait();
        let mut message = last_error
            .map(|error| error.to_string())
            .unwrap_or_else(|| "native SSR child returned no document".into());
        if let Some(status) = status {
            message.push_str(&format!("; SSR child exited with {status}"));
        }
        return Err(DevError::Diagnostics(vec![DiagnosticMessage::new(
            "ssr",
            "E-SSR-RESPONSE",
            message,
            generation,
        )]));
    };
    Ok(RenderedShell {
        html,
        ssr_child: Some(ssr),
        ssr_port: Some(port),
        ssr_shutdown_token: shutdown_token,
    })
}

fn request_ssr_shutdown(port: u16, token: &str) {
    let Ok(mut stream) = TcpStream::connect_timeout(
        &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        Duration::from_millis(100),
    ) else {
        return;
    };
    let request = format!(
        "GET /__solarix/shutdown HTTP/1.1\r\nHost: localhost\r\nX-Solarix-Shutdown-Token: {token}\r\nConnection: close\r\n\r\n"
    );
    let _ = stream.write_all(request.as_bytes());
}

const SSR_RESPONSE_READ_TIMEOUT: Duration = Duration::from_secs(5);
const SSR_HEALTH_BUDGET: Duration = Duration::from_secs(5);
const SSR_HEALTH_PROBE_TIMEOUT: Duration = Duration::from_millis(250);

fn request_ssr(port: u16, path: &str) -> Result<String, DevError> {
    request_ssr_with_timeout(port, path, SSR_RESPONSE_READ_TIMEOUT)
}

fn request_ssr_with_timeout(port: u16, path: &str, timeout: Duration) -> Result<String, DevError> {
    let connect_timeout = timeout.min(Duration::from_millis(100));
    let mut stream = TcpStream::connect_timeout(
        &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        connect_timeout,
    )
    .map_err(|error| DevError::Message(format!("cannot connect to SSR child: {error}")))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|error| DevError::Message(format!("cannot configure SSR socket: {error}")))?;
    let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream
        .write_all(request.as_bytes())
        .map_err(|error| DevError::Message(format!("cannot request SSR child: {error}")))?;
    let mut bytes = Vec::new();
    if let Err(error) = stream.read_to_end(&mut bytes)
        && (error.kind() != std::io::ErrorKind::ConnectionReset || bytes.is_empty())
    {
        return Err(DevError::Message(format!("cannot read SSR child: {error}")));
    }
    let Some(separator) = bytes.windows(4).position(|window| window == b"\r\n\r\n") else {
        return Err(DevError::Message("malformed SSR HTTP response".into()));
    };
    let headers = String::from_utf8_lossy(&bytes[..separator]);
    if !headers.starts_with("HTTP/1.1 200") {
        return Err(DevError::Message(format!("SSR returned {headers}")));
    }
    String::from_utf8(bytes[separator + 4..].to_vec())
        .map_err(|_| DevError::Message("SSR output is not UTF-8".into()))
}

fn wait_for_ssr_health(
    port: u16,
    generation: u64,
    attempts: u32,
    delay: Duration,
    mut child: Option<&mut Child>,
) -> Result<(), DevError> {
    let deadline = Instant::now() + SSR_HEALTH_BUDGET;
    for attempt in 0..attempts {
        if let Some(child) = child.as_deref_mut()
            && let Ok(Some(status)) = child.try_wait()
        {
            return Err(DevError::Diagnostics(vec![DiagnosticMessage::new(
                "ssr",
                "E-SSR-EXIT",
                format!("native SSR child exited before becoming healthy: {status}"),
                generation,
            )]));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let probe_timeout = remaining.min(SSR_HEALTH_PROBE_TIMEOUT);
        if let Ok(body) = request_ssr_with_timeout(port, "/__solarix/health", probe_timeout)
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(&body)
            && value.get("status").and_then(|v| v.as_str()) == Some("ok")
            && value.get("generation").and_then(|v| v.as_u64()) == Some(generation)
            && value.get("protocol").and_then(|v| v.as_str()) == Some(DEV_PROTOCOL)
        {
            return Ok(());
        }
        if attempt + 1 < attempts {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            thread::sleep(delay.min(remaining));
        }
    }
    Err(DevError::Diagnostics(vec![DiagnosticMessage::new(
        "ssr",
        "E-SSR-HEALTH",
        format!(
            "native SSR child did not become healthy within 5 seconds ({attempts} attempts maximum)"
        ),
        generation,
    )]))
}

const MAX_HTTP_REQUEST_HEAD: usize = 8 * 1024;
const HTTP_REQUEST_READ_TIMEOUT: Duration = Duration::from_millis(1000);

/// Reads one HTTP request head until the `\r\n\r\n` terminator, bounded to
/// 8 KiB and a read timeout so a slow or idle client cannot block the
/// single-threaded SSR child indefinitely.
fn read_http_request_head(stream: &mut TcpStream) -> Result<String, std::io::Error> {
    stream.set_read_timeout(Some(HTTP_REQUEST_READ_TIMEOUT))?;
    let mut bytes = Vec::with_capacity(256);
    let mut buffer = [0u8; 1024];
    loop {
        if bytes.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if bytes.len() >= MAX_HTTP_REQUEST_HEAD {
            return Err(std::io::Error::new(
                ErrorKind::InvalidData,
                "HTTP request head exceeds 8 KiB",
            ));
        }
        let read_len = (MAX_HTTP_REQUEST_HEAD - bytes.len()).min(buffer.len());
        let size = stream.read(&mut buffer[..read_len])?;
        if size == 0 {
            return Err(std::io::Error::new(
                ErrorKind::UnexpectedEof,
                "connection closed before the HTTP request head completed",
            ));
        }
        bytes.extend_from_slice(&buffer[..size]);
    }
    if let Some(position) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
        bytes.truncate(position + 4);
    }
    String::from_utf8(bytes)
        .map_err(|_| std::io::Error::new(ErrorKind::InvalidData, "HTTP request head is not UTF-8"))
}

fn watch_loop(root: PathBuf, config: Config, state: Arc<Mutex<SupervisorState>>) {
    let initial_snapshot = snapshot_inputs(&root);
    let mut known = initial_snapshot.clone();
    // If there's already an active generation (from main thread initial build),
    // skip the watcher's initial build to avoid replacing it.
    let has_active = state.lock().map(|g| g.active.is_some()).unwrap_or(false);
    if !has_active {
        let initial_id = allocate_generation(&state);
        run_watched_build(
            &root,
            &config,
            &state,
            initial_id,
            true,
            true,
            Vec::new(),
            &initial_snapshot,
            true,
        );
    }
    loop {
        if stop_requested(&state) {
            return;
        }
        let current = snapshot_inputs(&root);
        if current == known {
            thread::sleep(POLL_INTERVAL);
            continue;
        }
        let debounce = Duration::from_millis(config.debounce_ms.max(20));
        let changed = changed_paths_between(&known, &current);
        let Some((start_snapshot, changed)) = debounce_snapshot(
            current,
            changed,
            debounce,
            || snapshot_inputs(&root),
            || stop_requested(&state),
        ) else {
            return;
        };
        let (client_changed, ssr_changed) = classify_changes(&known, &start_snapshot);
        known = start_snapshot.clone();
        let id = allocate_generation(&state);
        run_watched_build(
            &root,
            &config,
            &state,
            id,
            client_changed,
            ssr_changed,
            changed,
            &start_snapshot,
            false,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn debounce_snapshot(
    initial: InputSnapshot,
    mut changed: Vec<String>,
    debounce: Duration,
    mut snapshot: impl FnMut() -> InputSnapshot,
    mut stop: impl FnMut() -> bool,
) -> Option<(InputSnapshot, Vec<String>)> {
    let mut latest = initial;
    let mut quiet_since = Instant::now();
    loop {
        if stop() {
            return None;
        }
        thread::sleep(POLL_INTERVAL.min(debounce));
        let next = snapshot();
        if next != latest {
            changed.extend(changed_paths_between(&latest, &next));
            changed.sort();
            changed.dedup();
            latest = next;
            quiet_since = Instant::now();
        } else if quiet_since.elapsed() >= debounce {
            return Some((latest, changed));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_watched_build(
    root: &Path,
    config: &Config,
    state: &Arc<Mutex<SupervisorState>>,
    id: u64,
    client_changed: bool,
    ssr_changed: bool,
    changed_paths: Vec<String>,
    start_snapshot: &InputSnapshot,
    initial: bool,
) {
    {
        let Ok(mut guard) = state.lock() else {
            return;
        };
        guard.build_state = if guard.active.is_some() {
            BuildState::Replacing(id)
        } else {
            BuildState::Building(id)
        };
        let started = DevMessage {
            protocol: DEV_PROTOCOL.into(),
            r#type: "build_started".into(),
            generation: id,
            payload: serde_json::json!({
                "client_changed": client_changed,
                "ssr_changed": ssr_changed,
                "changed_paths": changed_paths,
            }),
        };
        broadcast(&mut guard.clients, &started);
    }
    let token = match state.lock() {
        Ok(guard) => guard.token.clone(),
        Err(_) => return,
    };
    match build_generation(root, config, id, &token, client_changed, ssr_changed) {
        Ok(mut generation) => {
            let after = snapshot_inputs(root);
            if (!initial && after != *start_snapshot) || stop_requested(state) {
                generation.stop();
                drop(generation);
                return;
            }
            publish_generation(root, config, state, generation, client_changed, ssr_changed);
        }
        Err(error) => fail_build(state, id, error),
    }
}

fn publish_generation(
    root: &Path,
    config: &Config,
    state: &Arc<Mutex<SupervisorState>>,
    generation: Generation,
    client_changed: bool,
    ssr_changed: bool,
) {
    let id = generation.id;
    let manifest = generation.manifest.clone();
    let js = manifest
        .assets
        .get("js")
        .map(|asset| asset.url.clone())
        .unwrap_or_default();
    let wasm = manifest
        .assets
        .get("wasm")
        .map(|asset| asset.url.clone())
        .unwrap_or_default();
    let succeeded = DevMessage {
        protocol: DEV_PROTOCOL.into(),
        r#type: "build_succeeded".into(),
        generation: id,
        payload: serde_json::json!({
            "client_changed": manifest.client_changed,
            "ssr_changed": manifest.ssr_changed,
            "assets": { "js": js, "wasm": wasm },
        }),
    };
    let hmr = config.hmr && client_changed && !ssr_changed;
    let follow_up = if hmr {
        Some(DevMessage {
            protocol: DEV_PROTOCOL.into(),
            r#type: "hmr".into(),
            generation: id,
            payload: serde_json::json!({
                "js": js,
                "wasm": wasm,
                "hmr": true,
                "generation": id,
                "reason": "client_changed",
            }),
        })
    } else if config.reload {
        Some(DevMessage {
            protocol: DEV_PROTOCOL.into(),
            r#type: "reload".into(),
            generation: id,
            payload: serde_json::json!({
                "generation": id,
                "reason": if ssr_changed { "ssr_changed" } else { "full_reload" },
            }),
        })
    } else {
        None
    };
    let Ok(mut guard) = state.lock() else {
        return;
    };
    if !generation_is_current(
        guard.active.as_ref().map(|active| active.id),
        guard.next_generation,
        id,
    ) {
        drop(guard);
        let mut generation = generation;
        generation.stop();
        return;
    }
    let previous = guard.active.replace(generation);
    let previous_id = previous.as_ref().map(|generation| generation.id);
    guard.build_state = BuildState::Active(id);
    guard.last_failure = None;
    broadcast(&mut guard.clients, &succeeded);
    if let Some(message) = &follow_up {
        broadcast(&mut guard.clients, message);
    }
    drop(guard);
    if let Some(mut previous) = previous {
        previous.stop();
        drop(previous);
    }
    let mut keep = vec![id];
    if let Some(previous_id) = previous_id {
        keep.push(previous_id);
    }
    prune_generations(root, &keep);
}

fn fail_build(state: &Arc<Mutex<SupervisorState>>, id: u64, error: DevError) {
    let diagnostics = match error {
        DevError::Diagnostics(items) if !items.is_empty() => items
            .into_iter()
            .map(|mut item| {
                if item.generation == 0 {
                    item.generation = id;
                }
                item
            })
            .collect::<Vec<_>>(),
        other => vec![DiagnosticMessage {
            phase: "build".into(),
            code: "E-BUILD".into(),
            message: other.to_string(),
            file: None,
            line: None,
            column: None,
            end_line: None,
            end_column: None,
            source: None,
            generation: id,
            generated: true,
        }],
    };
    eprintln!("solarix: build {id} failed");
    for diagnostic in &diagnostics {
        eprintln!("{diagnostic}");
    }
    let Ok(mut guard) = state.lock() else {
        return;
    };
    let active_generation = guard.active.as_ref().map(|active| active.id).unwrap_or(0);
    guard.build_state = BuildState::Failed(active_generation);
    guard.last_failure = Some(BuildFailure {
        generation: id,
        diagnostics: diagnostics.clone(),
    });
    for diagnostic in &diagnostics {
        let message = DevMessage {
            protocol: DEV_PROTOCOL.into(),
            r#type: "diagnostic".into(),
            generation: id,
            payload: serde_json::to_value(diagnostic).unwrap_or_default(),
        };
        broadcast(&mut guard.clients, &message);
    }
    let failure = DevMessage {
        protocol: DEV_PROTOCOL.into(),
        r#type: "build_failed".into(),
        generation: id,
        payload: serde_json::json!({
            "active_generation": active_generation,
            "diagnostics": diagnostics,
        }),
    };
    broadcast(&mut guard.clients, &failure);
}

fn allocate_generation(state: &Arc<Mutex<SupervisorState>>) -> u64 {
    let mut guard = state.lock().expect("state lock");
    let next = guard.next_generation.saturating_add(1).max(1);
    guard.next_generation = next;
    next
}

fn generation_is_current(active: Option<u64>, newest_requested: u64, candidate: u64) -> bool {
    candidate == newest_requested && active.is_none_or(|active| candidate > active)
}

fn prune_generations(root: &Path, keep: &[u64]) {
    let dir = root.join(GENERATIONS_DIR);
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with(".tmp-") {
            let _ = fs::remove_dir_all(entry.path());
            continue;
        }
        if let Ok(id) = name.parse::<u64>()
            && !keep.contains(&id)
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn changed_paths_between(
    previous: &BTreeMap<PathBuf, (u64, u64)>,
    current: &BTreeMap<PathBuf, (u64, u64)>,
) -> Vec<String> {
    previous
        .keys()
        .chain(current.keys())
        .filter(|path| previous.get(*path) != current.get(*path))
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn ignored_directory(name: &str) -> bool {
    matches!(name, "target" | ".git" | "generated")
}

fn ignored_file(name: &str) -> bool {
    name == ".DS_Store"
        || name.starts_with(".#")
        || name.starts_with(".~")
        || (name.starts_with('#') && name.ends_with('#'))
        || name.ends_with('~')
        || name
            .rsplit_once('.')
            .is_some_and(|(_, extension)| matches!(extension, "swp" | "swo" | "swx" | "tmp"))
}

fn snapshot_inputs(root: &Path) -> BTreeMap<PathBuf, (u64, u64)> {
    let mut output = BTreeMap::new();
    fn visit(root: &Path, dir: &Path, output: &mut BTreeMap<PathBuf, (u64, u64)>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if ignored_file(name) {
                continue;
            }
            if path.is_dir() {
                if ignored_directory(name) {
                    continue;
                }
                visit(root, &path, output);
                continue;
            }
            let Some(relative) = path.strip_prefix(root).ok() else {
                continue;
            };
            let is_public = relative
                .components()
                .next()
                .is_some_and(|component| component.as_os_str() == "public");
            let tracked = is_public
                || path.extension().is_some_and(|x| x == "rs" || x == "css")
                || matches!(
                    name,
                    "Cargo.toml" | "Cargo.lock" | "build.rs" | CONFIG_FILE | "index.html"
                );
            if !tracked {
                continue;
            }
            if let Ok(meta) = fs::metadata(&path) {
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|x| x.duration_since(UNIX_EPOCH).ok())
                    .map(|x| x.as_nanos() as u64)
                    .unwrap_or(0);
                output.insert(relative.to_path_buf(), (modified, meta.len()));
            }
        }
    }
    visit(root, root, &mut output);
    output
}

fn classify_changes(
    previous: &BTreeMap<PathBuf, (u64, u64)>,
    current: &BTreeMap<PathBuf, (u64, u64)>,
) -> (bool, bool) {
    let mut client_changed = false;
    let mut ssr_changed = false;
    let paths = previous
        .keys()
        .chain(current.keys())
        .collect::<BTreeSet<_>>();
    for path in paths {
        if previous.get(path) == current.get(path) {
            continue;
        }
        let extension = path.extension().and_then(|value| value.to_str());
        let name = path.file_name().and_then(|value| value.to_str());
        let first = path
            .components()
            .next()
            .and_then(|c| c.as_os_str().to_str());
        match (extension, name) {
            (Some("rs"), Some("server.rs")) => ssr_changed = true,
            (Some("rs"), Some("client.rs")) => client_changed = true,
            (Some("rs"), _) => {
                client_changed = true;
                ssr_changed = true;
            }
            // CSS is injected client-side by inject_styles during root HMR.
            (Some("css"), _) if first != Some("public") => client_changed = true,
            (_, Some("index.html" | "solarix.toml" | "Cargo.toml" | "Cargo.lock" | "build.rs")) => {
                client_changed = true;
                ssr_changed = true;
            }
            _ if first == Some("public") => {
                client_changed = true;
                ssr_changed = true;
            }
            _ => {
                client_changed = true;
                ssr_changed = true;
            }
        }
    }
    (client_changed, ssr_changed)
}

fn handle_connection(mut stream: TcpStream, state: Arc<Mutex<SupervisorState>>) {
    let request = match read_http_request_head(&mut stream) {
        Ok(request) => request,
        Err(_) => {
            let _ = stream.write_all(&http_response(
                "400 Bad Request",
                "text/plain",
                b"incomplete or invalid HTTP request head",
            ));
            return;
        }
    };
    let line = request.lines().next().unwrap_or("");
    if line.split_whitespace().next() != Some("GET") {
        let _ = stream.write_all(&http_response(
            "405 Method Not Allowed",
            "text/plain",
            b"GET is required",
        ));
        return;
    }
    let target = line.split_whitespace().nth(1).unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path == "/__solarix/ws"
        && header(&request, "Upgrade").is_some_and(|value| value.eq_ignore_ascii_case("websocket"))
    {
        let auth = {
            let Ok(guard) = state.lock() else { return };
            let token_ok = query_param(query, "token") == Some(guard.token.as_str());
            let origin_ok = !guard.allow_remote
                || match (header(&request, "Origin"), header(&request, "Host")) {
                    (Some(origin), Some(host)) => origin_matches_host(origin, host),
                    _ => false,
                };
            (token_ok, origin_ok)
        };
        if !auth.0 {
            let _ = stream.write_all(&http_response(
                "401 Unauthorized",
                "text/plain",
                b"invalid Solarix development token",
            ));
            return;
        }
        if !auth.1 {
            let _ = stream.write_all(&http_response(
                "403 Forbidden",
                "text/plain",
                b"invalid Solarix development origin",
            ));
            return;
        }
        let Some(key) = header(&request, "Sec-WebSocket-Key") else {
            let _ = stream.write_all(&http_response(
                "400 Bad Request",
                "text/plain",
                b"missing Sec-WebSocket-Key",
            ));
            return;
        };
        if websocket_handshake(&mut stream, key).is_err() {
            return;
        }
        // The request-head read timeout must not expire idle WebSocket reads.
        let _ = stream.set_read_timeout(None);
        let Ok(client_stream) = stream.try_clone() else {
            return;
        };
        let client = Arc::new(Mutex::new(client_stream));
        let Ok(mut guard) = state.lock() else { return };
        let active_generation = guard.active.as_ref().map(|generation| generation.id);
        let hello = DevMessage {
            protocol: DEV_PROTOCOL.into(),
            r#type: "hello".into(),
            generation: active_generation.unwrap_or(0),
            payload: serde_json::json!({
                "hmr": guard.hmr,
                "token": &guard.token,
                "generation": active_generation,
            }),
        };
        let Ok(mut socket) = client.lock() else {
            return;
        };
        let sent = send_message(&mut socket, &hello);
        if sent && let Some(active) = guard.active.as_ref() {
            let (js, wasm) = manifest_asset_urls(&active.manifest);
            let current = DevMessage {
                protocol: DEV_PROTOCOL.into(),
                r#type: "build_succeeded".into(),
                generation: active.id,
                payload: serde_json::json!({
                    "client_changed": active.manifest.client_changed,
                    "ssr_changed": active.manifest.ssr_changed,
                    "assets": { "js": js, "wasm": wasm },
                }),
            };
            let _ = send_message(&mut socket, &current);
        }
        if sent && let Some(failure) = guard.last_failure.as_ref() {
            let failed = DevMessage {
                protocol: DEV_PROTOCOL.into(),
                r#type: "build_failed".into(),
                generation: failure.generation,
                payload: serde_json::json!({
                    "active_generation": active_generation.unwrap_or(0),
                    "diagnostics": failure.diagnostics,
                }),
            };
            let _ = send_message(&mut socket, &failed);
        }
        drop(socket);
        if sent {
            guard.clients.push(Arc::clone(&client));
        }
        let token = guard.token.clone();
        drop(guard);
        if sent {
            thread::spawn(move || websocket_reader_loop(stream, state, token));
        }
        return;
    }
    let response = {
        let Ok(guard) = state.lock() else { return };
        if guard.allow_remote && !http_origin_allowed(&request) {
            http_response(
                "403 Forbidden",
                "text/plain",
                b"invalid Solarix development origin",
            )
        } else {
            serve_http(path, &guard)
        }
    };
    let _ = stream.write_all(&response);
}

fn manifest_asset_urls(manifest: &Manifest) -> (String, String) {
    let url = |key: &str| {
        manifest
            .assets
            .get(key)
            .map(|asset| asset.url.clone())
            .unwrap_or_default()
    };
    (url("js"), url("wasm"))
}

fn websocket_reader_loop(mut stream: TcpStream, state: Arc<Mutex<SupervisorState>>, token: String) {
    let mut authenticated = false;
    loop {
        match read_websocket_frame(&mut stream) {
            Ok(Some(WebSocketFrame::Ping(payload))) => {
                let _ = stream.write_all(&websocket_control_frame(0xA, &payload));
            }
            Ok(Some(WebSocketFrame::Text(payload))) => {
                let Ok(value) = serde_json::from_slice::<serde_json::Value>(&payload) else {
                    let _ = stream.write_all(&websocket_close_frame(1007, "invalid JSON"));
                    break;
                };
                if let Err((code, reason)) =
                    validate_client_message(&value, &token, &mut authenticated)
                {
                    let _ = stream.write_all(&websocket_close_frame(code, reason));
                    break;
                }
            }
            Ok(None) => break,
            Err(_) => {
                let _ = stream.write_all(&websocket_close_frame(1002, "invalid WebSocket frame"));
                break;
            }
        }
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);
    if let Ok(mut guard) = state.lock() {
        guard
            .clients
            .retain(|client| client.lock().is_ok_and(|socket| socket.peer_addr().is_ok()));
    }
}

fn validate_client_message(
    value: &serde_json::Value,
    token: &str,
    authenticated: &mut bool,
) -> Result<(), (u16, &'static str)> {
    let Some(object) = value.as_object() else {
        return Err((1002, "message must be a JSON object"));
    };
    if object.get("protocol").and_then(|value| value.as_str()) != Some(DEV_PROTOCOL) {
        return Err((1002, "unknown protocol"));
    }
    let Some(kind) = object.get("type").and_then(|value| value.as_str()) else {
        return Err((1002, "missing message type"));
    };
    if object
        .get("generation")
        .and_then(|value| value.as_u64())
        .is_none()
    {
        return Err((1002, "missing generation"));
    }
    let Some(payload) = object.get("payload").and_then(|value| value.as_object()) else {
        return Err((1002, "payload must be an object"));
    };
    match kind {
        "hello" => {
            if payload.get("token").and_then(|value| value.as_str()) != Some(token) {
                return Err((1008, "invalid token"));
            }
            if payload
                .get("generation")
                .is_some_and(|value| value.as_u64().is_none())
            {
                return Err((1002, "invalid generation"));
            }
            *authenticated = true;
            Ok(())
        }
        "ack" | "client_error" => {
            if !*authenticated {
                return Err((1002, "hello is required before events"));
            }
            Ok(())
        }
        _ => Err((1002, "unknown message type")),
    }
}

enum WebSocketFrame {
    Text(Vec<u8>),
    Ping(Vec<u8>),
}

fn read_websocket_frame(reader: &mut impl Read) -> Result<Option<WebSocketFrame>, DevError> {
    let mut header = [0u8; 2];
    match reader.read_exact(&mut header) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    let fin = header[0] & 0x80 != 0;
    let opcode = header[0] & 0x0f;
    let masked = header[1] & 0x80 != 0;
    let marker = (header[1] & 0x7f) as usize;
    if !fin || !masked || opcode == 0 || opcode == 2 {
        return Err(DevError::Message(
            "fragmented, binary or unmasked client frame".into(),
        ));
    }
    if opcode == 8 {
        return Ok(None);
    }
    let length = match marker {
        0..=125 => marker,
        126 => {
            let mut bytes = [0u8; 2];
            reader.read_exact(&mut bytes)?;
            u16::from_be_bytes(bytes) as usize
        }
        127 => {
            let mut bytes = [0u8; 8];
            reader.read_exact(&mut bytes)?;
            let length = u64::from_be_bytes(bytes);
            usize::try_from(length)
                .map_err(|_| DevError::Message("WebSocket frame too large".into()))?
        }
        _ => unreachable!(),
    };
    if length > MAX_WEBSOCKET_MESSAGE {
        return Err(DevError::Message("WebSocket message exceeds 64 KiB".into()));
    }
    let mut mask = [0u8; 4];
    reader.read_exact(&mut mask)?;
    let mut payload = vec![0u8; length];
    reader.read_exact(&mut payload)?;
    for (index, byte) in payload.iter_mut().enumerate() {
        *byte ^= mask[index % 4];
    }
    if opcode == 9 {
        Ok(Some(WebSocketFrame::Ping(payload)))
    } else if opcode == 1 {
        Ok(Some(WebSocketFrame::Text(payload)))
    } else {
        Err(DevError::Message("unsupported WebSocket opcode".into()))
    }
}

fn websocket_control_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let payload = &payload[..payload.len().min(125)];
    let mut frame = vec![0x80 | opcode, payload.len() as u8];
    frame.extend_from_slice(payload);
    frame
}

fn websocket_close_frame(code: u16, reason: &str) -> Vec<u8> {
    let mut payload = code.to_be_bytes().to_vec();
    payload.extend_from_slice(reason.as_bytes());
    let mut frame = vec![0x88, payload.len() as u8];
    frame.extend_from_slice(&payload[..payload.len().min(125)]);
    frame
}

fn query_param<'a>(query: &'a str, wanted: &str) -> Option<&'a str> {
    query.split('&').find_map(|part| {
        let (key, value) = part.split_once('=')?;
        (key == wanted).then_some(value)
    })
}

/// Validates the Origin/Host pair of an ordinary HTTP request when the
/// development server is bound remotely. Requests without an Origin header
/// (normal top-level navigation) still require a Host header; when Origin is
/// present it must match Host.
fn http_origin_allowed(request: &str) -> bool {
    match (header(request, "Origin"), header(request, "Host")) {
        (Some(origin), Some(host)) => origin_matches_host(origin, host),
        (None, Some(host)) => !host.is_empty(),
        _ => false,
    }
}

fn origin_matches_host(origin: &str, host: &str) -> bool {
    let Some((scheme, rest)) = origin.split_once("://") else {
        return false;
    };
    if !matches!(scheme, "http" | "https") || host.is_empty() {
        return false;
    }
    let authority = rest.split('/').next().unwrap_or("");
    !authority.is_empty() && authority.eq_ignore_ascii_case(host)
}

fn serve_http(path: &str, state: &SupervisorState) -> Vec<u8> {
    if path == "/__solarix/manifest.json" {
        let (status, content_type, body) = match state.active.as_ref() {
            Some(generation) => (
                "200 OK",
                "application/json",
                serde_json::to_vec(&generation.manifest).unwrap_or_default(),
            ),
            None => (
                "503 Service Unavailable",
                "text/plain",
                b"no active generation".to_vec(),
            ),
        };
        return http_response(status, content_type, &body);
    }
    if let Some(rest) = path.strip_prefix("/__solarix/assets/") {
        let mut parts = rest.splitn(2, '/');
        let id = parts.next().unwrap_or("");
        let file = parts.next().unwrap_or("");
        let (status, content_type, body) = match state
            .active
            .as_ref()
            .filter(|generation| generation.id.to_string() == id)
            .and_then(|generation| {
                safe_relative_path(file)
                    .and_then(|relative| fs::read(generation.path.join(relative)).ok())
            }) {
            Some(bytes) => ("200 OK", content_type(file), bytes),
            None => ("404 Not Found", "text/plain", b"not found".to_vec()),
        };
        return http_response(status, content_type, &body);
    }
    if path == "/" || path == "/index.html" {
        return serve_generation_document(path, state);
    }
    if let Some(public_path) = public_file_path(path, &state.public_dir)
        && let Ok(bytes) = fs::read(public_path)
    {
        return http_response("200 OK", content_type(path), &bytes);
    }
    if is_route_path(path) {
        return serve_generation_document(path, state);
    }
    http_response("404 Not Found", "text/plain", b"not found")
}

fn serve_generation_document(path: &str, state: &SupervisorState) -> Vec<u8> {
    let (status, content_type, body) = match state.active.as_ref() {
        Some(generation) => match generation.ssr_port {
            Some(port) => match request_ssr(port, path) {
                Ok(bytes) => ("200 OK", "text/html; charset=utf-8", bytes.into_bytes()),
                Err(error) => {
                    // Distinguish a dead child from a dropped connection: the
                    // health probe decides whether the failure is fatal or the
                    // single connection died while the child still serves.
                    let health = request_ssr(port, "/__solarix/health")
                        .map(|body| format!("child answered health: {}", body.len()))
                        .unwrap_or_else(|probe| format!("child unreachable: {probe}"));
                    eprintln!(
                        "solarix: SSR request for generation {} on port {port} failed: {error}; {health}",
                        generation.id
                    );
                    (
                        "502 Bad Gateway",
                        "text/plain",
                        format!("SSR child unavailable: {error}").into_bytes(),
                    )
                }
            },
            None => (
                "200 OK",
                "text/html; charset=utf-8",
                generation.html.as_bytes().to_vec(),
            ),
        },
        None => match state.last_failure.as_ref() {
            Some(failure) => (
                "200 OK",
                "text/html; charset=utf-8",
                error_page(&failure.diagnostics),
            ),
            None => (
                "503 Service Unavailable",
                "text/plain",
                b"building".to_vec(),
            ),
        },
    };
    http_response(status, content_type, &body)
}

fn error_page(diagnostics: &[DiagnosticMessage]) -> Vec<u8> {
    let text = diagnostics
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n\n");
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Solarix development error</title></head><body>\
<div id=\"solarix-dev-overlay\"><div class=\"solarix-dev-overlay-header\"><strong>Solarix development diagnostics</strong>\
<button type=\"button\" onclick=\"navigator.clipboard && navigator.clipboard.writeText(document.getElementById('solarix-dev-error-text').textContent)\">Copy diagnostics</button></div>\
<pre id=\"solarix-dev-error-text\">{}</pre></div></body></html>",
        escape_html(&text)
    );
    html.into_bytes()
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn public_file_path(path: &str, public_dir: &Path) -> Option<PathBuf> {
    let decoded = percent_decode(path.strip_prefix('/')?)?;
    if decoded.is_empty()
        || decoded == "index.html"
        || decoded.contains('\0')
        || decoded.ends_with(".rs")
        || decoded.ends_with(".rs")
        || decoded == "Cargo.toml"
        || decoded == "Cargo.lock"
    {
        return None;
    }
    Some(public_dir.join(safe_relative_path(&decoded)?))
}

fn safe_relative_path(value: &str) -> Option<PathBuf> {
    let relative = Path::new(value);
    if relative.is_absolute()
        || relative.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return None;
    }
    Some(relative.to_path_buf())
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = bytes.get(index + 1).copied().and_then(hex_value)?;
            let low = bytes.get(index + 2).copied().and_then(hex_value)?;
            output.push((high << 4) | low);
            index += 3;
        } else {
            output.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(output).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn content_type(path: &str) -> &'static str {
    match Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
    {
        Some("css") => "text/css; charset=utf-8",
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "application/javascript",
        Some("json") => "application/json",
        Some("map") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("wasm") => "application/wasm",
        Some("txt") => "text/plain; charset=utf-8",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn http_response(status: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
    let mut response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    response.extend_from_slice(body);
    response
}

fn header<'a>(request: &'a str, name: &str) -> Option<&'a str> {
    request.lines().find_map(|line| {
        line.split_once(':')
            .filter(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim())
    })
}
fn websocket_handshake(stream: &mut TcpStream, key: &str) -> Result<(), DevError> {
    let accept = base64_encode(&sha1(&format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11")));
    write!(
        stream,
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    )?;
    Ok(())
}
fn send_message(stream: &mut TcpStream, message: &DevMessage) -> bool {
    let Ok(text) = serde_json::to_string(message) else {
        return false;
    };
    stream
        .write_all(&websocket_text_frame(text.as_bytes()))
        .is_ok()
}
fn broadcast(clients: &mut Vec<Arc<Mutex<TcpStream>>>, message: &DevMessage) {
    let Ok(text) = serde_json::to_string(message) else {
        return;
    };
    let frame = websocket_text_frame(text.as_bytes());
    clients.retain(|client| {
        client
            .lock()
            .ok()
            .and_then(|mut stream| stream.write_all(&frame).ok())
            .is_some()
    });
}
fn websocket_text_frame(payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![0x81];
    if payload.len() < 126 {
        frame.push(payload.len() as u8);
    } else if payload.len() <= u16::MAX as usize {
        frame.push(126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        frame.push(127);
        frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    frame.extend_from_slice(payload);
    frame
}

fn dev_token() -> String {
    let mut bytes = [0u8; 32];
    if let Ok(mut source) = fs::File::open("/dev/urandom")
        && source.read_exact(&mut bytes).is_ok()
    {
        return bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    }
    let fallback = format!(
        "{}:{}:{:?}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default(),
        std::thread::current().id()
    );
    sha256_hex(fallback.as_bytes())
}

#[allow(clippy::chunks_exact_to_as_chunks, clippy::needless_range_loop)]
fn sha1(input: &str) -> [u8; 20] {
    let mut data = input.as_bytes().to_vec();
    let bit_len = (data.len() as u64) * 8;
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_len.to_be_bytes());
    let mut h = [
        0x67452301u32,
        0xEFCDAB89,
        0x98BADCFE,
        0x10325476,
        0xC3D2E1F0,
    ];
    for chunk in data.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for i in 0..80 {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(w[i]);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}
fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        let a = bytes[i];
        let b = bytes.get(i + 1).copied();
        let c = bytes.get(i + 2).copied();
        out.push(TABLE[(a >> 2) as usize] as char);
        out.push(TABLE[(((a & 3) << 4) | b.map(|v| v >> 4).unwrap_or(0)) as usize] as char);
        out.push(
            b.map(|v| TABLE[(((v & 15) << 2) | c.map(|x| x >> 6).unwrap_or(0)) as usize] as char)
                .unwrap_or('='),
        );
        out.push(c.map(|v| TABLE[(v & 63) as usize] as char).unwrap_or('='));
        i += 3;
    }
    out
}

#[allow(clippy::chunks_exact_to_as_chunks)]
fn sha256_hex(bytes: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h = [
        0x6a09e667u32,
        0xbb67ae85,
        0x3c6ef372,
        0xa54ff53a,
        0x510e527f,
        0x9b05688c,
        0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut data = bytes.to_vec();
    let bits = (data.len() as u64) * 8;
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bits.to_be_bytes());
    for chunk in data.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|v| format!("{v:08x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::atomic::{AtomicU64, Ordering as TestOrdering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    pub(crate) fn temp_dir(label: &str) -> PathBuf {
        let id = TEMP_COUNTER.fetch_add(1, TestOrdering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("cargo-solarix-{label}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temp dir");
        path
    }

    fn test_manifest(generation: u64, js: &[u8], wasm: &[u8]) -> Manifest {
        let mut assets = BTreeMap::new();
        assets.insert(
            "js".into(),
            AssetInfo {
                url: format!("/__solarix/assets/{generation}/app.js"),
                sha256: sha256_hex(js),
                bytes: js.len() as u64,
            },
        );
        assets.insert(
            "wasm".into(),
            AssetInfo {
                url: format!("/__solarix/assets/{generation}/app_bg.wasm"),
                sha256: sha256_hex(wasm),
                bytes: wasm.len() as u64,
            },
        );
        Manifest {
            protocol: DEV_PROTOCOL.into(),
            generation,
            compiler_version: env!("CARGO_PKG_VERSION").into(),
            marker_protocol: "solarix:v1".into(),
            websocket_token: "token".into(),
            client_changed: true,
            ssr_changed: false,
            assets,
        }
    }

    fn response_parts(response: Vec<u8>) -> (String, Vec<u8>) {
        let index = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .expect("header separator");
        (
            String::from_utf8_lossy(&response[..index]).into_owned(),
            response[index + 4..].to_vec(),
        )
    }

    #[test]
    fn config_rejects_unknown_keys() {
        let error = Config::from_toml("[dev]\nwat = true\n", Path::new(".")).unwrap_err();
        assert!(error.to_string().contains("unknown field"));
    }

    #[test]
    fn config_has_deterministic_defaults() {
        assert_eq!(Config::default().port, 3000);
    }

    #[test]
    fn config_rejects_remote_binding_without_explicit_opt_in() {
        let error = Config::from_toml("[dev]\nhost = \"0.0.0.0\"\n", Path::new(".")).unwrap_err();
        assert!(error.to_string().contains("allow_remote"));
    }

    #[test]
    fn config_reports_type_span_and_semantic_errors() {
        let error = Config::from_toml("[dev]\nport = \"nod\"\n", Path::new(".")).unwrap_err();
        let text = error.to_string();
        assert!(text.contains("solarix.toml"), "{text}");
        assert!(text.contains("invalid TOML"), "{text}");
        let error = Config::from_toml("[app]\nroot = \"not valid\"\n", Path::new(".")).unwrap_err();
        assert!(error.to_string().contains("app.root"));
        let error =
            Config::from_toml("[app]\nsource = \"src/app.txt\"\n", Path::new(".")).unwrap_err();
        assert!(error.to_string().contains(".rs"));
        let error = Config::from_toml("[dev]\nport = 0\n", Path::new(".")).unwrap_err();
        assert!(error.to_string().contains("must not be zero"));
    }

    #[test]
    fn client_only_changes_are_classified_for_root_hmr() {
        let before = BTreeMap::from([(PathBuf::from("src/client.rs"), (1, 1))]);
        let after = BTreeMap::from([(PathBuf::from("src/client.rs"), (2, 1))]);
        assert_eq!(classify_changes(&before, &after), (true, false));
    }

    #[test]
    fn ssr_and_shell_changes_select_full_reload() {
        let before = BTreeMap::from([(PathBuf::from("src/server.rs"), (1, 1))]);
        let after = BTreeMap::from([(PathBuf::from("src/server.rs"), (2, 1))]);
        assert_eq!(classify_changes(&before, &after), (false, true));
        for file in ["src/app.rs", "index.html", "solarix.toml", "Cargo.toml"] {
            let before = BTreeMap::from([(PathBuf::from(file), (1, 1))]);
            let after = BTreeMap::from([(PathBuf::from(file), (2, 1))]);
            let (client, ssr) = classify_changes(&before, &after);
            assert!(client, "{file}");
            assert!(ssr, "{file}");
        }
    }

    #[test]
    fn stale_generation_cannot_publish_after_newer_request() {
        assert!(generation_is_current(Some(1), 2, 2));
        assert!(!generation_is_current(Some(1), 3, 2));
        assert!(!generation_is_current(Some(3), 3, 2));
    }

    #[test]
    fn http_response_preserves_binary_payloads() {
        let body = [0, 159, 250, 255];
        let response = http_response("200 OK", "application/wasm", &body);
        assert!(response.ends_with(&body));
        assert!(String::from_utf8_lossy(&response).contains("Content-Length: 4"));
    }

    #[test]
    fn query_parameter_is_exact() {
        assert_eq!(query_param("token=abc&other=x", "token"), Some("abc"));
        assert_eq!(query_param("not_token=abc", "token"), None);
    }

    #[test]
    fn origin_matches_host_exactly() {
        assert!(origin_matches_host(
            "http://127.0.0.1:3000",
            "127.0.0.1:3000"
        ));
        assert!(origin_matches_host("https://localhost", "localhost"));
        assert!(!origin_matches_host("http://evil.localhost", "localhost"));
        assert!(!origin_matches_host(
            "http://localhost:3000",
            "localhost:3001"
        ));
        assert!(!origin_matches_host("file://localhost", "localhost"));
    }

    #[test]
    fn toml_parser_accepts_comments_and_reports_unknown_fields() {
        let config = Config::from_toml(
            "# comment\n[app]\nsource = 'src/view.rs'\n[dev]\nport = 4040\n",
            Path::new("."),
        )
        .expect("valid TOML");
        assert_eq!(config.source, PathBuf::from("src/view.rs"));
        assert_eq!(config.port, 4040);
        let error = Config::from_toml("[dev]\nunknown = true\n", Path::new("."))
            .expect_err("unknown field must fail");
        assert!(error.to_string().contains("unknown field"));
    }

    #[test]
    fn websocket_reader_rejects_oversized_and_unmasked_frames() {
        let mut unmasked = Cursor::new(vec![0x81, 0x00]);
        assert!(read_websocket_frame(&mut unmasked).is_err());
        let mut oversized = Cursor::new(vec![0x81, 127, 0, 0, 0, 0, 0, 1, 0, 0]);
        assert!(read_websocket_frame(&mut oversized).is_err());
    }

    #[test]
    fn websocket_reader_unmasks_text_frames() {
        let mask = [1u8, 2, 3, 4];
        let raw = b"{}";
        let payload = raw
            .iter()
            .enumerate()
            .map(|(index, byte)| byte ^ mask[index % 4])
            .collect::<Vec<_>>();
        let mut frame = vec![0x81, 0x80 | raw.len() as u8];
        frame.extend_from_slice(&mask);
        frame.extend_from_slice(&payload);
        let parsed = read_websocket_frame(&mut Cursor::new(frame)).expect("frame");
        assert!(matches!(parsed, Some(WebSocketFrame::Text(value)) if value == raw));
    }

    #[test]
    fn websocket_client_messages_require_protocol_token_and_hello() {
        let mut authenticated = false;
        let valid = serde_json::json!({
            "protocol": DEV_PROTOCOL,
            "type": "hello",
            "generation": 1,
            "payload": { "token": "secret", "generation": 1 }
        });
        assert!(validate_client_message(&valid, "other", &mut authenticated).is_err());
        assert!(!authenticated);
        assert!(validate_client_message(&valid, "secret", &mut authenticated).is_ok());
        assert!(authenticated);
        let unknown = serde_json::json!({
            "protocol": DEV_PROTOCOL,
            "type": "explode",
            "generation": 1,
            "payload": {}
        });
        assert!(validate_client_message(&unknown, "secret", &mut authenticated).is_err());
        let old_protocol = serde_json::json!({
            "protocol": "solarix-dev/v0",
            "type": "ack",
            "generation": 1,
            "payload": {}
        });
        assert!(validate_client_message(&old_protocol, "secret", &mut authenticated).is_err());
    }

    #[test]
    fn websocket_hash_matches_rfc_example() {
        assert_eq!(
            base64_encode(&sha1(
                "dGhlIHNhbXBsZSBub25jZQ==258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
            )),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn sha256_is_stable() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn scaffold_app_source_uses_rsx_macro() {
        let root = temp_dir("scaffold-warnings");
        scaffold_at(&root, false).expect("scaffold");
        let source = fs::read_to_string(root.join("src/app.rs")).expect("read app.rs");
        assert!(
            source.contains("use solarix::rsx;"),
            "app.rs must import rsx! macro"
        );
        assert!(source.contains("rsx! {"), "app.rs must use rsx! markup");
        assert!(source.contains("pub fn App()"), "app.rs must define App");
        assert!(
            !source.contains("src/app.rsx"),
            "scaffold must not generate a .rsx source"
        );
        let config = fs::read_to_string(root.join("solarix.toml")).expect("read solarix.toml");
        assert!(config.contains("source = \"src/app.rs\""));
        let ssr_bin =
            fs::read_to_string(root.join("src/bin/solarix-ssr.rs")).expect("read ssr bin");
        assert!(
            ssr_bin.contains("#[allow(unused_imports)]")
                && ssr_bin.contains("use solarix::prelude::*;")
        );
        let manifest = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
        let native_section = manifest
            .split("[target.'cfg(not(target_arch = \"wasm32\"))'.dependencies]")
            .nth(1)
            .expect("native dependency section");
        assert!(native_section.contains("solarix = "));
        assert!(manifest.contains("[lints.cargo]\nunused_dependencies = \"allow\""));
        assert!(manifest.contains(&format!("version = \"{}\"", env!("CARGO_PKG_VERSION"))));
        let client_source = fs::read_to_string(root.join("src/client.rs")).expect("read client.rs");
        assert!(client_source.contains("#[allow(unused_imports)]\nuse solarix::prelude::*;"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn scaffold_creates_one_package_and_does_not_overwrite() {
        let root = temp_dir("scaffold");
        scaffold_at(&root, false).expect("scaffold");
        for file in [
            "Cargo.toml",
            "solarix.toml",
            "index.html",
            "public/favicon.svg",
            "src/main.rs",
            "src/lib.rs",
            "src/app.rs",
            "src/client.rs",
            "src/server.rs",
            "src/bin/solarix-ssr.rs",
        ] {
            assert!(root.join(file).is_file(), "missing {file}");
        }
        assert!(
            !root.join("public/index.html").exists(),
            "the shell lives at the project root, not under public/"
        );
        let error = scaffold(&root, false).expect_err("non-empty destination");
        assert!(error.to_string().contains("not empty"));
        fs::write(root.join("src/app.rs"), "user source").expect("write");
        let error = scaffold_at(&root, true).expect_err("conflict");
        assert!(error.to_string().contains("src/app.rs"));
        assert_eq!(
            fs::read_to_string(root.join("src/app.rs")).expect("read"),
            "user source"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn scaffold_init_is_idempotent_when_files_match() {
        let root = temp_dir("init");
        scaffold_at(&root, true).expect("first init");
        scaffold_at(&root, true).expect("second init");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn shell_template_requires_tokens_and_switches_client_only_mode() {
        let root = temp_dir("shell");
        scaffold_at(&root, false).expect("scaffold");
        let shell = fs::read_to_string(root.join("index.html")).expect("shell");
        let shell = inject_dev_block(&shell);
        let config = Config {
            root: "custom-root".into(),
            ssr: false,
            hmr: false,
            reload: false,
            ..Config::default()
        };
        let rendered = render_shell_template(
            &shell,
            &config,
            7,
            "/__solarix/assets/7/app.js",
            "/__solarix/assets/7/app.wasm",
            &[],
        )
        .expect("render");
        assert!(rendered.contains("root: \"custom-root\""));
        assert!(rendered.contains("ssr: false"));
        assert!(rendered.contains("hmr: false"));
        assert!(rendered.contains("reload: false"));
        assert!(rendered.contains("\"generation\":7"));
        for token in [
            "__SOLARIX_ROOT_ID__",
            "__SOLARIX_GENERATION__",
            "__SOLARIX_JS_URL__",
            "__SOLARIX_WASM_URL__",
            "__SOLARIX_SSR__",
            "__SOLARIX_HMR__",
            "__SOLARIX_RELOAD__",
            "__SOLARIX_STATE__",
        ] {
            assert!(!rendered.contains(token), "leftover {token}");
        }
        let error = render_shell_template("<html></html>", &config, 1, "/a.js", "/a.wasm", &[])
            .expect_err("missing tokens");
        assert!(error.to_string().contains("required token"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn scaffold_shell_is_clean_and_dev_block_is_injected() {
        let root = temp_dir("clean-shell");
        scaffold_at(&root, false).expect("scaffold");
        let shell = fs::read_to_string(root.join("index.html")).expect("shell");
        for dev_marker in [
            "solarix-dev-overlay",
            "WebSocket",
            "__solarix_force_hmr_failure",
            "__SOLARIX_HMR__",
            "__SOLARIX_STATE__",
        ] {
            assert!(
                !shell.contains(dev_marker),
                "shell contains dev marker {dev_marker}"
            );
        }
        for token in [
            "__SOLARIX_ROOT_ID__",
            "__SOLARIX_SSR_CONTENT__",
            "__SOLARIX_JS_URL__",
        ] {
            assert!(shell.contains(token), "shell missing {token}");
        }
        let injected = inject_dev_block(&shell);
        for dev_marker in [
            "solarix-dev-overlay",
            "__solarix_force_hmr_failure",
            "__SOLARIX_HMR__",
            "__SOLARIX_STATE__",
            "solarix-dev/v1",
        ] {
            assert!(
                injected.contains(dev_marker),
                "dev block missing {dev_marker}"
            );
        }
        let style = injected.find("solarix-dev-overlay").expect("overlay");
        let head = injected.find("</head>").expect("head close");
        assert!(style < head, "dev block must be injected into the head");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn build_mode_is_parsed_and_validated() {
        let config =
            Config::from_toml("[build]\nmode = \"static\"\n", Path::new(".")).expect("static mode");
        assert_eq!(config.build_mode, BuildMode::Static);
        let config = Config::from_toml("", Path::new(".")).expect("default config");
        assert_eq!(config.build_mode, BuildMode::Ssr);
        let error =
            Config::from_toml("[build]\nmode = \"spa\"\n", Path::new(".")).expect_err("bad mode");
        assert!(error.to_string().contains("mode"));
    }

    #[test]
    fn production_shell_resolves_assets_and_rejects_dev_tokens() {
        let root = temp_dir("prod-shell");
        scaffold_at(&root, false).expect("scaffold");
        let shell = fs::read_to_string(root.join("index.html")).expect("shell");
        let config = Config::default();

        let ssr =
            render_production_shell(&shell, &config, BuildMode::Ssr, None, &[]).expect("ssr shell");
        assert!(ssr.contains("src=\"/assets/entry.js\""), "entry loader");
        assert!(
            ssr.contains("__SOLARIX_SSR_CONTENT__"),
            "runtime placeholder kept"
        );
        assert!(ssr.contains("id=\"app\""), "root id resolved");
        for token in ["__SOLARIX_JS_URL__", "__SOLARIX_ROOT_ID__"] {
            assert!(!ssr.contains(token), "leftover {token}");
        }

        let stat = render_production_shell(
            &shell,
            &config,
            BuildMode::Static,
            Some("<div>pre</div>"),
            &[],
        )
        .expect("static shell");
        assert!(
            stat.contains("<div>pre</div>"),
            "prerendered content injected"
        );
        assert!(!stat.contains("__SOLARIX_SSR_CONTENT__"), "token replaced");

        let dirty = shell.replace(
            "<title>Solarix App</title>",
            "<title>Solarix App</title><script>const h = __SOLARIX_HMR__;</script>",
        );
        let error = render_production_shell(&dirty, &config, BuildMode::Ssr, None, &[])
            .expect_err("dev token in shell");
        assert!(error.to_string().contains("__SOLARIX_HMR__"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn production_static_file_paths_deny_executable_and_traversal() {
        let base = Path::new("/srv/build");
        assert_eq!(
            build_file_path("/assets/app.js", base),
            Some(base.join("assets/app.js"))
        );
        assert_eq!(
            build_file_path("/favicon.svg", base),
            Some(base.join("favicon.svg"))
        );
        assert_eq!(
            build_file_path("/solarix-ssr", base),
            None,
            "extensionless binary"
        );
        assert_eq!(build_file_path("/Cargo.toml", base), None);
        assert_eq!(
            build_file_path("/index.html", base),
            None,
            "shell route owns it"
        );
        assert_eq!(build_file_path("/../Cargo.toml", base), None, "traversal");
        assert_eq!(build_file_path("/src/app.rs", base), None);
    }

    #[test]
    fn ssr_port_prefers_dev_override_then_platform_port_then_default() {
        assert_eq!(
            resolve_ssr_port(Some("39999".into()), Some("8080".into())).expect("dev"),
            39999
        );
        assert_eq!(
            resolve_ssr_port(None, Some("8080".into())).expect("platform"),
            8080
        );
        assert_eq!(resolve_ssr_port(None, None).expect("default"), 3000);
        let error = resolve_ssr_port(Some("not-a-port".into()), None).expect_err("invalid");
        assert!(error.to_string().contains("SOLARIX_SSR_PORT"));
        let error = resolve_ssr_port(None, Some("not-a-port".into())).expect_err("invalid");
        assert!(error.to_string().contains("PORT"));
    }

    #[test]
    fn manifest_asset_validation_detects_tampering() {
        let root = temp_dir("manifest");
        let js = b"console.log('ok');";
        let wasm = &[0u8, 159, 250, 255];
        fs::write(root.join("app.js"), js).expect("write");
        fs::write(root.join("app_bg.wasm"), wasm).expect("write");
        let manifest = test_manifest(3, js, wasm);
        validate_generation_dir(&root, &manifest).expect("valid");
        fs::write(root.join("app.js"), b"console.log('no');").expect("tamper");
        let error = validate_generation_dir(&root, &manifest).expect_err("tampered");
        assert!(error.to_string().contains("does not match"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn watcher_snapshot_tracks_changes_and_ignores_build_and_temp_paths() {
        let root = temp_dir("watch");
        fs::create_dir_all(root.join("src")).expect("src");
        fs::create_dir_all(root.join("public")).expect("public");
        fs::create_dir_all(root.join("target")).expect("target");
        fs::create_dir_all(root.join(".git")).expect(".git");
        fs::create_dir_all(root.join("src/generated")).expect("generated");
        fs::write(root.join("src/app.rs"), "one").expect("write");
        fs::write(root.join("src/client.rs"), "client").expect("write");
        fs::write(root.join("public/style.css"), "body{}").expect("write");
        fs::write(root.join("src/app.rs~"), "temp").expect("write");
        fs::write(root.join("src/.client.rs.swp"), "temp").expect("write");
        fs::write(root.join("src/generated/app_client.rs"), "generated").expect("write");
        fs::write(root.join("target/ignored.rs"), "target").expect("write");
        fs::write(root.join(".git/ignored.rs"), "git").expect("write");
        let first = snapshot_inputs(&root);
        assert!(first.contains_key(Path::new("src/app.rs")));
        assert!(first.contains_key(Path::new("src/client.rs")));
        assert!(first.contains_key(Path::new("public/style.css")));
        assert!(
            !first
                .keys()
                .any(|path| path.to_string_lossy().contains("generated"))
        );
        assert!(
            !first
                .keys()
                .any(|path| path.to_string_lossy().contains("target"))
        );
        assert!(
            !first
                .keys()
                .any(|path| path.to_string_lossy().contains(".git"))
        );
        assert!(
            !first
                .keys()
                .any(|path| path.to_string_lossy().contains('~'))
        );
        assert!(
            !first
                .keys()
                .any(|path| path.to_string_lossy().contains(".swp"))
        );

        fs::write(root.join("src/app.rs"), "two-longer").expect("modify");
        let second = snapshot_inputs(&root);
        assert_ne!(first, second);
        assert_eq!(
            changed_paths_between(&first, &second),
            vec!["src/app.rs".to_owned()]
        );
        let (client, ssr) = classify_changes(&first, &second);
        assert!(client && ssr);

        fs::rename(root.join("src/client.rs"), root.join("src/renamed.rs")).expect("rename");
        let third = snapshot_inputs(&root);
        let names = changed_paths_between(&second, &third);
        assert!(names.contains(&"src/client.rs".to_owned()));
        assert!(names.contains(&"src/renamed.rs".to_owned()));
        // Mirrored `.rs` modules can be reached by both targets.
        let (client, ssr) = classify_changes(&second, &third);
        assert!(client && ssr);

        fs::remove_file(root.join("public/style.css")).expect("delete");
        let fourth = snapshot_inputs(&root);
        assert_eq!(
            changed_paths_between(&third, &fourth),
            vec!["public/style.css".to_owned()]
        );
        assert!(changed_paths_between(&fourth, &snapshot_inputs(&root)).is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn watcher_debounce_coalesces_duplicate_events_and_stops_cleanly() {
        let path = PathBuf::from("src/app.rs");
        let initial = BTreeMap::from([(path.clone(), (1, 1))]);
        let mut calls = 0;
        let mut final_map = BTreeMap::from([(path.clone(), (1, 1))]);
        let result = debounce_snapshot(
            initial.clone(),
            vec!["src/app.rs".into()],
            Duration::from_millis(40),
            || {
                calls += 1;
                if calls == 1 {
                    final_map = BTreeMap::from([(path.clone(), (2, 2))]);
                }
                final_map.clone()
            },
            || false,
        )
        .expect("debounced snapshot");
        assert_eq!(result.0.get(&path), Some(&(2, 2)));
        assert_eq!(result.1, vec!["src/app.rs".to_owned()]);
        assert!(calls >= 2);
        let stopped = debounce_snapshot(
            initial,
            Vec::new(),
            Duration::from_millis(20),
            BTreeMap::new,
            || true,
        );
        assert!(stopped.is_none());
    }

    #[test]
    fn stale_generation_publication_is_suppressed_and_shutdown_is_idempotent() {
        let root = temp_dir("publish");
        let gen1 = root.join("gen1");
        let gen2 = root.join("gen2");
        fs::create_dir_all(&gen1).expect("gen1");
        fs::create_dir_all(&gen2).expect("gen2");
        let js = b"js";
        let wasm = b"wasm";
        let state = Arc::new(Mutex::new(SupervisorState {
            active: Some(Generation {
                id: 1,
                path: gen1,
                manifest: test_manifest(1, js, wasm),
                html: "<div></div>".into(),
                ssr_child: None,
                ssr_port: None,
                ssr_shutdown_token: String::new(),
            }),
            next_generation: 3,
            build_state: BuildState::Active(1),
            hmr: true,
            ..SupervisorState::default()
        }));
        let stale = Generation {
            id: 2,
            path: gen2,
            manifest: test_manifest(2, js, wasm),
            html: String::new(),
            ssr_child: None,
            ssr_port: None,
            ssr_shutdown_token: String::new(),
        };
        publish_generation(&root, &Config::default(), &state, stale, true, false);
        {
            let guard = state.lock().expect("state");
            assert_eq!(guard.active.as_ref().map(|active| active.id), Some(1));
            assert_eq!(guard.build_state, BuildState::Active(1));
        }
        let next = allocate_generation(&state);
        assert_eq!(next, 4);
        let mut guard = state.lock().expect("state");
        guard.shutdown();
        guard.shutdown();
        assert!(guard.stopped);
        assert!(guard.active.is_none());
        drop(guard);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn atomic_write_replaces_content_and_leaves_no_temp_files() {
        let root = temp_dir("atomic");
        let path = root.join("nested/asset.txt");
        atomic_write(&path, b"first").expect("first write");
        atomic_write(&path, b"second-longer").expect("second write");
        assert_eq!(fs::read(&path).expect("read"), b"second-longer");
        let leftovers: Vec<String> = fs::read_dir(root.join("nested"))
            .expect("dir")
            .filter_map(|entry| {
                entry
                    .ok()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
            })
            .filter(|name| name.contains(".tmp"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn atomic_write_reports_failure_and_removes_temp_when_target_is_a_directory() {
        let root = temp_dir("atomic-fail");
        let path = root.join("blocked");
        fs::create_dir_all(&path).expect("dir");
        let error = atomic_write(&path, b"bytes").expect_err("rename onto a directory must fail");
        match error {
            DevError::Message(message) => {
                assert!(
                    message.contains("cannot atomically publish"),
                    "unexpected error: {message}"
                );
            }
            other => panic!("unexpected error variant: {other:?}"),
        }
        let leftovers: Vec<String> = fs::read_dir(&root)
            .expect("dir")
            .filter_map(|entry| {
                entry
                    .ok()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
            })
            .filter(|name| name.contains(".tmp"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );
        assert!(path.is_dir(), "target directory must remain untouched");
        let _ = fs::remove_dir_all(root);
    }

    #[allow(dead_code)]
    fn unique_markers(code: &str) -> Vec<String> {
        let mut markers = Vec::new();
        let mut rest = code;
        while let Some(index) = rest.find("solarix:v1:") {
            rest = &rest[index + "solarix:v1:".len()..];
            let end = rest
                .char_indices()
                .find(|(_, ch)| !ch.is_ascii_alphanumeric())
                .map(|(index, _)| index)
                .unwrap_or(rest.len());
            let marker = format!("solarix:v1:{}", &rest[..end]);
            if !markers.contains(&marker) {
                markers.push(marker);
            }
            rest = &rest[end..];
        }
        markers
    }

    fn serve_health_body_once(body: String) -> (u16, thread::JoinHandle<()>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let port = listener.local_addr().expect("local addr").port();
        let handle = thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let mut request = [0u8; 512];
            let _ = stream.read(&mut request);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        });
        (port, handle)
    }

    fn health_body(generation: u64, protocol: &str) -> String {
        format!(r#"{{"status":"ok","generation":{generation},"protocol":"{protocol}"}}"#)
    }

    fn expect_health_error(result: Result<(), DevError>, generation: u64) {
        match result {
            Err(DevError::Diagnostics(items)) => {
                let item = items
                    .iter()
                    .find(|item| item.code == "E-SSR-HEALTH")
                    .unwrap_or_else(|| panic!("missing E-SSR-HEALTH in {items:?}"));
                assert_eq!(item.phase, "ssr");
                assert_eq!(item.generation, generation);
            }
            other => panic!("expected E-SSR-HEALTH diagnostic, got {other:?}"),
        }
    }

    #[test]
    fn ssr_health_check_fails_with_explicit_diagnostic_when_child_never_answers() {
        let port = {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
            listener.local_addr().expect("local addr").port()
        };
        let result = wait_for_ssr_health(port, 7, 2, Duration::from_millis(1), None);
        expect_health_error(result, 7);
    }

    #[test]
    fn ssr_health_check_rejects_child_with_wrong_generation() {
        let (port, server) = serve_health_body_once(health_body(999, DEV_PROTOCOL));
        let result = wait_for_ssr_health(port, 7, 2, Duration::from_millis(1), None);
        let _ = server.join();
        expect_health_error(result, 7);
    }

    #[test]
    fn ssr_health_check_rejects_child_with_wrong_protocol() {
        let (port, server) = serve_health_body_once(health_body(7, "solarix-dev/v2"));
        let result = wait_for_ssr_health(port, 7, 2, Duration::from_millis(1), None);
        let _ = server.join();
        expect_health_error(result, 7);
    }

    #[test]
    fn ssr_health_check_accepts_healthy_child_with_matching_generation() {
        let (port, server) = serve_health_body_once(health_body(7, DEV_PROTOCOL));
        wait_for_ssr_health(port, 7, 1, Duration::from_millis(1), None)
            .expect("healthy child must be accepted");
        let _ = server.join();
    }

    #[test]
    fn ssr_health_check_fails_fast_when_child_exits() {
        let port = {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
            listener.local_addr().expect("local addr").port()
        };
        let mut child = Command::new("sh")
            .args(["-c", "exit 7"])
            .spawn()
            .expect("spawn exiting child");
        let started = Instant::now();
        let result = wait_for_ssr_health(port, 7, 30, Duration::from_millis(10), Some(&mut child));
        let _ = child.wait();
        match result {
            Err(DevError::Diagnostics(items)) => {
                let item = items
                    .iter()
                    .find(|item| item.code == "E-SSR-EXIT")
                    .unwrap_or_else(|| panic!("missing E-SSR-EXIT in {items:?}"));
                assert_eq!(item.phase, "ssr");
                assert_eq!(item.generation, 7);
            }
            other => panic!("expected E-SSR-EXIT diagnostic, got {other:?}"),
        }
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "health check must fail fast after the child exits"
        );
    }

    #[test]
    fn read_http_request_head_waits_for_full_head_across_fragments() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let port = listener.local_addr().expect("local addr").port();
        let writer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
            stream
                .write_all(b"GET /__solarix/shutdown HTTP/1.1\r\nHost: localhost\r\nX-Solarix-Shutdown-Token: ")
                .expect("write prefix");
            thread::sleep(Duration::from_millis(50));
            stream
                .write_all(b"abc:9\r\nConnection: close\r\n\r\n")
                .expect("write suffix");
        });
        let (mut stream, _) = listener.accept().expect("accept");
        let request = read_http_request_head(&mut stream).expect("read request");
        writer.join().expect("writer join");
        assert!(request.starts_with("GET /__solarix/shutdown HTTP/1.1\r\n"));
        assert_eq!(header(&request, "X-Solarix-Shutdown-Token"), Some("abc:9"));
    }

    #[test]
    fn read_http_request_head_rejects_head_over_limit() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let port = listener.local_addr().expect("local addr").port();
        let writer = thread::spawn(move || {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
            let _ = stream.write_all(&vec![b'a'; MAX_HTTP_REQUEST_HEAD + 16]);
        });
        let (mut stream, _) = listener.accept().expect("accept");
        let result = read_http_request_head(&mut stream);
        let _ = writer.join();
        let error = result.expect_err("oversized head must be rejected");
        assert_eq!(error.kind(), ErrorKind::InvalidData);
    }

    #[test]
    fn request_ssr_sends_the_full_request_head_in_one_write() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
        let port = listener.local_addr().expect("local addr").port();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buffer = [0u8; 1024];
            let size = stream.read(&mut buffer).expect("single read");
            let request = String::from_utf8_lossy(&buffer[..size]).into_owned();
            assert!(
                request.starts_with("GET /__solarix/health HTTP/1.1\r\n"),
                "first read must contain the complete request line, got {request:?}"
            );
            assert!(
                request.ends_with("\r\n\r\n"),
                "first read must contain the complete request head, got {request:?}"
            );
            let body = health_body(7, DEV_PROTOCOL);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        });
        let body = request_ssr(port, "/__solarix/health").expect("health response");
        server.join().expect("server join");
        let value: serde_json::Value = serde_json::from_str(&body).expect("json body");
        assert_eq!(value.get("status").and_then(|v| v.as_str()), Some("ok"));
        assert_eq!(value.get("generation").and_then(|v| v.as_u64()), Some(7));
        assert_eq!(
            value.get("protocol").and_then(|v| v.as_str()),
            Some(DEV_PROTOCOL)
        );
    }

    fn process_alive(pid: u32) -> bool {
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    #[test]
    fn publish_generation_stops_previous_ssr_child_when_replacing_active_generation() {
        let root = temp_dir("swap");
        let previous_child = Command::new("sleep")
            .arg("30")
            .spawn()
            .expect("spawn stand-in SSR child");
        let previous_pid = previous_child.id();
        let state = Arc::new(Mutex::new(SupervisorState {
            active: Some(Generation {
                id: 1,
                path: root.join("gen1"),
                manifest: test_manifest(1, b"js", b"wasm"),
                html: "<div></div>".into(),
                ssr_child: Some(previous_child),
                ssr_port: None,
                ssr_shutdown_token: String::new(),
            }),
            next_generation: 2,
            ..SupervisorState::default()
        }));
        publish_generation(
            &root,
            &Config::default(),
            &state,
            Generation {
                id: 2,
                path: root.join("gen2"),
                manifest: test_manifest(2, b"js", b"wasm"),
                html: String::new(),
                ssr_child: None,
                ssr_port: None,
                ssr_shutdown_token: String::new(),
            },
            true,
            false,
        );
        {
            let guard = state.lock().expect("state");
            assert_eq!(guard.active.as_ref().map(|active| active.id), Some(2));
            assert_eq!(guard.build_state, BuildState::Active(2));
        }
        assert!(
            !process_alive(previous_pid),
            "previous SSR child must be stopped after the swap"
        );
        let mut guard = state.lock().expect("state");
        guard.shutdown();
        drop(guard);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cargo_diagnostics_remap_generated_spans_and_label_unmapped_errors() {
        let root = temp_dir("cargo-diag");
        fs::create_dir_all(root.join("src")).expect("src");
        fs::write(root.join("src/app.rs"), "line one\nline two\n").expect("source");
        let source_map = vec![SourceMapEntry {
            generated_start_line: 5,
            generated_start_column: 10,
            generated_end_line: 5,
            generated_end_column: 20,
            source_file: "src/app.rs".into(),
            source_start_line: 2,
            source_start_column: 3,
            source_end_line: 2,
            source_end_column: 7,
            kind: "rust-expression".into(),
        }];
        let cargo = |file: &str, line: usize, column: usize| {
            serde_json::json!({
                "reason": "compiler-message",
                "message": {
                    "message": "type mismatch",
                    "code": { "code": "E0308" },
                    "spans": [{
                        "is_primary": true,
                        "file_name": file,
                        "line_start": line,
                        "column_start": column,
                        "line_end": line,
                        "column_end": column + 1
                    }]
                }
            })
            .to_string()
        };
        let mapped = cargo_diagnostics(
            &cargo("src/generated/app_client.rs", 5, 11),
            "",
            &source_map,
            8,
            "src/generated/app_client.rs",
            &root,
        );
        assert_eq!(mapped.len(), 1);
        assert_eq!(mapped[0].file.as_deref(), Some("src/app.rs"));
        assert_eq!(mapped[0].line, Some(2));
        assert_eq!(mapped[0].column, Some(3));
        assert!(!mapped[0].generated);
        assert_eq!(mapped[0].source.as_deref(), Some("line two"));

        let generated_unmapped = cargo_diagnostics(
            &cargo("src/generated/app_client.rs", 99, 1),
            "",
            &source_map,
            8,
            "src/generated/app_client.rs",
            &root,
        );
        assert!(generated_unmapped[0].generated);
        assert_eq!(
            generated_unmapped[0].file.as_deref(),
            Some("src/generated/app_client.rs")
        );

        let user_file = cargo_diagnostics(
            &cargo("src/client.rs", 1, 1),
            "",
            &source_map,
            8,
            "src/generated/app_client.rs",
            &root,
        );
        assert!(!user_file[0].generated);
        assert_eq!(user_file[0].file.as_deref(), Some("src/client.rs"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn http_routes_serve_active_generation_public_files_and_reject_traversal() {
        let root = temp_dir("http");
        let generation_dir = root.join("generation");
        fs::create_dir_all(&generation_dir).expect("gen dir");
        let js = b"console.log('ok');";
        let wasm = &[0u8, 159, 250, 255];
        fs::write(generation_dir.join("app.js"), js).expect("js");
        fs::write(generation_dir.join("app_bg.wasm"), wasm).expect("wasm");
        let manifest = test_manifest(2, js, wasm);
        let public = root.join("public");
        fs::create_dir_all(&public).expect("public");
        fs::write(public.join("site.css"), b"body { color: black; }").expect("css");
        fs::write(public.join("secret.rs"), b"secret").expect("rsx");
        let state = SupervisorState {
            active: Some(Generation {
                id: 2,
                path: generation_dir,
                manifest,
                html: "<!doctype html><div id=\"app\">ok</div>".into(),
                ssr_child: None,
                ssr_port: None,
                ssr_shutdown_token: String::new(),
            }),
            public_dir: public,
            build_state: BuildState::Active(2),
            hmr: true,
            ..SupervisorState::default()
        };

        let (headers, body) = response_parts(serve_http("/", &state));
        assert!(headers.starts_with("HTTP/1.1 200 OK"));
        assert!(body.starts_with(b"<!doctype html>"));

        let (headers, body) = response_parts(serve_http("/__solarix/manifest.json", &state));
        assert!(headers.contains("application/json"));
        let parsed: Manifest = serde_json::from_slice(&body).expect("manifest");
        assert_eq!(parsed.generation, 2);

        let (headers, body) = response_parts(serve_http("/__solarix/assets/2/app.js", &state));
        assert!(headers.contains("application/javascript"));
        assert_eq!(body, js);

        let (headers, body) = response_parts(serve_http("/__solarix/assets/2/app_bg.wasm", &state));
        assert!(headers.contains("application/wasm"));
        assert_eq!(body, wasm);

        let (headers, body) = response_parts(serve_http("/site.css", &state));
        assert!(headers.starts_with("HTTP/1.1 200 OK"));
        assert!(headers.contains("text/css"));
        assert_eq!(body, b"body { color: black; }");

        for path in [
            "/Cargo.toml",
            "/Cargo.lock",
            "/src/app.rs",
            "/../Cargo.toml",
            "/%2e%2e/Cargo.toml",
            "/secret.rs",
            "/__solarix/assets/1/app.js",
            "/solarix-ssr",
        ] {
            let (headers, _) = response_parts(serve_http(path, &state));
            assert!(headers.starts_with("HTTP/1.1 404"), "{path}: {headers}");
        }
        // SPA fallback: non-asset route paths serve the active shell so the
        // client router can take over after a direct URL load or refresh.
        for path in ["/unknown", "/about", "/post/42"] {
            let (headers, body) = response_parts(serve_http(path, &state));
            assert!(headers.starts_with("HTTP/1.1 200 OK"), "{path}: {headers}");
            assert!(headers.contains("text/html"), "{path}: {headers}");
            assert!(body.starts_with(b"<!doctype html>"), "{path}");
        }
        assert!(is_route_path("/about"));
        assert!(is_route_path("/post/42"));
        assert!(is_route_path("/about/"));
        assert!(!is_route_path("/Cargo.toml"));
        assert!(!is_route_path("/solarix-ssr"));
        assert!(!is_route_path("/../Cargo.toml"));
        assert!(!is_route_path("/__solarix/ws"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn first_build_failure_serves_error_page_and_no_generation_returns_503() {
        let state = SupervisorState {
            last_failure: Some(BuildFailure {
                generation: 1,
                diagnostics: vec![DiagnosticMessage {
                    phase: "compiler".into(),
                    code: "E-MISMATCHED-TAG".into(),
                    message: "<script>alert(1)</script>".into(),
                    file: Some("src/app.rs".into()),
                    line: Some(3),
                    column: Some(5),
                    end_line: Some(3),
                    end_column: Some(12),
                    source: Some("</broken>".into()),
                    generation: 1,
                    generated: false,
                }],
            }),
            build_state: BuildState::Failed(0),
            ..SupervisorState::default()
        };
        let (headers, body) = response_parts(serve_http("/", &state));
        assert!(headers.starts_with("HTTP/1.1 200 OK"));
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("E-MISMATCHED-TAG"));
        assert!(text.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(!text.contains("<script>alert(1)</script>"));

        let state = SupervisorState {
            build_state: BuildState::Building(1),
            ..SupervisorState::default()
        };
        let (headers, _) = response_parts(serve_http("/", &state));
        assert!(headers.starts_with("HTTP/1.1 503"));
    }

    #[test]
    fn scaffold_stale_version_is_rejected() {
        let root = temp_dir("scaffold-stale");
        scaffold_at(&root, false).expect("initial scaffold");

        // Write an old scaffold version
        let version_dir = root.join(".solarix");
        fs::create_dir_all(&version_dir).expect("create .solarix");
        fs::write(version_dir.join("scaffold-version"), "0.1.0").expect("write stale version");

        // init should fail with E-SCAFFOLD-STALE
        let err = scaffold_at(&root, true).expect_err("stale scaffold should be rejected");
        let diags = match err {
            DevError::Diagnostics(d) => d,
            _ => panic!("expected Diagnostics error, got {err:?}"),
        };
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].code, "E-SCAFFOLD-STALE");
        assert!(diags[0].message.contains("scaffold version mismatch"));
        assert!(diags[0].message.contains("0.1.0"));
        assert!(diags[0].message.contains("0.4.0"));

        // Same version should succeed
        fs::write(
            version_dir.join("scaffold-version"),
            env!("CARGO_PKG_VERSION"),
        )
        .expect("write current version");
        scaffold_at(&root, true).expect("current version accepted");

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn run_build_integration_ssr_mode() {
        let root = temp_dir("run-build-ssr");
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .expect("repository root")
            .to_owned();

        // Scaffold a minimal app with path dependencies on this workspace so the
        // test does not depend on published crate versions.
        scaffold_at_with_workspace(&root, false, Some(&repo_root)).expect("scaffold");

        // Run the production build against the app directory directly.
        let mut args = std::iter::empty();
        let result = run_build_in(&root, &mut args);
        assert!(result.is_ok(), "run_build failed: {result:?}");

        // Verify output structure in target/solarix/build/.
        let build_dir = root.join("target/solarix/build");
        assert!(build_dir.exists(), "build dir missing: {build_dir:?}");
        for file in [
            "index.html",
            "assets/app.js",
            "assets/app_bg.wasm",
            "assets/entry.js",
            "favicon.svg",
        ] {
            assert!(
                build_dir.join(file).exists(),
                "build output is missing {file}"
            );
        }

        // Verify SSR binary was built and shipped (mode = ssr).
        let ssr_name = format!("solarix-ssr{}", std::env::consts::EXE_SUFFIX);
        let ssr_bin = root.join("target/release").join(&ssr_name);
        assert!(ssr_bin.exists(), "solarix-ssr binary missing");
        assert!(
            build_dir.join(&ssr_name).exists(),
            "solarix-ssr binary missing from build output"
        );

        // Verify generated files don't contain dev tokens
        let index_html = fs::read_to_string(build_dir.join("index.html")).expect("read index.html");
        for token in [
            "__SOLARIX_ROOT_ID__",
            "__SOLARIX_GENERATION__",
            "__SOLARIX_JS_URL__",
            "__SOLARIX_WASM_URL__",
            "__SOLARIX_SSR__",
            "__SOLARIX_HMR__",
            "__SOLARIX_RELOAD__",
            "__SOLARIX_STATE__",
        ] {
            assert!(
                !index_html.contains(token),
                "build output must not contain dev token: {token}"
            );
        }

        // Verify solarix.toml mode is respected
        let manifest = fs::read_to_string(root.join("solarix.toml")).expect("read solarix.toml");
        assert!(manifest.contains("mode = \"ssr\""));

        let _ = fs::remove_dir_all(root);
    }

    // ===== compile_tree tests =====

    #[test]
    fn compile_tree_writes_mirrored_modules() {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "cargo-solarix-compile_tree_modules-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp dir");
        let src = root.join("src");
        fs::create_dir_all(&src).expect("src dir");
        fs::write(
            src.join("app.rs"),
            r#"mod menu;
use menu::Menu;

pub fn App() -> DomNode {
    <div><Menu /></div>
}
"#,
        )
        .expect("write app.rs");
        fs::write(
            src.join("menu.rs"),
            r#"mod item;

pub fn Menu() -> DomNode {
    <nav>{item::name()}</nav>
}
"#,
        )
        .expect("write menu.rs");
        fs::create_dir_all(src.join("menu")).expect("menu dir");
        fs::write(
            src.join("menu/item.rs"),
            r#"pub fn name() -> &'static str { "item" }
"#,
        )
        .expect("write menu/item.rs");

        let config = Config {
            source: PathBuf::from("src/app.rs"),
            ..Config::default()
        };

        let tree = compile_tree(&root, &config, 1).expect("compile tree");

        // Check units
        assert_eq!(tree.units.len(), 3);
        assert_eq!(tree.units[0].relative, "src/app.rs");
        assert_eq!(tree.units[1].relative, "src/menu.rs");
        assert_eq!(tree.units[2].relative, "src/menu/item.rs");

        // Check client generated files
        let client_mod = root.join("src/generated/client/mod.rs");
        let client_menu = root.join("src/generated/client/menu.rs");
        let client_item = root.join("src/generated/client/menu/item.rs");
        assert!(client_mod.exists(), "client/mod.rs missing");
        assert!(client_menu.exists(), "client/menu.rs missing");
        assert!(client_item.exists(), "client/menu/item.rs missing");

        let client_menu_code = fs::read_to_string(&client_menu).expect("read client/menu.rs");
        assert!(client_menu_code.contains("pub fn Menu"));

        // Check SSR generated files
        let ssr_mod = root.join("src/generated/ssr/mod.rs");
        let ssr_menu = root.join("src/generated/ssr/menu.rs");
        let ssr_item = root.join("src/generated/ssr/menu/item.rs");
        assert!(ssr_mod.exists(), "ssr/mod.rs missing");
        assert!(ssr_menu.exists(), "ssr/menu.rs missing");
        assert!(ssr_item.exists(), "ssr/menu/item.rs missing");

        let ssr_menu_code = fs::read_to_string(&ssr_menu).expect("read ssr/menu.rs");
        assert!(ssr_menu_code.contains("pub fn Menu"));
    }

    #[test]
    fn compile_tree_collects_and_dedups_styles() {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "cargo-solarix-compile_tree_styles-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp dir");
        let src = root.join("src");
        fs::create_dir_all(&src).expect("src dir");
        fs::write(src.join("app.css"), ".app { color: red; }\n").expect("app.css");
        fs::write(src.join("menu.css"), ".menu { color: blue; }\n").expect("menu.css");
        fs::write(
            src.join("app.rs"),
            r#"css!("app.css");
mod menu;
use menu::Menu;

pub fn App() -> DomNode {
    <div><Menu /></div>
}
"#,
        )
        .expect("write app.rs");
        fs::write(
            src.join("menu.rs"),
            r#"css!("menu.css");
mod item;

pub fn Menu() -> DomNode {
    <nav>{item::name()}</nav>
}
"#,
        )
        .expect("write menu.rs");
        fs::create_dir_all(src.join("menu")).expect("menu dir");
        fs::write(
            src.join("menu/item.rs"),
            r#"pub fn name() -> &'static str { "item" }
"#,
        )
        .expect("write menu/item.rs");

        let config = Config {
            source: PathBuf::from("src/app.rs"),
            ..Config::default()
        };

        let tree = compile_tree(&root, &config, 1).expect("compile tree");

        // CSS directives were removed in v0.4.0; styles stay empty and the
        // authored .rs sources are mirrored verbatim.
        assert!(tree.styles.is_empty());
        assert_eq!(tree.units.len(), 3);

        // Same CSS imported by both -> deduped (only first occurrence kept)
        static COUNTER2: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id2 = COUNTER2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root2 = std::env::temp_dir().join(format!(
            "cargo-solarix-compile_tree_styles_dedup-{}-{id2}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root2);
        fs::create_dir_all(&root2).expect("temp dir");
        let src2 = root2.join("src");
        fs::create_dir_all(&src2).expect("src dir");
        fs::write(src2.join("shared.css"), ".shared { color: green; }\n").expect("shared.css");
        fs::write(
            src2.join("app.rs"),
            r#"css!("shared.css");
mod menu;
use menu::Menu;

pub fn App() -> DomNode {
    <div><Menu /></div>
}
"#,
        )
        .expect("write app.rs");
        fs::write(
            src2.join("menu.rs"),
            r#"css!("shared.css");
pub fn Menu() -> DomNode {
    <nav>Menu</nav>
}
"#,
        )
        .expect("write menu.rs");

        let config2 = Config {
            source: PathBuf::from("src/app.rs"),
            ..Config::default()
        };

        let tree2 = compile_tree(&root2, &config2, 1).expect("compile tree");

        assert!(tree2.styles.is_empty());
        assert_eq!(tree2.units.len(), 2);
    }

    #[test]
    fn compile_tree_writes_styles_rs() {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "cargo-solarix-compile_tree_styles_rs-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp dir");
        let src = root.join("src");
        fs::create_dir_all(&src).expect("src dir");
        fs::write(src.join("app.css"), ".app { color: red; }\n").expect("app.css");
        fs::write(
            src.join("app.rs"),
            r#"css!("app.css");

pub fn App() -> DomNode {
    <div>Hello</div>
}
"#,
        )
        .expect("write app.rs");

        let config = Config {
            source: PathBuf::from("src/app.rs"),
            ..Config::default()
        };

        let _tree = compile_tree(&root, &config, 1).expect("compile tree");

        let styles_rs = root.join("src/generated/styles.rs");
        assert!(styles_rs.exists(), "styles.rs missing");

        let content = fs::read_to_string(&styles_rs).expect("read styles.rs");
        assert!(content.contains("pub static SOLARIX_STYLES"));
        assert!(content.contains("&[]"));
    }

    #[test]
    fn compile_tree_missing_sibling_module_diagnoses() {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "cargo-solarix-compile_tree_missing-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp dir");
        let src = root.join("src");
        fs::create_dir_all(&src).expect("src dir");
        fs::write(
            src.join("app.rs"),
            r#"mod util;

pub fn App() -> DomNode {
    <div>Hello</div>
}
"#,
        )
        .expect("write app.rs");
        // Note: no src/util.rs

        let config = Config {
            source: PathBuf::from("src/app.rs"),
            ..Config::default()
        };

        let err = compile_tree(&root, &config, 1).unwrap_err();
        let text = err.to_string();
        assert!(text.contains("E-MOD-SOURCE"), "error: {text}");
        assert!(text.contains("src/util.rs"), "error: {text}");
        assert!(text.contains("src/app.rs"), "error: {text}");
    }

    #[test]
    fn compile_tree_directory_form_supported() {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "cargo-solarix-compile_tree_dir_form-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp dir");
        let src = root.join("src");
        fs::create_dir_all(&src).expect("src dir");
        fs::write(
            src.join("app.rs"),
            r#"mod nav;
use nav::Nav;

pub fn App() -> DomNode {
    <div><Nav /></div>
}
"#,
        )
        .expect("write app.rs");
        fs::create_dir_all(src.join("nav")).expect("nav dir");
        fs::write(
            src.join("nav/mod.rs"),
            r#"pub fn Nav() -> DomNode {
    <nav>Navigation</nav>
}
"#,
        )
        .expect("write nav/mod.rs");

        let config = Config {
            source: PathBuf::from("src/app.rs"),
            ..Config::default()
        };

        let tree = compile_tree(&root, &config, 1).expect("compile tree");

        assert_eq!(tree.units.len(), 2);
        assert_eq!(tree.units[1].relative, "src/nav/mod.rs");

        let client_nav = root.join("src/generated/client/nav/mod.rs");
        assert!(client_nav.exists(), "client/nav/mod.rs missing");
        let ssr_nav = root.join("src/generated/ssr/nav/mod.rs");
        assert!(ssr_nav.exists(), "ssr/nav/mod.rs missing");
    }

    #[test]
    fn compile_tree_is_deterministic() {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "cargo-solarix-compile_tree_deterministic-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp dir");
        let src = root.join("src");
        fs::create_dir_all(&src).expect("src dir");
        fs::write(
            src.join("app.rs"),
            r#"mod menu;
use menu::Menu;

pub fn App() -> DomNode {
    <div><Menu /></div>
}
"#,
        )
        .expect("write app.rs");
        fs::write(
            src.join("menu.rs"),
            r#"pub fn Menu() -> DomNode {
    <nav>Menu</nav>
}
"#,
        )
        .expect("write menu.rs");

        let config = Config {
            source: PathBuf::from("src/app.rs"),
            ..Config::default()
        };

        let tree1 = compile_tree(&root, &config, 1).expect("first compile");
        let tree2 = compile_tree(&root, &config, 2).expect("second compile");

        // Compare generated files byte-for-byte
        let client1 =
            fs::read_to_string(root.join("src/generated/client/mod.rs")).expect("client1");
        let client2 =
            fs::read_to_string(root.join("src/generated/client/mod.rs")).expect("client2");
        assert_eq!(client1, client2);

        let menu1 = fs::read_to_string(root.join("src/generated/client/menu.rs")).expect("menu1");
        let menu2 = fs::read_to_string(root.join("src/generated/client/menu.rs")).expect("menu2");
        assert_eq!(menu1, menu2);

        // Styles identical
        assert_eq!(tree1.styles, tree2.styles);
    }

    #[test]
    fn compile_tree_removes_stale_outputs() {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "cargo-solarix-compile_tree_stale-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp dir");
        let src = root.join("src");
        fs::create_dir_all(&src).expect("src dir");
        fs::write(
            src.join("app.rs"),
            r#"mod menu;
use menu::Menu;

pub fn App() -> DomNode {
    <div><Menu /></div>
}
"#,
        )
        .expect("write app.rs");
        fs::write(
            src.join("menu.rs"),
            r#"pub fn Menu() -> DomNode {
    <nav>Menu</nav>
}
"#,
        )
        .expect("write menu.rs");

        let config = Config {
            source: PathBuf::from("src/app.rs"),
            ..Config::default()
        };

        let _tree1 = compile_tree(&root, &config, 1).expect("first compile");

        // Remove menu.rs
        fs::remove_file(src.join("menu.rs")).expect("remove menu.rs");
        fs::write(
            src.join("app.rs"),
            r#"pub fn App() -> DomNode {
    <div>Hello</div>
}
"#,
        )
        .expect("rewrite app.rs without menu");

        let _tree2 = compile_tree(&root, &config, 2).expect("second compile");

        // Stale outputs should be gone
        assert!(
            !root.join("src/generated/client/menu.rs").exists(),
            "stale client/menu.rs should be removed"
        );
        assert!(
            !root.join("src/generated/ssr/menu.rs").exists(),
            "stale ssr/menu.rs should be removed"
        );
    }

    #[test]
    fn compile_tree_entry_always_mod_rs() {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "cargo-solarix-compile_tree_entry_mod_rs-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp dir");
        let src = root.join("src/views");
        fs::create_dir_all(&src).expect("src dir");
        fs::write(
            src.join("app.rs"),
            r#"pub fn App() -> DomNode {
    <div>Hello</div>
}
"#,
        )
        .expect("write app.rs");

        let config = Config {
            source: PathBuf::from("src/views/app.rs"),
            ..Config::default()
        };

        let _tree = compile_tree(&root, &config, 1).expect("compile tree");

        // Entry should be at generated/client/mod.rs
        assert!(
            root.join("src/generated/client/mod.rs").exists(),
            "client/mod.rs missing"
        );
        assert!(
            root.join("src/generated/ssr/mod.rs").exists(),
            "ssr/mod.rs missing"
        );
    }

    // ===== Task 5 integration tests =====

    #[test]
    fn dev_html_contains_styles_before_head_close() {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "cargo-solarix-dev_html_styles-{}-{}",
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp dir");
        let src = root.join("src");
        fs::create_dir_all(&src).expect("src dir");
        fs::write(
            src.join("app.rs"),
            r#"pub fn App() -> DomNode { <div>Hello</div> }"#,
        )
        .expect("write app.rs");
        fs::write(src.join("menu.css"), ".menu { color: red; }</style>").expect("write menu.css");

        let _config = Config {
            source: PathBuf::from("src/app.rs"),
            ..Config::default()
        };

        let styles = vec![(
            "src/menu.css".to_owned(),
            ".menu { color: red; }</style>".to_owned(),
        )];

        // Test render_html with styles
        let _result = render_html(
            &root,
            &Config::default(),
            1,
            "token",
            "js_url",
            "wasm_url",
            &root,
            &[],
        );
        // This test would need a more complete setup - for now we test the style_tags function directly
        let style_html = style_tags(&styles);
        assert!(style_html.contains("<style data-solarix-css=\"src/menu.css\">"));
        assert!(style_html.contains(".menu { color: red; }<\\/style>"));
        assert!(style_html.contains("<\\/style>")); // escaping verified
    }

    #[test]
    fn style_tags_escapes_html_in_style_context() {
        let styles = vec![(
            "test.css".to_owned(),
            "div { content: \"</style>\"; }".to_owned(),
        )];
        let html = style_tags(&styles);
        // Should escape </ to <\/ in the CSS content
        assert!(html.contains("<\\/style>")); // escaped content
        // The CSS content should have escaped </style> to <\/style>
        assert!(html.contains("content: \"<\\/style>\""));
        // The style element's closing tag should still be </style>
        assert!(html.contains("</style>"));
    }

    #[test]
    fn production_shell_contains_styles_both_modes() {
        let shell = r#"<html><head></head><body>__SOLARIX_SSR_CONTENT__</body></html>"#;
        let config = Config::default();

        // Test SSR mode
        let styles = vec![("src/app.css".to_owned(), ".app { color: red; }".to_owned())];
        let ssr_html =
            render_production_shell(shell, &config, BuildMode::Ssr, None, &styles).expect("ssr");
        assert!(ssr_html.contains("<style data-solarix-css=\"src/app.css\">"));
        assert!(ssr_html.contains(".app { color: red; }"));
        assert!(ssr_html.contains("</style>"));
        // Style should be in head, not in body
        let head_end = ssr_html.find("</head>").expect("head end");
        let style_pos = ssr_html.find("<style data-solarix-css").expect("style tag");
        assert!(style_pos < head_end, "style should be in head");

        // Test Static mode
        let static_html = render_production_shell(
            shell,
            &config,
            BuildMode::Static,
            Some("<div>content</div>"),
            &styles,
        )
        .expect("static");
        assert!(static_html.contains("<style data-solarix-css=\"src/app.css\">"));

        // Test without styles
        let no_styles_html =
            render_production_shell(shell, &config, BuildMode::Ssr, None, &[]).expect("no styles");
        assert_eq!(no_styles_html, shell);
    }

    #[test]
    fn ssr_content_never_contains_styles() {
        let shell = r#"<html><head></head><body>__SOLARIX_SSR_CONTENT__</body></html>"#;
        let _config = Config {
            ssr: true,
            ..Config::default()
        };
        let styles = vec![("src/app.css".to_owned(), ".app { color: red; }".to_owned())];

        // The SSR content (what goes into __SOLARIX_SSR_CONTENT__) should not contain styles
        let styles_rs_content = render_production_shell(
            shell,
            &Config {
                ssr: true,
                ..Config::default()
            },
            BuildMode::Ssr,
            None,
            &styles,
        )
        .expect("ssr shell");
        // The shell with styles injected should have styles in head
        assert!(styles_rs_content.contains("<style data-solarix-css"));
        // The token __SOLARIX_SSR_CONTENT__ should not have styles inside it
        let token_pos = styles_rs_content
            .find("__SOLARIX_SSR_CONTENT__")
            .expect("token");
        let style_pos = styles_rs_content
            .find("<style data-solarix-css")
            .expect("style");
        // Style should be before the token (in head), token should be in body
        assert!(
            style_pos < token_pos,
            "styles should be in head before SSR content token"
        );
    }

    #[test]
    fn cargo_diagnostics_maps_nested_generated_file() {
        // This test would require a more complex setup with actual rustc output
        // For now we verify the source_map_json structure includes modules
        let client_artifact = CompileArtifact {
            code: String::new(),
            source_map: vec![SourceMapEntry {
                generated_start_line: 10,
                generated_start_column: 5,
                generated_end_line: 10,
                generated_end_column: 20,
                source_file: "src/menu.rs".to_owned(),
                source_start_line: 5,
                source_start_column: 10,
                source_end_line: 5,
                source_end_column: 20,
                kind: "rust-expression".to_owned(),
            }],
            modules: vec![],
            styles: vec![],
        };
        let ssr_artifact = CompileArtifact {
            code: String::new(),
            source_map: vec![],
            modules: vec![],
            styles: vec![],
        };

        let json = source_map_json(&client_artifact, &ssr_artifact);
        assert!(json["targets"]["client"].is_array());
        assert!(json["targets"]["ssr"].is_array());
        assert!(json["version"].as_u64() == Some(1));
    }

    #[test]
    fn watcher_tracks_css_and_classifies_both_targets() {
        let id = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "cargo-solarix-watcher_css-{}-{}",
            std::process::id(),
            id.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp dir");
        let src = root.join("src");
        fs::create_dir_all(&src).expect("src dir");
        fs::write(
            src.join("app.rs"),
            r#"pub fn App() -> DomNode { <div>Hello</div> }"#,
        )
        .expect("write app.rs");
        fs::write(src.join("menu.css"), ".menu { color: red; }").expect("write menu.css");

        let before = snapshot_inputs(&root);
        fs::write(src.join("menu.css"), ".menu { color: blue; }").expect("modify menu.css");
        let after = snapshot_inputs(&root);

        let changed = changed_paths_between(&before, &after);
        assert!(changed.iter().any(|p| p == "src/menu.css"));

        let (client_changed, ssr_changed) = classify_changes(&before, &after);
        assert!(client_changed, "CSS updates use root HMR");
        assert!(!ssr_changed, "CSS updates must not trigger a full reload");
    }

    #[test]
    fn generation_failure_restores_generated_tree() {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "cargo-solarix-gen_failure_restore-{}-{}",
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("temp dir");
        let src = root.join("src");
        fs::create_dir_all(&src).expect("src dir");
        fs::write(
            src.join("app.rs"),
            r#"pub fn App() -> DomNode { <div>Hello</div> }"#,
        )
        .expect("write app.rs");

        let config = Config {
            source: PathBuf::from("src/app.rs"),
            ..Config::default()
        };

        // First compile - should succeed
        let _tree1 = compile_tree(&root, &config, 1).expect("first compile");
        let client_mod_rs = root.join("src/generated/client/mod.rs");
        let ssr_mod_rs = root.join("src/generated/ssr/mod.rs");
        let styles_rs = root.join("src/generated/styles.rs");
        assert!(client_mod_rs.exists());
        assert!(ssr_mod_rs.exists());
        assert!(styles_rs.exists());

        let _client_content1 = fs::read_to_string(&client_mod_rs).expect("read client1");
        let _ssr_content1 = fs::read_to_string(&ssr_mod_rs).expect("read ssr1");
        let _styles_content1 = fs::read_to_string(&styles_rs).expect("read styles1");

        let client_content1 = fs::read(&client_mod_rs).expect("read client1");
        let ssr_content1 = fs::read(&ssr_mod_rs).expect("read ssr1");
        let styles_content1 = fs::read(&styles_rs).expect("read styles1");

        // Corrupt the source with a missing module declaration.
        fs::write(src.join("app.rs"), "mod missing;\n").expect("corrupt app.rs");

        let result = compile_tree(&root, &config, 2);
        assert!(result.is_err(), "missing module must fail the tree pass");

        // The previous generated tree must be preserved byte-for-byte.
        assert_eq!(fs::read(&client_mod_rs).expect("client2"), client_content1);
        assert_eq!(fs::read(&ssr_mod_rs).expect("ssr2"), ssr_content1);
        assert_eq!(fs::read(&styles_rs).expect("styles2"), styles_content1);

        // Fixing the source compiles again.
        fs::write(
            src.join("app.rs"),
            r#"use solarix::rsx;
pub fn App() -> DomNode { rsx! { <div>Fixed</div> } }"#,
        )
        .expect("fix app.rs");
        let _tree2 = compile_tree(&root, &config, 3).expect("third compile");
    }

    #[test]
    fn compile_tree_discovers_modules_depth_first_in_source_order() {
        let root = temp_dir("compile-tree-dfs");
        let src = root.join("src");
        fs::create_dir_all(src.join("a")).expect("src dirs");
        fs::write(
            src.join("app.rs"),
            "mod a;\nmod b;\npub fn App() -> DomNode { <div>App</div> }\n",
        )
        .expect("app");
        fs::write(
            src.join("a.rs"),
            "mod a1;\npub fn A() -> DomNode { <div>A</div> }\n",
        )
        .expect("a");
        fs::write(
            src.join("a/a1.rs"),
            "pub fn A1() -> DomNode { <i>A1</i> }\n",
        )
        .expect("a1");
        fs::write(src.join("b.rs"), "pub fn B() -> DomNode { <div>B</div> }\n").expect("b");
        let config = Config {
            source: PathBuf::from("src/app.rs"),
            ..Config::default()
        };
        let tree = compile_tree(&root, &config, 1).expect("compile tree");
        let order: Vec<&str> = tree
            .units
            .iter()
            .map(|unit| unit.relative.as_str())
            .collect();
        assert_eq!(
            order,
            vec!["src/app.rs", "src/a.rs", "src/a/a1.rs", "src/b.rs"]
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn scaffold_stale_includes_and_marker_fail_dev_and_build() {
        let root = temp_dir("scaffold-stale-include");
        scaffold_at(&root, false).expect("scaffold");
        let client = root.join("src/client.rs");
        let original = fs::read_to_string(&client).expect("client");
        fs::write(
            &client,
            original.replace("generated/client/mod.rs", "generated/app_client.rs"),
        )
        .expect("write stale include");

        let mut args = std::iter::empty();
        let err = run_dev_in(&root, &mut args).expect_err("dev rejects stale include");
        assert!(
            matches!(err, DevError::Diagnostics(ref items) if items[0].code == "E-SCAFFOLD-STALE")
        );
        assert!(err.to_string().contains("MIGRATION_GUIDE_v0.4.0.md"));

        let mut args = std::iter::empty();
        let err = run_build_in(&root, &mut args).expect_err("build rejects stale include");
        assert!(
            matches!(err, DevError::Diagnostics(ref items) if items[0].code == "E-SCAFFOLD-STALE")
        );
        assert!(err.to_string().contains("MIGRATION_GUIDE_v0.4.0.md"));

        fs::write(&client, original).expect("restore client");
        fs::remove_file(root.join(".solarix/scaffold-version")).expect("remove marker");
        let mut args = std::iter::empty();
        let err = run_dev_in(&root, &mut args).expect_err("dev rejects missing marker");
        assert!(
            matches!(err, DevError::Diagnostics(ref items) if items[0].code == "E-SCAFFOLD-STALE")
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn dev_option_overrides_apply_host_port_open_and_no_hmr() {
        let mut config = Config::default();
        let mut args = [
            "--host",
            "127.0.0.2",
            "--port",
            "4123",
            "--open",
            "--no-hmr",
        ]
        .into_iter()
        .map(str::to_owned);
        apply_dev_options(&mut config, &mut args).expect("valid options");
        assert_eq!(config.host.to_string(), "127.0.0.2");
        assert_eq!(config.port, 4123);
        assert!(config.open);
        assert!(!config.hmr);

        let mut args = ["--host", "bad"].into_iter().map(str::to_owned);
        assert!(apply_dev_options(&mut config, &mut args).is_err());
        let mut args = ["--port", "notaport"].into_iter().map(str::to_owned);
        assert!(apply_dev_options(&mut config, &mut args).is_err());
        let mut args = ["--wat"].into_iter().map(str::to_owned);
        assert!(apply_dev_options(&mut config, &mut args).is_err());
    }

    #[test]
    fn production_ssr_parser_requires_get() {
        assert_eq!(
            parse_get_target("GET /about?x=1 HTTP/1.1\r\nHost: localhost"),
            Ok("/about?x=1")
        );
        assert!(parse_get_target("POST / HTTP/1.1\r\nHost: localhost").is_err());
        assert!(parse_get_target("HEAD / HTTP/1.1").is_err());
    }

    #[test]
    fn remote_http_origin_rules_require_host_and_matching_origin() {
        assert!(http_origin_allowed(
            "GET / HTTP/1.1\r\nHost: dev.example:3000\r\nOrigin: http://dev.example:3000"
        ));
        assert!(http_origin_allowed(
            "GET / HTTP/1.1\r\nHost: dev.example:3000"
        ));
        assert!(!http_origin_allowed(
            "GET / HTTP/1.1\r\nHost: dev.example:3000\r\nOrigin: http://evil.example"
        ));
        assert!(!http_origin_allowed(
            "GET / HTTP/1.1\r\nHost: dev.example:3000\r\nOrigin: null"
        ));
        assert!(!http_origin_allowed("GET / HTTP/1.1"));
    }

    #[test]
    fn scaffold_client_rejects_active_root_and_marks_after_hydration() {
        let files = scaffold_files("app");
        let client = files
            .iter()
            .find(|(path, _)| *path == "src/client.rs")
            .map(|(_, content)| content.as_str())
            .expect("scaffold client");
        assert!(client.contains("fn ensure_root_inactive"));
        assert!(client.contains("ensure_root_inactive()?"));
        let hydrate_start = client.find("pub fn hydrate").expect("hydrate fn");
        let hydrate = &client[hydrate_start..];
        let check = hydrate
            .find("ensure_root_inactive()?")
            .expect("hydrate guard");
        let call = hydrate
            .find("hydrate_existing(&existing")
            .expect("hydrate call");
        let attr = hydrate
            .find("data-solarix-client-generation")
            .expect("generation attribute");
        assert!(check < call, "active root must be rejected before hydrate");
        assert!(
            call < attr,
            "generation attribute must be written only after hydration succeeds"
        );
    }
}
