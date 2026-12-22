use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryCategory {
    RenderTargets,
    Textures,
    Meshes,
    Buffers,
    Readback,
}

impl MemoryCategory {
    pub const ALL: [Self; 5] = [
        Self::RenderTargets,
        Self::Textures,
        Self::Meshes,
        Self::Buffers,
        Self::Readback,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::RenderTargets => "render targets",
            Self::Textures => "textures",
            Self::Meshes => "meshes",
            Self::Buffers => "buffers",
            Self::Readback => "readback",
        }
    }

    const fn index(self) -> usize {
        self as usize
    }
}

const DEFAULT_BUDGET: u64 = 1 << 30;

#[derive(Debug)]
struct Ledger {
    bytes: [AtomicU64; MemoryCategory::ALL.len()],
    budget: AtomicU64,
}

#[derive(Clone, Debug)]
pub struct MemoryTracker {
    ledger: Arc<Ledger>,
}

impl Default for MemoryTracker {
    fn default() -> Self {
        Self {
            ledger: Arc::new(Ledger {
                bytes: std::array::from_fn(|_| AtomicU64::new(0)),
                budget: AtomicU64::new(DEFAULT_BUDGET),
            }),
        }
    }
}

impl MemoryTracker {
    pub fn register(&self, category: MemoryCategory, bytes: u64) -> MemoryEntry {
        self.ledger.bytes[category.index()].fetch_add(bytes, Ordering::Relaxed);
        MemoryEntry {
            tracker: self.clone(),
            category,
            bytes,
        }
    }

    pub fn set_budget(&self, bytes: u64) {
        self.ledger.budget.store(bytes, Ordering::Relaxed);
    }

    pub fn report(&self) -> MemoryReport {
        MemoryReport {
            bytes: std::array::from_fn(|index| self.ledger.bytes[index].load(Ordering::Relaxed)),
            budget: self.ledger.budget.load(Ordering::Relaxed),
        }
    }
}

#[derive(Debug)]
pub struct MemoryEntry {
    tracker: MemoryTracker,
    category: MemoryCategory,
    bytes: u64,
}

impl Drop for MemoryEntry {
    fn drop(&mut self) {
        self.tracker.ledger.bytes[self.category.index()].fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryReport {
    bytes: [u64; MemoryCategory::ALL.len()],
    budget: u64,
}

impl MemoryReport {
    pub fn bytes(&self, category: MemoryCategory) -> u64 {
        self.bytes[category.index()]
    }

    pub fn total(&self) -> u64 {
        self.bytes.iter().sum()
    }

    pub fn budget(&self) -> u64 {
        self.budget
    }

    pub fn over_budget(&self) -> bool {
        self.total() > self.budget
    }
}

#[derive(Debug)]
pub struct TrackedBuffer {
    buffer: wgpu::Buffer,
    _entry: MemoryEntry,
}

impl TrackedBuffer {
    pub(crate) fn new(buffer: wgpu::Buffer, entry: MemoryEntry) -> Self {
        Self {
            buffer,
            _entry: entry,
        }
    }
}

impl Deref for TrackedBuffer {
    type Target = wgpu::Buffer;

    fn deref(&self) -> &wgpu::Buffer {
        &self.buffer
    }
}

#[derive(Debug)]
pub struct TrackedTexture {
    texture: wgpu::Texture,
    _entry: MemoryEntry,
}

impl TrackedTexture {
    pub(crate) fn new(texture: wgpu::Texture, entry: MemoryEntry) -> Self {
        Self {
            texture,
            _entry: entry,
        }
    }
}

impl Deref for TrackedTexture {
    type Target = wgpu::Texture;

    fn deref(&self) -> &wgpu::Texture {
        &self.texture
    }
}
