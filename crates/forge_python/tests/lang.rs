use forge_python::*;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct Out(RefCell<Vec<String>>);
impl Host for Out {
    fn print(&self, t: &str) { self.0.borrow_mut().push(t.into()) }
    fn file(&self, _: &str, name: &str) -> Option<Result<(String, String), String>> { (name == "helper").then(|| Ok(("helper.py".into(), "k = 3\ndef twice(x): return x * k - x\n".into()))) }
    fn field(&self, n: &str) -> bool { n == "pos" }
    fn get(&self, _: &mut Vm, id: u64, n: &str) -> R<Option<Value>> { Ok((n == "pos").then(|| [id as f64, 0.0, 0.0].into())) }
    fn set(&self, vm: &mut Vm, id: u64, n: &str, v: &Value) -> R<()> { let s = vm.show(v, true)?; self.print(&format!("{id}.{n} = {s}")); Ok(()) }
    fn call(&self, _: &mut Vm, id: u64, n: &str, a: &Args) -> R { self.print(&format!("{id}.{n}/{}", a.len())); Ok(Value::None) }
}
fn clock() -> f64 { static T: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now); T.elapsed().as_secs_f64() }
fn vm() -> (Vm, Rc<Out>) { let o = Rc::new(Out::default()); (Vm::new(o.clone(), clock), o) }
fn run(code: &str) -> Result<String, String> { let (mut m, o) = vm(); m.load("t.py", code).map_err(|e| e.to_string())?; Ok(o.0.borrow().join("\n")) }
#[track_caller]
fn same(code: &str, want: &str) { match run(code) { Ok(s) => assert_eq!(s, want, "\n{code}"), Err(e) => panic!("{e}\n{code}") } }
#[track_caller]
fn wrong(code: &str, want: &str) { match run(code) { Ok(s) => panic!("прошло: {s}\n{code}"), Err(e) => assert!(e.contains(want), "{e}\n{code}") } }

