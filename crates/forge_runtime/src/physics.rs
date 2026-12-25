//! Физика 3D и 2D на Rapier. Два мира независимы: любой можно выключить.
use crate::registry::*;
use crate::{Mode, Parts, Step};
use bevy::prelude::*;
use serde_json::Value;

pub struct Physics {
    pub d3: bool,
    pub d2: bool,
}

/// Столкновение для скриптов: кто, с кем, началось ли.
#[derive(Message, Clone, Debug)]
pub struct Touch(pub Entity, pub Entity, pub bool);

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub entity: Entity,
    pub point: Vec3,
    pub normal: Vec3,
    pub distance: f32,
}

/// Общие для 2D и 3D вопросы скриптов.
#[derive(Resource, Default)]
pub struct Bodies {
    pub ray: Vec<fn(&mut World, Vec3, Vec3, f32, Option<Entity>) -> Option<Hit>>,
    pub velocity: Vec<fn(&World, Entity) -> Option<Vec3>>,
    pub set_velocity: Vec<fn(&mut World, Entity, Vec3) -> bool>,
    pub push: Vec<fn(&mut World, Entity, Vec3) -> bool>,
}

impl Plugin for Physics {
    fn build(&self, app: &mut App) {
        app.add_message::<Touch>().init_resource::<Bodies>();
        #[cfg(feature = "physics3d")]
        if self.d3 {
            app.add_plugins(three::plugin);
        }
        #[cfg(feature = "physics2d")]
        if self.d2 {
            app.add_plugins(two::plugin);
        }
    }
}

fn body_fields() -> Vec<forge_core::Field> {
    vec![
        choice("kind", "Вид", &["dynamic", "fixed", "moved"]).help("dynamic: падает и толкается. fixed: стоит. moved: двигает скрипт."),
        num("mass", "Масса", 1.0, 0.001, 1_000_000.0),
        num("gravity", "Притяжение", 1.0, -10.0, 10.0),
        num("drag", "Торможение", 0.0, 0.0, 100.0),
        num("spinDrag", "Торможение вращения", 0.05, 0.0, 100.0),
        flag("noTurn", "Не вращать", false),
        flag("precise", "Быстрый предмет", false).help("Пуля не проскочит сквозь стену."),
    ]
}
fn collider_fields(shapes: &[&str]) -> Vec<forge_core::Field> {
    vec![
        choice("shape", "Форма", shapes).help("auto: по виду предмета."),
        axes("size", "Размеры", [1.0; 3]),
        axes("offset", "Сдвиг", [0.0; 3]),
        num("friction", "Трение", 0.5, 0.0, 10.0),
        num("bounce", "Упругость", 0.0, 0.0, 2.0),
        flag("sensor", "Только замечает", false).help("Не мешает движению, но сообщает скрипту о касании."),
    ]
}
/// Размер, взятый из формы предмета, когда столкновение «auto».
fn own_size(w: &World, e: Entity, part: &str) -> Option<(String, Vec3, Value)> {
    let v = w.get::<Parts>(e)?.0.get(part)?.clone();
    let shape = v.get("shape").and_then(Value::as_str).unwrap_or("box").to_string();
    let size = v.get("size").map_or(Vec3::ONE, to_vec3);
    Some((shape, size, v))
}

