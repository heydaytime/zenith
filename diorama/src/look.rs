use zenith_core::glam::{UVec2, Vec2};
use zenith_core::{ZenithError, wgpu};

use crate::slots::MAX_PICTURES;

pub const MAX_SHEETS: usize = 512;
pub const SHEET_VALUES: usize = 34;
const DEPTH_UNIT: f32 = 240.0;
const EYE_DISTANCE: f32 = 2600.0;
const TILT_SHARE: f32 = 0.15;
const LEAN_IN: f32 = 380.0;
const LAMP_FALL: Vec2 = Vec2::new(0.42, 0.9);
const LAMP_SWING: f32 = 5.0;
const MAX_TURN: f32 = 0.35;
const STAGE_VALUES: &str =
    "scene focus x, y, width, height, then ink, shade and mote colours, then glow x, y, radius";
const SHEETS_VALUES: &str =
    "at most 512 sheets of 34 finite numbers, the picture slot in 0-63 and the blend in 0-2 last";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Blend {
    #[default]
    Over,
    Multiply,
    Screen,
}

impl Blend {
    pub const ALL: [Self; 3] = [Self::Over, Self::Multiply, Self::Screen];

    pub fn state(self) -> wgpu::BlendState {
        let over = wgpu::BlendComponent::OVER;
        let color = match self {
            Self::Over => over,
            Self::Multiply => wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Dst,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            Self::Screen => wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrc,
                operation: wgpu::BlendOperation::Add,
            },
        };
        wgpu::BlendState { color, alpha: over }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Draw {
    pub picture: u32,
    pub blend: Blend,
    pub shadowed: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SheetGpu {
    pub turn: [f32; 4],
    pub place: [f32; 4],
    pub at: [f32; 4],
    pub picture: [f32; 4],
    pub window: [f32; 4],
    pub mask: [f32; 4],
    pub bleed: [f32; 4],
    pub lifts: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct StageGpu {
    pub view: [f32; 4],
    pub turn: [f32; 4],
    pub lens: [f32; 4],
    pub lamp: [f32; 4],
    pub ink: [f32; 4],
    pub shade: [f32; 4],
    pub mote: [f32; 4],
    pub glow: [f32; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub focus: [f32; 4],
    pub ink: [f32; 3],
    pub shade: [f32; 3],
    pub mote: [f32; 3],
    pub glow: [f32; 3],
    pub turn: Vec2,
    pub dolly: f32,
    pub rack: f32,
    pub clock: f32,
    pub sheets: Vec<SheetGpu>,
    pub draws: Vec<Draw>,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            focus: [0.0, 0.0, 1920.0, 1080.0],
            ink: [0.0; 3],
            shade: [0.0; 3],
            mote: [0.0; 3],
            glow: [0.0; 3],
            turn: Vec2::ZERO,
            dolly: 0.0,
            rack: 0.0,
            clock: 0.0,
            sheets: Vec::with_capacity(MAX_SHEETS),
            draws: Vec::with_capacity(MAX_SHEETS),
        }
    }
}

fn bad(command: &str, expected: &'static str) -> ZenithError {
    ZenithError::BadCommand {
        command: command.to_owned(),
        expected,
    }
}

fn read<const N: usize>(
    command: &str,
    values: &[f32],
    expected: &'static str,
) -> Result<[f32; N], ZenithError> {
    match <[f32; N]>::try_from(values) {
        Ok(read) if read.iter().all(|value| value.is_finite()) => Ok(read),
        _ => Err(bad(command, expected)),
    }
}

impl Look {
    pub fn stage(&mut self, values: &[f32]) -> Result<bool, ZenithError> {
        let [
            x,
            y,
            width,
            height,
            ink_r,
            ink_g,
            ink_b,
            shade_r,
            shade_g,
            shade_b,
            mote_r,
            mote_g,
            mote_b,
            glow_x,
            glow_y,
            glow_radius,
        ] = read("stage", values, STAGE_VALUES)?;
        if width <= 0.0 || height <= 0.0 || glow_radius < 0.0 {
            return Err(bad("stage", STAGE_VALUES));
        }
        let before = (self.focus, self.ink, self.shade, self.mote, self.glow);
        self.focus = [x, y, width, height];
        self.ink = [ink_r, ink_g, ink_b];
        self.shade = [shade_r, shade_g, shade_b];
        self.mote = [mote_r, mote_g, mote_b];
        self.glow = [glow_x, glow_y, glow_radius];
        Ok(before != (self.focus, self.ink, self.shade, self.mote, self.glow))
    }

    pub fn look(&mut self, values: &[f32]) -> Result<bool, ZenithError> {
        let [yaw, pitch, dolly, rack, clock] = read(
            "look",
            values,
            "yaw and pitch in radians, dolly in scene pixels, rack in scene pixels of blur, and the clock in seconds",
        )?;
        let before = (self.turn, self.dolly, self.rack, self.clock);
        self.turn = Vec2::new(yaw, pitch).clamp(Vec2::splat(-MAX_TURN), Vec2::splat(MAX_TURN));
        self.dolly = dolly.clamp(-0.5 * EYE_DISTANCE, 0.5 * EYE_DISTANCE);
        self.rack = rack.max(0.0);
        self.clock = clock;
        Ok(before != (self.turn, self.dolly, self.rack, self.clock))
    }

    pub fn sheets(&mut self, values: &[f32]) -> Result<bool, ZenithError> {
        let (sheets, rest) = values.as_chunks::<SHEET_VALUES>();
        if !rest.is_empty()
            || sheets.len() > MAX_SHEETS
            || !values.iter().all(|value| value.is_finite())
            || !sheets.iter().all(|sheet| {
                (0.0..MAX_PICTURES as f32).contains(&sheet[SHEET_VALUES - 2])
                    && (0.0..Blend::ALL.len() as f32).contains(&sheet[SHEET_VALUES - 1])
            })
        {
            return Err(bad("sheets", SHEETS_VALUES));
        }
        let mut changed = self.sheets.len() != sheets.len();
        self.sheets.resize(sheets.len(), SheetGpu::default());
        self.draws.resize(sheets.len(), Draw::default());
        for (index, values) in sheets.iter().enumerate() {
            let sheet: SheetGpu =
                bytemuck::pod_read_unaligned(bytemuck::cast_slice(&values[..SHEET_VALUES - 2]));
            let draw = Draw {
                picture: values[SHEET_VALUES - 2] as u32,
                blend: Blend::ALL[values[SHEET_VALUES - 1] as usize],
                shadowed: sheet.lifts[1] > 0.0,
            };
            changed |= self.sheets[index] != sheet || self.draws[index] != draw;
            self.sheets[index] = sheet;
            self.draws[index] = draw;
        }
        Ok(changed)
    }

    pub fn uniform(&self, extent: UVec2) -> StageGpu {
        let [x, y, width, height] = self.focus;
        let size = extent.max(UVec2::ONE).as_vec2();
        let pixels = (size.x / width).max(size.y / height);
        let tilt = self.turn * TILT_SHARE;
        let shift = self.turn * (1.0 - TILT_SHARE);
        let lamp = LAMP_FALL + self.turn * LAMP_SWING;
        let [ink_r, ink_g, ink_b] = self.ink;
        let [shade_r, shade_g, shade_b] = self.shade;
        let [mote_r, mote_g, mote_b] = self.mote;
        let [glow_x, glow_y, glow_radius] = self.glow;
        StageGpu {
            view: [
                2.0 * pixels / size.x,
                2.0 * pixels / size.y,
                x + 0.5 * width,
                y + 0.5 * height,
            ],
            turn: [tilt.x, tilt.y, shift.x, shift.y],
            lens: [
                DEPTH_UNIT,
                EYE_DISTANCE,
                self.dolly + LEAN_IN * self.turn.length(),
                self.rack,
            ],
            lamp: [lamp.x, lamp.y, pixels, self.clock],
            ink: [ink_r, ink_g, ink_b, 1.0],
            shade: [shade_r, shade_g, shade_b, 1.0],
            mote: [mote_r, mote_g, mote_b, 1.0],
            glow: [glow_x, glow_y, glow_radius, 0.0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(picture: f32, blend: f32) -> [f32; SHEET_VALUES] {
        let mut values = [0.0; SHEET_VALUES];
        values[SHEET_VALUES - 2] = picture;
        values[SHEET_VALUES - 1] = blend;
        values
    }

    #[test]
    fn a_repeated_command_changes_nothing() {
        let mut look = Look::default();
        let two = [sheet(0.0, 0.0), sheet(3.0, 2.0)].concat();
        assert!(look.sheets(&two).unwrap());
        assert!(!look.sheets(&two).unwrap());
        assert_eq!(look.draws[1].blend, Blend::Screen);
        assert_eq!(look.draws[1].picture, 3);
        assert!(look.sheets(&two[..SHEET_VALUES]).unwrap());
        assert!(look.look(&[0.1, 0.0, 0.0, 0.0, 1.0]).unwrap());
        assert!(!look.look(&[0.1, 0.0, 0.0, 0.0, 1.0]).unwrap());
    }

    #[test]
    fn malformed_sheets_are_refused_whole() {
        let mut look = Look::default();
        for bad in [
            &sheet(0.0, 0.0)[1..],
            &sheet(64.0, 0.0)[..],
            &sheet(0.0, 3.0)[..],
            &sheet(-1.0, 0.0)[..],
            &[f32::NAN; SHEET_VALUES][..],
            &vec![0.0; SHEET_VALUES * (MAX_SHEETS + 1)][..],
        ] {
            assert!(look.sheets(bad).is_err());
            assert_eq!(look.sheets, []);
        }
        assert!(look.stage(&[0.0; 16]).is_err());
        assert!(look.look(&[0.0; 4]).is_err());
    }

    #[test]
    fn the_focus_covers_the_frame_from_its_centre() {
        let look = Look {
            focus: [768.0, 0.0, 1152.0, 1080.0],
            ..Look::default()
        };
        let wide = look.uniform(UVec2::new(1600, 900));
        assert_eq!(wide.view[2..], [1344.0, 540.0]);
        assert_eq!(wide.lamp[2], 1600.0 / 1152.0);
        let tall = look.uniform(UVec2::new(600, 900));
        assert_eq!(tall.lamp[2], 900.0 / 1080.0);
    }
}
