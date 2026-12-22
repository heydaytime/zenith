use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;

use zenith_core::assets::{
    AssetBackend, AssetError, AssetId, AssetPayload, Completion, DecodeId, Decoded, ImageDest,
    ImageMime, ImageSize, ImageSource, RequestKind,
};
use zenith_core::{Gpu, wgpu};

use crate::decode::decode_image;
use crate::image::RgbaImage;

#[derive(Debug)]
struct Job {
    id: AssetId,
    path: PathBuf,
    display: String,
    kind: RequestKind,
}

#[derive(Debug)]
struct ImageJob {
    id: DecodeId,
    source: ImageSource,
}

#[derive(Debug)]
struct ImageDone {
    id: DecodeId,
    result: Result<RgbaImage, AssetError>,
}

#[derive(Debug)]
pub struct FileAssets {
    jobs: mpsc::Sender<Job>,
    results: mpsc::Receiver<Completion>,
    root: PathBuf,
    outstanding: usize,
    image_jobs: mpsc::Sender<ImageJob>,
    image_results: mpsc::Receiver<ImageDone>,
    images_outstanding: usize,
    decoded: Vec<(DecodeId, RgbaImage)>,
    discarded: Vec<DecodeId>,
    unsent: Vec<DecodeId>,
}

impl FileAssets {
    pub fn new(root: PathBuf) -> Self {
        let (jobs, job_queue) = mpsc::channel::<Job>();
        let (finished, results) = mpsc::channel();
        thread::spawn(move || {
            for job in job_queue {
                let completion = Completion {
                    id: job.id,
                    result: load(&job),
                };
                if finished.send(completion).is_err() {
                    break;
                }
            }
        });
        let (image_jobs, image_queue) = mpsc::channel::<ImageJob>();
        let (image_finished, image_results) = mpsc::channel();
        let image_queue = Arc::new(Mutex::new(image_queue));
        let workers = thread::available_parallelism().map_or(2, |count| count.get().clamp(2, 8));
        for _ in 0..workers {
            let queue = Arc::clone(&image_queue);
            let finished = image_finished.clone();
            let root = root.clone();
            thread::spawn(move || {
                loop {
                    let next = queue.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok(job) = next else {
                        break;
                    };
                    let done = ImageDone {
                        id: job.id,
                        result: decode_source(&root, job.source),
                    };
                    if finished.send(done).is_err() {
                        break;
                    }
                }
            });
        }
        Self {
            jobs,
            results,
            root,
            outstanding: 0,
            image_jobs,
            image_results,
            images_outstanding: 0,
            decoded: Vec::new(),
            discarded: Vec::new(),
            unsent: Vec::new(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn accept(&mut self, done: ImageDone, decoded: &mut Vec<Decoded>) {
        self.images_outstanding -= 1;
        if let Some(index) = self.discarded.iter().position(|id| *id == done.id) {
            self.discarded.swap_remove(index);
            return;
        }
        let result = done.result.map(|image| {
            let size = ImageSize {
                width: image.width,
                height: image.height,
            };
            self.decoded.push((done.id, image));
            size
        });
        decoded.push(Decoded {
            id: done.id,
            result,
        });
    }
}

pub const BOOTSTRAP_HINT: &str =
    "run `bun tools/bootstrap.ts` in the Zenith folder to download the assets under assets/cache";

fn read(path: &Path, display: &str) -> Result<Vec<u8>, AssetError> {
    std::fs::read(path).map_err(|error| AssetError::Io {
        path: display.to_owned(),
        message: if display.starts_with("cache/") && error.kind() == std::io::ErrorKind::NotFound {
            format!("{error}; {BOOTSTRAP_HINT}")
        } else {
            error.to_string()
        },
    })
}

fn decode_bytes(label: &str, bytes: &[u8], mime: ImageMime) -> Result<RgbaImage, AssetError> {
    decode_image(bytes, mime).map_err(|message| AssetError::Decode {
        path: label.to_owned(),
        message,
    })
}

fn decode_source(root: &Path, source: ImageSource) -> Result<RgbaImage, AssetError> {
    match source {
        ImageSource::Path(path) => {
            let bytes = read(&root.join(&path), &path)?;
            let mime = ImageMime::sniff(&bytes)
                .ok_or_else(|| AssetError::UnsupportedFormat { path: path.clone() })?;
            decode_bytes(&path, &bytes, mime)
        }
        ImageSource::Bytes { label, bytes, mime } => decode_bytes(&label, &bytes, mime),
    }
}

fn load(job: &Job) -> Result<AssetPayload, AssetError> {
    let bytes = read(&job.path, &job.display)?;
    match job.kind {
        RequestKind::Bytes => Ok(AssetPayload::Bytes(bytes)),
        RequestKind::Texture(_) => {
            let mime = ImageMime::sniff(&bytes).ok_or_else(|| AssetError::UnsupportedFormat {
                path: job.display.clone(),
            })?;
            let image = decode_bytes(&job.display, &bytes, mime)?;
            Ok(AssetPayload::Pixels {
                width: image.width,
                height: image.height,
                rgba: image.pixels,
            })
        }
    }
}

impl AssetBackend for FileAssets {
    fn request(&mut self, id: AssetId, path: &str, kind: RequestKind) {
        let job = Job {
            id,
            path: self.root.join(path),
            display: path.to_owned(),
            kind,
        };
        if self.jobs.send(job).is_ok() {
            self.outstanding += 1;
        }
    }

    fn poll(&mut self, _gpu: &Gpu, completed: &mut Vec<Completion>) {
        while let Ok(completion) = self.results.try_recv() {
            self.outstanding -= 1;
            completed.push(completion);
        }
    }

    fn wait(&mut self, _gpu: &Gpu, completed: &mut Vec<Completion>) -> Result<(), AssetError> {
        while self.outstanding > 0 {
            let completion = self.results.recv().map_err(|_| AssetError::Disconnected)?;
            self.outstanding -= 1;
            completed.push(completion);
        }
        Ok(())
    }

    fn decode(&mut self, id: DecodeId, source: ImageSource) {
        if self.image_jobs.send(ImageJob { id, source }).is_ok() {
            self.images_outstanding += 1;
        } else {
            self.unsent.push(id);
        }
    }

    fn poll_decoded(&mut self, decoded: &mut Vec<Decoded>) {
        decoded.extend(self.unsent.drain(..).map(|id| Decoded {
            id,
            result: Err(AssetError::Disconnected),
        }));
        while let Ok(done) = self.image_results.try_recv() {
            self.accept(done, decoded);
        }
    }

    fn wait_decoded(&mut self, decoded: &mut Vec<Decoded>) -> Result<(), AssetError> {
        decoded.extend(self.unsent.drain(..).map(|id| Decoded {
            id,
            result: Err(AssetError::Disconnected),
        }));
        while self.images_outstanding > 0 {
            let done = self
                .image_results
                .recv()
                .map_err(|_| AssetError::Disconnected)?;
            self.accept(done, decoded);
        }
        Ok(())
    }

    fn upload_decoded(
        &mut self,
        gpu: &Gpu,
        id: DecodeId,
        dest: ImageDest<'_>,
    ) -> Result<(), AssetError> {
        let index = self
            .decoded
            .iter()
            .position(|(decoded, _)| *decoded == id)
            .ok_or(AssetError::Disconnected)?;
        let (_, image) = self.decoded.swap_remove(index);
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: dest.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: dest.origin[0],
                    y: dest.origin[1],
                    z: dest.layer,
                },
                aspect: wgpu::TextureAspect::All,
            },
            &image.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(image.width * 4),
                rows_per_image: Some(image.height),
            },
            wgpu::Extent3d {
                width: image.width,
                height: image.height,
                depth_or_array_layers: 1,
            },
        );
        Ok(())
    }

    fn discard_decoded(&mut self, id: DecodeId) {
        if let Some(index) = self.decoded.iter().position(|(decoded, _)| *decoded == id) {
            self.decoded.swap_remove(index);
        } else {
            self.discarded.push(id);
        }
    }
}
