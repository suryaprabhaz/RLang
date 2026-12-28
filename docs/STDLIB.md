# Standard library reference

Built-ins are available without an import. For a module, write `import math` on its own line and call functions by their qualified name.

```rlang
import math
import text

say math.sqrt(81)
say text.join(text.split("ab/cd", "/"), "-")
```

This prints `9.0` and `ab-cd`. The examples and smoke checks below used a Linux host. **Declared** means the compiler recognizes a signature. It does not guarantee working native code for every argument type or platform.

## Verified paths

- The [native example suite](../cli/tests/programs.rs) covers list length with `len`, conversion failure with `integer`, and the `file.exists`, `write`, `append`, `read` and `delete` operations. It runs programs in temporary directories.
- Additional one-off native checks exercised `decimal("1.25")`, `boolean(2)`, `type_of(12)`, `len(range(1, 6, 2))` and a passing `assert`. They returned 1.25, true, the text `integer`, 3 and no output respectively.
- Module smoke checks covered `math.sqrt`, `math.round`, `math.pow`, `text.upper`, `text.length`, `text.split`, `text.join`, `list.push`, `list.len`, `list.pop`, `map.has`, `path.extension`, `json.encode` and `json.decode` with an integer, `time.now_sec`, `crypto.hex_encode`, `system.os`, `core.version` and passing calls to `test.assert_eq` and `test.assert_true`.

## Declared built-ins

| Function | Result and behavior |
| --- | --- |
| `integer(value)`, `decimal(value)` | Numeric conversion. Invalid numeric text can raise a runtime error. |
| `text(value)`, `boolean(value)` | Convert to text or a truth value. |
| `len(collection)` | Integer size. Use a list, map, set or text. |
| `range(start, end, step)` | Materialized integer list excluding the end. The default step is 1. Use a negative step to count down. |
| `type_of(value)` | Text describing the compiler's inferred type. |
| `assert(condition, message)` | Signal failure on false. The message is optional. |
| `panic(message)` | Raise an error using a text message. |
| `chr(code)`, `ord(character)` | Convert an integer Unicode scalar code to a character and back. |

## Declared modules

### Numbers, text and data

| Module | Calls | Result |
| --- | --- | --- |
| `math` | `abs(x)`, `sqrt(x)`, `pow(base, exp)`, `sin(x)`, `cos(x)`, `tan(x)`, `min(a,b)`, `max(a,b)`, `pi()` | Decimal. Trigonometric input is in radians. |
| `math` | `floor(x)`, `ceil(x)`, `round(x)` | Integer |
| `text` | `upper(s)`, `lower(s)`, `trim(s)`, `replace(s, from, to)` | Transformed text |
| `text` | `split(s, sep)`, `join(items, sep)` | List of text and combined text respectively |
| `text` | `contains(s, sub)`, `starts_with(s, prefix)`, `ends_with(s, suffix)` | Boolean |
| `text` | `length(s)` | Number of Unicode scalar values |
| `list` | `push(items, value)`, `pop(items)`, `len(items)` | Append in place, remove and return the last item, or count items |
| `map` | `has(m, key)`, `keys(m)`, `remove(m, key)` | Boolean membership, list of keys, boolean removal result |
| `set` | `add(s, value)`, `has(s, value)`, `len(s)` | Boolean insertion result, boolean membership, integer size |
| `json` | `encode(value)`, `decode(raw)` | JSON text or a dynamically typed value |
| `random` | `int(min, max)`, `float()` | Inclusive integer interval or decimal between 0 and 1. Unsuitable for secrets. |
| `crypto` | `sha256(data)`, `hex_encode(data)` | Hex digest or hex encoding of UTF-8 bytes |

### Files and storage

Relative paths use the program's working directory. **Only pass trusted paths to file operations.** Writing replaces existing content. The deletion API can remove an entire directory tree.

| Module | Calls | Behavior |
| --- | --- | --- |
| `file` | `read(path)`, `write(path, content)`, `append(path, content)` | Read UTF-8 text. Write or append text and return a boolean. |
| `file` | `exists(path)`, `delete(path)`, `list_dir(path)` | Check existence, remove a path, or return a list of entry names |
| `path` | `join(a,b)`, `basename(p)`, `dirname(p)`, `extension(p)` | Platform-specific path operations returning text. The extension omits the leading dot. |
| `database` | `open(path)`, `set(db,key,val)`, `get(db,key)`, `close(db)` | A JSON-backed text key-value map with an integer handle. Missing keys return empty text. Do not assume transactional writes or durability. |

### Host services and tests

Native code runs with the current user's permissions. Pass explicit argument lists to process functions and a text message to `test.assert_true`.

| Module | Calls | Behavior |
| --- | --- | --- |
| `core` | `version()` | Runtime version text |
| `time` | `now_ms()`, `now_sec()`, `sleep_ms(ms)` | Unix timestamps as integers, or a blocking wait |
| `system` | `os()`, `arch()`, `args()`, `env(key)`, `set_env(key,val)`, `exit(code)` | Host information, argument list, process environment or immediate termination |
| `process` | `run(cmd,args)`, `capture(cmd,args)` | Start an executable with a list of text arguments. Return exit status or captured standard output. |
| `network` | `tcp_connect(addr)`, `tcp_send(handle,data)`, `tcp_recv(handle)`, `tcp_close(handle)` | Blocking TCP with integer handles. Each receive reads at most 4096 bytes as text. |
| `web` | `get(url)`, `post(url,body)`, `serve_once(addr,body)` | Basic plain HTTP client and single-request server. No TLS support. |
| `thread` | `current_id()`, `sleep_ms(ms)` | Integer thread identifier and blocking sleep |
| `async` | `yield_now()` | Runtime thread yield. Module access is experimental because `async` is also a keyword. |
| `test` | `assert_eq(actual,expected)`, `assert_true(cond,msg)` | Signal failed checks. Equality uses rendered values, so compare types separately if they matter. |

The [semantic analyzer](../compiler/semantic/src/lib.rs) declares these signatures. See [lowering](../compiler/ir/src/lower.rs) and the [native runtime](../runtime/src/stdlib.rs) for argument conversion and implementation details.
