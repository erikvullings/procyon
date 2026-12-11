//! Face detection and embedding as a pipeline of two replaceable models (task 0427).
//!
//! A [`FaceDetector`] finds boxes and five landmarks in an upright image, [`align_face`] warps a
//! face onto the ArcFace template and a [`FaceRecogniser`] turns the aligned crop into an identity
//! vector. The ONNX engines live in `face_onnx.rs`; tests use deterministic fakes. Everything here
//! is pure computation on bounded in-memory pixels: no paths, no I/O.

use image::{Rgb, RgbImage};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

/// Side of the aligned crop an ArcFace-type recogniser reads.
pub const ALIGNED_FACE_SIZE: u32 = 112;
/// Most faces kept from one image (best scores first).
pub const MAX_FACES_PER_IMAGE: usize = 32;
/// Faces whose shorter side is below this many pixels (on the 1024 px input) are too small to
/// recognise: on a real camera roll they rarely matched anyone (task 0427 measurements).
pub const MIN_FACE_PIXELS: f32 = 32.0;
/// Detections below this confidence are dropped. On a real camera roll YuNet scored meter dials,
/// hands and objects up to 0.71 and real faces from 0.76 up (task 0427 measurements).
pub const MIN_FACE_SCORE: f32 = 0.75;
/// Intersection over union above which a weaker detection is a duplicate.
pub const NMS_IOU: f32 = 0.4;

/// The five landmarks every supported detector reports, in the order right eye (image left), left
/// eye (image right), nose tip, right mouth corner, left mouth corner.
pub type Landmarks = [(f32, f32); 5];

/// The ArcFace reference landmarks in a 112 x 112 crop.
pub const ARCFACE_TEMPLATE: Landmarks = [
    (38.2946, 51.6963),
    (73.5318, 51.5014),
    (56.0252, 71.7366),
    (41.5493, 92.3655),
    (70.7299, 92.2041),
];

/// Why a face could not be detected or embedded.
#[derive(Debug, Error)]
pub enum FaceEngineError {
    /// The image could not be decoded.
    #[error("the image could not be decoded: {0}")]
    Decode(String),
    /// A model failed.
    #[error("face model failed: {0}")]
    Inference(String),
    /// The models are not installed, or a file does not match its pinned checksum.
    #[error("face models unavailable: {0}")]
    Unavailable(String),
    /// The request was cancelled.
    #[error("cancelled")]
    Cancelled,
}

/// An axis-aligned box in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PixelBox {
    /// Left edge.
    pub x1: f32,
    /// Top edge.
    pub y1: f32,
    /// Right edge.
    pub x2: f32,
    /// Bottom edge.
    pub y2: f32,
}

impl PixelBox {
    /// Width.
    #[must_use]
    pub fn width(&self) -> f32 {
        (self.x2 - self.x1).max(0.0)
    }

    /// Height.
    #[must_use]
    pub fn height(&self) -> f32 {
        (self.y2 - self.y1).max(0.0)
    }

    /// Intersection over union with `other`.
    #[must_use]
    pub fn iou(&self, other: &Self) -> f32 {
        let width = (self.x2.min(other.x2) - self.x1.max(other.x1)).max(0.0);
        let height = (self.y2.min(other.y2) - self.y1.max(other.y1)).max(0.0);
        let intersection = width * height;
        let union = self.width() * self.height() + other.width() * other.height() - intersection;
        if union <= 0.0 {
            0.0
        } else {
            intersection / union
        }
    }
}

/// One face a detector found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceCandidate {
    /// The face box in image pixels.
    pub bounds: PixelBox,
    /// The five landmarks in image pixels.
    pub landmarks: Landmarks,
    /// Detector confidence in 0..=1.
    pub score: f32,
}

/// Finds faces in an upright RGB image.
pub trait FaceDetector: Send + Sync {
    /// Every face above the detector's own floor; the pipeline filters and orders them.
    ///
    /// # Errors
    ///
    /// Model failures.
    fn detect(&self, image: &RgbImage) -> Result<Vec<FaceCandidate>, FaceEngineError>;
}

