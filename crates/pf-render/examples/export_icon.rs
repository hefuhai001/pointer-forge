use pf_render::rasterize_svg_at;

const ICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">
<defs>
<linearGradient id="bg" x1="0" y1="0" x2="1" y2="1">
<stop offset="0" stop-color="#0b1220"/>
<stop offset="1" stop-color="#173a5e"/>
</linearGradient>
</defs>
<rect x="8" y="8" width="240" height="240" rx="54" fill="url(#bg)"/>
<rect x="8" y="8" width="240" height="240" rx="54" fill="none" stroke="#38bdf8" stroke-opacity="0.45" stroke-width="4"/>
<g transform="translate(46 38) scale(5.4)">
<path d="M3 2 L3 25 L9.5 19.5 L14 29 L18 27 L13.5 18 L22 18 Z" fill="#f8fafc" stroke="#0f172a" stroke-width="2" stroke-linejoin="round"/>
<path d="M5.5 6 L5.5 20 L9 16.8 L12.2 24 L14 23.2 L10.8 16 L17 16 Z" fill="#38bdf8"/>
</g>
</svg>"##;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let png_path = args
        .next()
        .ok_or("usage: export_icon <out.png> [out.ico]")?;
    let image = rasterize_svg_at(ICON_SVG.as_bytes(), 256, 256)?;
    let buffer = image::RgbaImage::from_raw(image.width, image.height, image.pixels)
        .ok_or("invalid icon buffer")?;
    buffer.save(&png_path)?;
    if let Some(ico_path) = args.next() {
        let png = std::fs::read(&png_path)?;
        let mut ico = Vec::with_capacity(22 + png.len());
        ico.extend_from_slice(&0u16.to_le_bytes());
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.push(0);
        ico.push(0);
        ico.push(0);
        ico.push(0);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(png.len() as u32).to_le_bytes());
        ico.extend_from_slice(&22u32.to_le_bytes());
        ico.extend_from_slice(&png);
        std::fs::write(&ico_path, ico)?;
    }
    Ok(())
}