macro_rules! world {
    ($name:ident, $rapier:ident, $body:literal, $collider:literal, $vec:ty, $to:expr, $from:expr) => {
        fn active(mode: Res<Mode>, mut c: Query<&mut RapierConfiguration>, time: Res<Time>, mut step: ResMut<TimestepMode>) {
            for mut c in &mut c {
                if c.physics_pipeline_active != mode.runs() {
                    c.physics_pipeline_active = mode.runs();
                }
            }
            // Медленный компьютер замедляет игру, а не ломает физику большими шагами.
            *step = TimestepMode::Variable { max_dt: 1.0 / 20.0, time_scale: 1.0, substeps: if time.delta_secs() > 1.0 / 40.0 { 3 } else { 1 } };
        }
        fn touches(mut r: MessageReader<CollisionEvent>, mut w: MessageWriter<Touch>) {
            for e in r.read() {
                w.write(match e { CollisionEvent::Started(a, b, _) => Touch(*a, *b, true), CollisionEvent::Stopped(a, b, _) => Touch(*a, *b, false) });
            }
        }
        fn set_body(w: &mut World, e: Entity, p: &P) {
            let mut x = w.entity_mut(e);
            x.insert((
                match p.s("kind").as_str() { "fixed" => RigidBody::Fixed, "moved" => RigidBody::KinematicPositionBased, _ => RigidBody::Dynamic },
                GravityScale(p.f("gravity")),
                Damping { linear_damping: p.f("drag"), angular_damping: p.f("spinDrag") },
                AdditionalMassProperties::Mass(p.f("mass")),
                Velocity::default(),
                ExternalImpulse::default(),
                if p.b("precise") { Ccd::enabled() } else { Ccd::disabled() },
                if p.b("noTurn") { LockedAxes::ROTATION_LOCKED } else { LockedAxes::empty() },
            ));
        }
        fn clear_body(w: &mut World, e: Entity) {
            w.entity_mut(e).remove::<(RigidBody, GravityScale, Damping, AdditionalMassProperties, Velocity, ExternalImpulse, Ccd, LockedAxes)>();
        }
        fn surface(w: &mut World, e: Entity, p: &P, mut c: Collider) {
            let at = p.v3("offset");
            if at != Vec3::ZERO {
                c = Collider::compound(vec![($to(at), Default::default(), c)]);
            }
            let mut x = w.entity_mut(e);
            x.insert((c, Friction::coefficient(p.f("friction")), Restitution::coefficient(p.f("bounce")), ActiveEvents::COLLISION_EVENTS, ColliderMassProperties::Density(0.0), ActiveCollisionTypes::default() | ActiveCollisionTypes::KINEMATIC_STATIC | ActiveCollisionTypes::KINEMATIC_KINEMATIC));
            if p.b("sensor") { x.insert(Sensor); } else { x.remove::<Sensor>(); }
        }
        fn clear_collider(w: &mut World, e: Entity) {
            w.entity_mut(e).remove::<(Collider, Friction, Restitution, ActiveEvents, Sensor, ActiveCollisionTypes, ColliderMassProperties)>();
        }
        fn velocity(w: &World, e: Entity) -> Option<Vec3> {
            w.get::<Velocity>(e).map(|v| $from(v.linear))
        }
        fn set_velocity(w: &mut World, e: Entity, v: Vec3) -> bool {
            w.get_mut::<Velocity>(e).map(|mut x| x.linear = $to(v)).is_some()
        }
        fn push(w: &mut World, e: Entity, v: Vec3) -> bool {
            w.get_mut::<ExternalImpulse>(e).map(|mut x| x.impulse += $to(v)).is_some()
        }
        fn ray(w: &mut World, from: Vec3, dir: Vec3, far: f32, skip: Option<Entity>) -> Option<Hit> {
            let mut s = bevy::ecs::system::SystemState::<ReadRapierContext>::new(w);
            let c = s.get(w).ok()?;
            let c = c.single().ok()?;
            let mut f = QueryFilter::default().exclude_sensors();
            if let Some(e) = skip {
                f = f.exclude_collider(e);
            }
            let d = $to(dir).normalize_or_zero();
            let (e, h) = c.cast_ray_and_get_normal($to(from), d, far, true, f)?;
            Some(Hit { entity: e, point: from + $from(d) * h.time_of_impact, normal: $from(h.normal), distance: h.time_of_impact })
        }
        fn common(app: &mut App) {
            app.add_plugins(RapierPhysicsPlugin::<NoUserData>::default());
            app.insert_resource(TimestepMode::default());
            app.add_systems(PreUpdate, active).add_systems(Update, touches.in_set(Step::Input));
            let mut b = app.world_mut().resource_mut::<Bodies>();
            b.ray.push(ray);
            b.velocity.push(velocity);
            b.set_velocity.push(set_velocity);
            b.push.push(push);
        }
    };
}

#[cfg(feature = "physics3d")]
pub mod three {
    use super::*;
    use bevy_rapier3d::prelude::*;
    world!(d3, bevy_rapier3d, "body", "collider", Vec3, |v: Vec3| v, |v: Vec3| v);

