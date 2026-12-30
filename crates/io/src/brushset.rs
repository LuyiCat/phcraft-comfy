//! Procreate brushes (`.brush`, `.brushset`) → brush presets.
//!
//! Both files are ZIP archives. A `.brush` holds one brush: `Brush.archive`, a binary property
//! list written by `NSKeyedArchiver` (root class `SilicaBrush`), its shape `Shape.png` and
//! grain `Grain.png` (white paints), and for a combined brush the second brush under `Sub01/`.
//! A `.brushset` keeps its brushes as `<UUID>/` folders in the same layout, listed in
//! `brushset.plist`. Settings map onto [`BrushSettings`]; what has no equivalent goes to
//! [`AbrImport::warnings`] instead of being dropped silently. A brush may only name one of
//! Procreate's own images (`bundledShapePath`, `bundledGrainPath`): those aren't in the file
//! and aren't ours to ship, so a round tip or a procedural texture stands in, with a warning.
//!
//! Key names and ranges follow the public third-party decoders of the format. What they leave
//! undocumented is approximated and marked here: the pixel size behind `maxSize`
//! ([`SIZE_UNIT_PX`]) and how far a grain reaches on the canvas.

use std::collections::BTreeSet;

use photocraft_codecs::ChannelLayout;
use photocraft_color::BlendMode;
use photocraft_format::zip::{Entry, ZipReader};
use photocraft_paint::{
    BrushPreset, BrushSettings, ColorDynamics, Control, DualBrush, Dynamic, GrayTile, MAX_BRUSH_SIZE, MaskMode, Pattern, PatternStyle, ResponseCurve,
    Scattering, ShapeDynamics, Smoothing, TipShape, Transfer,
};

use crate::abr_map::{AbrImport, fit};

/// Pixels behind a brush's full size: Procreate's sizes are relative to the canvas and its
/// file doesn't say how, so this only puts typical brushes in a sensible range.
pub const SIZE_UNIT_PX: f64 = 500.0;
/// Largest size a brush imports with. Texture and inking brushes save their slider near a
/// maximum far past a canvas; the size slider still goes up to [`MAX_BRUSH_SIZE`].
const MAX_IMPORTED_SIZE: f32 = 250.0;
/// Largest edge of an imported shape: Procreate saves 2048 px squares, more than a stamp needs.
pub const MAX_SHAPE_EDGE: u32 = 1024;
/// Largest edge of an imported grain.
pub const MAX_GRAIN_EDGE: u32 = 512;
/// Largest archive member read (a 2048² 16-bit image is some 8 MiB).
const MAX_MEMBER_BYTES: usize = 64 << 20;
/// Largest property list read.
const MAX_PLIST_BYTES: usize = 8 << 20;
/// Most objects one property list may hold.
const MAX_OBJECTS: usize = 65_536;
/// Deepest nesting of property list values.
const MAX_DEPTH: usize = 64;

/// Read a `.brush` or `.brushset` file into the presets of group `group` (usually the file
/// name), in the file's own order. The result is the `.abr` reader's, so both import the same
/// way; `version` is the settings version the first brush was saved with (2 for Procreate 5).
/// A brush that can't be read is skipped and reported.
pub fn read_brushset(bytes: &[u8], group: &str) -> Result<AbrImport, String> {
    read_brushset_with(bytes, group, &photocraft_raster::Interrupt::NONE)
}

/// [`read_brushset`] that checks `ctl` before each brush (and reports progress): a cancelled
/// import fails with "cancelled".
pub fn read_brushset_with(bytes: &[u8], group: &str, ctl: &photocraft_raster::Interrupt) -> Result<AbrImport, String> {
    let zip = ZipReader::new(bytes).map_err(|e| format!("not a Procreate brush file (.brush or .brushset): {}", zip_error(e)))?;
    let folders = brush_folders(&zip)?;
    if folders.is_empty() {
        return Err("not a Procreate brush file: the archive holds no Brush.archive".into());
    }
    let mut notes = Notes::default();
    let mut out = AbrImport::default();
    let total = folders.len() as f32;
    for (i, folder) in folders.iter().enumerate() {
        ctl.check().map_err(|_| "cancelled".to_string())?;
        ctl.progress(i as f32 / total);
        match read_one(&zip, folder, group, i + 1, &mut notes) {
            Ok((preset, version)) => {
                if out.presets.is_empty() {
                    out.version = version;
                }
                out.presets.push(preset);
            }
            Err(e) => notes.skipped.push(format!("brush {} of the file can't be read ({e}); skipped", i + 1)),
        }
    }
    if out.presets.is_empty() {
        return Err(format!("not a readable Procreate brush file: {}", notes.skipped.first().map(String::as_str).unwrap_or("no brushes")));
    }
    out.warnings = notes.finish();
    ctl.progress(1.0);
    Ok(out)
}

/// A zip error without the bundle wording of `FormatError`'s display.
fn zip_error(e: photocraft_format::FormatError) -> String {
    let text = e.to_string();
    [("corrupt .pcraft bundle: ", ""), ("unsupported .pcraft feature: ", "unsupported archive feature: ")]
        .into_iter()
        .find_map(|(from, to)| text.strip_prefix(from).map(|rest| format!("{to}{rest}")))
        .unwrap_or(text)
}

// ------------------------------------------------------------------ the archive

/// The brushes of an archive as the folder their files sit in: `""` for a `.brush`,
/// `<UUID>/` in a `.brushset`. `brushset.plist` gives the order; brushes it doesn't list follow
/// in archive order.
fn brush_folders(zip: &ZipReader) -> Result<Vec<String>, String> {
    let mut listed: Option<Vec<String>> = None;
    let mut folders: Vec<String> = Vec::new();
    for entry in &zip.entries {
        if junk(&entry.name) {
            continue;
        }
        if let Some(base) = entry.name.strip_suffix("brushset.plist") {
            if listed.is_none() {
                listed = Some(set_brushes(zip, entry, base)?);
            }
        } else if let Some(path) = entry.name.strip_suffix("Brush.archive")
            && brush_folder(path).is_some()
            && !folders.iter().any(|f| f == path)
        {
            folders.push(path.to_string());
        }
    }
    match listed {
        Some(order) => {
            let mut sorted: Vec<String> = order.into_iter().filter(|f| folders.contains(f)).collect();
            let unlisted: Vec<String> = folders.iter().filter(|f| !sorted.contains(f)).cloned().collect();
            sorted.extend(unlisted);
            Ok(sorted)
        }
        None => Ok(folders),
    }
}

