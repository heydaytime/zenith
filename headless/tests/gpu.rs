#![cfg(not(target_arch = "wasm32"))]

use zenith_core::gpu::GpuError;
use zenith_core::{Gpu, wgpu};

#[test]
fn an_instance_without_backends_reports_no_adapter() {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::empty();
    let result = pollster::block_on(Gpu::request(wgpu::Instance::new(desc), None));
    assert!(matches!(result, Err(GpuError::Adapter(_))), "{result:?}");
}

#[test]
fn the_hdr_formats_carry_the_capabilities_their_users_need()
-> Result<(), Box<dyn std::error::Error>> {
    let gpu = pollster::block_on(Gpu::request(Gpu::native_instance(), None))?;
    let plain =
        wgpu::TextureFormatFeatureFlags::FILTERABLE | wgpu::TextureFormatFeatureFlags::BLENDABLE;
    let msaa = plain
        | wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4
        | wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE;
    for (format, needed) in [(gpu.hdr_format(), plain), (gpu.msaa_hdr_format(), msaa)] {
        let features = gpu.format_features(format);
        assert!(features.flags.contains(needed), "{format:?}: {features:?}");
        assert!(
            features
                .allowed_usages
                .contains(wgpu::TextureUsages::RENDER_ATTACHMENT),
            "{format:?}: {features:?}"
        );
    }
    let compact = gpu.format_features(wgpu::TextureFormat::Rg11b10Ufloat);
    if gpu
        .features()
        .contains(wgpu::Features::RG11B10UFLOAT_RENDERABLE)
        && compact.flags.contains(plain)
        && compact
            .allowed_usages
            .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
    {
        assert_eq!(gpu.hdr_format(), wgpu::TextureFormat::Rg11b10Ufloat);
    }
    Ok(())
}
