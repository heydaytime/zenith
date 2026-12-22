use std::ops::Range;

pub const BOARD: f32 = 0.75;
const BOARD_THICKNESS: f32 = 0.0125;
const OVERHANG: f32 = 0.0135;
const SOFTNESS: f32 = 0.0034;
const ROUNDING: f32 = 0.026;
const CORNER: f32 = 0.0065;
const GROOVE: [f32; 3] = [0.047, 0.014, 0.0105];
const GROOVE_SHADE: f32 = 0.5;
const FORE_SAG: f32 = 0.017;
const HEADBAND: f32 = 0.0052;
const INNER_DEPTH: f32 = 0.06;
const TURNS: usize = 4;
const GROOVE_STEPS: usize = 10;
const SPINE_STEPS: usize = 20;
const HALF_BOARD: f32 = 0.5 * BOARD;

pub const FRONT: u32 = 0;
pub const SPINE: u32 = 1;
pub const BACK: u32 = 2;
pub const LINING: u32 = 3;
pub const LEAVES: u32 = 4;
pub const FORE_EDGE: u32 = 5;
pub const SEWING: u32 = 6;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub place: [f32; 4],
    pub normal: [f32; 4],
    pub uv: [f32; 2],
    pub part: u32,
    pub open: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpineShape {
    Round,
    Square,
}

impl SpineShape {
    pub const ALL: [Self; 2] = [Self::Round, Self::Square];
}

#[derive(Debug, Default)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub cases: Vec<Range<u32>>,
}

#[derive(Clone, Copy, Debug)]
struct Rib {
    across: f32,
    offset: f32,
    z: f32,
    normal: [f32; 3],
    inward: [f32; 2],
    part: u32,
    open: f32,
}

impl Rib {
    fn mirrored(self) -> Self {
        Self {
            across: -self.across,
            offset: -self.offset,
            normal: [-self.normal[0], -self.normal[1], self.normal[2]],
            inward: [-self.inward[0], self.inward[1]],
            part: if self.part == FRONT { BACK } else { self.part },
            ..self
        }
    }
}

fn front_board(shoulder: f32) -> Vec<Rib> {
    let side = |offset: f32, z: f32, normal: [f32; 2]| Rib {
        across: 1.0,
        offset,
        z,
        normal: [normal[0], 0.0, normal[1]],
        inward: [-1.0, 0.0],
        part: FRONT,
        open: 1.0,
    };
    let mut ribs = Vec::new();
    for turn in 0..=TURNS {
        let angle = turn as f32 / TURNS as f32 * std::f32::consts::FRAC_PI_2;
        ribs.push(side(
            SOFTNESS * (angle.sin() - 1.0),
            -HALF_BOARD + SOFTNESS * (1.0 - angle.cos()),
            [angle.sin(), -angle.cos()],
        ));
    }
    let [start, end, depth] = GROOVE;
    for step in 0..=GROOVE_STEPS {
        let share = step as f32 / GROOVE_STEPS as f32;
        let turn = share * std::f32::consts::TAU;
        let slope = 0.5 * depth * turn.sin() * std::f32::consts::TAU / (start - end);
        let length = slope.hypot(1.0);
        let sunk = 0.5 * (1.0 - turn.cos());
        ribs.push(Rib {
            open: 1.0 - GROOVE_SHADE * sunk,
            ..side(
                -depth * sunk,
                shoulder - start + share * (start - end),
                [1.0 / length, slope / length],
            )
        });
    }
    ribs
}

fn profile(shape: SpineShape) -> Vec<Rib> {
    let shoulder = match shape {
        SpineShape::Round => HALF_BOARD - ROUNDING,
        SpineShape::Square => HALF_BOARD,
    };
    let front = front_board(shoulder);
    let mut ribs = front.clone();
    if shape == SpineShape::Square {
        for turn in 1..TURNS {
            let angle = turn as f32 / TURNS as f32 * std::f32::consts::FRAC_PI_2;
            ribs.push(Rib {
                across: 1.0,
                offset: CORNER * (angle.cos() - 1.0),
                z: shoulder - CORNER * (1.0 - angle.sin()),
                normal: [angle.cos(), 0.0, angle.sin()],
                inward: [-angle.cos(), -angle.sin()],
                part: SPINE,
                open: 1.0,
            });
        }
    }
    for step in 0..=SPINE_STEPS {
        let share = step as f32 / SPINE_STEPS as f32;
        ribs.push(match shape {
            SpineShape::Round => {
                let angle = (0.5 - share) * std::f32::consts::PI;
                Rib {
                    across: angle.sin(),
                    offset: 0.0,
                    z: shoulder + ROUNDING * angle.cos(),
                    normal: [0.0, angle.sin(), angle.cos() / ROUNDING],
                    inward: [-angle.sin(), -angle.cos()],
                    part: SPINE,
                    open: 1.0,
                }
            }
            SpineShape::Square => {
                let across = 1.0 - 2.0 * share;
                Rib {
                    across,
                    offset: -across * CORNER,
                    z: shoulder + 0.0016 * (1.0 - across * across),
                    normal: [0.0, 0.0032 * across, 1.0],
                    inward: [0.0, -1.0],
                    part: SPINE,
                    open: 1.0,
                }
            }
        });
    }
    if shape == SpineShape::Square {
        for turn in (1..TURNS).rev() {
            let at = front.len() + turn - 1;
            let rib = ribs[at].mirrored();
            ribs.push(rib);
        }
    }
    ribs.extend(front.iter().rev().map(|rib| rib.mirrored()));
    ribs
}

