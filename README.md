# RustForgeEngine

**An open-source game engine for games with a deep economy and a dedicated server.**
Rust core, full editor, MIT license. No royalties, no subscriptions, no required cloud.

[Русский](README.ru.md) · [Full guide](https://horke-root.github.io/rustforge/) · [What works today](#status)

## What it is for

| Direction | What the engine gives you |
| --- | --- |
| **Games with a developed economy**: MMO, trading, factories, strategy, survival | Every coin and item is created and destroyed with a named reason. Income per active minute, inflation, inequality, play-style balance and "what if" simulation are part of the engine |
| **Server-side operation**: online games with a separate authoritative server | The editor connects to a running server: watch players, edit live tables, turn balance knobs, run admin actions, read the log |
| **Data-heavy games**: hundreds of ships, items, recipes, sectors | Describe a table once and get forms, maps, bulk edits, search and error checking without writing UI code |
| **AI-assisted development** | Built-in MCP server: a language model works in the open editor with the same undo history as you |

It also makes ordinary 2D and 3D games, single-player or networked.

## See it

**Build the world.** A star sector opened from a data table: the 3D view and every number behind it, side by side. The project shown is *Dominion*, the space game this engine is made for.

![Scene view of a space sector with its properties](docs/img/scene.png)

**Balance the economy before players do it for you.** The server plays several hours in seconds with test players and compares variants. Here the trade tax is tried at 10, 20 and 30 percent: income per role, money per player, inequality, and how much the game takes back out of circulation.

![Economy window: a trade tax sweep with a table, a chart and conclusions](docs/img/economy.png)

The editor speaks English and Russian: `View → Язык / Language`. By default it follows the system language.

## How the economy works

```mermaid
flowchart LR
  P[Players] -->|earn, trade, build| S[Game server]
  S -->|every coin and item has a reason| L[Ledger]
  L --> R[Income per active minute<br/>inflation, inequality]
  R --> E[Editor]
  E -->|turn a balance knob live| S
  E -->|what if?| X[Simulation on the server's own rules]
  X -->|compared variants| E
```

1. **Account for everything.** Your game reports money and items with a reason: a sale, a repair, a quest reward. Nothing appears from nowhere, so duplication bugs become visible.
2. **Measure fairly.** The main number is net income per *active* minute: revenue minus the cost of goods sold minus upkeep. Players are grouped by how they spend time, and medians keep one cheater from moving the result.
3. **Read conclusions in words.** "Money is created 8.5 times faster than it is spent: this is inflation, add a sink or weaken the main source."
4. **Try a change safely.** The server simulates it by its own rules. The live world is not touched. Differences smaller than random noise are marked `≈`.
5. **Apply it live.** Change the knob in the editor and the running server uses it at once.

In a script it looks like this:

```python
class Shop(Script):
    def sell(self, d):
        price = forge.knob("ore.price", 10, 1, 100)          # tunable from the editor
        forge.deal(d.who, "ore", -d.n, d.n * price, "sale")  # sold to the game
    def update(self, dt):
        forge.active("Ann", "trading", dt)                   # active time, not online time
```

The server does not have to be written in this engine. Any language works through the small open protocol [`forge.live/1`](docs/en/guide.md#live-server-protocol): Dominion's server is C#.

| Live server: players and their money | World map with links between records |
| --- | --- |
| ![Server window](docs/img/server.png) | ![Galaxy map](docs/img/world-map.png) |

## Get started

You need a recent [Rust](https://rustup.rs) (tested with 1.100). C# scripts also need .NET 10.

```
git clone https://github.com/horke-root/rustforge
cd rustforge
cargo run --release -p forge_editor -- samples/hello3d
```

The first build takes a while and several gigabytes of disk. On Linux install `libasound2-dev libudev-dev libwayland-dev libxkbcommon-dev` first.

| Command | What it does |
| --- | --- |
| `forge folder` | Open a project |
| `forge new folder --template net` | New game: `empty`, `3d`, `2d`, `net`, `csharp` |
| `forge check` | Find broken references and values out of range |
| `forge simulate --scene main.scene.json --seconds 10` | Play a scene without a window, faster than real time |
| `forge export project out --for windows,web` | Build a finished game |
| `forge mcp` | Give the engine to a language model |

`forge` is the editor program: `target/release/forge` after the build.

## What is inside

- **Editor** in the manner of Unity: hierarchy, scene, game, properties, files, profiler, debugger, Git, code, search across everything (`hp>500`), one undo history for all files.
- **Graphics**: Vulkan and DirectX 12, PBR, shadows, reflections, automatic LOD, GPU-driven rendering, FSR 1. Ray-traced global illumination and virtual geometry are optional builds.
- **Scripts**: sandboxed Python, C#, visual graphs, C plugins. All reload while the game runs.
- **Game systems**: 2D and 3D physics, navigation, particles, terrain, streaming, inverse kinematics, UI, sound, background jobs.
- **Network**: authoritative server, client prediction, lag compensation.
- **AI**: any OpenAI-compatible model, local or cloud. The model proposes, the rules of the game decide.
- **Modules** can be switched off one by one. A test removes each and checks that the rest still works.

| Playing in the editor | Shader from blocks |
| --- | --- |
| ![Game running in the editor](docs/img/play.png) | ![Shader graph](docs/img/shader-graph.png) |

## Status

Version 0.1, early. Honest state on 25 December 2026:

| Part | State |
| --- | --- |
| Windows 11 editor and games, Vulkan and DirectX 12 | Works, tested |
| Economy and live server | Works, tested on Dominion and on the engine's own server |
| Linux: editor, game, server | Ran in a Debian 13 virtual machine |
| Web (WebGPU) | Ran in Chromium |
| Android | Ran in an Android 13 virtual machine, not on a phone |
| macOS, iOS, Metal | The code passes compiler checks, never run |
| DLSS | Code exists, never run with the NVIDIA SDK |
| XeSS | Not connected |
| Editor language | English and Russian. A new language is one JSON dictionary, `lang/en.json` is the example |
| Network encryption | None in the engine's own UDP protocol |

## Documentation

- [Full guide in English](docs/en/guide.md), also as [one web page](https://horke-root.github.io/rustforge/)
- [Полный гайд на русском](README.ru.md), [веб-страница](https://horke-root.github.io/rustforge/ru.html)
- [Reference of every function and component](docs/api.md) (generated from code, descriptions in Russian for now)

Examples: `samples/hello3d` (3D, physics, navigation), `samples/platformer` (2D), `samples/arena` (network game with a server), `samples/csharp` (a swarm in C#), `samples/shader` (lava and ice from blocks).

## Author and license

Created by **horkedai**. [MIT license](LICENSE): use it for commercial and closed games, free of charge.
Built on [Bevy](https://bevyengine.org), [Rapier](https://rapier.rs), [egui](https://github.com/emilk/egui) and other open libraries; ship [NOTICE.md](NOTICE.md) with your game (`forge export` does it for you).
