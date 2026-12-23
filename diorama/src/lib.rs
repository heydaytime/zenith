mod look;
mod render;
mod slots;

pub use look::{Blend, MAX_SHEETS, SHEET_VALUES};
pub use slots::{FIRST_MASK, FIRST_SURFACE, MAX_PICTURES};

use look::Look;
use render::DioramaWorld;
use slots::Slots;
use zenith_core::ZenithError;
use zenith_core::assets::{AssetServer, TextureHandle};
use zenith_core::camera::{Camera, CameraHistory};
use zenith_core::glam::UVec2;
use zenith_core::graph::Graph;
use zenith_core::scene::{Prints, RenderCx, Scene, SceneInit, Stillness, UpdateCx};

const SETTLE_FRAMES: u32 = 32;
const REST_FRAMES: u32 = 6;
#[derive(Debug)]
pub struct DioramaScene {
    graph: Graph<DioramaWorld>,
    world: DioramaWorld,
    slots: Slots,
    look: Look,
    camera: Camera,
    history: CameraHistory,
    drawn: Option<(UVec2, u64)>,
    changed: bool,
    ready: bool,
    stillness: Stillness,
}

impl DioramaScene {
    pub const NAME: &'static str = "diorama";

    pub fn new(init: &mut SceneInit<'_>) -> Result<Self, ZenithError> {
        let gpu = init.gpu;
        let world = DioramaWorld::new(gpu);
        let mut graph = Graph::new(gpu, init.output_format);
        render::add_passes(&mut graph, gpu, &world);
        Ok(Self {
            graph,
            world,
            slots: Slots::default(),
            look: Look::default(),
            camera: Camera::default(),
            history: CameraHistory::default(),
            drawn: None,
            changed: true,
            ready: false,
            stillness: Stillness::default(),
        })
    }

    fn rebind(&mut self, cx: &RenderCx<'_>) {
        let (slots, assets) = (&self.slots, cx.assets);
        let view = |slot| {
            slots
                .shown(assets, slot)
                .map(|handle| assets.texture(handle))
        };
        self.world.set_prints(cx.gpu, |picture| {
            [
                view(picture),
                view(FIRST_MASK + picture),
                view(FIRST_SURFACE + picture),
            ]
        });
    }
}

impl Scene for DioramaScene {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn prints(&self) -> Prints {
        Prints::Layers
    }

    fn ready(&self) -> bool {
        self.ready
    }

    fn settled(&self) -> bool {
        self.stillness.quiet_for(SETTLE_FRAMES)
    }

    fn at_rest(&self) -> bool {
        self.stillness.still_for(REST_FRAMES)
    }

    fn update(&mut self, cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        self.ready = !self.look.draws.is_empty() && !self.slots.loading(cx.assets);
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        let (extent, scale) = (cx.output.extent, cx.render_scale);
        let rebound = !self.slots.loading(cx.assets) && self.slots.take_changed();
        if rebound {
            self.rebind(cx);
        }
        let drawn = Some((extent, cx.assets.revision()));
        let changed = std::mem::take(&mut self.changed) || rebound || self.drawn != drawn;
        self.drawn = drawn;
        self.stillness.drew(self.ready && !changed, scale);
        if changed {
            let stage = self.look.uniform(extent);
            cx.gpu
                .queue
                .write_buffer(&self.world.stage, 0, bytemuck::bytes_of(&stage));
            cx.gpu.queue.write_buffer(
                &self.world.sheets,
                0,
                bytemuck::cast_slice(&self.look.sheets),
            );
            self.world.draws.clone_from(&self.look.draws);
        }
        let (camera, history, time) = (&self.camera, &mut self.history, cx.time);
        self.graph.render(cx, &self.world, |extent| {
            history.uniform(camera, extent, time, scale)
        })?;
        Ok(())
    }

    fn command(&mut self, command: &str, arguments: &[f32]) -> Result<(), ZenithError> {
        self.changed |= match command {
            "stage" => self.look.stage(arguments)?,
            "look" => self.look.look(arguments)?,
            "lamp" => self.look.lamp(arguments)?,
            "sheets" => self.look.sheets(arguments)?,
            _ => {
                return Err(ZenithError::UnknownCommand {
                    scene: Self::NAME,
                    command: command.to_owned(),
                });
            }
        };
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
}
