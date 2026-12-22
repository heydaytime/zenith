use js_sys::{Array, Object, Reflect};
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};
use zenith_core::glam::UVec2;
use zenith_core::surface::SurfaceAlpha;
use zenith_core::wgpu;

use crate::mounts::{MountError, Mounts};

#[wasm_bindgen(typescript_custom_section)]
const ENGINE_OPTIONS: &str = r#"
export type EnginePower = "high-performance" | "low-power";

export interface EngineOptions {
  scene: string;
  mounts: [prefix: string, url: string][];
  power?: EnginePower;
  transparent?: boolean;
  input?: boolean;
  size?: [width: number, height: number];
}
"#;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "EngineOptions")]
    pub type EngineOptions;
}

const KEYS: [&str; 6] = ["scene", "mounts", "power", "transparent", "input", "size"];

#[derive(Debug, thiserror::Error)]
pub(crate) enum OptionsError {
    #[error("engine options must be an object")]
    NotAnObject,
    #[error("engine options have no `{key}`; they take {KEYS:?}")]
    Unknown { key: String },
    #[error("engine option `{key}` must be {expected}")]
    Type {
        key: &'static str,
        expected: &'static str,
    },
    #[error("engine option `mounts[{index}]` must be a [prefix, url] pair of strings")]
    Mount { index: u32 },
    #[error("engine option `mounts`: {0}")]
    Mounts(#[from] MountError),
    #[error("engine option `power` must be high-performance or low-power, got `{value}`")]
    Power { value: String },
    #[error("engine option `size` must be [width, height] in whole device pixels of at least 1")]
    Size,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Power {
    HighPerformance,
    LowPower,
}

impl Power {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::HighPerformance => "high-performance",
            Self::LowPower => "low-power",
        }
    }

    pub(crate) fn wgpu(self) -> wgpu::PowerPreference {
        match self {
            Self::HighPerformance => wgpu::PowerPreference::HighPerformance,
            Self::LowPower => wgpu::PowerPreference::LowPower,
        }
    }
}

#[derive(Debug)]
pub(crate) struct Options {
    pub(crate) scene: String,
    pub(crate) mounts: Mounts,
    pub(crate) power: Power,
    pub(crate) alpha: SurfaceAlpha,
    pub(crate) input: bool,
    pub(crate) size: Option<UVec2>,
}

fn field(object: &Object, key: &'static str) -> Option<JsValue> {
    Reflect::get(object, &JsValue::from_str(key))
        .ok()
        .filter(|value| !value.is_undefined())
}

fn flag(object: &Object, key: &'static str, absent: bool) -> Result<bool, OptionsError> {
    field(object, key).map_or(Ok(absent), |value| {
        value.as_bool().ok_or(OptionsError::Type {
            key,
            expected: "a boolean",
        })
    })
}

fn size(value: &JsValue) -> Result<UVec2, OptionsError> {
    let pair = value
        .dyn_ref::<Array>()
        .filter(|pair| pair.length() == 2)
        .ok_or(OptionsError::Size)?;
    let side = |index| {
        pair.get(index)
            .as_f64()
            .filter(|side| side.fract() == 0.0 && (1.0..=f64::from(u32::MAX)).contains(side))
            .map(|side| side as u32)
            .ok_or(OptionsError::Size)
    };
    Ok(UVec2::new(side(0)?, side(1)?))
}

fn mounts(value: &JsValue) -> Result<Mounts, OptionsError> {
    let list = value.dyn_ref::<Array>().ok_or(OptionsError::Type {
        key: "mounts",
        expected: "an array of [prefix, url] pairs",
    })?;
    let mut pairs = Vec::with_capacity(list.length() as usize);
    for index in 0..list.length() {
        let pair = list
            .get(index)
            .dyn_into::<Array>()
            .ok()
            .filter(|pair| pair.length() == 2)
            .and_then(|pair| Some((pair.get(0).as_string()?, pair.get(1).as_string()?)))
            .ok_or(OptionsError::Mount { index })?;
        pairs.push(pair);
    }
    Ok(Mounts::new(pairs)?)
}

impl Options {
    pub(crate) fn parse(value: &JsValue) -> Result<Self, OptionsError> {
        let object = value
            .dyn_ref::<Object>()
            .filter(|_| value.is_object())
            .ok_or(OptionsError::NotAnObject)?;
        if let Some(key) = Object::keys(object)
            .iter()
            .filter_map(|key| key.as_string())
            .find(|key| !KEYS.contains(&key.as_str()))
        {
            return Err(OptionsError::Unknown { key });
        }
        let scene = field(object, "scene")
            .and_then(|value| value.as_string())
            .ok_or(OptionsError::Type {
                key: "scene",
                expected: "a scene name",
            })?;
        let mounts = mounts(&field(object, "mounts").unwrap_or(JsValue::UNDEFINED))?;
        let power = match field(object, "power").map(|value| value.as_string()) {
            None => Power::HighPerformance,
            Some(Some(name)) if name == Power::HighPerformance.name() => Power::HighPerformance,
            Some(Some(name)) if name == Power::LowPower.name() => Power::LowPower,
            Some(value) => {
                return Err(OptionsError::Power {
                    value: value.unwrap_or_default(),
                });
            }
        };
        let alpha = if flag(object, "transparent", false)? {
            SurfaceAlpha::Premultiplied
        } else {
            SurfaceAlpha::Opaque
        };
        Ok(Self {
            scene,
            mounts,
            power,
            alpha,
            input: flag(object, "input", true)?,
            size: field(object, "size")
                .map(|value| size(&value))
                .transpose()?,
        })
    }
}
