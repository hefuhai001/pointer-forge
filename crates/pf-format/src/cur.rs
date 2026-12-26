use crate::error::FormatError;
use pf_core::RgbaImage;

const MAX_CUR_IMAGES: usize = 64;
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurImage {
    pub width: u16,
    pub height: u16,
    pub hotspot: (u16, u16),
    pub image: RgbaImage,
}

impl CurImage {
    pub fn new(image: RgbaImage, hotspot: (u16, u16)) -> Result<Self, FormatError> {
        let width = u16::try_from(image.width)
            .map_err(|_| FormatError::InvalidCur("image width exceeds u16".into()))?;
        let height = u16::try_from(image.height)
            .map_err(|_| FormatError::InvalidCur("image height exceeds u16".into()))?;
        if hotspot.0 >= width || hotspot.1 >= height {
            return Err(FormatError::InvalidCur(format!(
                "hotspot ({}, {}) is outside {}x{}",
                hotspot.0, hotspot.1, width, height
            )));
        }
        Ok(Self {
            width,
            height,
            hotspot,
            image,
        })
    }
}

pub fn parse_cur(bytes: &[u8]) -> Result<Vec<CurImage>, FormatError> {
    if bytes.len() < 6 {
        return Err(FormatError::InvalidCur(
            "file is shorter than ICONDIR".into(),
        ));
    }
    let reserved = read_u16(bytes, 0)?;
    let kind = read_u16(bytes, 2)?;
    let count = read_u16(bytes, 4)? as usize;
    if reserved != 0 {
        return Err(FormatError::InvalidCur(
            "ICONDIR reserved field is not zero".into(),
        ));
    }
    if kind != 1 && kind != 2 {
        return Err(FormatError::InvalidCur(format!(
            "unsupported ICONDIR type {kind} (expected 1=ICO or 2=CUR)"
        )));
    }
    if count == 0 {
        return Err(FormatError::InvalidCur("file contains no images".into()));
    }
    if count > MAX_CUR_IMAGES {
        return Err(FormatError::LimitExceeded(format!(
            "CUR contains {count} images, limit is {MAX_CUR_IMAGES}"
        )));
    }
    let directory_end = 6usize
        .checked_add(
            count
                .checked_mul(16)
                .ok_or_else(|| FormatError::InvalidCur("ICONDIR entry count overflow".into()))?,
        )
        .ok_or_else(|| FormatError::InvalidCur("ICONDIR size overflow".into()))?;
    if bytes.len() < directory_end {
        return Err(FormatError::InvalidCur("truncated ICONDIR entries".into()));
    }

    let mut images = Vec::with_capacity(count);
    for index in 0..count {
        let entry = 6 + index * 16;
        let raw_width = bytes[entry];
        let raw_height = bytes[entry + 1];
        let entry_width = if raw_width == 0 {
            256u32
        } else {
            raw_width as u32
        };
        let entry_height = if raw_height == 0 {
            256u32
        } else {
            raw_height as u32
        };
        let hotspot = if kind == 2 {
            (read_u16(bytes, entry + 4)?, read_u16(bytes, entry + 6)?)
        } else {
            (0, 0)
        };
        let size = read_u32(bytes, entry + 8)? as usize;
        let offset = read_u32(bytes, entry + 12)? as usize;
        if size == 0 {
            return Err(FormatError::InvalidCur(format!(
                "image {index} has zero length"
            )));
        }
        let end = offset
            .checked_add(size)
            .ok_or_else(|| FormatError::InvalidCur("image offset overflow".into()))?;
        if end > bytes.len() {
            return Err(FormatError::InvalidCur(format!(
                "image {index} extends past end of file"
            )));
        }
        let data = &bytes[offset..end];
        let image = decode_image(data, entry_width, entry_height)?;
        let width = u16::try_from(image.width)
            .map_err(|_| FormatError::InvalidCur("decoded width exceeds u16".into()))?;
        let height = u16::try_from(image.height)
            .map_err(|_| FormatError::InvalidCur("decoded height exceeds u16".into()))?;
        let hotspot = (
            hotspot.0.min(width.saturating_sub(1)),
            hotspot.1.min(height.saturating_sub(1)),
        );
        images.push(CurImage {
            width,
            height,
            hotspot,
            image,
        });
    }
    Ok(images)
}

