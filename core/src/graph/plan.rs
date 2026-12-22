use glam::UVec2;

use super::error::GraphError;
use super::io::{
    Access, ColorLoad, DepthLoad, Dest, PassIo, PassKind, TargetDesc, TargetId, low_bits,
};
use crate::texture::{full_mip_count, mip_extent};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lifetime {
    Transient,
    History { pair: u16, previous: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DeclaredTarget {
    pub desc: TargetDesc,
    pub lifetime: Lifetime,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DeclaredPass<'a> {
    pub name: &'static str,
    pub io: &'a PassIo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Extents {
    pub render: UVec2,
    pub output: UVec2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PhysicalRef {
    Single(usize),
    Pair {
        textures: [usize; 2],
        previous: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlannedTarget {
    pub desc: TargetDesc,
    pub extent: UVec2,
    pub mips: u32,
    pub physical: PhysicalRef,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PhysicalDesc {
    pub label: &'static str,
    pub format: wgpu::TextureFormat,
    pub extent: UVec2,
    pub samples: u32,
    pub mips: u32,
    pub usage: wgpu::TextureUsages,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlannedColor {
    pub dest: Dest,
    pub load: ColorLoad,
    pub store: bool,
    pub resolve: Option<Dest>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PlannedDepth {
    pub id: TargetId,
    pub load: DepthLoad,
    pub store: bool,
    pub write: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlannedPass {
    pub kind: PassKind,
    pub colors: Vec<PlannedColor>,
    pub depth: Option<PlannedDepth>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Plan {
    pub targets: Vec<PlannedTarget>,
    pub physical: Vec<PhysicalDesc>,
    pub passes: Vec<PlannedPass>,
}

#[derive(Clone, Copy)]
struct Shape {
    extent: UVec2,
    samples: u32,
    label: &'static str,
}

struct Ledger<'a> {
    targets: &'a [DeclaredTarget],
    extents: Vec<UVec2>,
    mips: Vec<u32>,
    usage: Vec<wgpu::TextureUsages>,
    written: Vec<u32>,
    first_use: Vec<Option<usize>>,
    last_use: Vec<usize>,
    last_read: Vec<Option<usize>>,
    output_written: bool,
}

struct PassScan {
    name: &'static str,
    index: usize,
    reads: Vec<(TargetId, u32)>,
    writes: Vec<(TargetId, u32)>,
    samples: Vec<(TargetId, u32)>,
    shape: Option<Shape>,
}

impl Ledger<'_> {
    fn label(&self, id: TargetId) -> &'static str {
        self.targets[id.index()].desc.label
    }

    fn mip_mask(&self, scan: &PassScan, id: TargetId, mip: u32) -> Result<u32, GraphError> {
        let mips = self.mips[id.index()];
        if mip >= mips {
            return Err(GraphError::MipOutOfRange {
                pass: scan.name,
                target: self.label(id),
                mip,
                mips,
            });
        }
        Ok(1 << mip)
    }

    fn attachment_shape(&self, id: TargetId, mip: u32) -> Shape {
        let extent = self.extents[id.index()];
        let (width, height) = mip_extent(extent.x, extent.y, mip);
        Shape {
            extent: UVec2::new(width, height),
            samples: self.targets[id.index()].desc.samples,
            label: self.label(id),
        }
    }

    fn dest_shape(&self, dest: Dest, output: UVec2) -> Shape {
        match dest {
            Dest::Target { id, mip } => self.attachment_shape(id, mip),
            Dest::Output => Shape {
                extent: output,
                samples: 1,
                label: "output",
            },
        }
    }

    fn match_shape(scan: &mut PassScan, shape: Shape) -> Result<(), GraphError> {
        match scan.shape {
            None => {
                scan.shape = Some(shape);
                Ok(())
            }
            Some(expected)
                if expected.extent == shape.extent && expected.samples == shape.samples =>
            {
                Ok(())
            }
            Some(expected) => Err(GraphError::AttachmentMismatch {
                pass: scan.name,
                target: shape.label,
                width: shape.extent.x,
                height: shape.extent.y,
                samples: shape.samples,
                expected_width: expected.extent.x,
                expected_height: expected.extent.y,
                expected_samples: expected.samples,
            }),
        }
    }

    fn scan_colors(
        &mut self,
        scan: &mut PassScan,
        io: &PassIo,
        output: UVec2,
    ) -> Result<(), GraphError> {
        if io.colors.len() > super::MAX_COLOR_ATTACHMENTS {
            return Err(GraphError::TooManyAttachments {
                pass: scan.name,
                count: io.colors.len(),
                max: super::MAX_COLOR_ATTACHMENTS,
            });
        }
        for color in &io.colors {
            let shape = self.dest_shape(color.dest, output);
            Self::match_shape(scan, shape)?;
            if let Dest::Target { id, mip } = color.dest {
                let mask = self.mip_mask(scan, id, mip)?;
                if color.load == ColorLoad::Load {
                    scan.reads.push((id, mask));
                }
                scan.writes.push((id, mask));
                self.usage[id.index()] |= wgpu::TextureUsages::RENDER_ATTACHMENT;
            } else {
                self.output_written = true;
            }
            if let Some(resolve) = color.resolve {
                self.scan_resolve(scan, shape, resolve, output)?;
            }
        }
        if let Some(depth) = io.depth {
            Self::match_shape(scan, self.attachment_shape(depth.id, 0))?;
            if depth.load == DepthLoad::Load {
                scan.reads.push((depth.id, 1));
            }
            if depth.write {
                scan.writes.push((depth.id, 1));
            }
            self.usage[depth.id.index()] |= wgpu::TextureUsages::RENDER_ATTACHMENT;
        }
        Ok(())
    }

    fn scan_resolve(
        &mut self,
        scan: &mut PassScan,
        source: Shape,
        resolve: Dest,
        output: UVec2,
    ) -> Result<(), GraphError> {
        let shape = self.dest_shape(resolve, output);
        let reason = if source.samples <= 1 {
            Some("the source is not multisampled")
        } else if shape.samples != 1 {
            Some("the resolve target is multisampled")
        } else if shape.extent != source.extent {
            Some("the resolve target size differs from the source")
        } else {
            None
        };
        if let Some(reason) = reason {
            return Err(GraphError::BadResolve {
                pass: scan.name,
                target: shape.label,
                reason,
            });
        }
        match resolve {
            Dest::Target { id, mip } => {
                let mask = self.mip_mask(scan, id, mip)?;
                scan.writes.push((id, mask));
                self.usage[id.index()] |= wgpu::TextureUsages::RENDER_ATTACHMENT;
            }
            Dest::Output => self.output_written = true,
        }
        Ok(())
    }

    fn scan_accesses(
        &mut self,
        scan: &mut PassScan,
        io: &PassIo,
        kind: PassKind,
    ) -> Result<(), GraphError> {
        for access in &io.accesses {
            let require = |expected: PassKind, detail| {
                if kind == expected {
                    Ok(())
                } else {
                    Err(GraphError::AccessKind {
                        pass: scan.name,
                        detail,
                        expected,
                    })
                }
            };
            match *access {
                Access::Sample(id, mips) => {
                    let mask = self.mips_mask(scan, id, mips)?;
                    scan.reads.push((id, mask));
                    scan.samples.push((id, mask));
                    self.usage[id.index()] |= wgpu::TextureUsages::TEXTURE_BINDING;
                }
                Access::StorageWrite(id, mip) => {
                    require(PassKind::Compute, "storage writes")?;
                    let mask = self.mip_mask(scan, id, mip)?;
                    scan.writes.push((id, mask));
                    self.usage[id.index()] |= wgpu::TextureUsages::STORAGE_BINDING;
                }
                Access::Write(id, mips, usage) => {
                    require(PassKind::Encoder, "encoder writes")?;
                    let mask = self.mips_mask(scan, id, mips)?;
                    scan.writes.push((id, mask));
                    self.usage[id.index()] |= usage;
                }
            }
        }
        Ok(())
    }

    fn mips_mask(
        &self,
        scan: &PassScan,
        id: TargetId,
        mips: super::io::Mips,
    ) -> Result<u32, GraphError> {
        match mips {
            super::io::Mips::All => Ok(low_bits(self.mips[id.index()])),
            super::io::Mips::Level(mip) => self.mip_mask(scan, id, mip),
        }
    }

    fn check_reads(&self, scan: &PassScan, kind: PassKind) -> Result<(), GraphError> {
        if kind != PassKind::Encoder {
            for (sampled, sample_mask) in &scan.samples {
                let overlaps = scan
                    .writes
                    .iter()
                    .any(|(written, mask)| written == sampled && mask & sample_mask != 0);
                if overlaps {
                    return Err(GraphError::FeedbackLoop {
                        pass: scan.name,
                        target: self.label(*sampled),
                    });
                }
            }
        }
        for (id, mask) in &scan.reads {
            if self.targets[id.index()].lifetime != Lifetime::Transient {
                continue;
            }
            let missing = mask & !self.written[id.index()];
            if missing != 0 {
                return Err(GraphError::ReadBeforeWrite {
                    pass: scan.name,
                    target: self.label(*id),
                    mip: missing.trailing_zeros(),
                });
            }
        }
        Ok(())
    }

    fn commit(&mut self, scan: &PassScan) {
        for (id, mask) in &scan.writes {
            self.written[id.index()] |= mask;
        }
        for (id, _) in scan.reads.iter().chain(&scan.writes) {
            let slot = id.index();
            self.first_use[slot].get_or_insert(scan.index);
            self.last_use[slot] = scan.index;
        }
        for (id, _) in &scan.reads {
            self.last_read[id.index()] = Some(scan.index);
        }
    }

    fn keeps(&self, id: TargetId, pass: usize) -> bool {
        self.targets[id.index()].lifetime != Lifetime::Transient
            || self.last_read[id.index()].is_some_and(|read| read > pass)
    }
}

fn single_kind(name: &'static str, io: &PassIo) -> Result<PassKind, GraphError> {
    match io.kinds.as_slice() {
        [kind] => Ok(*kind),
        [] => Err(GraphError::NoWork { pass: name }),
        [first, second, ..] => Err(GraphError::KindConflict {
            pass: name,
            first: *first,
            second: *second,
        }),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Device<'a> {
    pub supports_samples: &'a dyn Fn(wgpu::TextureFormat, u32) -> bool,
    pub max_dimension: u32,
    pub memoryless: bool,
}

fn memoryless(
    ledger: &Ledger<'_>,
    passes: &[DeclaredPass<'_>],
    planned: &[PlannedPass],
    index: usize,
) -> bool {
    let id = TargetId(index as u16);
    let target = Dest::Target { id, mip: 0 };
    ledger.targets[index].lifetime == Lifetime::Transient
        && ledger.mips[index] == 1
        && ledger.usage[index] == wgpu::TextureUsages::RENDER_ATTACHMENT
        && passes
            .iter()
            .all(|pass| pass.io.accesses.iter().all(|access| access.target() != id))
        && planned.iter().all(|pass| {
            pass.colors.iter().all(|color| {
                color.resolve != Some(target)
                    && (color.dest != target
                        || (matches!(color.load, ColorLoad::Clear(_)) && !color.store))
            }) && pass.depth.is_none_or(|depth| {
                depth.id != id
                    || (matches!(depth.load, DepthLoad::Clear(_)) && depth.write && !depth.store)
            })
        })
}

pub(crate) fn plan(
    targets: &[DeclaredTarget],
    passes: &[DeclaredPass<'_>],
    extents: Extents,
    device: Device<'_>,
) -> Result<Plan, GraphError> {
    let resolved: Vec<UVec2> = targets
        .iter()
        .map(|target| target.desc.size.resolve(extents.render, extents.output))
        .collect();
    for (target, extent) in targets.iter().zip(&resolved) {
        let desc = target.desc;
        if extent.max_element() > device.max_dimension {
            return Err(GraphError::TargetTooLarge {
                target: desc.label,
                width: extent.x,
                height: extent.y,
                max: device.max_dimension,
            });
        }
        if desc.samples > 1 && !(device.supports_samples)(desc.format, desc.samples) {
            return Err(GraphError::UnsupportedSamples {
                target: desc.label,
                format: desc.format,
                samples: desc.samples,
            });
        }
    }
    let mut ledger = Ledger {
        targets,
        mips: targets
            .iter()
            .zip(&resolved)
            .map(|(target, extent)| {
                target
                    .desc
                    .max_mips
                    .clamp(1, full_mip_count(extent.x, extent.y))
            })
            .collect(),
        extents: resolved,
        usage: targets.iter().map(|target| target.desc.usage).collect(),
        written: vec![0; targets.len()],
        first_use: vec![None; targets.len()],
        last_use: vec![0; targets.len()],
        last_read: vec![None; targets.len()],
        output_written: false,
    };
    let mut kinds = Vec::with_capacity(passes.len());
    for (index, pass) in passes.iter().enumerate() {
        let kind = single_kind(pass.name, pass.io)?;
        let mut scan = PassScan {
            name: pass.name,
            index,
            reads: Vec::new(),
            writes: Vec::new(),
            samples: Vec::new(),
            shape: None,
        };
        ledger.scan_colors(&mut scan, pass.io, extents.output)?;
        ledger.scan_accesses(&mut scan, pass.io, kind)?;
        ledger.check_reads(&scan, kind)?;
        ledger.commit(&scan);
        kinds.push(kind);
    }
    if !ledger.output_written {
        return Err(GraphError::OutputNeverWritten);
    }
    let first_use: Vec<usize> = ledger
        .first_use
        .iter()
        .zip(targets)
        .map(|(first, target)| {
            first.ok_or(GraphError::UnusedTarget {
                target: target.desc.label,
            })
        })
        .collect::<Result<_, _>>()?;
    let planned_passes: Vec<PlannedPass> = passes
        .iter()
        .zip(kinds)
        .enumerate()
        .map(|(index, (pass, kind))| PlannedPass {
            kind,
            colors: pass
                .io
                .colors
                .iter()
                .map(|color| PlannedColor {
                    dest: color.dest,
                    load: color.load,
                    store: match color.dest {
                        Dest::Target { id, .. } => ledger.keeps(id, index),
                        Dest::Output => true,
                    },
                    resolve: color.resolve,
                })
                .collect(),
            depth: pass.io.depth.map(|depth| PlannedDepth {
                id: depth.id,
                load: depth.load,
                store: depth.write && ledger.keeps(depth.id, index),
                write: depth.write,
            }),
        })
        .collect();
    if device.memoryless {
        for index in 0..targets.len() {
            if memoryless(&ledger, passes, &planned_passes, index) {
                ledger.usage[index] |= wgpu::TextureUsages::TRANSIENT_ATTACHMENT;
            }
        }
    }
    let (physical, refs) = assign_physical(&ledger, &first_use);
    Ok(Plan {
        targets: targets
            .iter()
            .enumerate()
            .map(|(index, target)| PlannedTarget {
                desc: target.desc,
                extent: ledger.extents[index],
                mips: ledger.mips[index],
                physical: refs[index],
            })
            .collect(),
        physical,
        passes: planned_passes,
    })
}

fn physical_desc(ledger: &Ledger<'_>, index: usize, usage: wgpu::TextureUsages) -> PhysicalDesc {
    let desc = ledger.targets[index].desc;
    PhysicalDesc {
        label: desc.label,
        format: desc.format,
        extent: ledger.extents[index],
        samples: desc.samples,
        mips: ledger.mips[index],
        usage,
    }
}

fn assign_physical(
    ledger: &Ledger<'_>,
    first_use: &[usize],
) -> (Vec<PhysicalDesc>, Vec<PhysicalRef>) {
    let count = ledger.targets.len();
    let mut physical: Vec<PhysicalDesc> = Vec::new();
    let mut busy_until: Vec<Option<usize>> = Vec::new();
    let mut assignments: Vec<(usize, PhysicalRef)> = Vec::with_capacity(count);
    for index in 0..count {
        match ledger.targets[index].lifetime {
            Lifetime::Transient | Lifetime::History { previous: true, .. } => {}
            Lifetime::History {
                pair,
                previous: false,
            } => {
                let halves: Vec<(usize, bool)> = (0..count)
                    .filter_map(|other| match ledger.targets[other].lifetime {
                        Lifetime::History { pair: p, previous } if p == pair => {
                            Some((other, previous))
                        }
                        _ => None,
                    })
                    .collect();
                let usage = halves
                    .iter()
                    .fold(wgpu::TextureUsages::empty(), |usage, (half, _)| {
                        usage | ledger.usage[*half]
                    });
                let textures = [physical.len(), physical.len() + 1];
                physical.push(physical_desc(ledger, index, usage));
                physical.push(physical_desc(ledger, index, usage));
                busy_until.extend([None, None]);
                assignments.extend(
                    halves
                        .into_iter()
                        .map(|(half, previous)| (half, PhysicalRef::Pair { textures, previous })),
                );
            }
        }
    }
    let mut transients: Vec<usize> = (0..count)
        .filter(|index| ledger.targets[*index].lifetime == Lifetime::Transient)
        .collect();
    transients.sort_by_key(|index| first_use[*index]);
    for index in transients {
        let wanted = physical_desc(ledger, index, ledger.usage[index]);
        let first = first_use[index];
        let reusable = physical
            .iter()
            .zip(&busy_until)
            .position(|(candidate, busy)| {
                busy.is_some_and(|until| until < first)
                    && PhysicalDesc {
                        label: candidate.label,
                        ..wanted
                    } == *candidate
            });
        let slot = reusable.unwrap_or_else(|| {
            physical.push(wanted);
            busy_until.push(None);
            physical.len() - 1
        });
        busy_until[slot] = Some(ledger.last_use[index]);
        assignments.push((index, PhysicalRef::Single(slot)));
    }
    assignments.sort_by_key(|(index, _)| *index);
    (
        physical,
        assignments
            .into_iter()
            .map(|(_, physical)| physical)
            .collect(),
    )
}

#[cfg(test)]
mod tests;