/// Turns an aligned 112 x 112 face into an identity vector.
pub trait FaceRecogniser: Send + Sync {
    /// Dimensions of the vectors.
    fn dimensions(&self) -> usize;

    /// The identity vector of one aligned face (it need not be normalised).
    ///
    /// # Errors
    ///
    /// Model failures.
    fn embed(&self, aligned: &RgbImage) -> Result<Vec<f32>, FaceEngineError>;
}

/// A face box normalised to the image (top-left origin, 0..=1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceBox {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

/// A detected and embedded face.
#[derive(Debug, Clone, PartialEq)]
pub struct DetectedFace {
    /// The face box.
    pub bounds: FaceBox,
    /// Detector confidence.
    pub score: f32,
    /// Unit-length identity vector.
    pub embedding: Vec<f32>,
}

/// Detects and embeds the faces of one encoded image.
pub trait FaceEngine: Send + Sync {
    /// Dimensions of the identity vectors.
    fn dimensions(&self) -> usize;

    /// The faces of the image, best first.
    ///
    /// # Errors
    ///
    /// Decoding, model failures or cancellation.
    fn detect_and_embed(
        &self,
        bytes: &[u8],
        cancellation: &CancellationToken,
    ) -> Result<Vec<DetectedFace>, FaceEngineError>;
}

/// A [`FaceEngine`] made of a detector and a recogniser.
pub struct FacePipeline<D, R> {
    detector: D,
    recogniser: R,
}

impl<D: FaceDetector, R: FaceRecogniser> FacePipeline<D, R> {
    /// Pairs a detector with a recogniser.
    #[must_use]
    pub const fn new(detector: D, recogniser: R) -> Self {
        Self {
            detector,
            recogniser,
        }
    }
}

impl<D: FaceDetector, R: FaceRecogniser> FaceEngine for FacePipeline<D, R> {
    fn dimensions(&self) -> usize {
        self.recogniser.dimensions()
    }

    fn detect_and_embed(
        &self,
        bytes: &[u8],
        cancellation: &CancellationToken,
    ) -> Result<Vec<DetectedFace>, FaceEngineError> {
        let image = image::load_from_memory(bytes)
            .map_err(|error| FaceEngineError::Decode(error.to_string()))?
            .to_rgb8();
        let (width, height) = (image.width() as f32, image.height() as f32);
        let mut candidates = self.detector.detect(&image)?;
        candidates.retain(|face| {
            face.score >= MIN_FACE_SCORE
                && face.bounds.width().min(face.bounds.height()) >= MIN_FACE_PIXELS
        });
        let candidates = non_maximum_suppression(candidates, NMS_IOU);
        let mut faces = Vec::with_capacity(candidates.len().min(MAX_FACES_PER_IMAGE));
        for candidate in candidates.into_iter().take(MAX_FACES_PER_IMAGE) {
            if cancellation.is_cancelled() {
                return Err(FaceEngineError::Cancelled);
            }
            let aligned = align_face(&image, &candidate.landmarks);
            let embedding = normalise(self.recogniser.embed(&aligned)?);
            let x = (candidate.bounds.x1 / width).clamp(0.0, 1.0);
            let y = (candidate.bounds.y1 / height).clamp(0.0, 1.0);
            let right = (candidate.bounds.x2 / width).clamp(0.0, 1.0);
            let bottom = (candidate.bounds.y2 / height).clamp(0.0, 1.0);
            faces.push(DetectedFace {
                bounds: FaceBox {
                    x,
                    y,
                    width: (right - x).max(0.0),
                    height: (bottom - y).max(0.0),
                },
                score: candidate.score,
                embedding,
            });
        }
        Ok(faces)
    }
}

