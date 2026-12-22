#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(target_arch = "wasm32")]
mod queue;
#[cfg(target_arch = "wasm32")]
mod web;

use std::cell::OnceCell;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "pipeline `{label}` was used while it still compiled; request it when the scene is created, or wait for `Gpu::compiling` to reach 0"
)]
pub struct StillCompiling {
    pub label: String,
}

#[derive(Debug)]
struct Slot<T> {
    label: String,
    compiled: OnceCell<T>,
}

#[derive(Debug)]
pub struct Pipeline<T>(Rc<Slot<T>>);

pub type RenderPipeline = Pipeline<wgpu::RenderPipeline>;
pub type ComputePipeline = Pipeline<wgpu::ComputePipeline>;

impl<T> Clone for Pipeline<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T> Pipeline<T> {
    fn new(label: Option<&str>, compiled: OnceCell<T>) -> Self {
        Self(Rc::new(Slot {
            label: label.unwrap_or("unlabelled").to_owned(),
            compiled,
        }))
    }

    pub fn get(&self) -> Result<&T, StillCompiling> {
        self.0.compiled.get().ok_or_else(|| StillCompiling {
            label: self.0.label.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pipeline_used_before_it_compiled_names_itself() {
        let pipeline = Pipeline::<u32>::new(Some("taa"), OnceCell::new());
        assert_eq!(
            pipeline.get(),
            Err(StillCompiling {
                label: "taa".to_owned()
            })
        );
        pipeline.0.compiled.set(7).unwrap();
        assert_eq!(pipeline.clone().get(), Ok(&7));
    }
}
