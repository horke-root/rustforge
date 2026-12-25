//! Запуск файла без движка: `cargo run -p forge_python --example run файл.py`.
use forge_python::*;
struct Screen;
impl Host for Screen { fn print(&self, t: &str) { println!("{t}") } }
fn main() {
    let file = std::env::args().nth(1).expect("нужен файл");
    let text = std::fs::read_to_string(&file).expect("не читается");
    let mut vm = Vm::new(std::rc::Rc::new(Screen), || std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap().as_secs_f64());
    vm.limits.time = 60.0;
    let t = std::time::Instant::now();
    if let Err(e) = vm.load(&file, &text) { eprintln!("{e}") }
    eprintln!("{:.1} мс", t.elapsed().as_secs_f64() * 1000.0);
}
