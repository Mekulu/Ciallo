use skia_safe::{BlendMode, Canvas, ClipOp, Color, IRect, Matrix, Paint, Path, Picture, PictureRecorder, Rect};
use std::cell::{Cell, RefCell};
use crate::design::context::{Region, UiCtx};

// The matte is recorded in the same coordinate space as the foreground.
struct Coverage {
    bounds: Rect,
    layers: Vec<(Region, PictureRecorder)>,
    clips: Vec<(Path, ClipOp, bool)>,
    key: Option<MatteKey>,
}

// Compare the exact inputs to each draw, in order. A fresh SkPicture ID alone
// cannot distinguish a changed lens from a redraw of the text above it.
#[derive(Clone, PartialEq)]
struct Face {
    region: Region,
    clip: IRect,
    clips: Vec<(Path, ClipOp, bool)>,
    matrix: Matrix,
    path: Path,
    channel: Color,
    alpha: f32,
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct MatteKey {
    bounds: Rect,
    faces: Vec<Face>,
}

#[derive(Clone)]
pub(crate) struct Matte {
    layers: Vec<(Region, Picture)>,
    pub(crate) key: Option<MatteKey>,
}

impl Matte {
    pub(crate) fn draw(&self, canvas: &Canvas, includes: impl Fn(Region) -> bool) {
        for (region, picture) in &self.layers {
            if includes(*region) { canvas.draw_picture(picture, None, None); }
        }
    }
}

thread_local! {
    static COVERAGE: RefCell<Option<Coverage>> = const { RefCell::new(None) };
    static COVERAGE_OPACITY: Cell<f32> = const { Cell::new(1.0) };
    static RECORDING_PAGE: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn record<R>(bounds: Rect, draw: impl FnOnce() -> R) -> (R, Option<Matte>) {
    let key = (!RECORDING_PAGE.get()).then(|| MatteKey { bounds, faces: Vec::new() });
    let previous = COVERAGE.replace(Some(Coverage { bounds, layers: Vec::new(), clips: Vec::new(), key }));
    let result = super::surface::scoped(&COVERAGE_OPACITY, 1.0, draw);
    let matte = COVERAGE.replace(previous).expect("active coverage recording");
    let layers: Vec<_> = matte.layers.into_iter().filter_map(|(region, mut layer)| {
        layer.finish_recording_as_picture(None).map(|picture| (region, picture))
    }).collect();
    (result, (!layers.is_empty()).then_some(Matte { layers, key: matte.key }))
}

pub(crate) fn record_page(bounds: Rect, draw: impl FnOnce()) -> Option<Picture> {
    if !COVERAGE.with_borrow(Option::is_some) {
        draw();
        return None;
    }
    let mut matte = super::surface::scoped(&RECORDING_PAGE, true, || record(bounds, draw).1)?;
    if matte.layers.len() == 1 { return matte.layers.pop().map(|(_, picture)| picture); }
    let mut recorder = PictureRecorder::new();
    matte.draw(recorder.begin_recording(bounds, false), |_| true);
    recorder.finish_recording_as_picture(None)
}

pub(crate) fn live_lenses() -> bool {
    !RECORDING_PAGE.get() && COVERAGE_OPACITY.get() >= 1.0 && COVERAGE.with_borrow(Option::is_some)
        && crate::design::context::UiCtx::current().liquidglass.control_strength() > 0.0
}

pub(crate) fn opacity_scope(alpha: f32) -> super::surface::ScopedCell<f32> {
    super::surface::ScopedCell::enter(&COVERAGE_OPACITY, COVERAGE_OPACITY.get() * alpha)
}

pub(crate) struct CoverageClip(bool);

impl Drop for CoverageClip {
    fn drop(&mut self) {
        if self.0 { COVERAGE.with_borrow_mut(|layer| { layer.as_mut().unwrap().clips.pop(); }); }
    }
}

pub(crate) fn clip_rect(canvas: &Canvas, rect: Rect, op: ClipOp, aa: bool) -> CoverageClip {
    coverage_clip(canvas, || Path::rect(rect, None), op, aa)
}

pub(crate) fn clip_path(canvas: &Canvas, path: &Path, op: ClipOp, aa: bool) -> CoverageClip {
    coverage_clip(canvas, || path.clone(), op, aa)
}

fn coverage_clip(canvas: &Canvas, path: impl FnOnce() -> Path, op: ClipOp, aa: bool) -> CoverageClip {
    CoverageClip(COVERAGE.with_borrow_mut(|layer| {
        let Some(layer) = layer else { return false; };
        let path = path().with_transform(&canvas.local_to_device_as_3x3());
        layer.clips.push((path, op, aa));
        true
    }))
}

fn paint_coverage<'a>(source: &Canvas, draw: impl FnOnce(&Canvas, f32) -> Option<(&'a Path, Color, f32)>) {
    COVERAGE.with_borrow_mut(|layer| {
        let Some(layer) = layer else { return; };
        let Some(clip) = source.device_clip_bounds() else { return; };
        let alpha = COVERAGE_OPACITY.get();
        if alpha <= 0.0 { return; }

        let region = UiCtx::current().region;
        let index = layer.layers.iter().position(|(active, _)| *active == region).unwrap_or_else(|| {
            let mut recorder = PictureRecorder::new();
            recorder.begin_recording(layer.bounds, false);
            layer.layers.push((region, recorder));
            layer.layers.len() - 1
        });
        let canvas = layer.layers[index].1.recording_canvas().expect("coverage canvas");
        canvas.save();
        canvas.clip_irect(clip, ClipOp::Intersect);
        for (path, op, aa) in &layer.clips {
            canvas.clip_path(path, *op, *aa);
        }
        let matrix = source.local_to_device_as_3x3();
        canvas.concat(&matrix);
        let face = draw(canvas, alpha);
        canvas.restore();
        if let Some(key) = &mut layer.key {
            if let Some((path, channel, alpha)) = face {
                key.faces.push(Face {
                    region, clip, clips: layer.clips.clone(), matrix, path: path.clone(), channel, alpha,
                });
            } else {
                // Replayed pages can contain nested transforms, blur and animated opacity.
                layer.key = None;
            }
        }
    });
}

pub(crate) fn record_face(canvas: &Canvas, path: &Path, opacity: f32) {
    record_channel(canvas, path, opacity, Color::GREEN);
}

pub(crate) fn record_inner_face(canvas: &Canvas, path: &Path, opacity: f32) {
    record_channel(canvas, path, opacity, Color::BLUE);
}

fn record_channel(canvas: &Canvas, path: &Path, opacity: f32, channel: Color) {
    if opacity <= 0.0 { return; }
    paint_coverage(canvas, |canvas, alpha| {
        let mut paint = Paint::default();
        // Each channel accumulates coverage without erasing the other.
        let alpha = alpha * opacity;
        paint.set_anti_alias(true).set_color(channel).set_alpha_f(alpha)
            .set_blend_mode(BlendMode::Screen);
        canvas.draw_path(path, &paint);
        Some((path, channel, alpha))
    });
}

pub(crate) fn replay(
    source: &Canvas, picture: &Picture, bounds: Rect, ink: crate::motion::InkFrame, origin: (f32, f32),
) {
    paint_coverage(source, |canvas, alpha| {
        crate::motion::draw_with_ink(canvas, bounds, crate::motion::InkFrame {
            opacity: ink.opacity * alpha, ..ink
        }, origin, |canvas| { canvas.draw_picture(picture, None, None); });
        None
    });
}