/// `__MACOSX/` resource forks Finder adds to a zip.
fn junk(name: &str) -> bool {
    name.starts_with("__MACOSX/") || name.contains("/._") || name.starts_with("._")
}

/// The brush folder a path in front of `Brush.archive` names; `None` for Procreate's factory
/// copy (`Reset/`) and for `Sub01/`, the second brush of a combined brush.
fn brush_folder(path: &str) -> Option<&str> {
    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    (last != "Reset" && !(last.starts_with("Sub") && last[3..].bytes().all(|b| b.is_ascii_digit()))).then_some(path)
}

/// The brush folders `brushset.plist` lists, under `base`.
fn set_brushes(zip: &ZipReader, entry: &Entry, base: &str) -> Result<Vec<String>, String> {
    let bytes = zip.read(entry, MAX_PLIST_BYTES).map_err(|e| format!("brushset.plist: {}", zip_error(e)))?;
    let plist = Plist::parse(&bytes).map_err(|e| format!("brushset.plist: {e}"))?;
    // A list without the brushes names none; the archive's own folders then give the order.
    let listed = plist.root().map_err(|e| format!("brushset.plist: {e}"))?.clone();
    Ok(match plist.get(&listed, "brushes") {
        Some(list) => plist.items(list).iter().filter_map(|i| i.as_str()).map(|uuid| format!("{base}{uuid}/")).collect(),
        None => Vec::new(),
    })
}

/// One brush of the archive: its preset and settings version.
fn read_one(zip: &ZipReader, folder: &str, group: &str, index: usize, notes: &mut Notes) -> Result<(BrushPreset, u16), String> {
    let bytes = member(zip, &format!("{folder}Brush.archive"))?.ok_or_else(|| "Brush.archive is missing".to_string())?;
    let a = Archive::parse(&bytes)?;
    let name = a.text("name").map(str::trim).filter(|n| !n.is_empty()).unwrap_or("").to_string();
    let shape = paint_image(zip, folder, "Shape", a.flag("shapeInverted"), MAX_SHAPE_EDGE)?;
    let grain = paint_image(zip, folder, "Grain", a.flag("textureInverted"), MAX_GRAIN_EDGE)?;
    let second = read_second(zip, folder)?;
    let brush = map(&a, shape, grain, second.as_ref(), notes);
    let name = if name.is_empty() { format!("Brush {index}") } else { name };
    let version = a.num("version").map_or(0, |v| v.clamp(0.0, f64::from(u16::MAX)) as u16);
    Ok((BrushPreset { name, brush, builtin: false, group: group.to_string(), folder: Vec::new(), captures: Default::default() }, version))
}

/// An archive member, `None` when the archive has none of that name.
fn member(zip: &ZipReader, name: &str) -> Result<Option<Vec<u8>>, String> {
    match zip.find(name) {
        Some(entry) => zip.read(entry, MAX_MEMBER_BYTES).map(Some).map_err(|e| format!("`{name}`: {}", zip_error(e))),
        None => Ok(None),
    }
}

/// The image entry named `<folder><stem>.<ext>`, the one Procreate uses being `.png`.
fn image_entry<'z>(zip: &'z ZipReader, folder: &str, stem: &str) -> Option<&'z Entry> {
    zip.find(&format!("{folder}{stem}.png")).or_else(|| {
        zip.entries.iter().find(|e| {
            e.name.strip_prefix(folder).is_some_and(|rest| {
                !rest.contains('/')
                    && rest.rsplit_once('.').is_some_and(|(s, ext)| s.eq_ignore_ascii_case(stem) && matches!(ext, "jpg" | "jpeg" | "tif" | "tiff"))
            })
        })
    })
}

