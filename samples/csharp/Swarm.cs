/// <summary>Цель летит по восьмёрке, рой догоняет её и не слипается.</summary>
public class Swarm : Behaviour
{
    // Открытые поля видны в редакторе.
    public int Count = 60;
    public float Speed = 9, Space = 1.4f;

    private readonly List<(Entity Body, Vec Vel)> _all = [];
    private float _time;

    public override void Start()
    {
        var rnd = new Random(7);
        float Next() => rnd.NextSingle() * 16 - 8;
        for (var i = 0; i < Count; i++)
            _all.Add((Engine.Spawn(new
            {
                transform = new { rotation = new Vec(0, Next() * 20, 0) },
                mesh = new { shape = "cone", size = new Vec(0.3f, 0.7f, 0.3f) },
                material = new { color = i % 3 == 0 ? "#4AA3FF" : "#7BD88F", metallic = 0.4f },
            }, new Vec(Next(), Next() / 3, Next())), default));
    }

    public override void Update(float dt)
    {
        _time += dt;
        Entity.Pos = new Vec(MathF.Sin(_time * 0.8f) * 9, MathF.Sin(_time * 1.7f) * 1.5f, MathF.Sin(_time * 1.6f) * 4);
        var places = _all.ConvertAll(b => b.Body.Pos);
        for (var i = 0; i < _all.Count; i++)
        {
            var pull = (Entity.Pos - places[i]).Normal * Speed;
            foreach (var other in places)
                if (places[i] - other is var away && away.Length is > 0 and var d && d < Space) pull += away / d * (Space - d) * Speed * 3;
            var vel = Vec.Lerp(_all[i].Vel, pull, MathF.Min(1, dt * 2.5f));
            _all[i] = (_all[i].Body, vel);
            _all[i].Body.Pos = places[i] + vel * dt;
        }
    }
}
