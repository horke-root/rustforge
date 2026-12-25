class Camera(Script):
    who = "Герой"

    def update(self, dt):
        p = entity(self.who)
        if p: self.pos = self.pos.lerp(vec(p.pos.x + 2, max(2, p.pos.y), 0), min(1, dt * 6))
