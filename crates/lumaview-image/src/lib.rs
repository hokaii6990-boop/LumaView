pub mod clipboard;
pub mod loader;
pub mod metadata;
pub mod nav;

pub use clipboard::read_image as read_clipboard_image;
pub use loader::{
    AnimFrame, DecodedImage, ImageMeta, decode_dynamic_image, decode_image, decode_media,
    decode_thumbnail, is_supported_image,
};
pub use metadata::{ExifSummary, extract_exif_summary};
pub use nav::FolderNav;