    pub fn plugin(app: &mut App) {
        common(app);
        add(app, "body", "Физическое тело", "Физика 3D", "Предмет подчиняется физике.", body_fields(), set_body, clear_body);
        add(app, "collider", "Столкновения", "Физика 3D", "Во что можно врезаться.", collider_fields(&["auto", "box", "ball", "capsule", "cylinder", "cone", "hull", "exact"]), set_collider, |w, e| { clear_collider(w, e); w.entity_mut(e).remove::<Late>(); });
        add(app, "character", "Персонаж", "Физика 3D", "Ходит, прыгает, поднимается по ступеням. Управляют скрипт или клавиши.", vec![
            num("speed", "Скорость", 5.0, 0.0, 1000.0),
            num("jump", "Скорость прыжка", 6.0, 0.0, 1000.0),
            num("gravity", "Притяжение", 18.0, 0.0, 1000.0),
            num("step", "Высота ступени", 0.35, 0.0, 10.0),
            num("slope", "Крутизна подъёма", 50.0, 0.0, 89.0),
            flag("keys", "Управлять клавишами", true).help("Действия left, right, forward, back, jump из настроек ввода."),
        ], |w, e, p| {
            w.entity_mut(e).insert((
                Walker { speed: p.f("speed"), jump: p.f("jump"), gravity: p.f("gravity"), keys: p.b("keys"), wish: Vec3::ZERO, fall: 0.0, leap: false, ground: false },
                RigidBody::KinematicPositionBased,
                KinematicCharacterController {
                    max_slope_climb_angle: p.f("slope").to_radians(),
                    autostep: (p.f("step") > 0.0).then(|| CharacterAutostep { max_height: CharacterLength::Absolute(p.f("step")), min_width: CharacterLength::Absolute(0.2), include_dynamic_bodies: false }),
                    snap_to_ground: Some(CharacterLength::Absolute(0.25)),
                    ..default()
                },
            ));
        }, |w, e| { w.entity_mut(e).remove::<(Walker, KinematicCharacterController, RigidBody)>(); });
        app.add_systems(Update, late.in_set(Step::Show));
        app.add_systems(Update, walk.in_set(Step::Systems).run_if(crate::runs));
    }

    /// Столкновение по модели ждёт, пока файл загрузится.
    #[derive(Component)]
    struct Late(Value, bool);

    fn set_collider(w: &mut World, e: Entity, p: &P) {
        let mut shape = p.s("shape");
        let mut s = p.v3("size");
        let model = w.get::<Parts>(e).is_some_and(|p| p.0.contains_key("model"));
        if model && matches!(shape.as_str(), "auto" | "hull" | "exact") {
            w.entity_mut(e).insert(Late(p.raw.clone(), shape == "exact"));
            return;
        }
        if shape == "auto" {
            if let Some((k, size, _)) = own_size(w, e, "mesh") {
                s = size;
                shape = match k.as_str() { "sphere" if s.x == s.y && s.y == s.z => "ball", "sphere" | "rock" | "torus" => "hull", "plane" => { s.y = 0.02; "box" } "quad" => { s.z = 0.02; "box" } "cylinder" => "cylinder", "capsule" => "capsule", "cone" => "cone", _ => "box" }.into();
            }
        }
        let h = s * 0.5;
        let mesh = matches!(shape.as_str(), "hull" | "exact").then(|| w.get::<Mesh3d>(e).cloned()).flatten();
        let c = match shape.as_str() {
            "ball" => Collider::ball(h.x),
            "capsule" => Collider::capsule_y((h.y - h.x).max(0.0), h.x),
            "cylinder" => Collider::cylinder(h.y, h.x),
            "cone" => Collider::cone(h.y, h.x),
            "hull" | "exact" => mesh.and_then(|m| {
                let all = w.resource::<Assets<Mesh>>();
                let kind = if shape == "exact" { ComputedColliderShape::TriMesh(TriMeshFlags::default()) } else { ComputedColliderShape::ConvexHull };
                Collider::from_bevy_mesh(all.get(&m.0)?, &kind)
            }).unwrap_or(Collider::cuboid(h.x, h.y, h.z)),
            _ => Collider::cuboid(h.x, h.y, h.z),
        };
        surface(w, e, p, c);
    }
    fn late(w: &mut World) {
        let todo: Vec<(Entity, Value, bool)> = w.query::<(Entity, &Late, &crate::visual::ModelFile)>().iter(w).filter(|x| x.2.ready).map(|x| (x.0, x.1.0.clone(), x.1.1)).collect();
        for (e, v, exact) in todo {
            w.entity_mut(e).remove::<Late>();
            // Все части модели собираются в координатах самой сущности.
            let mut parts = vec![];
            let mut stack: Vec<(Entity, Transform)> = w.get::<Children>(e).map(|c| c.iter().map(|c| (c, Transform::IDENTITY)).collect()).unwrap_or_default();
            while let Some((c, up)) = stack.pop() {
                let t = up * w.get::<Transform>(c).copied().unwrap_or_default();
                if let Some(m) = w.get::<Mesh3d>(c).and_then(|m| w.resource::<Assets<Mesh>>().get(&m.0)) {
                    let m = m.clone().transformed_by(t);
                    let kind = if exact { ComputedColliderShape::TriMesh(TriMeshFlags::default()) } else { ComputedColliderShape::ConvexHull };
                    parts.extend(Collider::from_bevy_mesh(&m, &kind).map(|c| (Vec3::ZERO, Quat::IDENTITY, c)));
                }
                stack.extend(w.get::<Children>(c).into_iter().flat_map(|k| k.iter()).map(|k| (k, t)));
            }
            if parts.is_empty() {
                continue;
            }
            let fields = w.resource::<Registry>().get("collider").map(|c| c.fields.clone()).unwrap_or_default();
            surface(w, e, &P { raw: &v, fields: &fields }, Collider::compound(parts));
        }
    }