/// The paint of a brush's `Shape` or `Grain` image: luminance × alpha, as Procreate saves
/// shapes white on transparent; inverted where the brush asks; downsampled to `max_edge`.
fn paint_image(zip: &ZipReader, folder: &str, stem: &str, invert: bool, max_edge: u32) -> Result<Option<GrayTile>, String> {
    let Some(entry) = image_entry(zip, folder, stem) else { return Ok(None) };
    let name = &entry.name;
    let bytes = zip.read(entry, MAX_MEMBER_BYTES).map_err(|e| format!("`{name}`: {}", zip_error(e)))?;
    let (w, h, mut v) = decode_paint(&bytes).map_err(|e| format!("`{name}`: {e}"))?;
    if invert {
        v.iter_mut().for_each(|x| *x = 1.0 - *x);
    }
    let (w, h, v) = fit(w, h, v, max_edge);
    let data = v.iter().map(|x| (x.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16).collect();
    Ok(Some(GrayTile { width: w, height: h, data }))
}

/// A shape or grain image as paint (0..1 per pixel).
fn decode_paint(bytes: &[u8]) -> Result<(u32, u32, Vec<f32>), String> {
    let img = photocraft_codecs::decode(bytes).map_err(|e| e.to_string())?;
    let img = match img.layout() {
        ChannelLayout::Gray | ChannelLayout::GrayA | ChannelLayout::Rgb | ChannelLayout::Rgba => img,
        _ => img.convert(ChannelLayout::Gray, img.sample_type()),
    };
    let (layout, px) = (img.layout(), img.to_normalized());
    let v = px
        .chunks_exact(layout.channels())
        .map(|p| match layout {
            ChannelLayout::Gray => p[0],
            ChannelLayout::GrayA => p[0] * p[1],
            ChannelLayout::Rgb => photocraft_color::blend::lum([p[0], p[1], p[2]]),
            _ => photocraft_color::blend::lum([p[0], p[1], p[2]]) * p[3],
        })
        .collect();
    Ok((img.width(), img.height(), v))
}

/// The second brush of a combined brush (`Sub01/`): the tip the first is masked with.
struct SecondBrush {
    tip: TipShape,
    size: f32,
    hardness: f32,
    roundness: f32,
    angle: f32,
    spacing: f32,
    scatter: f32,
}

fn read_second(zip: &ZipReader, folder: &str) -> Result<Option<SecondBrush>, String> {
    let sub = format!("{folder}Sub01/");
    let Some(bytes) = member(zip, &format!("{sub}Brush.archive"))? else { return Ok(None) };
    let a = Archive::parse(&bytes)?;
    let shape = paint_image(zip, &sub, "Shape", a.flag("shapeInverted"), MAX_SHAPE_EDGE)?;
    let bundled = a.text("bundledShapePath").unwrap_or("");
    let hardness = if shape.is_some() { 1.0 } else { bundled_hardness(bundled) };
    let oval = shape.is_none() && bundled.to_ascii_lowercase().contains("oval");
    Ok(Some(SecondBrush {
        tip: match shape {
            Some(tile) => TipShape::Sampled(tile),
            None => TipShape::Round,
        },
        size: size_px(&a).0.clamp(1.0, MAX_BRUSH_SIZE),
        hardness,
        roundness: a.unit("shapeRoundness", 1.0).max(0.01) * if oval { 0.55 } else { 1.0 },
        angle: tip_angle(&a),
        spacing: spacing(&a),
        scatter: jitter_fraction(a.num("plotJitter")).max(jitter_fraction(a.num("plotJitterLongitudinal"))),
    }))
}

/// What the brushes of one file need that isn't kept, collected over the file so each is
/// reported once.
#[derive(Default)]
struct Notes {
    /// Brushes that draw with a shape of Procreate's own, and the images named.
    shape_stand_ins: usize,
    shapes: BTreeSet<String>,
    grain_stand_ins: usize,
    grains: BTreeSet<String>,
    unmapped: BTreeSet<&'static str>,
    other: BTreeSet<String>,
    skipped: Vec<String>,
}

impl Notes {
    fn finish(self) -> Vec<String> {
        let mut out = Vec::new();
        if self.shape_stand_ins > 0 {
            out.push(format!(
                "{} with Procreate's own shape images, which aren't part of the file ({}); a round tip of a similar hardness stands in",
                brushes(self.shape_stand_ins, "draws", "draw"),
                named(&self.shapes)
            ));
        }
        if self.grain_stand_ins > 0 {
            out.push(format!(
                "{} Procreate's own grain images, which aren't part of the file ({}); a procedural texture stands in",
                brushes(self.grain_stand_ins, "uses", "use"),
                named(&self.grains)
            ));
        }
        if !self.unmapped.is_empty() {
            out.push(format!("settings without an equivalent here were left out: {}", self.unmapped.into_iter().collect::<Vec<_>>().join(", ")));
        }
        out.extend(self.other);
        out.extend(self.skipped);
        out
    }
}

/// "1 brush draws" / "3 brushes draw".
fn brushes(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 brush {one}") } else { format!("{n} brushes {many}") }
}

/// Up to four names, "…" when there are more.
fn named(set: &BTreeSet<String>) -> String {
    let mut names: Vec<&str> = set.iter().take(4).map(String::as_str).collect();
    if set.len() > 4 {
        names.push("…");
    }
    names.join(", ")
}

// ------------------------------------------------------------------ settings → BrushSettings

/// A brush's settings as [`BrushSettings`]. `shape` is its `Shape.png` (`None` when it names
/// one of Procreate's own), `grain` its `Grain.png`, `second` the other brush of a combined one.
fn map(a: &Archive, shape: Option<GrayTile>, grain: Option<GrayTile>, second: Option<&SecondBrush>, notes: &mut Notes) -> BrushSettings {
    let mut b = BrushSettings { pressure_size: false, pressure_opacity: false, ..Default::default() };
    tip(a, shape, &mut b, notes);
    let (current, max) = size_px(a);
    b.size = current.clamp(1.0, MAX_IMPORTED_SIZE);
    b.spacing = spacing(a);
    // A stamp brush drops single stamps rather than a continuous stroke.
    if a.flag("stamp") {
        b.spacing = b.spacing.max(1.0);
    }
    let (min, max_o, paint) = (a.unit("minOpacity", 0.0), a.unit("maxOpacity", 1.0), a.unit("paintOpacity", 1.0));
    b.opacity = (min + paint * (max_o - min)).clamp(0.01, 1.0);
    b.flow = a.unit("dynamicsGlazedFlow", 1.0);
    blend(a, &mut b);
    b.wet_edges = a.unit("wetEdgesAmount", 0.0) > 0.0;
    let amount = a.unit("plotSmoothing", 0.0).max(a.unit("plotMovingAverageStabilization", 0.0));
    b.smoothing = Smoothing { enabled: amount > 0.0, amount, ..Default::default() };
    b.shape_dynamics = shape_dynamics(a);
    b.scattering = scattering(a);
    texture(a, grain, max, &mut b, notes);
    b.dual_brush = second.map(|s| dual(a, s)).unwrap_or_default();
    if second.is_some() {
        notes.other.insert("the second brush of a combined brush is approximated as a Dual Brush tip, without its own grain, dynamics and colour".into());
    }
    b.color_dynamics = colour(a, notes);
    b.transfer = transfer(a);
    unmapped(a, notes);
    b
}

/// The tip: the brush's shape image, or a round one where it only names Procreate's own.
fn tip(a: &Archive, shape: Option<GrayTile>, b: &mut BrushSettings, notes: &mut Notes) {
    let roundness = a.unit("shapeRoundness", 1.0).max(0.01);
    let bundled = a.text("bundledShapePath").unwrap_or("");
    let oval = shape.is_none() && bundled.to_ascii_lowercase().contains("oval");
    match shape {
        Some(tile) => b.tip = TipShape::Sampled(tile).into(),
        None => {
            b.hardness = bundled_hardness(bundled);
            if !bundled.is_empty() {
                notes.shape_stand_ins += 1;
                notes.shapes.insert(bundled.to_string());
            }
        }
    }
    // Of Procreate's own shapes only "Preset-Oval" isn't round.
    b.roundness = roundness * if oval { 0.55 } else { 1.0 };
    b.angle = tip_angle(a);
    // A rotation of −100 % follows the stroke backwards.
    if a.num("shapeRotation").is_some_and(|r| r <= -0.5) && angle(a).control == Control::Direction {
        b.angle = (b.angle + 180.0) % 360.0;
    }
}

/// The hardness of the round tip standing in for a shape of Procreate's own (a hard one when it
/// names none: that's Procreate's default).
fn bundled_hardness(bundled: &str) -> f32 {
    let name = bundled.to_ascii_lowercase();
    if bundled.is_empty() || name.contains("hard") || name.contains("point") || name.contains("oval") {
        1.0
    } else if name.contains("soft") {
        0.0
    } else if name.contains("medium") {
        0.5
    } else {
        0.75
    }
}

fn tip_angle(a: &Archive) -> f32 {
    (a.num("shapeAngle").unwrap_or(0.0).to_degrees() as f32).rem_euclid(360.0)
}

/// A brush's size in pixels (what its saved slider position gives) and its full size.
fn size_px(a: &Archive) -> (f32, f32) {
    let max = a.num("maxSize").unwrap_or(1.0).max(1e-6);
    let min = a.num("minSize").unwrap_or(0.0).clamp(0.0, max);
    let current = min + f64::from(a.unit("paintSize", 0.5)) * (max - min);
    ((current * SIZE_UNIT_PX) as f32, (max * SIZE_UNIT_PX) as f32)
}

/// Distance between stamps as a fraction of the size. Procreate stores spacing on a power
/// curve (2 reads as 100 %); 0 is as dense as it gets.
fn spacing(a: &Archive) -> f32 {
    let raw = a.num("plotSpacing").unwrap_or(0.0).max(0.0);
    (0.72943 * raw.powf(0.4558)).max(0.01) as f32
}

/// Shape Dynamics.
fn shape_dynamics(a: &Archive) -> ShapeDynamics {
    let mut sd = ShapeDynamics::default();
    let jitter = a.unit("dynamicsJitterSize", 0.0);
    let (pressure, tilt) = (a.amount("dynamicsPressureSize"), a.unit("dynamicsTiltSize", 0.0));
    sd.size = if pressure > 0.0 {
        Dynamic { jitter, control: Control::PenPressure, minimum: 1.0 - pressure, curve: a.curve("dynamicsPressureSizeCurve"), ..Default::default() }
    } else if tilt > 0.0 {
        Dynamic { jitter, control: Control::PenTilt, minimum: 1.0 - tilt, ..Default::default() }
    } else {
        Dynamic::jitter(jitter)
    };
    sd.angle = angle(a);
    sd.roundness = roundness(a);
    sd.flip_x_jitter = a.flag("shapeFlipXJitter");
    sd.flip_y_jitter = a.flag("shapeFlipYJitter");
    sd.enabled = sd.size.is_active() || sd.angle.is_active() || sd.roundness.is_active() || sd.flip_x_jitter || sd.flip_y_jitter;
    sd
}

/// What turns the tip: the pen's tilt (Procreate's "Azimuth"), its barrel, the stroke's
/// direction, or nothing; plus Scattering's rotation of each stamp.
fn angle(a: &Archive) -> Dynamic {
    let orientation = a.num("shapeOrientation").unwrap_or(1.0) as i64;
    let control = if a.unit("dynamicsTiltAngle", 0.1) > 0.12 || matches!(orientation, 2 | 3) || a.flag("shapeAzimuth") {
        Control::PenTilt
    } else if a.flag("shapeRoll") {
        Control::Rotation
    } else if a.num("shapeRotation").is_some_and(|r| r.abs() >= 0.5) {
        Control::Direction
    } else {
        Control::Off
    };
    // Scatter (0..200 %) turns each stamp at random, 100 % being ±90°.
    Dynamic { jitter: a.unit("shapeScatter", 0.0) / 2.0, control, ..Default::default() }
}

/// Roundness under pressure (its minimum is what Procreate stores) or tilt.
fn roundness(a: &Archive) -> Dynamic {
    let minimum = a.unit("dynamicsPressureShapeRoundnessMinimum", 1.0);
    let tilt = a.unit("dynamicsTiltShapeRoundnessMinimum", 1.0);
    if a.unit("dynamicsPressureShapeRoundness", 1.0) >= 0.999 && minimum < 0.999 {
        Dynamic { control: Control::PenPressure, minimum, curve: a.curve("dynamicsPressureShapeRoundnessCurve"), ..Default::default() }
    } else if tilt < 0.999 {
        Dynamic { control: Control::PenTilt, minimum: tilt, ..Default::default() }
    } else {
        Dynamic::default()
    }
}

/// Scattering.
fn scattering(a: &Archive) -> Scattering {
    let lateral = jitter_fraction(a.num("plotJitter"));
    let longitudinal = jitter_fraction(a.num("plotJitterLongitudinal"));
    let count = (a.num("shapeCount").unwrap_or(0.0625) * 16.0).round().clamp(1.0, 16.0) as u32;
    if lateral.max(longitudinal) <= 0.0 && count == 1 {
        return Scattering::default();
    }
    let count_jitter = a.num("shapeCountJitter").map_or(0.0, |v| v.max(0.0).sqrt());
    Scattering {
        enabled: true,
        scatter: Dynamic::jitter(lateral.max(longitudinal)),
        both_axes: longitudinal > 0.0,
        count,
        count_jitter: Dynamic::jitter(count_jitter as f32),
    }
}

/// Jitter (0..200 %) as a fraction of the radius.
fn jitter_fraction(raw: Option<f64>) -> f32 {
    raw.map_or(0.0, |r| 0.606_919 * r.max(0.0).powf(0.4545)) as f32
}

/// The grain: the brush's grain image, or a procedural texture where it only names one of
/// Procreate's own. A grain reaches a quarter of the brush's full size at `textureScale` 1.
fn texture(a: &Archive, grain: Option<GrayTile>, max_px: f32, b: &mut BrushSettings, notes: &mut Notes) {
    let bundled = a.text("bundledGrainPath").unwrap_or("");
    let blank = bundled.eq_ignore_ascii_case("Brush-Preset-Blank.png");
    let reach = max_px * 0.25 * a.num("textureScale").unwrap_or(1.0).max(0.0).sqrt() as f32;
    let t = &mut b.texture;
    match grain {
        Some(tile) => {
            t.scale = (reach / tile.width.max(1) as f32).max(0.01);
            t.pattern = Pattern::Tile(tile);
        }
        None if !bundled.is_empty() && !blank => {
            t.pattern = Pattern::Procedural { style: grain_style(bundled), size: reach.round().clamp(16.0, 512.0) as u32, seed: seed(bundled) };
            notes.grain_stand_ins += 1;
            notes.grains.insert(bundled.to_string());
        }
        None => return,
    }
    t.enabled = true;
    t.depth = a.unit("grainDepth", 1.0);
    t.invert = a.flag("textureInverted");
    t.brightness = (a.num("textureBrightness").unwrap_or(0.0) / 0.75).clamp(-1.0, 1.0) as f32;
    t.contrast = a.num("textureContrast").unwrap_or(0.0).clamp(-1.0, 1.0) as f32;
    // "Moving" grain goes with every stamp; "Texturised" grain stays put on the canvas.
    t.each_tip = a.num("textureApplication") != Some(1.0) && a.unit("textureMovement", 0.0) < 0.5;
    t.mode = grain_mode(a.num("grainBlendMode").unwrap_or(1.0));
    t.depth_jitter = Dynamic { jitter: a.unit("grainDepthJitter", 0.0), minimum: a.unit("grainDepthMinimum", 0.0), ..Default::default() };
}

/// How a grain combines with the brush's paint.
fn grain_mode(code: f64) -> MaskMode {
    match code as i64 {
        7 => MaskMode::Subtract,
        8 => MaskMode::LinearBurn,
        9 => MaskMode::ColorDodge,
        10 => MaskMode::ColorBurn,
        11 => MaskMode::Overlay,
        19 | 34 => MaskMode::Darken,
        20 => MaskMode::HardMix,
        27 => MaskMode::Height,
        28 => MaskMode::LinearHeight,
        _ => MaskMode::Multiply,
    }
}

/// The procedural texture closest to a grain of Procreate's own, by its name.
fn grain_style(bundled: &str) -> PatternStyle {
    let name = bundled.to_ascii_lowercase();
    if name.contains("canvas") {
        PatternStyle::Canvas
    } else if name.contains("paper") || name.contains("card") {
        PatternStyle::Paper
    } else if name.contains("dot") || name.contains("half") {
        PatternStyle::Dots
    } else {
        PatternStyle::Noise
    }
}

/// A stable seed for a name (FNV-1a).
fn seed(name: &str) -> u32 {
    name.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

/// The second brush of a combined brush as a Dual Brush tip.
fn dual(a: &Archive, s: &SecondBrush) -> DualBrush {
    let mode = match a.num("dualBlendMode").unwrap_or(1.0) as i64 {
        19 | 34 => MaskMode::Darken,
        7 => MaskMode::Subtract,
        _ => MaskMode::Multiply,
    };
    DualBrush {
        enabled: true,
        mode,
        tip: s.tip.clone(),
        size: s.size,
        hardness: s.hardness,
        roundness: s.roundness,
        angle: s.angle,
        spacing: s.spacing,
        scatter: s.scatter,
        ..Default::default()
    }
}

/// Color Dynamics: stamp (per dab) or stroke colour jitter; the secondary colour under pressure.
fn colour(a: &Archive, notes: &mut Notes) -> ColorDynamics {
    let stroke = StrokeJitter {
        hue: a.unit("dynamicsJitterStrokeHue", 0.0),
        saturation: a.unit("dynamicsJitterStrokeSaturation", 0.0),
        brightness: a.unit("dynamicsJitterStrokeLightness", 0.0).max(a.unit("dynamicsJitterStrokeDarkness", 0.0)),
        secondary: a.unit("jitterStrokeSecondary", 0.0),
    };
    let stamp = StrokeJitter {
        hue: a.unit("dynamicsJitterHue", 0.0),
        saturation: a.unit("dynamicsJitterSaturation", 0.0),
        brightness: a.unit("dynamicsJitterLightness", 0.0).max(a.unit("dynamicsJitterDarkness", 0.0)),
        secondary: a.unit("jitterSecondary", 0.0),
    };
    let (j, per_tip) = if stamp.any() {
        if stroke.any() {
            notes.other.insert("a brush jitters its colour per stamp and per stroke; only the per-stamp jitter is kept".into());
        }
        (stamp, true)
    } else if stroke.any() {
        (stroke, false)
    } else {
        return ColorDynamics::default();
    };
    let secondary = a.amount("dynamicsPressureSecondaryColor");
    ColorDynamics {
        enabled: true,
        per_tip,
        // The secondary colour comes in as the pen presses down.
        fg_bg: if secondary > 0.0 {
            Dynamic {
                jitter: j.secondary,
                control: Control::PenPressure,
                curve: scaled_curve(&a.points("dynamicsPressureSecondaryColorCurve"), secondary),
                ..Default::default()
            }
        } else {
            Dynamic::jitter(j.secondary)
        },
        hue_jitter: j.hue,
        saturation_jitter: j.saturation,
        brightness_jitter: j.brightness,
        purity: 0.0,
    }
}

/// Colour jitter as Procreate stores it, per stamp or per stroke.
#[derive(Clone, Copy)]
struct StrokeJitter {
    hue: f32,
    saturation: f32,
    brightness: f32,
    secondary: f32,
}

impl StrokeJitter {
    fn any(&self) -> bool {
        self.hue > 0.0 || self.saturation > 0.0 || self.brightness > 0.0 || self.secondary > 0.0
    }
}

/// A response curve whose output is `k` at full input (linear when the brush has no curve).
fn scaled_curve(points: &[[f32; 2]], k: f32) -> ResponseCurve {
    if points.len() < 2 {
        return ResponseCurve::new(&[[0.0, 0.0], [1.0, k]]);
    }
    ResponseCurve::new(&points.iter().map(|[x, y]| [*x, y * k]).collect::<Vec<_>>())
}

/// Transfer: opacity and flow under pressure, jitter or tilt.
fn transfer(a: &Archive) -> Transfer {
    let mut opacity = Dynamic { jitter: a.unit("dynamicsJitterOpacity", 0.0), ..Default::default() };
    let tilt = a.unit("dynamicsTiltOpacity", 0.0).max(a.unit("dynamicsTiltGradation", 0.0));
    let pressure = a.unit("dynamicsPressureOpacityTransfer", 0.0);
    if pressure > 0.0 {
        opacity.control = Control::PenPressure;
        opacity.minimum = 1.0 - pressure;
        opacity.curve = a.curve("dynamicsPressureTransferModulationCurve");
    } else if tilt > 0.0 {
        opacity.control = Control::PenTilt;
        opacity.minimum = 1.0 - tilt;
    }
    // Bleed thins the paint at light pressure, which here is flow under pressure.
    let flow_by = a.amount("dynamicsPressureOpacity");
    let bleed = a.unit("dynamicsPressureBleed", 0.0);
    let mut flow = Dynamic::default();
    if flow_by.max(bleed) > 0.0 {
        flow.control = Control::PenPressure;
        flow.minimum = 1.0 - flow_by.max(bleed);
        flow.curve = a.curve(if bleed > flow_by { "dynamicsPressureBleedCurve" } else { "dynamicsPressureOpacityCurve" });
    }
    Transfer { enabled: opacity.is_active() || flow.is_active(), opacity, flow, ..Default::default() }
}

/// The brush's blend mode. Newer files keep it in `extendedBlend` (19 there is Darken in
/// older ones); "Behind" paints under what's already there.
fn blend(a: &Archive, b: &mut BrushSettings) {
    let (mode, ext) = (a.num("blendMode").unwrap_or(0.0) as i64, a.num("extendedBlend").unwrap_or(0.0) as i64);
    let code = if ext != 0 { ext } else { mode };
    if code == 18 {
        b.behind = true;
        return;
    }
    b.mode = blend_mode(code).unwrap_or(BlendMode::Normal);
}

fn blend_mode(code: i64) -> Option<BlendMode> {
    Some(match code {
        1 => BlendMode::Multiply,
        2 => BlendMode::Screen,
        3 => BlendMode::LinearDodge,
        4 => BlendMode::Lighten,
        5 => BlendMode::Exclusion,
        6 => BlendMode::Difference,
        7 => BlendMode::Subtract,
        8 => BlendMode::LinearBurn,
        9 => BlendMode::ColorDodge,
        10 => BlendMode::ColorBurn,
        11 => BlendMode::Overlay,
        12 => BlendMode::HardLight,
        13 => BlendMode::Color,
        14 => BlendMode::Luminosity,
        15 => BlendMode::Hue,
        16 => BlendMode::Saturation,
        17 => BlendMode::SoftLight,
        19 | 34 => BlendMode::Darken,
        20 => BlendMode::HardMix,
        21 => BlendMode::VividLight,
        22 => BlendMode::LinearLight,
        23 => BlendMode::PinLight,
        24 => BlendMode::LighterColor,
        25 => BlendMode::DarkerColor,
        26 => BlendMode::Divide,
        _ => return None,
    })
}

/// Settings this brush uses that have no equivalent here, each reported once per file.
fn unmapped(a: &Archive, notes: &mut Notes) {
    let uses = |keys: &[&str]| keys.iter().any(|k| a.num(k).is_some_and(|v| v.abs() > 0.001));
    if uses(&["dynamicsSpeedSize", "dynamicsSpeedOpacity"]) {
        notes.unmapped.insert("speed dynamics");
    }
    if uses(&["dynamicsBlur", "dynamicsFalloff", "burntEdgesAmount"]) {
        notes.unmapped.insert("blur, fall-off and burnt edges");
    }
    if uses(&["dynamicsMix"]) || a.flag("renderingRecursiveMixing") {
        notes.unmapped.insert("wet mix (dilution and load)");
    }
    if uses(&[
        "dynamicsPressureHue",
        "dynamicsPressureSaturation",
        "dynamicsPressureBrightness",
        "dynamicsTiltHue",
        "dynamicsTiltSaturation",
        "dynamicsTiltBrightness",
        "dynamicsTiltSecondaryColor",
    ]) {
        notes.unmapped.insert("colour shifting with pressure or tilt");
    }
    // Taper thins the ends of a stroke under pressure (Apple Pencil) or by touch; the
    // touch sizes serve both when linked.
    let taper = |size: &str, opacity: &str| {
        a.unit("pencilTaperStartLength", 0.0) + a.unit("pencilTaperEndLength", 0.0) + a.unit("taperStartLength", 0.0) + a.unit("taperEndLength", 0.0) > 0.0
            && (a.unit(size, 0.0) > 0.0 || a.unit(opacity, 0.0) > 0.0)
    };
    let touch = taper("taperSize", "taperOpacity");
    let pencil = taper(
        if a.flag("pencilTaperSizeLinked") { "taperSize" } else { "pencilTaperSize" },
        if a.flag("pencilTaperSizeLinked") { "taperOpacity" } else { "pencilTaperOpacity" },
    );
    if touch || pencil {
        notes.unmapped.insert("taper (stroke ends thinning)");
    }
}

// ------------------------------------------------------------------ keyed archives

/// A keyed archive: the settings object of a `Brush.archive`, the archive's `$objects` (what
/// its references name) and the property list they sit in.
struct Archive {
    plist: Plist,
    /// `$objects`: what a reference (a UID) names.
    objects: Vec<PValue>,
    /// `$top.root`.
    root: PValue,
}

impl Archive {
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let plist = Plist::parse(bytes).map_err(|e| format!("Brush.archive: {e}"))?;
        let no_archive = || "Brush.archive: not a keyed archive (no settings object)".to_string();
        let top = plist.root().ok().and_then(|top| plist.get(top, "$top"));
        let objects: Vec<PValue> =
            plist.root().ok().and_then(|top| plist.get(top, "$objects")).map(|o| plist.items(o).into_iter().cloned().collect()).ok_or_else(no_archive)?;
        // NSKeyedArchiver puts "$null" first and the root behind it.
        let root = match top.and_then(|top| plist.get(top, "root")) {
            Some(PValue::Uid(i)) => usize::try_from(*i).ok().and_then(|i| objects.get(i)).cloned(),
            _ => None,
        }
        .or_else(|| objects.get(1).cloned())
        .ok_or_else(no_archive)?;
        if !matches!(root, PValue::Dict(_)) {
            return Err(no_archive());
        }
        Ok(Self { plist, objects, root })
    }

    /// The object `v` refers to; `None` for a nil object, which NSKeyedArchiver writes as "$null".
    fn follow<'p>(&'p self, v: &'p PValue) -> Option<&'p PValue> {
        let followed = match v {
            PValue::Uid(i) => self.objects.get(usize::try_from(*i).ok()?)?,
            other => other,
        };
        // A nil object is the string "$null", behind a reference or on its own.
        (!matches!(followed, PValue::Str(s) if s == "$null")).then_some(followed)
    }

    fn field(&self, key: &str) -> Option<&PValue> {
        self.plist.get(&self.root, key).and_then(|v| self.follow(v))
    }

    fn num(&self, key: &str) -> Option<f64> {
        self.field(key).and_then(PValue::as_f64).filter(|v| v.is_finite())
    }

    fn flag(&self, key: &str) -> bool {
        self.field(key) == Some(&PValue::Bool(true))
    }

    fn text(&self, key: &str) -> Option<&str> {
        self.field(key).and_then(PValue::as_str)
    }

    /// A 0..1 setting; an absent one reads as `default`.
    fn unit(&self, key: &str, default: f32) -> f32 {
        self.num(key).map_or(default, |v| v.clamp(0.0, 1.0) as f32)
    }

    /// A −1..1 setting: its sign only reverses the effect, which has no equivalent here.
    fn amount(&self, key: &str) -> f32 {
        self.num(key).map_or(0.0, |v| v.abs().clamp(0.0, 1.0) as f32)
    }

    /// The control points of a response curve (a `ValkyrieMagnitudinalCurve`).
    fn points(&self, key: &str) -> Vec<[f32; 2]> {
        let curve = self.field(key).and_then(|c| self.plist.get(c, "points")).and_then(|p| self.follow(p));
        let list = curve.and_then(|c| self.plist.get(c, "NS.objects"));
        let Some(PValue::Array(refs)) = list else { return Vec::new() };
        refs.iter().filter_map(|r| self.objects.get(*r).and_then(point)).collect()
    }

    fn curve(&self, key: &str) -> ResponseCurve {
        ResponseCurve::new(&self.points(key))
    }
}

/// A curve point, which the archive stores as the string "{x, y}".
fn point(v: &PValue) -> Option<[f32; 2]> {
    let (x, y) = v.as_str()?.trim().strip_prefix('{')?.strip_suffix('}')?.split_once(',')?;
    Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
}

// ------------------------------------------------------------------ property lists

/// One object of a property list. A binary one stores a container as references, and they're
/// kept that way: a reader follows them as far as it needs, so the cycle every keyed archive
/// has (its `$objects` names the object that holds it) is harmless.
#[derive(Clone, Debug, PartialEq)]
enum PValue {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Data(Vec<u8>),
    Str(String),
    /// A reference of a keyed archive: an index into its `$objects`.
    Uid(u64),
    /// The references of an array.
    Array(Vec<usize>),
    /// A dictionary: each key (read, since keys are strings) and its value's reference.
    Dict(Vec<(String, usize)>),
}

impl PValue {
    fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Int(v) => Some(*v as f64),
            Self::Real(v) => Some(*v),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        let Self::Str(s) = self else { return None };
        Some(s)
    }
}

