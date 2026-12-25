//! Ввод игры. Клавиши, мышь и геймпад сводятся к действиям из проекта; нажатия можно подставить для проверки.
use crate::{Game, Mode, Step};
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Resource, Default)]
pub struct Input {
    /// Редактор отдаёт клавиши игре, только когда её панель активна.
    pub focus: bool,
    pub down: HashSet<String>,
    pub pressed: HashSet<String>,
    pub released: HashSet<String>,
    /// Место мыши внутри картинки игры, в точках.
    pub mouse: Vec2,
    pub motion: Vec2,
    pub wheel: f32,
    pub sticks: HashMap<String, f32>,
    /// Клавиши, нажатые не человеком: сколько ещё кадров держать.
    pub fake: HashMap<String, u32>,
}

pub fn plugin(app: &mut App) {
    app.insert_resource(Input { focus: true, ..default() }).add_systems(Update, read.in_set(Step::Input).run_if(crate::runs));
}

fn read(mut i: ResMut<Input>, mode: Res<Mode>, keys: Option<Res<ButtonInput<KeyCode>>>, mouse: Option<Res<ButtonInput<MouseButton>>>, moved: Option<Res<AccumulatedMouseMotion>>, wheel: Option<Res<AccumulatedMouseScroll>>, pads: Query<&Gamepad>, windows: Query<&Window>, game: Res<Game>, touches: Option<Res<Touches>>) {
    let mut now = HashSet::new();
    if i.focus && mode.play {
        if let Some(k) = keys {
            // «KeyW» → «W», «Digit1» → «1»: как написано на клавише.
            // Нажатое и отпущенное за один кадр тоже считается: на медленном устройстве кадр длиннее щелчка.
            now.extend(k.get_pressed().chain(k.get_just_pressed()).map(|c| { let s = format!("{c:?}"); s.strip_prefix("Key").or(s.strip_prefix("Digit")).map(String::from).unwrap_or(s) }));
        }
        if let Some(m) = mouse {
            now.extend(m.get_pressed().chain(m.get_just_pressed()).map(|b| format!("Mouse{b:?}")));
        }
        i.sticks.clear();
        for p in &pads {
            now.extend(p.get_pressed().chain(p.get_just_pressed()).map(|b| format!("Pad{b:?}")));
            for a in [GamepadAxis::LeftStickX, GamepadAxis::LeftStickY, GamepadAxis::RightStickX, GamepadAxis::RightStickY] {
                let v = p.get(a).unwrap_or(0.0);
                if v.abs() > 0.1 { i.sticks.insert(format!("{a:?}"), v); }
            }
        }
        i.motion = moved.map_or(Vec2::ZERO, |m| m.delta);
        i.wheel = wheel.map_or(0.0, |w| w.delta.y);
        if game.target.is_none() && let Some(p) = windows.iter().next().and_then(|w| w.cursor_position()) {
            i.mouse = p;
        }
        if let Some(t) = touches { touch(&mut i, &mut now, &t, windows.iter().next().map_or(1.0, |w| w.width())) }
    } else {
        i.motion = Vec2::ZERO;
        i.wheel = 0.0;
    }
    i.fake.retain(|k, n| { now.insert(k.clone()); *n = n.saturating_sub(1); *n > 0 });
    i.pressed = now.difference(&i.down).cloned().collect();
    i.released = i.down.difference(&now).cloned().collect();
    i.down = now;
}

/// Палец слева: левый стик от места касания. Палец справа: взгляд. Короткое касание: щелчок мыши и нижняя кнопка геймпада.
fn touch(i: &mut Input, now: &mut HashSet<String>, t: &Touches, width: f32) {
    for f in t.iter() {
        let way = f.distance();
        if f.start_position().x > width * 0.5 { i.motion += f.delta(); continue }
        let v = (way / 70.0).clamp_length_max(1.0);
        if v.length() > 0.15 {
            i.sticks.insert("LeftStickX".into(), v.x);
            i.sticks.insert("LeftStickY".into(), -v.y);
        }
    }
    if let Some(f) = t.iter_just_released().find(|f| f.distance().length() < 12.0) {
        i.mouse = f.position();
        now.extend(["MouseLeft".to_string(), "PadSouth".to_string()]);
    }
}

/// Клавиши действия: из проекта («jump»: ["Space", "PadSouth"]) или сама клавиша.
fn keys<'a>(game: &'a Game, name: &'a str) -> Vec<&'a str> {
    match game.project.settings.get("input").and_then(|v| v.get(name)) {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect(),
        Some(Value::String(s)) => vec![s],
        _ => vec![name],
    }
}
impl Input {
    pub fn is(&self, game: &Game, name: &str) -> bool {
        keys(game, name).iter().any(|k| self.down.contains(*k))
    }
    pub fn just(&self, game: &Game, name: &str) -> bool {
        keys(game, name).iter().any(|k| self.pressed.contains(*k))
    }
    /// От -1 до 1: две клавиши или стик.
    pub fn axis(&self, game: &Game, minus: &str, plus: &str) -> f32 {
        let one = |n: &str| keys(game, n).iter().map(|k| if self.down.contains(*k) { 1.0 } else { self.sticks.get(*k).copied().unwrap_or(0.0) }).fold(0.0f32, |a, b| if b.abs() > a.abs() { b } else { a });
        (one(plus) - one(minus)).clamp(-1.0, 1.0)
    }
}

#[test]
fn a_finger_is_a_stick() {
    use bevy::input::touch::{TouchInput, TouchPhase, touch_screen_input_system};
    let mut app = App::new();
    app.add_message::<TouchInput>().init_resource::<Touches>().add_systems(Update, touch_screen_input_system);
    let mut send = |phase, x: f32, y: f32| { app.world_mut().write_message(TouchInput { phase, position: Vec2::new(x, y), window: Entity::PLACEHOLDER, force: None, id: 1 }); app.update(); let (mut i, mut now) = (Input::default(), HashSet::new()); touch(&mut i, &mut now, app.world().resource::<Touches>(), 800.0); (i, now) };
    send(TouchPhase::Started, 100.0, 300.0);
    let (i, now) = send(TouchPhase::Moved, 135.0, 230.0);
    assert!((i.sticks["LeftStickX"] - 0.447).abs() < 0.01 && i.sticks["LeftStickY"] > 0.8 && now.is_empty());
    assert!(send(TouchPhase::Ended, 135.0, 230.0).1.is_empty());
    send(TouchPhase::Started, 600.0, 200.0);
    let (i, now) = send(TouchPhase::Ended, 602.0, 200.0);
    assert!(now.contains("PadSouth") && i.mouse.x > 599.0);
}