fn decode_image(
    data: &[u8],
    entry_width: u32,
    entry_height: u32,
) -> Result<RgbaImage, FormatError> {
    if data.starts_with(&PNG_SIGNATURE) {
        let decoded = image::load_from_memory_with_format(data, image::ImageFormat::Png)?;
        let rgba = decoded.to_rgba8();
        let (width, height) = rgba.dimensions();
        if width == 0 || height == 0 {
            return Err(FormatError::InvalidCur(
                "PNG cursor has zero dimensions".into(),
            ));
        }
        return Ok(RgbaImage::new(width, height, rgba.into_raw())?);
    }
    decode_dib(data, entry_width, entry_height)
}

fn decode_dib(data: &[u8], entry_width: u32, entry_height: u32) -> Result<RgbaImage, FormatError> {
    if data.len() < 40 {
        return Err(FormatError::InvalidCur("DIB header is truncated".into()));
    }
    let header_size = read_u32(data, 0)? as usize;
    if header_size < 40 || header_size > data.len() {
        return Err(FormatError::InvalidCur(format!(
            "invalid DIB header size {header_size}"
        )));
    }
    let bi_width = read_i32(data, 4)?;
    let bi_height = read_i32(data, 8)?;
    let bit_count = read_u16(data, 14)?;
    let compression = read_u32(data, 16)?;
    let clr_used = read_u32(data, 32)? as usize;
    if compression != 0 {
        return Err(FormatError::InvalidCur(format!(
            "unsupported DIB compression {compression} (only BI_RGB is supported)"
        )));
    }
    let width = bi_width.unsigned_abs() as usize;
    let total_height = bi_height.unsigned_abs() as usize;
    if width == 0 || total_height == 0 || total_height % 2 != 0 {
        return Err(FormatError::InvalidCur(format!(
            "invalid DIB dimensions {bi_width}x{bi_height}"
        )));
    }
    let height = total_height / 2;
    if width > 512 || height > 512 {
        return Err(FormatError::LimitExceeded(format!(
            "DIB dimensions {width}x{height} exceed 512px"
        )));
    }
    if entry_width != 0
        && entry_height != 0
        && (entry_width as usize != width || entry_height as usize != height)
    {
        // The DIB header is authoritative; entry dimensions are only a hint.
    }
    let top_down = bi_height < 0;
    let palette_entries = match bit_count {
        1 | 4 | 8 => {
            if clr_used != 0 {
                clr_used
            } else {
                1usize << bit_count
            }
        }
        24 | 32 => 0,
        other => {
            return Err(FormatError::InvalidCur(format!(
                "unsupported DIB bit depth {other}"
            )));
        }
    };
    if palette_entries > 256 {
        return Err(FormatError::InvalidCur(
            "palette has more than 256 entries".into(),
        ));
    }
    let palette_offset = header_size;
    let palette_bytes = palette_entries
        .checked_mul(4)
        .ok_or_else(|| FormatError::InvalidCur("palette size overflow".into()))?;
    let xor_offset = palette_offset
        .checked_add(palette_bytes)
        .ok_or_else(|| FormatError::InvalidCur("DIB offset overflow".into()))?;
    let row_stride = ((width * bit_count as usize + 31) / 32) * 4;
    let xor_size = row_stride
        .checked_mul(height)
        .ok_or_else(|| FormatError::InvalidCur("DIB XOR size overflow".into()))?;
    let and_offset = xor_offset
        .checked_add(xor_size)
        .ok_or_else(|| FormatError::InvalidCur("DIB AND offset overflow".into()))?;
    let and_stride = ((width + 31) / 32) * 4;
    let and_size = and_stride
        .checked_mul(height)
        .ok_or_else(|| FormatError::InvalidCur("DIB AND size overflow".into()))?;
    let end = and_offset
        .checked_add(and_size)
        .ok_or_else(|| FormatError::InvalidCur("DIB end offset overflow".into()))?;
    if end > data.len() {
        return Err(FormatError::InvalidCur(format!(
            "DIB pixel data is truncated (need {end} bytes, have {})",
            data.len()
        )));
    }

    let mut palette = Vec::with_capacity(palette_entries);
    for index in 0..palette_entries {
        let offset = palette_offset + index * 4;
        palette.push([data[offset + 2], data[offset + 1], data[offset], 255]);
    }

    let xor_data = &data[xor_offset..xor_offset + xor_size];
    let and_data = &data[and_offset..and_offset + and_size];
    let has_alpha = bit_count == 32 && xor_data.chunks_exact(4).any(|pixel| pixel[3] != 0);

    let mut pixels = vec![0u8; width * height * 4];
    for y in 0..height {
        let source_row = if top_down { y } else { height - 1 - y };
        let xor_row = &xor_data[source_row * row_stride..(source_row + 1) * row_stride];
        let and_row = &and_data[source_row * and_stride..(source_row + 1) * and_stride];
        for x in 0..width {
            let transparent = (and_row[x / 8] >> (7 - (x % 8))) & 1 != 0;
            let (r, g, b, mut a) = match bit_count {
                32 => {
                    let offset = x * 4;
                    (
                        xor_row[offset + 2],
                        xor_row[offset + 1],
                        xor_row[offset],
                        xor_row[offset + 3],
                    )
                }
                24 => {
                    let offset = x * 3;
                    (
                        xor_row[offset + 2],
                        xor_row[offset + 1],
                        xor_row[offset],
                        255,
                    )
                }
                8 => {
                    let color = palette
                        .get(xor_row[x] as usize)
                        .copied()
                        .unwrap_or([0, 0, 0, 255]);
                    (color[0], color[1], color[2], 255)
                }
                4 => {
                    let byte = xor_row[x / 2];
                    let index = if x % 2 == 0 { byte >> 4 } else { byte & 0x0f } as usize;
                    let color = palette.get(index).copied().unwrap_or([0, 0, 0, 255]);
                    (color[0], color[1], color[2], 255)
                }
                1 => {
                    let byte = xor_row[x / 8];
                    let index = ((byte >> (7 - (x % 8))) & 1) as usize;
                    let color = palette.get(index).copied().unwrap_or([0, 0, 0, 255]);
                    (color[0], color[1], color[2], 255)
                }
                _ => unreachable!("bit depth validated above"),
            };
            if bit_count == 32 {
                if !has_alpha {
                    a = if transparent { 0 } else { 255 };
                }
            } else if transparent {
                a = 0;
            }
            let target = (y * width + x) * 4;
            pixels[target] = r;
            pixels[target + 1] = g;
            pixels[target + 2] = b;
            pixels[target + 3] = a;
        }
    }
    Ok(RgbaImage::new(width as u32, height as u32, pixels)?)
}

