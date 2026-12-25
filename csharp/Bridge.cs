using System.Reflection;
using System.Runtime.InteropServices;
using System.Runtime.Loader;
using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.CodeAnalysis;
using Microsoft.CodeAnalysis.CSharp;

namespace Forge;

/// <summary>Код одного файла. Живёт в своём контексте, поэтому старую версию можно выгрузить.</summary>
internal sealed class Unit(string name) : AssemblyLoadContext(name, isCollectible: true)
{
    public Type Class = null!;
    // Типы движка общие для всех: иначе Behaviour из скрипта был бы «чужим».
    protected override Assembly? Load(AssemblyName n) => n.Name == typeof(Bridge).Assembly.GetName().Name ? typeof(Bridge).Assembly : null;
}

internal sealed class Live(string file, Behaviour script)
{
    public readonly string File = file;
    public Behaviour Script = script;
}

public static unsafe class Bridge
{
    private const BindingFlags Any = BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic;
    private static readonly Dictionary<string, Unit> Units = [];
    private static readonly Dictionary<long, Live> Scripts = [];
    private static readonly Dictionary<(Type, string), MethodInfo?> Methods = [];
    private static long _next;
    [ThreadStatic] private static nint _answer;

    [StructLayout(LayoutKind.Sequential)]
    public struct Table
    {
        public delegate* unmanaged<byte*, byte*, byte*> Load;
        public delegate* unmanaged<byte*, long, byte*, byte*> Create;
        public delegate* unmanaged<long, byte*, byte*, byte*> Event;
        public delegate* unmanaged<long, float, byte*> Update;
        public delegate* unmanaged<long, void> Drop;
        public delegate* unmanaged<byte*, byte*> Fields;
    }

    [UnmanagedCallersOnly]
    public static int Start(nint api, Table* t)
    {
        Engine.Native = (NativeApi*)api;
        *t = new() { Load = &Load, Create = &Create, Event = &Event, Update = &Update, Drop = &Drop, Fields = &Fields };
        return 1;
    }

    private static string Text(byte* p) => Marshal.PtrToStringUTF8((nint)p) ?? "";
    private static byte* Answer(string s)
    {
        Marshal.FreeCoTaskMem(_answer);
        _answer = Marshal.StringToCoTaskMemUTF8(s);
        return (byte*)_answer;
    }
    /// <summary>Исключение из скрипта не должно уронить движок: оно уходит в консоль со строкой.</summary>
    private static byte* Safe(Func<string?> f)
    {
        try { return f() is { } s ? Answer(s) : null; }
        catch (Exception e) { return Fail(e); }
    }
    private static byte* Fail(Exception e)
    {
        while (e is TargetInvocationException { InnerException: { } i }) e = i;
        // Строка нужна из скрипта, а не из самого моста.
        var at = e.StackTrace?.Split('\n').FirstOrDefault(l => l.Contains(":line ") && !l.Contains("Forge.Bridge"))?.Trim();
        return Answer("!" + e.Message + (at is null ? "" : "\n" + at));
    }

    [UnmanagedCallersOnly]
    private static byte* Load(byte* file, byte* path) { var (f, p) = (Text(file), Text(path)); return Safe(() => { Compile(f, p); return null; }); }

