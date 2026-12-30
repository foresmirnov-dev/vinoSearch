//! What an SVG says of its size, and drawing it with librsvg's rsvg-convert.

use crate::ml::vision::NoDecoder;
use anyhow::{Context, Result, bail};
use image::{ImageFormat, Rgb, RgbImage, RgbaImage};
use quick_xml::events::{BytesStart, Event};
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

/// No longer than this on either side is an icon: icon sets hold thousands,
/// and nobody searches for one.
pub const ICON_SIDE: u32 = 64;
/// The longer side as drawn, whatever size the file gives: small labels stay
/// readable for OCR.
const DRAWN_SIDE: &str = "1536";
const ADDRESS_SPACE: u64 = 4 << 30;
/// Diagrams take about 0.3 s; a small file can ask for hours.
const CPU_SECONDS: u64 = 10;
const WALL: Duration = Duration::from_secs(30);
/// A drawing at least this light on average, of 1, is for a dark page.
const WHITE: f64 = 0.9;
const LIGHT_PAGE: u8 = 255;
const DARK_PAGE: u8 = 32;

/// rsvg-convert, if on PATH; looked up once.
pub fn rsvg_convert() -> Option<&'static Path> {
    static FOUND: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    FOUND
        .get_or_init(|| crate::proc::on_path("rsvg-convert"))
        .as_deref()
}

pub fn is_svg(bytes: &[u8]) -> bool {
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    text.trim_ascii_start().starts_with(b"<") && root(bytes, |_| ()).is_some()
}

