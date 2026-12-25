//! Отладчик. Программа идёт на своём стеке, поэтому может замереть посреди функции, а игра рисовать дальше.
use crate::value::R;
use crate::vm::{Go, Points, Stop, Vm};
use corosensei::{Coroutine, CoroutineResult, Yielder, stack::DefaultStack};

type Co = Coroutine<Go, Stop, (Box<Vm>, R), DefaultStack>;
pub enum Ran { Done(Box<Vm>, R), Stopped(Paused, Stop) }
/// Замершая программа. Машина внутри неё, поэтому трогать её, пока человек смотрит, никто не может.
pub struct Paused(Option<Co>, Points);

/// Забирает машину и возвращает её, когда вызов кончится.
pub fn run(mut vm: Box<Vm>, act: impl FnOnce(&mut Vm) -> R + 'static) -> Ran {
    let Ok(stack) = DefaultStack::new(vm.limits.stack + (512 << 10)) else { let r = act(&mut vm); return Ran::Done(vm, r) };
    let fresh = vm.fresh.clone();
    let co: Co = Coroutine::with_stack(stack, move |y: &Yielder<Go, Stop>, _| {
        let y: *const Yielder<Go, Stop> = y;
        // SAFETY: замыкание живёт в vm.pause и убирается ниже, до выхода из сопрограммы, а Yielder жив всё это время.
        // Зовут его только изнутри этой же сопрограммы: vm.look работает лишь внутри act.
        vm.pause = Some(Box::new(move |s| unsafe { &*y }.suspend(s)));
        let r = act(&mut vm);
        vm.pause = None;
        (vm, r)
    });
    Paused(Some(co), fresh).go(Go::On)
}
impl Paused {
    /// Новые точки остановки: программа прочтёт их, когда пойдёт дальше.
    pub fn points(&self) -> &Points { &self.1 }
    /// Обрывает программу и отдаёт машину целой.
    pub fn abort(mut self) -> Box<Vm> { let mut co = self.0.take().unwrap(); loop { if let CoroutineResult::Return((vm, _)) = co.resume(Go::Abort) { return vm } } }
    pub fn go(mut self, how: Go) -> Ran {
        let mut co = self.0.take().unwrap();
        match co.resume(how) { CoroutineResult::Yield(s) => Ran::Stopped(Paused(Some(co), self.1.clone()), s), CoroutineResult::Return((vm, r)) => Ran::Done(vm, r) }
    }
}
impl Drop for Paused {
    // Стек нельзя просто выбросить: на нём живые значения. Программа сама выходит с ошибкой, которую не поймать.
    fn drop(&mut self) { if let Some(co) = &mut self.0 { while !co.done() { if let CoroutineResult::Return(_) = co.resume(Go::Abort) { break } } } }
}
