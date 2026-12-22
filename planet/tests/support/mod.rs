use std::error::Error;

use zenith_core::scene::Scene;
use zenith_headless::{Headless, default_asset_root};
use zenith_planet::PlanetScene;

pub const BAKED: [&str; 5] = [
    "cache/earth/day-2k.jpg",
    "cache/earth/night-2k.jpg",
    "cache/earth/clouds-2k.jpg",
    "cache/earth/surface-2k.png",
    "cache/earth/bathymetry-2k.png",
];

pub fn planet(
    headless: &mut Headless,
    commands: &[(&str, &[f32])],
) -> Result<PlanetScene, Box<dyn Error>> {
    let root = default_asset_root();
    let missing: Vec<&str> = BAKED
        .into_iter()
        .filter(|path| !root.join(path).is_file())
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "baked Earth textures are missing under {} ({}); run the bake tool: cd crates/zenith/bake && cargo run --release",
            root.display(),
            missing.join(", ")
        )
        .into());
    }
    let mut scene = PlanetScene::new(&mut headless.init())?;
    scene.command("detail", &[0.0])?;
    scene.command("imagery", &[0.0])?;
    scene.command("drift", &[0.0])?;
    for (name, arguments) in commands {
        scene.command(name, arguments)?;
    }
    Ok(scene)
}
