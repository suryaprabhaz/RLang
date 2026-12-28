//! Build the workspace first to put the static runtime beside the CLI.
use std::{fs, process::Command};

fn run(source: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("test.rl"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rlang"))
        .current_dir(dir.path())
        .args(["run", "test.rl"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout)
            .unwrap()
            .replace("\r\n", "\n")
            .trim_end(),
        expected
    );
}

#[test]
fn captures_bindings_at_creation_and_respects_parameter_shadowing() {
    run(
        r#"offset = 7
scale = 5
f = fn(n: integer) => n * scale + offset
offset = 100
say f(7)
say f(2)
prefix = "Hello"
g = fn(name: text) => "{prefix}, {name}"
say g("RLang")
z = 100
factory = fn(z: integer) => fn(n: integer) => z + n + offset
h = factory(1)
say h(5)
say f(1) + h(2)
"#,
        "42\n17\nHello, RLang\n106\n115",
    );
}

#[test]
fn named_functions_adapt_to_boxed_arguments_and_results() {
    run(
        "make double(n: integer) -> integer:\n    return n * 2\nf = double\nsay f(21)\n",
        "42",
    );
}

#[test]
fn errors_cross_calls_and_cleanup_but_logical_operators_short_circuit() {
    run(
        r#"make fail() -> integer:
    x = 5 / 0
    say "unreachable"
    return x
try:
    try:
        say fail()
    finally:
        say "cleanup"
catch error:
    say error.message
say false and fail() == 1
say true or fail() == 1
"#,
        "cleanup\nDivision by zero.\nfalse\ntrue",
    );
}

#[test]
fn cleanup_runs_on_early_transfers() {
    run(
        r#"make early() -> integer:
    try:
        return 7
    finally:
        say "returning"
say early()
i = 0
while i < 3:
    try:
        i += 1
        if i == 1:
            continue
        break
    finally:
        say i
try:
    try:
        throw "original"
    catch first:
        throw "replacement"
    finally:
        say "rethrow"
catch second:
    say second.message
"#,
        "returning\n7\n1\n2\nrethrow\nreplacement",
    );
}

#[test]
fn inherited_init_and_super_dispatch() {
    run(
        r#"class Base:
    value: integer
    make init(n: integer):
        self.value = n
    make get() -> integer:
        return self.value

class Child extends Base:
    other: integer
    override make get() -> integer:
        return super.get() + 1

c = Child(41)
say c.get()
"#,
        "42",
    );
}
