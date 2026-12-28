make calculate(a: integer, op: text, b: integer) -> integer:
    if op == "+":
        return a + b
    if op == "-":
        return a - b
    if op == "*":
        return a * b
    if op == "/" and b != 0:
        return a / b
    throw "Invalid calculation"

say calculate(17, "+", 4)
say calculate(17, "-", 4)
say calculate(17, "*", 4)
say calculate(17, "/", 4)
