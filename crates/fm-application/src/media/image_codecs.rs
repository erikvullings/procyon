//! The image formats `fm-metadata` does not handle itself (task 0536): AVIF output through
//! `ravif` (pure Rust), and HEIC input and output through the macOS system codec `sips`.
//!
//! They live here rather than in `fm-metadata` so the semantic worker does not build an AV1
//! encoder.

use fm_metadata::{
    ImageBatchError, ImageCodec, ImagePlan, OutputFormat, TransformedImage, transform_image_with,
};
use image::DynamicImage;
use ravif::{Encoder, Img, RGB8, RGBA8};
use tokio_util::sync::CancellationToken;

/// Encoder effort, 1 (slowest) to 10. Above the library's 4, so a batch finishes in reasonable
/// time; files are a few percent larger for it.
const AVIF_SPEED: u8 = 7;

/// Whether this host can read and write HEIC.
pub(crate) const HEIC_AVAILABLE: bool = cfg!(target_os = "macos");

/// [`fm_metadata::transform_image`] with every format this host can handle.
pub(crate) fn transform(
    bytes: &[u8],
    plan: &ImagePlan,
    cancellation: &CancellationToken,
) -> Result<TransformedImage, ImageBatchError> {
    if is_heif(bytes) {
        return heic::transform(bytes, plan, cancellation);
    }
    transform_image_with(bytes, plan, &HostCodec(cancellation.clone()))
}

/// Whether the file is a HEIF with HEVC pictures.
pub(crate) fn is_heif(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(4..12),
        Some(
            b"ftypheic" | b"ftypheix" | b"ftypheim" | b"ftypheis" | b"ftypmif1" | b"ftypmsf1"
        )
    )
    // An AVIF may call itself `mif1` too.
    && !bytes
        .get(8..32)
        .is_some_and(|brands| brands.windows(4).any(|brand| brand == b"avif"))
}

/// Holds the token that stops the system codec.
struct HostCodec(CancellationToken);

impl ImageCodec for HostCodec {
    fn supports(&self, format: OutputFormat) -> bool {
        match format {
            OutputFormat::Avif => true,
            OutputFormat::Heic => HEIC_AVAILABLE,
            _ => false,
        }
    }

    fn encode(
        &self,
        format: OutputFormat,
        picture: &DynamicImage,
        quality: u8,
        profile: Option<&[u8]>,
        exif: Option<&[u8]>,
    ) -> Result<Vec<u8>, String> {
        match format {
            OutputFormat::Avif => avif(picture, quality, exif),
            OutputFormat::Heic => heic::encode(picture, quality, profile, exif, &self.0),
            _ => Err("no encoder for this format".to_owned()),
        }
    }
}

/// AVIF carries no ICC profile here; the caller hands over sRGB pixels.
fn avif(picture: &DynamicImage, quality: u8, exif: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let mut encoder = Encoder::new()
        .with_quality(f32::from(quality))
        .with_alpha_quality(f32::from(quality))
        .with_speed(AVIF_SPEED);
    if let Some(exif) = exif {
        encoder = encoder.with_exif(exif.to_vec());
    }
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let encoded = if picture.color().has_alpha() {
        let pixels: Vec<RGBA8> = picture
            .to_rgba8()
            .pixels()
            .map(|pixel| {
                let [r, g, b, a] = pixel.0;
                RGBA8::new(r, g, b, a)
            })
            .collect();
        encoder.encode_rgba(Img::new(&pixels, width, height))
    } else {
        let pixels: Vec<RGB8> = picture
            .to_rgb8()
            .pixels()
            .map(|pixel| {
                let [r, g, b] = pixel.0;
                RGB8::new(r, g, b)
            })
            .collect();
        encoder.encode_rgb(Img::new(&pixels, width, height))
    };
    encoded
        .map(|encoded| encoded.avif_file)
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "macos")]
mod heic {
    //! `sips` ships with macOS and uses ImageIO. A process keeps the system codec out of our
    //! address space and needs no `unsafe`.

