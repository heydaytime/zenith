use glam::Vec2;

pub const MAX_POINTERS: usize = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerKind {
    #[default]
    Mouse,
    Touch,
    Pen,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pointer {
    pub id: i32,
    pub kind: PointerKind,
    pub position: Vec2,
    pub delta: Vec2,
    pub buttons: u32,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Key {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Space,
    Enter,
    Escape,
    Tab,
    Backspace,
    Shift,
    Control,
    Alt,
    Plus,
    Minus,
}

const LETTERS: [Key; 26] = [
    Key::A,
    Key::B,
    Key::C,
    Key::D,
    Key::E,
    Key::F,
    Key::G,
    Key::H,
    Key::I,
    Key::J,
    Key::K,
    Key::L,
    Key::M,
    Key::N,
    Key::O,
    Key::P,
    Key::Q,
    Key::R,
    Key::S,
    Key::T,
    Key::U,
    Key::V,
    Key::W,
    Key::X,
    Key::Y,
    Key::Z,
];

const DIGITS: [Key; 10] = [
    Key::Digit0,
    Key::Digit1,
    Key::Digit2,
    Key::Digit3,
    Key::Digit4,
    Key::Digit5,
    Key::Digit6,
    Key::Digit7,
    Key::Digit8,
    Key::Digit9,
];

impl Key {
    pub fn from_code(code: &str) -> Option<Self> {
        if let Some(letter) = code.strip_prefix("Key") {
            return single_index(letter, b'A').and_then(|index| LETTERS.get(index).copied());
        }
        if let Some(digit) = code.strip_prefix("Digit") {
            return single_index(digit, b'0').and_then(|index| DIGITS.get(index).copied());
        }
        match code {
            "ArrowUp" => Some(Self::ArrowUp),
            "ArrowDown" => Some(Self::ArrowDown),
            "ArrowLeft" => Some(Self::ArrowLeft),
            "ArrowRight" => Some(Self::ArrowRight),
            "Space" => Some(Self::Space),
            "Enter" => Some(Self::Enter),
            "Escape" => Some(Self::Escape),
            "Tab" => Some(Self::Tab),
            "Backspace" => Some(Self::Backspace),
            "ShiftLeft" | "ShiftRight" => Some(Self::Shift),
            "ControlLeft" | "ControlRight" => Some(Self::Control),
            "AltLeft" | "AltRight" => Some(Self::Alt),
            "Equal" | "NumpadAdd" => Some(Self::Plus),
            "Minus" | "NumpadSubtract" => Some(Self::Minus),
            _ => None,
        }
    }

    const fn bit(self) -> u64 {
        1 << (self as u8)
    }
}

fn single_index(text: &str, base: u8) -> Option<usize> {
    match text.as_bytes() {
        [byte] => byte.checked_sub(base).map(usize::from),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct InputState {
    pointers: [Pointer; MAX_POINTERS],
    wheel: f32,
    pinch: f32,
    keys_down: u64,
    keys_pressed: u64,
}

impl Default for InputState {
    fn default() -> Self {
        Self {
            pointers: [Pointer::default(); MAX_POINTERS],
            wheel: 0.0,
            pinch: 1.0,
            keys_down: 0,
            keys_pressed: 0,
        }
    }
}

impl InputState {
    pub fn pointer_down(&mut self, id: i32, kind: PointerKind, position: Vec2, buttons: u32) {
        let slot = self
            .pointers
            .iter()
            .position(|pointer| pointer.active && pointer.id == id)
            .or_else(|| self.pointers.iter().position(|pointer| !pointer.active));
        if let Some(slot) = slot {
            self.pointers[slot] = Pointer {
                id,
                kind,
                position,
                delta: Vec2::ZERO,
                buttons,
                active: true,
            };
        }
    }

    pub fn pointer_move(&mut self, id: i32, position: Vec2, buttons: u32) {
        let spread_before = self.two_pointer_spread();
        if let Some(pointer) = self.active_mut(id) {
            pointer.delta += position - pointer.position;
            pointer.position = position;
            pointer.buttons = buttons;
        }
        if let (Some(before), Some(after)) = (spread_before, self.two_pointer_spread())
            && before > 1.0
        {
            self.pinch *= after / before;
        }
    }

    pub fn pointer_up(&mut self, id: i32) {
        if let Some(pointer) = self.active_mut(id) {
            pointer.active = false;
            pointer.buttons = 0;
        }
    }

    pub fn wheel(&mut self, delta: f32) {
        self.wheel += delta;
    }

    pub fn pinch_by(&mut self, factor: f32) {
        self.pinch *= factor;
    }

    pub fn key_down(&mut self, key: Key) {
        if self.keys_down & key.bit() == 0 {
            self.keys_pressed |= key.bit();
        }
        self.keys_down |= key.bit();
    }

    pub fn key_up(&mut self, key: Key) {
        self.keys_down &= !key.bit();
    }

    pub fn release_all(&mut self) {
        for pointer in &mut self.pointers {
            pointer.active = false;
        }
        self.keys_down = 0;
    }

    pub fn end_frame(&mut self) {
        for pointer in &mut self.pointers {
            pointer.delta = Vec2::ZERO;
        }
        self.wheel = 0.0;
        self.pinch = 1.0;
        self.keys_pressed = 0;
    }

    pub fn active_pointers(&self) -> impl Iterator<Item = &Pointer> {
        self.pointers.iter().filter(|pointer| pointer.active)
    }

    pub fn active_count(&self) -> usize {
        self.active_pointers().count()
    }

    pub fn drag_delta(&self) -> Vec2 {
        let mut active = self.active_pointers();
        match (active.next(), active.next()) {
            (Some(pointer), None) if pointer.buttons != 0 || pointer.kind == PointerKind::Touch => {
                pointer.delta
            }
            _ => Vec2::ZERO,
        }
    }

    pub fn wheel_delta(&self) -> f32 {
        self.wheel
    }

    pub fn pinch_ratio(&self) -> f32 {
        self.pinch
    }

    pub fn is_down(&self, key: Key) -> bool {
        self.keys_down & key.bit() != 0
    }

    pub fn was_pressed(&self, key: Key) -> bool {
        self.keys_pressed & key.bit() != 0
    }

    fn active_mut(&mut self, id: i32) -> Option<&mut Pointer> {
        self.pointers
            .iter_mut()
            .find(|pointer| pointer.active && pointer.id == id)
    }

    fn two_pointer_spread(&self) -> Option<f32> {
        let mut active = self.active_pointers();
        match (active.next(), active.next(), active.next()) {
            (Some(a), Some(b), None) => Some(a.position.distance(b.position)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_codes_map_to_keys() {
        assert_eq!(Key::from_code("KeyW"), Some(Key::W));
        assert_eq!(Key::from_code("Digit3"), Some(Key::Digit3));
        assert_eq!(Key::from_code("ShiftRight"), Some(Key::Shift));
        assert_eq!(Key::from_code("KeyWW"), None);
        assert_eq!(Key::from_code("F13"), None);
        assert_eq!(Key::from_code("Equal"), Some(Key::Plus));
        assert_eq!(Key::from_code("NumpadSubtract"), Some(Key::Minus));
    }

    #[test]
    fn pressed_is_edge_triggered() {
        let mut input = InputState::default();
        input.key_down(Key::Digit1);
        assert!(input.was_pressed(Key::Digit1));
        input.end_frame();
        input.key_down(Key::Digit1);
        assert!(!input.was_pressed(Key::Digit1));
        assert!(input.is_down(Key::Digit1));
    }

    #[test]
    fn two_pointers_produce_a_pinch_ratio() {
        let mut input = InputState::default();
        input.pointer_down(1, PointerKind::Touch, Vec2::new(0.0, 0.0), 1);
        input.pointer_down(2, PointerKind::Touch, Vec2::new(100.0, 0.0), 1);
        input.pointer_move(2, Vec2::new(200.0, 0.0), 1);
        assert!((input.pinch_ratio() - 2.0).abs() < 1e-6);
        assert_eq!(input.drag_delta(), Vec2::ZERO);
    }

    #[test]
    fn single_drag_reports_delta() {
        let mut input = InputState::default();
        input.pointer_down(7, PointerKind::Mouse, Vec2::new(10.0, 10.0), 1);
        input.pointer_move(7, Vec2::new(14.0, 7.0), 1);
        assert_eq!(input.drag_delta(), Vec2::new(4.0, -3.0));
        input.end_frame();
        assert_eq!(input.drag_delta(), Vec2::ZERO);
    }
}
