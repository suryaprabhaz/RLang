# Bubble sort shortens the unsorted prefix after each pass.
values = [5, 1, 3, 1, 2]
end = len(values) - 1
while end > 0:
    i = 0
    while i < end:
        if values[i] > values[i + 1]:
            saved = values[i]
            values[i] = values[i + 1]
            values[i + 1] = saved
        i += 1
    end -= 1

for value in values:
    say value