pub fn write_cur(images: &[CurImage]) -> Result<Vec<u8>, FormatError> {
    if images.is_empty() {
        return Err(FormatError::InvalidCur(
            "cannot write an empty CUR file".into(),
        ));
    }
    if images.len() > MAX_CUR_IMAGES {
        return Err(FormatError::LimitExceeded(format!(
            "CUR contains {} images, limit is {MAX_CUR_IMAGES}",
            images.len()
        )));
    }
    let mut encoded = Vec::with_capacity(images.len());
    for image in images {
        image.image.validate()?;
        if image.image.width != image.width as u32 || image.image.height != image.height as u32 {
            return Err(FormatError::InvalidCur(
                "CurImage dimensions do not match its pixel buffer".into(),
            ));
        }
        if image.width == 0 || image.height == 0 || image.width > 256 || image.height > 256 {
            return Err(FormatError::InvalidCur(format!(
                "CUR image dimensions {}x{} are outside 1..=256",
                image.width, image.height
            )));
        }
        if image.hotspot.0 >= image.width || image.hotspot.1 >= image.height {
            return Err(FormatError::InvalidCur(format!(
                "hotspot ({}, {}) is outside {}x{}",
                image.hotspot.0, image.hotspot.1, image.width, image.height
            )));
        }
        encoded.push(encode_dib32(&image.image));
    }

    let directory_size = 6 + images.len() * 16;
    let mut out = Vec::with_capacity(directory_size + encoded.iter().map(Vec::len).sum::<usize>());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());

    let mut offset = directory_size as u32;
    for (image, data) in images.iter().zip(&encoded) {
        out.push(if image.width == 256 {
            0
        } else {
            image.width as u8
        });
        out.push(if image.height == 256 {
            0
        } else {
            image.height as u8
        });
        out.push(0);
        out.push(0);
        out.extend_from_slice(&image.hotspot.0.to_le_bytes());
        out.extend_from_slice(&image.hotspot.1.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset = offset
            .checked_add(data.len() as u32)
            .ok_or_else(|| FormatError::InvalidCur("CUR file size overflow".into()))?;
    }
    for data in encoded {
        out.extend_from_slice(&data);
    }
    Ok(out)
}

