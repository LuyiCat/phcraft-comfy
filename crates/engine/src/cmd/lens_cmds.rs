//! Filter › Lens Correction, Filter › Adaptive Wide Angle, Filter › Camera Raw Filter and
//! File › Automate › Lens Correction (the batch twin).
//!
//! The three filters act on the active pixel layer (inside the selection) or, on a smart
//! object, record a smart filter whose params are fully resolved (EXIF-derived values are
//! written into them), so re-rendering is deterministic. Algorithms: [`photocraft_algo::lens`],
//! [`photocraft_algo::wideangle`], [`photocraft_algo::camera_raw`].

use photocraft_algo::camera_raw::{self, CameraRaw};
use photocraft_algo::exif;
use photocraft_algo::lens::{self, EdgeMode, LensCorrection};
use photocraft_algo::transform::Interp;
use photocraft_algo::wideangle::{self, WideAngle};
use photocraft_color::{ColorMode, SampleType};
use photocraft_doc::{Document, LayerContent, LayerId, SmartFilter};
use photocraft_geom::Rect;
use photocraft_raster::{Surface, from_rgba_into};
use serde_json::{Value, json};

use crate::commands::CommandSpec;
use crate::jobs::JobCtx;
use crate::photo_cmds::Stopwatch;
use crate::{EngineError, Result, Session};

pub const LENS: &str = "filter.lensCorrection";
pub const WIDE: &str = "filter.adaptiveWideAngle";
pub const RAW: &str = "filter.cameraRaw";
pub const LENS_BATCH: &str = "file.automate.lensCorrection";

fn bad(cmd: &str, msg: impl Into<String>) -> EngineError {
    EngineError::BadParams { cmd: cmd.into(), msg: msg.into() }
}

fn num(p: &Value, k: &str, d: f64) -> f64 {
    p.get(k).and_then(Value::as_f64).filter(|v| v.is_finite()).unwrap_or(d)
}

fn flag(p: &Value, k: &str, d: bool) -> bool {
    p.get(k).and_then(Value::as_bool).unwrap_or(d)
}

// ---------- params ----------

/// Lens Correction settings from params; `exif` resolves `"profile":"auto"`.
pub fn lens_params(cmd: &str, p: &Value, frame: Rect, info: Option<&exif::CameraInfo>) -> Result<LensCorrection> {
    let mut lc = LensCorrection {
        correct_distortion: flag(p, "correctDistortion", true),
        correct_vignette: flag(p, "correctVignette", true),
        correct_ca: flag(p, "correctCA", true),
        distortion: num(p, "distortion", 0.0).clamp(-100.0, 100.0),
        red_cyan: num(p, "redCyan", 0.0).clamp(-100.0, 100.0),
        blue_yellow: num(p, "blueYellow", 0.0).clamp(-100.0, 100.0),
        vignette_amount: num(p, "vignetteAmount", 0.0).clamp(-100.0, 100.0),
        vignette_midpoint: num(p, "vignetteMidpoint", 50.0).clamp(0.0, 100.0),
        vertical: num(p, "vertical", 0.0).clamp(-100.0, 100.0),
        horizontal: num(p, "horizontal", 0.0).clamp(-100.0, 100.0),
        angle: num(p, "angle", 0.0),
        scale: num(p, "scale", 100.0).clamp(50.0, 150.0),
        ..Default::default()
    };
    lc.edge = match p.get("edge").and_then(Value::as_str).unwrap_or("transparency") {
        "transparency" => EdgeMode::Transparency,
        "edgeExtension" | "extension" => EdgeMode::Extension,
        "black" => EdgeMode::Color([0.0, 0.0, 0.0, 1.0]),
        "white" => EdgeMode::Color([1.0, 1.0, 1.0, 1.0]),
        "background" | "color" => EdgeMode::Color(crate::commands::color_param(cmd, p, "edgeColor", [0.0, 0.0, 0.0, 1.0])?),
        other => return Err(bad(cmd, format!("unknown edge `{other}` (transparency|edgeExtension|black|white|color)"))),
    };
    lc.profile = profile_focal(cmd, p, info)?.map(lens::generic_profile);
    if let Some(Value::Array(line)) = p.get("straighten") {
        let pt = |v: &Value| -> Option<[f64; 2]> { Some([v.get(0)?.as_f64()?, v.get(1)?.as_f64()?]) };
        let (Some(a), Some(b)) = (line.first().and_then(pt), line.get(1).and_then(pt)) else {
            return Err(bad(cmd, "`straighten` is [[x0,y0],[x1,y1]]"));
        };
        lc.angle += lens::straighten_angle(a, b);
    }
    if flag(p, "autoScale", false) {
        lc.scale = lens::auto_scale(&lc, frame);
    }
    Ok(lc)
}

/// The 35 mm-equivalent focal length of the generic profile the params ask for (`None`: no profile).
fn profile_focal(cmd: &str, p: &Value, info: Option<&exif::CameraInfo>) -> Result<Option<f64>> {
    let focal = num(p, "focalLength", 0.0);
    Ok(match p.get("profile").and_then(Value::as_str).unwrap_or("none") {
        "none" | "" => None,
        "generic" => Some(if focal > 0.0 { focal } else { 50.0 }),
        "auto" => info.and_then(|i| i.focal_length_35mm.or(i.focal_length)).or((focal > 0.0).then_some(focal)),
        other => return Err(bad(cmd, format!("unknown profile `{other}` (none|auto|generic)"))),
    })
}

