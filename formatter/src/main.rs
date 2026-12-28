use clap::Parser;
use rlang_fmt::format_path;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "rlang-fmt", about = "Official RLang code formatter")]
struct Args {
    #[arg(long, help = "Check formatting without modifying files")]
    check: bool,
    #[arg(required = true, help = "Files or directories to format")]
    paths: Vec<PathBuf>,
}

fn main() {
    let args = Args::parse();
    let mut dirty = false;

    for path in &args.paths {
        match format_path(path, args.check) {
            Ok(changed) => dirty |= changed,
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                std::process::exit(1);
            }
        }
    }
    if args.check && dirty {
        std::process::exit(1);
    }
}
