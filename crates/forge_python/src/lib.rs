//! Python для движка. Свой, а не CPython: ничего не ставить и не поставлять, работает в браузере и на телефоне,
//! заперт целиком и умеет замирать на строке. Тот же язык, что в ОС Dominion (`engine/Forge.Script`).
//!
//! Нет: yield, with, async, match, декораторов, «**kwargs», чужих библиотек.
#[cfg(not(target_arch = "wasm32"))]
pub mod debug;
mod lexer;
mod library;
mod parser;
mod text;
mod value;
mod vm;

pub use lexer::WORDS;
pub use library::names;
pub use value::*;
pub use vm::*;

/// Есть ли в тексте ошибка: строка и описание.
pub fn check(source: &str) -> Result<(), (String, u32)> { parser::parse(source, "", std::rc::Rc::new(Module { name: "".into(), of: Default::default(), open: false })).map(|_| ()) }