#[test]
fn numbers_and_text() {
    same("print(7 // -2, 7 % -2, -7 // 2, -7 % 2, 7 / 2, 2 ** 10, 2 ** -1)", "-4 -1 -4 1 3.5 1024 0.5");
    same("print(-7.5 // 2, -7.5 % 2, 1e16, 1e-5, 0.1 + 0.2, 5.0, 1 == 1.0, True + 1)", "-4.0 0.5 1e+16 1e-05 0.30000000000000004 5.0 True 2");
    same("print(round(2.5), round(3.5), round(2.675, 2), round(1250, -2), int('ff', 16), int(' 12 '), float('1e3'))", "2 4 2.67 1200 255 12 1000.0");
    same("x = 1234567.891\nprint(f'{x:,.2f}|{5:03d}|{-5:>6}|{\"a\":^5}|{0.5:.0%}|{255:#x}|{x:.3e}|{1e-7:g}|{x=}')", "1,234,567.89|005|    -5|  a  |50%|0xff|1.235e+06|1e-07|x=1234567.891");
    same("print('%d из %s, %.1f%%' % (3, 'пять', 2.25), '{} {n:>3} {0}'.format(1, n=2))", "3 из пять, 2.2% 1   2 1");
    same("s = 'Привет, мир'\nprint(s[0], s[-3:], s[::-1], len(s), s.find('мир'), s.upper(), s.split(', '), 'и' in s)", "П мир рим ,тевирП 11 8 ПРИВЕТ, МИР ['Привет', 'мир'] True");
    same("print(repr('a\\n\\'b\\''), '\\u0416', r'\\n', 'a' 'b', '-'.join(['x', 'y']), ' a b '.split(), 'a-b-c'.split('-', 1), 'a-b'.partition('-'))", "\"a\\n'b'\" Ж \\n ab x-y ['a', 'b'] ['a', 'b-c'] ('a', '-', 'b')");
    same("print(1 < 2 < 3, 1 < 3 < 2, not 1, 0 or 'да', 5 and 6, None is None, 3 if 0 else 4, ~5, 6 ^ 3, 1 << 5)", "True False False да 6 True 4 -6 5 32");
}
#[test]
fn collections() {
    same("a = [3, 1, 2]\na.sort(reverse=True)\na += [0]\na[1:1]\nprint(a, sorted(a), a[-1], sum(a), max(a), min(a, key=lambda x: -x), a.index(2))", "[3, 2, 1, 0] [0, 1, 2, 3] 0 6 3 3 1");
    same("d = {'b': 1, 'a': 2}\nd['c'] = 3\ndel d['b']\nprint(d, list(d), d.get('z', 0), [k + str(v) for k, v in d.items()], {v: k for k, v in d.items()}, d.pop('a'), 'a' in d)", "{'c': 3} ['a', 'c'] 0 ['a2', 'c3'] {2: 'a', 3: 'c'} 2 False");
    same("a, *b, c = range(5)\nx, y = 1, 2\nx, y = y, x\nprint(a, b, c, x, y, (1,), (), {3, 3}, set())", "0 [1, 2, 3] 4 2 1 (1,) () {3} set()");
    same("print({1, 2} | {3}, {1, 2} & {2}, {1, 2} - {2}, [1, 2] == [1, 2], (1, 2) < (1, 3), [[0] * 2 for _ in range(2)])", "{1, 2, 3} {2} {1} True True [[0, 0], [0, 0]]");
    same("print(list(zip([1, 2], 'ab')), list(enumerate('ab', 1)), list(map(str, [1])), list(reversed([1, 2])), any([0, 1]), all([]))", "[(1, 'a'), (2, 'b')] [(1, 'a'), (2, 'b')] ['1'] [2, 1] True True");
    same("x = 5\nprint([x for x in range(3)], x, [[y * x for y in range(2)] for x in range(2)], sum(i for i in range(4) if i % 2))", "[0, 1, 2] 5 [[0, 0], [0, 1]] 4");
}
#[test]
fn functions_and_classes() {
    same("def f(a, b=2, *c, d=4):\n  return (a, b, c, d)\nprint(f(1), f(1, 3, 5, 6, d=7), f(b=1, a=0))", "(1, 2, (), 4) (1, 3, (5, 6), 7) (0, 1, (), 4)");
    same("def make():\n  n = 0\n  def up():\n    nonlocal n\n    n += 1\n    return n\n  return up\nu = make(); u()\nprint(u(), make()())", "2 1");
    same("fs = [lambda x, i=i: x + i for i in range(3)]\nprint([f(10) for f in fs])\ng = 1\ndef s():\n  global g\n  g = 5\ns()\nprint(g)", "[10, 11, 12]\n5");
    same("class A:\n  k = 1\n  def __init__(self, x=2): self.x = x\n  def show(self): return f'{self.k}:{self.x}'\n  def __add__(self, o): return A(self.x + o.x)\n  def __eq__(self, o): return self.x == o.x\n  def __repr__(self): return f'A({self.x})'\nclass B(A):\n  k = 3\n  def show(self): return super().show() + '!'\nb = B(9)\nprint(b.show(), A() + b, A(9) == b, isinstance(b, A), type(b) is B, [b])", "3:9! A(11) True True True [A(9)]");
    same("def fib(n): return n if n < 2 else fib(n - 1) + fib(n - 2)\nprint(fib(18))\nfor i in range(5):\n  if i == 1: continue\n  if i == 3: break\n  print(i)\nelse:\n  print('нет')\nwhile True:\n  break\n", "2584\n0\n2");
    same("from math import sqrt, pi as p\nimport helper\nprint(sqrt(16), round(p, 3), helper.twice(5), math.floor(2.5) if 0 else 1)", "4.0 3.142 10 1");
    same("import random\nrandom.seed(5)\na = random.random()\nrandom.seed(5)\nprint(a == random.random(), random.randint(3, 3), (n := 4) + n)", "True 3 8");
}
#[test]
fn errors_are_caught_and_located() {
    same("try:\n  [][1]\nexcept (KeyError, IndexError) as e:\n  print('нашли', e)\nfinally:\n  print('всегда')", "нашли номера 1 нет, всего 0\nвсегда");
    same("class My(ValueError): pass\ndef f():\n  try: raise My('ой', 2)\n  finally: print('f')\ntry: f()\nexcept ValueError as e: print(type(e).__name__, e.args)", "f\nMy ('ой', 2)");
    same("def f():\n  try: return 1\n  finally: print('x')\nprint(f())\ntry:\n  try: 1 / 0\n  except ZeroDivisionError: raise\nexcept ArithmeticError: print('ещё раз')", "x\n1\nещё раз");
    wrong("def f(x):\n  return x.y\n\nf(None)", "t.py:2: «x» пусто (None), поля «y» у него нет (AttributeError)\n  из программа, t.py:4");
    wrong("print(a)", "имени «a» нет (NameError)");
    wrong("math.pi", "import math");
    wrong("open('x')", "не видит компьютера");
    wrong("def f():\n  print(x)\n  x = 1\nf()", "ещё не дали значение");
    wrong("'a' + 1", "f-строку");
    wrong("vec(1).x = 2", "не меняется по частям");
    for (code, why) in [("if 1\n  pass", "нужно «:»"), ("x = (1", "скобка не закрыта"), ("def f():\nx = 1", "блок с отступом"), ("  x = 1", "лишний отступ"), ("'abc", "строка не закрыта"), ("yield 1", "«yield»"), ("a = 1 2", "непонятно"), ("break", "вне цикла"), ("f'{'", "не закрыта"), ("@x\ndef f(): pass", "декораторов")] { wrong(code, why); assert!(check(code).is_err()) }
}
#[test]
fn vectors() {
    same("a = vec(1, 2, 2)\nprint(a + vec(1), a * 2, 2 * a, -a, a / 2, a.length(), a.x, a[1], a == vec(1, 2, 2), a.dot(a), vec(1).cross(vec(0, 1)), a.lerp(vec(), 0.5), a.normal().length(), list(a))\nx, y, z = a\na += vec(0, 1, 0)\nprint(a, vec([1, 2, 3]))", "vec(2, 2, 2) vec(2, 4, 4) vec(2, 4, 4) vec(-1, -2, -2) vec(0.5, 1, 1) 3.0 1.0 2.0 True 9.0 vec(0, 0, 1) vec(0.5, 1, 1) 1.0 [1.0, 2.0, 2.0]\nvec(1, 3, 2) vec(1, 2, 3)");
}
#[test]
fn script_reaches_its_entity() {
    let (mut m, o) = vm();
    let f = m.load("t.py", "class S:\n  speed = 3\n  scale = [1, 2]\n  def start(self):\n    self.pos += vec(1)\n    self.speed = 4\n    self.push(1, 2)\n    self.entity.jump()\n    return self.speed").unwrap();
    let Some(Value::Class(c)) = Vm::find(&f, "S") else { panic!() };
    assert_eq!(format!("{:?}", fields(&c)), "[(\"speed\", Number(3)), (\"scale\", Array [Number(1), Number(2)])]");
    let me = m.make(&c, Args::default()).unwrap();
    m.set_attr(&me, &"entity".into(), Value::Handle(7)).unwrap();
    let s = m.attr(&me, "start", None).unwrap();
    assert_eq!(m.call(&s, Args::default()).unwrap().int(), Some(4));
    assert_eq!(o.0.borrow().join(";"), "7.pos = vec(8, 0, 0);7.push/2;7.jump/0");
}
#[test]
fn json_goes_both_ways() {
    let (mut m, _) = vm();
    let j = serde_json::json!({ "at": [1, 2.5, 3], "list": [1, "б", null, true], "in": { "x": 1.5 } });
    let v = m.from_json(&j, true).unwrap();
    let at = m.attr(&v, "at", None).unwrap();
    assert!(matches!(at, Value::Vec(_)));
    assert_eq!(to_json(&v).unwrap(), serde_json::json!({ "at": [1.0, 2.5, 3.0], "list": [1, "б", null, true], "in": { "x": 1.5 } }));
}

