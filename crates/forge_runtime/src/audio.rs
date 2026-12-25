//! Звук: музыка и звуки в пространстве, громкость по группам.
use crate::registry::*;
use crate::visual::GameCamera;
use crate::{Mode, Step};
use bevy::audio::{AudioSinkPlayback, PlaybackMode, SpatialScale, Volume};
use bevy::prelude::*;
use serde_json::{Value, json};
use std::collections::HashMap;

/// Громкость групп: music, ui, world. Меняется из скрипта и из настроек.
#[derive(Resource, Default)]
pub struct Mixer(pub HashMap<String, f32>);
#[derive(Component, Clone)]
struct Voice {
    group: String,
    volume: f32,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Mixer>();
    add_seen(app, "audio", "Звук", "Звук", "Играет файл. Звук в пространстве слышен из места предмета.", vec![
        asset("file", "Файл", "wav,ogg,mp3,flac"),
        num("volume", "Громкость", 1.0, 0.0, 4.0),
        num("pitch", "Высота и скорость", 1.0, 0.1, 4.0),
        flag("loop", "По кругу", false),
        flag("space", "В пространстве", true),
        num("scale", "Дальность слышимости, м", 20.0, 0.1, 10000.0),
        text("group", "Группа").help("music, ui, world или своя: общий регулятор громкости."),
        flag("auto", "Играть сразу", true),
    ], |w, e, p| {
        w.entity_mut(e).remove::<(AudioPlayer, PlaybackSettings, AudioSink, SpatialAudioSink)>();
        // В правке сцена молчит.
        if w.resource::<Mode>().play && p.b("auto") && !p.s("file").is_empty() { start(w, e, p, PlaybackMode::Once) }
    }, |w, e| { w.entity_mut(e).remove::<(AudioPlayer, PlaybackSettings, AudioSink, SpatialAudioSink, Voice)>(); });
    let mut c = app.world_mut().resource_mut::<crate::host::Calls>();
    c.add("play", "сущность, файл, настройки?", "Один раз играет звук из места сущности. Настройки: как у компонента audio.", |w, a| {
        let (e, file) = (a.entity(w, 0)?, a.s(1)?.to_string());
        if w.contains_resource::<Dry>() { return Ok(Value::Null) }
        let mut v = a.get(2).as_object().cloned().unwrap_or_default();
        v.insert("file".into(), json!(file));
        let at = w.get::<GlobalTransform>(e).copied().unwrap_or_default();
        let s = w.spawn((at.compute_transform(), at)).id();
        let fields = w.resource::<Registry>().get("audio").unwrap().fields.clone();
        start(w, s, &P { raw: &Value::Object(v), fields: &fields }, PlaybackMode::Despawn);
        Ok(Value::Null)
    });
    c.add("volume", "группа, громкость", "Громкость группы от 0 до 1.", |w, a| { let g = a.s(0)?.to_string(); let v = a.f(1, 1.0).clamp(0.0, 4.0); w.resource_mut::<Mixer>().0.insert(g, v); Ok(Value::Null) });
    if dry(app) { return }
    app.add_systems(Update, (ears, mix, hold).in_set(Step::Show));
}

fn start(w: &mut World, e: Entity, p: &P, once: PlaybackMode) {
    let h = w.resource::<AssetServer>().load(p.s("file"));
    let space = p.b("space");
    let set = PlaybackSettings {
        mode: if p.b("loop") { PlaybackMode::Loop } else { once },
        volume: Volume::Linear(p.f("volume")),
        speed: p.f("pitch").max(0.05),
        spatial: space,
        // На этом расстоянии громкость падает вчетверо.
        spatial_scale: space.then(|| SpatialScale::new(4.0 / p.f("scale").max(0.1))),
        ..default()
    };
    w.entity_mut(e).insert((AudioPlayer::<AudioSource>(h), set, Voice { group: p.s("group"), volume: p.f("volume") }));
}
fn ears(mut commands: Commands, cams: Query<(Entity, &Camera), (With<GameCamera>, Without<SpatialListener>)>, now: Query<(), With<SpatialListener>>) {
    if now.is_empty() && let Some((e, _)) = cams.iter().max_by_key(|c| c.1.order) {
        commands.entity(e).insert(SpatialListener::new(0.2));
    }
}
fn mix(m: Res<Mixer>, mut a: Query<(&Voice, &mut AudioSink)>, mut b: Query<(&Voice, &mut SpatialAudioSink)>) {
    let all = m.is_changed();
    let of = |v: &Voice| Volume::Linear(v.volume * m.0.get(&v.group).copied().unwrap_or(1.0) * m.0.get("all").copied().unwrap_or(1.0));
    a.iter_mut().filter(|x| all || x.1.is_added()).for_each(|(v, mut s)| s.set_volume(of(v)));
    b.iter_mut().filter(|x| all || x.1.is_added()).for_each(|(v, mut s)| s.set_volume(of(v)));
}
/// Пауза игры останавливает и звук.
fn hold(mode: Res<Mode>, a: Query<&AudioSink, With<Voice>>, b: Query<&SpatialAudioSink, With<Voice>>) {
    if !mode.is_changed() {
        return;
    }
    if mode.runs() { a.iter().for_each(|s| s.play()); b.iter().for_each(|s| s.play()) } else { a.iter().for_each(|s| s.pause()); b.iter().for_each(|s| s.pause()) }
}
