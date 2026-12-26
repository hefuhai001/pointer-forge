#![forbid(unsafe_code)]

pub mod ani;
pub mod cur;
pub mod error;
pub mod export;
pub mod import;
pub mod pforge;
pub mod store;
pub mod xcursor;

pub use ani::{AniFile, AniFrame, parse_ani, write_ani};
pub use cur::{CurImage, parse_cur, write_cur};
pub use error::FormatError;
pub use export::{export_cur_ani, export_pforge, export_xcursor_theme};
pub use import::{ImportResult, import_cur_ani_files, import_path};
pub use pforge::{read_pforge, read_pforge_bytes, write_pforge, write_pforge_bytes};
pub use store::ThemeStore;
pub use xcursor::{
    XcursorImage, parse_xcursor, read_xcursor_theme_dir, write_xcursor, write_xcursor_theme,
};
