pub mod book;
mod buried;
mod commands;
mod env;
mod mask;
pub mod mesh;
mod packing;
pub mod pick;
mod quality;
mod reflection;
mod render;
mod rig;
pub mod shaders;
pub mod shape;
pub mod slots;

use zenith_core::assets::{AssetServer, TextureHandle};
use zenith_core::camera::{Camera, CameraHistory};
use zenith_core::glam::{Mat4, UVec2, Vec2, Vec3};
use zenith_core::quality::{Quality, Recipe};
use zenith_core::scene::{RenderCx, Scene, SceneInit, UpdateCx};
use zenith_core::{Gpu, ZenithError};
use zenith_post::{
    AoSettings, DofSettings, FinishSettings, GrainSettings, LensSettings, TaaSettings, Tonemapper,
};

use book::{Book, Layout, MAX_SHEETS};
pub use commands::Look;
use mesh::Span;
use packing::{SceneGpu, SheetGpu, pack_layout};
use pick::View;
use quality::Level;
use render::{Built, MagazineWorld, PostLook, SHADOW_SIZE, Stage, Variant, build};
pub use rig::{Rig, Studio, UNIT_METERS};
use slots::Slots;

const SENSOR_HALF_HEIGHT_MM: f32 = 12.0;
const SHADOW_MAX_FILTER: f32 = 0.16;
const TABLE_REFLECTION: f32 = 0.25;
const SETTLE_FRAMES: u32 = 32;
const REST_FRAMES: u32 = 6;
const NEUTRAL_TOE: f32 = 6.25;
const NEUTRAL_TOE_OUT: f32 = 0.04;

fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn neutral_inverse(target: Vec3) -> Vec3 {
    let low = target.min_element();
    if low < NEUTRAL_TOE_OUT {
        target - low + (low / NEUTRAL_TOE).sqrt()
    } else {
        target + NEUTRAL_TOE_OUT
    }
}

pub fn table_albedo(target_srgb: Vec3, exposure: f32, irradiance: f32) -> Vec3 {
    let radiance = neutral_inverse(linear(target_srgb)) / exposure.max(1.0e-6);
    (radiance * std::f32::consts::PI / irradiance.max(1.0e-6)).min(Vec3::splat(0.9))
}

pub fn linear(color: Vec3) -> Vec3 {
    Vec3::new(
        srgb_to_linear(color.x),
        srgb_to_linear(color.y),
        srgb_to_linear(color.z),
    )
}

fn post_look() -> PostLook {
    PostLook {
        finish: FinishSettings {
            exposure: 1.0,
            tonemapper: Tonemapper::PbrNeutral,
            bloom_strength: 0.025,
            dither: true,
            lens: LensSettings {
                chromatic_aberration: 0.0,
                vignette: 0.0,
            },
            grain: GrainSettings {
                intensity: 0.012,
                ..GrainSettings::default()
            },
            ..FinishSettings::default()
        },
        taa: TaaSettings::default(),
        dof: DofSettings {
            max_radius: 0.012,
            ..DofSettings::default()
        },
        ao: AoSettings {
            radius: 0.08,
            falloff: 0.6,
            power: 1.4,
            max_radius: 0.08,
            ..AoSettings::default()
        },
    }
}

