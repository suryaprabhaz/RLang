//! Exercise the CLI, host linker and bundled runtime together.
//! Build the workspace first so the static runtime is alongside the CLI.
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn invoke(dir: &Path, command: &str, source: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rlang"))
        .current_dir(dir)
        .arg(command)
        .arg(source)
        .output()
        .expect("launch rlang")
}

#[test]
fn native_examples() {
    let cases = [
        ("hello", "Hello, World!"),
        ("calculator", "21\n13\n68\n4"),
        ("fibonacci", "55"),
        ("factorial", "1\n720"),
        ("sorting", "1\n1\n2\n3\n5"),
        ("functions", "Hello, RLang!\nWelcome, Sam!"),
        ("loops", "15\n15"),
        ("collections", "11"),
        ("file_handling", "Notes from RLang"),
        ("objects", "42"),
        ("errors", "Expected an integer\nFinished"),
    ];
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples");
    for (name, expected) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let result = invoke(tmp.path(), "run", &examples.join(format!("{name}.rl")));
        assert!(result.status.success(), "{name}: {result:?}");
        let output = String::from_utf8(result.stdout)
            .unwrap()
            .replace("\r\n", "\n");
        assert_eq!(output.trim_end(), expected, "{name}");
        assert!(!tmp.path().join("rlang-example.txt").exists());
    }
}

#[test]
fn invalid_programs_have_locations_and_fail() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("broken.rl");
    for (program, expected) in [
        ("say missing\n", "missing"),
        ("say 1 +\n", "Syntax"),
        ("constant limit = 2\nlimit = 4\n", "limit"),
    ] {
        fs::write(&file, program).unwrap();
        let result = invoke(tmp.path(), "check", &file);
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        let message = String::from_utf8(result.stderr).unwrap();
        assert!(
            message.contains("broken.rl:") && message.contains(expected),
            "{message}"
        );
    }
}

#[test]
fn release_executable_uses_local_module_without_source_at_runtime() {
    let tmp = tempfile::tempdir().unwrap();
    let module = tmp.path().join("geometry.rl");
    let main = tmp.path().join("main.rl");
    let exe = tmp
        .path()
        .join(format!("area{}", std::env::consts::EXE_SUFFIX));
    fs::write(
        &module,
        "make square(side: integer) -> integer:\n    return side * side\n",
    )
    .unwrap();
    fs::write(&main, "from geometry import square\nsay square(9)\n").unwrap();

    let built = Command::new(env!("CARGO_BIN_EXE_rlang"))
        .current_dir(tmp.path())
        .args(["build", "main.rl", "--release", "-o"])
        .arg(&exe)
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    fs::remove_file(module).unwrap();
    fs::remove_file(main).unwrap();
    let run = Command::new(exe).current_dir(tmp.path()).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(String::from_utf8(run.stdout).unwrap().trim(), "81");
}

#[test]
fn batch_check_reports_each_failure_and_respects_quiet() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("first.rl"), "say missing\n").unwrap();
    fs::write(dir.join("second.rl"), "say 1 +\n").unwrap();
    fs::write(dir.join("valid.rl"), "say 7\n").unwrap();
    let check = |files: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_rlang"))
            .current_dir(dir)
            .args(["check", "--quiet"])
            .args(files)
            .output()
            .unwrap()
    };
    let mixed = check(&["first.rl", "valid.rl", "second.rl"]);
    let errors = String::from_utf8_lossy(&mixed.stderr);
    assert_eq!(mixed.status.code(), Some(1));
    assert!(errors.contains("first.rl") && errors.contains("second.rl"), "{errors}");
    assert!(errors.contains("2 of 3 entries"), "{errors}");
    let good = check(&["valid.rl"]);
    assert!(good.status.success());
    assert!(good.stdout.is_empty());
}