/// A property list as a table of objects: a binary one as it's stored, an XML one laid out the
/// same way.
#[derive(Debug)]
struct Plist {
    objects: Vec<PValue>,
    top: usize,
}

impl Plist {
    /// A binary (`bplist00`) or XML property list.
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
        if bytes.starts_with(b"bplist") {
            return Bplist::new(bytes)?.plist();
        }
        let head = bytes.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(0);
        if bytes.get(head) == Some(&b'<') {
            return parse_xml(std::str::from_utf8(bytes).map_err(|_| "the property list isn't UTF-8".to_string())?);
        }
        Err("not a property list".into())
    }

    /// The root object.
    fn root(&self) -> Result<&PValue, String> {
        self.objects.get(self.top).ok_or_else(|| damaged("object table"))
    }

    /// The value of `key` in the dictionary object `dict`.
    fn get<'p>(&'p self, dict: &PValue, key: &str) -> Option<&'p PValue> {
        let PValue::Dict(pairs) = dict else { return None };
        let (_, value) = pairs.iter().find(|(k, _)| k == key)?;
        self.objects.get(*value)
    }

    /// The items of the array object `list`, resolved.
    fn items<'p>(&'p self, list: &PValue) -> Vec<&'p PValue> {
        let PValue::Array(refs) = list else { return Vec::new() };
        refs.iter().filter_map(|r| self.objects.get(*r)).collect()
    }
}

