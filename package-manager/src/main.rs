use clap::{Parser, Subcommand};
use rlang_pkg::{
    add_dependency, default_registry_dir, init_project, install_dependencies, publish_local,
    remove_dependency, search_registry, verify_lockfile,
};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "rlpkg", about = "Official RLang Package Manager")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    New {
        name: String,
    },
    Init,
    Add {
        name: String,
        #[arg(long)]
        version: Option<String>,
    },
    Remove {
        name: String,
    },
    Install,
    Update,
    Publish,
    Search {
        query: String,
    },
    Verify,
    Info {
        name: String,
    },
}

fn main() {
    let cli = Cli::parse();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let reg = default_registry_dir();

    let res: Result<(), String> = match cli.cmd {
        Cmd::New { name } => {
            let dir = cwd.join(&name);
            init_project(&dir, &name).map(|_| println!("Created package `{}`", name))
        }
        Cmd::Init => {
            let name = cwd
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("app")
                .to_string();
            init_project(&cwd, &name).map(|_| println!("Initialized package `{}`", name))
        }
        Cmd::Add { name, version } => add_dependency(&cwd, &name, version.as_deref(), &reg)
            .map(|_| println!("Added `{}`", name)),
        Cmd::Remove { name } => {
            remove_dependency(&cwd, &name).map(|_| println!("Removed `{}`", name))
        }
        Cmd::Install | Cmd::Update => install_dependencies(&cwd, &reg)
            .map(|_| println!("Dependencies installed and locked in rlang.lock")),
        Cmd::Publish => publish_local(&cwd, &reg).map(|e| {
            println!(
                "Published {}@{} (sha256: {})",
                e.name, e.version, e.checksum
            )
        }),
        Cmd::Search { query } => {
            let hits = search_registry(&reg, &query);
            if hits.is_empty() {
                println!("No packages found matching `{}`.", query);
            } else {
                for h in hits {
                    println!("{} ({}) - {}", h.name, h.version, h.description);
                }
            }
            Ok(())
        }
        Cmd::Verify => {
            verify_lockfile(&cwd).map(|n| println!("Verified {} locked package(s) via SHA-256.", n))
        }
        Cmd::Info { name } => {
            let hits = search_registry(&reg, &name);
            for h in hits {
                println!(
                    "{} v{}\n  {}\n  sha256: {}",
                    h.name, h.version, h.description, h.checksum
                );
            }
            Ok(())
        }
    };

    if let Err(e) = res {
        eprintln!("rlpkg error: {}", e);
        std::process::exit(1);
    }
}
