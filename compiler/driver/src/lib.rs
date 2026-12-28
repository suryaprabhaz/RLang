use rlang_ast::{Item, Program};
use rlang_cranelift::{
    CompileOptions, compile_to_object,
    linker::{find_runtime_lib, link_executable},
};
use rlang_diagnostics::{Diagnostic, DiagnosticEngine, DiagnosticKind, Span};
use rlang_ir::lower::{LowerOptions, lower_program};
use rlang_optimizer::{OptLevel, optimize};
use rlang_parser::parse;
use rlang_semantic::{SemanticResult, analyze};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectManifest {
    pub package: PackageMeta,
    #[serde(default)]
    pub dependencies: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub build: BuildConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageMeta {
    pub name: String,
    pub version: String,
    #[serde(default = "default_entry")]
    pub entry: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub license: String,
}

fn default_entry() -> String {
    "main.rl".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BuildConfig {
    #[serde(default)]
    pub opt_level: Option<String>,
}

pub struct CheckOutput {
    pub diagnostics: DiagnosticEngine,
    pub program: Program,
    pub semantic: SemanticResult,
}

pub struct BuildOptions {
    pub opt_level: OptLevel,
    pub debug_hooks: bool,
    pub output: Option<PathBuf>,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            opt_level: OptLevel::Basic,
            debug_hooks: false,
            output: None,
        }
    }
}

/// Loads a root `.rl` file and resolves local file imports (relative / `src/`) into a single merged Program.
pub fn load_and_check(entry_path: &Path) -> Result<CheckOutput, String> {
    let mut engine = DiagnosticEngine::new();
    let mut visited = HashSet::new();
    let mut merged_items = Vec::new();

    load_module_recursive(entry_path, &mut engine, &mut visited, &mut merged_items)?;

    let program = Program {
        items: merged_items,
        span: Span::default(),
    };
    let semantic = analyze(&program);
    engine.extend(semantic.diagnostics.clone());

    Ok(CheckOutput {
        diagnostics: engine,
        program,
        semantic,
    })
}

fn load_module_recursive(
    path: &Path,
    engine: &mut DiagnosticEngine,
    visited: &mut HashSet<PathBuf>,
    out_items: &mut Vec<Item>,
) -> Result<(), String> {
    let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if !visited.insert(canon) {
        return Ok(());
    }
    let source = std::fs::read_to_string(path)
        .map_err(|e| format!("Failed to read `{}`: {}", path.display(), e))?;
    let fid = engine.add_file(path.display().to_string(), &source);
    let parsed = parse(&source, fid);
    engine.extend(parsed.diagnostics);

    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    for item in parsed.program.items {
        if let Item::Import(ref imp) = item {
            let (mod_path, span) = match imp {
                rlang_ast::ImportDecl::Module { path, span, .. }
                | rlang_ast::ImportDecl::From { path, span, .. } => (path, *span),
            };
            if let Some(local_file) = resolve_local_import(base_dir, mod_path) {
                load_module_recursive(&local_file, engine, visited, out_items)?;
                continue;
            }
            let name = mod_path.join(".");
            if !matches!(
                name.as_str(),
                "math"
                    | "text"
                    | "file"
                    | "path"
                    | "json"
                    | "time"
                    | "random"
                    | "crypto"
                    | "process"
                    | "system"
                    | "network"
                    | "web"
                    | "database"
                    | "thread"
                    | "async"
                    | "test"
                    | "list"
                    | "map"
                    | "set"
                    | "core"
            ) {
                engine.push(
                    Diagnostic::error(
                        DiagnosticKind::Package,
                        "E4002",
                        format!("Cannot resolve module `{name}`."),
                        span,
                    )
                    .with_suggestion(
                        "Check the local .rl file or run rlang install for declared dependencies.",
                    ),
                );
                continue;
            }
        }
        out_items.push(item);
    }
    Ok(())
}

fn resolve_local_import(base_dir: &Path, segments: &[String]) -> Option<PathBuf> {
    let rel = segments.join("/") + ".rl";
    for candidate in [base_dir.join(&rel), base_dir.join("src").join(&rel)] {
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let base = base_dir
        .canonicalize()
        .or_else(|_| std::env::current_dir())
        .ok()?;
    let root = base
        .ancestors()
        .find(|dir| dir.join("rlang.toml").is_file())?;
    let local = root.join("src").join(&rel);
    if local.is_file() {
        return Some(local);
    }
    let manifest: ProjectManifest =
        toml::from_str(&std::fs::read_to_string(root.join("rlang.toml")).ok()?).ok()?;
    let name = segments.first()?;
    if !manifest.dependencies.contains_key(name) {
        return None;
    }
    let package = root.join("rlang_packages").join(name).canonicalize().ok()?;
    let entry = if segments.len() == 1 {
        let installed: ProjectManifest =
            toml::from_str(&std::fs::read_to_string(package.join("rlang.toml")).ok()?).ok()?;
        installed.package.entry
    } else {
        format!("src/{}.rl", segments[1..].join("/"))
    };
    let file = package.join(entry).canonicalize().ok()?;
    (file.starts_with(package) && file.is_file()).then_some(file)
}

pub fn build_native(entry_path: &Path, opts: &BuildOptions) -> Result<PathBuf, String> {
    let check = load_and_check(entry_path)?;
    if check.diagnostics.has_errors() {
        return Err(check.diagnostics.render_all());
    }

    let mut ir = lower_program(
        &check.program,
        &check.semantic,
        &LowerOptions {
            debug_hooks: opts.debug_hooks,
        },
    );
    optimize(&mut ir, opts.opt_level);

    let stem = entry_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("program");

    let exe_path = opts.output.clone().unwrap_or_else(|| {
        entry_path
            .parent()
            .unwrap_or(Path::new("."))
            .join("build")
            .join(format!("{stem}{}", std::env::consts::EXE_SUFFIX))
    });

    if exe_path == entry_path
        || (exe_path.exists() && exe_path.canonicalize().ok() == entry_path.canonicalize().ok())
    {
        return Err("Output would overwrite the source file".into());
    }
    let work = tempfile::tempdir().map_err(|e| e.to_string())?;
    let obj_path = work.path().join("module.obj");
    compile_to_object(
        &ir,
        &obj_path,
        &CompileOptions {
            opt_level: opts.opt_level,
            target_triple: None,
        },
    )?;

    let rt_lib = find_runtime_lib().ok_or_else(|| {
        let mut eng = DiagnosticEngine::new();
        eng.push(
            Diagnostic::error(
                DiagnosticKind::Linker,
                "E4001",
                "Could not locate `rlang_runtime` static library.",
                Span::default(),
            )
            .with_suggestion(
                "Run `cargo build -p rlang-runtime` first so the runtime library is built.",
            ),
        );
        eng.render_all()
    })?;

    link_executable(&obj_path, &exe_path, &rt_lib)?;

    Ok(exe_path)
}

pub fn check_source_text(name: &str, source: &str) -> CheckOutput {
    let mut engine = DiagnosticEngine::new();
    let fid = engine.add_file(name, source);
    let parsed = parse(source, fid);
    engine.extend(parsed.diagnostics);
    let semantic = analyze(&parsed.program);
    engine.extend(semantic.diagnostics.clone());
    CheckOutput {
        diagnostics: engine,
        program: parsed.program,
        semantic,
    }
}
