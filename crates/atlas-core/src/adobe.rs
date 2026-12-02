//! Saved Adobe previews, never an Adobe process or a layered-document renderer.
//!
//! Worker-only. PSD/PSB use length-delimited image resources, PDF-compatible AI
//! uses the existing pdfium owner, and AI/INDD can supply an XMP JPEG thumbnail.
//! A file saved without any such preview returns None for the shell fallback.
//! Sources: Adobe Photoshop File Formats Specification, Thumbnail resource;
//! developer.adobe.com/xmp/docs/xmp-namespaces/xmp-data-types/thumbnails/.

use base64::{engine::general_purpose::STANDARD, Engine};
use image::{ImageDecoder, ImageReader};
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

const MAX_EMBEDDED_BYTES: usize = 8 * 1024 * 1024;
const MAX_PREVIEW_SIDE: u32 = 4096;
const MAX_PREVIEW_PIXELS: u64 = 16_777_216;
const MAX_DECODE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_RESOURCES: usize = 4096;
const XMP_HEAD: u64 = 8 * 1024 * 1024;
const XMP_TAIL: u64 = 4 * 1024 * 1024;
const MAX_XMP_PACKET: usize = 2 * 1024 * 1024;
const IMAGE_NS: &str = "http://ns.adobe.com/xap/1.0/g/img/";

pub fn handles(ext: &str) -> bool {
    ["psd", "psb", "ai", "indd"]
        .iter()
        .any(|kind| ext.eq_ignore_ascii_case(kind))
}

