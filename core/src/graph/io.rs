use glam::UVec2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TargetId(pub(crate) u16);

impl TargetId {
    pub(crate) fn index(self) -> usize {
        usize::from(self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct History {
    pub current: TargetId,
    pub previous: TargetId,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TargetSize {
    Render(f32),
    Output(f32),
    Fixed(u32, u32),
}

impl TargetSize {
    pub(crate) fn resolve(self, render: UVec2, output: UVec2) -> UVec2 {
        let scaled = |base: UVec2, scale: f32| (base.as_vec2() * scale).round().as_uvec2();
        match self {
            Self::Render(scale) => scaled(render, scale),
            Self::Output(scale) => scaled(output, scale),
            Self::Fixed(width, height) => UVec2::new(width, height),
        }
        .max(UVec2::ONE)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetDesc {
    pub label: &'static str,
    pub format: wgpu::TextureFormat,
    pub size: TargetSize,
    pub samples: u32,
    pub max_mips: u32,
    pub usage: wgpu::TextureUsages,
}

impl TargetDesc {
    pub fn new(label: &'static str, format: wgpu::TextureFormat, size: TargetSize) -> Self {
        Self {
            label,
            format,
            size,
            samples: 1,
            max_mips: 1,
            usage: wgpu::TextureUsages::empty(),
        }
    }

    pub fn depth(label: &'static str, size: TargetSize) -> Self {
        Self::new(label, crate::camera::DEPTH_FORMAT, size)
    }

    #[must_use]
    pub fn samples(self, samples: u32) -> Self {
        Self { samples, ..self }
    }

    #[must_use]
    pub fn max_mips(self, max_mips: u32) -> Self {
        Self { max_mips, ..self }
    }

    #[must_use]
    pub fn usage(self, usage: wgpu::TextureUsages) -> Self {
        Self {
            usage: self.usage | usage,
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mips {
    All,
    Level(u32),
}

pub(crate) fn low_bits(count: u32) -> u32 {
    if count >= 32 {
        u32::MAX
    } else {
        (1 << count) - 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorLoad {
    Clear(wgpu::Color),
    Load,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DepthLoad {
    Clear(f32),
    Load,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    Target { id: TargetId, mip: u32 },
    Output,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassKind {
    Raster,
    Compute,
    Encoder,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ColorDecl {
    pub dest: Dest,
    pub load: ColorLoad,
    pub resolve: Option<Dest>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DepthDecl {
    pub id: TargetId,
    pub load: DepthLoad,
    pub write: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    Sample(TargetId, Mips),
    StorageWrite(TargetId, u32),
    Write(TargetId, Mips, wgpu::TextureUsages),
}

impl Access {
    pub(crate) fn target(self) -> TargetId {
        match self {
            Self::Sample(id, _) | Self::StorageWrite(id, _) | Self::Write(id, _, _) => id,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PassIo {
    pub(crate) kinds: Vec<PassKind>,
    pub(crate) colors: Vec<ColorDecl>,
    pub(crate) depth: Option<DepthDecl>,
    pub(crate) accesses: Vec<Access>,
}

impl PassIo {
    fn mark(&mut self, kind: PassKind) {
        if !self.kinds.contains(&kind) {
            self.kinds.push(kind);
        }
    }

    pub fn color(&mut self, target: TargetId, load: ColorLoad) -> &mut Self {
        self.color_mip(target, 0, load)
    }

    pub fn color_mip(&mut self, target: TargetId, mip: u32, load: ColorLoad) -> &mut Self {
        self.mark(PassKind::Raster);
        self.colors.push(ColorDecl {
            dest: Dest::Target { id: target, mip },
            load,
            resolve: None,
        });
        self
    }

    pub fn color_resolved(&mut self, msaa: TargetId, resolve: Dest, load: ColorLoad) -> &mut Self {
        self.mark(PassKind::Raster);
        self.colors.push(ColorDecl {
            dest: Dest::Target { id: msaa, mip: 0 },
            load,
            resolve: Some(resolve),
        });
        self
    }

    pub fn output(&mut self, load: ColorLoad) -> &mut Self {
        self.mark(PassKind::Raster);
        self.colors.push(ColorDecl {
            dest: Dest::Output,
            load,
            resolve: None,
        });
        self
    }

    pub fn depth(&mut self, target: TargetId, load: DepthLoad) -> &mut Self {
        self.mark(PassKind::Raster);
        self.depth = Some(DepthDecl {
            id: target,
            load,
            write: true,
        });
        self
    }

    pub fn depth_read_only(&mut self, target: TargetId) -> &mut Self {
        self.mark(PassKind::Raster);
        self.depth = Some(DepthDecl {
            id: target,
            load: DepthLoad::Load,
            write: false,
        });
        self
    }

    pub fn sample(&mut self, target: TargetId) -> &mut Self {
        self.accesses.push(Access::Sample(target, Mips::All));
        self
    }

    pub fn sample_mip(&mut self, target: TargetId, mip: u32) -> &mut Self {
        self.accesses.push(Access::Sample(target, Mips::Level(mip)));
        self
    }

    pub fn compute(&mut self) -> &mut Self {
        self.mark(PassKind::Compute);
        self
    }

    pub fn storage_write(&mut self, target: TargetId, mip: u32) -> &mut Self {
        self.accesses.push(Access::StorageWrite(target, mip));
        self
    }

    pub fn encoder(&mut self) -> &mut Self {
        self.mark(PassKind::Encoder);
        self
    }

    pub fn encoder_write(
        &mut self,
        target: TargetId,
        mips: Mips,
        usage: wgpu::TextureUsages,
    ) -> &mut Self {
        self.mark(PassKind::Encoder);
        self.accesses.push(Access::Write(target, mips, usage));
        self
    }
}
