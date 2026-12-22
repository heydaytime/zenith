use zenith_core::glam::Vec3;
use zenith_core::pick::Ray;
use zenith_fx::{Force, ForceSet, FxError, Morph};

pub const SHAPES: u32 = 4;
pub const SHAPE_NAMES: [&str; SHAPES as usize] = ["galaxy", "shell", "knot", "cloud"];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Form {
    stiffness: f32,
    damping: f32,
    curl_frequency: f32,
    curl_strength: f32,
    drag: f32,
    octaves: u32,
}

const FORMS: [Form; SHAPES as usize] = [
    Form {
        stiffness: 2.4,
        damping: 0.9,
        curl_frequency: 0.5,
        curl_strength: 0.1,
        drag: 0.05,
        octaves: 1,
    },
    Form {
        stiffness: 2.8,
        damping: 0.85,
        curl_frequency: 0.5,
        curl_strength: 0.12,
        drag: 0.05,
        octaves: 1,
    },
    Form {
        stiffness: 3.2,
        damping: 0.85,
        curl_frequency: 0.6,
        curl_strength: 0.1,
        drag: 0.05,
        octaves: 1,
    },
    Form {
        stiffness: 2.6,
        damping: 0.9,
        curl_frequency: 0.32,
        curl_strength: 0.3,
        drag: 0.2,
        octaves: 2,
    },
];

impl Form {
    fn lerp(self, other: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            stiffness: mix(self.stiffness, other.stiffness),
            damping: mix(self.damping, other.damping),
            curl_frequency: mix(self.curl_frequency, other.curl_frequency),
            curl_strength: mix(self.curl_strength, other.curl_strength),
            drag: mix(self.drag, other.drag),
            octaves: if t < 0.5 { self.octaves } else { other.octaves },
        }
    }
}

