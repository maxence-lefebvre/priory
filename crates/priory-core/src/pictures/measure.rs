//! What a picture or a video measures, read from its own bytes: an image's size in pixels and a
//! video's length. Each reader stops where the bytes stop, and none trusts a length past them.

/// The width and height of a PNG, GIF, JPEG or WebP image.
pub(crate) fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    let found = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(bytes)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        gif(bytes)
    } else if bytes.starts_with(b"\xff\xd8") {
        jpeg(bytes)
    } else if bytes.get(0..4) == Some(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        webp(bytes)
    } else {
        None
    };
    found.filter(|(width, height)| *width > 0 && *height > 0)
}

/// The length of an MP4 or WebM video, in milliseconds.
pub(crate) fn duration_ms(bytes: &[u8]) -> Option<u64> {
    if bytes.get(4..8) == Some(b"ftyp") {
        mp4(bytes)
    } else if bytes.starts_with(b"\x1a\x45\xdf\xa3") {
        webm(bytes)
    } else {
        None
    }
}

fn be(bytes: &[u8], at: usize, len: usize) -> Option<u64> {
    let part = bytes.get(at..at.checked_add(len)?)?;
    Some(
        part.iter()
            .fold(0, |value, byte| value << 8 | u64::from(*byte)),
    )
}

fn le(bytes: &[u8], at: usize, len: usize) -> Option<u64> {
    let part = bytes.get(at..at.checked_add(len)?)?;
    Some(
        part.iter()
            .rev()
            .fold(0, |value, byte| value << 8 | u64::from(*byte)),
    )
}

fn pixels(width: u64, height: u64) -> Option<(u32, u32)> {
    Some((width.try_into().ok()?, height.try_into().ok()?))
}

fn png(bytes: &[u8]) -> Option<(u32, u32)> {
    (bytes.get(12..16)? == b"IHDR").then_some(())?;
    pixels(be(bytes, 16, 4)?, be(bytes, 20, 4)?)
}

fn gif(bytes: &[u8]) -> Option<(u32, u32)> {
    pixels(le(bytes, 6, 2)?, le(bytes, 8, 2)?)
}

/// The size in the first start-of-frame segment, past each segment's stated length.
fn jpeg(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        while *bytes.get(at)? != 0xff {
            at += 1;
        }
        while *bytes.get(at)? == 0xff {
            at += 1;
        }
        let marker = *bytes.get(at)?;
        at += 1;
        match marker {
            0x01 | 0xd0..=0xd8 => {}
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                return pixels(be(bytes, at + 5, 2)?, be(bytes, at + 3, 2)?);
            }
            0xd9 | 0xda => return None,
            _ => at = at.checked_add(be(bytes, at, 2)? as usize)?,
        }
    }
}