    use std::io::Cursor;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use fm_metadata::{
        ColorHandling, ImageBatchError, ImageNote, ImagePlan, MetadataPolicy, OutputFormat,
        TransformedImage, transform_decoded_image_with,
    };
    use image::codecs::png::PngEncoder;
    use image::metadata::Orientation;
    use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader};
    use tokio_util::sync::CancellationToken;

    use super::HostCodec;

    const TIMEOUT: Duration = Duration::from_secs(120);

    /// Converts `bytes` to `format` (a `sips` format name) through private temporary files.
    fn sips(
        bytes: &[u8],
        from: &str,
        format: &str,
        quality: Option<u8>,
        cancellation: &CancellationToken,
    ) -> Result<Vec<u8>, String> {
        let folder = tempfile::tempdir().map_err(|error| error.to_string())?;
        let input = folder.path().join(format!("in.{from}"));
        let output = folder.path().join(format!("out.{format}"));
        std::fs::write(&input, bytes).map_err(|error| error.to_string())?;
        run(command(&input, &output, format, quality), cancellation)?;
        std::fs::read(&output).map_err(|_| "the system codec wrote nothing".to_owned())
    }

    fn command(input: &Path, output: &Path, format: &str, quality: Option<u8>) -> Command {
        let mut command = Command::new("/usr/bin/sips");
        command.args(["-s", "format", format]);
        if let Some(quality) = quality {
            command.args(["-s", "formatOptions", &quality.to_string()]);
        }
        command
            .arg(input)
            .arg("--out")
            .arg(output)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    /// Runs the codec to its end, killing it when it takes too long or is no longer wanted.
    pub(super) fn run(
        mut command: Command,
        cancellation: &CancellationToken,
    ) -> Result<(), String> {
        let mut child = command.spawn().map_err(|error| error.to_string())?;
        let started = Instant::now();
        loop {
            match child.try_wait().map_err(|error| error.to_string())? {
                Some(status) if status.success() => return Ok(()),
                Some(_) => return Err("the system codec refused the picture".to_owned()),
                None if cancellation.is_cancelled() || started.elapsed() > TIMEOUT => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("the system codec was stopped".to_owned());
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    pub(super) fn encode(
        picture: &DynamicImage,
        quality: u8,
        profile: Option<&[u8]>,
        exif: Option<&[u8]>,
        cancellation: &CancellationToken,
    ) -> Result<Vec<u8>, String> {
        let mut png = Vec::new();
        let mut encoder = PngEncoder::new(&mut png);
        if let Some(profile) = profile {
            let _ = encoder.set_icc_profile(profile.to_vec());
        }
        if let Some(exif) = exif {
            let _ = encoder.set_exif_metadata(exif.to_vec());
        }
        picture
            .write_with_encoder(encoder)
            .map_err(|error| error.to_string())?;
        sips(&png, "png", "heic", Some(quality), cancellation)
    }

    /// HEIC in: the system decodes it to a PNG carrying its profile and EXIF, which then goes
    /// the usual way. There is no lossless way to rewrite a HEIC.
    pub(super) fn transform(
        bytes: &[u8],
        plan: &ImagePlan,
        cancellation: &CancellationToken,
    ) -> Result<TransformedImage, ImageBatchError> {
        let png =
            sips(bytes, "heic", "png", None, cancellation).map_err(ImageBatchError::Decode)?;
        let mut decoder = ImageReader::with_format(Cursor::new(&png), ImageFormat::Png)
            .into_decoder()
            .map_err(|error| ImageBatchError::Decode(error.to_string()))?;
        let (width, height) = decoder.dimensions();
        let turned = decoder
            .orientation()
            .is_ok_and(|orientation| orientation.to_exif() >= Orientation::Rotate90FlipH.to_exif());
        let shown = if turned {
            (height, width)
        } else {
            (width, height)
        };
        if plan.changes_nothing(shown) {
            return Err(ImageBatchError::NothingToDo);
        }
        let mut plan = plan.clone();
        let stays_heic = matches!(plan.format, None | Some(OutputFormat::Heic));
        if stays_heic {
            plan.format = Some(OutputFormat::Heic);
            // Not a conversion, so the colours stay unless asked otherwise.
            plan.color.get_or_insert(ColorHandling::Keep);
        }
        let mut result =
            transform_decoded_image_with(&png, &plan, &HostCodec(cancellation.clone()))?;
        if stays_heic {
            result.notes.push(ImageNote::Recompressed);
        }
        // Depth maps, gain maps and XMP do not survive the way through PNG.
        if !matches!(plan.metadata, MetadataPolicy::Strip(_))
            && !result.notes.contains(&ImageNote::MetadataNotCarried)
        {
            result.notes.push(ImageNote::MetadataNotCarried);
        }
        Ok(result)
    }
}

#[cfg(not(target_os = "macos"))]
mod heic {
    use fm_metadata::{ImageBatchError, ImagePlan, TransformedImage};
    use image::DynamicImage;
    use tokio_util::sync::CancellationToken;

    pub(super) fn encode(
        _picture: &DynamicImage,
        _quality: u8,
        _profile: Option<&[u8]>,
        _exif: Option<&[u8]>,
        _cancellation: &CancellationToken,
    ) -> Result<Vec<u8>, String> {
        Err("HEIC needs macOS".to_owned())
    }

    pub(super) fn transform(
        _bytes: &[u8],
        _plan: &ImagePlan,
        _cancellation: &CancellationToken,
    ) -> Result<TransformedImage, ImageBatchError> {
        Err(ImageBatchError::UnsupportedFormat)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    #[cfg(target_os = "macos")]
    use fm_metadata::{ColorHandling, ImageNote, MetadataPolicy};
    use image::{ImageFormat, Rgb, RgbImage};

    use super::*;

    fn transform(bytes: &[u8], plan: &ImagePlan) -> Result<TransformedImage, ImageBatchError> {
        super::transform(bytes, plan, &CancellationToken::new())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_cancelled_system_codec_is_killed() {
        let mut slow = std::process::Command::new("/bin/sleep");
        slow.arg("30");
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        let started = std::time::Instant::now();

        assert!(heic::run(slow, &cancellation).is_err());

        assert!(started.elapsed() < std::time::Duration::from_secs(10));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_heic_becomes_a_png_in_srgb() {
        let png = transform(&tagged_heic(), &to(OutputFormat::Png)).expect("heic to png");

        assert_eq!(png.extension, "png");
        assert_eq!(fm_metadata::image_dimensions(&png.bytes), Some((64, 32)));
        assert!(!png.bytes.windows(4).any(|window| window == b"iCCP"));
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        RgbImage::from_fn(width, height, |x, y| {
            Rgb([(x * 7) as u8, (y * 11) as u8, 90])
        })
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .expect("encode");
        bytes
    }

    fn to(format: OutputFormat) -> ImagePlan {
        ImagePlan {
            format: Some(format),
            ..ImagePlan::default()
        }
    }

    /// The size an AVIF or HEIF declares for its picture.
    fn declared_size(bytes: &[u8]) -> Option<(u32, u32)> {
        let at = bytes.windows(4).position(|window| window == b"ispe")?;
        let side = |from: usize| {
            bytes
                .get(from..from + 4)
                .and_then(|side| side.try_into().ok())
                .map(u32::from_be_bytes)
        };
        Some((side(at + 8)?, side(at + 12)?))
    }

    #[test]
    fn writes_avif_of_the_right_size_with_and_without_transparency() {
        let result = transform(&png(34, 18), &to(OutputFormat::Avif)).expect("avif");

        assert_eq!(result.extension, "avif");
        assert_eq!(result.bytes.get(4..12), Some(&b"ftypavif"[..]));
        assert_eq!(declared_size(&result.bytes), Some((34, 18)));
        assert!(!is_heif(&result.bytes));

        let mut transparent = Vec::new();
        image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 128]))
            .write_to(&mut Cursor::new(&mut transparent), ImageFormat::Png)
            .expect("encode");
        let result = transform(&transparent, &to(OutputFormat::Avif)).expect("alpha");
        assert_eq!(declared_size(&result.bytes), Some((8, 8)));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn heic_is_refused_without_a_system_codec() {
        assert!(matches!(
            transform(&png(8, 8), &to(OutputFormat::Heic)),
            Err(ImageBatchError::UnsupportedFormat)
        ));
    }

    /// A JPEG with a camera, a copyright and a position, as a HEIC is made from.
    #[cfg(target_os = "macos")]
    fn tagged_heic() -> Vec<u8> {
        use little_exif::exif_tag::ExifTag;
        use little_exif::filetype::FileExtension;
        use little_exif::metadata::Metadata;
        use little_exif::rational::uR64;

        let mut jpeg = Vec::new();
        RgbImage::from_pixel(64, 32, Rgb([10, 200, 30]))
            .write_to(&mut Cursor::new(&mut jpeg), ImageFormat::Jpeg)
            .expect("encode");
        let mut metadata = Metadata::new();
        metadata.set_tag(ExifTag::Copyright("(c) P".to_owned()));
        metadata.set_tag(ExifTag::GPSLatitudeRef("N".to_owned()));
        metadata.set_tag(ExifTag::GPSLatitude(
            [52, 5, 0]
                .map(|value| uR64 {
                    nominator: value,
                    denominator: 1,
                })
                .to_vec(),
        ));
        metadata
            .write_to_vec(&mut jpeg, FileExtension::JPEG)
            .expect("tags");
        let heic = transform(&jpeg, &to(OutputFormat::Heic)).expect("heic");
        assert_eq!(heic.extension, "heic");
        heic.bytes
    }

    #[cfg(target_os = "macos")]
    fn tags(bytes: &[u8]) -> Vec<exif::Tag> {
        exif::Reader::new()
            .read_from_container(&mut Cursor::new(bytes))
            .map(|exif| exif.fields().map(|field| field.tag).collect())
            .unwrap_or_default()
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_heic_is_written_read_and_loses_its_position_when_asked() {
        let heic = tagged_heic();
        assert!(is_heif(&heic));
        assert!(tags(&heic).contains(&exif::Tag::GPSLatitude));

        let to_jpeg = ImagePlan {
            metadata: MetadataPolicy::RemoveLocation,
            ..to(OutputFormat::Jpeg)
        };
        let jpeg = transform(&heic, &to_jpeg).expect("heic to jpeg");
        assert_eq!(fm_metadata::image_dimensions(&jpeg.bytes), Some((64, 32)));
        assert!(tags(&jpeg.bytes).contains(&exif::Tag::Copyright));
        assert!(!tags(&jpeg.bytes).contains(&exif::Tag::GPSLatitude));

        let stripped = ImagePlan {
            metadata: MetadataPolicy::Strip(Vec::new()),
            ..ImagePlan::default()
        };
        let again = transform(&heic, &stripped).expect("strip heic");
        assert_eq!(again.extension, "heic");
        assert!(again.notes.contains(&ImageNote::Recompressed));
        assert!(!tags(&again.bytes).contains(&exif::Tag::GPSLatitude));
        assert!(!tags(&again.bytes).contains(&exif::Tag::Copyright));

        let nothing = ImagePlan {
            color: Some(ColorHandling::Keep),
            ..ImagePlan::default()
        };
        assert!(matches!(
            transform(&heic, &nothing),
            Err(ImageBatchError::NothingToDo)
        ));
    }
}
