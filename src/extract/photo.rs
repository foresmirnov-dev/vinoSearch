//! What a photo's header says of it: the camera, when it was taken and its
//! size, without decoding the picture. Where it was taken is never read.

use super::svg;
use image::{ImageDecoder, ImageReader};
use std::io::{BufRead, Cursor, Seek};
use vinosearch_shared::limits::MAX_DECODED_BYTES;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Photo {
    /// Maker and model, or empty.
    pub camera: String,
    pub taken: Option<WallClock>,
    pub width: u32,
    pub height: u32,
}

/// A date and time as the camera's clock showed it, with no time zone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WallClock {
    pub year: i32,
    pub month: i32,
    pub day: i32,
    pub hour: i32,
    pub minute: i32,
    pub second: i32,
}

impl WallClock {
    /// EXIF's `2024:06:15 14:03:22`. None for a clock never set, all zeros or
    /// blanks (pinned by `tests::a_clock_never_set_is_no_date`).
    fn parse(exif: &str) -> Option<Self> {
        let mut parts = exif.split([':', ' ']).map(|n| n.parse().ok());
        let mut next = || parts.next().flatten();
        let at = WallClock {
            year: next()?,
            month: next()?,
            day: next()?,
            hour: next()?,
            minute: next()?,
            second: next()?,
        };
        let real = (1970..=9999).contains(&at.year)
            && (1..=12).contains(&at.month)
            && (1..=31).contains(&at.day);
        real.then_some(at)
    }
}

/// None for bytes that aren't an image with a size.
pub fn read(bytes: &[u8]) -> Option<Photo> {
    if crate::ml::vision::is_heif(bytes) {
        heif(bytes)
    } else if svg::is_svg(bytes) {
        let (width, height) = svg::size(bytes)?;
        Some(Photo {
            width,
            height,
            ..Photo::default()
        })
    } else {
        header(ImageReader::new(Cursor::new(bytes)))
    }
}

/// As `read`, for the formats the `image` crate knows.
pub fn header<R: BufRead + Seek>(reader: ImageReader<R>) -> Option<Photo> {
    let mut reader = reader.with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_DECODED_BYTES);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    let exif = decoder.exif_metadata().ok().flatten().unwrap_or_default();
    Some(Photo {
        width,
        height,
        ..described(&exif)
    })
}

const EXIF: &[u8] = b"Exif\0\0";

/// An `ispe` box up to the size it gives.
const PICTURE_SIZE: &[u8] = b"\0\0\0\x14ispe\0\0\0\0";
/// How EXIF starts in these files: after its usual name, as phones write it,
/// or right after a zero offset, as libavif does.
const HEIF_EXIF: [(&[u8], usize); 4] = [
    (b"Exif\0\0II*\0", 0),
    (b"Exif\0\0MM\0*", 0),
    (b"\0\0\0\0II*\0\x08\0\0\0", 4),
    (b"\0\0\0\0MM\0*\0\0\0\x08", 4),
];

/// HEIC and AVIF, without libheif: the EXIF is a plain block in the file, and
/// each picture's size is an `ispe` box, the photo's the largest among those
/// of its tiles and thumbnail (pinned by
/// `tests::a_heif_photo_is_as_big_as_its_largest_picture`). Both are looked
/// for by enough bytes not to turn up in the picture's data by chance.
fn heif(bytes: &[u8]) -> Option<Photo> {
    let (width, height) = found(bytes, PICTURE_SIZE)
        .filter_map(|at| {
            let size = bytes.get(at + PICTURE_SIZE.len()..)?;
            let side = |i: usize| Some(u32::from_be_bytes(size.get(i..i + 4)?.try_into().ok()?));
            Some((side(0)?, side(4)?))
        })
        .max_by_key(|(w, h)| u64::from(*w) * u64::from(*h))?;
    let exif = HEIF_EXIF
        .iter()
        .find_map(|(start, skipped)| Some(&bytes[found(bytes, start).next()? + skipped..]))
        .unwrap_or_default();
    Some(Photo {
        width,
        height,
        ..described(exif)
    })
}

fn found<'a>(bytes: &'a [u8], tag: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    let starts = bytes.windows(tag.len()).enumerate();
    starts.filter(move |(_, w)| *w == tag).map(|(i, _)| i)
}

