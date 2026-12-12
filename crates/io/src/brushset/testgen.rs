//! Procreate brush files for tests, here and in the crates that import them: a `Brush.archive`
//! written the way `NSKeyedArchiver` writes it, and the `.brush` / `.brushset` archives around it.

use photocraft_codecs::ChannelLayout;
use photocraft_format::zip::ZipWriter;

/// One setting of a brush, as `Brush.archive` stores it.
#[derive(Clone, Debug)]
pub enum Setting {
    /// A number (a real; the archive keeps integers and reals alike).
    Num(f64),
    Flag(bool),
    /// A string the archive keeps as an object: a brush's name, or one of Procreate's own images
    /// (`"$null"` for none).
    Text(String),
    /// A response curve's control points.
    Curve(Vec<[f32; 2]>),
}

/// A brush, as a `.brush` file or inside a `.brushset`.
#[derive(Clone, Debug, Default)]
pub struct Brush {
    pub settings: Vec<(&'static str, Setting)>,
    /// Its `Shape.png`: white paints.
    pub shape: Option<Vec<u8>>,
    /// Its `Grain.png`.
    pub grain: Option<Vec<u8>>,
    /// The second brush of a combined brush (`Sub01/`).
    pub second: Option<Box<Brush>>,
}

impl Brush {
    pub fn new(settings: &[(&'static str, Setting)]) -> Self {
        Self { settings: settings.to_vec(), ..Default::default() }
    }

    pub fn with_shape(mut self, png: Vec<u8>) -> Self {
        self.shape = Some(png);
        self
    }

    pub fn with_grain(mut self, png: Vec<u8>) -> Self {
        self.grain = Some(png);
        self
    }

    pub fn combined(mut self, second: Brush) -> Self {
        self.second = Some(Box::new(second));
        self
    }

    /// This brush as a `.brush` file.
    pub fn file(&self) -> Vec<u8> {
        let mut zip = ZipWriter::new();
        self.members("", &mut zip).unwrap();
        zip.finish().unwrap()
    }

    /// A `.brushset` holding these brushes (a UUID each), listed in this order; its list is XML
    /// when `xml` is set.
    pub fn set(name: &str, brushes: &[(&str, &Brush)], xml: bool) -> Vec<u8> {
        let mut zip = ZipWriter::new();
        let uuids: Vec<&str> = brushes.iter().map(|(uuid, _)| *uuid).collect();
        zip.add("brushset.plist", &set_list(name, &uuids, xml)).unwrap();
        for (uuid, brush) in brushes {
            brush.members(&format!("{uuid}/"), &mut zip).unwrap();
        }
        zip.finish().unwrap()
    }

    /// The brush's files under `folder` (`""` for a `.brush`, `"<UUID>/"` in a set), for a
    /// test that assembles an archive of its own around them.
    pub fn members(&self, folder: &str, zip: &mut ZipWriter) -> Result<(), photocraft_format::FormatError> {
        zip.add(&format!("{folder}Brush.archive"), &archive(&self.settings))?;
        if let Some(png) = &self.shape {
            zip.add(&format!("{folder}Shape.png"), png)?;
        }
        if let Some(png) = &self.grain {
            zip.add(&format!("{folder}Grain.png"), png)?;
        }
        if let Some(second) = &self.second {
            second.members(&format!("{folder}Sub01/"), zip)?;
        }
        Ok(())
    }
}

/// `Brush.archive`: the settings as `NSKeyedArchiver` writes them (`"$null"` first, the root
/// behind it; every value, key and name an object of the table).
pub fn archive(settings: &[(&str, Setting)]) -> Vec<u8> {
    let mut t = Table::default();
    let _null = t.string("$null");
    let _root_slot = t.add(W::Null);
    let mut root = Vec::new();
    for (key, setting) in settings {
        let value = match setting {
            Setting::Num(v) => t.add(W::Real(*v)),
            Setting::Flag(v) => t.add(W::Bool(*v)),
            Setting::Text(s) => t.string(s),
            Setting::Curve(points) => {
                let items = points.iter().map(|[x, y]| t.string(&format!("{{{x:.6}, {y:.6}}}"))).collect();
                let (key, class_key) = (t.string("NS.objects"), t.string("$class"));
                let items = t.add(W::Array(items));
                let class = t.class(&["NSMutableArray", "NSArray", "NSObject"]);
                let list = t.add(W::Dict(vec![(key, items), (class_key, class)]));
                let (key, class_key) = (t.string("points"), t.string("$class"));
                let class = t.class(&["ValkyrieMagnitudinalCurve", "NSObject"]);
                t.add(W::Dict(vec![(key, list), (class_key, class)]))
            }
        };
        let key = t.string(key);
        root.push((key, value));
    }
    let class = t.class(&["SilicaBrush", "ValkyrieBrush", "NSObject"]);
    let class_key = t.string("$class");
    root.push((class_key, class));
    // The archive's own dictionary: the format, the root, and the table of every object,
    // itself included.
    let (key, version) = (t.string("$version"), t.add(W::Int(100_000)));
    let (archiver_key, archiver) = (t.string("$archiver"), t.string("NSKeyedArchiver"));
    let top_key = t.string("$top");
    let root_key = t.string("root");
    let top = t.add(W::Dict(vec![(root_key, W::Uid(1))]));
    let objects_key = t.string("$objects");
    let listed = (t.0.len() + 2) as u64;
    let objects = t.add(W::Array((0..listed).map(W::Uid).collect()));
    t.0[1] = W::Dict(root);
    let top_object = t.add(W::Dict(vec![(key, version), (archiver_key, archiver), (top_key, top), (objects_key, objects)]));
    encode(&t.0, uid(&top_object))
}

/// An 8-bit PNG.
pub fn png(width: u32, height: u32, layout: ChannelLayout, pixels: Vec<u8>) -> Vec<u8> {
    let img = photocraft_codecs::Image::from_u8(width, height, layout, pixels).unwrap();
    photocraft_codecs::encode(&img, photocraft_codecs::Format::Png, &Default::default()).unwrap()
}

/// A shape white on transparent: opaque in the middle half, transparent elsewhere.
pub fn stamp_png(width: u32, height: u32) -> Vec<u8> {
    let mut px = vec![0u8; (width * height * 4) as usize];
    for y in height / 4..height * 3 / 4 {
        for x in width / 4..width * 3 / 4 {
            let i = (y * width + x) as usize * 4;
            px[i..i + 4].copy_from_slice(&[255; 4]);
        }
    }
    png(width, height, ChannelLayout::Rgba, px)
}

/// A grain: a gray checkerboard of 8 px squares.
pub fn grain_png(width: u32, height: u32) -> Vec<u8> {
    let px = (0..width * height).map(|i| if ((i % width) / 8 + (i / width) / 8).is_multiple_of(2) { 255 } else { 64 }).collect();
    png(width, height, ChannelLayout::Gray, px)
}

/// The `brushset.plist` of a set: its name and the UUIDs of its brushes, as a binary property
/// list, or as XML when `xml` is set.
pub fn set_list(name: &str, uuids: &[&str], xml: bool) -> Vec<u8> {
    if xml {
        let list = uuids.iter().map(|u| format!("<string>{u}</string>")).collect::<String>();
        return format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>name</key><string>{name}</string><key>brushes</key><array>{list}</array></dict></plist>"
        )
        .into_bytes();
    }
    let mut t = Table::default();
    let name_key = t.string("name");
    let name = t.string(name);
    let brushes_key = t.string("brushes");
    let items = uuids.iter().map(|u| t.string(u)).collect();
    let list = t.add(W::Array(items));
    let top = t.add(W::Dict(vec![(name_key, name), (brushes_key, list)]));
    encode(&t.0, uid(&top))
}

/// A binary property list from object bodies laid out by hand, so a test can exercise what
/// [`archive`] doesn't write; references are one byte, offsets as wide as they need to be.
pub fn raw_plist(objects: &[Vec<u8>], top: usize) -> Vec<u8> {
    encode_raw(objects, top, None, 1)
}

/// [`raw_plist`] with the reference and offset widths chosen apart (1, 2, 4 or 8 bytes).
pub fn raw_plist_wide(objects: &[Vec<u8>], top: usize, offset_width: usize, ref_width: usize) -> Vec<u8> {
    encode_raw(objects, top, Some(offset_width), ref_width)
}

/// The body of a UTF-16 string, for [`raw_plist`].
pub fn utf16_body(units: &[u16]) -> Vec<u8> {
    let mut out = sized(0x6, units.len());
    out.extend(units.iter().flat_map(|u| u.to_be_bytes()));
    out
}

// ------------------------------------------------------------------ the writer

/// A value as it's written: a dictionary's keys and an archive's references name objects of the
/// table it's laid out in.
#[derive(Clone, Debug)]
enum W {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Str(String),
    /// A reference of a keyed archive: an index into its `$objects`.
    Uid(u64),
    Array(Vec<W>),
    Dict(Vec<(W, W)>),
}

#[derive(Default)]
struct Table(Vec<W>);

impl Table {
    fn add(&mut self, v: W) -> W {
        self.0.push(v);
        W::Uid((self.0.len() - 1) as u64)
    }
    fn string(&mut self, s: &str) -> W {
        self.add(W::Str(s.to_string()))
    }
    /// A class object: its name and the chain it inherits from.
    fn class(&mut self, chain: &[&str]) -> W {
        let names = chain.iter().map(|n| self.string(n)).collect();
        let (name_key, name) = (self.string("$classname"), self.add(W::Str(chain[0].to_string())));
        let (classes_key, classes) = (self.string("$classes"), self.add(W::Array(names)));
        self.add(W::Dict(vec![(name_key, name), (classes_key, classes)]))
    }
}

fn uid(v: &W) -> u64 {
    let W::Uid(i) = v else { panic!("only an object can be the top of a property list: {v:?}") };
    *i
}

fn encode(objects: &[W], top: u64) -> Vec<u8> {
    let bodies: Vec<Vec<u8>> = objects.iter().map(|o| body(o, 1)).collect();
    encode_raw(&bodies, top as usize, None, 1)
}

/// `offset_width` chosen by the caller, else as narrow as the table allows.
fn encode_raw(objects: &[Vec<u8>], top: usize, offset_width: Option<usize>, ref_width: usize) -> Vec<u8> {
    let mut out = b"bplist00".to_vec();
    let offsets: Vec<usize> = objects
        .iter()
        .map(|b| {
            let at = out.len();
            out.extend_from_slice(b);
            at
        })
        .collect();
    let table = out.len();
    let offset_width = offset_width.unwrap_or(if table < 0x100 {
        1
    } else if table < 0x1_0000 {
        2
    } else {
        4
    });
    for at in &offsets {
        out.extend_from_slice(&at.to_be_bytes()[8 - offset_width..]);
    }
    out.extend_from_slice(&[0; 6]);
    out.push(offset_width as u8);
    out.push(ref_width as u8);
    out.extend_from_slice(&(objects.len() as u64).to_be_bytes());
    out.extend_from_slice(&(top as u64).to_be_bytes());
    out.extend_from_slice(&(table as u64).to_be_bytes());
    out
}

/// A marker of kind `kind` for `len` bytes or items: in its low nibble below 15, else as an
/// integer of its own behind it.
fn sized(kind: u8, len: usize) -> Vec<u8> {
    if len < 15 {
        return vec![kind << 4 | len as u8];
    }
    let bytes = len.to_be_bytes();
    let n: usize = if len < 0x100 {
        1
    } else if len < 0x1_0000 {
        2
    } else {
        4
    };
    let mut out = vec![kind << 4 | 0x0F, 0x10 | (n.trailing_zeros() as u8)];
    out.extend_from_slice(&bytes[8 - n..]);
    out
}

fn body(v: &W, ref_width: usize) -> Vec<u8> {
    match v {
        W::Null => vec![0x00],
        W::Bool(v) => vec![if *v { 0x09 } else { 0x08 }],
        W::Int(v) => {
            let bytes = v.to_be_bytes();
            let n: usize = if *v >= -0x80 && *v < 0x80 {
                1
            } else if *v >= -0x8000 && *v < 0x8000 {
                2
            } else if i32::try_from(*v).is_ok() {
                4
            } else {
                8
            };
            let mut out = vec![0x10 | (n.trailing_zeros() as u8)];
            out.extend_from_slice(&bytes[8 - n..]);
            out
        }
        W::Real(v) => {
            let mut out = vec![0x23];
            out.extend_from_slice(&v.to_be_bytes());
            out
        }
        // An ASCII string carries the ASCII marker, as Apple's writer tells them apart.
        W::Str(s) => {
            let mut out = sized(if s.is_ascii() { 0x5 } else { 0x7 }, s.len());
            out.extend_from_slice(s.as_bytes());
            out
        }
        // A reference of one byte, as Apple writes it up to 255.
        W::Uid(i) => vec![0x80, u8::try_from(*i).unwrap()],
        W::Array(items) => {
            let mut out = sized(0xA, items.len());
            for item in items {
                out.extend_from_slice(&reference(item, ref_width));
            }
            out
        }
        // A dictionary holds its key references, then its value references.
        W::Dict(pairs) => {
            let mut out = sized(0xD, pairs.len());
            for (key, _) in pairs {
                out.extend_from_slice(&reference(key, ref_width));
            }
            for (_, value) in pairs {
                out.extend_from_slice(&reference(value, ref_width));
            }
            out
        }
    }
}

fn reference(v: &W, ref_width: usize) -> Vec<u8> {
    uid(v).to_be_bytes()[8 - ref_width..].to_vec()
}
