try:
    value = integer("hello")
    say value
catch error:
    say "Expected an integer"
finally:
    say "Finished"
