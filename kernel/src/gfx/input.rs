//! Input stub.
#![allow(clippy::all)]
#[derive(Debug, Clone, Copy, Default)]
pub struct KeyboardState { pub shift: bool, pub ctrl: bool, pub alt: bool }
impl KeyboardState {
    pub const fn new() -> Self { Self { shift: false, ctrl: false, alt: false } }
    pub fn feed(&mut self, _sc: u8) -> Option<u8> { None }
}
