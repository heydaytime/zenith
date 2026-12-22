use std::ops::Range;

use crate::shape::{FREE_STEPS, HINGE_STEPS, MAX_SEGMENTS, PARAM_STEPS, Y_STEPS};

pub const FACE_TOP: u32 = 0;
pub const FACE_BOTTOM: u32 = 1;
pub const FACE_FORE: u32 = 2;
pub const FACE_HEAD: u32 = 3;
pub const FACE_TAIL: u32 = 4;
pub const COLUMN_INDICES: u32 = 6 * Y_STEPS;
pub const FACE_INDICES: u32 = PARAM_STEPS * COLUMN_INDICES;
pub const EDGE_INDICES: u32 = 6 * (Y_STEPS + 2 * PARAM_STEPS);
pub const SHEET_INDICES: u32 = 2 * FACE_INDICES + EDGE_INDICES;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetMesh {
    pub vertices: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub first: u32,
    pub count: u32,
}

impl Span {
    pub const ALL: Self = Self::keeping(PARAM_STEPS, PARAM_STEPS);

    pub const fn keeping(top_columns: u32, bottom_columns: u32) -> Self {
        let first = FACE_INDICES - top_columns * COLUMN_INDICES;
        Self {
            first,
            count: FACE_INDICES + EDGE_INDICES + bottom_columns * COLUMN_INDICES - first,
        }
    }

    pub const fn indices(self) -> Range<u32> {
        self.first..self.first + self.count
    }

    pub const fn triangles(self) -> u32 {
        self.count / 3
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    Rows,
    Columns,
    ColumnsFromLast,
}

pub fn param(step: u32) -> f32 {
    let hinge_steps = MAX_SEGMENTS as u32 * HINGE_STEPS;
    if step <= hinge_steps {
        step as f32 / hinge_steps as f32
    } else {
        1.0 + (step - hinge_steps) as f32 / FREE_STEPS as f32
    }
}

pub fn across(step: u32) -> f32 {
    0.5 - step as f32 / Y_STEPS as f32
}

impl SheetMesh {
    fn grid(
        &mut self,
        (columns, rows): (u32, u32),
        order: Order,
        vertex: impl Fn(u32, u32) -> [f32; 4],
    ) {
        let base = self.vertices.len() as u32;
        for row in 0..=rows {
            for column in 0..=columns {
                self.vertices.push(vertex(column, row));
            }
        }
        let stride = columns + 1;
        let mut quad = |row: u32, column: u32| {
            let a = base + row * stride + column;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            self.indices.extend_from_slice(&[a, c, b, b, c, d]);
        };
        match order {
            Order::Rows => {
                for row in 0..rows {
                    for column in 0..columns {
                        quad(row, column);
                    }
                }
            }
            Order::Columns => {
                for column in 0..columns {
                    for row in 0..rows {
                        quad(row, column);
                    }
                }
            }
            Order::ColumnsFromLast => {
                for column in (0..columns).rev() {
                    for row in 0..rows {
                        quad(row, column);
                    }
                }
            }
        }
    }

    pub fn sheet() -> Self {
        let mut mesh = Self::default();
        let face = |face: u32| move |column, row| [param(column), across(row), 0.0, face as f32];
        mesh.grid((PARAM_STEPS, Y_STEPS), Order::Columns, face(FACE_TOP));
        mesh.grid((Y_STEPS, 1), Order::Rows, |column, row| {
            [
                2.0,
                across(column),
                row as f32 * 2.0 - 1.0,
                FACE_FORE as f32,
            ]
        });
        for (face, y) in [(FACE_HEAD, 0.5), (FACE_TAIL, -0.5)] {
            mesh.grid((PARAM_STEPS, 1), Order::Rows, |column, row| {
                [param(column), y, row as f32 * 2.0 - 1.0, face as f32]
            });
        }
        mesh.grid(
            (PARAM_STEPS, Y_STEPS),
            Order::ColumnsFromLast,
            face(FACE_BOTTOM),
        );
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn faces(mesh: &SheetMesh, span: Span) -> Vec<(u32, f32)> {
        mesh.indices[span.first as usize..(span.first + span.count) as usize]
            .iter()
            .map(|&index| {
                let [param, _, _, face] = mesh.vertices[index as usize];
                (face as u32, param)
            })
            .collect()
    }

    #[test]
    fn the_sheet_grid_spans_both_regions_and_every_face() {
        let mesh = SheetMesh::sheet();
        let faces = PARAM_STEPS + 1;
        let expected = 2 * faces * (Y_STEPS + 1) + 2 * (Y_STEPS + 1) + 4 * faces;
        assert_eq!(mesh.vertices.len() as u32, expected);
        assert_eq!(param(0), 0.0);
        assert_eq!(param(MAX_SEGMENTS as u32 * HINGE_STEPS), 1.0);
        assert_eq!(param(PARAM_STEPS), 2.0);
        assert!(mesh.indices.iter().all(|&index| index < expected));
        assert_eq!(mesh.indices.len() as u32, SHEET_INDICES);
        assert_eq!(Span::ALL.indices(), 0..SHEET_INDICES);
    }

    #[test]
    fn a_span_keeps_the_edges_and_the_last_columns_of_each_face() {
        let mesh = SheetMesh::sheet();
        let edges = faces(&mesh, Span::keeping(0, 0));
        assert_eq!(edges.len() as u32, EDGE_INDICES);
        assert!(edges.iter().all(|&(face, _)| face >= FACE_FORE));
        let last = param(PARAM_STEPS - 2);
        for (top, bottom) in [(2, 0), (0, 2), (2, 2)] {
            let kept = faces(&mesh, Span::keeping(top, bottom));
            for (face, columns) in [(FACE_TOP, top), (FACE_BOTTOM, bottom)] {
                let on_face: Vec<f32> = kept
                    .iter()
                    .filter(|(kind, _)| *kind == face)
                    .map(|&(_, param)| param)
                    .collect();
                assert_eq!(on_face.len() as u32, columns * COLUMN_INDICES);
                assert!(on_face.iter().all(|&param| param >= last));
            }
            assert_eq!(
                kept.iter().filter(|(face, _)| *face >= FACE_FORE).count() as u32,
                EDGE_INDICES
            );
        }
    }
}