/// The camera and date in an EXIF block.
fn described(exif: &[u8]) -> Photo {
    let Some(tiff) = Tiff::new(exif) else {
        return Photo::default();
    };
    let main = tiff.first_directory();
    let text = |directory, tag| tiff.text(directory, tag).unwrap_or_default();
    let taken = tiff
        .value(main, Tiff::EXIF_DIRECTORY)
        .and_then(|exif| tiff.text(Some(exif as usize), Tiff::TAKEN));
    Photo {
        camera: camera(&text(main, Tiff::MAKE), &text(main, Tiff::MODEL)),
        taken: taken.as_deref().and_then(WallClock::parse),
        ..Photo::default()
    }
}

/// Some models start with their maker: `Canon`, `Canon EOS R6`.
fn camera(make: &str, model: &str) -> String {
    let maker = make.split_whitespace().next().unwrap_or_default();
    if model.to_lowercase().starts_with(&maker.to_lowercase()) {
        model.to_owned()
    } else {
        format!("{make} {model}").trim().to_owned()
    }
}

/// EXIF's container, read where it lies: directories of 12-byte entries
/// pointing anywhere in it, so every read is checked.
struct Tiff<'a> {
    bytes: &'a [u8],
    little_endian: bool,
}

impl<'a> Tiff<'a> {
    const MAKE: u16 = 0x010F;
    const MODEL: u16 = 0x0110;
    const EXIF_DIRECTORY: u16 = 0x8769;
    /// DateTimeOriginal: the shutter, not the last edit.
    const TAKEN: u16 = 0x9003;
    const LONGEST_TEXT: usize = 200;

    fn new(exif: &'a [u8]) -> Option<Self> {
        let bytes = exif.strip_prefix(EXIF).unwrap_or(exif);
        let little_endian = match bytes.get(..4)? {
            b"II*\0" => true,
            b"MM\0*" => false,
            _ => return None,
        };
        Some(Self {
            bytes,
            little_endian,
        })
    }

