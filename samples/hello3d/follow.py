# Камера идёт за игроком. E бросает ящик.
class Follow(Script):
    who = "Игрок"
    back = vec(0, 3.4, 7.5)
    soft = 5

    def update(self, dt):
        p = entity(self.who)
        if not p: return
        self.pos = self.pos.lerp(p.pos + self.back, min(1, dt * self.soft))
        if forge.pressed("E"):
            box = forge.spawn("box.prefab.json", p.pos + vec(0, 1.5, -1.5))
            box.push(vec(0, 12, -22))
            box.destroy(12)
