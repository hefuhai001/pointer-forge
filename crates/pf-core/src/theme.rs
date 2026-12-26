use crate::error::ThemeError;
use crate::image::{MAX_IMAGE_DIMENSION, RgbaImage};
use crate::manifest::PlatformOverrides;
use crate::role::RoleId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const SCHEMA_VERSION: u32 = 1;
pub const MAX_FRAMES: usize = 120;
pub const MAX_ANIMATION_DURATION_MS: u32 = 10_000;
const MAX_ANIMATED_FRAME_DELAY_MS: u16 = 1_000;
const MIN_ANIMATED_FRAME_DELAY_MS: u16 = 10;

#[derive(Clone, Debug)]
pub struct Theme {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: Option<String>,
    pub license: Option<String>,
    pub description: Option<String>,
    pub roles: BTreeMap<RoleId, Role>,
    pub platform_overrides: PlatformOverrides,
}

#[derive(Clone, Debug)]
pub struct Role {
    pub variants: Vec<Variant>,
}

#[derive(Clone, Debug)]
pub struct Variant {
    pub size_px: u16,
    pub scale: f32,
    pub hotspot: (u16, u16),
    pub frames: Vec<Frame>,
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub image: RgbaImage,
    pub delay_ms: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeSummary {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: Option<String>,
    pub license: Option<String>,
    pub role_count: usize,
    pub frame_count: usize,
    pub animated: bool,
}

impl Theme {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            id: id.into(),
            name: name.into(),
            version: "0.1.0".into(),
            author: None,
            license: None,
            description: None,
            roles: BTreeMap::new(),
            platform_overrides: PlatformOverrides::default(),
        }
    }

    pub fn validate(&self) -> Result<(), ThemeError> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(ThemeError::UnsupportedSchema(self.schema_version));
        }
        validate_theme_id(&self.id)?;
        if self.name.trim().is_empty() || self.name.chars().count() > 100 {
            return Err(ThemeError::InvalidName(
                "name must be 1-100 characters".into(),
            ));
        }
        if self.version.trim().is_empty() {
            return Err(ThemeError::InvalidName("version must not be empty".into()));
        }
        if self.roles.is_empty() {
            return Err(ThemeError::NoRoles);
        }

        for (role_id, role) in &self.roles {
            if role.variants.is_empty() {
                return Err(ThemeError::NoVariants(*role_id));
            }
            let mut seen = BTreeSet::new();
            for variant in &role.variants {
                validate_variant(*role_id, variant)?;
                let key = (variant.size_px, variant.scale.to_bits());
                if !seen.insert(key) {
                    return Err(ThemeError::DuplicateVariant {
                        size_px: variant.size_px,
                        scale: variant.scale,
                    });
                }
            }
        }
        Ok(())
    }

    pub fn role_count(&self) -> usize {
        self.roles.len()
    }

    pub fn total_frames(&self) -> usize {
        self.roles
            .values()
            .flat_map(|role| role.variants.iter())
            .map(|variant| variant.frames.len())
            .sum()
    }

    pub fn is_animated(&self) -> bool {
        self.roles
            .values()
            .flat_map(|role| role.variants.iter())
            .any(|variant| variant.frames.len() > 1)
    }

    pub fn summary(&self) -> ThemeSummary {
        ThemeSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            version: self.version.clone(),
            author: self.author.clone(),
            license: self.license.clone(),
            role_count: self.role_count(),
            frame_count: self.total_frames(),
            animated: self.is_animated(),
        }
    }

    /// Pick the variant closest to `target_size` (32px by default).
    pub fn best_variant(&self, role: RoleId, target_size: Option<u16>) -> Option<&Variant> {
        let target = target_size.unwrap_or(32);
        self.roles.get(&role).and_then(|role| {
            role.variants
                .iter()
                .min_by_key(|variant| variant.size_px.abs_diff(target))
        })
    }

    pub fn set_variant(&mut self, role: RoleId, variant: Variant) {
        let entry = self.roles.entry(role).or_insert_with(|| Role {
            variants: Vec::new(),
        });
        if let Some(existing) = entry
            .variants
            .iter_mut()
            .find(|item| item.size_px == variant.size_px && item.scale == variant.scale)
        {
            *existing = variant;
        } else {
            entry.variants.push(variant);
        }
    }
}

pub fn validate_theme_id(id: &str) -> Result<(), ThemeError> {
    if id.is_empty() || id.len() > 64 {
        return Err(ThemeError::InvalidId(
            "id must be 1-64 characters long".into(),
        ));
    }
    if !id
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
    {
        return Err(ThemeError::InvalidId(
            "id may only contain ASCII letters, digits, '.', '_' and '-'".into(),
        ));
    }
    if id.starts_with('.') || id.ends_with('.') || id.contains("..") {
        return Err(ThemeError::InvalidId(
            "id must not start/end with '.' or contain '..'".into(),
        ));
    }
    Ok(())
}