/// Writes the resolved profile (its exact focal length, not the rounded one in its name) /
/// angle / scale back into the params (for smart filters).
fn resolved_lens_params(p: &Value, lc: &LensCorrection, focal: Option<f64>) -> Value {
    let mut q = p.clone();
    if let Value::Object(m) = &mut q {
        m.remove("straighten");
        m.remove("autoScale");
        m.remove("layer");
        m.insert("angle".into(), json!(lc.angle));
        m.insert("scale".into(), json!(lc.scale));
        match lc.profile.as_ref().and(focal) {
            Some(f) => {
                m.insert("profile".into(), json!("generic"));
                m.insert("focalLength".into(), json!(f));
            }
            None => {
                m.insert("profile".into(), json!("none"));
            }
        }
    }
    q
}

/// Adaptive Wide Angle settings; a zero focal length is taken from EXIF when present.
pub fn wide_params(cmd: &str, p: &Value, info: Option<&exif::CameraInfo>) -> Result<WideAngle> {
    let mut wa: WideAngle = serde_json::from_value(p.clone())
        .map_err(|e| bad(cmd, format!("bad params: {e} (constraints: [{{\"a\":[x,y],\"b\":[x,y],\"orientation\":\"free|horizontal|vertical\"}}])")))?;
    if wa.constraints.iter().any(|c| c.a.iter().chain(&c.b).any(|v| !v.is_finite())) {
        return Err(bad(cmd, "constraint points must be finite"));
    }
    wa.scale = wa.scale.clamp(50.0, 150.0);
    wa.crop_factor = wa.crop_factor.clamp(0.1, 10.0);
    if wa.focal_length <= 0.0
        && let Some(i) = info
    {
        if let Some(f) = i.focal_length {
            wa.focal_length = f;
            if let Some(f35) = i.focal_length_35mm {
                wa.crop_factor = (f35 / f).clamp(0.1, 10.0);
            }
        } else if let Some(f35) = i.focal_length_35mm {
            wa.focal_length = f35;
            wa.crop_factor = 1.0;
        }
    }
    Ok(wa)
}

/// Camera Raw settings (ACR names in camelCase).
pub fn raw_params(cmd: &str, p: &Value) -> Result<CameraRaw> {
    let mut q = p.clone();
    if let Value::Object(m) = &mut q {
        m.remove("layer");
    }
    let mut cr: CameraRaw = serde_json::from_value(q).map_err(|e| bad(cmd, format!("bad params: {e}")))?;
    // The noise stages turn these straight into a guided-filter radius and a
    // blur sigma, so an out-of-range value means unbounded work. Clamp to the
    // documented 0..100 (part of #707).
    cr.noise_luminance = cr.noise_luminance.clamp(0.0, 100.0);
    cr.noise_luminance_detail = cr.noise_luminance_detail.clamp(0.0, 100.0);
    cr.noise_color = cr.noise_color.clamp(0.0, 100.0);
    cr.noise_color_detail = cr.noise_color_detail.clamp(0.0, 100.0);
    // `exposure` becomes `2^exposure`, which overflows f32 to infinity from 128 up (and then
    // writes inf/NaN into 32-bit layers). Clamp to the documented -5..5.
    cr.exposure = cr.exposure.clamp(-5.0, 5.0);
    Ok(cr)
}

// ---------- pixels ----------

/// Largest area Camera Raw develops. Image-wide stages need a full-resolution working buffer.
pub const MAX_RAW_PIXELS: u64 = 400_000_000;

const RAW_BAND_PIXELS: usize = 256 * 1024;

/// The number of pixels in `area` if Camera Raw can develop it in one pass.
fn raw_pixels(area: Rect) -> Option<usize> {
    let n = u64::from(area.width()) * u64::from(area.height());
    (n <= MAX_RAW_PIXELS).then(|| usize::try_from(n).ok()).flatten()
}

/// Camera Raw on a surface over `area` (RGB / Gray via RGBA, at the surface's depth).
pub fn camera_raw_surface(surf: &Surface, area: Rect, p: &CameraRaw, ctx: &JobCtx) -> Result<Surface> {
    if area.is_empty() || p.is_identity() {
        return Ok(surf.clone());
    }
    let len = raw_pixels(area).ok_or_else(|| raw_area_error(area))?;
    let fmt = surf.format();
    let (w, h) = (area.width() as usize, area.height() as usize);
    let band_rows = (RAW_BAND_PIXELS / w).clamp(1, h.min(128));
    let band_pixels = w * band_rows;
    let independent = p.can_develop_in_bands();
    let develop_pixels = if independent { band_pixels } else { len };
    let rgba_bytes = develop_pixels as u64 * 16;
    let develop_height = if independent { band_rows } else { h };
    let develop_bytes = rgba_bytes.saturating_add(camera_raw::develop_scratch_bytes(area.width(), develop_height as u32, p));
    let output_bytes = area.tile_count().saturating_mul((photocraft_geom::TILE_SIZE as u64).pow(2) * fmt.bytes_per_pixel() as u64);
    let write_bytes = output_bytes.saturating_add(band_pixels as u64 * fmt.channels() as u64 * 4);
    let working_bytes = if independent { develop_bytes.saturating_add(write_bytes) } else { develop_bytes.max(rgba_bytes.saturating_add(write_bytes)) };
    let _working = photocraft_raster::memory::try_reserve_operation(working_bytes).map_err(EngineError::Other)?;
    ctx.check()?;

    let float = fmt.sample == SampleType::F32;
    let mut px = Vec::new();
    px.try_reserve_exact(develop_pixels).map_err(|_| photocraft_raster::AllocationError::NotEnoughMemory { bytes: rgba_bytes as usize })?;
    if !independent {
        px.resize(len, [0.0; 4]);
        surf.read_rgba_into(area, &mut px);
        ctx.check()?;
        camera_raw::develop(&mut px, w, h, p, float);
    }
    let n = fmt.channels();
    let mut out = surf.clone();
    let mut band = vec![0.0; band_pixels * n];
    let start = if independent { 0.0 } else { 0.8 };
    for y in (0..h).step_by(band_rows) {
        ctx.check()?;
        ctx.progress(start + (1.0 - start) * y as f32 / h as f32, "");
        let rows = band_rows.min(h - y);
        let band_area = Rect::from_xywh(area.x0, area.y0 + y as i32, area.width(), rows as u32);
        let developed = if independent {
            px.resize(rows * w, [0.0; 4]);
            surf.read_rgba_into(band_area, &mut px);
            camera_raw::develop(&mut px, w, rows, p, float);
            &px[..]
        } else {
            &px[y * w..(y + rows) * w]
        };
        let band = &mut band[..developed.len() * n];
        for (q, out) in developed.iter().zip(band.chunks_exact_mut(n)) {
            from_rgba_into(&fmt, *q, out);
        }
        out.try_write_region(band_area, band)?;
    }
    ctx.check()?;
    out.prune();
    Ok(out)
}