    private static void Compile(string file, string path)
    {
        const string head = "global using System; global using System.Collections.Generic; global using System.Linq; global using Forge;";
        var parse = new CSharpParseOptions(LanguageVersion.Latest);
        var code = Microsoft.CodeAnalysis.Text.SourceText.From(File.ReadAllText(path), System.Text.Encoding.UTF8);
        var refs = ((string?)AppContext.GetData("TRUSTED_PLATFORM_ASSEMBLIES") ?? "").Split(Path.PathSeparator, StringSplitOptions.RemoveEmptyEntries)
            .Where(File.Exists).Append(typeof(Bridge).Assembly.Location).Distinct().Select(p => MetadataReference.CreateFromFile(p));
        var made = CSharpCompilation.Create($"{Path.GetFileNameWithoutExtension(file)}-{Guid.NewGuid():N}",
            [CSharpSyntaxTree.ParseText(head, parse), CSharpSyntaxTree.ParseText(code, parse, path: file)], refs,
            new CSharpCompilationOptions(OutputKind.DynamicallyLinkedLibrary, optimizationLevel: OptimizationLevel.Release, nullableContextOptions: NullableContextOptions.Enable));
        using var dll = new MemoryStream(); using var pdb = new MemoryStream();
        var r = made.Emit(dll, pdb);
        if (!r.Success)
            throw new InvalidOperationException(string.Join("\n", r.Diagnostics.Where(d => d.Severity == DiagnosticSeverity.Error).Take(5)
                .Select(d => $"{file}:{d.Location.GetLineSpan().StartLinePosition.Line + 1}: {d.GetMessage()}")));
        dll.Position = pdb.Position = 0;
        var unit = new Unit(file);
        unit.Class = unit.LoadFromStream(dll, pdb).GetTypes().FirstOrDefault(t => !t.IsAbstract && t.IsSubclassOf(typeof(Behaviour)))
            ?? throw new InvalidOperationException($"{file}: нет класса, унаследованного от Behaviour");
        var old = Units.GetValueOrDefault(file);
        Units[file] = unit;
        foreach (var l in Scripts.Values.Where(l => l.File == file)) l.Script = Move(l.Script, unit.Class);
        foreach (var k in Methods.Keys.Where(k => k.Item1.Assembly != unit.Class.Assembly && k.Item1.Name == unit.Class.Name).ToArray()) Methods.Remove(k);
        old?.Unload();
    }
    /// <summary>Новый код, прежнее состояние: поля с тем же именем и видом переезжают.</summary>
    private static Behaviour Move(Behaviour old, Type to)
    {
        var made = (Behaviour)Activator.CreateInstance(to)!;
        made.Entity = old.Entity;
        foreach (var f in to.GetFields(Any))
            if (old.GetType().GetField(f.Name, Any) is { } was && f.FieldType.IsAssignableFrom(was.FieldType)) f.SetValue(made, was.GetValue(old));
        return made;
    }

    [UnmanagedCallersOnly]
    private static byte* Create(byte* file, long entity, byte* args)
    {
        var (f, a) = (Text(file), Text(args));
        return Safe(() =>
        {
            var type = Units[f].Class;
            var s = (Behaviour)Activator.CreateInstance(type)!;
            s.Entity = new(entity);
            foreach (var (k, v) in JsonNode.Parse(a) as JsonObject ?? [])
                if (type.GetField(k) is { } field && v is not null) field.SetValue(s, v.Deserialize(field.FieldType, Engine.Json));
            Scripts[++_next] = new(f, s);
            return _next.ToString();
        });
    }

    [UnmanagedCallersOnly]
    private static byte* Event(long id, byte* name, byte* arg)
    {
        var (n, a) = (Text(name), Text(arg));
        return Safe(() =>
        {
            if (!Scripts.TryGetValue(id, out var l)) return null;
            var t = l.Script.GetType();
            // touch и Touch: одно и то же событие.
            if (!Methods.TryGetValue((t, n), out var m))
                Methods[(t, n)] = m = t.GetMethods(Any).FirstOrDefault(m => m.Name.Equals(n.Replace("_", ""), StringComparison.OrdinalIgnoreCase) && m.GetParameters().Length < 2 && m.DeclaringType != typeof(object));
            if (m is null) return null;
            var p = m.GetParameters();
            var r = m.Invoke(l.Script, p.Length == 0 ? [] : [JsonSerializer.Deserialize(a, p[0].ParameterType, Engine.Json)]);
            return r is null ? null : JsonSerializer.Serialize(r, Engine.Json);
        });
    }

    [UnmanagedCallersOnly]
    private static byte* Update(long id, float dt)
    {
        // Самый частый вызов: без JSON и без поиска по имени.
        try { if (Scripts.TryGetValue(id, out var l)) l.Script.Update(dt); return null; }
        catch (Exception e) { return Fail(e); }
    }

    [UnmanagedCallersOnly]
    private static void Drop(long id) => Scripts.Remove(id);

    [UnmanagedCallersOnly]
    private static byte* Fields(byte* file)
    {
        var f = Text(file);
        return Safe(() =>
        {
            var type = Units[f].Class;
            var o = Activator.CreateInstance(type);
            return new JsonObject(type.GetFields(BindingFlags.Instance | BindingFlags.Public | BindingFlags.DeclaredOnly).Select(x => KeyValuePair.Create(x.Name, JsonSerializer.SerializeToNode(x.GetValue(o), x.FieldType, Engine.Json)))).ToJsonString();
        });
    }
}
