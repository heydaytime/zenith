use zenith_core::graph::{Pass, PassCx, PassError, PassIo};

use crate::scene::PbrWorld;

#[derive(Debug, Default)]
pub struct RayPass {
    solids: usize,
    placement: u64,
    pose: u64,
}

impl<W: PbrWorld> Pass<W> for RayPass {
    fn name(&self) -> &'static str {
        "pbr.rays"
    }

    fn declare(&self, io: &mut PassIo) {
        io.encoder();
    }

    fn execute(&mut self, cx: &mut PassCx<'_>, world: &W) -> Result<(), PassError> {
        let scene = world.pbr();
        let Some(rays) = &scene.rays else {
            return Ok(());
        };
        let moved = self.pose != rays.pose;
        if !moved && self.solids == rays.solids.len() && self.placement == rays.placement {
            return Ok(());
        }
        let first_new = self.solids;
        let builds: Vec<_> = rays
            .solids
            .iter()
            .enumerate()
            .filter(|(index, solid)| *index >= first_new || (moved && solid.posed))
            .map(|(_, solid)| solid.build(&scene.geometry))
            .collect();
        cx.encoder()?
            .raw()
            .build_acceleration_structures(builds.iter(), std::iter::once(&rays.tlas));
        self.solids = rays.solids.len();
        self.placement = rays.placement;
        self.pose = rays.pose;
        Ok(())
    }
}