/// An XML property list (the kinds of object a `brushset.plist` holds).
fn parse_xml(text: &str) -> Result<Plist, String> {
    let doc = crate::xml::parse(text, roxmltree::ParsingOptions::default()).map_err(|e| format!("damaged property list ({e})"))?;
    let root = doc.root_element();
    if root.tag_name().name() != "plist" {
        return Err("not a property list".into());
    }
    let value = root.children().find(roxmltree::Node::is_element).ok_or_else(|| "an empty property list".to_string())?;
    let mut objects = Vec::new();
    let top = xml_value(value, 0, &mut objects)?;
    Ok(Plist { objects, top })
}

/// `node` as an object of `objects`: the index it took.
fn xml_value(node: roxmltree::Node<'_, '_>, depth: usize, objects: &mut Vec<PValue>) -> Result<usize, String> {
    if depth > MAX_DEPTH {
        return Err("damaged property list (nested too deeply)".into());
    }
    let text = || node.text().unwrap_or_default().trim().to_string();
    let value = match node.tag_name().name() {
        "dict" => PValue::Dict(dict_pairs(node, depth, objects)?),
        "array" => {
            let mut refs = Vec::new();
            for child in node.children().filter(roxmltree::Node::is_element) {
                refs.push(xml_value(child, depth + 1, objects)?);
            }
            PValue::Array(refs)
        }
        "string" => PValue::Str(text()),
        "integer" => PValue::Int(text().parse().map_err(|_| "damaged property list (integer)".to_string())?),
        "real" => PValue::Real(text().parse().map_err(|_| "damaged property list (real)".to_string())?),
        "true" => PValue::Bool(true),
        "false" => PValue::Bool(false),
        "data" => PValue::Data(photocraft_paint::tile::b64_decode(&text()).ok_or_else(|| "damaged property list (data)".to_string())?),
        other => return Err(format!("damaged property list (`{other}`)")),
    };
    objects.push(value);
    Ok(objects.len() - 1)
}

