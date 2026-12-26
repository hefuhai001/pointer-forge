use crate::cur::{CurImage, parse_cur, write_cur};
use crate::error::FormatError;
use pf_core::{MAX_FRAMES, RgbaImage};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AniFrame {
    pub image: RgbaImage,
    pub hotspot: (u16, u16),
    pub delay_ms: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AniFile {
    pub frames: Vec<AniFrame>,
}

#[derive(Clone, Debug)]
struct AniHeader {
    n_frames: u32,
    n_steps: u32,
    jif_rate: u32,
    flags: u32,
}

pub fn parse_ani(bytes: &[u8]) -> Result<AniFile, FormatError> {
    if bytes.len() < 12 {
        return Err(FormatError::InvalidAni(
            "file is shorter than RIFF header".into(),
        ));
    }
    if &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"ACON" {
        return Err(FormatError::InvalidAni("not a RIFF ACON file".into()));
    }
    let riff_size = read_u32(bytes, 4)? as usize;
    let riff_end = 8usize
        .checked_add(riff_size)
        .ok_or_else(|| FormatError::InvalidAni("RIFF size overflow".into()))?;
    if riff_end > bytes.len() {
        return Err(FormatError::InvalidAni(format!(
            "RIFF chunk claims {riff_end} bytes, file has {}",
            bytes.len()
        )));
    }

    let mut header: Option<AniHeader> = None;
    let mut rates: Vec<u32> = Vec::new();
    let mut sequence: Vec<u32> = Vec::new();
    let mut icons: Vec<CurImage> = Vec::new();

    let mut offset = 12usize;
    while offset + 8 <= riff_end {
        let chunk_id = &bytes[offset..offset + 4];
        let chunk_size = read_u32(bytes, offset + 4)? as usize;
        let data_start = offset + 8;
        let data_end = data_start
            .checked_add(chunk_size)
            .ok_or_else(|| FormatError::InvalidAni("chunk size overflow".into()))?;
        if data_end > riff_end {
            return Err(FormatError::InvalidAni(format!(
                "chunk {:?} extends past RIFF end",
                String::from_utf8_lossy(chunk_id)
            )));
        }
        let data = &bytes[data_start..data_end];
        match chunk_id {
            b"anih" => {
                if data.len() < 36 {
                    return Err(FormatError::InvalidAni("anih chunk is truncated".into()));
                }
                let cb_size = read_u32(data, 0)?;
                if cb_size < 36 {
                    return Err(FormatError::InvalidAni(format!(
                        "anih cbSize {cb_size} is smaller than 36"
                    )));
                }
                header = Some(AniHeader {
                    n_frames: read_u32(data, 4)?,
                    n_steps: read_u32(data, 8)?,
                    jif_rate: read_u32(data, 28)?,
                    flags: read_u32(data, 32)?,
                });
            }
            b"rate" => {
                rates = read_u32_array(data)?;
            }
            b"seq " => {
                sequence = read_u32_array(data)?;
            }
            b"LIST" => {
                if data.len() >= 4 && &data[0..4] == b"fram" {
                    parse_fram_list(&data[4..], &mut icons)?;
                }
            }
            b"icon" => {
                parse_icon_chunk(data, &mut icons)?;
            }
            _ => {}
        }
        offset = data_start + chunk_size + (chunk_size & 1);
    }

    let header = header.ok_or_else(|| FormatError::InvalidAni("missing anih chunk".into()))?;
    if icons.is_empty() {
        return Err(FormatError::InvalidAni(
            "ANI contains no icon frames".into(),
        ));
    }
    if header.flags & 1 == 0 {
        return Err(FormatError::InvalidAni(
            "ANI frames are not icon/cursor data (AF_ICON flag is not set)".into(),
        ));
    }
    let steps = if header.n_steps == 0 {
        icons.len()
    } else {
        header.n_steps as usize
    };
    if steps == 0 {
        return Err(FormatError::InvalidAni("ANI has zero steps".into()));
    }
    if steps > MAX_FRAMES {
        return Err(FormatError::LimitExceeded(format!(
            "ANI has {steps} steps, limit is {MAX_FRAMES}"
        )));
    }
    if header.n_frames != 0 && header.n_frames as usize != icons.len() {
        // Some encoders write a stale nFrames value; the actual icon chunks are authoritative.
    }

    let default_rate = header.jif_rate.max(1);
    let mut frames = Vec::with_capacity(steps);
    for step in 0..steps {
        let icon_index = if sequence.is_empty() {
            step
        } else {
            *sequence
                .get(step)
                .ok_or_else(|| FormatError::InvalidAni("seq chunk is shorter than nSteps".into()))?
                as usize
        };
        let icon = icons.get(icon_index).ok_or_else(|| {
            FormatError::InvalidAni(format!(
                "sequence step {step} references missing frame {icon_index}"
            ))
        })?;
        let jiffies = rates.get(step).copied().unwrap_or(default_rate).max(1);
        let delay_ms = jiffies_to_ms(jiffies);
        frames.push(AniFrame {
            image: icon.image.clone(),
            hotspot: icon.hotspot,
            delay_ms,
        });
    }
    Ok(AniFile { frames })
}

fn parse_fram_list(data: &[u8], icons: &mut Vec<CurImage>) -> Result<(), FormatError> {
    let mut offset = 0usize;
    while offset + 8 <= data.len() {
        let chunk_id = &data[offset..offset + 4];
        let chunk_size = read_u32(data, offset + 4)? as usize;
        let start = offset + 8;
        let end = start
            .checked_add(chunk_size)
            .ok_or_else(|| FormatError::InvalidAni("frame chunk size overflow".into()))?;
        if end > data.len() {
            return Err(FormatError::InvalidAni(
                "frame chunk extends past LIST".into(),
            ));
        }
        if chunk_id == b"icon" {
            parse_icon_chunk(&data[start..end], icons)?;
        }
        offset = end + (chunk_size & 1);
    }
    Ok(())
}

fn parse_icon_chunk(data: &[u8], icons: &mut Vec<CurImage>) -> Result<(), FormatError> {
    if icons.len() >= MAX_FRAMES {
        return Err(FormatError::LimitExceeded(format!(
            "ANI contains more than {MAX_FRAMES} icon frames"
        )));
    }
    let parsed = parse_cur(data)
        .map_err(|err| FormatError::InvalidAni(format!("invalid icon frame: {err}")))?;
    let icon = parsed
        .into_iter()
        .next()
        .ok_or_else(|| FormatError::InvalidAni("icon frame contains no image".into()))?;
    icons.push(icon);
    Ok(())
}

pub fn write_ani(ani: &AniFile) -> Result<Vec<u8>, FormatError> {
    if ani.frames.is_empty() {
        return Err(FormatError::InvalidAni(
            "cannot write an empty ANI file".into(),
        ));
    }
    if ani.frames.len() > MAX_FRAMES {
        return Err(FormatError::LimitExceeded(format!(
            "ANI contains {} frames, limit is {MAX_FRAMES}",
            ani.frames.len()
        )));
    }
    let first = &ani.frames[0];
    first.image.validate()?;
    let width = first.image.width;
    let height = first.image.height;
    if width > 256 || height > 256 {
        return Err(FormatError::InvalidAni(format!(
            "ANI frame dimensions {width}x{height} exceed 256px"
        )));
    }
    for frame in &ani.frames {
        frame.image.validate()?;
        if frame.image.width != width || frame.image.height != height {
            return Err(FormatError::InvalidAni(
                "all ANI frames must have the same dimensions".into(),
            ));
        }
        if frame.hotspot.0 >= width as u16 || frame.hotspot.1 >= height as u16 {
            return Err(FormatError::InvalidAni(format!(
                "hotspot ({}, {}) is outside {width}x{height}",
                frame.hotspot.0, frame.hotspot.1
            )));
        }
        if frame.delay_ms < 10 || frame.delay_ms > 1000 {
            return Err(FormatError::InvalidAni(format!(
                "frame delay {} ms is outside 10..=1000",
                frame.delay_ms
            )));
        }
    }

    let mut icon_chunks = Vec::new();
    for frame in &ani.frames {
        let cursor = CurImage::new(frame.image.clone(), frame.hotspot)?;
        let bytes = write_cur(&[cursor])?;
        icon_chunks.push(make_chunk(b"icon", &bytes));
    }
    let mut fram_payload = Vec::new();
    fram_payload.extend_from_slice(b"fram");
    for chunk in &icon_chunks {
        fram_payload.extend_from_slice(chunk);
    }
    let list_chunk = make_chunk(b"LIST", &fram_payload);

    let mut anih = Vec::with_capacity(36);
    anih.extend_from_slice(&36u32.to_le_bytes());
    anih.extend_from_slice(&(ani.frames.len() as u32).to_le_bytes());
    anih.extend_from_slice(&(ani.frames.len() as u32).to_le_bytes());
    anih.extend_from_slice(&(width as u32).to_le_bytes());
    anih.extend_from_slice(&(height as u32).to_le_bytes());
    anih.extend_from_slice(&32u32.to_le_bytes());
    anih.extend_from_slice(&1u32.to_le_bytes());
    anih.extend_from_slice(&6u32.to_le_bytes());
    anih.extend_from_slice(&1u32.to_le_bytes());

    let mut rate = Vec::with_capacity(ani.frames.len() * 4);
    for frame in &ani.frames {
        rate.extend_from_slice(&ms_to_jiffies(frame.delay_ms).to_le_bytes());
    }
    let mut seq = Vec::with_capacity(ani.frames.len() * 4);
    for index in 0..ani.frames.len() {
        seq.extend_from_slice(&(index as u32).to_le_bytes());
    }

    let mut body = Vec::new();
    body.extend_from_slice(b"ACON");
    body.extend_from_slice(&make_chunk(b"anih", &anih));
    body.extend_from_slice(&make_chunk(b"rate", &rate));
    body.extend_from_slice(&make_chunk(b"seq ", &seq));
    body.extend_from_slice(&list_chunk);

    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

fn make_chunk(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + data.len() + (data.len() & 1));
    out.extend_from_slice(id);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    if data.len() & 1 == 1 {
        out.push(0);
    }
    out
}

fn jiffies_to_ms(jiffies: u32) -> u16 {
    let ms = (jiffies.saturating_mul(1000).saturating_add(30)) / 60;
    ms.clamp(10, 1000) as u16
}

fn ms_to_jiffies(ms: u16) -> u32 {
    ((ms as u32 * 60 + 500) / 1000).max(1)
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, FormatError> {
    let bytes = data
        .get(offset..offset + 4)
        .ok_or_else(|| FormatError::InvalidAni("unexpected end of file".into()))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u32_array(data: &[u8]) -> Result<Vec<u32>, FormatError> {
    if data.len() % 4 != 0 {
        return Err(FormatError::InvalidAni(
            "rate/seq chunk length is not a multiple of four".into(),
        ));
    }
    let mut values = Vec::with_capacity(data.len() / 4);
    for chunk in data.chunks_exact(4) {
        values.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(color: [u8; 4], delay_ms: u16) -> AniFrame {
        AniFrame {
            image: RgbaImage::filled(32, 32, color).unwrap(),
            hotspot: (16, 16),
            delay_ms,
        }
    }

    #[test]
    fn roundtrips_animated_cursor() {
        let ani = AniFile {
            frames: vec![
                frame([255, 0, 0, 255], 80),
                frame([0, 255, 0, 255], 100),
                frame([0, 0, 255, 255], 120),
            ],
        };
        let bytes = write_ani(&ani).unwrap();
        let parsed = parse_ani(&bytes).unwrap();
        assert_eq!(parsed.frames.len(), 3);
        assert_eq!(parsed.frames[0].image.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(parsed.frames[1].image.pixel(0, 0), [0, 255, 0, 255]);
        assert_eq!(parsed.frames[2].image.pixel(0, 0), [0, 0, 255, 255]);
        assert_eq!(parsed.frames[0].hotspot, (16, 16));
        assert!((parsed.frames[0].delay_ms as i32 - 83).abs() <= 2);
    }

    #[test]
    fn rejects_non_ani_data() {
        assert!(parse_ani(b"not an ani file").is_err());
        assert!(parse_ani(&[0u8; 16]).is_err());
        assert!(write_ani(&AniFile { frames: vec![] }).is_err());
    }

    #[test]
    fn converts_jiffies_and_milliseconds() {
        assert_eq!(jiffies_to_ms(6), 100);
        assert_eq!(ms_to_jiffies(100), 6);
        assert_eq!(jiffies_to_ms(1), 17);
    }
}