    #[derive(Component)]
    pub struct Walker {
        pub speed: f32,
        pub jump: f32,
        gravity: f32,
        keys: bool,
        /// Куда идти, в метрах в секунду. Скрипт задаёт каждый кадр.
        pub wish: Vec3,
        pub fall: f32,
        pub leap: bool,
        pub ground: bool,
    }
    fn walk(time: Res<Time>, input: Res<crate::input::Input>, game: Res<crate::Game>, mut q: Query<(&mut Walker, &mut KinematicCharacterController, Option<&KinematicCharacterControllerOutput>, &Transform)>) {
        let dt = time.delta_secs().min(0.05);
        for (mut w, mut c, out, t) in &mut q {
            if w.keys {
                let v = Vec3::new(input.axis(&game, "left", "right"), 0.0, input.axis(&game, "forward", "back"));
                w.wish = t.rotation * v.clamp_length_max(1.0) * w.speed;
                w.leap |= input.just(&game, "jump");
            }
            w.ground = out.is_some_and(|o| o.grounded);
            w.fall = if w.ground && w.fall <= 0.0 { -1.0 } else { w.fall - w.gravity * dt };
            if w.leap && w.ground {
                w.fall = w.jump;
            }
            w.leap = false;
            c.translation = Some((Vec3::new(w.wish.x, 0.0, w.wish.z) + Vec3::Y * w.fall) * dt);
            w.wish = Vec3::ZERO;
        }
    }
}

#[cfg(feature = "physics2d")]
pub mod two {
    use super::*;
    use bevy_rapier2d::prelude::*;
    world!(d2, bevy_rapier2d, "body2d", "collider2d", Vec2, |v: Vec3| v.truncate(), |v: Vec2| v.extend(0.0));

    pub fn plugin(app: &mut App) {
        common(app);
        add(app, "body2d", "Физическое тело 2D", "Физика 2D", "Предмет подчиняется плоской физике.", body_fields(), set_body, clear_body);
        add(app, "collider2d", "Столкновения 2D", "Физика 2D", "Во что можно врезаться на плоскости.", collider_fields(&["auto", "box", "ball", "capsule"]), |w, e, p| {
            let mut s = p.v3("size");
            if p.s("shape") == "auto" && let Some((_, size, _)) = own_size(w, e, "sprite") {
                s = size;
            }
            let h = s * 0.5;
            let c = match p.s("shape").as_str() { "ball" => Collider::ball(h.x), "capsule" => Collider::capsule_y((h.y - h.x).max(0.0), h.x), _ => Collider::cuboid(h.x, h.y) };
            surface(w, e, p, c);
        }, clear_collider);
    }
}