/// Всё, чем можно повесить или уронить игру. Ни одно не должно ловиться в try.
#[test]
fn nothing_can_hang_or_crash() {
    for (code, why) in [
        ("while True: pass", "бесконечный цикл"),
        ("while True:\n  try:\n    while True: pass\n  except: pass", "бесконечный цикл"),
        ("def f(): f()\ntry: f()\nexcept: pass", "рекурсия"),
        ("a = 'x'\nwhile True: a += a", "памяти"),
        ("a = [0]\nwhile True: a += a", "памяти"),
        ("a = [0] * 10 ** 12", "памяти"),
        ("'x' * 10 ** 15", "памяти"),
        ("class A:\n  def __add__(self, o): return self + o\nA() + A()", "рекурсия"),
        ("a = ()\nwhile True: a = (a,)", "вложенность"),
    ] { wrong(code, why) }
    // Печать самого себя обрывается многоточием, а не ошибкой.
    let _ = run("class A:\n  def __repr__(self): return repr([self])\nrepr(A())");
    let deep = run("n = 0\ndef f():\n  global n\n  n += 1\n  print(n)\n  if n < 60: f()\nf()").unwrap();
    assert!(deep.ends_with("60"));
    let (mut m, _) = vm();
    m.limits.time = 0.2;
    assert!(m.load("t.py", "sorted(range(10**9))").is_err());
    // Очень длинная цепочка: освобождение не должно уйти в рекурсию.
    same("a = []\nfor i in range(200000): a = [a]\nb = {}\nfor i in range(200000): b = {1: b}\nc = None\nfor i in range(100000):\n  c = lambda c=c: c\nd = a\na = b = c = d = None\nprint('цел')", "цел");
    same("a = []\na.append(a)\nprint(len(repr(a)) < 100, a in a)\nd = {}\nd['d'] = d\nprint('цел')", "True True\nцел");
    assert!(run(&("(".repeat(5000) + "1")).is_err());
    assert!(run(&("1".to_string() + &"+1".repeat(5000))).is_err());
    assert!(run(&"if 1:\n".repeat(100)).is_err());
    assert!(run(&("x = ".to_string() + &"-".repeat(5000) + "1")).is_err());
}

