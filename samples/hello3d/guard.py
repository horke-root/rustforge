# Ходит по точкам и обходит стену сам.
class Guard(Script):
    points = [vec(-6, 0, -3), vec(5, 0, -9), vec(8, 0, 5)]
    wait = 1

    def start(self):
        self.i = 0
        self.pause = 1

    def arrived(self): self.pause = self.wait

    def update(self, dt):
        if self.pause is None: return
        self.pause -= dt
        if self.pause <= 0:
            self.pause = None
            self.i = (self.i + 1) % len(self.points)
            self.go(self.points[self.i])
