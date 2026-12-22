#![cfg(not(target_arch = "wasm32"))]

mod support;

use std::error::Error;

use zenith_core::glam::UVec2;
use zenith_core::scene::Scene;
use zenith_headless::Headless;

const DT: f32 = 1.0 / 60.0;
const MEGABYTE: u64 = 1 << 20;

struct Leg {
    command: &'static str,
    arguments: &'static [f32],
    frames: u32,
}

const LEGS: [Leg; 6] = [
    Leg {
        command: "fly",
        arguments: &[46.0, 8.0, 450.0, 3.0, 0.0, 70.0],
        frames: 240,
    },
    Leg {
        command: "fly",
        arguments: &[35.0, 139.0, 500.0, 3.0, 90.0, 65.0],
        frames: 240,
    },
    Leg {
        command: "budget",
        arguments: &[96.0],
        frames: 0,
    },
    Leg {
        command: "fly",
        arguments: &[-33.9, 151.2, 420.0, 3.0, 200.0, 72.0],
        frames: 240,
    },
    Leg {
        command: "fly",
        arguments: &[64.0, -170.0, 600.0, 3.0, 300.0, 60.0],
        frames: 240,
    },
    Leg {
        command: "fly",
        arguments: &[10.0, -40.0, 18_000.0, 3.0, 0.0, 0.0],
        frames: 240,
    },
];

#[test]
fn a_budget_sent_before_the_first_frame_sizes_the_only_pool() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let target = headless.offscreen(UVec2::new(640, 360));
    let before = headless.gpu().memory().report().total();
    let mut scene = support::planet(&mut headless, &[("imagery", &[1.0]), ("budget", &[96.0])])?;
    let constructed = headless.gpu().memory().report().total() - before;
    assert!(
        constructed < zenith_planet::DEFAULT_BUDGET,
        "the scene allocated {constructed} bytes, a default pool, before its first frame"
    );
    let empty = scene.stream().stats();
    headless.frame(&mut scene, &target, DT, 1.0)?;
    let stats = scene.stream().stats();
    assert_eq!(stats.budget, 96 * MEGABYTE);
    assert_eq!(
        stats.gpu_bytes - empty.gpu_bytes,
        stats.page_bytes * u64::from(stats.cache.pages)
    );
    assert!(stats.gpu_bytes <= stats.budget, "{stats:?}");
    Ok(())
}

#[test]
fn a_scripted_flight_never_exceeds_the_streaming_budget() -> Result<(), Box<dyn Error>> {
    let mut headless = Headless::new()?;
    let target = headless.offscreen(UVec2::new(640, 360));
    let mut scene = support::planet(
        &mut headless,
        &[
            ("detail", &[1.0]),
            ("imagery", &[1.0]),
            ("budget", &[128.0]),
            ("view", &[25.0, -77.8, 450.0, 0.0, 60.0]),
        ],
    )?;
    let mut peak_resident = 0;
    for leg in &LEGS {
        let before = scene.stream().stats();
        scene.command(leg.command, leg.arguments)?;
        if leg.command == "budget" {
            headless.frame(&mut scene, &target, DT, 1.0)?;
            let after = scene.stream().stats();
            assert_eq!(
                after.base_tiles, before.base_tiles,
                "a new pool dropped the baked base: {after:?}"
            );
            scene.command(leg.command, leg.arguments)?;
            headless.frame(&mut scene, &target, DT, 1.0)?;
            let again = scene.stream().stats();
            assert!(
                again.cache.resident >= after.cache.resident
                    && again.cache.pages == after.cache.pages,
                "an unchanged budget rebuilt the pool: {after:?} then {again:?}"
            );
        }
        for frame in 0..leg.frames {
            headless.frame(&mut scene, &target, DT, 1.0)?;
            let stats = scene.stream().stats();
            assert!(stats.gpu_bytes <= stats.budget, "over budget: {stats:?}");
            assert!(
                stats.cache.resident <= stats.cache.pages,
                "pool overflow: {stats:?}"
            );
            peak_resident = peak_resident.max(stats.cache.resident);
            if frame + 1 == leg.frames {
                assert!(
                    scene.ready(),
                    "{} {:?} still loading a second after landing: {stats:?}",
                    leg.command,
                    leg.arguments
                );
            }
        }
    }
    let stats = scene.stream().stats();
    assert_eq!(stats.budget, 96 * MEGABYTE);
    assert_eq!(stats.base_tiles, stats.base_total);
    assert!(
        peak_resident >= stats.cache.pages,
        "the flight never filled the pool: {stats:?}"
    );
    assert!(
        stats.cache.evicted > 0,
        "the flight never evicted: {stats:?}"
    );
    assert!(
        stats.cache.loaded > u64::from(stats.cache.pages),
        "the flight loaded too little: {stats:?}"
    );
    Ok(())
}
