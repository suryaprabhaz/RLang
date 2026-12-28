prices = {"apple": 3, "pear": 5}
basket = ["apple", "pear", "apple"]
total = 0
for fruit in basket:
    total += prices[fruit]
say total