fn raw_area_error(area: Rect) -> EngineError {
    bad(RAW, format!("the image is too large for Camera Raw ({}×{} px; max {} megapixels)", area.width(), area.height(), MAX_RAW_PIXELS / 1_000_000))
}

/// Mixes `new` over `old` by the selection's coverage.
fn mix_by_selection(old: &Surface, mut out: Surface, sel: &Surface, ctx: &JobCtx) -> Result<Surface> {
    let area = old.content_bounds().union(&out.content_bounds());
    let fmt = out.format();
    let old = if old.format() == fmt { old.clone() } else { old.convert(fmt) };
    let n = fmt.channels();
    let (mut original, mut filtered, mut coverage) = (Vec::new(), Vec::new(), Vec::new());
    for tile in area.tiles() {
        ctx.check()?;
        let region = tile.rect().intersect(&area);
        old.read_region_into(region, &mut original);
        out.read_region_into(region, &mut filtered);
        sel.read_region_into(region, &mut coverage);
        for ((op, np), mask) in original.chunks_exact(n).zip(filtered.chunks_exact_mut(n)).zip(coverage.chunks_exact(sel.channels())) {
            let k = mask[0].clamp(0.0, 1.0);
            if !fmt.alpha {
                for c in 0..n {
                    np[c] = op[c] + (np[c] - op[c]) * k;
                }
                continue;
            }
            let a = n - 1;
            let alpha = op[a] + (np[a] - op[a]) * k;
            for c in 0..a {
                let pm = op[c] * op[a] + (np[c] * np[a] - op[c] * op[a]) * k;
                np[c] = if alpha > 0.0 { pm / alpha } else { 0.0 };
            }
            np[a] = alpha;
        }
        out.try_write_region(region, &filtered)?;
    }
    out.prune();
    Ok(out)
}

/// Smart-filter hook: re-applies a stored filter of this module (`None` for other ids).
pub fn apply_to_surface(id: &str, params: &Value, surf: &Surface, canvas: Rect, ctx: &JobCtx) -> Result<Option<Surface>> {
    match id {
        LENS => Ok(lens_params(id, params, canvas, None).ok().map(|p| lens::correct(surf, canvas, &p))),
        WIDE => Ok(wide_params(id, params, None).ok().map(|p| wideangle::apply(surf, canvas, &p, Interp::Bicubic))),
        RAW => raw_params(id, params).ok().map(|p| camera_raw_surface(surf, canvas, &p, ctx)).transpose(),
        _ => Ok(None),
    }
}

// ---------- commands ----------

fn target(s: &Session, p: &Value) -> Result<LayerId> {
    crate::commands::layer_param(s, p)
}

fn camera_info(doc: &Document) -> Option<exif::CameraInfo> {
    doc.metadata.exif.as_ref().map(|e| exif::read(e))
}

fn filterable(s: &Session) -> std::result::Result<(), String> {
    let d = s.active().ok_or("no document open")?;
    let id = d.active_layer.ok_or("no active layer")?;
    match &d.doc.layer(id).ok_or("no active layer")?.content {
        LayerContent::Raster(_) => Ok(()),
        LayerContent::Smart(sm) if sm.cache.is_some() => Ok(()),
        other => Err(format!("filters need a pixel layer (active layer is {} {} layer)", other.article(), other.kind_name())),
    }
}

fn raw_enabled(s: &Session) -> std::result::Result<(), String> {
    filterable(s)?;
    let d = s.active().ok_or("no document open")?;
    match d.doc.mode {
        ColorMode::Rgb | ColorMode::Grayscale => Ok(()),
        m => Err(format!("Camera Raw Filter needs an RGB or Grayscale document (this one is {m:?})")),
    }
}

