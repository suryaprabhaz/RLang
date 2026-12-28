use super::*;
use std::io::{self, Write};

/// A source session. Each submission is an independent native process.
/// Only :keep blocks become the prelude for subsequent submissions.
pub fn run() -> Result<(), String> {
    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let file = temp.path().join("session.rl");
    let mut prelude = String::new();
    let mut block = String::new();
    let mut keep = false;
    let mut multiline = false;
    println!(
        "RLang native REPL. :keep starts a reusable block, :begin a one-shot block. End with :end. :reset or :quit."
    );
    loop {
        print!("{}", if multiline { "... " } else { ">>> " });
        io::stdout().flush().map_err(|e| e.to_string())?;
        let mut line = String::new();
        if io::stdin()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?
            == 0
        {
            break;
        }
        match line.trim() {
            ":quit" => break,
            ":reset" => {
                prelude.clear();
                block.clear();
                multiline = false;
                keep = false;
                continue;
            }
            ":begin" | ":keep" if !multiline => {
                keep = line.trim() == ":keep";
                multiline = true;
                continue;
            }
            ":end" if multiline => multiline = false,
            _ => {
                block.push_str(&line);
                if multiline {
                    continue;
                }
            }
        }
        let source = format!("{prelude}{block}\n");
        block.clear();
        std::fs::write(&file, &source).map_err(|e| e.to_string())?;
        match build_native(&file, &BuildOptions::default()) {
            Ok(_) if keep => prelude = source,
            Ok(exe) => {
                let status = Command::new(exe).status().map_err(|e| e.to_string())?;
                if !status.success() {
                    eprintln!("Program ended with {status}");
                }
            }
            Err(error) => eprintln!("{error}"),
        }
        keep = false;
    }
    Ok(())
}