/// The key/value pairs of a `<dict>`, each value as the object it took.
fn dict_pairs(node: roxmltree::Node<'_, '_>, depth: usize, objects: &mut Vec<PValue>) -> Result<Vec<(String, usize)>, String> {
    let mut children = node.children().filter(roxmltree::Node::is_element);
    let mut pairs = Vec::new();
    while let Some(key) = children.next() {
        if key.tag_name().name() != "key" {
            return Err("damaged property list (a dict is made of keys and values)".into());
        }
        let value = children.next().ok_or_else(|| "damaged property list (a key without a value)".to_string())?;
        pairs.push((key.text().unwrap_or_default().to_string(), xml_value(value, depth + 1, objects)?));
    }
    Ok(pairs)
}

fn be(s: &[u8]) -> u64 {
    s.iter().fold(0, |acc, &x| (acc << 8) | u64::from(x))
}

fn damaged(what: &str) -> String {
    format!("damaged property list ({what})")
}

/// A bounds-checked reader of the documented `bplist00` layout (Apple's binary property list).
struct Bplist<'a> {
    b: &'a [u8],
    /// Bytes per offset table entry and per object reference.
    offset_size: usize,
    ref_size: usize,
    objects: usize,
    top: usize,
    table: usize,
}

impl<'a> Bplist<'a> {
    fn new(b: &'a [u8]) -> Result<Self, String> {
        let trailer = b.get(b.len().saturating_sub(32)..).filter(|t| t.len() == 32).ok_or_else(|| damaged("no trailer"))?;
        let (offset_size, ref_size) = (usize::from(trailer[6]), usize::from(trailer[7]));
        let field = |at: usize| trailer.get(at..at + 8).and_then(|s| usize::try_from(be(s)).ok());
        let (objects, top, table) = (field(8), field(16), field(24));
        match (objects, top, table) {
            (Some(objects), Some(top), Some(table))
                if (1..=8).contains(&offset_size)
                    && (1..=8).contains(&ref_size)
                    && objects > 0
                    && objects <= MAX_OBJECTS
                    && top < objects
                    && table <= b.len() =>
            {
                Ok(Self { b, offset_size, ref_size, objects, top, table })
            }
            _ => Err(damaged("object table")),
        }
    }

