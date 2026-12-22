use zenith_core::glam::{Mat4, Vec2, Vec3, Vec4};

use crate::book::{Layout, MAX_SHEETS, SheetKind};
use crate::mesh::{across, param};
use crate::shape::{FREE_STEPS, PARAM_STEPS, SheetShape, Y_STEPS};
use crate::slots::{Face, sheet_of};

pub const TABLE_HALF: f32 = 40.0;
const COLUMNS: usize = PARAM_STEPS as usize + 1;
const ROWS: usize = Y_STEPS as usize + 1;
const FLAT_MARGIN: f32 = 0.002;
const BENT_MARGIN: f32 = 0.03;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Nothing = 0,
    Table = 1,
    FrontOutside = 2,
    FrontInside = 3,
    Spine = 4,
    BackOutside = 5,
    BackInside = 6,
    LeafFront = 7,
    LeafBack = 8,
    PageEdges = 9,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub part: Part,
    pub leaf: Option<u32>,
    pub uv: Vec2,
    pub distance: f32,
}

impl Hit {
    const MISS: Self = Self {
        part: Part::Nothing,
        leaf: None,
        uv: Vec2::ZERO,
        distance: -1.0,
    };

    pub fn values(&self) -> [f32; 5] {
        let leaf = self.leaf.map_or(-1.0, |leaf| leaf as f32);
        [
            self.part as u32 as f32,
            leaf,
            self.uv.x,
            self.uv.y,
            self.distance,
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub view_proj: Mat4,
    pub eye: Vec3,
    pub model: Mat4,
    pub mirrored: bool,
}

impl View {
    pub fn project(&self, local: Vec3) -> [f32; 3] {
        let clip = self.view_proj * self.model * local.extend(1.0);
        let w = clip.w;
        if w.abs() < 1.0e-9 {
            return [0.0, 0.0, w];
        }
        [clip.x / w, clip.y / w, w]
    }

    fn ray(&self, ndc: Vec2) -> (Vec3, Vec3) {
        let near = self.view_proj.inverse() * Vec4::new(ndc.x, ndc.y, 1.0, 1.0);
        let direction = (near.truncate() / near.w - self.eye).normalize_or_zero();
        (self.eye, direction)
    }

    fn surface_u(&self, s: f32, length: f32, face: Face) -> f32 {
        let along = (s / length.max(1.0e-6)).clamp(0.0, 1.0);
        let flipped = matches!(face, Face::Bottom) != self.mirrored;
        if flipped { 1.0 - along } else { along }
    }

    fn arc_from_u(&self, u: f32, length: f32, face: Face) -> f32 {
        let flipped = matches!(face, Face::Bottom) != self.mirrored;
        length * if flipped { 1.0 - u } else { u }
    }
}

fn face_point(shape: &SheetShape, s: f32, y: f32, side: f32) -> Vec3 {
    let point = shape.point(s, y);
    point.position + point.normal * (0.5 * shape.thickness * side)
}

fn triangle(origin: Vec3, direction: Vec3, corners: [Vec3; 3]) -> Option<(f32, Vec2)> {
    let [a, b, c] = corners;
    let edge1 = b - a;
    let edge2 = c - a;
    let p = direction.cross(edge2);
    let determinant = edge1.dot(p);
    if determinant.abs() < 1.0e-12 {
        return None;
    }
    let inverse = determinant.recip();
    let offset = origin - a;
    let u = offset.dot(p) * inverse;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = offset.cross(edge1);
    let v = direction.dot(q) * inverse;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = edge2.dot(q) * inverse;
    (t > 0.0).then_some((t, Vec2::new(u, v)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Planes {
    rows: bool,
    free: bool,
}

impl Planes {
    fn of(shape: &SheetShape) -> Self {
        let flat = shape.bend == 0.0;
        Self {
            rows: flat || shape.skew == 0.0,
            free: flat,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Grid {
    points: [[Vec3; COLUMNS]; ROWS],
    arcs: [f32; COLUMNS],
    ys: [f32; ROWS],
    columns: usize,
    rows: usize,
    ruled: bool,
}

impl Grid {
    fn surface(shape: &SheetShape, side: f32, planes: Planes) -> Self {
        let mut grid = Self {
            points: [[Vec3::ZERO; COLUMNS]; ROWS],
            arcs: [0.0; COLUMNS],
            ys: [0.0; ROWS],
            columns: 0,
            rows: 0,
            ruled: planes.rows,
        };
        let hinge_columns = PARAM_STEPS - FREE_STEPS;
        for step in 0..=PARAM_STEPS {
            if !planes.free || step <= hinge_columns || step == PARAM_STEPS {
                grid.arcs[grid.columns] = shape.arc_length(param(step));
                grid.columns += 1;
            }
        }
        for step in 0..=Y_STEPS {
            if !planes.rows || step == 0 || step == Y_STEPS {
                grid.ys[grid.rows] = across(step);
                grid.rows += 1;
            }
        }
        for (points, &y) in grid.points.iter_mut().zip(&grid.ys[..grid.rows]) {
            for (point, &arc) in points.iter_mut().zip(&grid.arcs[..grid.columns]) {
                *point = face_point(shape, arc, y, side);
            }
        }
        grid
    }

    fn intersect(&self, origin: Vec3, direction: Vec3) -> Option<(f32, Vec2)> {
        let mut best: Option<(f32, Vec2)> = None;
        for row in 0..self.rows - 1 {
            for column in 0..self.columns - 1 {
                let (low, high) = (self.ys[row], self.ys[row + 1]);
                let corners = [
                    (self.points[row][column], Vec2::new(self.arcs[column], low)),
                    (
                        self.points[row][column + 1],
                        Vec2::new(self.arcs[column + 1], low),
                    ),
                    (
                        self.points[row + 1][column],
                        Vec2::new(self.arcs[column], high),
                    ),
                    (
                        self.points[row + 1][column + 1],
                        Vec2::new(self.arcs[column + 1], high),
                    ),
                ];
                for [i, j, k] in [[0, 1, 2], [1, 3, 2]] {
                    let (a, b, c) = (corners[i], corners[j], corners[k]);
                    if let Some((t, weights)) = triangle(origin, direction, [a.0, b.0, c.0])
                        && best.is_none_or(|(nearest, _)| t < nearest)
                    {
                        let at =
                            a.1 * (1.0 - weights.x - weights.y) + b.1 * weights.x + c.1 * weights.y;
                        best = Some((t, at));
                    }
                }
            }
        }
        if self.ruled {
            best.map(|(t, at)| (t, Vec2::new(at.x, (origin + direction * t).y)))
        } else {
            best
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Surface {
    Face(Face),
    Edge,
}

fn part_of(kind: SheetKind, surface: Surface) -> Part {
    match (kind, surface) {
        (SheetKind::FrontCover, Surface::Face(Face::Top) | Surface::Edge) => Part::FrontOutside,
        (SheetKind::FrontCover, Surface::Face(Face::Bottom)) => Part::FrontInside,
        (SheetKind::BackCover, Surface::Face(Face::Bottom) | Surface::Edge) => Part::BackOutside,
        (SheetKind::BackCover, Surface::Face(Face::Top)) => Part::BackInside,
        (SheetKind::Spine, _) => Part::Spine,
        (SheetKind::Leaf(_), Surface::Face(Face::Top)) => Part::LeafFront,
        (SheetKind::Leaf(_), Surface::Face(Face::Bottom)) => Part::LeafBack,
        (SheetKind::Leaf(_), Surface::Edge) => Part::PageEdges,
    }
}

fn exposed(layout: &Layout, index: usize) -> bool {
    let SheetKind::Leaf(_) = layout.kinds[index] else {
        return true;
    };
    let weight = layout.weights[index];
    let shape = &layout.sheets[index];
    if weight > 0.0 && weight < 1.0 || shape.bend != 0.0 {
        return true;
    }
    let neighbour = |offset: isize| {
        index
            .checked_add_signed(offset)
            .filter(|&other| matches!(layout.kinds[other], SheetKind::Leaf(_)))
            .map(|other| layout.weights[other])
    };
    if weight >= 1.0 {
        neighbour(1).is_none_or(|next| next < 1.0)
    } else {
        neighbour(-1).is_none_or(|previous| previous > 0.0)
    }
}

fn edge_hit(shape: &SheetShape, origin: Vec3, direction: Vec3) -> Option<(f32, Vec2)> {
    let length = shape.length;
    let mut best: Option<(f32, Vec2)> = None;
    let mut keep = |candidate: Option<(f32, Vec2)>| {
        if let Some((t, at)) = candidate
            && best.is_none_or(|(nearest, _)| t < nearest)
        {
            best = Some((t, at));
        }
    };
    for row in 0..Y_STEPS {
        let (y0, y1) = (across(row), across(row + 1));
        let quad = [
            face_point(shape, length, y0, -1.0),
            face_point(shape, length, y0, 1.0),
            face_point(shape, length, y1, -1.0),
            face_point(shape, length, y1, 1.0),
        ];
        for [i, j, k] in [[0, 1, 2], [1, 3, 2]] {
            keep(
                triangle(origin, direction, [quad[i], quad[j], quad[k]])
                    .map(|(t, _)| (t, Vec2::new(length, y0))),
            );
        }
    }
    for y in [0.5, -0.5] {
        for column in 0..PARAM_STEPS {
            let (s0, s1) = (
                shape.arc_length(param(column)),
                shape.arc_length(param(column + 1)),
            );
            let quad = [
                face_point(shape, s0, y, -1.0),
                face_point(shape, s0, y, 1.0),
                face_point(shape, s1, y, -1.0),
                face_point(shape, s1, y, 1.0),
            ];
            for [i, j, k] in [[0, 1, 2], [1, 3, 2]] {
                keep(
                    triangle(origin, direction, [quad[i], quad[j], quad[k]])
                        .map(|(t, _)| (t, Vec2::new(s0, y))),
                );
            }
        }
    }
    best
}

fn bounds(shape: &SheetShape) -> (Vec3, Vec3) {
    let mut low = Vec3::splat(f32::INFINITY);
    let mut high = Vec3::splat(f32::NEG_INFINITY);
    let mut include = |point: Vec3| {
        low = low.min(point);
        high = high.max(point);
    };
    let hinge_steps = PARAM_STEPS - FREE_STEPS;
    for step in 0..=hinge_steps {
        let (position, _) = shape.section(shape.arc_length(param(step)));
        for y in [-0.5, 0.5] {
            include(Vec3::new(position.x, y, position.y));
        }
    }
    let bent = shape.bend != 0.0;
    let samples: u32 = if bent { 8 } else { 1 };
    for step in 0..=samples {
        let s = shape.hinge + shape.free_length() * step as f32 / samples as f32;
        for y in [-0.5, 0.0, 0.5] {
            include(shape.point(s, y).position);
        }
    }
    let margin = 0.5 * shape.thickness + if bent { BENT_MARGIN } else { FLAT_MARGIN };
    (low - margin, high + margin)
}

fn entry(origin: Vec3, direction: Vec3, (low, high): (Vec3, Vec3)) -> Option<f32> {
    let inverse = direction.recip();
    let a = (low - origin) * inverse;
    let b = (high - origin) * inverse;
    let near = a.min(b).max_element();
    let far = a.max(b).min_element();
    (far >= near.max(0.0) && !near.is_nan()).then_some(near.max(0.0))
}

pub fn pick(view: &View, layout: &Layout, ndc: Vec2) -> Hit {
    let (eye, direction) = view.ray(ndc);
    if direction == Vec3::ZERO {
        return Hit::MISS;
    }
    let inverse = view.model.inverse();
    let origin = inverse.transform_point3(eye);
    let local = inverse.transform_vector3(direction);
    let mut entries = [None; MAX_SHEETS];
    for (index, slot) in entries[..layout.count].iter_mut().enumerate() {
        *slot = entry(origin, local, bounds(&layout.sheets[index]));
    }
    let mut best: Option<(f32, usize, Surface, Vec2)> = None;
    let consider = |best: &mut Option<(f32, usize, Surface, Vec2)>,
                    t: f32,
                    index: usize,
                    surface: Surface,
                    at: Vec2| {
        if best.is_none_or(|(nearest, ..)| t < nearest) {
            *best = Some((t, index, surface, at));
        }
    };
    for (index, near) in entries[..layout.count].iter().enumerate() {
        if near.is_none() || !exposed(layout, index) {
            continue;
        }
        let shape = &layout.sheets[index];
        let planes = Planes::of(shape);
        for (face, side) in [(Face::Top, 1.0), (Face::Bottom, -1.0)] {
            if let Some((t, at)) = Grid::surface(shape, side, planes).intersect(origin, local) {
                consider(&mut best, t, index, Surface::Face(face), at);
            }
        }
    }
    for (index, near) in entries[..layout.count].iter().enumerate() {
        let Some(near) = *near else {
            continue;
        };
        if best.is_some_and(|(nearest, ..)| near > nearest) {
            continue;
        }
        if let Some((t, at)) = edge_hit(&layout.sheets[index], origin, local) {
            consider(&mut best, t, index, Surface::Edge, at);
        }
    }
    if let Some((t, index, surface, at)) = best {
        let kind = layout.kinds[index];
        let length = layout.sheets[index].length;
        let uv = match surface {
            Surface::Face(face) => Vec2::new(view.surface_u(at.x, length, face), 0.5 - at.y),
            Surface::Edge => Vec2::new((at.x / length.max(1.0e-6)).clamp(0.0, 1.0), 0.5 - at.y),
        };
        let leaf = match kind {
            SheetKind::Leaf(leaf) => Some(leaf),
            _ => None,
        };
        return Hit {
            part: part_of(kind, surface),
            leaf,
            uv,
            distance: t,
        };
    }
    if direction.y < 0.0 && eye.y > 0.0 {
        let t = -eye.y / direction.y;
        let point = eye + direction * t;
        if point.x.abs() <= TABLE_HALF && point.z.abs() <= TABLE_HALF {
            return Hit {
                part: Part::Table,
                leaf: None,
                uv: Vec2::new(point.x, point.z),
                distance: t,
            };
        }
    }
    Hit::MISS
}

pub fn sheet_index(layout: &Layout, kind: SheetKind) -> Option<usize> {
    layout.kinds[..layout.count]
        .iter()
        .position(|candidate| *candidate == kind)
}

pub fn face(view: &View, layout: &Layout, slot: u32) -> Option<[f32; 12]> {
    let (kind, face) = sheet_of(slot)?;
    let index = sheet_index(layout, kind)?;
    let shape = &layout.sheets[index];
    let side = match face {
        Face::Top => 1.0,
        Face::Bottom => -1.0,
    };
    let mut corners = [0.0; 12];
    for (corner, uv) in
        corners
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip([Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y])
    {
        let s = view.arc_from_u(uv.x, shape.length, face);
        let local = face_point(shape, s, 0.5 - uv.y, side);
        corner.copy_from_slice(&view.project(local));
    }
    Some(corners)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use super::*;
    use crate::book::{Book, cover_thickness};
    use crate::commands::Look;
    use zenith_core::glam::UVec2;

    const EXTENT: UVec2 = UVec2::new(1600, 1000);

    fn view(look: &Look) -> View {
        let camera = look.camera();
        View {
            view_proj: camera.projection(EXTENT) * camera.view(),
            eye: camera.position,
            model: look.model(),
            mirrored: look.mirrored,
        }
    }

    fn laid_out(look: &Look) -> Layout {
        let book = Book {
            width: look.width,
            thickness: look.thickness,
            leaves: look.leaves,
            cover: look.cover,
            back: look.back,
            poses: look.poses,
        };
        let mut layout = Layout::default();
        book.layout_into(&mut layout);
        layout
    }

    fn ndc(view: &View, local: Vec3) -> Vec2 {
        let [x, y, _] = view.project(local);
        Vec2::new(x, y)
    }

    fn assert_hit(hit: Hit, part: Part, leaf: Option<u32>, uv: Vec2, distance: f32) {
        assert_eq!((hit.part, hit.leaf), (part, leaf), "{hit:?}");
        assert!(hit.uv.distance(uv) < 0.01, "uv {} expected {uv}", hit.uv);
        assert!(
            (hit.distance - distance).abs() < 0.01,
            "distance {} expected {distance}",
            hit.distance
        );
    }

    #[test]
    fn the_closed_cover_picks_where_it_projects() {
        let look = Look::default();
        let view = view(&look);
        let layout = laid_out(&look);
        let top = 0.5 * look.thickness;
        let c = cover_thickness(look.thickness);
        let point = Vec3::new(
            -0.5 * crate::book::WIDTH + c + 0.25 * (crate::book::WIDTH - c),
            0.3,
            top,
        );
        let world = view.model.transform_point3(point);
        let hit = pick(&view, &layout, ndc(&view, point));
        assert_hit(
            hit,
            Part::FrontOutside,
            None,
            Vec2::new(0.25, 0.2),
            world.distance(view.eye),
        );
        let spine = Vec3::new(-0.5 * crate::book::WIDTH, 0.0, 0.0);
        let beside = pick(&view, &layout, ndc(&view, spine) + Vec2::new(-0.3, 0.0));
        assert_eq!(beside.part, Part::Table);
    }

    #[test]
    fn the_cover_corners_follow_the_reader_upright_order() {
        let look = Look::default();
        let view = view(&look);
        let layout = laid_out(&look);
        let corners = face(&view, &layout, 0).unwrap();
        let top = 0.5 * look.thickness;
        let c = cover_thickness(look.thickness);
        let left = -0.5 * crate::book::WIDTH + c;
        let right = 0.5 * crate::book::WIDTH;
        let expected = [
            Vec3::new(left, 0.5, top),
            Vec3::new(right, 0.5, top),
            Vec3::new(right, -0.5, top),
            Vec3::new(left, -0.5, top),
        ];
        for (corner, point) in corners.as_chunks::<3>().0.iter().zip(expected) {
            let projected = view.project(point);
            for (a, b) in corner.iter().zip(projected) {
                assert!((a - b).abs() < 1e-4, "{corner:?} {projected:?}");
            }
        }
        assert!(face(&view, &layout, 16 + 2 * look.leaves).is_none());
    }

    #[test]
    fn an_open_spread_picks_the_facing_pages() {
        let mut look = Look {
            eye: Vec3::new(-0.3, 2.4, 0.4),
            target: Vec3::new(-0.35, 0.0, 0.0),
            cover: PI,
            ..Look::default()
        };
        for pose in &mut look.poses[..8] {
            pose.turn = PI;
        }
        let view = view(&look);
        let layout = laid_out(&look);
        let right = layout.sheets[9];
        let point = right.point(0.6 * right.length, 0.1);
        let local = point.position + point.normal * 0.5 * right.thickness;
        let hit = pick(&view, &layout, ndc(&view, local));
        assert_hit(
            hit,
            Part::LeafFront,
            Some(8),
            Vec2::new(0.6, 0.4),
            view.model.transform_point3(local).distance(view.eye),
        );
        let left = layout.sheets[8];
        let point = left.point(0.6 * left.length, -0.2);
        let local = point.position - point.normal * 0.5 * left.thickness;
        let hit = pick(&view, &layout, ndc(&view, local));
        assert_hit(
            hit,
            Part::LeafBack,
            Some(7),
            Vec2::new(0.4, 0.7),
            view.model.transform_point3(local).distance(view.eye),
        );
    }

    #[test]
    fn a_bent_leaf_in_flight_picks_on_its_curl() {
        let mut look = Look {
            eye: Vec3::new(0.9, 1.4, 1.6),
            target: Vec3::new(-0.2, 0.3, 0.0),
            cover: PI,
            ..Look::default()
        };
        look.poses[0].turn = PI;
        look.poses[1] = crate::book::LeafPose {
            turn: 1.3,
            bend: 1.6,
            skew: 0.5,
        };
        let view = view(&look);
        let layout = laid_out(&look);
        let leaf = layout.sheets[2];
        assert!(leaf.bend != 0.0);
        let s = leaf.hinge + 0.7 * leaf.free_length();
        let point = leaf.point(s, 0.25);
        let local = point.position - point.normal * 0.5 * leaf.thickness;
        let hit = pick(&view, &layout, ndc(&view, local));
        let u = 1.0 - s / leaf.length;
        assert_hit(
            hit,
            Part::LeafBack,
            Some(1),
            Vec2::new(u, 0.25),
            view.model.transform_point3(local).distance(view.eye),
        );
    }

    #[test]
    fn planar_quads_pick_what_the_full_grid_picks() {
        let full = Planes {
            rows: false,
            free: false,
        };
        let mut books = Vec::new();
        let mut open = Book {
            cover: PI,
            ..Book::default()
        };
        for pose in &mut open.poses[..8] {
            pose.turn = PI;
        }
        books.push(Book::default());
        books.push(open);
        books.push(Book {
            cover: 1.1,
            ..Book::default()
        });
        let mut curled = open;
        curled.poses[8] = crate::book::LeafPose {
            turn: 1.2,
            bend: 1.4,
            skew: 0.0,
        };
        curled.poses[9] = crate::book::LeafPose {
            turn: 0.9,
            bend: 1.1,
            skew: 0.45,
        };
        books.push(curled);
        let eyes = [
            Vec3::new(0.3, 0.2, 2.5),
            Vec3::new(-1.4, 0.6, 0.9),
            Vec3::new(1.2, -0.8, 0.4),
        ];
        let mut collapsed_any = false;
        let mut hits = 0;
        for book in books {
            let mut layout = Layout::default();
            book.layout_into(&mut layout);
            for shape in &layout.sheets[..layout.count] {
                let planes = Planes::of(shape);
                collapsed_any |= planes != full;
                for side in [1.0, -1.0] {
                    let quads = Grid::surface(shape, side, planes);
                    let grid = Grid::surface(shape, side, full);
                    for (index, eye) in eyes.iter().enumerate() {
                        for sample in 0..64 {
                            let u = (sample as f32 * 0.618_034 + index as f32 * 0.31).fract();
                            let v = (sample as f32 * 0.754_878 + 0.17).fract();
                            let target = face_point(
                                shape,
                                shape.length * (0.01 + 0.98 * u),
                                0.49 - 0.98 * v,
                                side,
                            ) + Vec3::new(0.0, 0.0, 0.002 * (sample % 3) as f32);
                            let direction = (target - *eye).normalize();
                            let (a, b) = (
                                quads.intersect(*eye, direction),
                                grid.intersect(*eye, direction),
                            );
                            match (a, b) {
                                (Some((t, at)), Some((reference, expected))) => {
                                    hits += 1;
                                    assert!((t - reference).abs() < 1e-4, "{t} {reference}");
                                    let point = *eye + direction * t;
                                    let miss = |at: Vec2| {
                                        face_point(shape, at.x, at.y, side).distance(point)
                                    };
                                    assert!(
                                        at.distance(expected) < 1e-4 || miss(at) <= miss(expected),
                                        "{at} {expected}"
                                    );
                                }
                                (None, None) => {}
                                _ => panic!("{a:?} against the grid's {b:?}"),
                            }
                        }
                    }
                }
            }
        }
        assert!(collapsed_any && hits > 1000, "{hits} hits");
    }

    #[test]
    fn mirroring_flips_where_a_face_reads_from() {
        let look = Look {
            mirrored: true,
            ..Look::default()
        };
        let view = view(&look);
        let layout = laid_out(&look);
        let c = cover_thickness(look.thickness);
        let point = Vec3::new(
            -0.5 * crate::book::WIDTH + c + 0.25 * (crate::book::WIDTH - c),
            0.3,
            0.5 * look.thickness,
        );
        let hit = pick(&view, &layout, ndc(&view, point));
        assert_eq!(hit.part, Part::FrontOutside);
        assert!(hit.uv.distance(Vec2::new(0.75, 0.2)) < 0.01, "{hit:?}");
    }
}