    fn u16_at(&self, at: usize) -> Option<u16> {
        let b = self.bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little_endian {
            u16::from_le_bytes(b)
        } else {
            u16::from_be_bytes(b)
        })
    }

    fn u32_at(&self, at: usize) -> Option<u32> {
        let b = self.bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.little_endian {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    }

    fn first_directory(&self) -> Option<usize> {
        self.u32_at(4).map(|at| at as usize)
    }

    /// Where `tag`'s entry is.
    fn entry(&self, directory: Option<usize>, tag: u16) -> Option<usize> {
        let directory = directory?;
        let entries = usize::from(self.u16_at(directory)?);
        (0..entries)
            .map(|i| directory + 2 + 12 * i)
            .find(|&at| self.u16_at(at) == Some(tag))
    }

    fn value(&self, directory: Option<usize>, tag: u16) -> Option<u32> {
        self.u32_at(self.entry(directory, tag)? + 8)
    }

    /// Text of up to four bytes sits in the entry itself.
    fn text(&self, directory: Option<usize>, tag: u16) -> Option<String> {
        let entry = self.entry(directory, tag)?;
        let len = self.u32_at(entry + 4)? as usize;
        let at = if len <= 4 {
            entry + 8
        } else {
            self.u32_at(entry + 8)? as usize
        };
        let text = self
            .bytes
            .get(at..at.checked_add(len.min(Self::LONGEST_TEXT))?)?;
        let text = text.split(|b| *b == 0).next().unwrap_or_default();
        Some(String::from_utf8_lossy(text).trim().to_owned())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An EXIF block naming the camera and the date.
    pub fn exif(make: &str, model: &str, taken: &str) -> Vec<u8> {
        const HEADER: usize = 8;
        const MAIN: usize = 2 + 3 * 12 + 4;
        const EXIF_DIRECTORY: usize = 2 + 12 + 4;
        let mut tiff = b"II*\0\x08\0\0\0".to_vec();
        let mut texts: Vec<u8> = Vec::new();
        let mut entry = |tag: u16, text: &str| {
            let at = HEADER + MAIN + EXIF_DIRECTORY + texts.len();
            let padded = format!("{text}\0\0\0\0");
            texts.extend(padded.as_bytes());
            let mut e = tag.to_le_bytes().to_vec();
            e.extend(2u16.to_le_bytes());
            e.extend((padded.len() as u32).to_le_bytes());
            e.extend((at as u32).to_le_bytes());
            e
        };
        let (make, model, taken) = (
            entry(Tiff::MAKE, make),
            entry(Tiff::MODEL, model),
            entry(Tiff::TAKEN, taken),
        );
        tiff.extend(3u16.to_le_bytes());
        tiff.extend(make);
        tiff.extend(model);
        tiff.extend(Tiff::EXIF_DIRECTORY.to_le_bytes());
        tiff.extend(4u16.to_le_bytes());
        tiff.extend(1u32.to_le_bytes());
        tiff.extend(((HEADER + MAIN) as u32).to_le_bytes());
        tiff.extend([0; 4]);
        tiff.extend(1u16.to_le_bytes());
        tiff.extend(taken);
        tiff.extend([0; 4]);
        tiff.extend(texts);
        [EXIF, &tiff].concat()
    }

    /// A JPEG with that EXIF.
    pub fn jpeg(width: u32, height: u32, exif: &[u8]) -> Vec<u8> {
        let mut jpeg = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(width, height, image::Rgb([90, 120, 200]))
            .write_to(&mut jpeg, image::ImageFormat::Jpeg)
            .unwrap();
        let mut jpeg = jpeg.into_inner();
        let mut app1 = vec![0xff, 0xe1];
        app1.extend((exif.len() as u16 + 2).to_be_bytes());
        app1.extend(exif);
        jpeg.splice(2..2, app1);
        jpeg
    }

    const JUNE_15: WallClock = WallClock {
        year: 2024,
        month: 6,
        day: 15,
        hour: 14,
        minute: 3,
        second: 22,
    };

    #[test]
    fn a_jpeg_names_its_camera_date_and_size() {
        let exif = exif("Apple", "iPhone 15 Pro", "2024:06:15 14:03:22");
        assert_eq!(
            read(&jpeg(64, 48, &exif)).unwrap(),
            Photo {
                camera: "Apple iPhone 15 Pro".into(),
                taken: Some(JUNE_15),
                width: 64,
                height: 48,
            }
        );
    }

    /// A HEIC file's tile, photo and thumbnail sizes, then `exif`.
    fn heic(exif: &[u8]) -> Vec<u8> {
        let ispe = |w: u32, h: u32| [PICTURE_SIZE, &w.to_be_bytes(), &h.to_be_bytes()].concat();
        [
            b"\0\0\0\x18ftypheic".to_vec(),
            ispe(512, 512),
            ispe(4032, 3024),
            ispe(320, 240),
            exif.to_vec(),
        ]
        .concat()
    }

    #[test]
    fn a_heif_photo_is_as_big_as_its_largest_picture() {
        let got = read(&heic(&[])).unwrap();
        assert_eq!((got.width, got.height), (4032, 3024));
        assert_eq!((got.camera.as_str(), got.taken), ("", None));
    }

    #[test]
    fn heif_exif_is_found_with_and_without_its_name() {
        let named = exif("Apple", "iPhone 15 Pro", "2024:06:15 14:03:22");
        let unnamed = [&[0; 4], named.strip_prefix(EXIF).unwrap()].concat();
        for exif in [named, unnamed] {
            let got = read(&heic(&exif)).unwrap();
            assert_eq!(got.camera, "Apple iPhone 15 Pro");
            assert_eq!(got.taken, Some(JUNE_15));
        }
    }

    #[test]
    fn an_image_without_exif_has_only_a_size() {
        let mut png = Cursor::new(Vec::new());
        image::RgbImage::new(30, 20)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let got = read(png.get_ref()).unwrap();
        assert_eq!(
            got,
            Photo {
                width: 30,
                height: 20,
                ..Photo::default()
            }
        );
        assert_eq!(read(b"not an image"), None);
    }

    #[test]
    fn a_maker_in_the_model_is_not_said_twice() {
        assert_eq!(camera("Canon", "Canon EOS R6"), "Canon EOS R6");
        assert_eq!(camera("NIKON CORPORATION", "NIKON D750"), "NIKON D750");
        assert_eq!(camera("SONY", "ILCE-7M3"), "SONY ILCE-7M3");
        assert_eq!(camera("", ""), "");
    }

    #[test]
    fn a_clock_never_set_is_no_date() {
        for unset in ["0000:00:00 00:00:00", "    :  :     :  :  ", "", "2024:06"] {
            assert_eq!(WallClock::parse(unset), None, "{unset:?}");
        }
    }

    #[test]
    fn exif_cut_short_anywhere_does_not_panic() {
        let whole = exif("Apple", "iPhone 15 Pro", "2024:06:15 14:03:22");
        for end in 0..whole.len() {
            described(&whole[..end]);
        }
        let points_past_the_end = b"II*\0\xff\xff\xff\xff";
        assert_eq!(described(points_past_the_end), Photo::default());
    }
}