/// Scales a vector to unit length; a zero vector stays zero.
#[must_use]
pub fn normalise(mut vector: Vec<f32>) -> Vec<f32> {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm > f32::EPSILON {
        for value in &mut vector {
            *value /= norm;
        }
    }
    vector
}

/// Keeps the best-scoring face of every cluster of overlapping detections. The result is ordered
/// by score (best first), ties by position, so it does not depend on the detector's output order.
#[must_use]
pub fn non_maximum_suppression(
    mut candidates: Vec<FaceCandidate>,
    iou_threshold: f32,
) -> Vec<FaceCandidate> {
    candidates.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(a.bounds.x1.total_cmp(&b.bounds.x1))
            .then(a.bounds.y1.total_cmp(&b.bounds.y1))
    });
    let mut kept: Vec<FaceCandidate> = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        if kept
            .iter()
            .all(|face| face.bounds.iou(&candidate.bounds) <= iou_threshold)
        {
            kept.push(candidate);
        }
    }
    kept
}

/// The similarity transform `[[a, -b, tx], [b, a, ty]]` that maps `source` onto `target` in the
/// least-squares sense (Umeyama, two dimensions).
#[must_use]
pub fn similarity_transform(source: &Landmarks, target: &Landmarks) -> [f32; 4] {
    let count = source.len() as f32;
    let mean = |points: &Landmarks| {
        (
            points.iter().map(|p| p.0).sum::<f32>() / count,
            points.iter().map(|p| p.1).sum::<f32>() / count,
        )
    };
    let (sx, sy) = mean(source);
    let (tx, ty) = mean(target);
    let (mut dot, mut cross, mut energy) = (0.0_f32, 0.0_f32, 0.0_f32);
    for (s, t) in source.iter().zip(target) {
        let (px, py) = (s.0 - sx, s.1 - sy);
        let (qx, qy) = (t.0 - tx, t.1 - ty);
        dot += px * qx + py * qy;
        cross += px * qy - py * qx;
        energy += px * px + py * py;
    }
    if energy <= f32::EPSILON {
        return [1.0, 0.0, tx - sx, ty - sy];
    }
    let (a, b) = (dot / energy, cross / energy);
    [a, b, tx - (a * sx - b * sy), ty - (b * sx + a * sy)]
}

/// Warps the face with the given landmarks onto the ArcFace template: a 112 x 112 crop.
#[must_use]
pub fn align_face(image: &RgbImage, landmarks: &Landmarks) -> RgbImage {
    let [a, b, tx, ty] = similarity_transform(landmarks, &ARCFACE_TEMPLATE);
    let determinant = a * a + b * b;
    let mut output = RgbImage::new(ALIGNED_FACE_SIZE, ALIGNED_FACE_SIZE);
    if determinant <= f32::EPSILON {
        return output;
    }
    for v in 0..ALIGNED_FACE_SIZE {
        for u in 0..ALIGNED_FACE_SIZE {
            // Inverse of the similarity: source = M^-1 (target - t).
            let (dx, dy) = (u as f32 - tx, v as f32 - ty);
            let x = (a * dx + b * dy) / determinant;
            let y = (-b * dx + a * dy) / determinant;
            output.put_pixel(u, v, sample_bilinear(image, x, y));
        }
    }
    output
}

fn sample_bilinear(image: &RgbImage, x: f32, y: f32) -> Rgb<u8> {
    let (width, height) = (image.width() as f32, image.height() as f32);
    if x < 0.0 || y < 0.0 || x > width - 1.0 || y > height - 1.0 {
        return Rgb([0, 0, 0]);
    }
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (x0, y0) = (x0 as u32, y0 as u32);
    let (x1, y1) = (
        (x0 + 1).min(image.width() - 1),
        (y0 + 1).min(image.height() - 1),
    );
    let mut out = [0_u8; 3];
    for (channel, slot) in out.iter_mut().enumerate() {
        let p = |px: u32, py: u32| f32::from(image.get_pixel(px, py).0[channel]);
        let top = p(x0, y0) * (1.0 - fx) + p(x1, y0) * fx;
        let bottom = p(x0, y1) * (1.0 - fx) + p(x1, y1) * fx;
        *slot = (top * (1.0 - fy) + bottom * fy).round().clamp(0.0, 255.0) as u8;
    }
    Rgb(out)
}

