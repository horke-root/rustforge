class Player(Script):
    speed = 6
    jump = 10.5
    coins = 0

    def start(self):
        self.home = self.pos
        self.air = 0

    def update(self, dt):
        floor = forge.ray(self.pos + vec(0, -0.2, 0), vec(0, -1, 0), 0.36, True)
        # Прыжок ещё возможен сразу после края: так удобнее играть.
        self.air = 0 if floor else self.air + dt
        y = self.vel.y
        if forge.pressed("jump") and self.air < 0.12:
            y = self.jump
            self.air = 1
        self.vel = vec(forge.axis("left", "right") * self.speed, y, 0)
        if self.pos.y < -8: self.die()

    def die(self):
        self.pos = self.home
        self.vel = vec()

    def touch(self, who):
        tag = who.get("tag")
        if not tag: return
        if tag.tags == "coin":
            self.coins += 1
            who.destroy()
            best = max(self.coins, forge.load("best") or 0)
            forge.save("best", best)
            entity("Счёт").set("ui", text=f"Монет: {self.coins}  Рекорд: {best}")
        elif tag.tags == "enemy":
            if self.vel.y < -1:
                who.destroy()
                self.vel = vec(self.vel.x, 7, 0)
            else: self.die()
        elif tag.tags == "win":
            entity("Счёт").set("ui", text=f"Победа! Монет: {self.coins}")
