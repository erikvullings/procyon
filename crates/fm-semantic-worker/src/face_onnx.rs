//! ONNX Runtime engines of the optional faces component (task 0427).
//!
//! Detectors: YuNet (default pack) and SCRFD (`det_10g`, the higher-accuracy pack). Recogniser: an
//! ArcFace-type network (AuraFace v1 `glintr100`, or `w600k_r50` of buffalo_l) that reads a
//! 112 x 112 aligned RGB crop normalised with `(x - 127.5) / 127.5` and answers 512 numbers.
//! The model files come from the installed component directory; nothing is bundled.
//!
//! These adapters are thin: all geometry (decoding heads, suppression, alignment) is in
//! [`crate::face_pipeline`] and tested there with synthetic tensors. They have not been run
//! against the real model files in CI (no model download in tests).

use std::path::Path;
use std::sync::Mutex;

use image::RgbImage;
use image::imageops::FilterType;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Value;

use crate::face_pipeline::{
    ALIGNED_FACE_SIZE, DetectorHead, FaceCandidate, FaceDetector, FaceEngineError, FaceRecogniser,
    decode_scrfd, decode_yunet,
};

/// Longest side the detector sees; larger images are reduced, smaller ones are not enlarged.
const DETECTOR_EDGE: u32 = 640;
/// YuNet 2023mar is exported with a static 640 x 640 input.
const YUNET_EDGE: u32 = 640;
const STRIDES: [u32; 3] = [8, 16, 32];
const DETECTOR_FLOOR: f32 = 0.5;
const THREADS: usize = 2;

/// ONNX Runtime allows one environment per process: the engines share this one.
fn environment() -> Result<&'static ort::environment::Environment, FaceEngineError> {
    static ENVIRONMENT: std::sync::OnceLock<Result<ort::environment::Environment, String>> =
        std::sync::OnceLock::new();
    ENVIRONMENT
        .get_or_init(|| ort::init().build().map_err(|error| error.to_string()))
        .as_ref()
        .map_err(|error| FaceEngineError::Inference(format!("ONNX Runtime: {error}")))
}

fn session(path: &Path) -> Result<Session, FaceEngineError> {
    Session::builder(environment()?)
        .map_err(failed)?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(failed)?
        .with_intra_threads(THREADS)
        .map_err(failed)?
        .commit_from_file(path)
        .map_err(failed)
}

fn failed<T>(error: ort::Error<T>) -> FaceEngineError {
    FaceEngineError::Inference(error.to_string())
}

/// The image reduced to fit [`DETECTOR_EDGE`] and padded (bottom/right) to a multiple of 32.
/// Returns the padded planar BGR floats, the padded size and the scale applied to the image.
fn detector_input(
    image: &RgbImage,
    bgr: bool,
    mean: f32,
    scale: f32,
    fixed: Option<u32>,
) -> (Vec<f32>, u32, u32, f32) {
    let longest = image.width().max(image.height()) as f32;
    let ratio = match fixed {
        // A static graph takes exactly this square: scale the longest side to it.
        Some(edge) => edge as f32 / longest,
        None => (DETECTOR_EDGE as f32 / longest).min(1.0),
    };
    let width = ((image.width() as f32 * ratio).round() as u32).max(1);
    let height = ((image.height() as f32 * ratio).round() as u32).max(1);
    let resized = if width == image.width() && height == image.height() {
        image.clone()
    } else {
        image::imageops::resize(image, width, height, FilterType::Triangle)
    };
    let (padded_width, padded_height) = match fixed {
        Some(edge) => (edge, edge),
        None => (width.div_ceil(32) * 32, height.div_ceil(32) * 32),
    };
    let plane = (padded_width * padded_height) as usize;
    let mut data = vec![(0.0 - mean) * scale; plane * 3];
    for (x, y, pixel) in resized.enumerate_pixels() {
        let offset = (y * padded_width + x) as usize;
        for channel in 0..3 {
            let source = if bgr { 2 - channel } else { channel };
            data[channel * plane + offset] = (f32::from(pixel.0[source]) - mean) * scale;
        }
    }
    (data, padded_width, padded_height, ratio)
}

fn rescale(mut faces: Vec<FaceCandidate>, ratio: f32) -> Vec<FaceCandidate> {
    for face in &mut faces {
        face.bounds.x1 /= ratio;
        face.bounds.y1 /= ratio;
        face.bounds.x2 /= ratio;
        face.bounds.y2 /= ratio;
        for point in &mut face.landmarks {
            *point = (point.0 / ratio, point.1 / ratio);
        }
    }
    faces
}

fn floats<'a>(
    outputs: &'a ort::session::SessionOutputs<'_>,
    name: &str,
) -> Result<&'a [f32], FaceEngineError> {
    outputs
        .get(name)
        .ok_or_else(|| FaceEngineError::Inference(format!("model has no output {name}")))?
        .try_extract_tensor::<f32>()
        .map(|(_, values)| values)
        .map_err(|error| FaceEngineError::Inference(format!("output {name}: {error}")))
}

/// YuNet (OpenCV zoo `face_detection_yunet_2023mar.onnx`).
pub struct YuNetDetector {
    session: Mutex<Session>,
}

impl YuNetDetector {
    /// Loads the model file.
    ///
    /// # Errors
    ///
    /// The file is missing or not a usable graph.
    pub fn open(path: &Path) -> Result<Self, FaceEngineError> {
        Ok(Self {
            session: Mutex::new(session(path)?),
        })
    }
}

