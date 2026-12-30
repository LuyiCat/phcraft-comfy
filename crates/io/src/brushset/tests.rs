use photocraft_format::zip::ZipWriter;
use photocraft_paint::TipShape;

use super::testgen::{Brush, Setting, grain_png, stamp_png};
use super::*;

fn setting(v: f64) -> Setting {
    Setting::Num(v)
}

fn named(name: &str, settings: &[(&'static str, Setting)]) -> Brush {
    let mut all = vec![("name", Setting::Text(name.to_string()))];
    all.extend_from_slice(settings);
    Brush::new(&all)
}

fn names(imported: &AbrImport) -> Vec<&str> {
    imported.presets.iter().map(|p| p.name.as_str()).collect()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn reads_a_brush_that_draws_with_a_shape_of_procreates_own() {
    let brush = named(
        "Ink Pen",
        &[
            ("bundledShapePath", Setting::Text("Brush-Preset-Hard.png".into())),
            ("bundledGrainPath", Setting::Text("Brush-Preset-Blank.png".into())),
            ("maxSize", setting(0.8)),
            ("minSize", setting(0.1)),
            ("paintSize", setting(0.5)),
            ("plotSpacing", setting(2.0)),
            ("dynamicsPressureSize", setting(0.75)),
            ("dynamicsPressureSizeCurve", Setting::Curve(vec![[0.0, 0.0], [0.5, 0.1], [1.0, 1.0]])),
            ("dynamicsPressureOpacityTransfer", setting(0.6)),
            ("dynamicsGlazedFlow", setting(0.8)),
            ("shapeRotation", setting(1.0)),
            ("shapeCount", setting(0.25)),
            ("shapeCountJitter", setting(0.25)),
            ("plotJitter", setting(3.0)),
            ("minOpacity", setting(0.2)),
            ("maxOpacity", setting(0.8)),
            ("paintOpacity", setting(0.5)),
            ("blendMode", setting(1.0)),
            ("pencilTaperSize", setting(1.0)),
            ("pencilTaperStartLength", setting(0.3)),
            ("dynamicsSpeedSize", setting(-0.5)),
            ("version", setting(2.0)),
        ],
    );
    let imported = read_brushset(&brush.file(), "Kit").unwrap();
    assert_eq!(imported.version, 2);
    assert_eq!(names(&imported), ["Ink Pen"]);
    let p = &imported.presets[0];
    assert_eq!((p.group.as_str(), p.builtin), ("Kit", false));
    let b = &p.brush;
    // The image isn't in the file: a hard round tip stands in, and it's reported.
    assert_eq!(((*b.tip).clone(), b.hardness, b.roundness), (TipShape::Round, 1.0, 1.0));
    // (minSize + paintSize × (maxSize − minSize)) × 500.
    assert!(close(b.size, 225.0), "{}", b.size);
    assert!(close(b.spacing, 1.0) && b.spacing_enabled, "{}", b.spacing);
    assert!(close(b.opacity, 0.5) && close(b.flow, 0.8), "{} {}", b.opacity, b.flow);
    assert_eq!((b.mode, b.behind), (BlendMode::Multiply, false));
    // Shape Dynamics: size from 25 % at light pressure along the brush's own curve; the tip
    // follows the stroke.
    let sd = &b.shape_dynamics;
    assert!(sd.enabled);
    assert_eq!((sd.size.control, sd.size.jitter), (Control::PenPressure, 0.0));
    assert!(close(sd.size.minimum, 0.25));
    assert!((sd.size.curve.eval(0.5) - 0.1).abs() < 1e-3, "the curve's middle point");
    assert_eq!(sd.angle.control, Control::Direction);
    assert!(!sd.roundness.is_active());
    // Scattering: four stamps a step, half jittered away; a radius of scatter.
    let sc = &b.scattering;
    assert!(sc.enabled);
    assert_eq!((sc.count, sc.both_axes), (4, false));
    assert!(close(sc.count_jitter.jitter, 0.5) && close(sc.scatter.jitter, 1.0));
    // Transfer: opacity from 40 % under pressure.
    let t = &b.transfer;
    assert!(t.enabled);
    assert_eq!((t.opacity.control, t.flow.control), (Control::PenPressure, Control::Off));
    assert!(close(t.opacity.minimum, 0.4));
    assert!(!b.wet_edges && !b.texture.enabled && !b.dual_brush.enabled && !b.color_dynamics.enabled);
    assert!(!b.pressure_size && !b.pressure_opacity, "the dynamics carry the pressure, not the shortcuts");
    assert_eq!(
        imported.warnings,
        [
            "1 brush draws with Procreate's own shape images, which aren't part of the file (Brush-Preset-Hard.png); a round tip of a similar hardness stands in",
            "settings without an equivalent here were left out: speed dynamics, taper (stroke ends thinning)",
        ]
    );
}

#[test]
fn reads_the_shape_and_grain_images() {
    let brush = Brush::new(&[
        ("name", Setting::Text("Grainy".into())),
        ("bundledShapePath", Setting::Text("$null".into())),
        ("bundledGrainPath", Setting::Text("$null".into())),
        ("shapeInverted", Setting::Flag(true)),
        ("shapeAngle", setting(std::f64::consts::FRAC_PI_2)),
        ("maxSize", setting(2.0)),
        ("grainDepth", setting(0.4)),
        ("grainDepthMinimum", setting(0.1)),
        ("grainDepthJitter", setting(0.2)),
        ("grainBlendMode", setting(27.0)),
        ("textureApplication", setting(1.0)),
        ("textureScale", setting(4.0)),
        ("textureBrightness", setting(-0.375)),
        ("dynamicsPressureShapeRoundnessMinimum", setting(0.5)),
        ("shapeFlipXJitter", Setting::Flag(true)),
        ("shapeScatter", setting(1.0)),
        ("wetEdgesAmount", setting(0.3)),
        ("blendMode", setting(3.0)),
    ])
    .with_shape(stamp_png(64, 32))
    .with_grain(grain_png(40, 24));
    let imported = read_brushset(&brush.file(), "Kit").unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let b = &imported.presets[0].brush;
    // White paints; the brush inverts its shape, so the frame paints and the middle doesn't.
    let TipShape::Sampled(tip) = &*b.tip else { panic!("a sampled tip expected") };
    assert_eq!((tip.width, tip.height), (64, 32));
    assert_eq!((tip.get(0, 0), tip.get(32, 16)), (1.0, 0.0));
    assert!((b.angle - 90.0).abs() < 1e-3, "{}", b.angle);
    // The grain reaches a quarter of the full size (1000 px) at twice its scale: 500 px.
    let g = b.texture.pattern.bitmap().expect("a grain tile");
    assert_eq!((g.width, g.height), (40, 24));
    assert!(close(b.texture.scale, 12.5), "{}", b.texture.scale);
    assert_eq!(b.texture.mode, MaskMode::Height);
    // Texturised grain stays put on the canvas.
    assert_eq!((b.texture.enabled, b.texture.each_tip, b.texture.invert), (true, false, false));
    assert!(close(b.texture.depth, 0.4) && close(b.texture.brightness, -0.5));
    assert_eq!((b.texture.depth_jitter.jitter, b.texture.depth_jitter.minimum), (0.2, 0.1));
    assert!(b.wet_edges);
    assert_eq!(b.mode, BlendMode::LinearDodge);
    let sd = &b.shape_dynamics;
    assert_eq!((sd.roundness.control, sd.roundness.minimum), (Control::PenPressure, 0.5));
    assert!(sd.flip_x_jitter && !sd.flip_y_jitter);
    assert!(close(sd.angle.jitter, 0.5), "scatter 100 % turns each stamp up to ±90°");
}

/// A combined brush: its second brush becomes a Dual Brush tip, and a grain of Procreate's own
/// a procedural texture of a similar kind.
#[test]
fn stands_in_for_a_grain_of_procreates_own() {
    let brush = named(
        "Canvas",
        &[
            ("bundledShapePath", Setting::Text("Brush-Preset-Hard.png".into())),
            ("bundledGrainPath", Setting::Text("Brush-Preset-Canvas.jpg".into())),
            ("maxSize", setting(4.0)),
            ("textureScale", setting(1.0)),
            ("grainDepth", setting(0.5)),
            ("dualBlendMode", setting(19.0)),
        ],
    )
    .combined(named("Canvas Soft", &[("bundledShapePath", Setting::Text("Brush-Preset-Oval.png".into())), ("maxSize", setting(0.4))]));
    let imported = read_brushset(&brush.file(), "Kit").unwrap();
    assert_eq!(names(&imported), ["Canvas"]);
    let b = &imported.presets[0].brush;
    assert!(b.dual_brush.enabled);
    assert!(matches!(b.dual_brush.tip, TipShape::Round));
    assert_eq!((b.dual_brush.hardness, b.dual_brush.mode), (1.0, MaskMode::Darken));
    assert!((b.dual_brush.size, b.dual_brush.roundness) == (100.0, 0.55), "{} {}", b.dual_brush.size, b.dual_brush.roundness);
    // 2000 px full size × 25 % = 500 px of canvas texture.
    assert_eq!(b.texture.pattern, Pattern::Procedural { style: PatternStyle::Canvas, size: 500, seed: seed("Brush-Preset-Canvas.jpg") });
    assert!((b.texture.enabled, close(b.texture.depth, 0.5)) == (true, true));
    assert_eq!(
        imported.warnings,
        [
            "1 brush draws with Procreate's own shape images, which aren't part of the file (Brush-Preset-Hard.png); a round tip of a similar hardness stands in",
            "1 brush uses Procreate's own grain images, which aren't part of the file (Brush-Preset-Canvas.jpg); a procedural texture stands in",
            "the second brush of a combined brush is approximated as a Dual Brush tip, without its own grain, dynamics and colour",
        ]
    );
}

#[test]
fn reads_a_set_in_its_own_order() {
    let beta = named("Beta", &[("maxSize", setting(2.0))]).with_shape(stamp_png(20, 10)).combined(named(
        "Beta Soft",
        &[("bundledShapePath", Setting::Text("Brush-Preset-Soft.png".into())), ("maxSize", setting(0.2)), ("plotSpacing", setting(0.5))],
    ));
    let gamma = named(
        "Gamma",
        &[("blendMode", setting(18.0)), ("extendedBlend", setting(0.0)), ("plotJitterLongitudinal", setting(3.0)), ("plotJitter", setting(3.0))],
    );
    let alpha = named("Alpha", &[("blendMode", setting(0.0)), ("extendedBlend", setting(34.0))]);
    let (b, c, a) = ("00000000-0000-0000-0000-00000000000b", "00000000-0000-0000-0000-00000000000c", "00000000-0000-0000-0000-00000000000a");
    let imported = read_brushset(&Brush::set("My Set", &[(b, &beta), (c, &gamma), (a, &alpha)], false), "Set").unwrap();
    assert_eq!(names(&imported), ["Beta", "Gamma", "Alpha"]);
    assert!(imported.presets.iter().all(|p| p.group == "Set" && !p.builtin));
    let brush = &imported.presets[0].brush;
    assert!(matches!(&*brush.tip, TipShape::Sampled(_)));
    assert!(brush.dual_brush.enabled, "a combined brush's second brush becomes a Dual Brush tip");
    assert!((brush.dual_brush.hardness, brush.dual_brush.size) == (0.0, 50.0));
    assert!(close(brush.dual_brush.spacing, 0.729_43 * 0.5f64.powf(0.4558) as f32));
    // "Behind" paints under what's there; newer files keep Darken in `extendedBlend`.
    assert!((imported.presets[1].brush.behind, imported.presets[2].brush.mode) == (true, BlendMode::Darken));
    assert!(imported.presets[1].brush.scattering.both_axes);
    assert_eq!(imported.warnings, ["the second brush of a combined brush is approximated as a Dual Brush tip, without its own grain, dynamics and colour"]);
    // The same list as XML reads the same.
    let xml = Brush::set("My Set", &[(c, &gamma), (a, &alpha)], true);
    assert_eq!(names(&read_brushset(&xml, "Set").unwrap()), ["Gamma", "Alpha"]);
}

/// Finder's resource forks, Procreate's factory copy and a brush that can't be read don't stop
/// the rest; what was left out is reported.
#[test]
fn skips_what_it_cannot_read() {
    let good = named("Good", &[]);
    let extra = named("Extra", &[]);
    let mut zip = ZipWriter::new();
    zip.add("__MACOSX/._brushset.plist", b"Finder's copy").unwrap();
    good.members("aaaa/", &mut zip).unwrap();
    zip.add("aaaa/Reset/Brush.archive", b"the factory copy, not a property list").unwrap();
    zip.add("bbbb/Brush.archive", b"bplist00 and nothing else").unwrap();
    zip.add("cccc/Brush.archive", b"not a property list at all").unwrap();
    extra.members("dddd/", &mut zip).unwrap();
    zip.add("brushset.plist", &super::testgen::set_list("List", &["dddd", "bbbb", "aaaa"], false)).unwrap();
    let imported = read_brushset(&zip.finish().unwrap(), "Set").unwrap();
    // Listed brushes first (dddd, bbbb, aaaa), then the rest in archive order (cccc).
    assert_eq!(names(&imported), ["Extra", "Good"]);
    assert_eq!(imported.version, 0, "no brush names a version");
    assert_eq!(
        imported.warnings,
        [
            "brush 2 of the file can't be read (Brush.archive: damaged property list (no trailer)); skipped",
            "brush 4 of the file can't be read (Brush.archive: not a property list); skipped",
        ]
    );
    // Without a list: archive order.
    let plain = {
        let mut zip = ZipWriter::new();
        extra.members("dddd/", &mut zip).unwrap();
        good.members("aaaa/", &mut zip).unwrap();
        zip.finish().unwrap()
    };
    assert_eq!(names(&read_brushset(&plain, "Set").unwrap()), ["Extra", "Good"]);
}

#[test]
fn refuses_what_is_not_a_brush_file() {
    let err = |bytes: &[u8]| read_brushset(bytes, "Set").unwrap_err();
    assert_eq!(err(b""), "not a Procreate brush file (.brush or .brushset): not a zip archive (too short)");
    assert!(err(b"PK\x03\x04 and nothing like a zip").starts_with("not a Procreate brush file"));
    let mut zip = ZipWriter::new();
    zip.add("readme.txt", b"hi").unwrap();
    assert_eq!(err(&zip.finish().unwrap()), "not a Procreate brush file: the archive holds no Brush.archive");
    let broken = Brush::new(&[]).file();
    assert_eq!(err(&broken[..broken.len() / 2]), "not a Procreate brush file (.brush or .brushset): zip end-of-central-directory not found");
    // One brush, unreadable: nothing to import, and why.
    let mut zip = ZipWriter::new();
    zip.add("Brush.archive", b"bplist00").unwrap();
    assert!(err(&zip.finish().unwrap()).starts_with("not a readable Procreate brush file: brush 1 of the file can't be read"));
}

#[test]
fn reports_progress_and_stops_when_cancelled() {
    let set = Brush::set("S", &[("a", &named("A", &[])), ("b", &named("B", &[])), ("c", &named("C", &[]))], false);
    let seen = std::sync::Mutex::new(Vec::new());
    let progress = |p: f32| seen.lock().unwrap().push(p);
    let never = || false;
    read_brushset_with(&set, "S", &photocraft_raster::Interrupt::new(&never, &progress)).unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0]);
    assert_eq!(read_brushset_with(&set, "S", &photocraft_raster::Interrupt::cancel_only(&|| true)).unwrap_err(), "cancelled");
}

/// A shape larger than [`MAX_SHAPE_EDGE`] is downsampled, to the same paint.
#[test]
fn downsamples_large_shapes() {
    let brush = named("Big", &[]).with_shape(stamp_png(2048, 1024));
    let imported = read_brushset(&brush.file(), "Set").unwrap();
    let TipShape::Sampled(tip) = &*imported.presets[0].brush.tip else { panic!("a sampled tip expected") };
    assert_eq!((tip.width, tip.height), (MAX_SHAPE_EDGE, MAX_SHAPE_EDGE / 2));
    assert_eq!((tip.get(0, 0), tip.get(512, 256)), (0.0, 1.0));
}

// ------------------------------------------------------------------ property lists

/// Every marker of the binary format, from object bodies laid out by hand.
#[test]
fn reads_every_kind_of_binary_object() {
    let body = |first: u8, rest: &[u8]| std::iter::once(first).chain(rest.iter().copied()).collect();
    let objects: Vec<Vec<u8>> = vec![
        vec![0x08],
        vec![0x09],
        vec![0x00],
        vec![0x10, 0x7F],
        vec![0x11, 0xFF, 0x9C],
        vec![0x12, 0x00, 0x00, 0x00, 0x2A],
        vec![0x13, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFB],
        body(0x22, &1.5f32.to_be_bytes()),
        body(0x23, &2.5f64.to_be_bytes()),
        body(0x33, &100.0f64.to_be_bytes()),
        vec![0x53, b'o', b'n', b'e'],
        // A UTF-16 string, then a UTF-8 one of six bytes.
        super::testgen::utf16_body(&[0x0068, 0x00E9]),
        vec![0x76, b'h', 0xC3, 0xA9, b'l', b'l', b'o'],
        vec![0x43, 1, 2, 3],
        // A one-byte and an eight-byte reference.
        vec![0x80, 0x07],
        body(0x87, &[0, 0, 0, 0, 0, 0, 0, 7]),
        // An array, a dictionary (its key is object 10), an ordered set and a set.
        vec![0xA3, 0x00, 0x01, 0x02],
        vec![0xD1, 0x0A, 0x0D],
        vec![0xB2, 0x0D, 0x02, 0xC0],
        vec![0xC1, 0x00, 0x80],
        // A length past 15: an integer of its own follows the marker.
        std::iter::once(0xAFu8).chain([0x10, 20]).chain(std::iter::repeat_n(0x02, 20)).collect(),
        std::iter::once(0x5Fu8).chain([0x11, 0x01, 0x2C]).chain(std::iter::repeat_n(b'x', 300)).collect(),
    ];
    let bytes = super::testgen::raw_plist(&objects, 17);
    let p = Bplist::new(&bytes).unwrap();
    let read = |i: usize| p.read(i).unwrap();
    assert_eq!((read(0), read(1), read(2)), (PValue::Bool(false), PValue::Bool(true), PValue::Null));
    assert_eq!((read(3), read(4), read(5), read(6)), (PValue::Int(127), PValue::Int(-100), PValue::Int(42), PValue::Int(-5)));
    assert_eq!((read(7), read(8), read(9)), (PValue::Real(1.5), PValue::Real(2.5), PValue::Real(100.0)));
    assert_eq!((read(10), read(11), read(12)), (PValue::Str("one".into()), PValue::Str("hé".into()), PValue::Str("héllo".into())));
    assert_eq!((read(13), read(14), read(15)), (PValue::Data(vec![1, 2, 3]), PValue::Uid(7), PValue::Uid(7)));
    assert_eq!(read(16), PValue::Array(vec![0, 1, 2]));
    assert_eq!(read(17), PValue::Dict(vec![("one".into(), 13)]));
    assert_eq!((read(18), read(19), read(20)), (PValue::Array(vec![13, 2]), PValue::Array(vec![0]), PValue::Array(vec![2; 20])));
    assert_eq!(read(21), PValue::Str("x".repeat(300)));
    // 16-byte integers are refused.
    assert_eq!(
        Bplist::new(&super::testgen::raw_plist(&[vec![0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5]], 0)).unwrap().read(0).unwrap_err(),
        "damaged property list (integer)"
    );
    // The whole table, and its root.
    let all = p.plist().unwrap();
    assert_eq!(all.root().unwrap(), &read(17));
    assert_eq!(all.items(&read(16)), [&read(0), &read(1), &read(2)]);
    assert_eq!(all.get(all.root().unwrap(), "one"), Some(&PValue::Data(vec![1, 2, 3])));
    // An index past the table is an error, not a panic.
    assert!(p.read(objects.len()).is_err());
    assert!(all.items(&read(16)).len() == 3 && all.get(&read(16), "k").is_none());
    // Offsets and references 2, 4 and 8 bytes wide.
    let wide_ref = |index: usize, width: usize| index.to_be_bytes()[8 - width..].to_vec();
    for width in [2usize, 4, 8] {
        let mut dict = vec![0xD1];
        dict.extend(wide_ref(0, width));
        dict.extend(wide_ref(1, width));
        let wide = vec![vec![0x51, b'k'], vec![0x10, 9], dict];
        let all = Plist::parse(&super::testgen::raw_plist_wide(&wide, 2, width, width)).unwrap();
        assert_eq!(all.get(all.root().unwrap(), "k"), Some(&PValue::Int(9)));
    }
}

/// Every truncation and a handful of corruptions of a real-shaped archive: an error or a
/// value, never a panic.
#[test]
fn damaged_property_lists_fail_cleanly() {
    let archive = super::testgen::archive(&[
        ("name", Setting::Text("Lineart 中文".into())),
        ("maxSize", setting(0.7046)),
        ("dynamicsPressureSize", setting(0.75)),
        ("dynamicsPressureSizeCurve", Setting::Curve(vec![[0.0, 0.0], [0.3, 0.6], [1.0, 1.0]])),
    ]);
    for n in 0..archive.len() {
        let _ = Archive::parse(&archive[..n]);
    }
    for i in 0..archive.len() {
        for v in [0x00, 0x0F, 0x1F, 0x8F, 0x9F, 0xAF, 0xDF, 0xFF] {
            let mut bytes = archive.clone();
            bytes[i] = v;
            let _ = Archive::parse(&bytes);
        }
    }
    // A dictionary that holds itself reads as what it is: the cycle is only followed on purpose.
    let looping = super::testgen::raw_plist(&[vec![0x51, b'k'], vec![0x10, 9], vec![0xD1, 0x00, 0x01]], 2);
    let looping = Plist::parse(&looping).unwrap();
    assert_eq!(looping.get(looping.root().unwrap(), "k"), Some(&PValue::Int(9)));
    // A key that isn't a string.
    assert_eq!(Plist::parse(&super::testgen::raw_plist(&[vec![0xD1, 0x00, 0x00]], 0)).unwrap_err(), "damaged property list (a key that isn't a string)");
    assert_eq!(
        Plist::parse(&super::testgen::raw_plist(&[vec![0x62, 0, b'k', 0], vec![0xD1, 0x00, 0x00]], 1)).unwrap_err(),
        "damaged property list (a UTF-16 key)"
    );
    let a = Archive::parse(&archive).unwrap();
    assert_eq!((a.text("name"), a.num("maxSize")), (Some("Lineart 中文"), Some(0.7046)));
    assert_eq!(a.points("dynamicsPressureSizeCurve"), vec![[0.0, 0.0], [0.3, 0.6], [1.0, 1.0]]);
    assert!(a.points("dynamicsPressureOpacityCurve").is_empty(), "a brush without a curve");
    assert_eq!(a.curve("dynamicsPressureSizeCurve").eval(0.3), 0.6);
}

#[test]
fn reads_xml_property_lists() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>name</key><string>铅笔 &amp; 墨</string><key>brushes</key><array><string>aaaa</string><string>bbbb</string></array><key>n</key><integer>3</integer><key>x</key><real>0.5</real><key>on</key><true/><key>data</key><data>AQID</data></dict></plist>"#.as_bytes();
    let check = |bytes: &[u8]| {
        let p = Plist::parse(bytes).unwrap();
        let root = p.root().unwrap();
        let value = |key: &str| p.get(root, key).cloned();
        let list = p.get(root, "brushes").map(|l| p.items(l));
        (
            value("name"),
            list.map(|items| items.iter().map(|i| i.as_str().unwrap().to_string()).collect::<Vec<_>>()),
            value("n"),
            value("x"),
            value("on"),
            value("data"),
        )
    };
    let want = (
        Some(PValue::Str("铅笔 & 墨".into())),
        Some(vec!["aaaa".to_string(), "bbbb".to_string()]),
        Some(PValue::Int(3)),
        Some(PValue::Real(0.5)),
        Some(PValue::Bool(true)),
        Some(PValue::Data(vec![1, 2, 3])),
    );
    assert_eq!(check(xml), want);
    // With a byte-order mark before it, as some editors save it.
    let bom = [&[0xEF, 0xBB, 0xBF][..], xml].concat();
    assert_eq!(check(&bom), want);
    assert_eq!(Plist::parse(b"<plist><dict><key>a</key></dict></plist>").unwrap_err(), "damaged property list (a key without a value)");
    assert_eq!(Plist::parse(b"<plist><array><a/></array></plist>").unwrap_err(), "damaged property list (`a`)");
    assert_eq!(Plist::parse(b"<plist/>").unwrap_err(), "an empty property list");
    assert!(Plist::parse(b"<!DOCTYPE plist [<!ENTITY a 'aaaa'>]><plist><string>&a;</string></plist>").is_err(), "a DTD is refused");
    assert_eq!(Plist::parse(b"<other/>").unwrap_err(), "not a property list");
    assert_eq!(Plist::parse(b"  <plist><integer>7</integer></plist>").unwrap().root().unwrap(), &PValue::Int(7));
    let deep = format!("<plist>{}</plist>", "<array>".repeat(70) + &"</array>".repeat(70));
    assert_eq!(Plist::parse(deep.as_bytes()).unwrap_err(), "damaged property list (nested too deeply)");
}

