# Скорость берётся из таблицы «Враги»: её правят в редакторе, а не в коде.
class Enemy(Script):
    kind = "slime"
    range = 2

    def start(self):
        self.home = self.pos
        self.side = 1
        self.speed = forge.data("enemies", self.kind).speed

    def update(self, dt):
        self.pos += vec(self.side * self.speed * dt, 0, 0)
        if abs(self.pos.x - self.home.x) > self.range: self.side = -self.side
