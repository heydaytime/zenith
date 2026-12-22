use winit::event::{ElementState, MouseButton, MouseScrollDelta, Touch, TouchPhase, WindowEvent};
use winit::keyboard::PhysicalKey;
use zenith_core::glam::Vec2;
use zenith_core::input::{InputState, Key, PointerKind};

const MOUSE: i32 = -1;
const WHEEL_LINE_PIXELS: f32 = 60.0;

#[derive(Debug, Default)]
pub(crate) struct Pointing {
    cursor: Vec2,
    buttons: u32,
}

fn bit(button: MouseButton) -> u32 {
    match button {
        MouseButton::Left => 1,
        MouseButton::Right => 2,
        MouseButton::Middle => 4,
        MouseButton::Back => 8,
        MouseButton::Forward => 16,
        MouseButton::Other(_) => 0,
    }
}

pub(crate) fn key(physical: PhysicalKey) -> Option<Key> {
    match physical {
        PhysicalKey::Code(code) => Key::from_code(&format!("{code:?}")),
        PhysicalKey::Unidentified(_) => None,
    }
}

fn touch(input: &mut InputState, touch: &Touch) {
    let id = i32::try_from(touch.id % (i32::MAX as u64)).unwrap_or(0);
    let position = Vec2::new(touch.location.x as f32, touch.location.y as f32);
    match touch.phase {
        TouchPhase::Started => input.pointer_down(id, PointerKind::Touch, position, 1),
        TouchPhase::Moved => input.pointer_move(id, position, 1),
        TouchPhase::Ended | TouchPhase::Cancelled => input.pointer_up(id),
    }
}

impl Pointing {
    pub(crate) fn feed(&mut self, input: &mut InputState, event: &WindowEvent) {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Vec2::new(position.x as f32, position.y as f32);
                input.pointer_move(MOUSE, self.cursor, self.buttons);
            }
            WindowEvent::MouseInput { state, button, .. } => match state {
                ElementState::Pressed => {
                    self.buttons |= bit(*button);
                    input.pointer_down(MOUSE, PointerKind::Mouse, self.cursor, self.buttons);
                }
                ElementState::Released => {
                    self.buttons &= !bit(*button);
                    if self.buttons == 0 {
                        input.pointer_up(MOUSE);
                    } else {
                        input.pointer_move(MOUSE, self.cursor, self.buttons);
                    }
                }
            },
            WindowEvent::MouseWheel { delta, .. } => input.wheel(match delta {
                MouseScrollDelta::LineDelta(_, lines) => -lines * WHEEL_LINE_PIXELS,
                MouseScrollDelta::PixelDelta(pixels) => -pixels.y as f32,
            }),
            WindowEvent::PinchGesture { delta, .. } => input.pinch_by(1.0 + *delta as f32),
            WindowEvent::Touch(event) => touch(input, event),
            WindowEvent::KeyboardInput { event, .. } => {
                if let Some(key) = key(event.physical_key) {
                    match event.state {
                        ElementState::Pressed => input.key_down(key),
                        ElementState::Released => input.key_up(key),
                    }
                }
            }
            WindowEvent::Focused(false) => {
                self.buttons = 0;
                input.release_all();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use winit::keyboard::KeyCode;

    #[test]
    fn window_key_codes_reach_the_engine_as_browser_ones_do() {
        for (code, expected) in [
            (KeyCode::KeyW, Key::W),
            (KeyCode::Digit3, Key::Digit3),
            (KeyCode::ArrowLeft, Key::ArrowLeft),
            (KeyCode::ShiftRight, Key::Shift),
            (KeyCode::Equal, Key::Plus),
        ] {
            assert_eq!(key(PhysicalKey::Code(code)), Some(expected));
        }
        assert_eq!(key(PhysicalKey::Code(KeyCode::F13)), None);
    }
}
