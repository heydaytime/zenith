use std::error::Error;
use std::path::PathBuf;

use zenith_core::scene::Scene;
use zenith_headless::Headless;
use zenith_magazine::MagazineScene;

pub const PAGES: [&str; 4] = ["page1", "page2", "page3", "page4"];

pub fn fixture(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{name}.webp"))
        .to_string_lossy()
        .into_owned()
}

pub fn printed(headless: &mut Headless, leaves: u32) -> Result<MagazineScene, Box<dyn Error>> {
    let mut scene = MagazineScene::new(&mut headless.init())?;
    let assets = headless.assets();
    for (slot, name) in [
        (0, "cover"),
        (1, "page4"),
        (2, "spine"),
        (3, "page3"),
        (4, "page2"),
    ] {
        scene.bind_texture(assets, slot, &fixture(name))?;
    }
    for leaf in 0..leaves {
        for side in 0..2 {
            let page = PAGES[((2 * leaf + side) % 4) as usize];
            scene.bind_texture(assets, 16 + 2 * leaf + side, &fixture(page))?;
        }
    }
    Ok(scene)
}

pub fn command(
    scene: &mut MagazineScene,
    commands: &[(&str, &[f32])],
) -> Result<(), Box<dyn Error>> {
    for (name, arguments) in commands {
        scene.command(name, arguments)?;
    }
    Ok(())
}
