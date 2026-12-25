//! Анимация моделей, простые движения и обратная кинематика.
use crate::registry::*;
use crate::visual::ModelFile;
use crate::{Mode, Step};
use bevy::gltf::Gltf;
use bevy::prelude::*;
use std::collections::HashMap;
use std::time::Duration;

pub fn plugin(app: &mut App) {
    add(app, "animator", "Анимация модели", "Анимация", "Играет клип из файла модели. Смена имени клипа переходит плавно.", vec![
        text("clip", "Клип").help("Имя из файла. Пусто: первый."),
        num("speed", "Скорость", 1.0, -10.0, 10.0),
        num("blend", "Переход, секунд", 0.25, 0.0, 10.0),
        flag("loop", "По кругу", true),
    ], |w, e, p| {
        let new = Animator { clip: p.s("clip"), speed: p.f("speed"), blend: p.f("blend"), repeat: p.b("loop"), dirty: true };
        w.entity_mut(e).insert(new);
    }, |w, e| { w.entity_mut(e).remove::<(Animator, Clips)>(); });
    add(app, "ik", "Обратная кинематика", "Анимация", "Дотягивает конец цепочки костей до цели: рука к двери, нога к земле.", vec![
        text("tip", "Кость на конце").help("Имя кости в модели или вложенной сущности."),
        text("target", "Цель").help("Имя сущности, до которой тянуться."),
        int("bones", "Костей в цепочке", 2, 1, 16),
        num("weight", "Сила", 1.0, 0.0, 1.0),
    ], |w, e, p| { w.entity_mut(e).insert(Ik { tip: p.s("tip"), target: p.s("target"), bones: p.f("bones") as usize, weight: p.f("weight") }); }, |w, e| { w.entity_mut(e).remove::<Ik>(); });
    add(app, "motion", "Простое движение", "Анимация", "Двигает, вращает или качает без кода.", vec![
        axes("spin", "Вращение, градусов в секунду", [0.0; 3]),
        axes("sway", "Качание, метров", [0.0; 3]),
        num("period", "Период качания, секунд", 2.0, 0.01, 10000.0),
        choice("ease", "Характер", &["smooth", "linear"]),
    ], |w, e, p| {
        let from = w.get::<Transform>(e).map_or(Vec3::ZERO, |t| t.translation);
        w.entity_mut(e).insert(Motion { spin: p.v3("spin"), sway: p.v3("sway"), period: p.f("period").max(0.01), smooth: p.s("ease") == "smooth", from, time: 0.0 });
    }, |w, e| { w.entity_mut(e).remove::<Motion>(); });
    app.add_systems(Update, motion.in_set(Step::Systems).run_if(crate::runs));
    if app.world().resource::<crate::Game>().headless {
        return;
    }
    app.add_systems(Update, (wire, play).chain().in_set(Step::Systems));
    app.add_systems(PostUpdate, ik.after(bevy::app::AnimationSystems).before(TransformSystems::Propagate));
}

#[derive(Component)]
struct Motion {
    spin: Vec3,
    sway: Vec3,
    period: f32,
    smooth: bool,
    from: Vec3,
    time: f32,
}
fn motion(time: Res<Time>, mut q: Query<(&mut Transform, &mut Motion)>) {
    let dt = time.delta_secs();
    for (mut t, mut m) in &mut q {
        if m.spin != Vec3::ZERO {
            t.rotation *= crate::level::turn(m.spin * dt);
        }
        if m.sway != Vec3::ZERO {
            m.time += dt;
            let k = m.time / m.period;
            let v = if m.smooth { (k * std::f32::consts::TAU).sin() } else { let f = k.fract() * 4.0; if f < 1.0 { f } else if f < 3.0 { 2.0 - f } else { f - 4.0 } };
            t.translation = m.from + m.sway * v;
        }
    }
}

#[derive(Component)]
struct Animator {
    clip: String,
    speed: f32,
    blend: f32,
    repeat: bool,
    dirty: bool,
}
#[derive(Component)]
pub struct Clips {
    file: Handle<Gltf>,
    pub names: HashMap<String, AnimationNodeIndex>,
    first: Option<AnimationNodeIndex>,
    player: Option<Entity>,
}

