mod repl;
use clap::{Parser, Subcommand};
use rlang_cranelift::linker::find_runtime_lib;
use rlang_driver::{BuildOptions, build_native, load_and_check};
use rlang_fmt::format_path;
use rlang_optimizer::OptLevel;
use rlang_pkg::{
    add_dependency, default_registry_dir, init_project, install_dependencies, remove_dependency,
};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Parser)]
#[command(
    name = "rlang",
    version,
    about = "RLang Compiler, Runner & Developer CLI"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Interactive native compilation session
    Repl,
    /// Create a new RLang project directory
    New { name: String },
    /// Initialize an RLang project in the current directory
    Init,
    /// Compile natively and run an RLang program
    Run {
        file: Option<PathBuf>,
        #[arg(trailing_var_arg = true)]
        args: Vec<String>,
    },
    /// Compile an RLang program to a standalone native executable
    Build {
        file: Option<PathBuf>,
        #[arg(long)]
        release: bool,
        #[arg(long)]
        debug: bool,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Type-check and analyze an RLang program without compiling
    Check {
        /// One or more independent entry points. Defaults to the current project.
        files: Vec<PathBuf>,
        /// Suppress the success summary while retaining diagnostics.
        #[arg(long, short)]
        quiet: bool,
    },
    /// Run project tests under tests/
    Test { dir: Option<PathBuf> },
    /// Format RLang source files
    Format {
        path: Option<PathBuf>,
        #[arg(long)]
        check: bool,
    },
    /// Add a package dependency
    Add {
        package_name: String,
        #[arg(long)]
        version: Option<String>,
    },
    /// Remove a package dependency
    Remove { package_name: String },
    /// Install dependencies from rlang.toml
    Install,
    /// Update dependencies
    Update,
    /// Remove build artifacts
    Clean,
    /// Check compiler, runtime, and linker health
    Doctor,
    /// Display supported target architecture info
    Target,
    /// Print compiler version
    Version,
}

fn resolve_entry(opt: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(p) = opt {
        return Ok(p);
    }
    let manifest_path = Path::new("rlang.toml");
    if manifest_path.exists() {
        let m = rlang_pkg::read_manifest(Path::new("."))?;
        return Ok(PathBuf::from(m.package.entry));
    }
    let main_rl = PathBuf::from("main.rl");
    if main_rl.exists() {
        return Ok(main_rl);
    }
    Err(
        "No `.rl` file specified and no `rlang.toml` or `main.rl` found in current directory."
            .to_string(),
    )
}