#[test]
fn blend_modes() {
    let modes = [
        (0, 0, BlendMode::Normal),
        (1, 1, BlendMode::Multiply),
        (2, 2, BlendMode::Screen),
        (3, 3, BlendMode::LinearDodge),
        (4, 4, BlendMode::Lighten),
        (5, 5, BlendMode::Exclusion),
        (6, 6, BlendMode::Difference),
        (7, 7, BlendMode::Subtract),
        (8, 8, BlendMode::LinearBurn),
        (9, 9, BlendMode::ColorDodge),
        (10, 10, BlendMode::ColorBurn),
        (11, 11, BlendMode::Overlay),
        (12, 12, BlendMode::HardLight),
        (13, 13, BlendMode::Color),
        (14, 14, BlendMode::Luminosity),
        (15, 15, BlendMode::Hue),
        (16, 16, BlendMode::Saturation),
        (17, 17, BlendMode::SoftLight),
        (19, 0, BlendMode::Darken),
        (0, 24, BlendMode::LighterColor),
        (25, 0, BlendMode::DarkerColor),
        (26, 26, BlendMode::Divide),
        (20, 20, BlendMode::HardMix),
        (0, 21, BlendMode::VividLight),
        (0, 22, BlendMode::LinearLight),
        (0, 23, BlendMode::PinLight),
        (0, 19, BlendMode::Darken),
        (99, 99, BlendMode::Normal),
    ];
    for (mode, ext, want) in modes {
        let a = Archive::parse(&super::testgen::archive(&[("blendMode", setting(f64::from(mode))), ("extendedBlend", setting(f64::from(ext)))])).unwrap();
        let mut b = BrushSettings::default();
        blend(&a, &mut b);
        assert_eq!((b.mode, b.behind), (want, false), "mode {mode}, extended {ext}");
    }
}

