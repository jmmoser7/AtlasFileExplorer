use super::*;
use image::codecs::jpeg::JpegEncoder;

fn jpeg(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let image = image::RgbImage::from_pixel(w, h, image::Rgb(rgb));
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, 95)
        .encode_image(&image)
        .unwrap();
    bytes
}

fn thumbnail_resource(w: u32, h: u32, bytes: &[u8]) -> Vec<u8> {
    let stride = (w * 24).div_ceil(32) * 4;
    let mut resource = [1, w, h, stride, stride * h, bytes.len() as u32]
        .into_iter()
        .flat_map(u32::to_be_bytes)
        .collect::<Vec<_>>();
    resource.extend_from_slice(&[0, 24, 0, 1]);
    resource.extend_from_slice(bytes);
    resource
}

fn block(id: u16, name: &[u8], data: &[u8]) -> Vec<u8> {
    let mut bytes = b"8BIM".to_vec();
    bytes.extend_from_slice(&id.to_be_bytes());
    bytes.push(name.len() as u8);
    bytes.extend_from_slice(name);
    if name.len().is_multiple_of(2) {
        bytes.push(0);
    }
    bytes.extend_from_slice(&(data.len() as u32).to_be_bytes());
    bytes.extend_from_slice(data);
    if !data.len().is_multiple_of(2) {
        bytes.push(0);
    }
    bytes
}

fn psd(version: u16, resources: &[u8]) -> Vec<u8> {
    let mut bytes = b"8BPS".to_vec();
    bytes.extend_from_slice(&version.to_be_bytes());
    bytes.extend_from_slice(&[0; 6]);
    bytes.extend_from_slice(&3u16.to_be_bytes());
    bytes.extend_from_slice(&120u32.to_be_bytes());
    bytes.extend_from_slice(&240u32.to_be_bytes());
    bytes.extend_from_slice(&8u16.to_be_bytes());
    bytes.extend_from_slice(&3u16.to_be_bytes());
    bytes.extend_from_slice(&0u32.to_be_bytes());
    bytes.extend_from_slice(&(resources.len() as u32).to_be_bytes());
    bytes.extend_from_slice(resources);
    bytes
}

fn read_psd(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    photoshop(&mut Cursor::new(bytes), bytes.len() as u64, 192)
}

#[test]
fn psd_and_psb_extract_real_saved_jpeg_pixels_without_layer_data() {
    let photo = jpeg(64, 32, [190, 35, 10]);
    let resource = thumbnail_resource(64, 32, &photo);
    for version in [1, 2] {
        for name in [b"".as_slice(), b"rgb".as_slice(), b"ab".as_slice()] {
            let (w, h, pixels) = read_psd(&psd(version, &block(1036, name, &resource))).unwrap();
            assert_eq!((w, h), (64, 32));
            assert_eq!(pixels.len(), 64 * 32 * 4);
            assert!(
                pixels[0] > pixels[2] + 100,
                "saved preview retains its red pixels"
            );
        }
    }
}

#[test]
fn wrong_resources_and_missing_or_truncated_documents_do_not_guess_at_jpeg_markers() {
    let resource = thumbnail_resource(32, 16, &jpeg(32, 16, [30, 160, 20]));
    assert!(read_psd(&psd(1, &[])).is_none());
    assert!(read_psd(&psd(1, &block(1000, b"", &resource))).is_none());
    assert!(read_psd(&psd(3, &block(1036, b"", &resource))).is_none());
    let good = psd(1, &block(1036, b"", &resource));
    for end in 0..good.len() {
        assert!(read_psd(&good[..end]).is_none(), "truncation at {end}");
    }
    let mut bad_signature = good.clone();
    bad_signature[0] = b'X';
    assert!(read_psd(&bad_signature).is_none());
    let mut bad_length = good.clone();
    bad_length[30..34].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(read_psd(&bad_length).is_none());
    let mut bad_resource = good;
    bad_resource[42..46].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(read_psd(&bad_resource).is_none());
}

#[test]
fn legacy_bgr_is_corrected_and_the_modern_resource_wins() {
    let resource = thumbnail_resource(32, 16, &jpeg(32, 16, [190, 35, 10]));
    let legacy = block(1033, b"", &resource);
    let (_, _, pixels) = read_psd(&psd(1, &legacy)).unwrap();
    assert!(pixels[2] > pixels[0] + 100);
    let mut both = legacy;
    both.extend(block(1036, b"", &resource));
    let (_, _, pixels) = read_psd(&psd(1, &both)).unwrap();
    assert!(pixels[0] > pixels[2] + 100);
}

#[test]
fn raw_preview_honors_padded_rows_bgr_and_declared_bounds() {
    let mut resource = [0u32, 2, 1, 8, 8, 8]
        .into_iter()
        .flat_map(u32::to_be_bytes)
        .collect::<Vec<_>>();
    resource.extend_from_slice(&[0, 24, 0, 1]);
    resource.extend_from_slice(&[20, 10, 200, 40, 30, 180, 0, 0]);
    let (width, height, pixels) = read_psd(&psd(1, &block(1033, b"", &resource))).unwrap();
    assert_eq!(
        (width, height),
        (2, 1),
        "raw saved thumbnails never upscale"
    );
    assert_eq!(pixels.len(), 8);
    assert_eq!(&pixels[..8], &[200, 10, 20, 255, 180, 30, 40, 255]);
    let (width, height, pixels) = resource_thumbnail(&resource, 1, true).unwrap();
    assert_eq!(
        (width, height),
        (1, 1),
        "larger raw previews still downscale"
    );
    assert_eq!(pixels.len(), 4);
    assert!(resource_thumbnail(&resource, 0, true).is_none());
    resource[12..16].copy_from_slice(&1u32.to_be_bytes());
    assert!(read_psd(&psd(1, &block(1036, b"", &resource))).is_none());
}