/// Runs `f` on the target layer (pixel layer edited in place inside the selection; smart object
/// gets a smart filter with `stored` params).
fn run_filter(
    s: &mut Session,
    (cmd, label): (&'static str, &'static str),
    p: &Value,
    mut stored: Value,
    float_bg: bool,
    f: impl FnOnce(&Surface, Rect, &JobCtx) -> Result<Surface> + Send + 'static,
    finish: impl FnOnce(LayerId) -> Value + Send + 'static,
) -> Result<Value> {
    let id = target(s, p)?;
    let colors = crate::color_channels::target(s, p)?.is_some();
    if let Value::Object(m) = &mut stored {
        m.remove("layer");
    }
    let reserve_generic_working_set = cmd != RAW;
    let operation = move |doc: &mut Document, ctx: &JobCtx| {
        let _working = reserve_generic_working_set
            .then(|| photocraft_raster::memory::try_reserve_operation(doc.size.area().saturating_mul(64)).map_err(EngineError::Other))
            .transpose()?;
        ctx.check()?;
        let canvas = doc.bounds();
        let selection = doc.selection.clone();
        let locks = doc.effective_locks(id);
        let background = doc.is_background(id);
        let l = doc.layer_mut(id).ok_or(EngineError::NoLayer(id))?;
        // A pixel or full lock refuses the smart filter too, as it does for other filters.
        if locks.all || locks.pixels {
            return Err(EngineError::Other(format!("layer \"{}\" is locked", l.name)));
        }
        if let LayerContent::Smart(_) = l.content {
            let sf = SmartFilter { command: cmd.to_string(), params: stored.clone(), blend: photocraft_color::BlendMode::Normal, opacity: 1.0, visible: true };
            return crate::smart_cmds::add_smart_filter_in(doc, id, sf, selection.as_ref(), ctx);
        }
        // A Background layer gains transparency when the edge mode exposes it (as in Photoshop).
        if float_bg && background && !colors {
            l.locks.position = false;
            l.locks.transparency = false;
            l.name = "Layer 0".into();
        }
        let LayerContent::Raster(surf) = &mut l.content else {
            return Err(EngineError::Other(format!("{label} needs a pixel layer")));
        };
        let out = f(surf, canvas, ctx)?;
        *surf = match &selection {
            Some(sel) => mix_by_selection(surf, out, sel, ctx)?,
            None => out,
        };
        Ok(())
    };
    if reserve_generic_working_set {
        s.edit(label, |doc, _| operation(doc, &JobCtx::new()))?;
        Ok(finish(id))
    } else {
        crate::jobs::edit_job(s, label, move |doc, _, ctx| operation(doc, ctx), move |()| finish(id))
    }
}

fn lens_correction(s: &mut Session, p: &Value) -> Result<Value> {
    let st = s.active().ok_or(EngineError::NoDocument)?;
    let frame = st.doc.bounds();
    let info = camera_info(&st.doc);
    let lc = lens_params(LENS, p, frame, info.as_ref())?;
    let stored = resolved_lens_params(p, &lc, profile_focal(LENS, p, info.as_ref())?);
    let t0 = Stopwatch::start();
    let report = json!({"profile": lc.profile.as_ref().map(|p| p.name.clone()), "angle": lc.angle, "scale": lc.scale, "params": stored});
    run_filter(
        s,
        (LENS, "Lens Correction"),
        p,
        stored,
        matches!(lc.edge, EdgeMode::Transparency),
        move |surf, canvas, _| Ok(lens::correct(surf, canvas, &lc)),
        move |id| filter_report(report, id, t0),
    )
}

fn adaptive_wide_angle(s: &mut Session, p: &Value) -> Result<Value> {
    let st = s.active().ok_or(EngineError::NoDocument)?;
    let frame = st.doc.bounds();
    let info = camera_info(&st.doc);
    let wa = wide_params(WIDE, p, info.as_ref())?;
    let t0 = Stopwatch::start();
    let mesh = wideangle::solve(&wa, frame);
    let cam = wideangle::Camera::new(&wa, frame);
    let mut stored = serde_json::to_value(&wa).unwrap_or(Value::Null);
    if let Some(l) = p.get("layer") {
        stored["layer"] = l.clone();
    }
    let interp = Interp::parse(p.get("interpolation").and_then(Value::as_str).unwrap_or("bicubic"));
    let model = match cam.model {
        wideangle::WideModel::Fisheye => "fisheye",
        wideangle::WideModel::Perspective => "perspective",
        wideangle::WideModel::FullSpherical => "fullSpherical",
        wideangle::WideModel::Auto => "auto",
    };
    let mut report_params = stored.clone();
    if let Some(m) = report_params.as_object_mut() {
        m.remove("layer");
    }
    let report = json!({
        "model": model,
        "focalPx": cam.f,
        "constraints": wa.constraints.len(),
        "curves": mesh.curves,
        "residual": mesh.residual,
        "params": report_params,
    });
    run_filter(
        s,
        (WIDE, "Adaptive Wide Angle"),
        p,
        stored,
        true,
        move |surf, canvas, _| {
            let tris = mesh.triangles();
            Ok(if canvas == frame {
                photocraft_algo::warp::warp_triangles(surf, canvas, &mesh.verts, &tris, interp)
            } else {
                wideangle::apply(surf, canvas, &wa, interp)
            })
        },
        move |id| filter_report(report, id, t0),
    )
}

fn filter_report(mut report: Value, layer: LayerId, start: Stopwatch) -> Value {
    report["layer"] = json!(layer.0);
    report["ms"] = json!(start.ms());
    report
}