fn webp(bytes: &[u8]) -> Option<(u32, u32)> {
    match bytes.get(12..16)? {
        b"VP8 " => pixels(le(bytes, 26, 2)? & 0x3fff, le(bytes, 28, 2)? & 0x3fff),
        b"VP8L" => {
            let bits = le(bytes, 21, 4)?;
            pixels((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)
        }
        b"VP8X" => pixels(le(bytes, 24, 3)? + 1, le(bytes, 27, 3)? + 1),
        _ => None,
    }
}

/// The boxes of `bytes` from `at` to `end`, each as its type, its body's start and its end.
fn boxes(bytes: &[u8], mut at: usize, end: usize) -> impl Iterator<Item = (&[u8], usize, usize)> {
    std::iter::from_fn(move || {
        let size = be(bytes, at, 4)?;
        let kind = bytes.get(at + 4..at + 8)?;
        let (body, size) = match size {
            0 => (at + 8, (end - at) as u64),
            1 => (at + 16, be(bytes, at + 8, 8)?),
            size => (at + 8, size),
        };
        let next = at.checked_add(usize::try_from(size).ok()?)?;
        if next > end || next < body {
            return None;
        }
        let found = (kind, body, next);
        at = next;
        Some(found)
    })
}

/// The movie header's duration over its time scale.
fn mp4(bytes: &[u8]) -> Option<u64> {
    let (_, body, end) = boxes(bytes, 0, bytes.len()).find(|(kind, ..)| *kind == b"moov")?;
    let (_, at, _) = boxes(bytes, body, end).find(|(kind, ..)| *kind == b"mvhd")?;
    let (scale, duration) = match *bytes.get(at)? {
        0 => (be(bytes, at + 12, 4)?, be(bytes, at + 16, 4)?),
        1 => (be(bytes, at + 20, 4)?, be(bytes, at + 24, 8)?),
        _ => return None,
    };
    (scale > 0).then(|| (u128::from(duration) * 1000 / u128::from(scale)) as u64)
}

const SEGMENT: u64 = 0x1853_8067;
const INFO: u64 = 0x1549_a966;
const TIMECODE_SCALE: u64 = 0x2a_d7b1;
const DURATION: u64 = 0x4489;

/// An EBML variable-length number at `at`: its value, marker kept for an id, and its length.
fn vint(bytes: &[u8], at: usize, marker: bool) -> Option<(u64, usize)> {
    let first = *bytes.get(at)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let raw = be(bytes, at, len)?;
    let value = if marker {
        raw
    } else {
        raw & ((1u64 << (7 * len)) - 1)
    };
    Some((value, len))
}

/// The elements from `at` to `end`, each as its id, its body's start and its end. A size of all
/// ones is unknown, and runs to `end`.
fn elements(bytes: &[u8], mut at: usize, end: usize) -> impl Iterator<Item = (u64, usize, usize)> {
    std::iter::from_fn(move || {
        let (id, id_len) = vint(bytes, at, true)?;
        let (size, size_len) = vint(bytes, at + id_len, false)?;
        let body = at + id_len + size_len;
        let unknown = size == (1u64 << (7 * size_len)) - 1;
        let next = if unknown {
            end
        } else {
            body.checked_add(usize::try_from(size).ok()?)?
        };
        if next > end || body > end {
            return None;
        }
        at = next;
        Some((id, body, next))
    })
}

/// The segment info's duration, in ticks of its timecode scale, which is 1 ms by default.
fn webm(bytes: &[u8]) -> Option<u64> {
    let (_, body, end) = elements(bytes, 0, bytes.len()).find(|(id, ..)| *id == SEGMENT)?;
    let (_, body, end) = elements(bytes, body, end).find(|(id, ..)| *id == INFO)?;
    let mut scale = 1_000_000;
    let mut duration = None;
    for (id, at, next) in elements(bytes, body, end) {
        match id {
            TIMECODE_SCALE => scale = be(bytes, at, next - at)?,
            DURATION if next - at == 4 => {
                duration = Some(f64::from(f32::from_bits(be(bytes, at, 4)? as u32)))
            }
            DURATION if next - at == 8 => duration = Some(f64::from_bits(be(bytes, at, 8)?)),
            _ => {}
        }
    }
    let ms = duration? * scale as f64 / 1_000_000.0;
    (0.0..1e15).contains(&ms).then_some(ms.round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn png_of(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes.extend([8, 6, 0, 0, 0]);
        bytes
    }

    fn jpeg_of(width: u16, height: u16) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, b'J', b'F'];
        bytes.extend([0xff, 0xc0, 0, 11, 8]);
        bytes.extend(height.to_be_bytes());
        bytes.extend(width.to_be_bytes());
        bytes.extend([3, 1, 0x22, 0]);
        bytes
    }

    fn mp4_of(version: u8, scale: u32, duration: u64) -> Vec<u8> {
        let mut mvhd = vec![version, 0, 0, 0];
        if version == 1 {
            mvhd.extend([0; 16]);
            mvhd.extend(scale.to_be_bytes());
            mvhd.extend(duration.to_be_bytes());
        } else {
            mvhd.extend([0; 8]);
            mvhd.extend(scale.to_be_bytes());
            mvhd.extend((duration as u32).to_be_bytes());
        }
        let boxed = |kind: &[u8], body: &[u8]| {
            let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            out.extend(kind);
            out.extend(body);
            out
        };
        let mut bytes = boxed(b"ftyp", b"isom\0\0\0\0");
        bytes.extend(boxed(b"mdat", &[0; 32]));
        bytes.extend(boxed(b"moov", &boxed(b"mvhd", &mvhd)));
        bytes
    }

    fn webm_of(scale: Option<u32>, duration: f64, unknown_segment: bool) -> Vec<u8> {
        let element = |id: &[u8], body: &[u8]| {
            let mut out = id.to_vec();
            out.extend((0x0100_0000_0000_0000u64 | body.len() as u64).to_be_bytes());
            out.extend(body);
            out
        };
        let mut info = Vec::new();
        if let Some(scale) = scale {
            info.extend(element(&[0x2a, 0xd7, 0xb1], &scale.to_be_bytes()));
        }
        info.extend(element(&[0x44, 0x89], &duration.to_bits().to_be_bytes()));
        let mut bytes = element(&[0x1a, 0x45, 0xdf, 0xa3], &element(&[0x42, 0x82], b"webm"));
        let segment = element(&[0x15, 0x49, 0xa9, 0x66], &info);
        if unknown_segment {
            bytes.extend([
                0x18, 0x53, 0x80, 0x67, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
            ]);
            bytes.extend(segment);
        } else {
            bytes.extend(element(&[0x18, 0x53, 0x80, 0x67], &segment));
        }
        bytes
    }

    #[test]
    fn each_image_type_gives_its_size() {
        assert_eq!(size(&png_of(640, 400)), Some((640, 400)));
        assert_eq!(size(&jpeg_of(1280, 720)), Some((1280, 720)));
        assert_eq!(size(b"GIF89a\x20\x03\x58\x02\0\0"), Some((800, 600)));
        let mut lossless = b"RIFF\0\0\0\0WEBPVP8L\0\0\0\0\x2f".to_vec();
        lossless.extend(((639u32) | (399 << 14)).to_le_bytes());
        assert_eq!(size(&lossless), Some((640, 400)));
        let mut extended = b"RIFF\0\0\0\0WEBPVP8X\0\0\0\0\0\0\0\0".to_vec();
        extended.extend([0x7f, 0x02, 0, 0x8f, 0x01, 0]);
        assert_eq!(size(&extended), Some((640, 400)));
        let mut lossy = b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0\0\0\0\x9d\x01\x2a".to_vec();
        lossy.extend([0x80, 0x02, 0x90, 0x01]);
        assert_eq!(size(&lossy), Some((640, 400)));
    }

    #[test]
    fn a_cut_or_empty_image_gives_no_size() {
        assert_eq!(size(&png_of(640, 400)[..20]), None);
        assert_eq!(size(&png_of(0, 400)), None);
        assert_eq!(size(&jpeg_of(1280, 720)[..12]), None);
        assert_eq!(size(b"\xff\xd8\xff\xd9"), None);
    }

    #[test]
    fn each_video_type_gives_its_length() {
        assert_eq!(duration_ms(&mp4_of(0, 600, 121_200)), Some(202_000));
        assert_eq!(duration_ms(&mp4_of(1, 1000, 126_333)), Some(126_333));
        assert_eq!(duration_ms(&mp4_of(0, 0, 10)), None);
        assert_eq!(duration_ms(&webm_of(None, 202_000.0, false)), Some(202_000));
        assert_eq!(
            duration_ms(&webm_of(Some(1_000), 5_000_000.0, true)),
            Some(5_000)
        );
        assert_eq!(duration_ms(&webm_of(None, f64::NAN, false)), None);
    }

    proptest! {
        #[test]
        fn any_bytes_give_a_size_or_none_without_a_panic(head in prop::sample::select(vec![
            b"\x89PNG\r\n\x1a\n".to_vec(), b"GIF89a".to_vec(), b"\xff\xd8".to_vec(),
            b"RIFF\0\0\0\0WEBPVP8 ".to_vec(), b"RIFF\0\0\0\0WEBPVP8L".to_vec(),
            b"RIFF\0\0\0\0WEBPVP8X".to_vec(), Vec::new(),
        ]), tail in prop::collection::vec(any::<u8>(), 0..256)) {
            let mut bytes = head;
            bytes.extend(tail);
            let _ = size(&bytes);
        }

        #[test]
        fn any_bytes_give_a_length_or_none_without_a_panic(head in prop::sample::select(vec![
            b"\0\0\0\x10ftypisom\0\0\0\0".to_vec(), b"\x1a\x45\xdf\xa3".to_vec(), Vec::new(),
        ]), tail in prop::collection::vec(any::<u8>(), 0..512)) {
            let mut bytes = head;
            bytes.extend(tail);
            let _ = duration_ms(&bytes);
        }

        #[test]
        fn a_mutated_video_gives_a_length_or_none_without_a_panic(
            at in 0usize..200, byte in any::<u8>(), webm in any::<bool>(),
        ) {
            let mut bytes = if webm { webm_of(Some(1_000_000), 3_000.0, at % 2 == 0) } else { mp4_of(1, 600, 1_800) };
            let at = at % bytes.len();
            bytes[at] = byte;
            let _ = duration_ms(&bytes);
            let _ = size(&bytes);
        }
    }
}
