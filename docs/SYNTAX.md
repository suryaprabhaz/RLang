# RLang syntax guide

This guide focuses on constructs exercised by the native [example tests](../cli/tests/programs.rs). The [formal grammar](GRAMMAR.md) also describes proposed syntax. See [implementation status](IMPLEMENTATION_STATUS.md) before relying on advanced features.

## Source and values

Save UTF-8 text in a file ending in `.rl`. Use a newline after each statement, a colon before a block and four spaces per indentation level. Return to the previous indentation to close a block. A line beginning with `#` can explain the code.

| Form | Meaning |
| --- | --- |
| `total = 0` | Introduce a variable with inferred type |
| `total: integer = 0` | Give an explicit type |
| `constant limit = 4` | Reject later reassignment |
| `total += price` | Add and store the result |
| `say total` | Print a value followed by a newline |
| `name = ask "Name? "` | Read a line as text |
| `say "Hello, {name}!"` | Interpolate an expression inside a double-quoted string |

Common types include signed 64-bit `integer`, floating-point `decimal`, `boolean` (`true`, `false`) and UTF-8 `text`. A `char` literal uses single quotes. Use `integer(value)`, `decimal(value)` or `text(value)` for explicit conversion. Type annotations use a colon after a name. Function results use an arrow.

## Expressions and branching

Parentheses group expressions. Multiplication, division and remainder (`*`, `/`, `%`) bind more tightly than addition and subtraction. Integer division truncates toward zero. Comparisons include `==`, `!=`, `<`, `<=`, `>` and `>=`. Use `=` to assign and `==` to compare. Combine boolean expressions with `not`, `and` and `or`.

```rlang
score = 82
if score >= 90:
    say "Excellent"
elif score >= 60:
    say "Pass"
else:
    say "Try again"
```

## Collections and loops

A list uses square brackets. A map uses braces around key-value pairs. Use a zero-based index for a list and a key for a map. The following program prints 11.

```rlang
prices = {"apple": 3, "pear": 5}
basket = ["apple", "pear", "apple"]
total = 0
for fruit in basket:
    total += prices[fruit]
say total
```

Use `repeat 2:` for a fixed count and `while n > 1:` for a condition checked before each iteration. Inside a loop, `break` exits and `continue` skips to the next iteration. See [sorting](../examples/sorting.rl) for indexed assignment.

## Functions and classes

```rlang
make greet(name: text, greeting: text = "Hello") -> text:
    return "{greeting}, {name}!"

say greet("RLang")
say greet(greeting: "Welcome", name: "Sam")
```

Positional arguments follow parameter order. Named arguments use `name: value`. A default fills an omitted argument. Functions can [call themselves](../examples/fibonacci.rl).

Declare fields and methods one level inside `class Rectangle:`. The `init` method receives construction arguments. Refer to fields through `self` inside methods. Instantiate with `box = Rectangle(6, 7)` and call a method with `box.area()`. See the [complete class](../examples/objects.rl).

## Imports and failures

Use `import file` to call `file.read(path)`. To reuse a local function, place its definition in a sibling file such as `geometry.rl` and write `from geometry import square`. The driver merges local source files for compilation. Use distinct declaration names across modules.

```rlang
try:
    value = integer("hello")
    say value
catch error:
    say "Expected an integer"
finally:
    say "Finished"
```

Use `throw "Invalid calculation"` to signal an error. The example catches a conversion failure. Syntax and type errors happen before execution and cannot be caught by the program.
