import file

path = "rlang-example.txt"
if file.exists(path):
    say "File already exists"
else:
    file.write(path, "Notes")
    file.append(path, " from RLang")
    say file.read(path)
    file.delete(path)
