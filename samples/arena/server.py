# Работает только на сервере: forge-player samples/arena --server --scene server.scene.json
class Server(Script):
    port = 7790
    public = False

    def start(self):
        forge.host_game(self.port, "player.prefab.json", public=self.public, speed=8)
        print("сервер открыт")

    def joined(self, p): print("вошёл", p.name)
    def left(self, p): print("вышел", p.id)
