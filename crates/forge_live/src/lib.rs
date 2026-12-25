//! Связь редактора с работающим сервером игры и учёт экономики.
//!
//! Протокол один для всех: сервер может быть на Forge, C# или чём угодно ещё.
//! Описание команд: `docs/live.md`. Зеркало на C#: `engine/Forge.Live` и `engine/Forge.Economy`.
#[cfg(not(target_arch = "wasm32"))]
pub mod client;
#[cfg(not(target_arch = "wasm32"))]
pub mod door;
pub mod diary;
pub mod economy;

pub const PROTOCOL: &str = "forge.live/1";
/// Ключ короче можно подобрать.
pub const MIN_KEY: usize = 24;
pub const MAX_BODY: usize = 8 << 20;

/// Случайный ключ на один запуск: сервер, поднятый редактором, пускает только его.
pub fn secret() -> String {
    use std::hash::{BuildHasher, Hasher};
    // RandomState берёт зерно у системы.
    (0..4).map(|i| { let mut h = std::collections::hash_map::RandomState::new().build_hasher(); h.write_u64(i); format!("{:016x}", h.finish()) }).collect()
}
