mod case;
mod cloth;
mod render;
mod row;
mod slots;

pub use row::{MATERIALS, MAX_VOLUMES, VOLUME_VALUES};
pub use slots::{MAX_CASES, PRINTS};

use render::LibraryWorld;
use row::Row;
use slots::Slots;
use zenith_core::ZenithError;
use zenith_core::assets::{AssetServer, TextureHandle};
use zenith_core::camera::CameraHistory;
use zenith_core::glam::UVec2;
use zenith_core::graph::Graph;
use zenith_core::scene::{RenderCx, Scene, SceneInit, UpdateCx};

const SETTLE_FRAMES: u32 = 12;
const REST_FRAMES: u32 = 2;

#[derive(Debug)]
pub struct LibraryScene {
    graph: Graph<LibraryWorld>,
    world: LibraryWorld,
    slots: Slots,
    row: Row,
    history: CameraHistory,
    drawn: Option<(UVec2, f32, u64)>,
    changed: bool,
    woven: bool,
    ready: bool,
    quiet_frames: u32,
}

impl LibraryScene {
    pub const NAME: &'static str = "library";

    pub fn new(init: &mut SceneInit<'_>) -> Result<Self, ZenithError> {
        let gpu = init.gpu;
        let world = LibraryWorld::new(gpu);
        let mut graph = Graph::new(gpu, init.output_format);
        render::add_passes(&mut graph, gpu, &world);
        Ok(Self {
            graph,
            world,
            slots: Slots::default(),
            row: Row::default(),
            history: CameraHistory::default(),
            drawn: None,
            changed: true,
            woven: false,
            ready: false,
            quiet_frames: 0,
        })
    }

    fn rebind(&mut self, cx: &RenderCx<'_>) {
        let (slots, assets) = (&self.slots, cx.assets);
        self.world.set_prints(cx.gpu, |slot| {
            slots
                .shown(assets, slot)
                .map(|handle| assets.texture(handle))
        });
    }
}

impl Scene for LibraryScene {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn ready(&self) -> bool {
        self.ready
    }

    fn settled(&self) -> bool {
        self.quiet_frames >= SETTLE_FRAMES
    }

    fn at_rest(&self) -> bool {
        self.quiet_frames >= REST_FRAMES
    }

    fn update(&mut self, cx: &mut UpdateCx<'_>) -> Result<(), ZenithError> {
        self.ready = self.woven && !self.row.draws.is_empty() && !self.slots.loading(cx.assets);
        Ok(())
    }

    fn render(&mut self, cx: &mut RenderCx<'_>) -> Result<(), ZenithError> {
        if !self.woven {
            self.world.cloths.weave(cx.gpu)?;
            self.woven = true;
            self.changed = true;
        }
        let (extent, scale) = (cx.output.extent, cx.render_scale);
        let rebound = !self.slots.loading(cx.assets) && self.slots.take_changed();
        if rebound {
            self.rebind(cx);
        }
        let drawn = Some((extent, scale, cx.assets.revision()));
        let changed = std::mem::take(&mut self.changed) || rebound || self.drawn != drawn;
        self.drawn = drawn;
        self.quiet_frames = if self.ready && !changed {
            self.quiet_frames.saturating_add(1)
        } else {
            0
        };
        if changed {
            let stage = self.row.uniform(extent);
            cx.gpu
                .queue
                .write_buffer(&self.world.stage, 0, bytemuck::bytes_of(&stage));
            cx.gpu.queue.write_buffer(
                &self.world.volumes,
                0,
                bytemuck::cast_slice(&self.row.volumes),
            );
            self.world.draws.clone_from(&self.row.draws);
        }
        let (camera, history, time) = (self.row.camera(), &mut self.history, cx.time);
        self.graph.render(cx, &self.world, |extent| {
            history.uniform(&camera, extent, time, scale)
        })?;
        Ok(())
    }

    fn command(&mut self, command: &str, arguments: &[f32]) -> Result<(), ZenithError> {
        self.changed |= match command {
            "stage" => self.row.stage(arguments)?,
            "volumes" => self.row.volumes(arguments)?,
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