#[test]
fn jpeg_limits_are_checked_before_pixel_decode() {
    let mut bytes = jpeg(16, 8, [40, 80, 120]);
    let sof = bytes
        .windows(2)
        .position(|p| p == [0xff, 0xc0])
        .expect("baseline JPEG SOF");
    bytes[sof + 5..sof + 7].copy_from_slice(&5000u16.to_be_bytes());
    bytes[sof + 7..sof + 9].copy_from_slice(&5000u16.to_be_bytes());
    assert!(decode_jpeg(&bytes, 192, None).is_none());
    assert!(decode_jpeg(&vec![0; MAX_EMBEDDED_BYTES + 1], 192, None).is_none());
    assert!(decode_jpeg(&jpeg(16, 8, [40, 80, 120]), 192, Some((32, 16))).is_none());
    assert!(decode_jpeg(b"not a JPEG", 192, None).is_none());
    assert!(decode_jpeg(&jpeg(16, 8, [40, 80, 120]), 0, None).is_none());
}

fn xmp(image: &[u8], attribute: bool, namespace: &str) -> Vec<u8> {
    let value = STANDARD.encode(image);
    let value = value
        .as_bytes()
        .chunks(60)
        .map(|c| std::str::from_utf8(c).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    let image = if attribute {
        format!("<rdf:li pic:image=\"{value}\"/>")
    } else {
        format!("<rdf:li><pic:format>JPEG</pic:format><pic:image>{value}</pic:image></rdf:li>")
    };
    format!("<meta:xmpmeta xmlns:meta=\"adobe:ns:meta/\" xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" xmlns:pic=\"{namespace}\"><rdf:RDF>{image}</rdf:RDF></meta:xmpmeta>").into_bytes()
}

#[test]
fn xmp_uses_namespace_uris_and_accepts_element_and_attribute_values() {
    for attribute in [false, true] {
        let bytes = xmp(&jpeg(36, 18, [20, 130, 50]), attribute, IMAGE_NS);
        let (w, h, pixels) = xmp_thumbnail(&bytes, 192).unwrap();
        assert_eq!((w, h), (36, 18));
        assert!(pixels[1] > pixels[0] + 60);
    }
}

#[test]
fn xmp_rejects_wrong_namespace_invalid_base64_dtd_and_incomplete_packets() {
    let photo = jpeg(36, 18, [20, 130, 50]);
    assert!(xmp_thumbnail(&xmp(&photo, false, "https://unrelated.invalid/"), 192).is_none());
    assert!(xmp_thumbnail(&xmp(b"not an encoded image", false, IMAGE_NS), 192).is_none());
    let mut bad = xmp(&photo, false, IMAGE_NS);
    let start = find(&bad, b"<pic:image>").unwrap() + b"<pic:image>".len();
    bad[start] = b'!';
    assert!(xmp_thumbnail(&bad, 192).is_none());
    let good = xmp(&photo, false, IMAGE_NS);
    assert!(xmp_thumbnail(&good[..good.len() - 1], 192).is_none());
    let packet = b"<meta:xmpmeta xmlns:meta='adobe:ns:meta/'><!DOCTYPE blocked></meta:xmpmeta>";
    assert!(xmp_thumbnail(packet, 192).is_none());
}

struct SparseFile {
    position: u64,
    len: u64,
    packet_at: u64,
    packet: Vec<u8>,
    read_bytes: u64,
}

impl Read for SparseFile {
    fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
        let n = (self.len.saturating_sub(self.position)).min(output.len() as u64) as usize;
        output[..n].fill(0);
        let start = self.position.max(self.packet_at);
        let end = (self.position + n as u64).min(self.packet_at + self.packet.len() as u64);
        if start < end {
            output[(start - self.position) as usize..(end - self.position) as usize]
                .copy_from_slice(
                    &self.packet
                        [(start - self.packet_at) as usize..(end - self.packet_at) as usize],
                );
        }
        self.position += n as u64;
        self.read_bytes += n as u64;
        Ok(n)
    }
}

impl Seek for SparseFile {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        let value = match position {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(n) => self.len as i128 + n as i128,
            SeekFrom::Current(n) => self.position as i128 + n as i128,
        };
        self.position = u64::try_from(value).map_err(|_| std::io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}

#[test]
fn xmp_tail_window_is_read_without_scanning_the_middle_of_large_documents() {
    let len = 200 * 1024 * 1024;
    let mut source = SparseFile {
        position: 0,
        len,
        packet_at: len - 4096,
        packet: xmp(&jpeg(24, 12, [60, 90, 30]), false, IMAGE_NS),
        read_bytes: 0,
    };
    assert_eq!(xmp_file(&mut source, len, 192).unwrap().0, 24);
    assert_eq!(source.read_bytes, XMP_HEAD + XMP_TAIL);
    source.packet_at = XMP_HEAD + 1024;
    source.position = 0;
    source.read_bytes = 0;
    assert!(xmp_file(&mut source, len, 192).is_none());
    assert_eq!(source.read_bytes, XMP_HEAD + XMP_TAIL);
}

#[test]
fn unsupported_extensions_are_not_claimed_as_adobe_previews() {
    for extension in ["psd", "psb", "ai", "indd"] {
        assert!(handles(extension));
    }
    for extension in ["jpg", "png", "pdf", "eps", "idml"] {
        assert!(!handles(extension));
    }
}