    /// The big-endian integer of `n` bytes at `at`.
    fn be(&self, at: usize, n: usize) -> Result<u64, String> {
        let s = self.b.get(at..at.checked_add(n).ok_or_else(|| damaged("offset"))?).ok_or_else(|| damaged("truncated"))?;
        Ok(be(s))
    }

    /// Every object, read.
    fn plist(&self) -> Result<Plist, String> {
        let objects = (0..self.objects).map(|i| self.read(i)).collect::<Result<_, _>>()?;
        Ok(Plist { objects, top: self.top })
    }

    /// Where object `index` starts.
    fn at(&self, index: usize) -> Result<usize, String> {
        if index >= self.objects {
            return Err(damaged("object reference"));
        }
        let at = self.table.checked_add(index.checked_mul(self.offset_size).ok_or_else(|| damaged("offset table"))?).ok_or_else(|| damaged("offset table"))?;
        usize::try_from(self.be(at, self.offset_size)?).map_err(|_| damaged("offset table"))
    }

    /// Object `index`: its marker's kind, its size (a count, or bytes), and where its content starts.
    fn header(&self, index: usize) -> Result<(u8, usize, usize), String> {
        let at = self.at(index)?;
        let marker = *self.b.get(at).ok_or_else(|| damaged("object"))?;
        let (kind, size) = (marker >> 4, usize::from(marker & 0x0F));
        // The other markers' size is a count or length; a reference's (0x8n) is its byte count.
        if size != 0x0F || !matches!(kind, 0x4..=0x7 | 0x9..=0xD) {
            return Ok((kind, size, at + 1));
        }
        // A size of 15 announces a longer one: an integer marker (0x1n, 2^n bytes) follows.
        let int_marker = *self.b.get(at + 1).ok_or_else(|| damaged("size"))?;
        if int_marker >> 4 != 0x1 {
            return Err(damaged("size"));
        }
        let n = 1usize << (int_marker & 0x0F);
        let size = usize::try_from(self.be(at + 2, n)?).map_err(|_| damaged("size"))?;
        Ok((kind, size, at + 2 + n))
    }

