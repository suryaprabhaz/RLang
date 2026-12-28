# Seven days with RLang

Start in the repository root with stable Rust and a native linker installed. Build the compiler and static runtime together.

```sh
cargo build --workspace --locked
cargo run -p rlang -- check examples/hello.rl
cargo run -p rlang -- run examples/hello.rl
```

The first RLang command checks the program without running it. The second creates and runs a native executable. For the remaining days, substitute the linked example's path for `examples/hello.rl`. Make a copy before trying an exercise so the example tests retain their expected output.

## Day 1 · Print a greeting

Open [hello.rl](../examples/hello.rl). The entire program is one statement.

```rlang
say "Hello, World!"
```

Change the greeting. Leave the closing quote off once and run `check`. Find the file, line and column in the diagnostic, fix the text and run it again.

## Day 2 · Calculate with integers

[calculator.rl](../examples/calculator.rl) calls one function four times with different operators. Watch how a matching `if` branch returns immediately. The four answers are 21, 13, 68 and 4. Integer division drops the fractional part. Try replacing 17 with 20. Which results change?

## Day 3 · Use parameters and recursion

[functions.rl](../examples/functions.rl) prints `Hello, RLang!` and `Welcome, Sam!`. Compare the default greeting with the named arguments in the second call. Names inside braces are evaluated before printing.

[fibonacci.rl](../examples/fibonacci.rl) calculates `fib(10)` as 55. Trace `fib(4)` on paper. Mark the calls where the condition `n < 2` ends recursion. Keep inputs small because this version repeats work.

## Day 4 · Choose a loop

[loops.rl](../examples/loops.rl) uses `for` to add three prices, then `repeat` to print 15 twice. [factorial.rl](../examples/factorial.rl) uses `while` to reduce its input until it reaches 1. It prints 1 and 720. Explain why an initial value of 0 skips the loop, then try 5.

## Day 5 · Organize and sort data

[collections.rl](../examples/collections.rl) looks up prices by fruit name. Two apples and a pear cost 11. Add a pear to the basket and predict the new total before running.

[sorting.rl](../examples/sorting.rl) uses zero-based list positions. Each pass swaps neighboring values until the largest remaining value reaches the end of the unsorted region. The output is 1, 1, 2, 3, 5 on separate lines. Test an already sorted list and a single-element list.

## Day 6 · Work with files and errors

[file_handling.rl](../examples/file_handling.rl) writes, appends, reads and removes `rlang-example.txt` in the working directory. Use a disposable directory with no file of that name. Expect `Notes from RLang`. The example skips writing if the path already exists.

[errors.rl](../examples/errors.rl) tries to turn `"hello"` into an integer. The handler prints `Expected an integer`, then the final block prints `Finished`. Replace the input with `"42"` and trace the successful path.

## Day 7 · Build an object and ship a program

[objects.rl](../examples/objects.rl) stores a rectangle's dimensions in `self.width` and `self.height`. Its `area()` method returns 42. Add a method that calculates the perimeter and call it on the same rectangle. The expected perimeter is 26.

Build an optimized native executable, then run the CLI integration tests on the original examples.

```sh
cargo run -p rlang -- build examples/objects.rl --release
cargo test -p rlang --test programs
```

Run the executable at the path printed by the build command. To explore further, see the [syntax guide](SYNTAX.md) and [library reference](STDLIB.md).
