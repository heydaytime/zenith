#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::error::Error;
use std::path::PathBuf;

use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_headless::{Headless, Tolerance, compare, default_asset_root};
use zenith_planet::PlanetScene;
use zenith_stream::CacheLimits;

const DT: f32 = 1.0 / 60.0;
const MOST_FRAMES: u32 = 3000;

struct Tileless(PathBuf);

impl Tileless {
    fn new() -> Result<Self, Box<dyn Error>> {
        let root = std::env::temp_dir().join(format!("zenith-tileless-{}", std::process::id()));
        let baked = default_asset_root();
        for path in support::BAKED {
            let to = root.join(path);
            if let Some(folder) = to.parent() {
                std::fs::create_dir_all(folder)?;
            }
            std::fs::copy(baked.join(path), to)?;
        }
        Ok(Self(root))
    }
}

impl Drop for Tileless {
    fn drop(&mut self) {
        let _removed = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_globe_whose_tiles_never_load_draws_its_2k_map_and_settles() -> Result<(), Box<dyn Error>> {
    support::planet(&mut Headless::new()?, &[])?;
    let root = Tileless::new()?;
    let mut headless = Headless::with_asset_root(root.0.clone())?;
    let target = headless.offscreen(UVec2::new(320, 180));
    let mut scene = PlanetScene::new(&mut headless.init())?;
    for (name, arguments) in [
        ("detail", 0.0),
        ("drift", 0.0),
        ("imagery", 1.0),
        ("budget", 192.0),
    ] {
        scene.command(name, &[arguments])?;
    }
    scene.command("view", &[24.0, -78.0, 400.0, 0.0])?;
    let mut frames = 0;
    while !scene.settled() && frames < MOST_FRAMES {
        headless.frame(&mut scene, &target, DT, 1.0)?;
        frames += 1;
    }
    let stats = scene.stream().stats();
    assert!(
        scene.settled(),
        "unsettled after {frames} frames: {stats:?}"
    );
    assert!(scene.ready(), "not ready after {frames} frames: {stats:?}");
    assert_eq!(stats.base_lost, stats.base_total);
    assert!(stats.cache.lost > stats.base_total, "{stats:?}");
    assert_eq!(
        stats.cache.failed,
        u64::from(stats.cache.lost) * u64::from(CacheLimits::default().max_attempts)
    );
    assert_eq!((stats.cache.resident, stats.cache.loading), (0, 0));
    let streamed = headless.read(&target)?;
    scene.command("imagery", &[0.0])?;
    while !scene.settled() {
        headless.frame(&mut scene, &target, DT, 1.0)?;
    }
    let (comparison, _) = compare(&headless.read(&target)?, &streamed, 2);
    assert!(Tolerance::REPEAT.accepts(&comparison), "{comparison:?}");
    Ok(())
}