    /// `count` object references from `at`.
    fn refs(&self, at: usize, count: usize) -> Result<Vec<usize>, String> {
        let mut refs = Vec::new();
        for k in 0..count {
            let at = at.checked_add(k.checked_mul(self.ref_size).ok_or_else(|| damaged("reference"))?).ok_or_else(|| damaged("reference"))?;
            let r = self.be(at, self.ref_size)?;
            if r >= self.objects as u64 {
                return Err(damaged("reference"));
            }
            refs.push(r as usize);
        }
        Ok(refs)
    }

    /// The bytes of an object of `size` bytes at `start`.
    fn bytes(&self, start: usize, size: usize) -> Result<&'a [u8], String> {
        self.b.get(start..start.checked_add(size).ok_or_else(|| damaged("size"))?).ok_or_else(|| damaged("truncated"))
    }

    /// Object `index`, its containers as references (so nothing here recurses).
    fn read(&self, index: usize) -> Result<PValue, String> {
        let (kind, size, start) = self.header(index)?;
        match kind {
            0xA..=0xC => Ok(PValue::Array(self.refs(start, size)?)),
            // A dictionary holds its key references, then its value references.
            0xD => {
                let stride = size.checked_mul(self.ref_size).ok_or_else(|| damaged("size"))?;
                let keys = self.refs(start, size)?;
                let values = self.refs(start.checked_add(stride).ok_or_else(|| damaged("size"))?, size)?;
                keys.into_iter()
                    .zip(values)
                    .map(|(key, value)| {
                        let (kind, size, start) = self.header(key)?;
                        // Keys are strings, read without following anything.
                        let key = match kind {
                            0x5 | 0x7 => String::from_utf8_lossy(self.bytes(start, size)?).into_owned(),
                            0x6 => return Err(damaged("a UTF-16 key")),
                            _ => return Err(damaged("a key that isn't a string")),
                        };
                        Ok((key, value))
                    })
                    .collect::<Result<Vec<_>, String>>()
                    .map(PValue::Dict)
            }
            _ => self.scalar(kind, size, start),
        }
    }

    fn scalar(&self, kind: u8, size: usize, start: usize) -> Result<PValue, String> {
        match kind {
            0x0 => Ok(match size {
                0x0 => PValue::Null,
                0x8 => PValue::Bool(false),
                0x9 => PValue::Bool(true),
                _ => return Err(damaged("marker")),
            }),
            // Integers are 2^size bytes, big-endian and signed; longer ones than 64 bits are refused.
            0x1 => {
                if size > 3 {
                    return Err(damaged("integer"));
                }
                let raw = self.bytes(start, 1usize << size)?;
                let v = raw.iter().skip(1).fold(i64::from(raw[0] as i8), |acc, &x| (acc << 8) | i64::from(x));
                Ok(PValue::Int(v))
            }
            // Reals are 2^size bytes; only 32 and 64 bits exist. Dates are a 64-bit count of
            // seconds since 2001 and read as a real.
            0x2 | 0x3 => Ok(match size {
                2 => PValue::Real(f64::from(f32::from_be_bytes(self.bytes(start, 4)?.try_into().map_err(|_| damaged("real"))?))),
                3 => PValue::Real(f64::from_be_bytes(self.bytes(start, 8)?.try_into().map_err(|_| damaged("real"))?)),
                _ => return Err(damaged("real")),
            }),
            0x4 => Ok(PValue::Data(self.bytes(start, size)?.to_vec())),
            // ASCII and UTF-8 strings count bytes.
            0x5 | 0x7 => Ok(PValue::Str(String::from_utf8_lossy(self.bytes(start, size)?).into_owned())),
            // UTF-16 strings count 16-bit units.
            0x6 => {
                let raw = self.bytes(start, size.checked_mul(2).ok_or_else(|| damaged("size"))?)?;
                if raw.len() % 2 != 0 {
                    return Err(damaged("string"));
                }
                let units: Vec<u16> = raw.as_chunks::<2>().0.iter().map(|p| u16::from_be_bytes(*p)).collect();
                Ok(PValue::Str(String::from_utf16_lossy(&units)))
            }
            // A reference's size nibble is one less than its bytes.
            0x8 => Ok(PValue::Uid(self.be(start, size + 1)?)),
            _ => Err(damaged("marker")),
        }
    }
}

/// Procreate brush files for tests: a `Brush.archive` written the way `NSKeyedArchiver` writes
/// it, in `.brush` and `.brushset` containers.
#[cfg(any(test, feature = "testgen"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unreachable)]
pub mod testgen;

#[cfg(test)]
mod tests;
