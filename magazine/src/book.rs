use std::f32::consts::{FRAC_PI_2, PI};

use zenith_core::glam::Vec2;

use crate::shape::{PathBuilder, SheetShape};

pub const WIDTH: f32 = 0.75;
pub const MIN_WIDTH: f32 = 0.5;
pub const MAX_WIDTH: f32 = 1.0;
pub const HEIGHT: f32 = 1.0;
pub const MIN_LEAVES: u32 = 2;
pub const MAX_LEAVES: u32 = 64;
pub const DEFAULT_LEAVES: u32 = 16;
pub const MIN_THICKNESS: f32 = 0.01;
pub const MAX_THICKNESS: f32 = 0.2;
pub const DEFAULT_THICKNESS: f32 = 0.0825;
pub const MAX_SKEW: f32 = 1.2;
pub const MAX_SHEETS: usize = MAX_LEAVES as usize + 3;
const DRAPE_REACH: f32 = 2.0;
const MAX_COVER: f32 = 0.003;
const COVER_SHARE: f32 = 0.035;
const MIN_COVER: f32 = 0.0008;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LeafPose {
    pub turn: f32,
    pub bend: f32,
    pub skew: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetKind {
    FrontCover,
    Leaf(u32),
    BackCover,
    Spine,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Book {
    pub width: f32,
    pub thickness: f32,
    pub leaves: u32,
    pub cover: f32,
    pub back: f32,
    pub poses: [LeafPose; MAX_LEAVES as usize],
}

impl Default for Book {
    fn default() -> Self {
        Self {
            width: WIDTH,
            thickness: DEFAULT_THICKNESS,
            leaves: DEFAULT_LEAVES,
            cover: 0.0,
            back: 0.0,
            poses: [LeafPose::default(); MAX_LEAVES as usize],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub sheets: [SheetShape; MAX_SHEETS],
    pub kinds: [SheetKind; MAX_SHEETS],
    pub weights: [f32; MAX_SHEETS],
    pub count: usize,
    pub roll: f32,
    pub cover_thickness: f32,
    pub leaf_thickness: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            sheets: [SheetShape::default(); MAX_SHEETS],
            kinds: [SheetKind::Spine; MAX_SHEETS],
            weights: [0.0; MAX_SHEETS],
            count: 0,
            roll: 0.0,
            cover_thickness: 0.0,
            leaf_thickness: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Pieces {
    items: [(f32, f32); 2],
    count: usize,
}

impl Pieces {
    fn push(&mut self, curvature: f32, length: f32) {
        if length > 0.0
            && let Some(item) = self.items.get_mut(self.count)
        {
            *item = (curvature, length);
            self.count += 1;
        }
    }

    fn total(&self) -> f32 {
        self.items[..self.count]
            .iter()
            .map(|(_, length)| length)
            .sum()
    }

    fn walk(&self, builder: &mut PathBuilder) {
        for &(curvature, length) in &self.items[..self.count] {
            builder.push(curvature, length);
        }
    }
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn blend(right: &Pieces, left: &Pieces, weight: f32, builder: &mut PathBuilder) {
    if weight <= 0.0 {
        right.walk(builder);
        return;
    }
    if weight >= 1.0 {
        left.walk(builder);
        return;
    }
    let end = right.total().max(left.total());
    let boundary = |pieces: &Pieces, index: usize| -> f32 {
        pieces.items[..=index.min(pieces.count.max(1) - 1)]
            .iter()
            .map(|(_, length)| length)
            .sum()
    };
    let curvature = |pieces: &Pieces, index: usize| {
        if index < pieces.count {
            pieces.items[index].0
        } else {
            0.0
        }
    };
    let (mut right_index, mut left_index) = (0, 0);
    let mut s = 0.0;
    while s < end {
        let right_end = if right_index < right.count {
            boundary(right, right_index)
        } else {
            end
        };
        let left_end = if left_index < left.count {
            boundary(left, left_index)
        } else {
            end
        };
        let next = right_end.min(left_end).min(end);
        let k =
            (1.0 - weight) * curvature(right, right_index) + weight * curvature(left, left_index);
        builder.push(k, next - s);
        if right_end <= next {
            right_index += 1;
        }
        if left_end <= next {
            left_index += 1;
        }
        s = next;
    }
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    roll: f32,
    front: Vec2,
    down: Vec2,
    drape: f32,
    reach: f32,
}

impl Frame {
    fn new(width: f32, thickness: f32, cover: f32, roll: f32) -> Self {
        let (sin, cos) = roll.sin_cos();
        let down = Vec2::new(sin, -cos);
        let lift = cover * (1.0 - cos.abs());
        let pivot = Vec2::new(-width * 0.5 + cover, -thickness * 0.5 + lift);
        let front = if roll <= FRAC_PI_2 {
            pivot - thickness * down
        } else {
            pivot - Vec2::new(thickness, 0.0)
        };
        let reach = DRAPE_REACH * thickness;
        Self {
            roll,
            front,
            down,
            drape: (1.0 - cos.abs() * thickness / reach)
                .clamp(-1.0, 1.0)
                .acos(),
            reach,
        }
    }

    fn glue(&self, offset: f32, cover: f32) -> Vec2 {
        self.front + (offset + cover) * self.down
    }

    fn right(&self, radius: f32, weight: f32) -> Pieces {
        let mut pieces = Pieces::default();
        if self.roll <= FRAC_PI_2 {
            pieces.push(-1.0 / radius, radius * self.roll);
        } else {
            let drape = self.drape * smoothstep(0.5, 1.0, 1.0 - weight);
            pieces.push(-1.0 / radius, radius * (self.roll + drape));
            let outer = self.reach - radius;
            pieces.push(1.0 / outer, outer * drape);
        }
        pieces
    }

    fn left(&self, radius: f32, weight: f32) -> Pieces {
        let mut pieces = Pieces::default();
        if self.roll >= FRAC_PI_2 {
            pieces.push(1.0 / radius, radius * (PI - self.roll));
        } else {
            let drape = self.drape * smoothstep(0.5, 1.0, weight);
            pieces.push(1.0 / radius, radius * (PI - self.roll + drape));
            let outer = self.reach - radius;
            pieces.push(-1.0 / outer, outer * drape);
        }
        pieces
    }
}

pub fn cover_thickness(thickness: f32) -> f32 {
    (thickness * COVER_SHARE).clamp(MIN_COVER, MAX_COVER)
}

#[derive(Clone, Copy, Debug)]
struct Placed {
    offset: f32,
    thickness: f32,
    weight: f32,
    bend: f32,
    skew: f32,
}

impl Book {
    pub fn sheet_count(&self) -> usize {
        self.leaves as usize + 3
    }

    pub fn weights(&self, out: &mut [f32; MAX_SHEETS]) {
        *out = [0.0; MAX_SHEETS];
        let mut previous = (self.cover / PI).clamp(0.0, 1.0);
        out[0] = previous;
        for (index, pose) in self.poses[..self.leaves as usize].iter().enumerate() {
            previous = (pose.turn / PI).clamp(0.0, 1.0).min(previous);
            out[index + 1] = previous;
        }
        out[self.leaves as usize + 1] = (self.back / PI).clamp(0.0, 1.0).min(previous);
    }

    pub fn layout_into(&self, layout: &mut Layout) {
        let thickness = self.thickness;
        let cover = cover_thickness(thickness);
        let block = thickness - 2.0 * cover;
        let leaf = block / self.leaves as f32;
        let leaves = self.leaves as usize;
        self.weights(&mut layout.weights);
        let turned = cover * (layout.weights[0] + layout.weights[leaves + 1])
            + leaf * layout.weights[1..=leaves].iter().sum::<f32>();
        let roll = PI * turned / thickness;
        let frame = Frame::new(self.width, thickness, cover, roll);
        let width = self.width - cover;
        layout.count = leaves + 3;
        layout.roll = roll;
        layout.cover_thickness = cover;
        layout.leaf_thickness = leaf;
        let mut ceiling = PI;
        for index in 0..leaves + 2 {
            let (kind, placed) = if index == 0 {
                (
                    SheetKind::FrontCover,
                    Placed {
                        offset: -0.5 * cover,
                        thickness: cover,
                        weight: layout.weights[0],
                        bend: 0.0,
                        skew: 0.0,
                    },
                )
            } else if index <= leaves {
                let pose = self.poses[index - 1];
                (
                    SheetKind::Leaf(index as u32 - 1),
                    Placed {
                        offset: leaf * (index as f32 - 0.5),
                        thickness: leaf,
                        weight: layout.weights[index],
                        bend: pose.bend,
                        skew: pose.skew.clamp(-MAX_SKEW, MAX_SKEW),
                    },
                )
            } else {
                (
                    SheetKind::BackCover,
                    Placed {
                        offset: block + 0.5 * cover,
                        thickness: cover,
                        weight: layout.weights[index],
                        bend: 0.0,
                        skew: 0.0,
                    },
                )
            };
            let mut builder =
                PathBuilder::new(frame.glue(placed.offset, cover), roll, placed.thickness);
            let right = frame.right(block + cover - placed.offset, placed.weight);
            let left = frame.left(placed.offset + cover, placed.weight);
            blend(&right, &left, placed.weight, &mut builder);
            let hinge = builder.length().min(width);
            let free = (width - hinge).max(1e-4);
            let (sin_skew, cos_skew) = placed.skew.sin_cos();
            let reach = (free * cos_skew.abs() + sin_skew.abs() * HEIGHT).max(1e-4);
            let turn = PI * placed.weight;
            let requested = placed.bend / width;
            let low = -turn / reach;
            let high = ((PI - turn) / reach).min((ceiling - turn) / reach);
            let curvature = requested.clamp(low, high.max(low));
            ceiling = turn + curvature * reach;
            layout.kinds[index] = kind;
            layout.sheets[index] = builder.finish(width, curvature, placed.skew);
        }
        let spine = leaves + 2;
        let mut builder = PathBuilder::new(frame.glue(-0.5 * cover, cover), roll + PI, cover);
        let corner = cover * 0.25 * PI;
        builder.push(2.0 / cover, corner);
        builder.push(0.0, block);
        builder.push(2.0 / cover, corner);
        let length = builder.length();
        layout.kinds[spine] = SheetKind::Spine;
        layout.weights[spine] = 0.0;
        layout.sheets[spine] = builder.finish(length, 0.0, 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenith_core::glam::Vec3;

    fn layout(book: &Book) -> Layout {
        let mut layout = Layout::default();
        book.layout_into(&mut layout);
        layout
    }

    #[test]
    fn the_closed_book_is_a_box() {
        let book = Book::default();
        let layout = layout(&book);
        let t = book.thickness;
        let front = layout.sheets[0];
        let top = front.point(front.length, 0.5).position
            + front.point(front.length, 0.5).normal * front.thickness * 0.5;
        assert!(
            top.distance(Vec3::new(WIDTH * 0.5, 0.5, t * 0.5)) < 1e-5,
            "{top}"
        );
        let back = layout.sheets[book.leaves as usize + 1];
        let bottom =
            back.point(0.0, 0.0).position - back.point(0.0, 0.0).normal * back.thickness * 0.5;
        assert!((bottom.z + t * 0.5).abs() < 1e-5, "{bottom}");
        let spine = layout.sheets[book.leaves as usize + 2];
        let outside = spine.point(spine.length * 0.5, 0.0);
        let face = outside.position - outside.normal * spine.thickness * 0.5;
        assert!((face.x + WIDTH * 0.5).abs() < 1e-5, "{face}");
        for index in 0..layout.count - 1 {
            let sheet = layout.sheets[index];
            let end = sheet.point(sheet.length, 0.0).position;
            assert!(
                (end.x - WIDTH * 0.5).abs() < 1e-5,
                "sheet {index} ends at {end}"
            );
        }
    }

    #[test]
    fn a_wider_format_moves_the_spine_and_the_fore_edge_apart() {
        let book = Book {
            width: 0.8,
            ..Book::default()
        };
        let layout = layout(&book);
        let spine = layout.sheets[book.leaves as usize + 2];
        let outside = spine.point(spine.length * 0.5, 0.0);
        let face = outside.position - outside.normal * spine.thickness * 0.5;
        assert!((face.x + 0.4).abs() < 1e-5, "{face}");
        for index in 0..layout.count - 1 {
            let sheet = layout.sheets[index];
            let end = sheet.point(sheet.length, 0.0).position;
            assert!((end.x - 0.4).abs() < 1e-5, "sheet {index} ends at {end}");
        }
    }

    #[test]
    fn the_back_board_closes_only_after_the_last_leaf() {
        let mut book = Book {
            cover: PI,
            back: PI,
            ..Book::default()
        };
        let last = book.leaves as usize;
        assert_eq!(layout(&book).weights[last + 1], 0.0);
        for pose in &mut book.poses[..last] {
            pose.turn = PI;
        }
        let closed = layout(&book);
        assert!((closed.roll - PI).abs() < 1e-5);
        let board = closed.sheets[last + 1];
        let tip = board.point(board.length, 0.0);
        assert!(tip.normal.z < -0.99);
        assert!(tip.position.x < -book.width);
    }

    #[test]
    fn rest_leaves_stack_exactly_on_both_sides() {
        let mut book = Book {
            cover: PI,
            ..Book::default()
        };
        for pose in &mut book.poses[..8] {
            pose.turn = PI;
        }
        let layout = layout(&book);
        assert!(
            (layout.roll - FRAC_PI_2).abs() < 0.02,
            "roll {}",
            layout.roll
        );
        for index in 0..layout.count - 2 {
            if (layout.weights[index] - layout.weights[index + 1]).abs() > 0.0 {
                continue;
            }
            let lower = layout.sheets[index];
            let upper = layout.sheets[index + 1];
            let tip = |sheet: &SheetShape| sheet.point(sheet.length, 0.0).position;
            let gap = (tip(&lower).z - tip(&upper).z).abs();
            let expected = f32::midpoint(lower.thickness, upper.thickness);
            assert!(
                (gap - expected).abs() < 1e-4,
                "sheets {index}/{}: gap {gap}",
                index + 1
            );
        }
    }
}