impl FaceDetector for YuNetDetector {
    fn detect(&self, image: &RgbImage) -> Result<Vec<FaceCandidate>, FaceEngineError> {
        // YuNet reads BGR in 0..=255 without normalisation.
        let (data, width, height, ratio) = detector_input(image, true, 0.0, 1.0, Some(YUNET_EDGE));
        let shape = [1_i64, 3, i64::from(height), i64::from(width)];
        let input = Value::from_array((shape, data))
            .map_err(|error| FaceEngineError::Inference(error.to_string()))?;
        let mut session = self
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let input_name = session.inputs()[0].name().to_owned();
        let outputs = session
            .run(vec![(input_name.as_str(), input)])
            .map_err(failed)?;
        let mut heads = Vec::new();
        for stride in STRIDES {
            heads.push((
                DetectorHead {
                    stride,
                    scores: floats(&outputs, &format!("cls_{stride}"))?,
                    boxes: floats(&outputs, &format!("bbox_{stride}"))?,
                    landmarks: floats(&outputs, &format!("kps_{stride}"))?,
                },
                floats(&outputs, &format!("obj_{stride}"))?,
            ));
        }
        Ok(rescale(decode_yunet(&heads, width, DETECTOR_FLOOR), ratio))
    }
}

/// SCRFD (`det_10g.onnx` of InsightFace buffalo_l).
pub struct ScrfdDetector {
    session: Mutex<Session>,
}

impl ScrfdDetector {
    /// Loads the model file.
    ///
    /// # Errors
    ///
    /// The file is missing or not a usable graph.
    pub fn open(path: &Path) -> Result<Self, FaceEngineError> {
        Ok(Self {
            session: Mutex::new(session(path)?),
        })
    }
}

impl FaceDetector for ScrfdDetector {
    fn detect(&self, image: &RgbImage) -> Result<Vec<FaceCandidate>, FaceEngineError> {
        // SCRFD reads RGB normalised with (x - 127.5) / 128.
        let (data, width, height, ratio) = detector_input(image, false, 127.5, 1.0 / 128.0, None);
        let shape = [1_i64, 3, i64::from(height), i64::from(width)];
        let input = Value::from_array((shape, data))
            .map_err(|error| FaceEngineError::Inference(error.to_string()))?;
        let mut session = self
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let input_name = session.inputs()[0].name().to_owned();
        let names: Vec<String> = session
            .outputs()
            .iter()
            .map(|outlet| outlet.name().to_owned())
            .collect();
        if names.len() != 9 {
            return Err(FaceEngineError::Inference(
                "a SCRFD graph with landmarks has nine outputs".to_owned(),
            ));
        }
        let outputs = session
            .run(vec![(input_name.as_str(), input)])
            .map_err(failed)?;
        // Outputs are ordered scores, boxes, landmarks, each for strides 8, 16, 32.
        let mut heads = Vec::new();
        for (index, stride) in STRIDES.into_iter().enumerate() {
            heads.push(DetectorHead {
                stride,
                scores: floats(&outputs, &names[index])?,
                boxes: floats(&outputs, &names[index + 3])?,
                landmarks: floats(&outputs, &names[index + 6])?,
            });
        }
        Ok(rescale(decode_scrfd(&heads, width, DETECTOR_FLOOR), ratio))
    }
}

/// An ArcFace-type recogniser (AuraFace v1 `glintr100.onnx`, buffalo_l `w600k_r50.onnx`).
pub struct ArcFaceRecogniser {
    session: Mutex<Session>,
    dimensions: usize,
}

impl ArcFaceRecogniser {
    /// Loads the model file; `dimensions` is the vector size the model answers (512).
    ///
    /// # Errors
    ///
    /// The file is missing or not a usable graph.
    pub fn open(path: &Path, dimensions: usize) -> Result<Self, FaceEngineError> {
        Ok(Self {
            session: Mutex::new(session(path)?),
            dimensions,
        })
    }
}

impl FaceRecogniser for ArcFaceRecogniser {
    fn dimensions(&self) -> usize {
        self.dimensions
    }

    fn embed(&self, aligned: &RgbImage) -> Result<Vec<f32>, FaceEngineError> {
        let plane = (ALIGNED_FACE_SIZE * ALIGNED_FACE_SIZE) as usize;
        let mut data = vec![0.0_f32; plane * 3];
        for (x, y, pixel) in aligned.enumerate_pixels() {
            let offset = (y * ALIGNED_FACE_SIZE + x) as usize;
            for channel in 0..3 {
                data[channel * plane + offset] = (f32::from(pixel.0[channel]) - 127.5) / 127.5;
            }
        }
        let side = i64::from(ALIGNED_FACE_SIZE);
        let input = Value::from_array(([1_i64, 3, side, side], data))
            .map_err(|error| FaceEngineError::Inference(error.to_string()))?;
        let mut session = self
            .session
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let input_name = session.inputs()[0].name().to_owned();
        let output_name = session.outputs()[0].name().to_owned();
        let outputs = session
            .run(vec![(input_name.as_str(), input)])
            .map_err(failed)?;
        let values = floats(&outputs, &output_name)?;
        if values.len() != self.dimensions {
            return Err(FaceEngineError::Inference(format!(
                "the model answered {} numbers, expected {}",
                values.len(),
                self.dimensions
            )));
        }
        Ok(values.to_vec())
    }
}
