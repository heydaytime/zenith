use zenith_core::ZenithError;
use zenith_core::camera::{Camera, Lens};
use zenith_core::glam::{Mat3, Quat, UVec2, Vec2, Vec3};

use crate::slots::MAX_CASES;

pub const MAX_VOLUMES: usize = 64;
pub const VOLUME_VALUES: usize = 31;
pub const MATERIALS: usize = 7;
const MAX_REACH: f32 = 64.0;
const STAGE_VALUES: &str = "the view's width and height, the height of a book, the distance of the eye and the middle of the row, all in the page's pixels, then the light of the page in 0-1 and the strength of the floor's shadow";
const VOLUME_WORDS: &str = "at most 64 volumes of 31 finite numbers: slot 0-47, x, y, z, yaw, pitch, roll, size, the stretch of its boards, thickness 0.04-0.4, round, material 0-6, gilt, spine and boards shown 0-1, light, then the cloth, lining, two threads and edges as linear colours";

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct VolumeGpu {
    pub right: [f32; 4],
    pub up: [f32; 4],
    pub toward: [f32; 4],
    pub origin: [f32; 4],
    pub cloth: [f32; 4],
    pub lining: [f32; 4],
    pub threads: [[f32; 4]; 2],
    pub edges: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct StageGpu {
    pub counts: [f32; 4],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Draw {
    pub slot: u32,
    pub material: u32,
    pub round: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    view: Vec2,
    book: f32,
    eye: f32,
    middle: Vec2,
    day: f32,
    floor: f32,
    pub volumes: Vec<VolumeGpu>,
    pub draws: Vec<Draw>,
}

impl Default for Row {
    fn default() -> Self {
        Self {
            view: Vec2::new(1512.0, 860.0),
            book: 600.0,
            eye: 2200.0,
            middle: Vec2::new(756.0, 430.0),
            day: 0.0,
            floor: 1.0,
            volumes: Vec::with_capacity(MAX_VOLUMES),
            draws: Vec::with_capacity(MAX_VOLUMES),
        }
    }
}

fn bad(command: &str, expected: &'static str) -> ZenithError {
    ZenithError::BadCommand {
        command: command.to_owned(),
        expected,
    }
}

fn volume(values: &[f32; VOLUME_VALUES]) -> Option<(VolumeGpu, Draw)> {
    let &[
        slot,
        x,
        y,
        z,
        yaw,
        pitch,
        roll,
        size,
        stretch,
        thickness,
        round,
        material,
        gilt,
        spine,
        boards,
        light,
        ref colours @ ..,
    ] = values;
    let sound = values.iter().all(|value| value.is_finite())
        && (0.0..MAX_CASES as f32).contains(&slot)
        && (0.0..MATERIALS as f32).contains(&material)
        && (0.04..=0.4).contains(&thickness)
        && [x, y, z].iter().all(|reach| reach.abs() <= MAX_REACH)
        && size > 0.0
        && (0.5..=2.0).contains(&stretch);
    if !sound {
        return None;
    }
    let turn = Mat3::from_quat(
        Quat::from_rotation_z(roll) * Quat::from_rotation_x(pitch) * Quat::from_rotation_y(yaw),
    ) * size;
    let (colours, _) = colours.as_chunks::<3>();
    let colour = |index: usize, last: f32| {
        let [red, green, blue] = colours[index];
        [red, green, blue, last]
    };
    let with = |axis: Vec3, last: f32| [axis.x, axis.y, axis.z, last];
    Some((
        VolumeGpu {
            right: with(turn.x_axis, 0.5 * thickness),
            up: with(turn.y_axis, spine),
            toward: with(turn.z_axis * stretch, boards),
            origin: [x, y, z, size],
            cloth: colour(0, material),
            lining: colour(1, light),
            threads: [colour(2, round), colour(3, 0.0)],
            edges: colour(4, gilt),
        },
        Draw {
            slot: slot as u32,
            material: material as u32,
            round: round > 0.5,
        },
    ))
}

impl Row {
    pub fn stage(&mut self, values: &[f32]) -> Result<bool, ZenithError> {
        let &[width, height, book, eye, x, y, day, floor] = values else {
            return Err(bad("stage", STAGE_VALUES));
        };
        if !values.iter().all(|value| value.is_finite())
            || [width, height, book, eye].iter().any(|size| *size <= 0.0)
        {
            return Err(bad("stage", STAGE_VALUES));
        }
        let before = (
            self.view,
            self.book,
            self.eye,
            self.middle,
            self.day,
            self.floor,
        );
        self.view = Vec2::new(width, height);
        self.book = book;
        self.eye = eye;
        self.middle = Vec2::new(x, y);
        self.day = day.clamp(0.0, 1.0);
        self.floor = floor.clamp(0.0, 1.0);
        Ok(before
            != (
                self.view,
                self.book,
                self.eye,
                self.middle,
                self.day,
                self.floor,
            ))
    }

    pub fn volumes(&mut self, values: &[f32]) -> Result<bool, ZenithError> {
        let (rows, rest) = values.as_chunks::<VOLUME_VALUES>();
        if !rest.is_empty()
            || rows.len() > MAX_VOLUMES
            || rows.iter().any(|row| volume(row).is_none())
        {
            return Err(bad("volumes", VOLUME_WORDS));
        }
        let mut changed = self.volumes.len() != rows.len();
        self.volumes.resize(rows.len(), VolumeGpu::default());
        self.draws.resize(rows.len(), Draw::default());
        for (index, read) in rows.iter().filter_map(volume).enumerate() {
            changed |= (self.volumes[index], self.draws[index]) != read;
            (self.volumes[index], self.draws[index]) = read;
        }
        Ok(changed)
    }

    pub fn camera(&self) -> Camera {
        let shift = Vec2::new(
            2.0 * self.middle.x / self.view.x - 1.0,
            1.0 - 2.0 * self.middle.y / self.view.y,
        );
        Camera {
            position: Vec3::new(0.0, 0.0, self.eye / self.book),
            fov_y: 2.0 * (0.5 * self.view.y / self.eye).atan(),
            lens: Lens::Shifted {
                aspect: self.view.x / self.view.y,
                center: shift,
            },
            ..Camera::default()
        }
    }

    pub fn uniform(&self, extent: UVec2) -> StageGpu {
        StageGpu {
            counts: [
                self.volumes.len() as f32,
                extent.y as f32 / self.view.y * self.book,
                self.day,
                self.floor,
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenith_core::glam::Vec4;

    pub fn book(slot: f32, x: f32) -> [f32; VOLUME_VALUES] {
        let mut values = [0.4; VOLUME_VALUES];
        values[..16].copy_from_slice(&[
            slot, x, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.13, 1.0, 2.0, 0.0, 1.0, 1.0, 1.0,
        ]);
        values
    }

    #[test]
    fn a_book_on_the_plane_of_the_row_stands_at_its_size_on_the_page() {
        let mut row = Row::default();
        row.stage(&[1000.0, 800.0, 500.0, 2000.0, 400.0, 450.0, 0.0, 1.0])
            .unwrap();
        let camera = row.camera();
        let view_projection = camera.projection(UVec2::new(1000, 800)) * camera.view();
        let page = |point: Vec3| {
            let clip = view_projection * Vec4::new(point.x, point.y, point.z, 1.0);
            Vec2::new(
                (clip.x / clip.w + 1.0) * 500.0,
                (1.0 - clip.y / clip.w) * 400.0,
            )
        };
        assert!((page(Vec3::ZERO) - Vec2::new(400.0, 450.0)).length() < 0.01);
        assert!((page(Vec3::new(0.2, 0.5, 0.0)) - Vec2::new(500.0, 200.0)).length() < 0.01);
    }

    #[test]
    fn a_repeated_row_changes_nothing() {
        let mut row = Row::default();
        let two = [book(0.0, -0.2), book(5.0, 0.2)].concat();
        assert!(row.volumes(&two).unwrap());
        assert!(!row.volumes(&two).unwrap());
        assert_eq!(row.draws[1].slot, 5);
        assert!(row.volumes(&two[..VOLUME_VALUES]).unwrap());
    }

    #[test]
    fn malformed_volumes_are_refused_whole() {
        let mut row = Row::default();
        let mut thin = book(0.0, 0.0);
        thin[9] = 0.0;
        for bad in [
            &book(0.0, 0.0)[1..],
            &book(48.0, 0.0)[..],
            &book(0.0, f32::NAN)[..],
            &thin[..],
            &vec![0.5; VOLUME_VALUES * (MAX_VOLUMES + 1)][..],
        ] {
            assert!(row.volumes(bad).is_err());
            assert_eq!(row.volumes, []);
        }
        assert!(row.stage(&[0.0; 8]).is_err());
        assert!(row.stage(&[1.0; 7]).is_err());
    }
}