#[derive(Clone, Copy, Debug)]
struct Level {
    inset: f32,
    y: f32,
    wall: f32,
    rise: f32,
    lined: bool,
    open: f32,
}

fn levels() -> Vec<Level> {
    let mut top = vec![];
    for turn in 0..=TURNS {
        let angle = turn as f32 / TURNS as f32 * std::f32::consts::FRAC_PI_2;
        top.push(Level {
            inset: SOFTNESS * (1.0 - angle.cos()),
            y: 0.5 - SOFTNESS * (1.0 - angle.sin()),
            wall: angle.cos(),
            rise: angle.sin(),
            lined: false,
            open: 1.0,
        });
    }
    for turn in 0..=TURNS {
        let angle = turn as f32 / TURNS as f32 * std::f32::consts::FRAC_PI_2;
        top.push(Level {
            inset: BOARD_THICKNESS - SOFTNESS * (1.0 - angle.sin()),
            y: 0.5 - SOFTNESS * (1.0 - angle.cos()),
            wall: -angle.sin(),
            rise: angle.cos(),
            lined: false,
            open: 1.0,
        });
    }
    let lining = |y: f32, open: f32| Level {
        inset: BOARD_THICKNESS,
        y,
        wall: -1.0,
        rise: 0.0,
        lined: true,
        open,
    };
    top.push(lining(0.5 - SOFTNESS, 0.8));
    top.push(lining(0.5 - INNER_DEPTH, 0.1));
    let mut all: Vec<Level> = top
        .iter()
        .rev()
        .map(|level| Level {
            y: -level.y,
            rise: -level.rise,
            ..*level
        })
        .collect();
    all.extend(top);
    all
}

fn case_vertex(rib: &Rib, level: &Level) -> Vertex {
    let x = rib.offset + rib.inward[0] * level.inset;
    let z = rib.z + rib.inward[1] * level.inset;
    let u = match rib.part {
        FRONT => (HALF_BOARD - z) / BOARD,
        BACK => 1.0 - (HALF_BOARD - z) / BOARD,
        _ => 0.0,
    };
    Vertex {
        place: [x, level.y, z, rib.across],
        normal: [
            rib.normal[0] * level.wall,
            level.rise,
            rib.normal[2] * level.wall,
            rib.normal[1] * level.wall,
        ],
        uv: [u, 0.5 - level.y],
        part: if level.lined { LINING } else { rib.part },
        open: level.open * rib.open,
    }
}

impl Mesh {
    pub fn new() -> Self {
        let mut mesh = Self::default();
        for shape in SpineShape::ALL {
            let start = mesh.indices.len() as u32;
            mesh.case(shape);
            mesh.pages(shape);
            mesh.cases.push(start..mesh.indices.len() as u32);
        }
        mesh
    }

    fn quad(&mut self, corners: [u32; 4]) {
        let [a, b, c, d] = corners;
        self.indices.extend([a, b, c, c, b, d]);
    }

    fn grid(&mut self, rows: usize, columns: usize, start: u32) {
        for row in 0..rows - 1 {
            for column in 0..columns - 1 {
                let at = start + (row * columns + column) as u32;
                let under = at + columns as u32;
                self.quad([at, at + 1, under, under + 1]);
            }
        }
    }

    fn case(&mut self, shape: SpineShape) {
        let (ribs, levels) = (profile(shape), levels());
        let runs: Vec<&[Rib]> = ribs.chunk_by(|one, other| one.part == other.part).collect();
        for (index, run) in runs.iter().enumerate() {
            let next = runs.get(index + 1).map(|next| Rib {
                part: run[0].part,
                ..next[0]
            });
            let strip: Vec<Rib> = run.iter().copied().chain(next).collect();
            for pair in levels.windows(2) {
                if pair[0].lined != pair[1].lined {
                    continue;
                }
                let start = self.vertices.len() as u32;
                for level in pair {
                    self.vertices
                        .extend(strip.iter().map(|rib| case_vertex(rib, level)));
                }
                self.grid(2, strip.len(), start);
            }
        }
        for rib in [ribs.first(), ribs.last()].into_iter().flatten() {
            let start = self.vertices.len() as u32;
            for y in [-0.5 + SOFTNESS, 0.5 - SOFTNESS] {
                for inset in [0.0, BOARD_THICKNESS - SOFTNESS] {
                    let mut vertex = case_vertex(
                        rib,
                        &Level {
                            inset,
                            y,
                            wall: 1.0,
                            rise: 0.0,
                            lined: false,
                            open: 1.0,
                        },
                    );
                    vertex.normal = [0.0, 0.0, -1.0, 0.0];
                    self.vertices.push(vertex);
                }
            }
            self.grid(2, 2, start);
        }
    }