/// The brush files in `out/brush-samples` (downloaded by hand, not part of the repository).
#[test]
#[ignore = "needs the brush samples in out/brush-samples"]
fn reads_the_real_samples() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out/brush-samples");
    for entry in std::fs::read_dir(&dir).unwrap().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "brush") {
            continue;
        }
        let imported = read_brushset(&std::fs::read(&path).unwrap(), "Samples").unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        for p in &imported.presets {
            let b = &p.brush;
            eprintln!(
                "{}: size {:.1} spacing {:.3} tip {} hardness {:.2} pressure size {:?} grain {:?} warnings {:?}",
                p.name,
                b.size,
                b.spacing,
                if matches!(&*b.tip, TipShape::Sampled(_)) { "sampled" } else { "round" },
                b.hardness,
                b.shape_dynamics.size,
                (b.texture.enabled, b.texture.pattern.bitmap().map(|g| (g.width, g.height)), b.texture.scale),
                imported.warnings
            );
        }
    }
}

/// "$null" is NSKeyedArchiver's nil: a brush that names no shape and no grain (they're its own
/// images, or it has none) gets the plain round tip and no texture, without a word of warning.
#[test]
fn a_nil_name_is_no_image() {
    let brush = named(
        "Grass",
        &[("bundledShapePath", Setting::Text("$null".into())), ("bundledGrainPath", Setting::Text("$null".into())), ("grainDepth", setting(1.0))],
    )
    .with_shape(stamp_png(16, 16));
    let imported = read_brushset(&brush.file(), "Set").unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(!imported.presets[0].brush.texture.enabled, "grainDepth alone doesn't make a texture");
    let plain = named("Plain", &[("bundledShapePath", Setting::Text("$null".into())), ("bundledGrainPath", Setting::Text("$null".into()))]);
    let imported = read_brushset(&plain.file(), "Set").unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let b = &imported.presets[0].brush;
    assert_eq!(((*b.tip).clone(), b.hardness), (TipShape::Round, 1.0));
    assert!(!b.texture.enabled);
}