/// The transfer curve Camera Raw decodes `doc`'s values with ([`CameraRaw::encoding_gamma`]):
/// ProPhoto's gamma 1.8 (raws open in it), Adobe RGB's 563/256, 1 for linear sRGB, else 0 for
/// the sRGB curve.
pub fn encoding_gamma(doc: &Document) -> f32 {
    use photocraft_cms::Builtin;
    let profile = crate::color_cmds::document_profile(doc);
    [(Builtin::ProPhotoCompat, 1.8), (Builtin::AdobeRgbCompat, 563.0 / 256.0), (Builtin::LinearSrgb, 1.0)]
        .into_iter()
        .find(|(b, _)| profile.same_colors(b.profile()))
        .map_or(0.0, |(_, g)| g)
}

fn camera_raw_cmd(s: &mut Session, p: &Value) -> Result<Value> {
    // The document's transfer curve goes with the settings, so a Smart Filter keeps it.
    let mut p = p.clone();
    if p.get("encodingGamma").is_none()
        && let Some(g) = s.active().map(|d| encoding_gamma(&d.doc)).filter(|g| *g > 0.0)
        && let Value::Object(m) = &mut p
    {
        m.insert("encodingGamma".into(), json!((f64::from(g) * 1e4).round() / 1e4));
    }
    let p = &p;
    let cr = raw_params(RAW, p)?;
    // New settings are strict; stored Smart Filters re-apply through the lenient `raw_params`.
    cr.validate().map_err(|e| bad(RAW, e))?;
    let t0 = Stopwatch::start();
    let identity = cr.is_identity();
    run_filter(
        s,
        (RAW, "Camera Raw Filter"),
        p,
        p.clone(),
        false,
        move |surf, canvas, ctx| camera_raw_surface(surf, canvas.union(&surf.content_bounds()), &cr, ctx),
        move |id| json!({"layer": id.0, "identity": identity, "ms": t0.ms()}),
    )
}

fn lens_batch(s: &mut Session, p: &Value) -> Result<Value> {
    let inputs = crate::file_cmds::batch_inputs(p, LENS_BATCH)?;
    let output = crate::file_cmds::str_param(p, "output", LENS_BATCH)?.to_string();
    let format = p.get("format").and_then(Value::as_str).unwrap_or("same").to_string();
    let mut params = p.clone();
    if let Value::Object(m) = &mut params {
        for k in ["input", "files", "output", "format", "quality"] {
            m.remove(k);
        }
        // Batch default: the EXIF-driven profile, as Photoshop's dialog suggests.
        m.entry("profile").or_insert(json!("auto"));
    }
    let r = crate::file_cmds::process_files(s, &inputs, &output, &format, crate::file_cmds::SaveOpts::from_params(s, p, LENS_BATCH)?, "", &|scratch| {
        if scratch.active().is_some_and(|d| d.doc.layers.len() > 1) {
            scratch.execute("layer.flattenImage", json!({}))?;
        }
        scratch.execute(LENS, params.clone())?;
        Ok(())
    });
    Ok(r)
}

