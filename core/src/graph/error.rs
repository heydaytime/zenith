use crate::gpu::GpuFault;
use crate::pipeline::StillCompiling;

use super::io::PassKind;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PassError {
    #[error("pass `{pass}` is a {actual:?} pass but asked for a {expected:?} recorder")]
    WrongKind {
        pass: &'static str,
        expected: PassKind,
        actual: PassKind,
    },
    #[error("pass `{pass}` failed: {message}")]
    Failed { pass: &'static str, message: String },
    #[error(
        "pass `{pass}` took a single view of history target `{target}` in `resize`; its two textures swap every frame, so build one resource per parity with `ResizeCx::by_parity` and select it with `ByParity::get`"
    )]
    HistoryView {
        pass: &'static str,
        target: &'static str,
    },
    #[error(transparent)]
    Compiling(#[from] StillCompiling),
}

#[derive(Clone, Debug, thiserror::Error)]
pub enum GraphError {
    #[error("the graph was made for a {made:?} output and cannot draw into {given:?}")]
    OutputFormat {
        made: wgpu::TextureFormat,
        given: wgpu::TextureFormat,
    },
    #[error("pass `{pass}` reads mip {mip} of `{target}` before any earlier pass writes it")]
    ReadBeforeWrite {
        pass: &'static str,
        target: &'static str,
        mip: u32,
    },
    #[error("pass `{pass}` declares both {first:?} and {second:?} work")]
    KindConflict {
        pass: &'static str,
        first: PassKind,
        second: PassKind,
    },
    #[error("pass `{pass}` declares no work: add an attachment, `compute()` or `encoder()`")]
    NoWork { pass: &'static str },
    #[error("pass `{pass}`: {detail} can only be declared by a {expected:?} pass")]
    AccessKind {
        pass: &'static str,
        detail: &'static str,
        expected: PassKind,
    },
    #[error(
        "pass `{pass}` attachment `{target}` is {width}x{height} with {samples} samples, but the pass's first attachment is {expected_width}x{expected_height} with {expected_samples}"
    )]
    AttachmentMismatch {
        pass: &'static str,
        target: &'static str,
        width: u32,
        height: u32,
        samples: u32,
        expected_width: u32,
        expected_height: u32,
        expected_samples: u32,
    },
    #[error("pass `{pass}` resolves `{target}` incorrectly: {reason}")]
    BadResolve {
        pass: &'static str,
        target: &'static str,
        reason: &'static str,
    },
    #[error("pass `{pass}` samples `{target}` while also writing the same mips of it")]
    FeedbackLoop {
        pass: &'static str,
        target: &'static str,
    },
    #[error("pass `{pass}` uses mip {mip} of `{target}`, which has {mips} mips")]
    MipOutOfRange {
        pass: &'static str,
        target: &'static str,
        mip: u32,
        mips: u32,
    },
    #[error("pass `{pass}` declares {count} color attachments; at most {max} are allowed")]
    TooManyAttachments {
        pass: &'static str,
        count: usize,
        max: usize,
    },
    #[error("target `{target}` is declared but no pass uses it")]
    UnusedTarget { target: &'static str },
    #[error("no pass writes the output")]
    OutputNeverWritten,
    #[error("target `{target}` with format {format:?} does not support {samples}x multisampling")]
    UnsupportedSamples {
        target: &'static str,
        format: wgpu::TextureFormat,
        samples: u32,
    },
    #[error(
        "target `{target}` resolves to {width}x{height}, beyond the device's {max}-texel limit; lower the output size or the render scale"
    )]
    TargetTooLarge {
        target: &'static str,
        width: u32,
        height: u32,
        max: u32,
    },
    #[error("graph has {count} passes; at most {max} can be timed")]
    TooManyPasses { count: usize, max: usize },
    #[error("pass handle does not belong to this graph")]
    ForeignHandle,
    #[error("GPU timestamp readback failed")]
    TimerReadback,
    #[error(transparent)]
    Pass(#[from] PassError),
    #[error(transparent)]
    Gpu(#[from] GpuFault),
}
