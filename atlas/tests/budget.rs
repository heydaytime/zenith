#![cfg(not(target_arch = "wasm32"))]

use std::error::Error;

use zenith_atlas::AtlasScene;
use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_headless::Headless;

const DT: f32 = 1.0 / 60.0;
const FLIGHT_FRAMES: u32 = 200;

struct Leg {
    command: &'static str,
    arguments: &'static [f32],
}

const LEGS: [Leg; 6] = [
    Leg {
        command: "fly",
        arguments: &[-122.3, 37.7, 7.0, 3.0],
    },
    Leg {
        command: "fly",
        arguments: &[139.7, 35.7, 6.5, 3.0],
    },
    Leg {
        command: "budget",
        arguments: &[60.0],
    },
    Leg {
        command: "fly",
        arguments: &[2.35, 48.85, 7.5, 3.0],
    },
    Leg {
        command: "fly",
        arguments: &[-179.5, -16.0, 6.0, 3.0],
    },
    Leg {
        command: "fly",
        arguments: &[0.0, 0.0, 0.0, 2.0],
    },
];

#[test]
fn a_fly_through_never_exceeds_the_budget() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let target = headless.offscreen(UVec2::new(640, 360));
    let before = headless.gpu().memory().report().total();
    let mut scene = AtlasScene::with_budget(&mut headless.init(), 72 << 20)?;
    scene.command("view", &[0.0, 15.0, 1.0])?;
    headless.frame(&mut scene, &target, DT, 1.0)?;
    let stats = scene.stats();
    let overhead = headless.gpu().memory().report().total() - before - stats.gpu_bytes;
    let mut loaded = 0;
    let mut evicted = 0;
    let mut peak_resident = 0;
    for leg in &LEGS {
        scene.command(leg.command, leg.arguments)?;
        for _ in 0..FLIGHT_FRAMES {
            headless.frame(&mut scene, &target, DT, 1.0)?;
            let stats = scene.stats();
            let tracked = headless.gpu().memory().report().total() - before - overhead;
            assert_eq!(
                tracked, stats.gpu_bytes,
                "untracked texture memory: {stats:?}"
            );
            assert!(stats.gpu_bytes <= stats.budget, "over budget: {stats:?}");
            assert!(
                stats.cache.resident <= stats.cache.pages,
                "pool overflow: {stats:?}"
            );
            peak_resident = peak_resident.max(stats.cache.resident);
            loaded = stats.cache.loaded.max(loaded);
            evicted = stats.cache.evicted.max(evicted);
        }
    }
    let stats = scene.stats();
    assert_eq!(stats.budget, 60 << 20);
    assert!(
        peak_resident >= stats.cache.pages,
        "the flight never filled the pool"
    );
    assert!(evicted > 0, "the flight never evicted: {stats:?}");
    assert!(
        loaded > u64::from(stats.cache.pages),
        "the flight loaded too little: {stats:?}"
    );
    Ok(())
}