#[test]
fn random_programs_only_fail_politely() {
    let words = ["x", "y", "self", "1", "2.5", "'a'", "0", "-", "+", "*", "**", "//", "%", "(", ")", "[", "]", "{", "}", ":", ",", ".", "=", "==", "<", "+=", ":=", " if ", " else ", " for ", " in ", " and ", " not ", "lambda x: x", "\n", "\n  ", "\n    ", "def f(x, *y): ", "class A: ", "return ", "try:", "except:", "finally:", "raise ", "while x: ", "print(", "len(", "range(9)", "sorted(", "f'{x!r:>{y}}'", "append", "x.y", "vec(1, 2)", "None", "del ", "global x", "nonlocal x", "import math", "super()", "f(1)", "x[1:2]", "str(", ".join(", "zip(", "{x: y}", "; "];
    let mut s = 7u64;
    let mut next = |n: usize| { s ^= s << 13; s ^= s >> 7; s ^= s << 17; (s % n as u64) as usize };
    let (mut good, start) = (0, clock());
    for _ in 0..60_000 {
        let n = 1 + next(25);
        let code: String = "x = [1, 2]\ny = 3\n".chars().chain((0..n).flat_map(|_| words[next(words.len())].chars())).collect();
        let (mut m, _) = vm();
        m.limits.time = 0.02;
        good += m.load("t.py", &code).is_ok() as u32;
        if clock() - start > 20.0 { break }
    }
    assert!(good > 500, "{good}");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn debugger_stops_inside_and_goes_on() {
    use debug::{Ran, run};
    let (mut m, o) = vm();
    let f = m.load("t.py", "k = 2\ndef inner(a):\n  b = a * k\n  return b\ndef go(n):\n  r = inner(n)\n  print(r)\n  return r\n").unwrap();
    m.points.insert("t.py".into(), [4].into());
    let go = Vm::find(&f, "go").unwrap();
    let g = go.clone();
    let Ran::Stopped(p, s) = run(Box::new(m), move |m| m.call(&g, Args::of(vec![Value::Int(5)]))) else { panic!() };
    assert_eq!((s.line, s.vars.len(), s.vars[1].1.as_i64()), (4, 2, Some(10)));
    assert_eq!(s.stack, ["inner, t.py:4", "go, t.py:6"]);
    std::thread::sleep(std::time::Duration::from_millis(1700));
    let Ran::Stopped(p, s) = p.go(Go::Next) else { panic!() };
    assert_eq!(s.line, 7);
    let Ran::Done(m, r) = p.go(Go::On) else { panic!() };
    assert_eq!((r.unwrap().int(), o.0.borrow().len()), (Some(10), 1));
    // Бросить замершую программу можно в любой миг: она выходит сама.
    let Ran::Stopped(p, _) = run(m, move |m| m.call(&go, Args::of(vec![Value::Int(5)]))) else { panic!() };
    drop(p);
    assert_eq!(o.0.borrow().len(), 1);
}
