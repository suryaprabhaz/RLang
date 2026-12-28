make factorial(n: integer) -> integer:
    result = 1
    while n > 1:
        result *= n
        n -= 1
    return result

say factorial(0)
say factorial(6)
