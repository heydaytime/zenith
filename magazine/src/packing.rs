use crate::book::{Layout, MAX_SHEETS, SheetKind};
use crate::shape::{MAX_SEGMENTS, SheetShape};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SheetGpu {
    pub segments: [[f32; 4]; 2 * MAX_SEGMENTS],
    pub free: [f32; 4],
    pub root: [f32; 4],
    pub info: [f32; 4],
    pub look: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SceneGpu {
    pub model: [[f32; 4]; 4],
    pub previous_model: [[f32; 4]; 4],
    pub normal_model: [[f32; 4]; 4],
    pub shadow_view_proj: [[f32; 4]; 4],
    pub key_position: [f32; 4],
    pub key_color: [f32; 4],
    pub key_axis: [f32; 4],
    pub fill: [f32; 4],
    pub kicker: [f32; 4],
    pub environment: [f32; 4],
    pub paper: [f32; 4],
    pub table: [f32; 4],
    pub shadow: [f32; 4],
    pub screen: [f32; 4],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FaceLook {
    pub textured: bool,
    pub gloss: f32,
}

pub fn kind_code(kind: SheetKind) -> f32 {
    match kind {
        SheetKind::FrontCover => 0.0,
        SheetKind::Leaf(_) => 1.0,
        SheetKind::BackCover => 2.0,
        SheetKind::Spine => 3.0,
    }
}

pub fn pack_sheet(
    shape: &SheetShape,
    kind: SheetKind,
    index: usize,
    faces: [FaceLook; 2],
) -> SheetGpu {
    let mut segments = [[0.0; 4]; 2 * MAX_SEGMENTS];
    for (pair, segment) in segments
        .as_chunks_mut::<2>()
        .0
        .iter_mut()
        .zip(&shape.segments)
    {
        pair[0] = [segment.start, segment.end, segment.curvature, segment.angle];
        pair[1] = [segment.origin.x, segment.origin.y, 0.0, 0.0];
    }
    let flag = |face: FaceLook| if face.textured { 1.0 } else { 0.0 };
    SheetGpu {
        segments,
        free: [shape.hinge, shape.length, shape.turn, shape.bend],
        root: [shape.root.x, shape.root.y, shape.skew, shape.edge_y()],
        info: [
            shape.thickness,
            shape.count.max(1) as f32,
            kind_code(kind),
            index as f32,
        ],
        look: [
            flag(faces[0]),
            flag(faces[1]),
            faces[0].gloss,
            faces[1].gloss,
        ],
    }
}

pub fn pack_layout(
    layout: &Layout,
    looks: impl Fn(SheetKind) -> [FaceLook; 2],
    out: &mut [SheetGpu; MAX_SHEETS],
) {
    let sheets = layout.sheets.iter().zip(&layout.kinds);
    for (index, (slot, (shape, kind))) in out[..layout.count].iter_mut().zip(sheets).enumerate() {
        *slot = pack_sheet(shape, *kind, index, looks(*kind));
    }
}