const LENS_DOC: &str = r##"{"profile":"none|auto|generic","focalLength":mm=0,"correctDistortion":bool=true,"correctVignette":bool=true,"correctCA":bool=true,"autoScale":bool=false,"distortion":-100..100=0,"redCyan":-100..100=0,"blueYellow":-100..100=0,"vignetteAmount":-100..100=0,"vignetteMidpoint":0..100=50,"vertical":-100..100=0,"horizontal":-100..100=0,"angle":-180..180=0,"scale":50..150=100,"edge":"transparency|edgeExtension|black|white","straighten":[[x,y],[x,y]]?}"##;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: LENS,
            label: "Lens Correction…",
            menu: &["Filter"],
            shortcut: Some("Cmd+Shift+R"),
            params: LENS_DOC,
            enabled: filterable,
            run: lens_correction,
            journal: true,
        },
        CommandSpec {
            id: WIDE,
            label: "Adaptive Wide Angle…",
            menu: &["Filter"],
            shortcut: Some("Cmd+Alt+Shift+A"),
            params: r##"{"model":"auto|fisheye|perspective|fullSpherical","focalLength":0..200=0,"cropFactor":0.1..10=1,"scale":50..150=100,"constraints":[{"a":[x,y],"b":[x,y],"orientation":"free|horizontal|vertical"}]}"##,
            enabled: filterable,
            run: adaptive_wide_angle,
            journal: true,
        },
        CommandSpec {
            id: RAW,
            label: "Camera Raw Filter…",
            menu: &["Filter"],
            shortcut: Some("Cmd+Shift+A"),
            params: r##"{"temperature":-100..100=0,"tint":-100..100=0,"exposure":-5..5=0,"contrast":-100..100=0,"highlights":-100..100=0,"shadows":-100..100=0,"whites":-100..100=0,"blacks":-100..100=0,"texture":-100..100=0,"clarity":-100..100=0,"dehaze":-100..100=0,"vibrance":-100..100=0,"saturation":-100..100=0,"curveHighlights":-100..100=0,"curveLights":-100..100=0,"curveDarks":-100..100=0,"curveShadows":-100..100=0,"curveSplits":[25,50,75],"pointCurve":[[in,out]],"pointCurveRed":[[in,out]],"pointCurveGreen":[[in,out]],"pointCurveBlue":[[in,out]],"hslHue":[8],"hslSat":[8],"hslLum":[8],"gradeShadows":{"hue":deg,"sat":0..100,"lum":-100..100},"gradeMidtones":{},"gradeHighlights":{},"gradeGlobal":{},"gradeBlending":0..100=50,"gradeBalance":-100..100=0,"shadowTint":-100..100=0,"calibrationHue":[red,green,blue] -100..100,"calibrationSat":[red,green,blue] -100..100 (the Calibration panel: Shadows tint and the primaries' hue and saturation),"sharpenAmount":0..150=0,"sharpenRadius":0.5..3=1,"sharpenDetail":0..100=25,"sharpenMasking":0..100=0,"noiseLuminance":0..100=0,"noiseLuminanceDetail":0..100=50,"noiseColor":0..100=0,"noiseColorDetail":0..100=50,"grainAmount":0..100=0,"grainSize":0..100=25,"grainRoughness":0..100=50,"vignetteAmount":-100..100=0,"vignetteMidpoint":0..100=50,"vignetteRoundness":-100..100=0,"vignetteFeather":0..100=50,"vignetteHighlights":0..100=0,"vignetteStyle":"highlightPriority|colorPriority|paintOverlay","seed":u32=0}"##,
            enabled: raw_enabled,
            run: camera_raw_cmd,
            journal: true,
        },
        CommandSpec {
            id: LENS_BATCH,
            label: "Lens Correction…",
            menu: &["File", "Automate"],
            shortcut: None,
            params: r##"{"input":folder|[files],"output":folder,"format":"same|jpg|png|tif|psd","quality":0..12?, …Filter › Lens Correction params ("profile" defaults to "auto")}"##,
            enabled: crate::file_cmds::native,
            run: lens_batch,
            journal: true,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(depth: u32) -> Session {
        let mut s = Session::new();
        s.execute("file.new", json!({"width": 120, "height": 80, "depth": depth})).unwrap();
        s.execute("layer.new.layer", json!({"name": "grid"})).unwrap();
        s.edit("grid", |doc, active| {
            let surf = doc.layer_mut(active.unwrap()).unwrap().surface_mut().unwrap();
            let fmt = surf.format();
            for y in 0..80 {
                for x in 0..120 {
                    let v = if x % 12 < 2 || y % 12 < 2 { 0.9 } else { 0.35 };
                    surf.write_pixel(x, y, &photocraft_raster::from_rgba(&fmt, [v, v * 0.9, v * 0.7, 1.0]));
                }
            }
            Ok(())
        })
        .unwrap();
        s
    }

    fn active_px(s: &Session, x: i32, y: i32) -> [f32; 4] {
        let d = s.active().unwrap();
        d.doc.layer(d.active_layer.unwrap()).unwrap().surface().unwrap().rgba(x, y)
    }

    #[test]
    fn lens_correction_runs_undoes_and_resolves_profiles() {
        for depth in [8, 16, 32] {
            let mut s = session(depth);
            assert!(s.is_enabled(LENS));
            let before = active_px(&s, 1, 1);
            let r = s.execute(LENS, json!({"distortion": -40, "vignetteAmount": -50})).unwrap();
            assert!(r["ms"].as_f64().is_some());
            let after = active_px(&s, 1, 1);
            assert!(after[3] < 0.5, "depth {depth}: corner cleared by transparency edge: {after:?}");
            s.undo();
            assert_eq!(active_px(&s, 1, 1), before);
        }
        // EXIF-driven auto profile.
        let mut s = session(8);
        s.edit("exif", |doc, _| {
            doc.metadata.exif =
                Some(std::sync::Arc::new(exif::build(&exif::CameraInfo { focal_length: Some(16.0), focal_length_35mm: Some(24.0), ..Default::default() })));
            Ok(())
        })
        .unwrap();
        let r = s.execute(LENS, json!({"profile": "auto", "autoScale": true, "edge": "edgeExtension"})).unwrap();
        assert_eq!(r["params"]["profile"], "generic");
        assert_eq!(r["params"]["focalLength"], 24.0);
        assert!(r["scale"].as_f64().unwrap() >= 100.0);
        let r = s.execute(LENS, json!({"straighten": [[0, 0], [100, 5]]})).unwrap();
        assert!((r["angle"].as_f64().unwrap() + 2.862).abs() < 0.01, "{r}");
        assert!(s.execute(LENS, json!({"edge": "rainbow"})).is_err());
        assert!(s.execute(LENS, json!({"profile": "zeiss"})).is_err());
    }

    #[test]
    fn lens_correction_as_smart_filter() {
        let mut s = session(8);
        s.execute("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
        let r = s.execute(LENS, json!({"vignetteAmount": 80, "edge": "edgeExtension"})).unwrap();
        let d = s.active().unwrap();
        let l = d.doc.layer(LayerId(r["layer"].as_u64().unwrap())).unwrap();
        let LayerContent::Smart(sm) = &l.content else { panic!("smart") };
        assert_eq!(sm.smart_filters.len(), 1);
        assert_eq!(sm.smart_filters[0].command, LENS);
        let corner = active_px(&s, 3, 3);
        assert!(corner[0] > 0.4, "{corner:?}");
    }

    #[test]
    fn lens_smart_filter_keeps_the_exact_focal_length() {
        // A generic profile at a fractional focal length, and the auto profile from EXIF.
        let generic = json!({"profile": "generic", "focalLength": 27.4, "edge": "edgeExtension"});
        let auto = json!({"profile": "auto", "edge": "edgeExtension"});
        for (p, focal) in [(generic, 27.4), (auto, 18.5)] {
            let mut s = session(8);
            s.edit("exif", |doc, _| {
                doc.metadata.exif = Some(std::sync::Arc::new(exif::build(&exif::CameraInfo { focal_length: Some(18.5), ..Default::default() })));
                Ok(())
            })
            .unwrap();
            let d = s.active().unwrap();
            let src = d.doc.layer(d.active_layer.unwrap()).unwrap().surface().unwrap().clone();
            let (frame, info) = (d.doc.bounds(), camera_info(&d.doc));
            s.execute("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
            let r = s.execute(LENS, p.clone()).unwrap();
            assert_eq!(r["params"]["focalLength"], focal, "{r}");
            // Re-rendering from the stored params gives the pixels the command rendered.
            let d = s.active().unwrap();
            let LayerContent::Smart(sm) = &d.doc.layer(LayerId(r["layer"].as_u64().unwrap())).unwrap().content else { panic!("smart") };
            let original = lens::correct(&src, frame, &lens_params(LENS, &p, frame, info.as_ref()).unwrap());
            let rerender = apply_to_surface(LENS, &sm.smart_filters[0].params, &src, frame, &JobCtx::new()).unwrap().unwrap();
            assert!(original == rerender, "re-render differs for {p}");
        }
    }

    #[test]
    fn locked_smart_objects_refuse_lens_filters() {
        // As other filters do: a pixel or full lock (the layer's own or its group's) refuses the
        // smart filter, leaving the layer and the history as they were.
        let filters = [(LENS, json!({"distortion": 10})), (WIDE, json!({"model": "perspective", "scale": 90})), (RAW, json!({"saturation": -100}))];
        for lock in [json!({"all": true}), json!({"pixels": true})] {
            for on_group in [false, true] {
                for (cmd, p) in &filters {
                    let mut s = session(8);
                    s.execute("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
                    let layer = s.active().unwrap().active_layer.unwrap();
                    if on_group {
                        s.execute("layer.new.groupFromLayers", json!({})).unwrap();
                    }
                    s.execute("layer.lockLayers", lock.clone()).unwrap();
                    s.execute("layer.select", json!({"layer": layer.0})).unwrap();
                    let locks = s.active().unwrap().doc.effective_locks(layer);
                    assert!(locks.all || locks.pixels, "the lock reaches the smart object ({lock}, group: {on_group})");
                    let steps = s.active().unwrap().history.past_len();
                    let r = s.execute(cmd, p.clone());
                    assert!(r.is_err(), "{cmd} edited a smart object locked with {lock} (group: {on_group}): {r:?}");
                    let st = s.active().unwrap();
                    let LayerContent::Smart(sm) = &st.doc.layer(layer).unwrap().content else { panic!("not smart") };
                    assert!(sm.smart_filters.is_empty(), "{cmd} {lock} group: {on_group}");
                    assert_eq!(st.history.past_len(), steps, "{cmd} {lock} group: {on_group}: no history step");
                }
            }
        }
    }

    #[test]
    fn adaptive_wide_angle_straightens() {
        let mut s = session(8);
        let r = s
            .execute(WIDE, json!({"model": "fisheye", "focalLength": 10, "constraints": [{"a": [10, 15], "b": [110, 15], "orientation": "horizontal"}]}))
            .unwrap();
        assert_eq!(r["model"], "fisheye");
        assert!(r["residual"].as_f64().unwrap() < 2.0, "{r}");
        assert!(s.execute(WIDE, json!({"constraints": [{"a": [0, 0]}]})).is_err());
        // Smart filter re-render.
        let mut s = session(16);
        s.execute("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
        s.execute(WIDE, json!({"model": "perspective", "scale": 90})).unwrap();
        assert!(active_px(&s, 1, 1)[3] < 0.5);
    }

    #[test]
    fn camera_raw_filter_on_layers_selection_and_smart_objects() {
        for depth in [8, 16, 32] {
            let mut s = session(depth);
            assert!(s.is_enabled(RAW));
            let before = active_px(&s, 60, 40);
            s.execute(RAW, json!({"exposure": 1.0, "vibrance": 30, "clarity": 20})).unwrap();
            let after = active_px(&s, 60, 40);
            assert!(after[1] > before[1] + 0.05, "depth {depth}: {before:?} → {after:?}");
            s.undo();
        }
        // Selection limits it.
        let mut s = session(8);
        s.execute("select.rect", json!({"x": 0, "y": 0, "width": 60, "height": 80})).unwrap();
        let inside_before = active_px(&s, 10, 40);
        let outside_before = active_px(&s, 100, 40);
        s.execute(RAW, json!({"exposure": -1.0})).unwrap();
        assert!(active_px(&s, 10, 40)[1] < inside_before[1]);
        assert_eq!(active_px(&s, 100, 40), outside_before);
        assert!(s.execute(RAW, json!({"exposure": "bright"})).is_err());
        let legacy_curve = json!([[0, 0], [60, 40], [60, 200], [255, 255]]);
        assert!(s.execute(RAW, json!({"pointCurve": legacy_curve})).is_err(), "new curves are validated");
        // A curve an older editor saved must still re-apply as a Smart Filter.
        let surf = s.active().unwrap().doc.layer(s.active().unwrap().active_layer.unwrap()).unwrap().surface().unwrap().clone();
        let stored = apply_to_surface(RAW, &json!({"pointCurve": legacy_curve, "exposure": 1.0}), &surf, Rect::new(0, 0, 120, 80), &JobCtx::new()).unwrap();
        assert!(stored.is_some(), "a stored legacy curve must not drop the whole filter");
        // Smart filter.
        let mut s = session(8);
        s.execute("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
        s.execute(RAW, json!({"saturation": -100})).unwrap();
        let p = active_px(&s, 60, 40);
        assert!((p[0] - p[2]).abs() < 0.01, "{p:?}");
    }

    /// A document taller than the write-out band (128 rows) develops the same at and across
    /// the band boundaries: the band loop was added to halve the pipeline's peak memory
    /// ("not enough memory" on a 15 MP tablet document), and a seam would hide there.
    #[test]
    fn camera_raw_develops_across_write_band_boundaries() {
        let mut s = Session::new();
        s.execute("file.new", json!({"width": 64, "height": 300, "depth": 8})).unwrap();
        s.execute("layer.new.layer", json!({"name": "field"})).unwrap();
        s.edit("field", |doc, active| {
            let surf = doc.layer_mut(active.unwrap()).unwrap().surface_mut().unwrap();
            let fmt = surf.format();
            for y in 0..300 {
                for x in 0..64 {
                    let v = 0.3 + (x % 16) as f32 / 40.0;
                    surf.write_pixel(x, y, &photocraft_raster::from_rgba(&fmt, [v, v * 0.85, v * 0.6, 1.0]));
                }
            }
            Ok(())
        })
        .unwrap();
        s.execute(RAW, json!({"exposure": 0.8, "shadows": 30})).unwrap();
        // The same column, one row apart across every boundary, stays a smooth gradient: a
        // seam would step. Rows 0, 127|128, 255|256 (band edges) and the last partial band's
        // edge 299|298.
        for y in [0usize, 127, 128, 255, 256, 298, 299] {
            let here = active_px(&s, 32, y as i32);
            let next = active_px(&s, 32, (y + 1).min(299) as i32);
            assert!((here[1] - next[1]).abs() < 0.05, "row {y}: {here:?} vs {next:?}");
            assert!(here[1] > 0.0, "row {y} developed: {here:?}");
        }
        // Undo restores the field exactly (the write covered every row).
        s.undo();
        assert!((active_px(&s, 32, 150)[1] - 0.255).abs() < 0.02, "restored");
    }

    #[test]
    fn camera_raw_decodes_light_with_the_documents_curve() {
        // A raw opens in ProPhoto (gamma 1.8): the filter keeps that with its settings, so Whites,
        // Blacks, Shadows and Highlights work on the same light as when it was applied.
        let mut s = session(16);
        s.execute("edit.assignProfile", json!({"profile": "prophoto-compat"})).unwrap();
        assert_eq!(encoding_gamma(&s.active().unwrap().doc), 1.8);
        s.execute("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
        s.execute(RAW, json!({"shadows": 40, "whites": -30})).unwrap();
        let d = s.active().unwrap();
        let filters = match &d.doc.layer(d.active_layer.unwrap()).unwrap().content {
            LayerContent::Smart(so) => so.smart_filters.clone(),
            _ => panic!("smart object expected"),
        };
        assert_eq!(filters[0].params["encodingGamma"], json!(1.8));
        // sRGB documents use the sRGB curve, the default, and store nothing.
        let mut s = session(8);
        assert_eq!(encoding_gamma(&s.active().unwrap().doc), 0.0);
        s.execute("layer.smartObjects.convertToSmartObject", json!({})).unwrap();
        s.execute(RAW, json!({"shadows": 40})).unwrap();
        let d = s.active().unwrap();
        if let LayerContent::Smart(so) = &d.doc.layer(d.active_layer.unwrap()).unwrap().content {
            assert!(so.smart_filters[0].params.get("encodingGamma").is_none());
        }
    }

    #[test]
    fn camera_raw_rejects_an_area_too_large_to_develop() {
        // #962: `area.width() * area.height()` overflowed u32 on a legal 65536×65536 canvas,
        // so `run` panicked and dispatch reported an internal error.
        let mut s = Session::new();
        s.execute("file.new", json!({"width": 8, "height": 8, "background": "transparent"})).unwrap();
        s.execute("image.canvasSize", json!({"width": 65536, "height": 65536, "extensionColor": "transparent"})).unwrap();
        let err = s.execute(RAW, json!({"exposure": 1})).unwrap_err();
        assert!(matches!(err, EngineError::BadParams { .. }), "{err}");
        assert!(err.to_string().contains("too large"), "{err}");
        // The surface function also reports an oversized area before allocating.
        let d = s.active().unwrap();
        let surf = d.doc.layer(d.active_layer.unwrap()).unwrap().surface().unwrap();
        let cr = raw_params(RAW, &json!({"exposure": 1})).unwrap();
        let error = camera_raw_surface(surf, Rect::from_xywh(0, 0, 65536, 65536), &cr, &JobCtx::new()).unwrap_err();
        assert!(matches!(error, EngineError::BadParams { .. }));
        // A normal document still develops.
        let mut s = session(8);
        s.execute(RAW, json!({"exposure": 1})).unwrap();
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn lens_correction_batch_over_files() {
        let dir = std::env::temp_dir().join(format!("pc-lens-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("in")).unwrap();
        let mut s = session(8);
        s.execute("layer.flattenImage", json!({})).unwrap();
        for k in 0..2 {
            let path = dir.join("in").join(format!("shot{k}.png"));
            crate::file_cmds::save_doc(&s.active().unwrap().doc, path.to_str().unwrap(), None).unwrap();
        }
        let r = s
            .execute(
                LENS_BATCH,
                json!({"input": dir.join("in").to_str().unwrap(), "output": dir.join("out").to_str().unwrap(), "vignetteAmount": 60, "edge": "edgeExtension"}),
            )
            .unwrap();
        assert_eq!(r["files"].as_array().unwrap().len(), 2, "{r}");
        assert!(r["errors"].as_array().unwrap().is_empty());
        assert!(dir.join("out").join("shot0.png").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
