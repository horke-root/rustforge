class Client(Script):
    address = "127.0.0.1:7790"
    name = "Ким"
    look = 0.12

    def start(self):
        self.yaw = self.pitch = 0
        forge.join_game(self.address, "player.prefab.json", self.name, speed=8)

    def refused(self, why): entity("Табло").set("ui", text=f"Не пустили: {why}")
    def lost(self): entity("Табло").set("ui", text="Связь потеряна")

    def shot(self, s):
        beam = forge.spawn({
            "mesh": {"size": [0.03, 0.03, s.start.distance(s.end)], "shadows": False},
            "material": {"color": "#FFE08A", "emissive": "#FFC040", "glow": 3},
        }, (s.start + s.end) / 2)
        beam.look_at(s.end)
        beam.destroy(0.06)

    def update(self):
        m = forge.mouse()
        self.yaw -= m.dx * self.look
        self.pitch = max(-85, min(85, self.pitch - m.dy * self.look))
        move = vec(forge.axis("left", "right"), int(forge.key("jump")), forge.axis("forward", "back"))
        forge.net_input(move, self.yaw, self.pitch, forge.key("fire"))
        me = forge.net_me()
        if me:
            if me.entity: me.entity.show(False)
            self.pos = me.pos + vec(0, 1.6, 0)
            self.rot = vec(self.pitch, self.yaw, 0)
            entity("Табло").set("ui", text=f"Жизнь {me.hp}   Счёт {me.score}   Поправок {me.fixes}")
