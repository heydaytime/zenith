use zenith_core::glam::{Mat4, Vec3};

use crate::book::{Layout, MAX_SHEETS};
use crate::buried::resting;
use crate::mesh::param;
use crate::shape::PARAM_STEPS;

const VERTICAL: f32 = 1.0 - 1e-5;
const HALF_HEIGHT: f32 = 0.5;
const TABLE_CONTACT: f32 = 1e-4;

pub fn mirror_hidden(layout: &Layout, model: Mat4, eye: Vec3) -> bool {
    let count = layout.count;
    if count == 0 || !(0..count).all(|index| resting(layout, index)) {
        return false;
    }
    let up = model.transform_vector3(Vec3::Z).normalize();
    if up.y.abs() < VERTICAL {
        return false;
    }
    let mut spans = [(0.0_f32, 0.0_f32); MAX_SHEETS];
    let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
    for (shape, span) in layout.sheets[..count].iter().zip(&mut spans) {
        let half = 0.5 * shape.thickness;
        let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
        for step in 0..=PARAM_STEPS {
            let position = shape.point(shape.arc_length(param(step)), 0.0).position;
            left = left.min(position.x);
            right = right.max(position.x);
            low = low.min(position.z - half);
            high = high.max(position.z + half);
        }
        *span = (left, right);
    }
    let spans = &spans[..count];
    let left = spans
        .iter()
        .map(|span| span.0)
        .fold(f32::INFINITY, f32::min);
    let right = spans
        .iter()
        .map(|span| span.1)
        .fold(f32::NEG_INFINITY, f32::max);
    let mut reach = left;
    while let Some(&(_, end)) = spans
        .iter()
        .find(|&&(start, end)| start <= reach && end > reach)
    {
        reach = end;
    }
    if reach < right {
        return false;
    }
    let local = model.inverse().transform_point3(eye);
    let over = (left..=right).contains(&local.x) && local.y.abs() <= HALF_HEIGHT;
    let bottom = model.transform_point3(Vec3::Z * low).y;
    let top = model.transform_point3(Vec3::Z * high).y;
    over && bottom.min(top) >= -TABLE_CONTACT && eye.y > bottom.max(top)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_1_SQRT_2, PI};

    use zenith_core::glam::Quat;

    use super::*;
    use crate::Look;
    use crate::book::Book;

    fn open(turning: Option<f32>) -> (Layout, Look) {
        let mut book = Book {
            leaves: 32,
            cover: PI,
            ..Book::default()
        };
        for pose in &mut book.poses[..16] {
            pose.turn = PI;
        }
        if let Some(turn) = turning {
            book.poses[16].turn = turn;
        }
        let mut layout = Layout::default();
        book.layout_into(&mut layout);
        let look = Look {
            position: Vec3::new(0.375, 0.041_25, 0.0),
            rotation: Quat::from_xyzw(-FRAC_1_SQRT_2, 0.0, 0.0, FRAC_1_SQRT_2),
            ..Look::default()
        };
        (layout, look)
    }

    #[test]
    fn a_flat_book_hides_its_mirror_only_from_above_its_footprint() {
        let (layout, look) = open(None);
        let model = look.model();
        assert!(mirror_hidden(&layout, model, Vec3::new(0.0, 2.7, 0.0)));
        assert!(mirror_hidden(&layout, model, Vec3::new(0.6, 1.2, 0.3)));
        assert!(!mirror_hidden(&layout, model, Vec3::new(1.1, 1.2, 1.4)));
        assert!(!mirror_hidden(&layout, model, Vec3::new(0.0, 0.03, 0.0)));
        let lifted = Look {
            position: Vec3::new(0.375, -0.5, 0.0),
            ..look
        };
        assert!(!mirror_hidden(
            &layout,
            lifted.model(),
            Vec3::new(0.0, 2.7, 0.0)
        ));
        let tilted = Look {
            rotation: Quat::from_rotation_x(-1.2),
            ..look
        };
        assert!(!mirror_hidden(
            &layout,
            tilted.model(),
            Vec3::new(0.0, 2.7, 0.0)
        ));
    }

    #[test]
    fn a_turning_leaf_shows_its_mirror() {
        let (layout, look) = open(Some(1.4));
        assert!(!mirror_hidden(
            &layout,
            look.model(),
            Vec3::new(0.0, 2.7, 0.0)
        ));
    }
}
