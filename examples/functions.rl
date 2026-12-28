make greet(name: text, greeting: text = "Hello") -> text:
    return "{greeting}, {name}!"

say greet("RLang")
say greet(greeting: "Welcome", name: "Sam")
