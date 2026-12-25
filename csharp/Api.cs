using System.Globalization;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Forge;

/// <summary>Точка или направление. Те же три числа, что в движке.</summary>
public struct Vec(float x, float y = 0, float z = 0) : IEquatable<Vec>
{
    public float X = x, Y = y, Z = z;
    public static Vec operator +(Vec a, Vec b) => new(a.X + b.X, a.Y + b.Y, a.Z + b.Z);
    public static Vec operator -(Vec a, Vec b) => new(a.X - b.X, a.Y - b.Y, a.Z - b.Z);
    public static Vec operator -(Vec a) => new(-a.X, -a.Y, -a.Z);
    public static Vec operator *(Vec a, float k) => new(a.X * k, a.Y * k, a.Z * k);
    public static Vec operator /(Vec a, float k) => new(a.X / k, a.Y / k, a.Z / k);
    public static bool operator ==(Vec a, Vec b) => a.Equals(b);
    public static bool operator !=(Vec a, Vec b) => !a.Equals(b);
    public readonly float Dot(Vec b) => X * b.X + Y * b.Y + Z * b.Z;
    public readonly Vec Cross(Vec b) => new(Y * b.Z - Z * b.Y, Z * b.X - X * b.Z, X * b.Y - Y * b.X);
    public readonly float Length => MathF.Sqrt(Dot(this));
    public readonly Vec Normal => Length is > 0 and var n ? this / n : default;
    public readonly float Distance(Vec b) => (this - b).Length;
    public static Vec Lerp(Vec a, Vec b, float t) => a + (b - a) * t;
    public readonly bool Equals(Vec o) => X == o.X && Y == o.Y && Z == o.Z;
    public override readonly bool Equals(object? o) => o is Vec v && Equals(v);
    public override readonly int GetHashCode() => HashCode.Combine(X, Y, Z);
    public override readonly string ToString() => string.Create(CultureInfo.InvariantCulture, $"({X:0.##}, {Y:0.##}, {Z:0.##})");
}

/// <summary>Предмет мира. Хранить можно сколько угодно: после удаления Alive станет false.</summary>
public sealed record Entity(long Id)
{
    public unsafe Vec Pos
    {
        get { Vec v; return Engine.Native->GetPos(Id, (float*)&v) != 0 ? v : default; }
        set => Engine.Native->SetPos(Id, (float*)&value);
    }
    public Vec Rot { get => Get<Vec>("rot"); set => Engine.Call("rot", Id, value); }
    public Vec Scale { get => Get<Vec>("scale"); set => Engine.Call("scale", Id, value); }
    public Vec Vel { get => Get<Vec>("vel"); set => Engine.Call("vel", Id, value); }
    public Vec Forward => Get<Vec>("forward");
    public Vec WorldPos => Get<Vec>("world_pos");
    public string Name => Get<string>("name") ?? "";
    public bool Alive => Get<bool>("alive");
    public bool Grounded => Get<bool>("grounded");
    /// <summary>Любое действие движка над этой сущностью: Do("push", new Vec(0, 5)).</summary>
    public JsonNode? Do(string action, params object?[] args) => Engine.Call(action, [Id, .. args]);
    /// <summary>Поле компонента: Part("material", "color").</summary>
    public JsonNode? Part(string component, string? field = null) => field is null ? Do("get", component) : Do("get", component)?[field];
    public void Send(string message, object? data = null) => Do("send", message, data);
    public void Remove() => Do("destroy");
    private T? Get<T>(string action) => Engine.As<T>(Engine.Call(action, Id));
}

/// <summary>Основа скрипта. Открытые поля видны в редакторе. Методы Start, Update, Touch и любые другие события вызывает движок.</summary>
public abstract class Behaviour
{
    public Entity Entity { get; internal set; } = null!;
    public virtual void Start() { }
    public virtual void Update(float dt) { }
}

[StructLayout(LayoutKind.Sequential)]
internal unsafe struct NativeApi
{
    public uint Version, Size;
    public delegate* unmanaged<byte*, byte*, byte*> Call;
    public delegate* unmanaged<long, float*, int> GetPos;
    public delegate* unmanaged<long, float*, int> SetPos;
    public delegate* unmanaged<int, byte*, void> Log;
}

/// <summary>Действия движка, которым не нужна сущность. Полный список: справка редактора или инструмент MCP «functions».</summary>
public static unsafe class Engine
{
    internal static NativeApi* Native;
    internal static readonly JsonSerializerOptions Json = new() { Converters = { new VecJson(), new EntityJson() }, IncludeFields = true };

    public static JsonNode? Call(string name, params object?[] args)
    {
        var n = Marshal.StringToCoTaskMemUTF8(name);
        var a = Marshal.StringToCoTaskMemUTF8(JsonSerializer.Serialize(args, Json));
        try
        {
            var r = Marshal.PtrToStringUTF8((nint)Native->Call((byte*)n, (byte*)a)) ?? "null";
            return r.StartsWith('!') ? throw new InvalidOperationException($"{name}: {r[1..]}") : JsonNode.Parse(r);
        }
        finally { Marshal.FreeCoTaskMem(n); Marshal.FreeCoTaskMem(a); }
    }
    public static T? As<T>(JsonNode? n) => n is null ? default : n.Deserialize<T>(Json);

    public static Entity? Find(string name) => As<long?>(Call("find", name)) is { } id ? new(id) : null;
    public static Entity Spawn(object what, Vec? at = null) => new(As<long>(Call("spawn", what, at)));
    public static bool Key(string key) => As<bool>(Call("key", key));
    public static bool Pressed(string key) => As<bool>(Call("pressed", key));
    public static float Axis(string less, string more) => As<float>(Call("axis", less, more));
    public static void Print(object? text) => Write(0, text);
    public static void Error(object? text) => Write(2, text);
    private static void Write(int level, object? text)
    {
        var t = Marshal.StringToCoTaskMemUTF8(text?.ToString() ?? "null");
        Native->Log(level, (byte*)t);
        Marshal.FreeCoTaskMem(t);
    }
}

internal sealed class VecJson : System.Text.Json.Serialization.JsonConverter<Vec>
{
    public override Vec Read(ref Utf8JsonReader r, Type t, JsonSerializerOptions o)
    {
        var a = JsonSerializer.Deserialize<float[]>(ref r)!;
        return new(a.ElementAtOrDefault(0), a.ElementAtOrDefault(1), a.ElementAtOrDefault(2));
    }
    public override void Write(Utf8JsonWriter w, Vec v, JsonSerializerOptions o)
    {
        w.WriteStartArray(); w.WriteNumberValue(v.X); w.WriteNumberValue(v.Y); w.WriteNumberValue(v.Z); w.WriteEndArray();
    }
}
internal sealed class EntityJson : System.Text.Json.Serialization.JsonConverter<Entity>
{
    public override Entity Read(ref Utf8JsonReader r, Type t, JsonSerializerOptions o) => new(r.TokenType == JsonTokenType.Null ? 0 : r.GetInt64());
    public override void Write(Utf8JsonWriter w, Entity v, JsonSerializerOptions o) => w.WriteNumberValue(v.Id);
}
