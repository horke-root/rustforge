use super::*;

struct Run;
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Body {
    x: f32,
    v: f32,
}
impl Rules for Run {
    type State = Body;
    type Input = f32;
    fn step(&self, s: &mut Body, i: &f32, dt: f32) {
        s.v += (i.clamp(-1.0, 1.0) * 10.0 - s.v) * 5.0 * dt;
        s.x += s.v * dt;
    }
    fn blend(&self, a: &Body, b: &Body, t: f32) -> Body {
        Body { x: a.x + (b.x - a.x) * t, v: a.v + (b.v - a.v) * t }
    }
    fn error(&self, a: &Body, b: &Body) -> f32 {
        (a.x - b.x).abs() / 0.5
    }
}

fn pair(delay: u64, jitter: u64, loss: f64) -> (Sim, Server<Run, Sim>, Client<Run, Sim>) {
    let sim = Sim::new(delay, jitter, loss);
    let server = Server::new(Run, sim.clone(), 7, 60.0, |_, _| Body::default());
    let client = Client::new(Run, sim.peer(2), sim.addr(), 7, "Ким");
    (sim, server, client)
}

#[test]
fn prediction_is_instant_and_agrees_with_the_server() {
    // 100 мс в одну сторону, дрожание и потеря каждого десятого пакета.
    let (sim, mut server, mut client) = pair(6, 2, 0.1);
    let (mut moved_at, mut online_at) = (None, None);
    for t in 0..900 {
        let input = if client.me.is_some() { if (t / 90) % 2 == 0 { 1.0 } else { -0.4 } } else { 0.0 };
        let x = client.me.as_ref().map(|m| m.x);
        client.step(input);
        if online_at.is_none() && x.is_some() {
            online_at = Some(t);
            moved_at = Some(client.me.as_ref().unwrap().x != x.unwrap());
        }
        server.step();
        sim.tick();
    }
    assert!(matches!(client.status, Status::Online(_)));
    assert_eq!(moved_at, Some(true), "свой корабль отвечает в том же тике");
    assert!(client.corrections <= 2, "предсказание сбилось {} раз", client.corrections);
    // Останавливаемся: клиент и сервер должны сойтись.
    for _ in 0..240 { client.step(0.0); server.step(); sim.tick(); }
    let Status::Online(id) = client.status else { panic!() };
    assert!((client.me.unwrap().x - server.entities[&id].x).abs() < 0.05);
}

#[test]
fn shooter_hits_what_they_saw() {
    let (sim, mut server, mut shooter) = pair(6, 0, 0.0);
    let target = server.add(Body { x: 0.0, v: 20.0 });
    let mut seen = 0.0;
    for t in 0..200 {
        server.entities.get_mut(&target).unwrap().x += 20.0 / 60.0;
        if let Some(b) = shooter.view().get(&target) { seen = b.x; }
        // Стреляет в тике 100; сервер получит выстрел через 6 тиков.
        shooter.step(if t == 100 { 0.5 } else { 0.0 });
        let aimed = seen;
        server.step();
        if let Status::Online(id) = shooter.status && t == 106 {
            let past = server.as_seen_by(id)[&target].x;
            let now = server.entities[&target].x;
            assert!((past - (aimed - 2.0)).abs() < 1.2, "в прошлом {past}, стрелок видел около {}", aimed - 2.0);
            assert!(now - past > 3.0, "без компенсации промах: {}", now - past);
            return;
        }
        sim.tick();
    }
    panic!("выстрела не было");
}

#[test]
fn cheats_and_noise_do_not_work() {
    let (sim, mut server, mut client) = pair(0, 0, 0.0);
    for _ in 0..30 { client.step(0.0); server.step(); sim.tick(); }
    let Status::Online(id) = client.status else { panic!() };
    // Ускорение: пять вводов за тик сервера.
    for _ in 0..60 { for _ in 0..5 { client.step(1.0); } server.step(); sim.tick(); }
    assert!(server.entities[&id].x < 10.0, "ускорился: {}", server.entities[&id].x);
    let mut evil = sim.peer(9);
    for i in 0..500u64 { let _ = evil.send(sim.addr(), &mix(i).to_le_bytes()[..(i % 8) as usize]); }
    let _ = evil.send(sim.addr(), &pack(&Msg::<Body, f32>::Prove { game: 7, name: "x".into(), key: 5 }));
    let _ = evil.send(sim.addr(), &pack(&Msg::<Body, f32>::Hello { game: 7, name: "x".into(), pad: vec![] }));
    server.step(); sim.tick();
    assert_eq!(server.players().count(), 1);
    assert!(evil.receive().is_none(), "короткая просьба не получает ответа");
}

#[test]
fn many_entities_fit_into_small_packets_and_real_udp_works() {
    let mut server = Server::new(Run, listen("127.0.0.1:0").unwrap(), 1, 60.0, |_, _| Body::default());
    let addr = server.wire.addr().unwrap();
    for i in 0..500 { server.add(Body { x: i as f32, v: 1.0 }); }
    let mut client = Client::new(Run, listen("127.0.0.1:0").unwrap(), addr, 1, "UDP");
    for _ in 0..200 {
        client.step(1.0);
        server.step();
        std::thread::sleep(std::time::Duration::from_millis(1));
        if client.view().len() == 501 { return; }
    }
    panic!("не всё дошло: {} {:?}", client.view().len(), client.status);
}