#[derive(Debug)]
pub struct MagazineScene {
    built: Built,
    variant: Variant,
    idle: [Option<Built>; Variant::COUNT],
    level: Level,
    world: MagazineWorld,
    look: Look,
    book: Book,
    layout: Box<Layout>,
    sheets: Box<[SheetGpu; MAX_SHEETS]>,
    previous_sheets: Box<[SheetGpu; MAX_SHEETS]>,
    previous_model: Option<Mat4>,
    camera: Camera,
    history: CameraHistory,
    slots: Slots,
    revision: u64,
    extent: UVec2,
    baked: Option<Studio>,
    shadowed: Option<ShadowFrame>,
    shadowed_sheets: Box<[SheetGpu; MAX_SHEETS]>,
    ready: bool,
    prints: u64,
    fingerprint: Option<Fingerprint>,
    quiet_frames: u32,
    posed: Look,
    still_frames: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ShadowFrame {
    shadow_view_proj: [[f32; 4]; 4],
    model: [[f32; 4]; 4],
    count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Fingerprint {
    look: Look,
    extent: UVec2,
    render_scale: f32,
    prints: u64,
    mask: mask::MaskParams,
    post: PostLook,
}

impl MagazineScene {
    pub const NAME: &'static str = "magazine";

    pub fn new(init: &mut SceneInit<'_>) -> Result<Self, ZenithError> {
        let gpu = init.gpu;
        let look = Look::default();
        let level = quality::level(Quality::TOP);
        let world = MagazineWorld {
            stage: Stage::new(gpu),
            post: post_look(),
            mask: level.mask(),
            sheet_count: 0,
            spans: [Span::ALL; MAX_SHEETS],
            redraw_shadow: true,
            reflect: false,
        };
        let variant = level.variant(look.f_stop);
        let built = build(gpu, init.output_format, &world, variant)?;
        let mut scene = Self {
            built,
            variant,
            idle: std::array::from_fn(|_| None),
            level,
            world,
            camera: look.camera(),
            look,
            book: Book::default(),
            layout: Box::default(),
            sheets: Box::new([SheetGpu::default(); MAX_SHEETS]),
            previous_sheets: Box::new([SheetGpu::default(); MAX_SHEETS]),
            previous_model: None,
            history: CameraHistory::default(),
            slots: Slots::default(),
            revision: u64::MAX,
            extent: UVec2::ONE,
            baked: None,
            shadowed: None,
            shadowed_sheets: Box::new([SheetGpu::default(); MAX_SHEETS]),
            ready: false,
            prints: 0,
            fingerprint: None,
            quiet_frames: 0,
            posed: look,
            still_frames: 0,
        };
        scene.book.width = scene.look.width;
        scene.book.thickness = scene.look.thickness;
        scene.book.leaves = scene.look.leaves;
        scene.book.layout_into(&mut scene.layout);
        Ok(scene)
    }

    pub fn book(&self) -> &Book {
        &self.book
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    pub fn view(&self) -> View {
        View {
            view_proj: self.camera.projection(self.extent) * self.camera.view(),
            eye: self.camera.position,
            model: self.look.model(),
            mirrored: self.look.mirrored,
        }
    }

    fn refresh_prints(&mut self, gpu: &Gpu, assets: &AssetServer) {
        let changed = self.slots.take_changed();
        if !changed && assets.revision() == self.revision {
            return;
        }
        self.revision = assets.revision();
        self.prints += 1;
        let slots = &self.slots;
        let layout = &self.layout;
        let blank = self.world.stage.blank().clone();
        let view = |slot: Option<u32>| match slots.shown(assets, slot) {
            Some(handle) => assets.texture(handle),
            None => &blank,
        };
        let views: [[&zenith_core::wgpu::TextureView; 2]; MAX_SHEETS] =
            std::array::from_fn(|sheet| {
                let kind = if sheet < layout.count {
                    layout.kinds[sheet]
                } else {
                    book::SheetKind::Spine
                };
                slots::faces(kind).map(view)
            });
        self.world.stage.set_prints(gpu, |sheet| views[sheet]);
    }

    fn focus_distance(&self) -> f32 {
        if self.look.focus_distance > 0.0 {
            return self.look.focus_distance;
        }
        let view = self.view();
        let hit = pick::pick(&view, &self.layout, Vec2::ZERO);
        if hit.distance > 0.0 && hit.part != pick::Part::Table && !self.in_flight(&hit) {
            return hit.distance;
        }
        let center = view.model.transform_point3(Vec3::ZERO);
        (center - self.camera.position)
            .dot(self.camera.forward())
            .max(0.05)
    }

    fn in_flight(&self, hit: &pick::Hit) -> bool {
        let turning = |angle: f32| angle > 0.0 && angle < std::f32::consts::PI;
        match hit.part {
            pick::Part::FrontOutside | pick::Part::FrontInside => turning(self.look.cover),
            pick::Part::BackOutside | pick::Part::BackInside => turning(self.look.back),
            pick::Part::LeafFront | pick::Part::LeafBack => hit
                .leaf
                .and_then(|leaf| self.look.poses.get(leaf as usize))
                .is_some_and(|pose| turning(pose.turn)),
            _ => false,
        }
    }

    fn select(&mut self, gpu: &Gpu, variant: Variant) -> Result<(), ZenithError> {
        if variant == self.variant {
            return Ok(());
        }
        let next = match self.idle[variant.index()].take() {
            Some(built) => built,
            None => build(gpu, self.built.graph.output_format(), &self.world, variant)?,
        };
        if gpu.compiling() > 0 {
            self.idle[variant.index()] = Some(next);
            return Ok(());
        }
        let mut previous = std::mem::replace(&mut self.built, next);
        previous.graph.release_targets(gpu)?;
        self.idle[self.variant.index()] = Some(previous);
        self.variant = variant;
        Ok(())
    }

    fn update_post(&mut self) {
        self.world.post.finish.exposure = self.look.exposure.exp2();
        if !self.variant.dof {
            return;
        }
        let focus = self.focus_distance();
        let dof = &mut self.world.post.dof;
        dof.f_stop = self.look.f_stop.max(0.5);
        let focal_mm = SENSOR_HALF_HEIGHT_MM / (self.camera.fov_y * 0.5).tan();
        dof.focal_length_mm = focal_mm / UNIT_METERS;
        dof.focus_distance = focus;
    }

    fn scene_uniform(&self, model: Mat4) -> SceneGpu {
        let look = &self.look;
        let lights = look.rig.lights();
        let (shadow_view_proj, width, depth_range) =
            look.shadow_frame(model, SHADOW_SIZE, SHADOW_MAX_FILTER);
        let paper = linear(look.paper);
        let table = table_albedo(
            look.table,
            look.exposure.exp2(),
            look.rig.table_irradiance(),
        );
        let mirror = if look.mirrored { -1.0 } else { 1.0 };
        let (sin, cos) = look.rig.rotation.sin_cos();
        let penumbra = depth_range * look.rig.penumbra_scale() / width;
        SceneGpu {
            model: model.to_cols_array_2d(),
            previous_model: self.previous_model.unwrap_or(model).to_cols_array_2d(),
            normal_model: model.inverse().transpose().to_cols_array_2d(),
            shadow_view_proj: shadow_view_proj.to_cols_array_2d(),
            key_position: lights.key_position.extend(lights.pool_floor).to_array(),
            key_color: lights.key_color.extend(lights.cos_inner).to_array(),
            key_axis: lights.key_axis.extend(lights.cos_outer).to_array(),
            fill: lights.fill.extend(lights.fill_irradiance).to_array(),
            kicker: lights.kicker.extend(lights.kicker_irradiance).to_array(),
            environment: [look.rig.environment, cos, sin, env::Environment::max_lod()],
            paper: paper.extend(mirror).to_array(),
            table: table.extend(TABLE_REFLECTION).to_array(),
            shadow: [
                1.0 / SHADOW_SIZE as f32,
                penumbra,
                SHADOW_MAX_FILTER,
                width / SHADOW_SIZE as f32,
            ],
            screen: [
                self.world.mask.step as f32,
                if self.world.reflect { 1.0 } else { 0.0 },
                0.0,
                0.0,
            ],
        }
    }

    fn upload(&mut self, gpu: &Gpu, assets: &AssetServer) {
        let slots = &self.slots;
        pack_layout(
            &self.layout,
            |kind| slots.looks(assets, kind),
            &mut self.sheets,
        );
        let count = self.layout.count;
        if self.previous_model.is_none() {
            self.previous_sheets[..count].copy_from_slice(&self.sheets[..count]);
        }
        buried::spans(&self.layout, &mut self.world.spans);
        let model = self.look.model();
        self.world.reflect = self.level.reflection
            && !reflection::mirror_hidden(&self.layout, model, self.camera.position);
        let uniform = self.scene_uniform(model);
        let frame = ShadowFrame {
            shadow_view_proj: uniform.shadow_view_proj,
            model: uniform.model,
            count,
        };
        let stale =
            self.shadowed != Some(frame) || self.shadowed_sheets[..count] != self.sheets[..count];
        if stale {
            self.shadowed_sheets[..count].copy_from_slice(&self.sheets[..count]);
            self.shadowed = Some(frame);
        }
        self.world.redraw_shadow = stale;
        let stage = &self.world.stage;
        gpu.queue
            .write_buffer(&stage.scene, 0, bytemuck::bytes_of(&uniform));
        gpu.queue.write_buffer(
            &stage.sheets,
            0,
            bytemuck::cast_slice(&self.sheets[..count]),
        );
        gpu.queue.write_buffer(
            &stage.previous,
            0,
            bytemuck::cast_slice(&self.previous_sheets[..count]),
        );
        self.previous_sheets[..count].copy_from_slice(&self.sheets[..count]);
        self.previous_model = Some(model);
        self.world.sheet_count = count as u32;
    }
}

impl Scene for MagazineScene {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn ready(&self) -> bool {
        self.ready
    }

    fn set_quality(&mut self, quality: Quality) -> Recipe {
        let level = quality::level(quality);
        self.level = level;
        level.recipe()
    }

    fn settled(&self) -> bool {
        self.quiet_frames >= SETTLE_FRAMES && self.variant == self.level.variant(self.look.f_stop)
    }

    fn at_rest(&self) -> bool {
        self.still_frames >= REST_FRAMES
    }

    fn update(&mut self, cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        self.still_frames = if self.posed == self.look {
            self.still_frames.saturating_add(1)
        } else {
            0
        };
        self.posed = self.look;
        let shading = if self.at_rest() {
            quality::level(Quality::TOP)
        } else {
            self.level
        };
        self.world.mask = shading.mask();
        shading.apply(&mut self.world.post.ao);
        self.extent = cx.output_extent.max(UVec2::ONE);
        self.slots.settle(cx.assets);
        self.select(cx.gpu, self.level.variant(self.look.f_stop))?;
        self.book.width = self.look.width;
        self.book.thickness = self.look.thickness;
        self.book.leaves = self.look.leaves;
        self.book.cover = self.look.cover;
        self.book.back = self.look.back;
        self.book.poses = self.look.poses;
        self.book.layout_into(&mut self.layout);
        self.camera = self.look.camera();
        self.update_post();
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        let studio = self.look.rig.studio();
        if self.baked != Some(studio) {
            self.world.stage.env.bake(cx.gpu, &studio)?;
            self.baked = Some(studio);
        }
        self.refresh_prints(cx.gpu, cx.assets);
        self.ready = !self.slots.loading(cx.assets);
        let (time, scale) = (cx.time, cx.render_scale);
        let fingerprint = Fingerprint {
            look: self.look,
            extent: self.extent,
            render_scale: scale,
            prints: self.prints,
            mask: self.world.mask,
            post: self.world.post,
        };
        self.quiet_frames = if self.ready && self.fingerprint == Some(fingerprint) {
            self.quiet_frames.saturating_add(1)
        } else {
            0
        };
        self.fingerprint = Some(fingerprint);
        self.camera.jitter_px = zenith_post::jitter(time.index, scale);
        self.upload(cx.gpu, cx.assets);
        let (camera, history) = (&self.camera, &mut self.history);
        self.built.graph.render(cx, &self.world, |extent| {
            history.uniform(camera, extent, time, scale)
        })?;
        Ok(())
    }

    fn command(&mut self, command: &str, arguments: &[f32]) -> Result<(), ZenithError> {
        let reset = self.look.command(command, arguments)?;
        if reset {
            self.history.reset();
            self.previous_model = None;
            self.built.graph.pass_mut(self.built.taa)?.reset();
        }
        Ok(())
    }

    fn bind_texture(
        &mut self,
        assets: &mut AssetServer,
        slot: u32,
        path: &str,
    ) -> Result<(), ZenithError> {
        self.slots.bind(assets, slot, path)
    }

    fn unbind_texture(&mut self, assets: &mut AssetServer, slot: u32) -> Result<(), ZenithError> {
        self.slots.unbind(assets, slot)
    }

    fn bound_texture(&self, slot: u32) -> Result<TextureHandle, ZenithError> {
        self.slots.bound(slot)
    }

    fn query(&self, query: &str, values: &mut [f32]) -> Result<usize, ZenithError> {
        let view = self.view();
        let mut answer = [0.0; 12];
        let length = match query {
            "project" => {
                let [x, y, z] =
                    commands::read::<3>("project", values, "x, y, z in the book frame")?;
                answer[..3].copy_from_slice(&view.project(Vec3::new(x, y, z)));
                3
            }
            "face" => {
                let [slot] = commands::read::<1>("face", values, "a texture slot")?;
                let corners = pick::face(&view, &self.layout, slot as u32).ok_or_else(|| ZenithError::BadCommand {
                    command: format!("face {slot}"),
                    expected: "a slot whose face exists: 0-4, or 16 + 2 x leaf (+1 for the back) for a leaf below the leaf count",
                })?;
                answer = corners;
                12
            }
            "pick" => {
                let [x, y] =
                    commands::read::<2>("pick", values, "x, y in normalized device coordinates")?;
                answer[..5]
                    .copy_from_slice(&pick::pick(&view, &self.layout, Vec2::new(x, y)).values());
                5
            }
            _ => {
                return Err(ZenithError::UnknownQuery {
                    scene: Self::NAME,
                    query: query.to_owned(),
                });
            }
        };
        let answer = &answer[..length];
        let written = values.len().min(answer.len());
        values[..written].copy_from_slice(&answer[..written]);
        Ok(written)
    }
}
