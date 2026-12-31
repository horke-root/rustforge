# RustForgeEngine guide

RustForgeEngine is an open-source engine for games with a deep economy and a dedicated server. The core is Rust on top of Bevy, the license is MIT. This guide goes from the first launch to writing your own modules.

The editor follows the system language. To change it, open `View → Язык / Language` or start with `--lang en`. Function, component and command names are English everywhere.

## Directions of the engine

- **Developed economies.** MMO, trading, factories, strategy, survival. Money and items are accounted for by reason, balance is measured and simulated inside the editor.
- **Server-side operation.** The server is a separate program with its own authority. The editor attaches to it, shows the live world and changes it.
- **Everything is data with a menu.** Scenes, ships, prices, shaders and texts are plain files. The same change can be made with the mouse, an editor script or a language model, and Ctrl+Z undoes any of them.

Regular 2D and 3D games work too. Economy, network, AI and other parts can be switched off.

## Installation

1. Install [Rust](https://rustup.rs). Tested with 1.100. The first build needs several gigabytes of disk.
2. For C# scripts install .NET 10 and build the bridge once: `dotnet build csharp -c Release -o target/csharp`.
3. On Linux: `sudo apt install libasound2-dev libudev-dev libwayland-dev libxkbcommon-dev`.
4. Build and open a sample:

```
cargo run --release -p forge_editor -- samples/hello3d
```

The build produces two programs in `target/release`: `forge` (editor and command line) and `forge-player` (runs a finished game). To keep build files elsewhere set `CARGO_TARGET_DIR`.

### Command line

| Command | What it does |
| --- | --- |
| `forge [folder]` | Open the editor |
| `forge new folder --template 3d` | New project: `empty`, `3d`, `2d`, `net`, `csharp` |
| `forge check [folder]` | Check data: broken references, ranges, repeated ids |
| `forge simulate [folder] --scene file --seconds 10` | Play a scene without a window |
| `forge run folder "launch name" players=3` | Start a launch from the project without the editor: a server and several clients. Ends when all programs of the last step close, or on Ctrl+C |
| `forge export folder out --for windows,linux,web,android` | Finished game. Also `--server`, `--zip`, `--strict`, `--rebuild`, `--debug`, `--run` |
| `forge platforms` | Target systems and what is missing to build for them |
| `forge serve folder` | Preview a web build |
| `forge add name git_url [version]`, `forge install` | Packages |
| `forge mcp [folder]` | MCP server for a language model |
| `forge [folder] --menu build` | Only the build window, next to an open editor |
| `forge show [folder]` | Show the already open editor, never start a new one |
| `forge api` | Rebuild the reference from code |

## First game

```
forge new mygame --template empty
forge mygame
```

1. In Scene hierarchy press Create and add a floor and a box. The box needs `mesh`, `body` and `collider`, the floor `mesh` and `collider`.
2. Create `spin.py` in Files:

```python
class Spin(Script):
    speed = 90                      # shown in Properties

    def update(self, dt):
        self.turn(vec(0, self.speed * dt, 0))

    def touch(self, who):
        print("touched by", who.name)
```

3. Add a `script` component to the box and pick the file.
4. Press ▶ or F5. Change the file while the game runs: the new code is picked up and field values are kept.
5. Stop. The scene returns to what it was before the launch.

## Editor

![The editor playing a sample](../img/play.png)

Laid out like Unity: hierarchy on the left, scene and game in the centre, properties on the right, files and log below. Tabs can be dragged, and the arrangement is remembered. Ready layouts exist for scene work, data, debugging and server.

| Keys | Action |
| --- | --- |
| Ctrl+K | Find anything: a record, field, file, entity, command |
| Ctrl+S, Ctrl+Z, Ctrl+Y | Save, undo, redo. One history for all files |
| W, E, R, G, F | Move, rotate, scale, grid, focus on selection |
| Ctrl+D, Delete | Duplicate, delete |
| Ctrl+Shift+F | Search window |
| F5, F6, F10 | Play, pause, single frame |
| F1 | Help with every key |

**Search** takes plain words or a condition: `hp>500`, `price<=20`. It covers names, numbers, texts and code.

**Problems** collects errors: a missing item, a number out of range. A click leads to the place.

### Game data

![Records of a table shown as a map](../img/world-map.png)

Game data shows every table described in the project file as a table, cards, a form or a map with links. Above a numeric column there is an action for all visible rows at once: multiply, add, change by percent, set. A reference to another table is chosen from a list, and renaming a record fixes every reference.

### Shader graph

![Shader built from blocks](../img/shader-graph.png)

Create `name.shader.json` and connect blocks. The sphere shows the result, and the scene changes at once. "Setting" blocks expose a value in the object's properties, so one shader can look different on each object. See `samples/shader`.

### Your own windows

A file `editor/name.py` in the project becomes an editor window:

```python
title = "Price raise"
tables = ["items"]
much = 10

def draw():
    global much
    much = ui.slider("Add", much, 1, 100)
    if ui.button("Raise prices"):
        # All together: one undo step.
        ed.edit(f"Prices up by {much}", [{"table": "items", "id": r.id, "key": "price", "value": r.value.price + much} for r in ed.rows("items")])
```

`menu = "build"` also shows the plugin inside the "Build the game" window, first in the list, so a project can build its game in its own way. `forge folder --menu build` opens only this window and the run output. It works next to an open editor.

Besides `draw` a plugin may have `preview(table, id)` to show a record in 3D and `actions` that a language model may call too. A plugin sees only the project, not the disk or the network.

## Project format

A project is a folder with `forge.project.json`. Everything is text, so Git shows readable differences.

```
forge.project.json    description
forge.lock.json       exact package versions, keep in Git
*.scene.json          scenes           *.prefab.json   prefabs
*.py, *.cs            scripts          *.graph.json    visual scripts
*.wesl, *.wgsl        shaders          editor/*.py     editor windows
.forge/  packages/    working files, keep out of Git
```

```json
{
  "format": "forge.project/1",
  "name": "My game",
  "main": "main.scene.json",
  "modules": { "physics2d": false },
  "settings": { "graphics": { "quality": "auto", "api": "auto" }, "input": { "jump": ["Space", "PadSouth"] } },
  "data": [ {
    "id": "items", "file": "data/items.json", "title": "Items", "view": "table",
    "fields": [
      { "key": "name", "type": "text", "title": "Name" },
      { "key": "price", "type": "int", "min": 0, "unit": "cr" }
    ]
  } ],
  "run": [ { "name": "Server and player", "steps": [
    { "name": "Server", "cmd": "server.exe", "ready": "ready" },
    { "name": "Player", "cmd": "client.exe", "embed": "My game" }
  ] } ]
}
```

- `data`: tables for which the editor builds menus. The files may belong to a game on any engine.
- `run`: ways to launch. The next step waits for the `ready` text in the previous one's output. `embed` is a part of the window title to show inside the editor (Windows only). `copies` starts several copies of the program at once, up to 16: in the arguments `${n}` is the number of the copy and `${copies}` is how many there are; the next step waits for all of them. This is how one server gets several clients. `leash` means the program treats closed input as "save and quit": on stop the engine waits for it up to 15 seconds. `vars` of a launch holds default values for your own `${name}`; a plugin (`ed.run`) or an AI (`run` with `vars`) can pass others.
- `required`: a record without this field is an error.
- `live`: servers the editor watches. Keys are never stored here.
- An unknown field in the description is an error, so a typo does not pass silently.

`run` commands execute with your rights when you press the button. Read them before running someone else's project.

A scene is a list of entities with components. Only values that differ from the defaults are written:

```json
{ "format": "forge.scene/1", "entities": [
  { "id": "box", "name": "Box", "parent": "room",
    "components": { "transform": { "position": [0, 1, 0] }, "mesh": { "shape": "box" }, "body": {} } }
] }
```

`"prefab": "enemy.prefab.json"` inserts a prefab, and `components` next to it override its fields.

## Economy

![A trade tax sweep in the economy window](../img/economy.png)

### Accounting

Your game tells the engine about every appearance and disappearance of money and items, and why.

```python
class Shop(Script):
    def sell(self, d):
        price = forge.knob("ore.price", 10, 1, 100)
        forge.deal(d.who, "ore", -d.n, d.n * price, "sale")
    def update(self, dt):
        forge.active("Ann", "trading", dt)
        forge.gauge("money.each", "Per player", "Money", self.gold)
```

| Function | Meaning |
| --- | --- |
| `flow(what, reason, amount, player?)` | Money or an item appeared (above zero) or disappeared (below zero) |
| `deal(player, item, count, sum, reason, with_player?)` | Bought (count above zero) or sold (below) for this sum |
| `improve(player, item, sum, reason)` | Money put into an item already owned, such as a repair. Joins its cost |
| `active(player, activity, seconds)` | Time spent doing something |
| `gauge(id, title, group, value)` | A measurement for the charts, once per game minute |
| `knob(name, default, min, max)` | A balance number that can be turned from the editor. Returns the current value |

Each reason has a role, set in the project:

```json
"settings": { "economy": {
  "money": "money", "scene": "economy.scene.json",
  "roles": { "sale": "sale", "purchase": "capital", "repair": "upkeep" },
  "rules": { "styles": [ { "id": "trader", "title": "Trader", "acts": [ "trading" ], "share": 0.5 } ] },
  "limits": { "inflation": 10, "low": 0.5, "high": 1.5 }
} }
```

| Role | Effect on net income |
| --- | --- |
| `earn`, `reward` | Plus |
| `sale` | Plus, minus the cost of the goods |
| `upkeep` | Minus |
| `capital` | Becomes the cost of the item |
| `convert` | Cost moves into the new item |
| `progress` | Not subtracted: this is development |
| `exchange` | Not income |

### How balance is judged

1. **The measure is net income per active minute.** Revenue minus cost of goods minus upkeep.
2. **Getting your investment back is not income.** The diary remembers what each item cost. If the cost is unknown, the revenue is shown on its own line.
3. **One number per player first, then the median.** A single cheater does not move it.
4. **Play style is decided by time, not by income.** Otherwise only lucky days would count as "trader".
5. **A corridor of 0.8 to 1.25** relative to the most popular style. With fewer than five players the report says there is not enough data.
6. **Small steps.** A suggested change is at most 1.25 times at once, and under 4% is left alone.

### The economy window

**Now on the server.** Conclusions in words, income by play style, charts, and where money comes from and goes.

**What if.** The server plays several hours in seconds. Compare your unsaved edits and up to six values of one number. The `≈` sign means the difference is smaller than random noise. You can also state the result you want, and the window suggests the value and a safe step towards it.

As an example, three game hours with 14 test players and four tax levels took 36 seconds on a Ryzen 5 5600.

**Why the server does the simulation.** Formulas copied into an editor drift away from the game. Here the forecast uses the same rules as the live world, and that world is not changed.

For a game on this engine `scene` names the scene to simulate, and your scripts put test players into it. Repeated runs and starting from a copy of the live world are up to the server: Dominion's C# server has both, the engine's own server does not yet. Check forecasts against real players.

## Live server

![Players on a live server](../img/server.png)

In `forge.project.json`:

```json
"live": [ { "name": "My server", "url": "http://127.0.0.1:7801/forge", "run": "Server", "content": "content" } ]
```

- `run`: the launch profile that starts this server. Pass `"env": { "FORGE_LIVE_KEY": "${liveKey}" }` in its step: the editor makes up a new key every time.
- `content`: the folder with tables the server understands. Unsaved edits from it can be sent to a simulation.

A remote server is added with the ➕ Server button. Its key is kept in `~/.forge/live.json` on your machine. Over a network only `https` is accepted; without TLS use an SSH tunnel.

The Server window has state, tables, balance numbers, actions and a log. A cell with ✏ is edited by double click. A dangerous action asks twice.

A server on this engine, `forge-player --server`, opens the entrance when `FORGE_LIVE_KEY` is set. The port comes from `FORGE_LIVE_PORT` or `settings.live.port`, normally 7801, on this computer only.

### Live server protocol

`forge.live/1`: `POST /forge` with `Authorization: Bearer key` and a JSON body up to 8 MB. The answer is `{"ok": …}` or `{"error": "text"}`. Requests with an `Origin` header are refused, so a web page cannot reach the server. Any language will do.

| `op` | Fields | Answer |
| --- | --- | --- |
| `hello` | | name, `tables`, `actions`, `knobs`, `economy`, `simulate` |
| `status` | | pairs of title and value |
| `rows` | `table`, `filter`, `limit` | `rows`, `total` |
| `set` | `table`, `id`, `key`, `value` | |
| `act` | `action`, `args` | text |
| `tune` | `key`, `value` | |
| `log` | `since` | lines `n`, `at`, `text` |
| `economy` | | `history`, `flows`, `notes`, `analytics` |
| `simulate` | `hours`, `from`, `seed`, `repeat`, `players`, `variants` | job number |
| `job`, `cancel` | `id` | `state`, `done`, `variants` |

A table column has `key`, `title`, `type`, `edit`, `min`, `max`, `help`, `ref`.

## Multiplayer

The server decides. The client sends only input, predicts its own movement by the same rules and corrects itself from snapshots. Hits are checked in the past the shooter actually saw.

```python
class Server(Script):
    port = 7790
    def start(self):
        forge.host_game(self.port, "player.prefab.json", public=False, speed=8)
    def joined(self, p): print("joined", p.name)
    def left(self, p): print("left", p.id)
```

Try it with `samples/arena`:

```
forge-player samples/arena --server --scene server.scene.json
forge-player samples/arena
```

The protocol is the engine's own UDP and has **no encryption**. Movement prediction knows only about static boxes. A browser cannot use it, since browsers give no access to UDP.

## Scripts

A script is a `script` component with a file. Files reload while the game runs.

| Language | When |
| --- | --- |
| Visual graph | Simple logic without code. Turns into Python |
| Python | Almost everything. Sandboxed, nothing to install, works on every platform |
| C# | Heavy calculations and big logic. Players need .NET 10. Full rights |
| C, C++, Rust, Zig | Ready libraries and top speed, through `sdk/forge.h`. Full rights |

### Python

A script is a class derived from `Script`. What the class lacks is looked up on its entity, so `self.pos += self.forward * dt` moves it.

- Read and write: `pos`, `rot`, `scale`, `vel`, `parent`. Read only: `name`, `forward`, `world_pos`, `children`, `alive`, `grounded`.
- Called by the engine: `start`, `update(dt)`, `touch(who)`, `arrived`, and any name sent with `forge.send(entity, "hit", power=3)`.
- Another entity is taken by name: `entity("Board").set("ui", text="Done")`.
- Shared code lives next to it: `from helper import double`.

This is the engine's own interpreter, not CPython. Classes, exceptions, generators, f-strings, `match`, slices, `math` and `random` work. There is no `async`, `eval`, files, network or pip packages. A call longer than 1.5 seconds or above 512 MB is stopped with an error, and the game goes on.

Click a line number in the code tab to set a breakpoint: the game freezes and the debugger shows the stack and variables.

### C#

```csharp
public class Spin : Behaviour
{
    public float Speed = 90;
    public override void Update(float dt) => Entity.Do("turn", new Vec(0, Speed * dt, 0));
    void Hit(int power) => Engine.Print($"{Entity.Name}: {power}");
}
```

One file, one class, no project file. Tested on Windows only.

### Background jobs

Long calculations go to other cores and do not hold the frame:

```python
class Market(Script):
    def start(self):
        forge.job_each("calc.py", "income", self.cities, answer="done")
    def done(self, d):
        if d.error: print(d.error)
        else: self.total = sum(d.result)
```

A job receives a copy of the data and has no access to the world, so there are no locks. Copying has a price: do sub-millisecond work in place. Jobs use a quarter of the cores, four at most. In a browser they run in the same thread.

## Graphics

![Ray-traced light: the shadow is coloured by the red wall](../img/raytracing.png)

Vulkan by default, DirectX 12 on request (`"api"` in `settings.graphics`). DirectX 12 builds shaders for the first 4 to 8 seconds of every launch and shows an empty picture meanwhile.

- PBR materials, dynamic shadows, reflections, bloom, fog, atmosphere, automatic LOD.
- **GPU-driven rendering** turns on by itself. A scene of 20,000 separate objects takes 6 ms per frame on an RTX 5050 at 1280×720.
- **Quality** levels up to `ultra`; `auto` picks one for the machine.
- **Ray tracing and global illumination**: build with `--features raytracing`, set `"raytracing": true` and quality `ultra`. The sun and glowing objects give light, lamps do not yet. Without DLSS there is visible grain.
- **Virtual geometry**: build with `--features virtual_geometry`, Vulkan only. It turns off ambient occlusion and screen reflections.

### Upscaling

```json
"graphics": { "upscale": "quality", "upscaler": "auto" }
```

| `upscale` | Scene is smaller than the screen, per side |
| --- | --- |
| `ultra` | 1.3 times |
| `quality` | 1.5 |
| `balanced` | 1.7 |
| `performance` | 2 |

FSR 1 is built in and works everywhere. DLSS needs NVIDIA's closed SDK: download it, accept its license yourself, set `DLSS_SDK` and `VULKAN_SDK`, and build with `--features dlss`. This path has never been run with the real SDK. XeSS is not connected. If the chosen one is missing, FSR is used and the log says why.

## Language models

### A model controls the engine: MCP

```json
{ "mcpServers": { "forge": { "command": "C:/path/forge.exe", "args": ["mcp", "C:/path/to/project"] } } }
```

If the editor has this project open, the model works right in it: you see its edits and can undo them with Ctrl+Z. If not, it works with files and simulation, without screenshots, and moves into the editor as soon as you open it. The usual order: `project`, `search` or `rows`, `edit`, `check`, `simulate`, `save`.

Working rules. The model receives them on connection, and the code enforces the important ones.

- **One editor.** A human opens it once. Starting `forge` again with the same project shows the open window and exits. `forge show folder` does only that.
- **The model opens no windows.** The game and the server run through `run` inside the editor. What already runs is not started twice, and the model cannot close the editor.
- **Read before editing.** If another agent, a human or a program changed the file after you read it, `edit` and `write` refuse: read it again and retry.
- **Undo and save only your own.** `undo`, `redo` and `save` leave the work of others alone. A human's Ctrl+Z undoes any last step. Only `play`, `run`, `build` and `simulate` save everything, because the game reads files from disk.
- **The game and the launches are shared.** Whoever started them runs them. Others are refused while the owner is connected and was active in the last five minutes. Use `force: true` only when a human asks.
- **Name the scene** in the `scene` field: someone else may have switched the open one.

Several agents can work at once, each with its own `forge mcp` and the same settings. Edits carry the agent's name in the history, the number of connected agents is shown next to "MCP" at the bottom, and the `agents` tool tells who is doing what. Without the editor they write files in turn, so no edit is lost.

The connection stays inside the machine and uses a random key, new at each launch. Paths outside the project are refused. Still, a model may write scripts and start launch profiles, so do not let it read untrusted text in a project. To switch it off: `"modules": { "mcp": false }`.

### A model inside the game

```json
"ai": { "models": { "main": { "url": "http://127.0.0.1:1234/v1", "model": "qwen", "keyEnv": "MY_KEY" } } }
```

Any OpenAI-compatible server works: LM Studio, llama.cpp, a cloud. The key itself is never stored in the project, only the name of an environment variable. Requests do not hold the frame.

The `mind` component is an autonomous agent with a goal and a list of allowed actions. The model answers by a strict schema, and the engine drops anything not allowed. **The model proposes, the rules of the game decide.**

## Export and platforms

```
forge export mygame out --for windows,linux,web,android --zip
```

| System | Checked by |
| --- | --- |
| Windows | Running on Windows 11, Vulkan and DirectX 12 |
| Linux | Running in a Debian 13 virtual machine: editor, game, server. glibc 2.31 or newer |
| Web | Running in Chromium with WebGPU. The player is 39 MB, a third of that with gzip |
| Android | Running in an Android 13 virtual machine. Not on a real phone. Makes APK, not AAB |
| macOS, iOS | Compiler checks only. Building needs a Mac |

- **Linux from another system:** `cargo install cargo-zigbuild` and Zig in `FORGE_TOOLS/zig`.
- **Web:** `cargo install wasm-bindgen-cli` of the version in `Cargo.lock`. Preview with `forge serve folder`.
- **Android:** set `ANDROID_NDK_HOME`, `ANDROID_HOME`, `JAVA_HOME`. For a store use `FORGE_KEYSTORE` and `FORGE_KEYSTORE_PASS`.

C# and C plugins do not work in a browser; C# does not work on phones. Exported data is not encrypted: a player can read it.

## Extending the engine

| Way | For | Rights |
| --- | --- | --- |
| Script or graph | Game logic | Python is sandboxed, C# is not |
| Editor window `editor/*.py` | Your own tools | The project only |
| Native plugin | A ready library, speed | Full |
| Rust module | A new component or a replacement for a part | Full, needs your own build |

### Modules

`"modules": { "net": false }` switches a module off. The list: `physics3d`, `physics2d`, `python`, `csharp`, `native`, `nav`, `net`, `ai`, `jobs`, `animation`, `terrain`, `stars`, `particles`, `audio`, `ui`, `economy`, `live`, `mcp`. Its components stay in the scene file but do nothing.

A module is one function:

```rust
pub fn plugin(app: &mut App) {
    add(app, "spin", "Spin", "World", "Turns an object.", vec![num("speed", "Speed", 1.0, -50.0, 50.0)],
        |w, e, p| { w.entity_mut(e).insert(Spin(p.f("speed"))); },
        |w, e| { w.entity_mut(e).remove::<Spin>(); });
    app.add_systems(Update, spin.in_set(Step::Systems));
}
```

Menus, checks, the reference and hints for language models are built from this description. To replace a part, switch the built-in module off and register yours with the same component names.

### Packages

A package is a Git repository with `forge.package.json`:

```json
{ "name": "dialogs", "version": "1.2.0", "license": "MIT", "needs": { "ui-kit": { "git": "https://example.com/ui-kit.git", "rev": "v3" } } }
```

`forge.lock.json` remembers the exact commit and license. If two packages need different versions of a third, the engine reports it and does not choose for you. No package code runs during installation.

## Architecture

```
forge_editor   windows, search, launching, plugins, MCP
     |
forge_runtime  scene, graphics, physics, scripts, sound, UI      forge_player  finished game
     |
forge_nav  forge_net  forge_ai  forge_live  forge_python
     |
forge_core     documents, schemas, undo, search, Git, packages

forge_run      launches from the project, the forge-run program: used by the editor and the command line
forge_build    export to different systems, used by the editor only
```

Arrows go down only. `forge_core`, `forge_nav`, `forge_net`, `forge_ai`, `forge_live` and `forge_run` know nothing about Bevy or the GPU and can be used on their own.

| Decision | Why | Price |
| --- | --- | --- |
| Bevy as a base | ECS, scheduler and a modern renderer under a free license | Bevy breaks compatibility often, so projects and scripts never see it |
| Everything is a document | One undo, readable Git diffs, equal rights for people, plugins and models | JSON stays in memory: tens of thousands of records are fine, millions are not |
| A schema instead of windows | A new table or component gets a menu without code | A generic form is a bit worse than a hand-made one |
| One function table for all languages | A new function appears in Python, C#, C and MCP at once | Calls go through JSON, microseconds each |
| Scripts on the main thread | Predictable order, no locks | Tens of thousands of scripted entities hit one core |
| Economy and server in the engine | Accounting from the first day | The game must name its reasons |

## Known limits

- The editor has two languages, English and Russian. Engine messages without a translation stay in Russian. Code comments and `docs/api.md` are in Russian.
- Coordinates are single precision: objects tremble farther than about 10 km from the origin.
- A crash of a game played inside the editor takes the editor down too. Saved edits stay on disk.
- Native plugins and C# have full rights of the program.
- Animation from model files and spatial sound have code but were not tried on a real animated file.

## Function reference

The same functions work from Python (`forge.name`), C#, native plugins and MCP. A question mark means the argument may be omitted.

| Function | What it does |
| --- | --- |
| `find(name)`, `tagged(tag)` | An entity by name or id; all entities with a tag |
| `name`, `alive`, `children(entity)` | Name, whether it still exists, nested entities |
| `parent(entity, new?)` | Get or change the parent |
| `spawn(prefab or components, place?, override?)` | Create an entity |
| `destroy(entity, after_seconds?)` | Remove it with everything nested |
| `get(entity, component)`, `set(entity, component, fields)` | Read a component; change the named fields |
| `show(entity, yes)` | Show or hide |
| `pos`, `rot`, `scale(entity, new?)` | Place, rotation in degrees, size |
| `world_pos(entity)`, `forward(entity)` | Place including parents; where it looks |
| `look_at(entity, point, share?)` | Turn towards a point; a share below 1 is smooth |
| `turn(entity, degrees)`, `move(entity, shift)` | Rotate and move along its own axes |
| `vel(entity, new?)`, `push(entity, impulse)` | Speed of a body; push it |
| `ray(from, direction, distance, flat?)` | First obstacle: entity, point, normal, distance |
| `walk(entity, speed, jump?)`, `grounded(entity)` | Drive a character this frame; is it on the ground |
| `key(action)`, `pressed(action)`, `axis(minus, plus)` | Held now; pressed this frame; -1 to 1 |
| `mouse()`, `mouse_ray()`, `press(key, frames?)` | Mouse state; ray under the pointer; press for the player |
| `send(entity, name, data?)` | Message to scripts |
| `time()`, `speed(times)` | Seconds since start; slow down or speed up time |
| `open_scene(file)`, `quit()`, `log(text)` | Scene, exit, console |
| `data(table, id?)` | Game data from project tables |
| `save(key, value)`, `load(key)` | Remember between launches |
| `flow`, `deal`, `improve`, `active`, `gauge`, `knob` | [Economy](#accounting) |
| `job`, `job_each`, `job_stop`, `jobs` | [Background jobs](#background-jobs) |
| `go(entity, point)`, `stop(entity)`, `path(from, to)` | Navigation; `arrived` is called at the goal |
| `host_game`, `join_game`, `net_input`, `net_me`, `net_leave` | [Multiplayer](#multiplayer) |
| `ask_ai(question, answer?, settings?)` | Ask a model without waiting; the answer comes as a call |
| `ground(x, z)` | Terrain height |
| `play(entity, file, settings?)`, `volume(group, level)` | Sound |

## Component reference

Generated from the engine code. Defaults are shown after each field.

{{components}}

## MCP tools

| Tool | What it does |
| --- | --- |
| `project`, `files`, `read`, `write` | About the project; files and their content |
| `edit` | Change JSON files in one undo step: `set`, `insert`, `remove`, `rename`, `shift` |
| `search`, `rows`, `record`, `rename` | Find anything; table records; rename with all references |
| `check`, `undo`, `redo`, `save`, `changes` | Validate; history; save; Git differences |
| `components`, `nodes`, `functions` | What exists: components, graph blocks, script functions |
| `entities`, `add_entity`, `remove_entity` | Scene contents |
| `simulate` | Play a scene without a window and return the log and places |
| `play`, `stop`, `pause`, `step`, `press`, `state`, `call` | Control the running game |
| `log`, `screenshot`, `profile` | See what happened |
| `open`, `command`, `plugin` | Show something to the person; editor commands; plugin actions |
| `run`, `build` | Launch profiles; export |
| `live` | The live server and its economy. A model may edit only a server on this computer |

## License

MIT, author horkedai. Libraries and their licenses are listed in `NOTICE.md`; all of them allow closed commercial games without royalties. Ship that file with your game: `forge export` puts it there.