/// Reads only local saved previews; callers must execute this on a worker.
pub fn thumbnail(path: &Path, target: u32) -> Option<(u32, u32, Vec<u8>)> {
    if target == 0 || crate::cloud::is_dehydrated(path) {
        return None;
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !handles(&ext) {
        return None;
    }
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let target = target.min(1024);
    match ext.as_str() {
        "psd" | "psb" => photoshop(&mut file, len, target),
        "ai" => {
            let mut header = [0; 1024];
            let n = file.read(&mut header).ok()?;
            if find(&header[..n], b"%PDF-").is_some() {
                if let Some(image) = crate::pdf::thumbnail_page(path, 0, target as i32) {
                    return Some(image);
                }
            }
            xmp_file(&mut file, len, target)
        }
        "indd" => xmp_file(&mut file, len, target),
        _ => None,
    }
}

fn u32be<R: Read>(reader: &mut R) -> Option<u32> {
    let mut bytes = [0; 4];
    reader.read_exact(&mut bytes).ok()?;
    Some(u32::from_be_bytes(bytes))
}

fn photoshop<R: Read + Seek>(reader: &mut R, len: u64, target: u32) -> Option<(u32, u32, Vec<u8>)> {
    let mut header = [0; 26];
    reader.read_exact(&mut header).ok()?;
    if &header[..4] != b"8BPS"
        || !matches!(u16::from_be_bytes([header[4], header[5]]), 1 | 2)
        || header[6..12].iter().any(|v| *v != 0)
    {
        return None;
    }
    let resource_length_at = 30u64.checked_add(u32be(reader)? as u64)?;
    if resource_length_at.checked_add(4)? > len {
        return None;
    }
    reader.seek(SeekFrom::Start(resource_length_at)).ok()?;
    let resources_end = resource_length_at
        .checked_add(4)?
        .checked_add(u32be(reader)? as u64)?;
    if resources_end > len {
        return None;
    }
    let mut legacy = None;
    for _ in 0..MAX_RESOURCES {
        let start = reader.stream_position().ok()?;
        if start == resources_end {
            return legacy;
        }
        if start.checked_add(7)? > resources_end {
            return None;
        }
        let mut block = [0; 7];
        reader.read_exact(&mut block).ok()?;
        if &block[..4] != b"8BIM" {
            return None;
        }
        let id = u16::from_be_bytes([block[4], block[5]]);
        let name_length = block[6] as u64;
        let name_end = start.checked_add(6)?.checked_add((name_length + 2) & !1)?;
        if name_end.checked_add(4)? > resources_end {
            return None;
        }
        reader.seek(SeekFrom::Start(name_end)).ok()?;
        let size = u32be(reader)? as u64;
        let data_start = name_end.checked_add(4)?;
        let next = data_start.checked_add(size)?.checked_add(size & 1)?;
        if next > resources_end {
            return None;
        }
        if matches!(id, 1033 | 1036) && (28..=MAX_EMBEDDED_BYTES as u64).contains(&size) {
            let mut data = vec![0; size as usize];
            reader.read_exact(&mut data).ok()?;
            if let Some(image) = resource_thumbnail(&data, target, id == 1033) {
                if id == 1036 {
                    return Some(image);
                }
                legacy = Some(image);
            }
        }
        reader.seek(SeekFrom::Start(next)).ok()?;
    }
    legacy
}

fn bounded_dimensions(width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && width <= MAX_PREVIEW_SIDE
        && height <= MAX_PREVIEW_SIDE
        && u64::from(width) * u64::from(height) <= MAX_PREVIEW_PIXELS
}

fn resource_thumbnail(data: &[u8], target: u32, bgr: bool) -> Option<(u32, u32, Vec<u8>)> {
    if target == 0 {
        return None;
    }
    let at = |i| Some(u32::from_be_bytes(data.get(i..i + 4)?.try_into().ok()?));
    let (format, width, height, stride, total, compressed) =
        (at(0)?, at(4)?, at(8)?, at(12)?, at(16)?, at(20)?);
    if !bounded_dimensions(width, height) || data.get(24..28)? != [0, 24, 0, 1] {
        return None;
    }
    let body = data.get(28..)?;
    let mut result = match format {
        1 => {
            let bytes = body.get(..compressed as usize)?;
            decode_jpeg(bytes, target, Some((width, height)))?
        }
        0 => {
            let needed = u64::from(stride).checked_mul(u64::from(height))?;
            if stride < width.checked_mul(3)?
                || needed != u64::from(total)
                || needed > body.len() as u64
            {
                return None;
            }
            let image = image::RgbaImage::from_fn(width, height, |x, y| {
                let offset = y as usize * stride as usize + x as usize * 3;
                image::Rgba([body[offset], body[offset + 1], body[offset + 2], 255])
            });
            let image = image::DynamicImage::ImageRgba8(image);
            let image = if width > target || height > target {
                image.thumbnail(target, target)
            } else {
                image
            };
            let image = image.into_rgba8();
            (image.width(), image.height(), image.into_raw())
        }
        _ => return None,
    };
    if bgr {
        for pixel in result.2.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
    }
    Some(result)
}

fn decode_jpeg(
    bytes: &[u8],
    target: u32,
    expected: Option<(u32, u32)>,
) -> Option<(u32, u32, Vec<u8>)> {
    if target == 0 || bytes.is_empty() || bytes.len() > MAX_EMBEDDED_BYTES {
        return None;
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_PREVIEW_SIDE);
    limits.max_image_height = Some(MAX_PREVIEW_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    let decoder = reader.into_decoder().ok()?;
    let dimensions = decoder.dimensions();
    if !bounded_dimensions(dimensions.0, dimensions.1)
        || decoder.total_bytes() > MAX_DECODE_BYTES
        || expected.is_some_and(|value| value != dimensions)
    {
        return None;
    }
    drop(decoder);
    // Reuse the established JPEG DCT/orientation decoder after validating its
    // source bounds. No second JPEG pixel or EXIF implementation lives here.
    crate::rasterthumb::scaled_jpeg(bytes, target)
}

fn xmp_file<R: Read + Seek>(reader: &mut R, len: u64, target: u32) -> Option<(u32, u32, Vec<u8>)> {
    reader.seek(SeekFrom::Start(0)).ok()?;
    let mut head = Vec::new();
    (&mut *reader).take(XMP_HEAD).read_to_end(&mut head).ok()?;
    if let Some(image) = xmp_thumbnail(&head, target) {
        return Some(image);
    }
    if len <= XMP_HEAD {
        return None;
    }
    let start = XMP_HEAD.max(len.saturating_sub(XMP_TAIL));
    reader.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::new();
    (&mut *reader).take(XMP_TAIL).read_to_end(&mut tail).ok()?;
    xmp_thumbnail(&tail, target)
}

fn find(data: &[u8], needle: &[u8]) -> Option<usize> {
    data.windows(needle.len()).position(|value| value == needle)
}

fn xmp_thumbnail(data: &[u8], target: u32) -> Option<(u32, u32, Vec<u8>)> {
    let positions = data
        .windows(7)
        .enumerate()
        .filter(|(_, value)| *value == b"xmpmeta")
        .take(32);
    for (at, _) in positions {
        let Some(start) = data[at.saturating_sub(64)..at]
            .iter()
            .rposition(|b| *b == b'<')
            .map(|n| at.saturating_sub(64) + n)
        else {
            continue;
        };
        let name = &data[start + 1..at + 7];
        if name
            .iter()
            .any(|b| !b.is_ascii_alphanumeric() && !b"_:.-".contains(b))
        {
            continue;
        }
        let mut close = b"</".to_vec();
        close.extend_from_slice(name);
        close.push(b'>');
        let end_limit = data.len().min(start.saturating_add(MAX_XMP_PACKET));
        let Some(end) = find(&data[at + 7..end_limit], &close).map(|n| at + 7 + n + close.len())
        else {
            continue;
        };
        let Ok(xml) = std::str::from_utf8(&data[start..end]) else {
            continue;
        };
        let options = roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 20_000,
            ..Default::default()
        };
        let Ok(doc) = roxmltree::Document::parse_with_options(xml, options) else {
            continue;
        };
        for node in doc.descendants().filter(|n| n.is_element()).take(20_000) {
            let value = if node.tag_name().namespace() == Some(IMAGE_NS)
                && node.tag_name().name() == "image"
            {
                node.text()
            } else {
                node.attribute((IMAGE_NS, "image"))
            };
            let Some(value) = value else { continue };
            if value.len() > MAX_XMP_PACKET {
                continue;
            }
            let encoded = value
                .bytes()
                .filter(|b| !b.is_ascii_whitespace())
                .collect::<Vec<_>>();
            let Ok(bytes) = STANDARD.decode(encoded) else {
                continue;
            };
            if let Some(image) = decode_jpeg(&bytes, target, None) {
                return Some(image);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests;
