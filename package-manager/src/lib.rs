use rlang_driver::{BuildConfig, PackageMeta, ProjectManifest};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Lockfile {
    #[serde(default)]
    pub packages: Vec<LockedPackage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockedPackage {
    pub name: String,
    pub version: String,
    pub checksum: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegistryIndexEntry {
    pub name: String,
    pub version: String,
    pub description: String,
    pub checksum: String,
    pub path: String,
}

fn component(value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.starts_with('.')
        || value.ends_with('.')
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._+".contains(c))
    {
        return Err(format!("Invalid package name or version: {value:?}"));
    }
    Ok(())
}

fn reject_link(path: &Path) -> Result<(), String> {
    if path.is_symlink() {
        return Err(format!(
            "Package paths must not be symbolic links: {}",
            path.display()
        ));
    }
    Ok(())
}

pub fn default_registry_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("RLPKG_REGISTRY") {
        return PathBuf::from(custom);
    }
    #[cfg(target_os = "windows")]
    let home = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".to_string());
    #[cfg(not(target_os = "windows"))]
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".rlang").join("registry")
}

pub fn init_project(dir: &Path, name: &str) -> Result<(), String> {
    fs::create_dir_all(dir.join("src")).map_err(|e| e.to_string())?;
    fs::create_dir_all(dir.join("tests")).map_err(|e| e.to_string())?;
    fs::create_dir_all(dir.join("assets")).map_err(|e| e.to_string())?;

    let manifest = ProjectManifest {
        package: PackageMeta {
            name: name.to_string(),
            version: "0.1.0".to_string(),
            entry: "main.rl".to_string(),
            description: format!("RLang project {}", name),
            license: "Apache-2.0".to_string(),
        },
        dependencies: BTreeMap::new(),
        build: BuildConfig::default(),
    };
    let toml_str = toml::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    let manifest_path = dir.join("rlang.toml");
    if !manifest_path.exists() {
        fs::write(&manifest_path, toml_str).map_err(|e| e.to_string())?;
    }

    let main_path = dir.join("main.rl");
    if !main_path.exists() {
        fs::write(&main_path, format!("say \"Hello from {}!\"\n", name))
            .map_err(|e| e.to_string())?;
    }

    let test_path = dir.join("tests").join("basic_test.rl");
    if !test_path.exists() {
        fs::write(
            &test_path,
            "import test\n\ntest.assert_eq(1 + 1, 2)\nsay \"Basic test passed!\"\n",
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn read_manifest(project_dir: &Path) -> Result<ProjectManifest, String> {
    let p = project_dir.join("rlang.toml");
    let raw =
        fs::read_to_string(&p).map_err(|e| format!("Could not read {}: {}", p.display(), e))?;
    toml::from_str(&raw).map_err(|e| format!("Invalid rlang.toml: {}", e))
}

pub fn write_manifest(project_dir: &Path, manifest: &ProjectManifest) -> Result<(), String> {
    let s = toml::to_string_pretty(manifest).map_err(|e| e.to_string())?;
    fs::write(project_dir.join("rlang.toml"), s).map_err(|e| e.to_string())
}

pub fn compute_dir_checksum(dir: &Path) -> Result<String, String> {
    let mut files = Vec::new();
    collect_files_sorted(dir, dir, &mut files)?;
    files.sort();
    let mut hasher = Sha256::new();
    for rel in files {
        hasher.update(rel.as_bytes());
        let data = fs::read(dir.join(&rel)).map_err(|e| e.to_string())?;
        hasher.update(&data);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn collect_files_sorted(root: &Path, cur: &Path, out: &mut Vec<String>) -> Result<(), String> {
    for entry in fs::read_dir(cur).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        reject_link(&entry.path())?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "Package paths must be UTF-8")?;
        if name == "build" || name == ".git" || name == "rlang_packages" {
            continue;
        }
        if path.is_dir() {
            collect_files_sorted(root, &path, out)?;
        } else if let Ok(rel) = path.strip_prefix(root) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

pub fn publish_local(project_dir: &Path, registry: &Path) -> Result<RegistryIndexEntry, String> {
    let manifest = read_manifest(project_dir)?;
    component(&manifest.package.name)?;
    component(&manifest.package.version)?;
    reject_link(&registry.join("packages"))?;
    reject_link(&registry.join("packages").join(&manifest.package.name))?;
    let pkg_dir = registry
        .join("packages")
        .join(&manifest.package.name)
        .join(&manifest.package.version);
    reject_link(&pkg_dir)?;
    if pkg_dir.exists() {
        return Err("Version already published. Increment package.version.".into());
    }
    if std::path::absolute(&pkg_dir)
        .map_err(|e| e.to_string())?
        .starts_with(std::path::absolute(project_dir).map_err(|e| e.to_string())?)
    {
        return Err("Choose a registry outside the package directory.".into());
    }
    fs::create_dir_all(&pkg_dir).map_err(|e| e.to_string())?;
    copy_package_files(project_dir, &pkg_dir)?;
    let checksum = compute_dir_checksum(&pkg_dir)?;
    let entry = RegistryIndexEntry {
        name: manifest.package.name.clone(),
        version: manifest.package.version.clone(),
        description: manifest.package.description.clone(),
        checksum,
        path: pkg_dir.to_string_lossy().to_string(),
    };
    let meta_path = pkg_dir.join("package.meta.toml");
    fs::write(
        &meta_path,
        toml::to_string_pretty(&entry).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(entry)
}

fn copy_package_files(src: &Path, dst: &Path) -> Result<(), String> {
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        reject_link(&entry.path())?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "Package paths must be UTF-8")?;
        if name == "build" || name == ".git" || name == "rlang_packages" {
            continue;
        }
        let sp = entry.path();
        let dp = dst.join(&name);
        if sp.is_dir() {
            fs::create_dir_all(&dp).map_err(|e| e.to_string())?;
            copy_package_files(&sp, &dp)?;
        } else {
            fs::copy(&sp, &dp).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub fn add_dependency(
    project_dir: &Path,
    name: &str,
    version: Option<&str>,
    registry: &Path,
) -> Result<(), String> {
    let mut manifest = read_manifest(project_dir)?;
    component(name)?;
    if let Some(v) = version.filter(|v| *v != "*") {
        component(v)?;
    }
    let ver = version.unwrap_or("*").to_string();
    manifest.dependencies.insert(name.to_string(), ver);
    write_manifest(project_dir, &manifest)?;
    install_dependencies(project_dir, registry)
}

pub fn remove_dependency(project_dir: &Path, name: &str) -> Result<(), String> {
    let mut manifest = read_manifest(project_dir)?;
    component(name)?;
    reject_link(&project_dir.join("rlang_packages"))?;
    if manifest.dependencies.remove(name).is_none() {
        return Err(format!(
            "Dependency `{}` is not listed in rlang.toml.",
            name
        ));
    }
    write_manifest(project_dir, &manifest)?;
    let pkg_dst = project_dir.join("rlang_packages").join(name);
    if pkg_dst.exists() {
        fs::remove_dir_all(&pkg_dst).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn install_dependencies(project_dir: &Path, registry: &Path) -> Result<(), String> {
    let manifest = read_manifest(project_dir)?;
    let mut lock = Lockfile::default();
    let pkgs_root = project_dir.join("rlang_packages");
    reject_link(&pkgs_root)?;
    fs::create_dir_all(&pkgs_root).map_err(|e| e.to_string())?;

    for (name, req_ver) in &manifest.dependencies {
        component(name)?;
        let pkg_versions_dir = registry.join("packages").join(name);
        if !pkg_versions_dir.exists() {
            return Err(format!(
                "Package `{}` not found in local registry `{}`.",
                name,
                registry.display()
            ));
        }
        let chosen_ver = if req_ver == "*" {
            let mut vers: Vec<String> = fs::read_dir(&pkg_versions_dir)
                .map_err(|e| e.to_string())?
                .flatten()
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect();
            vers.sort();
            vers.pop()
                .ok_or_else(|| format!("No versions available for `{}`.", name))?
        } else {
            req_ver.clone()
        };

        component(&chosen_ver)?;
        let src_dir = pkg_versions_dir.join(&chosen_ver);
        reject_link(&src_dir)?;
        let meta_raw = fs::read_to_string(src_dir.join("package.meta.toml"))
            .map_err(|e| format!("Missing metadata for {}@{}: {}", name, chosen_ver, e))?;
        let meta: RegistryIndexEntry = toml::from_str(&meta_raw).map_err(|e| e.to_string())?;

        // Security: verify package integrity before copying; never execute install scripts
        let actual_checksum = compute_dir_checksum_excluding_meta(&src_dir)?;
        if actual_checksum != meta.checksum {
            return Err(format!(
                "SECURITY WARNING: Checksum mismatch for {}@{}! Expected {}, got {}.",
                name, chosen_ver, meta.checksum, actual_checksum
            ));
        }

        let dst_dir = pkgs_root.join(name);
        if dst_dir.exists() {
            fs::remove_dir_all(&dst_dir).map_err(|e| e.to_string())?;
        }
        fs::create_dir_all(&dst_dir).map_err(|e| e.to_string())?;
        copy_package_files(&src_dir, &dst_dir)?;
        let _ = fs::remove_file(dst_dir.join("package.meta.toml"));

        lock.packages.push(LockedPackage {
            name: name.clone(),
            version: chosen_ver,
            checksum: meta.checksum,
            source: format!("local:{}", src_dir.display()),
        });
    }

    let lock_toml = toml::to_string_pretty(&lock).map_err(|e| e.to_string())?;
    fs::write(project_dir.join("rlang.lock"), lock_toml).map_err(|e| e.to_string())?;
    Ok(())
}

fn compute_dir_checksum_excluding_meta(dir: &Path) -> Result<String, String> {
    let mut files = Vec::new();
    collect_files_sorted(dir, dir, &mut files)?;
    files.retain(|f| f != "package.meta.toml");
    files.sort();
    let mut hasher = Sha256::new();
    for rel in files {
        hasher.update(rel.as_bytes());
        let data = fs::read(dir.join(&rel)).map_err(|e| e.to_string())?;
        hasher.update(&data);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn verify_lockfile(project_dir: &Path) -> Result<usize, String> {
    let lock_raw = fs::read_to_string(project_dir.join("rlang.lock"))
        .map_err(|e| format!("Failed to read rlang.lock: {}", e))?;
    let lock: Lockfile = toml::from_str(&lock_raw).map_err(|e| e.to_string())?;
    for pkg in &lock.packages {
        component(&pkg.name)?;
        let pdir = project_dir.join("rlang_packages").join(&pkg.name);
        if !pdir.exists() {
            return Err(format!("Installed package `{}` is missing.", pkg.name));
        }
        let sum = compute_dir_checksum(&pdir)?;
        if sum != pkg.checksum {
            return Err(format!(
                "Checksum mismatch for installed package `{}`: expected {}, got {}.",
                pkg.name, pkg.checksum, sum
            ));
        }
    }
    Ok(lock.packages.len())
}

pub fn search_registry(registry: &Path, query: &str) -> Vec<RegistryIndexEntry> {
    let mut results = Vec::new();
    let pkgs = registry.join("packages");
    if let Ok(entries) = fs::read_dir(pkgs) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.to_lowercase().contains(&query.to_lowercase()) {
                if let Ok(vers) = fs::read_dir(e.path()) {
                    for v in vers.flatten() {
                        let meta_path = v.path().join("package.meta.toml");
                        if let Ok(raw) = fs::read_to_string(meta_path) {
                            if let Ok(entry) = toml::from_str::<RegistryIndexEntry>(&raw) {
                                results.push(entry);
                            }
                        }
                    }
                }
            }
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publish_install_and_verify_local_package() {
        let dir = tempfile::tempdir().unwrap();
        let tmp = dir.path();
        let reg = tmp.join("registry");
        let lib_proj = tmp.join("mylib");
        let app_proj = tmp.join("myapp");

        init_project(&lib_proj, "mylib").unwrap();
        let entry = publish_local(&lib_proj, &reg).unwrap();
        assert_eq!(entry.name, "mylib");

        init_project(&app_proj, "myapp").unwrap();
        add_dependency(&app_proj, "mylib", None, &reg).unwrap();
        let count = verify_lockfile(&app_proj).unwrap();
        assert_eq!(count, 1);

        fs::write(app_proj.join("rlang_packages/mylib/main.rl"), "changed").unwrap();
        assert!(verify_lockfile(&app_proj).is_err());
        assert!(publish_local(&lib_proj, &reg).is_err());
    }

    #[test]
    fn invalid_package_components_are_rejected() {
        for value in ["", ".", "..", "../lib", "a/b", "C:", "trailing."] {
            assert!(component(value).is_err());
        }
    }
}