/// One detector output head: the score, box and landmark tensors of one stride.
#[derive(Debug, Clone, Copy)]
pub struct DetectorHead<'a> {
    /// The stride of this head in pixels.
    pub stride: u32,
    /// Face scores, one per anchor (YuNet: `sqrt(cls * obj)` is computed by the caller).
    pub scores: &'a [f32],
    /// Four values per anchor.
    pub boxes: &'a [f32],
    /// Ten values per anchor.
    pub landmarks: &'a [f32],
}

/// Decodes YuNet heads (OpenCV zoo, 2023 March) for an input of `width` x `height` pixels into
/// candidates in input pixels. `cls` and `obj` are already sigmoid outputs in that model.
#[must_use]
pub fn decode_yunet(
    heads: &[(DetectorHead<'_>, &[f32])],
    width: u32,
    min_score: f32,
) -> Vec<FaceCandidate> {
    let mut candidates = Vec::new();
    for (head, objectness) in heads {
        let stride = head.stride as f32;
        let columns = (width / head.stride) as usize;
        if columns == 0 {
            continue;
        }
        for (index, class) in head.scores.iter().enumerate() {
            let objectness = objectness.get(index).copied().unwrap_or(0.0);
            let score = (class.clamp(0.0, 1.0) * objectness.clamp(0.0, 1.0)).sqrt();
            if score < min_score {
                continue;
            }
            let (Some(b), Some(k)) = (
                head.boxes.get(index * 4..index * 4 + 4),
                head.landmarks.get(index * 10..index * 10 + 10),
            ) else {
                continue;
            };
            let (row, column) = ((index / columns) as f32, (index % columns) as f32);
            let cx = (column + b[0]) * stride;
            let cy = (row + b[1]) * stride;
            let (w, h) = (b[2].exp() * stride, b[3].exp() * stride);
            let mut landmarks = [(0.0, 0.0); 5];
            for (n, point) in landmarks.iter_mut().enumerate() {
                *point = ((column + k[2 * n]) * stride, (row + k[2 * n + 1]) * stride);
            }
            candidates.push(FaceCandidate {
                bounds: PixelBox {
                    x1: cx - w / 2.0,
                    y1: cy - h / 2.0,
                    x2: cx + w / 2.0,
                    y2: cy + h / 2.0,
                },
                landmarks,
                score,
            });
        }
    }
    candidates
}

/// Decodes SCRFD heads (InsightFace `det_10g`, two anchors per cell) into candidates in input
/// pixels. Box and landmark values are distances in strides from the anchor centre.
#[must_use]
pub fn decode_scrfd(heads: &[DetectorHead<'_>], width: u32, min_score: f32) -> Vec<FaceCandidate> {
    const ANCHORS_PER_CELL: usize = 2;
    let mut candidates = Vec::new();
    for head in heads {
        let stride = head.stride as f32;
        let columns = (width / head.stride) as usize;
        if columns == 0 {
            continue;
        }
        for (index, score) in head.scores.iter().enumerate() {
            if *score < min_score {
                continue;
            }
            let (Some(b), Some(k)) = (
                head.boxes.get(index * 4..index * 4 + 4),
                head.landmarks.get(index * 10..index * 10 + 10),
            ) else {
                continue;
            };
            let cell = index / ANCHORS_PER_CELL;
            let (cx, cy) = (
                (cell % columns) as f32 * stride,
                (cell / columns) as f32 * stride,
            );
            let mut landmarks = [(0.0, 0.0); 5];
            for (n, point) in landmarks.iter_mut().enumerate() {
                *point = (cx + k[2 * n] * stride, cy + k[2 * n + 1] * stride);
            }
            candidates.push(FaceCandidate {
                bounds: PixelBox {
                    x1: cx - b[0] * stride,
                    y1: cy - b[1] * stride,
                    x2: cx + b[2] * stride,
                    y2: cy + b[3] * stride,
                },
                landmarks,
                score: *score,
            });
        }
    }
    candidates
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Detects faces by reading marker pixels: every pure-red 8 x 8 block is a face centre.
    pub(crate) struct BlockDetector;

    impl FaceDetector for BlockDetector {
        fn detect(&self, image: &RgbImage) -> Result<Vec<FaceCandidate>, FaceEngineError> {
            let mut faces = Vec::new();
            for y in (0..image.height().saturating_sub(7)).step_by(8) {
                for x in (0..image.width().saturating_sub(7)).step_by(8) {
                    if image.get_pixel(x, y).0[0] == 255 && image.get_pixel(x, y).0[1] < 255 {
                        let (cx, cy) = (x as f32 + 4.0, y as f32 + 4.0);
                        let mut landmarks = ARCFACE_TEMPLATE;
                        for point in &mut landmarks {
                            *point = (cx + (point.0 - 56.0) * 0.5, cy + (point.1 - 56.0) * 0.5);
                        }
                        faces.push(FaceCandidate {
                            bounds: PixelBox {
                                x1: cx - 30.0,
                                y1: cy - 30.0,
                                x2: cx + 30.0,
                                y2: cy + 30.0,
                            },
                            landmarks,
                            score: 0.9 - (x as f32) * 0.0001,
                        });
                    }
                }
            }
            Ok(faces)
        }
    }

    /// Embeds an aligned face into the direction given by its mean green channel.
    pub(crate) struct GreenRecogniser;

    impl FaceRecogniser for GreenRecogniser {
        fn dimensions(&self) -> usize {
            4
        }

        fn embed(&self, aligned: &RgbImage) -> Result<Vec<f32>, FaceEngineError> {
            let mean = aligned.pixels().map(|p| f32::from(p.0[1])).sum::<f32>()
                / (aligned.width() * aligned.height()) as f32;
            Ok(vec![mean, 1.0, 0.0, 0.0])
        }
    }

    fn close(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 0.05 && (a.1 - b.1).abs() < 0.05
    }

    #[test]
    fn the_similarity_transform_maps_scaled_rotated_landmarks_onto_the_template() {
        // The template rotated by 20 degrees, scaled by 3, moved by (200, 90).
        let (sin, cos) = 20.0_f32.to_radians().sin_cos();
        let mut source = ARCFACE_TEMPLATE;
        for point in &mut source {
            *point = (
                3.0 * (cos * point.0 - sin * point.1) + 200.0,
                3.0 * (sin * point.0 + cos * point.1) + 90.0,
            );
        }
        let [a, b, tx, ty] = similarity_transform(&source, &ARCFACE_TEMPLATE);
        for (s, t) in source.iter().zip(&ARCFACE_TEMPLATE) {
            let mapped = (a * s.0 - b * s.1 + tx, b * s.0 + a * s.1 + ty);
            assert!(close(mapped, *t), "{mapped:?} vs {t:?}");
        }
    }

    #[test]
    fn alignment_samples_the_source_pixels_under_the_template_landmarks() {
        let mut image = RgbImage::from_pixel(300, 300, Rgb([10, 10, 10]));
        // A bright dot on the nose landmark of a face whose landmarks are the template + (100, 80).
        let mut landmarks = ARCFACE_TEMPLATE;
        for point in &mut landmarks {
            *point = (point.0 + 100.0, point.1 + 80.0);
        }
        for dy in 0..3 {
            for dx in 0..3 {
                image.put_pixel(156 + dx - 1, 152 + dy - 1, Rgb([250, 250, 250]));
            }
        }
        let aligned = align_face(&image, &landmarks);
        assert_eq!(aligned.dimensions(), (ALIGNED_FACE_SIZE, ALIGNED_FACE_SIZE));
        assert!(
            aligned.get_pixel(56, 72).0[0] > 200,
            "nose dot at the template nose"
        );
        assert!(aligned.get_pixel(10, 10).0[0] < 50);
    }

    #[test]
    fn suppression_keeps_the_best_of_overlapping_boxes_in_a_stable_order() {
        let face = |x1: f32, score: f32| FaceCandidate {
            bounds: PixelBox {
                x1,
                y1: 0.0,
                x2: x1 + 50.0,
                y2: 50.0,
            },
            landmarks: ARCFACE_TEMPLATE,
            score,
        };
        let shuffled = vec![
            face(5.0, 0.7),
            face(200.0, 0.8),
            face(0.0, 0.9),
            face(400.0, 0.8),
        ];
        let kept = non_maximum_suppression(shuffled.clone(), NMS_IOU);
        let positions: Vec<f32> = kept.iter().map(|f| f.bounds.x1).collect();
        assert_eq!(positions, vec![0.0, 200.0, 400.0]);
        let mut reversed = shuffled;
        reversed.reverse();
        let again: Vec<f32> = non_maximum_suppression(reversed, NMS_IOU)
            .iter()
            .map(|f| f.bounds.x1)
            .collect();
        assert_eq!(again, positions);
    }

    #[test]
    fn yunet_heads_decode_to_boxes_and_landmarks_in_input_pixels() {
        // Stride 8 on a 64 px wide input: 8 columns. Cell (row 1, column 2) holds a face.
        let cells = 8 * 8;
        let mut class = vec![0.0_f32; cells];
        let mut object = vec![0.0_f32; cells];
        let mut boxes = vec![0.0_f32; cells * 4];
        let mut points = vec![0.0_f32; cells * 10];
        let index = 8 + 2;
        class[index] = 0.81;
        object[index] = 0.81;
        boxes[index * 4..index * 4 + 4].copy_from_slice(&[
            0.5,
            0.5,
            1.0_f32.ln() + 1.0,
            2.0_f32.ln(),
        ]);
        for n in 0..5 {
            points[index * 10 + 2 * n] = n as f32;
            points[index * 10 + 2 * n + 1] = 0.5;
        }
        let head = DetectorHead {
            stride: 8,
            scores: &class,
            boxes: &boxes,
            landmarks: &points,
        };
        let faces = decode_yunet(&[(head, &object)], 64, 0.5);
        assert_eq!(faces.len(), 1);
        let face = faces[0];
        assert!((face.score - 0.81).abs() < 1e-5);
        // Centre (2.5 * 8, 1.5 * 8) = (20, 12); size (e * 8, 2 * 8).
        let width = std::f32::consts::E * 8.0;
        assert!((face.bounds.x1 - (20.0 - width / 2.0)).abs() < 1e-3);
        assert!((face.bounds.y2 - (12.0 + 8.0)).abs() < 1e-3);
        assert!(close(face.landmarks[1], ((2.0 + 1.0) * 8.0, 12.0)));
    }

    #[test]
    fn scrfd_heads_decode_two_anchors_per_cell() {
        // 4 columns at stride 8; cell 5 (row 1, column 1), second anchor = index 11.
        let mut scores = vec![0.0_f32; 16 * 2];
        let mut boxes = vec![0.0_f32; 16 * 2 * 4];
        let points = vec![0.0_f32; 16 * 2 * 10];
        scores[11] = 0.95;
        boxes[44..48].copy_from_slice(&[1.0, 2.0, 3.0, 4.0]);
        let head = DetectorHead {
            stride: 8,
            scores: &scores,
            boxes: &boxes,
            landmarks: &points,
        };
        let faces = decode_scrfd(&[head], 32, 0.5);
        assert_eq!(faces.len(), 1);
        // Anchor centre (8, 8): box 8-8, 8-16, 8+24, 8+32.
        assert_eq!(
            (
                faces[0].bounds.x1,
                faces[0].bounds.y1,
                faces[0].bounds.x2,
                faces[0].bounds.y2
            ),
            (0.0, -8.0, 32.0, 40.0)
        );
    }

    fn jpeg_with_faces(blocks: &[(u32, u32)]) -> Vec<u8> {
        let mut image = RgbImage::from_pixel(320, 240, Rgb([20, 20, 20]));
        for (bx, by) in blocks {
            for y in by * 8..by * 8 + 8 {
                for x in bx * 8..bx * 8 + 8 {
                    image.put_pixel(x, y, Rgb([255, 0, 0]));
                }
            }
        }
        let mut bytes = Vec::new();
        image
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .expect("encode");
        bytes
    }

    #[test]
    fn the_pipeline_orders_faces_by_score_and_normalises_boxes_and_vectors() {
        let engine = FacePipeline::new(BlockDetector, GreenRecogniser);
        // Faces at x = 8 and x = 240 (the left one scores higher).
        let faces = engine
            .detect_and_embed(
                &jpeg_with_faces(&[(30, 10), (1, 10)]),
                &CancellationToken::new(),
            )
            .expect("faces");
        assert_eq!(faces.len(), 2);
        assert!(faces[0].score > faces[1].score);
        assert!(faces[0].bounds.x < faces[1].bounds.x);
        for face in &faces {
            let norm: f32 = face.embedding.iter().map(|v| v * v).sum::<f32>().sqrt();
            assert!((norm - 1.0).abs() < 1e-4);
            assert!(face.bounds.x + face.bounds.width <= 1.0 + f32::EPSILON);
        }
    }

    /// Reports fixed `(score, side)` candidates side by side, whatever the image.
    struct FixedDetector(Vec<(f32, f32)>);

    impl FaceDetector for FixedDetector {
        fn detect(&self, _image: &RgbImage) -> Result<Vec<FaceCandidate>, FaceEngineError> {
            Ok(self
                .0
                .iter()
                .enumerate()
                .map(|(index, &(score, side))| {
                    let x1 = index as f32 * 80.0;
                    let (cx, cy) = (x1 + side / 2.0, 100.0);
                    let mut landmarks = ARCFACE_TEMPLATE;
                    for point in &mut landmarks {
                        *point = (cx + (point.0 - 56.0) * 0.2, cy + (point.1 - 56.0) * 0.2);
                    }
                    FaceCandidate {
                        bounds: PixelBox {
                            x1,
                            y1: cy - side / 2.0,
                            x2: x1 + side,
                            y2: cy + side / 2.0,
                        },
                        landmarks,
                        score,
                    }
                })
                .collect())
        }
    }

    #[test]
    fn weak_and_tiny_detections_are_dropped() {
        // Measured on a real camera roll (task 0427): YuNet scored meter dials, hands and objects up
        // to 0.71, while real faces from 0.76 up; faces under 32 px on the 1024 px input rarely
        // matched anyone.
        let engine = FacePipeline::new(
            FixedDetector(vec![(0.71, 60.0), (0.78, 34.0), (0.95, 28.0), (0.95, 32.0)]),
            GreenRecogniser,
        );
        let faces = engine
            .detect_and_embed(&jpeg_with_faces(&[]), &CancellationToken::new())
            .expect("faces");
        let scores: Vec<f32> = faces.iter().map(|face| face.score).collect();
        assert_eq!(scores, vec![0.95, 0.78]);
    }

    #[test]
    fn undecodable_and_cancelled_requests_fail_typed() {
        let engine = FacePipeline::new(BlockDetector, GreenRecogniser);
        assert!(matches!(
            engine.detect_and_embed(b"not an image", &CancellationToken::new()),
            Err(FaceEngineError::Decode(_))
        ));
        let token = CancellationToken::new();
        token.cancel();
        assert!(matches!(
            engine.detect_and_embed(&jpeg_with_faces(&[(5, 5)]), &token),
            Err(FaceEngineError::Cancelled)
        ));
    }
}