fn main() {
    let cli = Cli::parse();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    let code = match cli.cmd {
        Cmd::Repl => match repl::run() {
            Ok(()) => 0,
            Err(err) => {
                eprintln!("{err}");
                1
            }
        },
        Cmd::New { name } => match init_project(&cwd.join(&name), &name) {
            Ok(_) => {
                println!("Created RLang project `{}/`", name);
                0
            }
            Err(e) => {
                eprintln!("Error: {}", e);
                1
            }
        },
        Cmd::Init => {
            let name = cwd
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("app")
                .to_string();
            match init_project(&cwd, &name) {
                Ok(_) => {
                    println!("Initialized RLang project `{}`", name);
                    0
                }
                Err(e) => {
                    eprintln!("Error: {}", e);
                    1
                }
            }
        }
        Cmd::Check { mut files, quiet } => {
            if files.is_empty() {
                match resolve_entry(None) {
                    Ok(path) => files.push(path),
                    Err(error) => {
                        eprintln!("Error: {error}");
                        std::process::exit(1);
                    }
                }
            }
            let mut failed = 0;
            for path in &files {
                match load_and_check(path) {
                    Ok(out) => {
                        if !out.diagnostics.diagnostics.is_empty() {
                            eprintln!("{}", out.diagnostics.render_all());
                        }
                        if out.diagnostics.has_errors() {
                            failed += 1;
                        }
                    }
                    Err(error) => {
                        eprintln!("Error in {:?}: {error}", path);
                        failed += 1;
                    }
                }
            }
            if failed > 0 {
                eprintln!("Check failed for {failed} of {} entries.", files.len());
                1
            } else {
                if !quiet {
                    if files.len() == 1 {
                        println!("Check passed with 0 errors.");
                    } else {
                        println!("Checked {} entries with 0 errors.", files.len());
                    }
                }
                0
            }
        }
        Cmd::Build {
            file,
            release,
            debug,
            output,
        } => {
            let opt = if release {
                OptLevel::Release
            } else {
                OptLevel::Basic
            };
            match resolve_entry(file).and_then(|p| {
                build_native(
                    &p,
                    &BuildOptions {
                        opt_level: opt,
                        debug_hooks: debug,
                        output,
                    },
                )
            }) {
                Ok(exe) => {
                    println!("Built native executable: {}", exe.display());
                    0
                }
                Err(e) => {
                    eprintln!("{}", e);
                    1
                }
            }
        }
        Cmd::Run { file, args } => {
            match resolve_entry(file).and_then(|p| {
                let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
                let temp_exe = tmp
                    .path()
                    .join(format!("run{}", std::env::consts::EXE_SUFFIX));
                let built = build_native(
                    &p,
                    &BuildOptions {
                        opt_level: OptLevel::Basic,
                        debug_hooks: false,
                        output: Some(temp_exe),
                    },
                )?;
                let status = Command::new(&built)
                    .args(&args)
                    .status()
                    .map_err(|e| format!("Failed to run `{}`: {}", built.display(), e))?;
                let _ = std::fs::remove_file(&built);
                Ok(status.code().unwrap_or(1))
            }) {
                Ok(rc) => rc,
                Err(e) => {
                    eprintln!("{}", e);
                    1
                }
            }
        }
        Cmd::Test { dir } => {
            let test_dir = dir.unwrap_or_else(|| PathBuf::from("tests"));
            if !test_dir.is_dir() {
                eprintln!("No test directory `{}` found.", test_dir.display());
                1
            } else {
                let mut passed = 0;
                let mut failed = 0;
                if let Ok(entries) = std::fs::read_dir(&test_dir) {
                    for e in entries.flatten() {
                        let p = e.path();
                        if p.extension().is_some_and(|x| x == "rl") {
                            let tmp = match tempfile::tempdir() {
                                Ok(dir) => dir,
                                Err(e) => {
                                    eprintln!("{e}");
                                    failed += 1;
                                    continue;
                                }
                            };
                            let temp_exe = tmp
                                .path()
                                .join(format!("test{}", std::env::consts::EXE_SUFFIX));
                            match build_native(
                                &p,
                                &BuildOptions {
                                    opt_level: OptLevel::Basic,
                                    debug_hooks: false,
                                    output: Some(temp_exe),
                                },
                            ) {
                                Ok(exe) => {
                                    let out = Command::new(&exe).output();
                                    let _ = std::fs::remove_file(&exe);
                                    match out {
                                        Ok(o) if o.status.success() => {
                                            println!("PASS {}", p.display());
                                            passed += 1;
                                        }
                                        Ok(o) => {
                                            eprintln!(
                                                "FAIL {}:\n{}",
                                                p.display(),
                                                String::from_utf8_lossy(&o.stderr)
                                            );
                                            failed += 1;
                                        }
                                        Err(err) => {
                                            eprintln!("FAIL {}: {}", p.display(), err);
                                            failed += 1;
                                        }
                                    }
                                }
                                Err(err) => {
                                    eprintln!("COMPILE FAIL {}:\n{}", p.display(), err);
                                    failed += 1;
                                }
                            }
                        }
                    }
                }
                println!("\nTest summary: {} passed, {} failed", passed, failed);
                i32::from(failed > 0 || passed == 0)
            }
        }
        Cmd::Format { path, check } => {
            let target = path.unwrap_or_else(|| PathBuf::from("."));
            match format_path(&target, check) {
                Ok(dirty) => i32::from(check && dirty),
                Err(e) => {
                    eprintln!("{}: {e}", target.display());
                    1
                }
            }
        }
        Cmd::Add {
            package_name,
            version,
        } => {
            let reg = default_registry_dir();
            match add_dependency(&cwd, &package_name, version.as_deref(), &reg) {
                Ok(_) => {
                    println!("Added `{}`", package_name);
                    0
                }
                Err(e) => {
                    eprintln!("Error: {}", e);
                    1
                }
            }
        }
        Cmd::Remove { package_name } => match remove_dependency(&cwd, &package_name) {
            Ok(_) => {
                println!("Removed `{}`", package_name);
                0
            }
            Err(e) => {
                eprintln!("Error: {}", e);
                1
            }
        },
        Cmd::Install | Cmd::Update => {
            let reg = default_registry_dir();
            match install_dependencies(&cwd, &reg) {
                Ok(_) => {
                    println!("Installed dependencies.");
                    0
                }
                Err(e) => {
                    eprintln!("Error: {}", e);
                    1
                }
            }
        }
        Cmd::Clean => {
            let b = cwd.join("build");
            if b.exists() {
                if let Err(e) = std::fs::remove_dir_all(&b) {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
                println!("Cleaned {}", b.display());
            } else {
                println!("Nothing to clean.");
            }
            0
        }
        Cmd::Doctor => {
            println!("RLang Doctor");
            println!("  Version: {}", env!("CARGO_PKG_VERSION"));
            println!(
                "  OS: {} ({})",
                std::env::consts::OS,
                std::env::consts::ARCH
            );
            match find_runtime_lib() {
                Some(rt) => println!("  Runtime library: OK ({})", rt.display()),
                None => {
                    eprintln!("  Runtime library: MISSING (build `rlang-runtime`)");
                    std::process::exit(1);
                }
            }
            0
        }
        Cmd::Target => {
            println!(
                "Host target: {}-{}",
                std::env::consts::ARCH,
                std::env::consts::OS
            );
            println!("Backend: Cranelift");
            0
        }
        Cmd::Version => {
            println!("rlang {}", env!("CARGO_PKG_VERSION"));
            0
        }
    };

    std::process::exit(code);
}
