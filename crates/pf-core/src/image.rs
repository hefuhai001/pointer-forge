use crate::error::ThemeError;

pub const MAX_IMAGE_DIMENSION: u32 = 512;

/// A decoded RGBA8 image with straight (non-premultiplied) alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RgbaImage {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, ThemeError> {
        let image = Self {
            width,
            height,
            pixels,
        };
        image.validate()?;
        Ok(image)
    }

    pub fn filled(width: u32, height: u32, rgba: [u8; 4]) -> Result<Self, ThemeError> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| ThemeError::InvalidImage("image dimensions overflow".into()))?;
        let mut pixels = Vec::with_capacity(len);
        for _ in 0..(width as usize * height as usize) {
            pixels.extend_from_slice(&rgba);
        }
        Self::new(width, height, pixels)
    }

    pub fn validate(&self) -> Result<(), ThemeError> {
        if self.width == 0 || self.height == 0 {
            return Err(ThemeError::InvalidImage(
                "width and height must be greater than zero".into(),
            ));
        }
        if self.width > MAX_IMAGE_DIMENSION || self.height > MAX_IMAGE_DIMENSION {
            return Err(ThemeError::InvalidImage(format!(
                "dimensions {}x{} exceed the {}px limit",
                self.width, self.height, MAX_IMAGE_DIMENSION
            )));
        }
        let expected = (self.width as usize)
            .checked_mul(self.height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| ThemeError::InvalidImage("image dimensions overflow".into()))?;
        if self.pixels.len() != expected {
            return Err(ThemeError::InvalidImage(format!(
                "pixel buffer has {} bytes, expected {}",
                self.pixels.len(),
                expected
            )));
        }
        Ok(())
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let index = ((y * self.width + x) * 4) as usize;
        [
            self.pixels[index],
            self.pixels[index + 1],
            self.pixels[index + 2],
            self.pixels[index + 3],
        ]
    }

    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        let index = ((y * self.width + x) * 4) as usize;
        self.pixels[index..index + 4].copy_from_slice(&rgba);
    }

    pub fn is_empty_alpha(&self) -> bool {
        self.pixels.chunks_exact(4).all(|pixel| pixel[3] == 0)
    }
}