    fn pages(&mut self, shape: SpineShape) {
        let round = shape == SpineShape::Round;
        let height = 0.5 - OVERHANG;
        let fore = |across: f32| {
            let sag = if round { FORE_SAG } else { 0.0 };
            -HALF_BOARD + OVERHANG + sag * (1.0 - across * across)
        };
        let back = |across: f32| {
            let bow = if round {
                ROUNDING * (1.0 - (1.0 - across * across).max(0.0).sqrt())
            } else {
                0.0
            };
            HALF_BOARD - BOARD_THICKNESS - bow
        };
        let columns: Vec<f32> = (0..=SPINE_STEPS)
            .map(|step| 1.0 - 2.0 * step as f32 / SPINE_STEPS as f32)
            .collect();
        let page =
            |across: f32, y: f32, z: f32, normal: [f32; 3], uv: [f32; 2], part: u32| Vertex {
                place: [-across * BOARD_THICKNESS, y, z, across],
                normal: [normal[0], normal[1], normal[2], 0.0],
                uv,
                part,
                open: 1.0,
            };
        for side in [-1.0, 1.0] {
            let start = self.vertices.len() as u32;
            for row in 0..=1 {
                for &across in &columns {
                    let z = if row == 0 { fore(across) } else { back(across) };
                    let mut vertex = page(
                        across,
                        side * height,
                        z,
                        [0.0, side, 0.0],
                        [across, z],
                        LEAVES,
                    );
                    vertex.open = if row == 0 { 1.0 } else { 0.55 };
                    self.vertices.push(vertex);
                }
            }
            self.grid(2, columns.len(), start);
            let start = self.vertices.len() as u32;
            for turn in 0..=6 {
                let angle = turn as f32 / 6.0 * std::f32::consts::PI;
                for &across in &columns {
                    let (rise, out) = (angle.sin(), -angle.cos());
                    self.vertices.push(page(
                        across,
                        side * (height + HEADBAND * rise),
                        back(across) - HEADBAND + HEADBAND * out,
                        [0.0, side * rise, out],
                        [across, turn as f32 / 6.0],
                        SEWING,
                    ));
                }
            }
            self.grid(7, columns.len(), start);
        }
        let start = self.vertices.len() as u32;
        for y in [-height, height] {
            for &across in &columns {
                let slope = if round { 2.0 * FORE_SAG * across } else { 0.0 };
                let mut vertex = page(
                    across,
                    y,
                    fore(across),
                    [0.0, 0.0, -1.0],
                    [across, y],
                    FORE_EDGE,
                );
                vertex.normal[3] = -slope;
                self.vertices.push(vertex);
            }
        }
        self.grid(2, columns.len(), start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(vertex: &Vertex, thickness: f32) -> [f32; 3] {
        let [offset, y, z, across] = vertex.place;
        [offset + 0.5 * thickness * across, y, z]
    }

    #[test]
    fn every_case_fills_its_height_width_and_thickness() {
        let mesh = Mesh::new();
        for case in &mesh.cases {
            let used = &mesh.indices[case.start as usize..case.end as usize];
            for thickness in [0.11, 0.18] {
                let points: Vec<[f32; 3]> = used
                    .iter()
                    .map(|&index| placed(&mesh.vertices[index as usize], thickness))
                    .collect();
                for (axis, reach) in [(0, 0.5 * thickness), (1, 0.5), (2, HALF_BOARD)] {
                    let most = points.iter().map(|point| point[axis]).fold(0.0, f32::max);
                    let least = points.iter().map(|point| point[axis]).fold(0.0, f32::min);
                    assert!((most - reach).abs() < 2.0e-3, "{axis} {most} {reach}");
                    assert!((least + reach).abs() < 2.0e-3, "{axis} {least} {reach}");
                }
            }
        }
    }

    #[test]
    fn the_pages_stay_inside_the_boards() {
        let mesh = Mesh::new();
        for vertex in mesh.vertices.iter().filter(|vertex| vertex.part >= LEAVES) {
            let [x, y, z] = placed(vertex, 0.13);
            assert!(x.abs() <= 0.065 - BOARD_THICKNESS + 1.0e-5);
            assert!(y.abs() < 0.5 - 0.5 * OVERHANG);
            assert!(z > -HALF_BOARD + 0.5 * OVERHANG && z < HALF_BOARD);
        }
    }

    #[test]
    fn a_front_board_reads_from_its_hinge_to_its_fore_edge() {
        let mesh = Mesh::new();
        for (part, near) in [(FRONT, 0.0), (BACK, 1.0)] {
            let shares: Vec<f32> = mesh
                .vertices
                .iter()
                .filter(|vertex| vertex.part == part && vertex.place[2] > 0.3)
                .map(|vertex| vertex.uv[0])
                .collect();
            assert_ne!(shares, []);
            assert!(shares.iter().all(|share| (share - near).abs() < 0.12));
        }
    }
}
