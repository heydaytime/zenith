use zenith_core::ZenithError;
use zenith_core::scene::Scene;

pub type Command = (&'static str, &'static [f32]);

#[derive(Clone, Copy, Debug)]
pub enum Motion {
    Scene,
    Camera {
        from: [f32; 6],
        to: [f32; 6],
        fov_degrees: f32,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct Path {
    pub name: &'static str,
    pub scene: &'static str,
    pub setup: &'static [Command],
    pub prints: &'static [(u32, &'static str)],
    pub warmup: u32,
    pub start: &'static [Command],
    pub motion: Motion,
}

const MAGAZINE_PRINTS: &[(u32, &str)] = &[
    (0, "cover"),
    (1, "page4"),
    (2, "spine"),
    (3, "page3"),
    (4, "page2"),
    (16, "page1"),
    (17, "page2"),
    (18, "page3"),
    (19, "page4"),
    (20, "page1"),
    (21, "page2"),
    (22, "page3"),
    (23, "page4"),
    (24, "page1"),
    (25, "page2"),
];

const OPEN_SPREAD: &[Command] = &[
    ("camera", &[0.0, 1.5, 0.9, -0.35, 0.0, 0.05, 32.0]),
    ("cover", &[std::f32::consts::PI]),
    ("leaf", &[0.0, std::f32::consts::PI]),
    ("leaf", &[1.0, std::f32::consts::PI]),
    ("leaf", &[2.0, std::f32::consts::PI]),
    ("focus", &[0.0]),
];

pub const PATHS: &[Path] = &[
    Path {
        name: "lab-slow",
        scene: "lab",
        setup: &[
            ("props", &[1.0]),
            ("taa", &[1.0]),
            ("bloom", &[0.0]),
            ("orbit", &[0.08]),
        ],
        prints: &[],
        warmup: 20,
        start: &[],
        motion: Motion::Scene,
    },
    Path {
        name: "lab-fast",
        scene: "lab",
        setup: &[
            ("props", &[1.0]),
            ("taa", &[1.0]),
            ("bloom", &[0.0]),
            ("orbit", &[1.0]),
        ],
        prints: &[],
        warmup: 20,
        start: &[],
        motion: Motion::Scene,
    },
    Path {
        name: "magazine-slow",
        scene: "magazine",
        setup: OPEN_SPREAD,
        prints: MAGAZINE_PRINTS,
        warmup: 20,
        start: &[],
        motion: Motion::Camera {
            from: [0.0, 1.5, 0.9, -0.35, 0.0, 0.05],
            to: [0.05, 1.42, 0.86, -0.30, 0.0, 0.05],
            fov_degrees: 32.0,
        },
    },
    Path {
        name: "magazine-fast",
        scene: "magazine",
        setup: OPEN_SPREAD,
        prints: MAGAZINE_PRINTS,
        warmup: 20,
        start: &[],
        motion: Motion::Camera {
            from: [-0.5, 1.6, 1.2, -0.6, 0.0, 0.05],
            to: [0.4, 1.2, 0.8, 0.2, 0.0, 0.0],
            fov_degrees: 32.0,
        },
    },
    Path {
        name: "planet-slow",
        scene: "planet",
        setup: &[
            ("drift", &[0.0]),
            ("bloom", &[0.0]),
            ("autoexposure", &[0.0]),
            ("exposure", &[1.5]),
            ("view", &[36.0, 14.0, 3000.0]),
            ("sun", &[10.0, 0.0]),
        ],
        prints: &[],
        warmup: 60,
        start: &[("fly", &[37.0, 16.0, 2900.0, 2.5])],
        motion: Motion::Scene,
    },
    Path {
        name: "planet-fast",
        scene: "planet",
        setup: &[
            ("drift", &[0.0]),
            ("bloom", &[0.0]),
            ("autoexposure", &[0.0]),
            ("exposure", &[1.5]),
            ("view", &[30.0, 0.0, 3000.0]),
            ("sun", &[10.0, 0.0]),
        ],
        prints: &[],
        warmup: 60,
        start: &[("fly", &[44.0, 30.0, 2000.0, 2.0])],
        motion: Motion::Scene,
    },
    Path {
        name: "pottery",
        scene: "pottery",
        setup: &[("orbit", &[-0.4, 0.3, 10.0])],
        prints: &[],
        warmup: 30,
        start: &[("orbit", &[0.3, 0.45, 8.0, 2.0])],
        motion: Motion::Scene,
    },
    Path {
        name: "forge",
        scene: "forge",
        setup: &[("bloom", &[0.0]), ("view", &[4.0])],
        prints: &[],
        warmup: 60,
        start: &[("shot", &[0.0])],
        motion: Motion::Scene,
    },
];

impl Path {
    pub fn begin(&self, scene: &mut dyn Scene) -> Result<(), ZenithError> {
        for (name, arguments) in self.start {
            scene.command(name, arguments)?;
        }
        Ok(())
    }

    pub fn advance(
        &self,
        scene: &mut dyn Scene,
        frame: u32,
        frames: u32,
    ) -> Result<(), ZenithError> {
        let Motion::Camera {
            from,
            to,
            fov_degrees,
        } = self.motion
        else {
            return Ok(());
        };
        let t = frame as f32 / frames as f32;
        let mut arguments = [fov_degrees; 7];
        for ((slot, from), to) in arguments.iter_mut().zip(from).zip(to) {
            *slot = from + (to - from) * t;
        }
        scene.command("camera", &arguments)
    }
}
