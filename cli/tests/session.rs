use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn interactive_prelude_and_reset() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rlang"))
        .arg("repl")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b":keep\nx = 6\n:end\nsay x * 7\n:reset\nsay x\n:quit\n")
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("42"));
    assert!(String::from_utf8_lossy(&result.stderr).contains("session.rl:"));
}

#[test]
fn package_import_and_missing_module() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let reg = dir.path().join("reg");
    let lib = dir.path().join("geometry");
    let app = dir.path().join("app");
    rlang_pkg::init_project(&lib, "geometry").unwrap();
    fs::write(
        lib.join("main.rl"),
        "make twice(x: integer) -> integer:\n    return x + x\n",
    )
    .unwrap();
    rlang_pkg::publish_local(&lib, &reg).unwrap();
    rlang_pkg::init_project(&app, "app").unwrap();
    let main = app.join("main.rl");
    fs::write(&main, "from geometry import twice\nsay twice(21)\n").unwrap();
    let check = rlang_driver::load_and_check(&main).unwrap();
    assert!(check.diagnostics.render_all().contains("E4002"));
    rlang_pkg::add_dependency(&app, "geometry", None, &reg).unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_rlang"))
        .current_dir(&app)
        .arg("run")
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "42");
}

#[test]
fn failing_statement_is_preserved_through_calls() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("main.rl"),
        "make fail(n: integer) -> integer:\n    return 10 / n\nsay fail(0)\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rlang"))
        .current_dir(root.path())
        .arg("run")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(diagnostic.contains("line 2, column 5"), "{diagnostic}");
}

#[test]
fn interpolating_borrowed_text_keeps_it_alive() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(
        root.path().join("main.rl"),
        "word = \"hello\"\nrepeat 100:\n    say \"{word} {42}\"\nsay word\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rlang"))
        .current_dir(root.path())
        .arg("run")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout)
            .unwrap()
            .replace("\r\n", "\n"),
        "hello 42\n".repeat(100) + "hello\n"
    );
}