fn validate_variant(role: RoleId, variant: &Variant) -> Result<(), ThemeError> {
    if variant.size_px == 0 || variant.size_px as u32 > MAX_IMAGE_DIMENSION {
        return Err(ThemeError::InvalidVariant(format!(
            "size_px {} is outside 1..={}",
            variant.size_px, MAX_IMAGE_DIMENSION
        )));
    }
    if !variant.scale.is_finite() || variant.scale <= 0.0 || variant.scale > 4.0 {
        return Err(ThemeError::InvalidVariant(format!(
            "scale {} is outside (0, 4]",
            variant.scale
        )));
    }
    if variant.frames.is_empty() {
        return Err(ThemeError::NoFrames(role));
    }
    if variant.frames.len() > MAX_FRAMES {
        return Err(ThemeError::TooManyFrames(variant.frames.len(), MAX_FRAMES));
    }

    let first = &variant.frames[0].image;
    first.validate()?;
    let width = first.width;
    let height = first.height;
    let (hot_x, hot_y) = variant.hotspot;
    if hot_x as u32 >= width || hot_y as u32 >= height {
        return Err(ThemeError::HotspotOutOfBounds {
            x: hot_x,
            y: hot_y,
            width,
            height,
        });
    }

    let animated = variant.frames.len() > 1;
    let mut total_duration = 0u32;
    for frame in &variant.frames {
        frame.image.validate()?;
        if frame.image.width != width || frame.image.height != height {
            return Err(ThemeError::FrameSizeMismatch);
        }
        if animated {
            if frame.delay_ms < MIN_ANIMATED_FRAME_DELAY_MS
                || frame.delay_ms > MAX_ANIMATED_FRAME_DELAY_MS
            {
                return Err(ThemeError::InvalidDelay(frame.delay_ms));
            }
            total_duration = total_duration.saturating_add(frame.delay_ms as u32);
        } else if frame.delay_ms > MAX_ANIMATED_FRAME_DELAY_MS {
            return Err(ThemeError::InvalidDelay(frame.delay_ms));
        }
    }
    if total_duration > MAX_ANIMATION_DURATION_MS {
        return Err(ThemeError::DurationTooLong(total_duration));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_variant(size: u16, frames: usize, delay_ms: u16) -> Variant {
        Variant {
            size_px: size,
            scale: 1.0,
            hotspot: (0, 0),
            frames: (0..frames)
                .map(|_| Frame {
                    image: RgbaImage::filled(size as u32, size as u32, [255, 0, 0, 255]).unwrap(),
                    delay_ms,
                })
                .collect(),
        }
    }

    fn valid_theme() -> Theme {
        let mut theme = Theme::new("com.example.demo", "Demo");
        theme.set_variant(RoleId::Arrow, solid_variant(32, 1, 0));
        theme
    }

    #[test]
    fn accepts_a_valid_theme() {
        let theme = valid_theme();
        theme.validate().unwrap();
        assert_eq!(theme.role_count(), 1);
        assert_eq!(theme.total_frames(), 1);
        assert!(!theme.is_animated());
        assert_eq!(theme.summary().role_count, 1);
    }

    #[test]
    fn rejects_bad_ids_and_empty_roles() {
        let mut theme = valid_theme();
        theme.id = "../escape".into();
        assert!(matches!(theme.validate(), Err(ThemeError::InvalidId(_))));

        let theme = Theme::new("com.example.empty", "Empty");
        assert!(matches!(theme.validate(), Err(ThemeError::NoRoles)));
    }

    #[test]
    fn rejects_out_of_bounds_hotspot() {
        let mut theme = valid_theme();
        theme.roles.get_mut(&RoleId::Arrow).unwrap().variants[0].hotspot = (32, 0);
        assert!(matches!(
            theme.validate(),
            Err(ThemeError::HotspotOutOfBounds { .. })
        ));
    }

    #[test]
    fn validates_animation_delays_and_duration() {
        let mut theme = Theme::new("com.example.anim", "Anim");
        theme.set_variant(RoleId::Busy, solid_variant(32, 3, 80));
        theme.validate().unwrap();
        assert!(theme.is_animated());

        theme.roles.get_mut(&RoleId::Busy).unwrap().variants[0].frames[0].delay_ms = 0;
        assert!(matches!(theme.validate(), Err(ThemeError::InvalidDelay(0))));

        let mut theme = Theme::new("com.example.long", "Long");
        let mut variant = solid_variant(32, 120, 1000);
        variant.frames.truncate(120);
        theme.set_variant(RoleId::Busy, variant);
        assert!(matches!(
            theme.validate(),
            Err(ThemeError::DurationTooLong(_))
        ));
    }

    #[test]
    fn rejects_duplicate_variants_and_frame_size_mismatch() {
        let mut theme = valid_theme();
        theme
            .roles
            .get_mut(&RoleId::Arrow)
            .unwrap()
            .variants
            .push(solid_variant(32, 1, 0));
        assert!(matches!(
            theme.validate(),
            Err(ThemeError::DuplicateVariant { .. })
        ));

        let mut theme = Theme::new("com.example.mismatch", "Mismatch");
        let mut variant = solid_variant(32, 2, 50);
        variant.frames[1].image = RgbaImage::filled(16, 16, [0, 0, 0, 255]).unwrap();
        theme.set_variant(RoleId::Busy, variant);
        assert!(matches!(
            theme.validate(),
            Err(ThemeError::FrameSizeMismatch)
        ));
    }

    #[test]
    fn best_variant_prefers_closest_size() {
        let mut theme = Theme::new("com.example.sizes", "Sizes");
        theme.set_variant(RoleId::Arrow, solid_variant(24, 1, 0));
        theme.set_variant(RoleId::Arrow, solid_variant(48, 1, 0));
        theme.set_variant(RoleId::Arrow, solid_variant(64, 1, 0));
        assert_eq!(theme.best_variant(RoleId::Arrow, None).unwrap().size_px, 24);
        assert_eq!(
            theme.best_variant(RoleId::Arrow, Some(64)).unwrap().size_px,
            64
        );
        assert_eq!(
            theme.best_variant(RoleId::Arrow, Some(50)).unwrap().size_px,
            48
        );
    }
}