/// What `f` makes of the outermost element, if that is `svg`.
fn root<T>(bytes: &[u8], f: impl FnOnce(&BytesStart) -> T) -> Option<T> {
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_event_into(&mut buf).ok()? {
            Event::Start(e) | Event::Empty(e) => {
                return (e.local_name().as_ref() == "svg").then(|| f(&e));
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// Width and height in pixels, from its attributes or else its `viewBox`.
/// None if it gives neither.
pub fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    let attribute = |e: &BytesStart, name: &str| {
        let value = e.try_get_attribute(name).ok()??.value;
        Some(value.into_owned())
    };
    let (width, height, view) = root(bytes, |e| {
        (
            attribute(e, "width"),
            attribute(e, "height"),
            attribute(e, "viewBox"),
        )
    })?;
    let given = pixels(&width.unwrap_or_default()).zip(pixels(&height.unwrap_or_default()));
    let (w, h) = given.or_else(|| view_box(&view?))?;
    Some((w.ceil() as u32, h.ceil() as u32))
}

/// A length in pixels; None for one relative to the page or the font.
fn pixels(length: &str) -> Option<f64> {
    let length = length.trim();
    let unit_at = length
        .find(|c: char| c.is_ascii_alphabetic() || c == '%')
        .unwrap_or(length.len());
    let (number, unit) = length.split_at(unit_at);
    let per_unit = match unit {
        "" | "px" => 1.0,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        _ => return None,
    };
    let number: f64 = number.trim().parse().ok()?;
    (number > 0.0).then_some(number * per_unit)
}

fn view_box(value: &str) -> Option<(f64, f64)> {
    let mut numbers = value
        .split([' ', ',', '\t', '\n', '\r'])
        .filter(|n| !n.is_empty())
        .map(|n| n.parse::<f64>().ok());
    let (_x, _y) = (numbers.next()??, numbers.next()??);
    let (w, h) = (numbers.next()??, numbers.next()??);
    (w > 0.0 && h > 0.0).then_some((w, h))
}

/// `bytes` drawn. It goes in on stdin, where librsvg has no folder to look in
/// and so opens no other file, nor anything on the network (pinned by
/// `tests::a_file_it_points_to_is_not_drawn`).
pub fn draw(bytes: &[u8]) -> Result<RgbImage> {
    if let Some((w, h)) = size(bytes)
        && w.max(h) <= ICON_SIDE
    {
        bail!("a {w}x{h} icon");
    }
    let Some(tool) = rsvg_convert() else {
        return Err(NoDecoder::Svg.into());
    };
    let mut cmd = Command::new(tool);
    cmd.args(["--format", "png", "--keep-aspect-ratio"])
        .args(["--width", DRAWN_SIDE, "--height", DRAWN_SIDE, "-"]);
    crate::proc::limit(&mut cmd, ADDRESS_SPACE, CPU_SECONDS);
    let png = crate::proc::run(cmd, bytes, WALL).context("rsvg-convert")?;
    let drawn = image::load_from_memory_with_format(&png, ImageFormat::Png)?;
    Ok(on_a_page(&drawn.into_rgba8()))
}

/// On white, or on dark for a drawing that would vanish on it, such as a
/// white logo (pinned by `tests::a_white_drawing_goes_on_a_dark_page`).
fn on_a_page(drawn: &RgbaImage) -> RgbImage {
    let (mut light, mut ink) = (0.0, 0.0);
    for p in drawn.pixels() {
        let alpha = f64::from(p[3]) / 255.0;
        light += alpha * (f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])) / (3.0 * 255.0);
        ink += alpha;
    }
    let page = if ink > 0.0 && light / ink >= WHITE {
        DARK_PAGE
    } else {
        LIGHT_PAGE
    };
    RgbImage::from_fn(drawn.width(), drawn.height(), |x, y| {
        let [r, g, b, a] = drawn.get_pixel(x, y).0;
        let over = |c: u8| {
            let (c, page, a) = (u32::from(c), u32::from(page), u32::from(a));
            ((c * a + page * (255 - a)) / 255) as u8
        };
        Rgb([over(r), over(g), over(b)])
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn svg(attributes: &str, inside: &str) -> Vec<u8> {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" {attributes}>{inside}</svg>"#)
            .into_bytes()
    }

    #[test]
    fn an_svg_is_known_by_its_outermost_element() {
        let after = |start: &str| [start.as_bytes(), &svg("", "")].concat();
        assert!(is_svg(&after("")));
        assert!(is_svg(&after(
            "\u{feff}<?xml version=\"1.0\"?>\n<!-- <a> -->\n"
        )));
        let entities = "<!DOCTYPE svg PUBLIC \"a\" \"b\" [<!ENTITY ns \"http://x\">]>";
        assert!(is_svg(&after(entities)), "as Illustrator writes it");
        assert!(!is_svg(b"<html><svg></svg></html>"));
        assert!(!is_svg(b"\x89PNG\r\n"));
        assert!(!is_svg(b""));
    }

    #[test]
    fn its_size_is_in_pixels_or_its_view_box() {
        let size = |attributes| size(&svg(attributes, ""));
        assert_eq!(size(r#"width="960" height="540px""#), Some((960, 540)));
        assert_eq!(size(r#"width="1in" height="25.4mm""#), Some((96, 96)));
        let relative = r#"width="100%" height="1em" viewBox="0,0 24 32.5""#;
        assert_eq!(size(relative), Some((24, 33)));
        assert_eq!(size(r#"width="24""#), None);
        assert_eq!(size(""), None);
    }

    #[test]
    fn an_icon_is_not_drawn_even_with_nothing_to_draw_it() {
        let icon = svg(r#"width="64" height="64""#, "");
        let e = draw(&icon).unwrap_err();
        assert!(e.downcast_ref::<NoDecoder>().is_none(), "{e}");
        assert_eq!(e.to_string(), "a 64x64 icon");
    }

    #[test]
    fn a_drawing_without_rsvg_convert_says_what_to_install() {
        if rsvg_convert().is_some() {
            return;
        }
        let e = draw(&svg(r#"width="65" height="10""#, "")).unwrap_err();
        assert!(e.to_string().contains("rsvg-convert"), "{e}");
        assert!(e.downcast_ref::<NoDecoder>().is_some());
    }

    #[test]
    fn a_white_drawing_goes_on_a_dark_page() {
        let mut drawn = RgbaImage::new(4, 4);
        drawn.put_pixel(1, 1, image::Rgba([255, 255, 255, 255]));
        let page = on_a_page(&drawn);
        assert_eq!(page.get_pixel(0, 0).0, [DARK_PAGE; 3]);
        assert_eq!(page.get_pixel(1, 1).0, [255; 3]);
    }

    #[test]
    fn a_black_drawing_goes_on_a_white_page() {
        let mut drawn = RgbaImage::new(4, 4);
        drawn.put_pixel(1, 1, image::Rgba([0, 0, 0, 255]));
        let page = on_a_page(&drawn);
        assert_eq!(page.get_pixel(0, 0).0, [LIGHT_PAGE; 3]);
        assert_eq!(page.get_pixel(1, 1).0, [0; 3]);
    }

    #[test]
    fn a_drawing_is_as_long_as_the_side_whatever_its_size() {
        if rsvg_convert().is_none() {
            return;
        }
        let half_red = r#"<rect width="100" height="100" fill="red"/>"#;
        let drawn = draw(&svg(r#"width="200" height="100""#, half_red)).unwrap();
        assert_eq!(drawn.dimensions(), (1536, 768));
        assert_eq!(drawn.get_pixel(10, 10).0, [255, 0, 0]);
        assert_eq!(drawn.get_pixel(1500, 10).0, [255; 3]);
    }

    #[test]
    fn a_file_it_points_to_is_not_drawn() {
        if rsvg_convert().is_none() {
            return;
        }
        let dir = crate::index::test_support::Scratch::new("svg-outside");
        let other = dir.join("other.svg");
        let square = r#"<rect width="100" height="100" fill="red"/>"#;
        std::fs::write(&other, svg(r#"width="100" height="100""#, square)).unwrap();
        let points = format!(
            r#"<image href="file://{0}" width="100" height="100"/><image href="{0}" width="100" height="100"/>"#,
            other.display()
        );
        let drawn = draw(&svg(r#"width="100" height="100""#, &points)).unwrap();
        assert!(drawn.pixels().all(|p| p.0 == [255; 3]));
    }
}
