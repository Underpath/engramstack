//! Everything that touches untrusted image bytes. Decoding happens in a separate, short-lived
//! process with memory and CPU limits, and only re-encoded copies are ever stored or served.

use std::{
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbImage,
    codecs::jpeg::JpegEncoder, imageops::FilterType,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::{io::AsyncWriteExt, process::Command};

use crate::AppState;

pub const SIZES: [u32; 3] = [250, 500, 1200];
const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
pub struct Caps {
    pub max_side: u32,
    pub max_bytes: u64,
}

#[derive(Serialize, Deserialize)]
pub struct Processed {
    pub width: u32,
    pub height: u32,
    pub color: String,
}

pub fn file_path(cache_dir: &Path, sha: &str, size: u32) -> PathBuf {
    cache_dir
        .join("images")
        .join(&sha[..2])
        .join(format!("{sha}_{size}.jpg"))
}

pub fn too_large_message(bytes: u64, caps: Caps) -> String {
    format!(
        "Image is {:.1} MB; the limit is {:.1} MB.",
        bytes as f64 / 1_048_576.0,
        caps.max_bytes as f64 / 1_048_576.0
    )
}

/// Validates, decodes and resizes one image. Runs inside the worker process.
pub fn process(
    bytes: &[u8],
    max_side: u32,
    cache_dir: &Path,
    sha: &str,
) -> Result<Processed, String> {
    // The type is judged by content; the file name and any declared type are ignored.
    let format = match image::guess_format(bytes) {
        Ok(f @ (ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP)) => f,
        _ => return Err("Not a JPEG, PNG or WebP image.".into()),
    };
    let reader = || {
        let mut r = ImageReader::with_format(Cursor::new(bytes), format);
        let mut limits = Limits::default();
        limits.max_image_width = Some(max_side);
        limits.max_image_height = Some(max_side);
        limits.max_alloc = Some(u64::from(max_side) * u64::from(max_side) * 8);
        r.limits(limits);
        r
    };
    // Dimensions come from the header, so an oversized image is rejected before decoding.
    let (width, height) = ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .map_err(|_| "The image is damaged.".to_string())?;
    if width == 0 || height == 0 {
        return Err("The image is empty.".into());
    }
    if width > max_side || height > max_side {
        return Err(format!(
            "Image is {width} x {height} pixels; the limit is {max_side} x {max_side}."
        ));
    }
    let mut decoder = reader()
        .into_decoder()
        .map_err(|_| "The image is damaged.".to_string())?;
    let orientation = decoder.orientation().ok();
    let mut img =
        DynamicImage::from_decoder(decoder).map_err(|_| "The image is damaged.".to_string())?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    let rgb = flatten(img);

    let dir = file_path(cache_dir, sha, SIZES[0]);
    let dir = dir.parent().expect("image path has a parent");
    std::fs::create_dir_all(dir).map_err(|e| format!("Cannot write to the cache: {e}"))?;
    let full = DynamicImage::ImageRgb8(rgb);
    for size in SIZES {
        let scaled = if full.width() > size || full.height() > size {
            full.resize(size, size, FilterType::Lanczos3)
        } else {
            full.clone()
        };
        let path = file_path(cache_dir, sha, size);
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        let mut out = std::io::BufWriter::new(
            std::fs::File::create(&tmp).map_err(|e| format!("Cannot write to the cache: {e}"))?,
        );
        scaled
            .write_with_encoder(JpegEncoder::new_with_quality(&mut out, 86))
            .map_err(|e| format!("Cannot encode the image: {e}"))?;
        out.flush()
            .and_then(|()| std::fs::rename(&tmp, &path))
            .map_err(|e| format!("Cannot write to the cache: {e}"))?;
    }
    let color = dominant_color(&full.thumbnail(48, 48).to_rgb8());
    Ok(Processed {
        width: full.width(),
        height: full.height(),
        color,
    })
}

/// Drops transparency by compositing on white.
fn flatten(img: DynamicImage) -> RgbImage {
    if !img.color().has_alpha() {
        return img.into_rgb8();
    }
    let rgba = img.into_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let over_white =
            |c: u8| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a))) / 255) as u8;
        image::Rgb([over_white(r), over_white(g), over_white(b)])
    })
}