fn encode_dib32(image: &RgbaImage) -> Vec<u8> {
    let width = image.width as usize;
    let height = image.height as usize;
    let xor_stride = width * 4;
    let and_stride = ((width + 31) / 32) * 4;
    let mut out = Vec::with_capacity(40 + xor_stride * height + and_stride * height);

    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&((height * 2) as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    for y in (0..height).rev() {
        for x in 0..width {
            let [r, g, b, a] = image.pixel(x as u32, y as u32);
            out.extend_from_slice(&[b, g, r, a]);
        }
    }
    for y in (0..height).rev() {
        let row_start = out.len();
        out.resize(row_start + and_stride, 0);
        for x in 0..width {
            let alpha = image.pixel(x as u32, y as u32)[3];
            if alpha == 0 {
                out[row_start + x / 8] |= 1 << (7 - (x % 8));
            }
        }
    }
    out
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16, FormatError> {
    let bytes = data
        .get(offset..offset + 2)
        .ok_or_else(|| FormatError::InvalidCur("unexpected end of file".into()))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, FormatError> {
    let bytes = data
        .get(offset..offset + 4)
        .ok_or_else(|| FormatError::InvalidCur("unexpected end of file".into()))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_i32(data: &[u8], offset: usize) -> Result<i32, FormatError> {
    Ok(read_u32(data, offset)? as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_image(width: u32, height: u32) -> RgbaImage {
        let mut image = RgbaImage::filled(width, height, [0, 0, 0, 0]).unwrap();
        for y in 0..height {
            for x in 0..width {
                let alpha = if x == 0 && y == 0 { 0 } else { 255 };
                image.set_pixel(x, y, [x as u8 * 8, y as u8 * 8, 128, alpha]);
            }
        }
        image
    }

    #[test]
    fn roundtrips_32bit_cursor() {
        let image = sample_image(32, 32);
        let cursor = CurImage::new(image.clone(), (4, 5)).unwrap();
        let bytes = write_cur(&[cursor.clone()]).unwrap();
        let parsed = parse_cur(&bytes).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].hotspot, (4, 5));
        assert_eq!(parsed[0].image, image);
    }

    #[test]
    fn parses_24bit_dib_with_and_mask() {
        // Build a 2x2 24-bit DIB: top-left opaque red, top-right transparent,
        // bottom-left opaque green, bottom-right opaque blue.
        let width = 2usize;
        let height = 2usize;
        let mut dib = Vec::new();
        dib.extend_from_slice(&40u32.to_le_bytes());
        dib.extend_from_slice(&(width as i32).to_le_bytes());
        dib.extend_from_slice(&((height * 2) as i32).to_le_bytes());
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&24u16.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        dib.extend_from_slice(&0i32.to_le_bytes());
        dib.extend_from_slice(&0i32.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        dib.extend_from_slice(&0u32.to_le_bytes());
        // XOR rows are bottom-up; 2 pixels * 3 bytes = 6 bytes, padded to 8.
        // Bottom row: green, blue.
        dib.extend_from_slice(&[0, 255, 0, 255, 0, 0, 0, 0]);
        // Top row: red, transparent (color irrelevant).
        dib.extend_from_slice(&[0, 0, 255, 0, 0, 0, 0, 0]);
        // AND mask: 2 rows, 4 bytes each, bottom-up. Top-right transparent.
        dib.extend_from_slice(&[0, 0, 0, 0]);
        dib.extend_from_slice(&[0x40, 0, 0, 0]);

        let mut cur = Vec::new();
        cur.extend_from_slice(&0u16.to_le_bytes());
        cur.extend_from_slice(&2u16.to_le_bytes());
        cur.extend_from_slice(&1u16.to_le_bytes());
        cur.extend_from_slice(&[2, 2, 0, 0]);
        cur.extend_from_slice(&0u16.to_le_bytes());
        cur.extend_from_slice(&0u16.to_le_bytes());
        cur.extend_from_slice(&(dib.len() as u32).to_le_bytes());
        cur.extend_from_slice(&22u32.to_le_bytes());
        cur.extend_from_slice(&dib);

        let parsed = parse_cur(&cur).unwrap();
        assert_eq!(parsed[0].image.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(parsed[0].image.pixel(1, 0), [0, 0, 0, 0]);
        assert_eq!(parsed[0].image.pixel(0, 1), [0, 255, 0, 255]);
        assert_eq!(parsed[0].image.pixel(1, 1), [0, 0, 255, 255]);
    }

    #[test]
    fn rejects_truncated_and_empty_files() {
        assert!(parse_cur(&[]).is_err());
        assert!(parse_cur(&[0, 0, 2, 0, 0, 0]).is_err());
        assert!(write_cur(&[]).is_err());
    }
}
