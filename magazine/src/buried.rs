use crate::book::{Layout, MAX_SHEETS, SheetKind};
use crate::mesh::Span;
use crate::shape::{FREE_STEPS, PARAM_STEPS};

const HINGE_COLUMNS: u32 = PARAM_STEPS - FREE_STEPS;

pub fn resting(layout: &Layout, index: usize) -> bool {
    layout.weights[index].fract() == 0.0 && layout.sheets[index].bend == 0.0
}

fn shown_columns(layout: &Layout, index: usize, neighbour: Option<usize>) -> u32 {
    let Some(other) =
        neighbour.filter(|&other| other < layout.count && layout.kinds[other] != SheetKind::Spine)
    else {
        return PARAM_STEPS;
    };
    if !resting(layout, index)
        || !resting(layout, other)
        || (layout.weights[index] == 0.0) != (layout.weights[other] == 0.0)
    {
        return PARAM_STEPS;
    }
    let (sheet, cover) = (&layout.sheets[index], &layout.sheets[other]);
    if sheet.hinge >= sheet.length || cover.hinge >= cover.length {
        return PARAM_STEPS;
    }
    let overhang = cover.hinge - sheet.hinge;
    if overhang <= 0.0 {
        return 0;
    }
    let covered = sheet.length - overhang - sheet.hinge;
    if covered <= 0.0 {
        return PARAM_STEPS;
    }
    let column = HINGE_COLUMNS + (FREE_STEPS as f32 * covered / sheet.free_length()) as u32;
    PARAM_STEPS - column.saturating_sub(1).min(PARAM_STEPS)
}

pub fn spans(layout: &Layout, out: &mut [Span; MAX_SHEETS]) {
    for (index, span) in out[..layout.count].iter_mut().enumerate() {
        *span = if layout.kinds[index] == SheetKind::Spine {
            Span::ALL
        } else {
            Span::keeping(
                shown_columns(layout, index, index.checked_sub(1)),
                shown_columns(layout, index, Some(index + 1)),
            )
        };
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use super::*;
    use crate::book::{Book, LeafPose};
    use crate::mesh::{COLUMN_INDICES, FACE_INDICES, across, param};
    use crate::shape::{SheetShape, Y_STEPS};

    fn laid_out(book: &Book) -> Layout {
        let mut layout = Layout::default();
        book.layout_into(&mut layout);
        layout
    }

    fn face(shape: &SheetShape, s: f32, y: f32, side: f32) -> zenith_core::glam::Vec3 {
        let point = shape.point(s, y);
        point.position + point.normal * (0.5 * shape.thickness * side)
    }

    fn hidden_columns(span: Span) -> (u32, u32) {
        let top = (FACE_INDICES - span.first) / COLUMN_INDICES;
        let end = span.first + span.count;
        let bottom = (end - FACE_INDICES - crate::mesh::EDGE_INDICES) / COLUMN_INDICES;
        (PARAM_STEPS - top, PARAM_STEPS - bottom)
    }

    fn books() -> Vec<Book> {
        let open = |leaves: u32, turned: usize| {
            let mut book = Book {
                leaves,
                cover: PI,
                ..Book::default()
            };
            for pose in &mut book.poses[..turned] {
                pose.turn = PI;
            }
            book
        };
        let mut flight = open(32, 8);
        flight.poses[8] = LeafPose {
            turn: 2.9,
            bend: 0.0,
            skew: 0.0,
        };
        flight.poses[9].turn = 2.2;
        flight.poses[10] = LeafPose {
            turn: 1.4,
            bend: 1.2,
            skew: 0.4,
        };
        let mut shut = open(32, 32);
        shut.back = PI;
        vec![
            Book::default(),
            open(16, 8),
            open(32, 16),
            open(32, 3),
            open(64, 60),
            open(2, 1),
            flight,
            shut,
            Book {
                cover: 1.2,
                ..Book::default()
            },
            Book {
                thickness: 0.2,
                leaves: 4,
                cover: PI,
                ..open(4, 2)
            },
        ]
    }

    #[test]
    fn every_hidden_face_lies_on_its_neighbours_face() {
        for book in books() {
            let layout = laid_out(&book);
            let mut out = [Span::ALL; MAX_SHEETS];
            spans(&layout, &mut out);
            for (index, &span) in out[..layout.count].iter().enumerate() {
                let (top, bottom) = hidden_columns(span);
                for (hidden, side, other) in
                    [(top, 1.0, index.wrapping_sub(1)), (bottom, -1.0, index + 1)]
                {
                    if hidden == 0 {
                        continue;
                    }
                    let sheet = &layout.sheets[index];
                    let neighbour = &layout.sheets[other];
                    for column in 0..=hidden {
                        let s = sheet.arc_length(param(column));
                        for row in [0, Y_STEPS / 2, Y_STEPS] {
                            let y = across(row);
                            let point = face(sheet, s, y, side);
                            let nearest = (0..=4000)
                                .map(|step| {
                                    let t = neighbour.length * step as f32 / 4000.0;
                                    face(neighbour, t, y, -side).distance(point)
                                })
                                .fold(f32::INFINITY, f32::min);
                            assert!(
                                nearest < 2e-4,
                                "sheet {index} column {column} of {hidden} hidden is {nearest} from sheet {other} of {} leaves",
                                book.leaves
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_stacked_book_draws_a_fraction_of_its_triangles() {
        let book = &books()[2];
        let layout = laid_out(book);
        let mut out = [Span::ALL; MAX_SHEETS];
        spans(&layout, &mut out);
        let drawn: u32 = out[..layout.count]
            .iter()
            .map(|span| span.triangles())
            .sum();
        let all = Span::ALL.triangles() * layout.count as u32;
        assert!(drawn * 4 < all, "{drawn} of {all} triangles");
        let closed = laid_out(&Book::default());
        spans(&closed, &mut out);
        let leaf = out[8];
        assert_eq!(leaf, Span::keeping(0, 0));
    }
}