/// The most common colour, leaning towards saturated ones so a white margin does not always win.
pub fn dominant_color(img: &RgbImage) -> String {
    let mut buckets = std::collections::HashMap::<(u8, u8, u8), (u32, [u32; 3])>::new();
    for p in img.pixels() {
        let [r, g, b] = p.0;
        let entry = buckets.entry((r >> 5, g >> 5, b >> 5)).or_default();
        entry.0 += 1;
        for (sum, c) in entry.1.iter_mut().zip([r, g, b]) {
            *sum += u32::from(c);
        }
    }
    let score = |(n, sum): &(u32, [u32; 3])| {
        let c = sum.map(|s| s as f32 / *n as f32);
        let max = c[0].max(c[1]).max(c[2]);
        let min = c[0].min(c[1]).min(c[2]);
        let saturation = if max > 0.0 { (max - min) / max } else { 0.0 };
        *n as f32 * (0.35 + saturation)
    };
    let best = buckets
        .iter()
        .max_by(|a, b| score(a.1).total_cmp(&score(b.1)).then(a.0.cmp(b.0)))
        .map(|(_, v)| *v)
        .unwrap_or((1, [128; 3]));
    let [r, g, b] = best.1.map(|s| (s / best.0) as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn limit(resource: i32, value: u64) {
    let lim = libc::rlimit {
        rlim_cur: value as libc::rlim_t,
        rlim_max: value as libc::rlim_t,
    };
    // SAFETY: setrlimit only reads the struct passed to it.
    unsafe {
        libc::setrlimit(resource as _, &lim);
    }
}

/// `image-worker <cache dir> <sha256> <max side> <max bytes>`, with the image on stdin.
pub fn worker_main(args: &[String]) -> i32 {
    let [cache, sha, side, bytes] = args else {
        return 2;
    };
    let (Ok(max_side), Ok(max_bytes)) = (side.parse::<u32>(), bytes.parse::<u64>()) else {
        return 2;
    };
    let pixels = u64::from(max_side) * u64::from(max_side);
    limit(
        libc::RLIMIT_AS as _,
        pixels * 16 + 256 * 1_048_576 + max_bytes,
    );
    limit(libc::RLIMIT_CPU as _, TIMEOUT.as_secs());

    let mut data = Vec::new();
    if std::io::stdin()
        .take(max_bytes + 1)
        .read_to_end(&mut data)
        .is_err()
        || data.len() as u64 > max_bytes
    {
        return 2;
    }
    let result: Result<Processed, String> = process(&data, max_side, Path::new(cache), sha);
    match serde_json::to_string(&result) {
        Ok(json) => {
            println!("{json}");
            0
        }
        Err(_) => 2,
    }
}

async fn run_worker(
    state: &AppState,
    bytes: Vec<u8>,
    sha: &str,
    caps: Caps,
) -> Result<Processed, String> {
    let failed =
        || "The image could not be processed within the memory and time limits.".to_string();
    let mut child = Command::new(&state.cfg.image_worker)
        .arg("image-worker")
        .arg(&state.cfg.cache_dir)
        .arg(sha)
        .arg(caps.max_side.to_string())
        .arg(caps.max_bytes.to_string())
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Cannot start the image worker: {e}"))?;
    let mut stdin = child.stdin.take().ok_or_else(failed)?;
    let exchange = async {
        // A worker that gives up early closes the pipe; its exit status tells the story.
        let _ = stdin.write_all(&bytes).await;
        drop(stdin);
        child.wait_with_output().await
    };
    let output = tokio::time::timeout(TIMEOUT, exchange)
        .await
        .map_err(|_| failed())?
        .map_err(|_| failed())?;
    if !output.status.success() {
        return Err(failed());
    }
    serde_json::from_slice::<Result<Processed, String>>(&output.stdout).map_err(|_| failed())?
}

/// Returns the id of the stored image, or the reason it was rejected.
pub async fn ingest(
    state: &AppState,
    bytes: Vec<u8>,
    caps: Caps,
) -> Result<Result<i64, String>, sqlx::Error> {
    if bytes.len() as u64 > caps.max_bytes {
        return Ok(Err(too_large_message(bytes.len() as u64, caps)));
    }
    let sha: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    // Every track of an album usually embeds the same picture: decode it only once.
    let existing: Option<(i64, i32, i32)> =
        sqlx::query_as("SELECT id, width, height FROM images WHERE sha256 = $1")
            .bind(&sha)
            .fetch_optional(&state.db)
            .await?;
    if let Some((id, w, h)) = existing {
        let fits = w.max(h) as u32 <= caps.max_side;
        let cached = SIZES
            .iter()
            .all(|s| file_path(&state.cfg.cache_dir, &sha, *s).exists());
        if fits && cached {
            return Ok(Ok(id));
        }
    }
    let processed = match run_worker(state, bytes, &sha, caps).await {
        Ok(p) => p,
        Err(reason) => return Ok(Err(reason)),
    };
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO images (sha256, width, height, color) VALUES ($1, $2, $3, $4) \
         ON CONFLICT (sha256) DO UPDATE SET color = excluded.color RETURNING id",
    )
    .bind(&sha)
    .bind(processed.width as i32)
    .bind(processed.height as i32)
    .bind(&processed.color)
    .fetch_one(&state.db)
    .await?;
    Ok(Ok(id))
}
