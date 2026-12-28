use std::path::{Path, PathBuf};
use std::process::Command;

pub fn link_executable(obj_path: &Path, exe_path: &Path, runtime_lib: &Path) -> Result<(), String> {
    if let Some(parent) = exe_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create output directory: {}", e))?;
    }

    #[cfg(target_os = "windows")]
    {
        link_windows(obj_path, exe_path, runtime_lib)
    }

    #[cfg(not(target_os = "windows"))]
    {
        link_unix(obj_path, exe_path, runtime_lib)
    }
}

#[cfg(target_os = "windows")]
fn link_windows(obj_path: &Path, exe_path: &Path, runtime_lib: &Path) -> Result<(), String> {
    let linker = find_windows_linker().ok_or_else(|| {
        "No Windows linker (MSVC `link.exe` or `rust-lld.exe`) found. Run `rlang doctor` to inspect toolchain paths.".to_string()
    })?;

    let mut cmd = Command::new(&linker);
    if linker
        .file_name()
        .is_some_and(|n| n.to_string_lossy().contains("rust-lld"))
    {
        cmd.arg("-flavor").arg("link");
    }

    cmd.arg("/NOLOGO");
    cmd.arg(format!("/OUT:{}", exe_path.display()));
    cmd.arg("/SUBSYSTEM:CONSOLE");
    cmd.arg("/DEFAULTLIB:msvcrt");

    for lib_dir in find_windows_lib_dirs() {
        cmd.arg(format!("/LIBPATH:{}", lib_dir.display()));
    }

    cmd.arg(obj_path);
    cmd.arg(runtime_lib);

    // Windows system libraries required by Rust std inside rlang_runtime
    for sys_lib in [
        "kernel32.lib",
        "advapi32.lib",
        "bcrypt.lib",
        "userenv.lib",
        "ws2_32.lib",
        "ntdll.lib",
        "ucrt.lib",
        "vcruntime.lib",
        "msvcrt.lib",
        "oldnames.lib",
        "legacy_stdio_definitions.lib",
        "synchronization.lib",
        "shell32.lib",
        "ole32.lib",
    ] {
        cmd.arg(sys_lib);
    }

    let output = cmd
        .output()
        .map_err(|e| format!("Failed to invoke linker `{}`: {}", linker.display(), e))?;

    if !output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Linker `{}` failed (exit {:?}):\n{}\n{}",
            linker.display(),
            output.status.code(),
            stdout,
            stderr
        ));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn find_windows_linker() -> Option<PathBuf> {
    if let Some(tools) = std::env::var_os("VCToolsInstallDir") {
        let linker = PathBuf::from(tools).join("bin/Hostx64/x64/link.exe");
        if linker.is_file() {
            return Some(linker);
        }
    }
    // 1. Check MSVC link.exe in standard VS installations
    for base in [
        std::env::var_os("ProgramFiles")
            .map(PathBuf::from)
            .map(|p| p.join("Microsoft Visual Studio")),
        std::env::var_os("ProgramFiles(x86)")
            .map(PathBuf::from)
            .map(|p| p.join("Microsoft Visual Studio")),
    ]
    .into_iter()
    .flatten()
    {
        if let Some(found) = find_msvc_tool(&base, "link.exe") {
            return Some(found);
        }
    }
    // 2. Fallback to rust-lld.exe inside active rustup toolchain
    if let Ok(home) = std::env::var("USERPROFILE") {
        let tc_dir = PathBuf::from(home).join(".rustup").join("toolchains");
        if let Ok(entries) = std::fs::read_dir(tc_dir) {
            for e in entries.flatten() {
                let candidate = e
                    .path()
                    .join("lib/rustlib/x86_64-pc-windows-msvc/bin/rust-lld.exe");
                if candidate.exists() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn find_msvc_tool(vs_root: &Path, tool_name: &str) -> Option<PathBuf> {
    if !vs_root.exists() {
        return None;
    }
    for year in std::fs::read_dir(vs_root).ok()?.flatten() {
        for edition in ["BuildTools", "Community", "Professional", "Enterprise"] {
            let msvc_dir = year.path().join(edition).join("VC/Tools/MSVC");
            if let Ok(vers) = std::fs::read_dir(&msvc_dir) {
                let mut ver_paths: Vec<PathBuf> = vers.flatten().map(|e| e.path()).collect();
                ver_paths.sort();
                if let Some(latest) = ver_paths.last() {
                    let cand = latest.join("bin/Hostx64/x64").join(tool_name);
                    if cand.exists() {
                        return Some(cand);
                    }
                }
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn find_windows_lib_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    // MSVC VC/lib/x64
    for base in [
        std::env::var_os("ProgramFiles")
            .map(PathBuf::from)
            .map(|p| p.join("Microsoft Visual Studio")),
        std::env::var_os("ProgramFiles(x86)")
            .map(PathBuf::from)
            .map(|p| p.join("Microsoft Visual Studio")),
    ]
    .into_iter()
    .flatten()
    {
        let vs_root = base;
        if let Ok(years) = std::fs::read_dir(vs_root) {
            for year in years.flatten() {
                for edition in ["BuildTools", "Community", "Professional", "Enterprise"] {
                    let msvc_dir = year.path().join(edition).join("VC/Tools/MSVC");
                    if let Ok(vers) = std::fs::read_dir(&msvc_dir) {
                        let mut ver_paths: Vec<PathBuf> =
                            vers.flatten().map(|e| e.path()).collect();
                        ver_paths.sort();
                        if let Some(latest) = ver_paths.last() {
                            let lib_x64 = latest.join("lib/x64");
                            if lib_x64.exists() {
                                dirs.push(lib_x64);
                            }
                        }
                    }
                }
            }
        }
    }
    // Windows Kits 10 Lib/<ver>/{um,ucrt}/x64
    let Some(kits_root) = std::env::var_os("ProgramFiles(x86)") else {
        return dirs;
    };
    let kits_lib = PathBuf::from(kits_root).join("Windows Kits/10/Lib");
    if let Ok(vers) = std::fs::read_dir(kits_lib) {
        let mut ver_paths: Vec<PathBuf> = vers.flatten().map(|e| e.path()).collect();
        ver_paths.sort();
        if let Some(latest) = ver_paths.last() {
            let um = latest.join("um/x64");
            let ucrt = latest.join("ucrt/x64");
            if um.exists() {
                dirs.push(um);
            }
            if ucrt.exists() {
                dirs.push(ucrt);
            }
        }
    }
    dirs
}

#[cfg(not(target_os = "windows"))]
fn link_unix(obj_path: &Path, exe_path: &Path, runtime_lib: &Path) -> Result<(), String> {
    let mut cmd = Command::new("cc");
    cmd.arg(obj_path);
    cmd.arg(runtime_lib);
    cmd.arg("-o").arg(exe_path);
    cmd.arg("-lpthread").arg("-ldl").arg("-lm");
    #[cfg(target_os = "macos")]
    {
        cmd.arg("-framework").arg("Security");
    }
    let output = cmd
        .output()
        .map_err(|e| format!("Failed to invoke `cc` linker: {}", e))?;
    if !output.status.success() {
        return Err(format!(
            "Linker `cc` failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}

pub fn find_runtime_lib() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let lib_name = "rlang_runtime.lib";
    #[cfg(not(target_os = "windows"))]
    let lib_name = "librlang_runtime.a";

    // 1. Next to current executable
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let cand = dir.join(lib_name);
            if cand.exists() {
                return Some(cand);
            }
            let cand2 = dir.join("deps").join(lib_name);
            if cand2.exists() {
                return Some(cand2);
            }
        }
    }

    // Never search the caller's project or its parents for native code.
    None
}
