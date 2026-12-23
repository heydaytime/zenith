const CAMERA: &str = include_str!("motion.wgsl");
const OF_CAMERA: &str = include_str!("motion_of_camera.wgsl");
const GIVEN: &str = include_str!("motion_given.wgsl");

pub(crate) fn motion_parts(velocity: Option<&'static str>) -> [&'static str; 3] {
    match velocity {
        Some(declared) => [CAMERA, declared, GIVEN],
        None => [CAMERA, "", OF_CAMERA],
    }
}