const MORPH_TURBULENCE: f32 = 1.1;
const MORPH_SLACK: f32 = 0.45;
const MORPH_SWIRL: f32 = 1.1;
const SHOCK_SPEED: f32 = 9.0;
const SHOCK_THICKNESS: f32 = 0.5;
const SHOCK_REACH: f32 = 14.0;
const SHOCK_PUSH: f32 = 60.0;
const SHOCK_HEAT: f32 = 0.3;
const SHOCK_FADE: f32 = 1.2;
const POINTER_SOFTENING: f32 = 0.3;
const POINTER_RANGE: f32 = 2.2;
const POINTER_SWIRL: f32 = 0.35;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pull {
    pub ray: Ray,
    pub strength: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shock {
    elapsed: f32,
    strength: f32,
}

impl Shock {
    fn radius(self) -> f32 {
        SHOCK_SPEED * self.elapsed
    }

    fn fade(self) -> f32 {
        (-SHOCK_FADE * self.elapsed).exp()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Director {
    pub morph_seconds: f32,
    pub cycle_seconds: f32,
    pub stagger: f32,
    pub turbulence: f32,
    pub swirl: f32,
    pub lift: f32,
    pub wave: f32,
    from: u32,
    to: u32,
    elapsed: f32,
    held: f32,
    shock: Option<Shock>,
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Director {
    pub fn new(shape: u32) -> Self {
        Self {
            morph_seconds: 4.5,
            cycle_seconds: 14.0,
            stagger: 0.6,
            turbulence: 1.0,
            swirl: 2.0,
            lift: 0.9,
            wave: 0.75,
            from: shape,
            to: shape,
            elapsed: f32::INFINITY,
            held: 0.0,
            shock: None,
        }
    }

    pub fn target(&self) -> u32 {
        self.to
    }

    pub fn progress(&self) -> f32 {
        if self.morph_seconds <= 0.0 {
            1.0
        } else {
            (self.elapsed / self.morph_seconds).min(1.0)
        }
    }

    pub fn morph_to(&mut self, shape: u32) {
        let shape = shape % SHAPES;
        if shape == self.to && self.progress() >= 1.0 {
            return;
        }
        self.from = if self.progress() >= 0.5 {
            self.to
        } else {
            self.from
        };
        self.to = shape;
        self.elapsed = 0.0;
        self.held = 0.0;
    }

    pub fn jump_to(&mut self, shape: u32) {
        self.from = shape % SHAPES;
        self.to = self.from;
        self.elapsed = f32::INFINITY;
        self.held = 0.0;
    }

    pub fn shock(&mut self, strength: f32) {
        self.shock = Some(Shock {
            elapsed: 0.0,
            strength,
        });
    }

    pub fn flash(&self) -> f32 {
        self.shock.map_or(0.0, |shock| {
            shock.strength.abs() * (-4.0 * shock.elapsed).exp()
        })
    }

    pub fn advance(&mut self, dt: f32) {
        self.shock = self
            .shock
            .map(|shock| Shock {
                elapsed: shock.elapsed + dt,
                ..shock
            })
            .filter(|shock| shock.radius() < SHOCK_REACH);
        self.elapsed += dt;
        if self.progress() < 1.0 {
            return;
        }
        self.from = self.to;
        self.held += dt;
        if self.cycle_seconds > 0.0 && self.held >= self.cycle_seconds {
            self.morph_to(self.to + 1);
        }
    }

    pub fn morph(&self) -> Morph {
        Morph {
            from: self.from,
            to: self.to,
            progress: self.progress(),
            stagger: self.stagger,
            swirl: self.swirl,
            lift: self.lift,
            wave: self.wave,
        }
    }

    pub fn forces(&self, forces: &mut ForceSet, pull: Option<Pull>) -> Result<(), FxError> {
        let progress = self.progress();
        let form = FORMS[self.from as usize].lerp(FORMS[self.to as usize], ease(progress));
        let transit = (progress * std::f32::consts::PI).sin();
        forces.clear();
        forces.push(Force::Shape {
            stiffness: form.stiffness * (1.0 - MORPH_SLACK * transit),
            damping: form.damping,
        })?;
        forces.push(Force::CurlNoise {
            frequency: form.curl_frequency,
            strength: (form.curl_strength + MORPH_TURBULENCE * transit) * self.turbulence,
            octaves: if transit > 0.0 { 2 } else { form.octaves },
            drift: Vec3::new(0.05, 0.11, -0.04),
        })?;
        forces.push(Force::Drag {
            coefficient: form.drag,
        })?;
        if transit > 0.0 {
            forces.push(Force::Vortex {
                center: Vec3::ZERO,
                axis: Vec3::Y,
                strength: MORPH_SWIRL * transit,
                core: 1.5,
            })?;
        }
        if let Some(shock) = self.shock {
            let fade = shock.fade();
            forces.push(Force::Shock {
                center: Vec3::ZERO,
                radius: shock.radius(),
                thickness: SHOCK_THICKNESS,
                strength: SHOCK_PUSH * shock.strength * fade,
                heat: SHOCK_HEAT * shock.strength.abs() * fade,
            })?;
        }
        if let Some(pull) = pull {
            forces.push(Force::Line {
                origin: pull.ray.origin,
                direction: pull.ray.direction,
                strength: pull.strength,
                softening: POINTER_SOFTENING,
                range: POINTER_RANGE,
            })?;
            forces.push(Force::Vortex {
                center: pull.ray.origin,
                axis: pull.ray.direction,
                strength: pull.strength.abs() * POINTER_SWIRL,
                core: POINTER_SOFTENING,
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycle_holds_then_morphs_to_the_next_shape() {
        let mut director = Director::new(0);
        director.cycle_seconds = 1.0;
        director.morph_seconds = 2.0;
        for _ in 0..59 {
            director.advance(1.0 / 60.0);
        }
        assert_eq!(director.morph().to, 0);
        director.advance(1.0 / 60.0);
        director.advance(1.0 / 60.0);
        let morph = director.morph();
        assert_eq!((morph.from, morph.to), (0, 1));
        for _ in 0..125 {
            director.advance(1.0 / 60.0);
        }
        assert_eq!(director.morph().from, 1);
        assert!((director.progress() - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn jump_settles_immediately_and_morph_wraps_shapes() {
        let mut director = Director::new(0);
        director.jump_to(6);
        let morph = director.morph();
        assert_eq!((morph.from, morph.to), (2, 2));
        assert!((morph.progress - 1.0).abs() < f32::EPSILON);
        director.morph_to(7);
        assert_eq!(director.target(), 3);
        assert!(director.progress() < f32::EPSILON);
    }

    #[test]
    fn shock_expands_then_expires() {
        let mut director = Director::new(0);
        let mut forces = ForceSet::default();
        director.forces(&mut forces, None).unwrap();
        let settled = forces.len();
        director.shock(1.0);
        director.advance(0.5);
        director.forces(&mut forces, None).unwrap();
        assert_eq!(forces.len(), settled + 1);
        let shock = forces.records()[settled];
        assert!((shock.a[3] - SHOCK_SPEED * 0.5).abs() < 1.0e-5);
        director.advance(SHOCK_REACH / SHOCK_SPEED);
        director.forces(&mut forces, None).unwrap();
        assert_eq!(forces.len(), settled);
        assert!(director.flash().abs() < f32::EPSILON);
    }

    #[test]
    fn pointer_adds_a_line_and_a_swirl() {
        let director = Director::new(0);
        let mut forces = ForceSet::default();
        director.forces(&mut forces, None).unwrap();
        let settled = forces.len();
        let pull = Pull {
            ray: Ray::new(Vec3::new(0.0, 0.0, 10.0), Vec3::NEG_Z),
            strength: -20.0,
        };
        director.forces(&mut forces, Some(pull)).unwrap();
        assert_eq!(forces.len(), settled + 2);
    }
}
