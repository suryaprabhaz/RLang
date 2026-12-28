mod session;
use clap::Parser;
use rlang_driver::{BuildOptions, build_native};
use rlang_optimizer::OptLevel;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{self, BufRead, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;

#[derive(Parser)]
#[command(
    name = "rlang-debug",
    about = "RLang Debugger and Debug Adapter Protocol (DAP) Server"
)]
struct Args {
    #[arg(
        long,
        help = "Run in Debug Adapter Protocol (DAP) stdio mode for IDE integration"
    )]
    dap: bool,
    #[arg(help = "RLang source file to debug in CLI mode")]
    file: Option<PathBuf>,
}

fn main() {
    let args = Args::parse();
    if args.dap {
        session::run();
    } else if let Some(file) = args.file {
        run_cli_debugger(&file);
    } else {
        eprintln!("Usage: rlang-debug <file.rl> | rlang-debug --dap");
        std::process::exit(1);
    }
}

fn run_cli_debugger(file: &PathBuf) {
    let tmp = tempfile::tempdir().expect("create private debugger directory");
    let temp_exe = tmp
        .path()
        .join(format!("debug{}", std::env::consts::EXE_SUFFIX));
    let exe = match build_native(
        file,
        &BuildOptions {
            opt_level: OptLevel::None,
            debug_hooks: true,
            output: Some(temp_exe),
        },
    ) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Build failed:\n{}", e);
            std::process::exit(1);
        }
    };

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind debug socket");
    let addr = listener.local_addr().unwrap();
    let mut child = Command::new(&exe)
        .env("RLANG_DEBUG_ADDR", addr.to_string())
        .spawn()
        .expect("spawn debuggee");

    println!("RLang Debugger attached to {}", file.display());
    println!("Commands: [s]tep, [c]ontinue, [b <line>] breakpoint, [q]uit");

    if let Ok((mut stream, _)) = listener.accept() {
        let mut reader = io::BufReader::new(stream.try_clone().unwrap());
        let mut breakpoints: HashSet<usize> = HashSet::new();
        let mut stepping = true;
        let stdin = io::stdin();

        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let trimmed = line.trim();
                    if let Some(rest) = trimmed.strip_prefix("STEP ") {
                        let parts: Vec<&str> = rest.split(':').collect();
                        let ln: usize = parts.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
                        if stepping || breakpoints.contains(&ln) {
                            println!("Paused at {}:{}", file.display(), ln);
                            loop {
                                print!("(rldbg) ");
                                let _ = io::stdout().flush();
                                let mut cmd = String::new();
                                if stdin.read_line(&mut cmd).unwrap_or(0) == 0 {
                                    stepping = false;
                                    break;
                                }
                                let c = cmd.trim();
                                if c == "s" || c == "step" || c.is_empty() {
                                    stepping = true;
                                    break;
                                } else if c == "c" || c == "continue" {
                                    stepping = false;
                                    break;
                                } else if let Some(b) = c.strip_prefix("b ") {
                                    if let Ok(bln) = b.trim().parse::<usize>() {
                                        breakpoints.insert(bln);
                                        println!("Breakpoint set at line {}", bln);
                                    }
                                } else if c == "q" || c == "quit" {
                                    let _ = child.kill();
                                    return;
                                }
                            }
                        }
                        let _ = stream.write_all(b"OK\n");
                        let _ = stream.flush();
                    }
                }
            }
        }
    }

    let _ = child.wait();
    let _ = std::fs::remove_file(&exe);
}

fn read_dap(reader: &mut impl BufRead) -> Option<Value> {
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let t = line.trim();
        if t.is_empty() {
            break;
        }
        if let Some(rest) = t.strip_prefix("Content-Length:") {
            len = rest.trim().parse().unwrap_or(0);
        }
    }
    if len == 0 || len > 8 * 1024 * 1024 {
        return None;
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

fn send_dap(writer: &mut impl Write, seq: &mut i64, msg_type: &str, mut payload: Value) {
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("seq".to_string(), json!(*seq));
        obj.insert("type".to_string(), json!(msg_type));
        *seq += 1;
    }
    let body = payload.to_string();
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    let _ = writer.write_all(header.as_bytes());
    let _ = writer.write_all(body.as_bytes());
    let _ = writer.flush();
}
