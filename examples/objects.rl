class Rectangle:
    width: integer
    height: integer

    make init(w: integer, h: integer):
        self.width = w
        self.height = h

    make area() -> integer:
        return self.width * self.height

box = Rectangle(6, 7)
say box.area()