fn wire(mut commands: Commands, assets: Res<AssetServer>, gltfs: Res<Assets<Gltf>>, mut graphs: ResMut<Assets<AnimationGraph>>, mut q: Query<(Entity, &ModelFile, &mut Animator, Option<&mut Clips>)>, children: Query<&Children>, players: Query<(), With<AnimationPlayer>>) {
    for (e, m, mut a, clips) in &mut q {
        let Some(mut c) = clips else {
            commands.entity(e).insert(Clips { file: assets.load(m.file.clone()), names: HashMap::new(), first: None, player: None });
            continue;
        };
        if !m.ready || c.player.is_some_and(|p| players.contains(p)) {
            continue;
        }
        let (Some(g), Some(p)) = (gltfs.get(&c.file), children.iter_descendants(e).find(|c| players.contains(*c))) else { continue };
        let mut graph = AnimationGraph::new();
        let root = graph.root;
        c.names = g.named_animations.iter().map(|(n, h)| (n.to_string(), graph.add_clip(h.clone(), 1.0, root))).collect();
        c.first = g.animations.first().and_then(|h| g.named_animations.iter().find(|(_, x)| *x == h).and_then(|(n, _)| c.names.get(&n.to_string()).copied()).or_else(|| Some(graph.add_clip(h.clone(), 1.0, root))));
        c.player = Some(p);
        a.dirty = true;
        commands.entity(p).insert((AnimationGraphHandle(graphs.add(graph)), AnimationTransitions::new()));
    }
}
fn play(mode: Res<Mode>, mut q: Query<(&mut Animator, &Clips)>, mut players: Query<(&mut AnimationPlayer, &mut AnimationTransitions)>) {
    for (mut a, c) in &mut q {
        let Some((mut p, mut t)) = c.player.and_then(|p| players.get_mut(p).ok()) else { continue };
        if mode.play && !mode.runs() { p.pause_all(); } else { p.resume_all(); }
        if !a.dirty {
            continue;
        }
        a.dirty = false;
        let node = if a.clip.is_empty() { c.first } else { c.names.get(&a.clip).copied() };
        let Some(node) = node else {
            crate::log::push("warn", "анимация", format!("клипа «{}» нет. Есть: {}", a.clip, c.names.keys().cloned().collect::<Vec<_>>().join(", ")));
            continue;
        };
        let now = t.play(&mut p, node, Duration::from_secs_f32(a.blend.max(0.0)));
        now.set_speed(a.speed);
        if a.repeat { now.repeat(); }
    }
}

#[derive(Component, Clone)]
struct Ik {
    tip: String,
    target: String,
    bones: usize,
    weight: f32,
}

/// Одна цепочка: точки суставов от конца к корню. Возвращает, как повернулась в мире каждая кость (CCD).
pub fn reach(points: &mut [Vec3], goal: Vec3, rounds: usize) -> Vec<Quat> {
    let mut turns = vec![Quat::IDENTITY; points.len()];
    for _ in 0..rounds {
        for j in 1..points.len() {
            let (a, b) = (points[0] - points[j], goal - points[j]);
            if a.length_squared() < 1e-10 || b.length_squared() < 1e-10 {
                continue;
            }
            let q = Quat::from_rotation_arc(a.normalize(), b.normalize());
            // Сустав поворачивает и себя, и всё, что ниже.
            for t in &mut turns[..=j] { *t = q * *t }
            let pivot = points[j];
            for p in &mut points[..j] { *p = pivot + q * (*p - pivot) }
        }
        if points[0].distance_squared(goal) < 1e-6 {
            break;
        }
    }
    turns
}

fn ik(q: Query<(Entity, &Ik)>, children: Query<&Children>, names: Query<(Entity, &Name)>, parents: Query<&ChildOf>, helper: TransformHelper, mut write: Commands) {
    if q.is_empty() {
        return;
    }
    let mut out: Vec<(Entity, Quat)> = vec![];
    for (e, ik) in &q {
        if ik.weight <= 0.0 {
            continue;
        }
        let Some(tip) = children.iter_descendants(e).find(|c| names.get(*c).is_ok_and(|n| n.1.as_str() == ik.tip)) else { continue };
        let Some(goal) = names.iter().find(|n| n.1.as_str() == ik.target).and_then(|n| helper.compute_global_transform(n.0).ok()) else { continue };
        let chain: Vec<Entity> = std::iter::successors(Some(tip), |c| parents.get(*c).ok().map(|p| p.parent())).take(ik.bones + 1).collect();
        let world: Vec<GlobalTransform> = chain.iter().filter_map(|c| helper.compute_global_transform(*c).ok()).collect();
        if world.len() < 2 {
            continue;
        }
        let mut points: Vec<Vec3> = world.iter().map(|t| t.translation()).collect();
        let to = points[0].lerp(goal.translation(), ik.weight);
        let turns = reach(&mut points, to, 12);
        // Доворот в мире переводим в поворот относительно родителя.
        for (i, bone) in chain.iter().enumerate().skip(1) {
            let up = if i + 1 < world.len() { turns[i + 1] * world[i + 1].rotation() } else { parents.get(*bone).ok().and_then(|p| helper.compute_global_transform(p.parent()).ok()).map_or(Quat::IDENTITY, |t| t.rotation()) };
            let local = up.inverse() * turns[i] * world[i].rotation();
            out.push((*bone, local));
        }
    }
    // Кости меняем командой: в этом же кадре, до расчёта мест в мире.
    for (e, r) in out {
        write.entity(e).queue(move |mut x: EntityWorldMut| if let Some(mut t) = x.get_mut::<Transform>() { t.rotation = r.normalize() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chain_reaches_the_goal_and_keeps_bone_lengths() {
        let mut p = vec![Vec3::new(0.0, 3.0, 0.1), Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 1.0, 0.1), Vec3::ZERO];
        let before: Vec<f32> = p.windows(2).map(|w| w[0].distance(w[1])).collect();
        reach(&mut p, Vec3::new(1.5, 1.0, 0.5), 40);
        assert!(p[0].distance(Vec3::new(1.5, 1.0, 0.5)) < 0.02, "{:?}", p[0]);
        for (a, b) in p.windows(2).map(|w| w[0].distance(w[1])).zip(before) { assert!((a - b).abs() < 1e-3) }
    }
}
