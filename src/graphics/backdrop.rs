//! Windows 原生桌面毛玻璃实时背景合成管线（独立无层背景窗 + `Windows.UI.Composition` `HostBackdropBrush` + D2D1 效果链）。
//!
//! 为什么采用「独立无层背景窗（Twin-HWND Non-Layered Backdrop）」架构：
//! - 主前景窗为了跨进程点击穿透必须保留 `WS_EX_LAYERED | WS_EX_TRANSPARENT`，而 Windows 11 DWM 在带
//!   `WS_EX_LAYERED` 的窗口上会阻断 `HostBackdropBrush`（导致背景变黑失去真实模糊）；
//! - 因此为每个需要毛玻璃的覆盖窗创建一个紧贴其 Z 序正下方的纯 `WS_EX_NOREDIRECTIONBITMAP` 背景窗
//!   （无 `WS_EX_LAYERED`、启用 `DWMWA_USE_HOSTBACKDROPBRUSH` 与 `DwmExtendFrameIntoClientArea(-1)`），
//!   仅在展开面板出现时显示且尺寸严格收紧到展开面板包围盒，收起态 38 DIP 灵动岛时直接 `SW_HIDE` 零开销。
//!
//! 光学配方（通透晶雾玻璃）：
//! 系统背景模糊后使用固定偏色与亮部压缩。

use crate::config::{GlassProfile, GlassRegion, ShellMaterial};
use skia_safe::{Contains, Matrix, Paint, Path, PathBuilder, PathOp, Point, Rect};
use skia_safe::path::{Iter, Verb};
use std::cell::{Cell, RefCell};
use std::sync::Once;
use windows::core::{implement, w, GUID, HSTRING, Interface, PCWSTR, Ref, Result as WinResult};
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::{IGeometrySource2D, IGeometrySource2D_Impl};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl,
};
use windows::System::{DispatcherQueue, DispatcherQueueController};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBackdropBrush, CompositionBrush, CompositionEffectBrush,
    CompositionEffectSourceParameter, CompositionGeometricClip, CompositionPath,
    CompositionPathGeometry, Compositor, ContainerVisual, SpriteVisual,
};
use windows::Win32::Foundation::{E_INVALIDARG, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1ColorMatrix, CLSID_D2D1GammaTransfer, CLSID_D2D1GaussianBlur,
    D2D1CreateFactory, ID2D1Factory, ID2D1Geometry, D2D1_FACTORY_TYPE_MULTI_THREADED,
    D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED, D2D1_QUADRATIC_BEZIER_SEGMENT,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
    D2D1_FILL_MODE_ALTERNATE, D2D1_FILL_MODE_WINDING,
};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_USE_HOSTBACKDROPBRUSH,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    IGeometrySource2DInterop, IGeometrySource2DInterop_Impl,
    IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
    GRAPHICS_EFFECT_PROPERTY_MAPPING, GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT,
};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SetWindowPos, ShowWindow,
    HTTRANSPARENT, MA_NOACTIVATE, SET_WINDOW_POS_FLAGS, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, WM_MOUSEACTIVATE, WM_NCHITTEST,
    WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};
use windows_numerics::{Vector2, Vector3};

/// 背景层使用与前景相同的轮廓，坐标为主窗口局部物理像素。
#[derive(Clone, PartialEq)]
pub struct BackdropRegion {
    /// Device transform and DIP capsule data for the active Liquid Glass side transition.
    pub(super) island_field: Option<[[f32; 4]; 4]>,
    pub(super) path: Path,
    pub(super) rect: Rect,
    pub opacity: f32,
    pub(super) shell_profile: ShellProfile,
    pub(super) region: crate::config::GlassRegion,
    pub(super) material: ShellMaterial,
    pub(super) sample: Option<GlassProfile>,
    pub(super) rounded: Option<RoundedBackdrop>,
    layer: Layer,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct RoundedBackdrop {
    /// Full optical bounds before viewport clipping, in device pixels.
    pub bounds: Rect,
    pub radius: f32,
    pub corner: Option<super::shape::OpticalCorner>,
}

impl BackdropRegion {
    pub(super) fn needs_contour_depth(&self) -> bool {
        self.island_field.is_none() && self.rounded.is_none() && self.shell_profile.uses_contour()
    }

    fn brush_slot(&self) -> usize {
        if self.sample.is_some() { GlassRegion::ALL.len() } else { self.region as usize }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Layer { Dark, Liquid, LiquidEdge, LiquidGlass, Studio }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ShellProfile {
    /// Select Clear or Regular from the shell's logical size.
    Auto,
    /// A compact control or lightweight popover, regardless of its height.
    Clear,
    /// Compact taskbar cap.
    TaskbarCapsule,
    /// The Liquid Glass provider strip follows its real Skia contour around the corners.
    QuotaSelector,
    /// Use the animated silhouette for the joining and separating islands.
    Contour,
    /// A device notification puts its pictogram and readouts directly on this shell.
    DeviceNotice,
    DeviceContour,
}

impl ShellProfile {
    pub(crate) const QUOTA_SELECTOR_RADIUS: f32 = 26.0;

    pub(crate) fn device_notice(self, device: bool) -> Self {
        if !device { return self; }
        if self == Self::Contour { Self::DeviceContour } else { Self::DeviceNotice }
    }

    pub(super) fn uses_contour(self) -> bool {
        matches!(self, Self::Contour | Self::DeviceContour | Self::QuotaSelector)
    }
    pub(super) fn supports_bare_readouts(self) -> bool {
        matches!(self, Self::TaskbarCapsule | Self::DeviceNotice | Self::DeviceContour)
    }
}

thread_local! {
    static ISLAND_FIELD: Cell<Option<crate::motion::IslandField>> = const { Cell::new(None) };
    static FRAME_STATE: RefCell<Option<Vec<BackdropRegion>>> = const { RefCell::new(None) };
    static SHELL_PROFILE: Cell<ShellProfile> = const { Cell::new(ShellProfile::Auto) };
    static OPACITY: Cell<f32> = const { Cell::new(1.0) };
}

pub(crate) fn with_island_field<R>(field: Option<crate::motion::IslandField>, draw: impl FnOnce() -> R) -> R {
    super::surface::scoped(&ISLAND_FIELD, field, draw)
}

pub fn collect<R>(draw: impl FnOnce() -> R) -> (R, Vec<BackdropRegion>) {
    FRAME_STATE.with_borrow_mut(|slot| *slot = Some(Vec::with_capacity(4)));
    let result = draw();
    let regions = FRAME_STATE.with_borrow_mut(|slot| slot.take().unwrap_or_default());
    (result, regions)
}

pub fn with_layer_opacity<R>(opacity: f32, draw: impl FnOnce() -> R) -> R {
    let _opacity = super::surface::ScopedCell::enter(&OPACITY, scene_opacity() * opacity.clamp(0.0, 1.0));
    draw()
}

pub(super) fn scene_opacity() -> f32 { OPACITY.get() }

pub(crate) fn with_shell_profile<R>(profile: ShellProfile, draw: impl FnOnce() -> R) -> R {
    let previous = SHELL_PROFILE.replace(profile);
    let result = draw();
    SHELL_PROFILE.set(previous);
    result
}

pub fn push_canvas_path(canvas: &skia_safe::Canvas, path: &Path, material: ShellMaterial) {
    push_path(canvas, path, material, false, None);
}

#[cfg(test)]
pub fn push_studio_path(canvas: &skia_safe::Canvas, path: &Path) {
    push_studio_material(canvas, path, ShellMaterial::Legacy);
}

#[cfg(test)]
pub(super) fn push_studio_material(canvas: &skia_safe::Canvas, path: &Path, material: ShellMaterial) {
    push_studio_shell(canvas, path, material, None);
}

pub(super) fn push_studio_shell(canvas: &skia_safe::Canvas, path: &Path, material: ShellMaterial,
    rounded: Option<(Rect, f32)>,
) {
    push_path(canvas, path, material, true, rounded);
}

fn push_path(canvas: &skia_safe::Canvas, path: &Path, material: ShellMaterial, studio: bool,
    rounded: Option<(Rect, f32)>,
) {
    let opacity = OPACITY.with(Cell::get);
    if material == ShellMaterial::Plain || opacity <= 0.004 {
        return;
    }
    FRAME_STATE.with_borrow_mut(|slot| {
        let Some(regions) = slot else { return; };
        let Some(clip) = canvas.device_clip_bounds().map(Rect::from) else { return; };
        let matrix = canvas.local_to_device_as_3x3();
        let mut path = path.with_transform(&matrix);
        let mut rect = *path.bounds();
        if !clip.contains(rect) {
            if !rect.intersect(clip) {
                return;
            }
            let Some(clipped) = path.op(&Path::rect(clip, None), PathOp::Intersect) else { return; };
            path = clipped;
        }
        if path.is_empty() || rect.width() < 1.0 || rect.height() < 1.0 {
            return;
        }
        let mut shell_profile = SHELL_PROFILE.get();
        let mut optical_shape = None;
        let mut island_field = None;
        if studio && material == ShellMaterial::LiquidGlass {
            let scale = matrix.scale_x();
            let uniform = scale > 0.0 && (scale - matrix.scale_y()).abs() < 0.001
                && matrix.skew_x() == 0.0 && matrix.skew_y() == 0.0 && !matrix.has_perspective();
            if let Some((bounds, radius)) = rounded {
                if uniform {
                    let radius = radius.clamp(0.0, bounds.width().min(bounds.height()) * 0.5);
                    let corner = super::shape::optical_corner(bounds, radius).map(|mut corner| {
                        corner.reach *= scale;
                        corner
                    });
                    optical_shape = Some(RoundedBackdrop { bounds: matrix.map_rect(bounds).0, radius: radius * scale, corner });
                } else {
                    shell_profile = ShellProfile::Contour.device_notice(shell_profile.supports_bare_readouts());
                }
            } else if uniform && matches!(shell_profile, ShellProfile::Contour | ShellProfile::DeviceContour) {
                island_field = ISLAND_FIELD.get().map(|field| {
                    let [x, y] = field.origin;
                    let p = matrix.map_rect(Rect::from_xywh(x, y, 1.0, 1.0)).0;
                    [[p.left, p.top, field.dir, scale], field.main, field.side, field.neck]
                });
            }
        }
        let layer = match (studio, material) {
            (true, _) => Layer::Studio,
            (false, ShellMaterial::LiquidGlass) => Layer::LiquidGlass,
            (false, ShellMaterial::Legacy) => Layer::Liquid,
            _ => Layer::Dark,
        };
        let region = crate::design::context::UiCtx::current().region;
        let sample = super::surface::glass_sample();
        if layer == Layer::Liquid {
            let edge = liquid_edge(&path, 5.0 * matrix.scale_x().abs());
            regions.push(BackdropRegion { path, rect, opacity, shell_profile, region, material, sample, rounded: optical_shape, island_field, layer });
            if let Some(path) = edge {
                regions.push(BackdropRegion { rect: *path.bounds(), path, opacity: opacity * 0.82,
                    shell_profile, region, material, sample, rounded: None, island_field: None, layer: Layer::LiquidEdge });
            }
        } else {
            regions.push(BackdropRegion { path, rect, opacity, shell_profile, region, material, sample, rounded: optical_shape, island_field, layer });
        }
    });
}

fn liquid_edge(path: &Path, width: f32) -> Option<Path> {
    let mut paint = Paint::default();
    paint.set_style(skia_safe::paint::Style::Stroke).set_stroke_width(width * 2.0);
    let mut stroke = PathBuilder::new();
    if !skia_safe::path_utils::fill_path_with_paint(path, &paint, &mut stroke, None, None) {
        return None;
    }
    stroke.detach().op(path, PathOp::Intersect).filter(|path| !path.is_empty())
}

#[implement(IGeometrySource2D, IGeometrySource2DInterop)]
struct ClipSource {
    shape: Path,
    geometry: ID2D1Geometry,
}

impl IGeometrySource2D_Impl for ClipSource_Impl {}

impl IGeometrySource2DInterop_Impl for ClipSource_Impl {
    fn GetGeometry(&self) -> WinResult<ID2D1Geometry> {
        Ok(self.geometry.clone())
    }

    fn TryGetGeometryUsingFactory(&self, factory: Ref<'_, ID2D1Factory>) -> WinResult<ID2D1Geometry> {
        path_geometry(factory.as_ref().ok_or(E_INVALIDARG)?, &self.shape)
    }
}

fn path_geometry(factory: &ID2D1Factory, shape: &Path) -> WinResult<ID2D1Geometry> {
    let point = |p: Point| Vector2 { X: p.x, Y: p.y };
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.SetFillMode(if shape.fill_type() == skia_safe::PathFillType::EvenOdd {
            D2D1_FILL_MODE_ALTERNATE
        } else {
            D2D1_FILL_MODE_WINDING
        });
        let quad = |p1, p2| sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
            point1: point(p1),
            point2: point(p2),
        });
        let mut iter = Iter::new(shape, true);
        while let Some((verb, pts)) = iter.next() {
            match verb {
                Verb::Move => sink.BeginFigure(point(pts[0]), D2D1_FIGURE_BEGIN_FILLED),
                Verb::Line => sink.AddLine(point(pts[1])),
                Verb::Quad => quad(pts[1], pts[2]),
                Verb::Conic => {
                    let mut quads = [Point::default(); 9];
                    let count = Path::convert_conic_to_quads(
                        pts[0], pts[1], pts[2], iter.conic_weight().unwrap_or(1.0), &mut quads, 2,
                    );
                    for index in 0..count.unwrap_or(0) {
                        quad(quads[index * 2 + 1], quads[index * 2 + 2]);
                    }
                }
                Verb::Cubic => sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: point(pts[1]),
                    point2: point(pts[2]),
                    point3: point(pts[3]),
                }),
                Verb::Close => sink.EndFigure(D2D1_FIGURE_END_CLOSED),
                Verb::Done => break,
            }
        }
        sink.Close()?;
        geometry.cast()
    }
}

/// 查询 Windows 系统设置「个性化 → 颜色 → 透明效果」是否开启。
pub fn system_transparency_enabled() -> bool {
    personalize_enabled(w!("EnableTransparency"))
}

fn personalize_enabled(name: windows::core::PCWSTR) -> bool {
    let mut val: u32 = 1;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            name,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut val as *mut u32 as *mut _),
            Some(&mut size),
        )
        .is_ok()
    };
    !ok || val != 0
}

// ---------------------------------------------------------------------------
// 纯 Rust 实现的 WinRT D2D1 效果节点（零 Win2D 外部依赖）
// ---------------------------------------------------------------------------

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct GaussianBlurNode {
    name: RefCell<HSTRING>,
    sigma: f32,
    source: IGraphicsEffectSource,
}

impl IGraphicsEffectSource_Impl for GaussianBlurNode_Impl {}

impl IGraphicsEffect_Impl for GaussianBlurNode_Impl {
    fn Name(&self) -> WinResult<HSTRING> {
        Ok(self.name.borrow().clone())
    }
    fn SetName(&self, name: &HSTRING) -> WinResult<()> {
        *self.name.borrow_mut() = name.clone();
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for GaussianBlurNode_Impl {
    fn GetEffectId(&self) -> WinResult<GUID> {
        Ok(CLSID_D2D1GaussianBlur)
    }
    fn GetNamedPropertyMapping(
        &self,
        name: &PCWSTR,
        index: *mut u32,
        mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> WinResult<()> {
        let s = unsafe { name.to_string().unwrap_or_default() };
        if s == "BlurAmount" || s == "StandardDeviation" {
            unsafe {
                if !index.is_null() {
                    *index = 0;
                }
                if !mapping.is_null() {
                    *mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT;
                }
            }
            Ok(())
        } else {
            Err(E_INVALIDARG.into())
        }
    }
    fn GetPropertyCount(&self) -> WinResult<u32> {
        Ok(3)
    }
    fn GetProperty(&self, index: u32) -> WinResult<IPropertyValue> {
        match index {
            // 0: D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION
            0 => PropertyValue::CreateSingle(self.sigma)?.cast(),
            // 1: D2D1_GAUSSIANBLUR_PROP_OPTIMIZATION = BALANCED (1)
            1 => PropertyValue::CreateUInt32(D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED.0 as u32)?.cast(),
            // 2: D2D1_GAUSSIANBLUR_PROP_BORDER_MODE = HARD (1，防止圆角边缘漏黑/发虚)
            2 => PropertyValue::CreateUInt32(1)?.cast(),
            _ => Err(E_INVALIDARG.into()),
        }
    }
    fn GetSource(&self, index: u32) -> WinResult<IGraphicsEffectSource> {
        if index == 0 {
            Ok(self.source.clone())
        } else {
            Err(E_INVALIDARG.into())
        }
    }
    fn GetSourceCount(&self) -> WinResult<u32> {
        Ok(1)
    }
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct ColorMatrixNode {
    name: RefCell<HSTRING>,
    matrix: [f32; 20],
    source: IGraphicsEffectSource,
}

impl IGraphicsEffectSource_Impl for ColorMatrixNode_Impl {}

impl IGraphicsEffect_Impl for ColorMatrixNode_Impl {
    fn Name(&self) -> WinResult<HSTRING> {
        Ok(self.name.borrow().clone())
    }
    fn SetName(&self, name: &HSTRING) -> WinResult<()> {
        *self.name.borrow_mut() = name.clone();
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for ColorMatrixNode_Impl {
    fn GetEffectId(&self) -> WinResult<GUID> {
        Ok(CLSID_D2D1ColorMatrix)
    }
    fn GetNamedPropertyMapping(
        &self,
        _name: &PCWSTR,
        _index: *mut u32,
        _mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> WinResult<()> {
        Err(E_INVALIDARG.into())
    }
    fn GetPropertyCount(&self) -> WinResult<u32> {
        Ok(3)
    }
    fn GetProperty(&self, index: u32) -> WinResult<IPropertyValue> {
        match index {
            // 0: D2D1_COLORMATRIX_PROP_COLOR_MATRIX (5x4 浮点矩阵，共 20 元素)
            0 => PropertyValue::CreateSingleArray(&self.matrix)?.cast(),
            // 1: D2D1_COLORMATRIX_PROP_ALPHA_MODE = PREMULTIPLIED
            1 => PropertyValue::CreateUInt32(1)?.cast(),
            // 2: D2D1_COLORMATRIX_PROP_CLAMP_OUTPUT = false
            2 => PropertyValue::CreateBoolean(false)?.cast(),
            _ => Err(E_INVALIDARG.into()),
        }
    }
    fn GetSource(&self, index: u32) -> WinResult<IGraphicsEffectSource> {
        if index == 0 {
            Ok(self.source.clone())
        } else {
            Err(E_INVALIDARG.into())
        }
    }
    fn GetSourceCount(&self) -> WinResult<u32> {
        Ok(1)
    }
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct GlassHighlights {
    name: RefCell<HSTRING>,
    source: IGraphicsEffectSource,
}

impl IGraphicsEffectSource_Impl for GlassHighlights_Impl {}

impl IGraphicsEffect_Impl for GlassHighlights_Impl {
    fn Name(&self) -> WinResult<HSTRING> {
        Ok(self.name.borrow().clone())
    }
    fn SetName(&self, name: &HSTRING) -> WinResult<()> {
        *self.name.borrow_mut() = name.clone();
        Ok(())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for GlassHighlights_Impl {
    fn GetEffectId(&self) -> WinResult<GUID> {
        Ok(CLSID_D2D1GammaTransfer)
    }
    fn GetNamedPropertyMapping(
        &self,
        _name: &PCWSTR,
        _index: *mut u32,
        _mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> WinResult<()> {
        Err(E_INVALIDARG.into())
    }
    fn GetPropertyCount(&self) -> WinResult<u32> {
        Ok(17)
    }
    fn GetProperty(&self, index: u32) -> WinResult<IPropertyValue> {
        // 红、绿、蓝各使用固定曲线。前景透明度由外壳绘制，alpha 通道直接通过。
        match index {
            0 | 4 | 8 => PropertyValue::CreateSingle(0.72)?.cast(),
            1 | 5 | 9 => PropertyValue::CreateSingle(0.43)?.cast(),
            2 | 6 | 10 => PropertyValue::CreateSingle(-0.14)?.cast(),
            3 | 7 | 11 => PropertyValue::CreateBoolean(false)?.cast(),
            12 | 13 => PropertyValue::CreateSingle(1.0)?.cast(),
            14 => PropertyValue::CreateSingle(0.0)?.cast(),
            15 | 16 => PropertyValue::CreateBoolean(true)?.cast(),
            _ => Err(E_INVALIDARG.into()),
        }
    }
    fn GetSource(&self, index: u32) -> WinResult<IGraphicsEffectSource> {
        if index == 0 {
            Ok(self.source.clone())
        } else {
            Err(E_INVALIDARG.into())
        }
    }
    fn GetSourceCount(&self) -> WinResult<u32> {
        Ok(1)
    }
}

// ---------------------------------------------------------------------------
// 共享 WinRT Compositor 与通透玻璃模糊画刷缓存
// ---------------------------------------------------------------------------

struct BrushCache {
    dpi_bucket: i32,
    brushes: [Option<CompositionBrush>; 3],
    liquidglass_blur: [Option<(i32, CompositionBrush)>; GlassRegion::ALL.len() + 1],
}

pub struct CompositionRuntime {
    _dispatcher: Option<DispatcherQueueController>,
    compositor: Compositor,
    host_backdrop: CompositionBackdropBrush,
    brush_cache: RefCell<BrushCache>,
    geometry_factory: ID2D1Factory,
}

impl CompositionRuntime {
    pub fn new() -> WinResult<Self> {
        let dispatcher = if DispatcherQueue::GetForCurrentThread().is_ok() {
            None
        } else {
            let opts = DispatcherQueueOptions {
                dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            };
            Some(unsafe { CreateDispatcherQueueController(opts)? })
        };

        let compositor = Compositor::new()?;
        let host_backdrop = compositor.CreateHostBackdropBrush()?;
        let initial_brush = build_crystal_glass_brush(&compositor, &host_backdrop, 1.0)?;
        let geometry_factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_MULTI_THREADED, None)? };

        Ok(Self {
            _dispatcher: dispatcher,
            compositor,
            host_backdrop,
            geometry_factory,
            brush_cache: RefCell::new(BrushCache {
                dpi_bucket: 100,
                brushes: [Some(initial_brush), None, None],
                liquidglass_blur: Default::default(),
            }),
        })
    }

    fn brush(&self, layer: Layer, dpi_scale: f32, liquidglass_sigma: i32, slot: usize) -> WinResult<CompositionBrush> {
        if layer == Layer::LiquidGlass {
            if liquidglass_sigma == 0 { return self.host_backdrop.cast(); }
            let mut cache = self.brush_cache.borrow_mut();
            let entry = &mut cache.liquidglass_blur[slot];
            if let Some((cached, brush)) = entry {
                if *cached == liquidglass_sigma { return Ok(brush.clone()); }
            }
            let brush = self.build_liquidglass_blur(liquidglass_sigma as f32)
                .or_else(|_| self.host_backdrop.cast())?;
            *entry = Some((liquidglass_sigma, brush.clone()));
            return Ok(brush);
        }
        let bucket = (dpi_scale.clamp(0.75, 4.0) * 100.0).round() as i32;
        let mut cache = self.brush_cache.borrow_mut();
        if cache.dpi_bucket != bucket {
            cache.dpi_bucket = bucket;
            cache.brushes = [None, None, None];
        }
        let index = match layer {
            Layer::Dark => 0,
            Layer::Liquid => 1,
            Layer::LiquidEdge => 2,
            Layer::LiquidGlass | Layer::Studio => return Err(E_INVALIDARG.into()),
        };
        if let Some(brush) = &cache.brushes[index] {
            return Ok(brush.clone());
        }
        let scale = bucket as f32 / 100.0;
        let brush = match layer {
            Layer::Dark => build_crystal_glass_brush(&self.compositor, &self.host_backdrop, scale)?,
            _ => build_liquid_glass_brush(&self.compositor, &self.host_backdrop, scale, layer == Layer::LiquidEdge)?,
        };
        cache.brushes[index] = Some(brush.clone());
        Ok(brush)
    }

    fn build_liquidglass_blur(&self, sigma: f32) -> WinResult<CompositionBrush> {
        let source_name = HSTRING::from("backdrop");
        let source = CompositionEffectSourceParameter::Create(&source_name)?.cast()?;
        let blur: IGraphicsEffect = GaussianBlurNode {
            name: RefCell::new(HSTRING::from("LiquidGlassBlur")),
            sigma,
            source,
        }.into();
        let brush = self.compositor.CreateEffectFactory(&blur)?.CreateBrush()?;
        brush.SetSourceParameter(&source_name, &self.host_backdrop)?;
        brush.cast()
    }

    fn clip_path(&self, region: &BackdropRegion) -> WinResult<CompositionPath> {
        let shape = region.path.with_transform(&Matrix::translate((-region.rect.left, -region.rect.top)));
        let geometry = path_geometry(&self.geometry_factory, &shape)?;
        let source: IGeometrySource2D = ClipSource { shape, geometry }.into();
        CompositionPath::Create(&source)
    }
}

/// 使用系统模糊与一次色彩变换保留桌面轮廓、压低亮区。
fn build_crystal_glass_brush(
    compositor: &Compositor,
    host_backdrop: &CompositionBackdropBrush,
    dpi_scale: f32,
) -> WinResult<CompositionBrush> {
    let source_name = HSTRING::from("backdrop");
    let source_param: IGraphicsEffectSource =
        CompositionEffectSourceParameter::Create(&source_name)?.cast()?;

    let sigma = (6.4 * dpi_scale).clamp(4.0, 28.0);
    let blur: IGraphicsEffect = GaussianBlurNode {
        name: RefCell::new(HSTRING::from("CrystalBlur")),
        sigma,
        source: source_param,
    }
    .into();

    // 一次矩阵同时完成底色和饱和度调整。
    let gain = 0.87;
    let saturation = 0.84;
    let bias = [37.0, 49.0, 67.0].map(|v| v * 0.13 / 255.0);
    let [r, g, b] = [0.2126, 0.7152, 0.0722].map(|c| c * gain * (1.0 - saturation));
    let color = gain * saturation;
    let color_matrix: IGraphicsEffect = ColorMatrixNode {
        name: RefCell::new(HSTRING::from("FrostTone")),
        matrix: [
            color + r, r, r, 0.0,
            g, color + g, g, 0.0,
            b, b, color + b, 0.0,
            0.0, 0.0, 0.0, 1.0,
            bias[0], bias[1], bias[2], 0.0,
        ],
        source: blur.cast()?,
    }
    .into();

    let highlights: IGraphicsEffect = GlassHighlights {
        name: RefCell::new(HSTRING::from("FrostHighlights")),
        source: color_matrix.cast()?,
    }
    .into();
    let effect_brush: CompositionEffectBrush = compositor
        .CreateEffectFactory(&highlights)?
        .CreateBrush()?;
    effect_brush.SetSourceParameter(&source_name, host_backdrop)?;
    effect_brush.cast()
}

fn build_liquid_glass_brush(
    compositor: &Compositor,
    host_backdrop: &CompositionBackdropBrush,
    dpi: f32,
    edge: bool,
) -> WinResult<CompositionBrush> {
    let source_name = HSTRING::from("backdrop");
    let source = CompositionEffectSourceParameter::Create(&source_name)?.cast()?;
    let blur: IGraphicsEffect = GaussianBlurNode {
        name: RefCell::new(HSTRING::from("LiquidBlur")),
        sigma: if edge { 1.5 * dpi } else { 4.4 * dpi },
        source,
    }.into();
    let tone: IGraphicsEffect = ColorMatrixNode {
        name: RefCell::new(HSTRING::from("LiquidTone")),
        matrix: [
            0.681, 0.011, 0.011, 0.0,
            0.036, 0.706, 0.036, 0.0,
            0.004, 0.004, 0.674, 0.0,
            0.0, 0.0, 0.0, 1.0,
            if edge { 0.215 } else { 0.245 },
            if edge { 0.235 } else { 0.261 },
            if edge { 0.255 } else { 0.274 }, 0.0,
        ],
        source: blur.cast()?,
    }.into();
    let brush = compositor.CreateEffectFactory(&tone)?.CreateBrush()?;
    brush.SetSourceParameter(&source_name, host_backdrop)?;
    brush.cast()
}

// ---------------------------------------------------------------------------
// 独立无层背景窗（紧贴主窗正下方，零 WS_EX_LAYERED 冲突，100% 启用 DWMWA_USE_HOSTBACKDROPBRUSH）
// ---------------------------------------------------------------------------

const BACKDROP_CLASS: PCWSTR = w!("WakuwakuBackdropHost");
static REGISTER_BACKDROP: Once = Once::new();

unsafe extern "system" fn backdrop_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn ensure_backdrop_class() -> WinResult<()> {
    let hinstance = unsafe { GetModuleHandleW(None)? };
    REGISTER_BACKDROP.call_once(|| unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(backdrop_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: BACKDROP_CLASS,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    });
    Ok(())
}

struct BackdropSlot {
    visual: SpriteVisual,
    geometry: CompositionPathGeometry,
    path: Option<Path>,
    _clip: CompositionGeometricClip,
}

pub struct WindowBackdrop {
    hwnd: HWND,
    target: Option<DesktopWindowTarget>,
    root: ContainerVisual,
    slots: Vec<BackdropSlot>,
    shown: bool,
    last_owner_pos: (i32, i32),
    last_win_rect: (i32, i32, i32, i32),
    last_regions: Vec<BackdropRegion>,
    last_dpi: f32,
    last_liquidglass_sigma: [i32; GlassRegion::ALL.len() + 1],
}

impl WindowBackdrop {
    pub fn create(runtime: &CompositionRuntime, owner_hwnd: HWND) -> WinResult<Self> {
        ensure_backdrop_class()?;
        let hinstance = unsafe { GetModuleHandleW(None)? };
        // 关键：严禁携带 WS_EX_LAYERED！纯 WS_EX_NOREDIRECTIONBITMAP + DWMWA_USE_HOSTBACKDROPBRUSH
        // 才能在 Windows 10/11 DWM 下稳定采样并实时模糊桌面与下方全部应用窗口。
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        let hwnd = unsafe {
            CreateWindowExW(
                ex,
                BACKDROP_CLASS,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hinstance.into()),
                None,
            )?
        };
        unsafe {
            let enable: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                (&enable as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            );
            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            let _ = SetWindowPos(
                hwnd,
                Some(owner_hwnd),
                0,
                0,
                1,
                1,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOMOVE | SWP_NOSIZE,
            );
        }

        let desktop_interop: ICompositorDesktopInterop = runtime.compositor.cast()?;
        let target = unsafe { desktop_interop.CreateDesktopWindowTarget(hwnd, true)? };
        let root = runtime.compositor.CreateContainerVisual()?;
        root.SetSize(Vector2 { X: 1.0, Y: 1.0 })?;
        target.SetRoot(&root)?;

        Ok(Self {
            hwnd,
            target: Some(target),
            root,
            slots: Vec::new(),
            shown: false,
            last_owner_pos: (i32::MIN, i32::MIN),
            last_win_rect: (0, 0, 1, 1),
            last_regions: Vec::new(),
            last_dpi: 0.0,
            last_liquidglass_sigma: Default::default(),
        })
    }

    pub(crate) fn hwnd(&self) -> HWND { self.hwnd }

    pub fn hide(&mut self) {
        if self.shown {
            self.shown = false;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        if !self.last_regions.is_empty() {
            self.last_regions.clear();
            for slot in &self.slots {
                let _ = slot.visual.SetIsVisible(false);
                let _ = slot.visual.SetOpacity(0.0);
            }
        }
    }

    /// 当主窗位置平移（如自动避让滑移）时同步移动背景窗，保持零延迟贴合。
    pub fn sync_owner_pos(&mut self, owner_hwnd: HWND, owner_pos: (i32, i32)) {
        if !self.shown || self.last_owner_pos == owner_pos {
            return;
        }
        let dx = owner_pos.0 - self.last_owner_pos.0;
        let dy = owner_pos.1 - self.last_owner_pos.1;
        self.last_owner_pos = owner_pos;
        let (x, y, w, h) = self.last_win_rect;
        let nx = x + dx;
        let ny = y + dy;
        self.last_win_rect = (nx, ny, w, h);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(owner_hwnd),
                nx,
                ny,
                w,
                h,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSIZE,
            );
        }
    }

    /// 确保背景窗始终紧贴主窗 Z 序正下方（在主窗抬升至任务栏之上时调用）。
    pub fn anchor_below(&self, owner_hwnd: HWND) {
        if !self.shown {
            return;
        }
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(owner_hwnd),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
    }

    /// 按需更新底层毛玻璃窗口位置与圆角裁剪区；静止无变化时直接跳过零开销。
    pub fn sync_regions(
        &mut self,
        runtime: &CompositionRuntime,
        owner_hwnd: HWND,
        owner_pos: (i32, i32),
        regions: &[BackdropRegion],
        dpi_scale: f32,
        profiles: &crate::config::GlassConfigTable,
    ) {
        if regions.is_empty() {
            self.hide();
            return;
        }

        // Quantize native blur to whole pixels so slider movement can reuse brushes.
        let mut liquidglass_sigma = [0; GlassRegion::ALL.len() + 1];
        for reg in regions.iter().filter(|reg| reg.layer == Layer::LiquidGlass) {
            let profile = reg.sample.unwrap_or_else(|| profiles.resolve(reg.region));
            let blur = profile.options.blur_for_region(reg.region);
            liquidglass_sigma[reg.brush_slot()] = (8.0 * blur * dpi_scale).round() as i32;
        }
        let dpi_changed = (self.last_dpi - dpi_scale).abs() > 0.005;
        let pos_changed = self.last_owner_pos != owner_pos;
        if self.shown
            && !dpi_changed
            && !pos_changed
            && self.last_liquidglass_sigma == liquidglass_sigma
            && self.last_regions.len() == regions.len()
            && self
                .last_regions
                .iter()
                .zip(regions.iter())
                .all(|(a, b)| a.layer == b.layer && a.brush_slot() == b.brush_slot()
                    && a.path == b.path && (a.opacity - b.opacity).abs() < 0.004)
        {
            return;
        }

        let mut min_l = f32::INFINITY;
        let mut min_t = f32::INFINITY;
        let mut max_r = f32::NEG_INFINITY;
        let mut max_b = f32::NEG_INFINITY;
        for r in regions {
            min_l = min_l.min(r.rect.left);
            min_t = min_t.min(r.rect.top);
            max_r = max_r.max(r.rect.right);
            max_b = max_b.max(r.rect.bottom);
        }

        let left_phys = owner_pos.0 + (min_l).floor() as i32;
        let top_phys = owner_pos.1 + (min_t).floor() as i32;
        let right_phys = owner_pos.0 + (max_r).ceil() as i32;
        let bottom_phys = owner_pos.1 + (max_b).ceil() as i32;
        let win_w = (right_phys - left_phys).max(1);
        let win_h = (bottom_phys - top_phys).max(1);
        let next_win_rect = (left_phys, top_phys, win_w, win_h);

        let _ = self.root.SetSize(Vector2 {
            X: win_w as f32,
            Y: win_h as f32,
        });

        while self.slots.len() < regions.len() {
            let Ok(visual) = runtime.compositor.CreateSpriteVisual() else {
                break;
            };
            let Ok(geometry) = runtime.compositor.CreatePathGeometry() else {
                break;
            };
            let Ok(clip) = runtime.compositor.CreateGeometricClipWithGeometry(&geometry) else {
                break;
            };
            let _ = visual.SetClip(&clip);
            let _ = visual.SetIsVisible(false);
            if let Ok(children) = self.root.Children() {
                let _ = children.InsertAtTop(&visual);
            }
            self.slots.push(BackdropSlot {
                visual,
                geometry,
                path: None,
                _clip: clip,
            });
        }

        let origin_x = (left_phys - owner_pos.0) as f32;
        let origin_y = (top_phys - owner_pos.1) as f32;

        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if let Some(reg) = regions.get(idx) {
                let brush_slot = reg.brush_slot();
                let sigma = liquidglass_sigma[brush_slot];
                let Ok(brush) = runtime.brush(reg.layer, dpi_scale, sigma, brush_slot) else {
                    let _ = slot.visual.SetIsVisible(false);
                    continue;
                };
                if slot.path.as_ref() != Some(&reg.path) {
                    let Ok(path) = runtime.clip_path(reg) else {
                        let _ = slot.visual.SetIsVisible(false);
                        continue;
                    };
                    if slot.geometry.SetPath(&path).is_err() {
                        let _ = slot.visual.SetIsVisible(false);
                        continue;
                    }
                    slot.path = Some(reg.path.clone());
                }
                let _ = slot.visual.SetBrush(&brush);
                let _ = slot.visual.SetOffset(Vector3 {
                    X: reg.rect.left - origin_x,
                    Y: reg.rect.top - origin_y,
                    Z: 0.0,
                });
                let _ = slot.visual.SetSize(Vector2 { X: reg.rect.width(), Y: reg.rect.height() });
                let _ = slot.visual.SetOpacity(reg.opacity.clamp(0.0, 1.0));
                let _ = slot.visual.SetIsVisible(true);
            } else {
                let _ = slot.visual.SetIsVisible(false);
                let _ = slot.visual.SetOpacity(0.0);
            }
        }

        if !self.shown || self.last_win_rect != next_win_rect {
            let mut flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER;
            if !self.shown {
                flags |= SWP_SHOWWINDOW;
            }
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(owner_hwnd),
                    left_phys,
                    top_phys,
                    win_w,
                    win_h,
                    SET_WINDOW_POS_FLAGS(flags.0),
                );
            }
            self.shown = true;
            self.last_win_rect = next_win_rect;
        }

        self.last_owner_pos = owner_pos;
        self.last_regions.clear();
        self.last_regions.extend_from_slice(regions);
        self.last_dpi = dpi_scale;
        self.last_liquidglass_sigma = liquidglass_sigma;
    }
}

impl Drop for WindowBackdrop {
    fn drop(&mut self) {
        self.slots.clear();
        self.target = None;
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_brush_and_path_clips_initialize() {
        let _ole = crate::file_drop::OleApartment::enter();
        let runtime = CompositionRuntime::new().expect("Windows composition");
        for layer in [Layer::Dark, Layer::Liquid, Layer::LiquidEdge] {
            runtime.brush(layer, 1.5, 0, 0).expect("glass brush");
        }
        runtime.build_liquidglass_blur(7.0).expect("Liquid Glass native frost brush");
        let rect = Rect::from_xywh(10.0, 20.0, 40.0, 40.0);
        let path = crate::graphics::shape::outline(rect, 20.0);
        let region = BackdropRegion { path, rect, opacity: 1.0, shell_profile: ShellProfile::Auto,
            region: GlassRegion::MainCapsule, material: ShellMaterial::DarkGlass, sample: None, rounded: None, island_field: None, layer: Layer::Dark };
        let clip = runtime.clip_path(&region).expect("conic path");
        let geometry = runtime.compositor.CreatePathGeometryWithPath(&clip).unwrap();
        runtime.compositor.CreateGeometricClipWithGeometry(&geometry).unwrap();
    }

    #[test]
    fn collection_maps_paths_and_applies_layer_opacity() {
        let mut surface = skia_safe::surfaces::raster_n32_premul((120, 120)).unwrap();
        let canvas = surface.canvas();
        canvas.translate((10.0, 5.0));
        canvas.scale((1.5, 1.5));
        let outline = crate::graphics::shape::outline(Rect::from_xywh(2.0, 4.0, 30.0, 20.0), 8.0);
        let (_, regions) = collect(|| with_layer_opacity(0.5, || push_canvas_path(canvas, &outline, ShellMaterial::DarkGlass)));
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].rect, Rect::from_xywh(13.0, 11.0, 45.0, 30.0));
        assert!((regions[0].opacity - 0.5).abs() < 0.001);
    }

    #[test]
    fn side_island_optical_field_maps_both_lobes_and_does_not_leak() {
        let home = Rect::from_xywh(96.0, 10.0, 180.0, 38.0);
        let seat = Rect::from_xywh(14.0, 10.0, 74.0, 38.0);
        let mut motion = crate::motion::LiquidFlow::idle_separated(false);
        motion.trigger(false, false);
        motion.step(0.51, false);
        let pair = motion.glass_geometry(home, seat);
        let side = pair.drop_path.as_ref().unwrap();
        let mut raster = skia_safe::surfaces::raster_n32_premul((640, 160)).unwrap();
        let canvas = raster.canvas();
        for scale in [1.0, 1.25, 1.5, 2.0] {
            canvas.save();
            canvas.translate((8.0, 4.0));
            canvas.scale((scale, scale));
            let (_, regions) = collect(|| with_shell_profile(ShellProfile::Contour, || {
                with_island_field(pair.field, || {
                    push_studio_material(canvas, &pair.path, ShellMaterial::LiquidGlass);
                    push_studio_material(canvas, side, ShellMaterial::LiquidGlass);
                    push_studio_material(canvas, side, ShellMaterial::DarkGlass);
                    canvas.scale((1.0, 0.9));
                    push_studio_material(canvas, side, ShellMaterial::LiquidGlass);
                });
                canvas.restore();
                push_studio_material(canvas, &pair.path, ShellMaterial::LiquidGlass);
            }));
            assert_eq!(regions.len(), 5);
            let field = regions[0].island_field.unwrap();
            assert_eq!(field[0], [8.0 + home.left * scale, 4.0 + home.center_y() * scale, -1.0, scale]);
            assert_eq!(regions[1].island_field, Some(field));
            assert!(regions[..2].iter().all(|r| !r.needs_contour_depth()));
            assert!(regions[2..].iter().all(BackdropRegion::needs_contour_depth));
        }
    }

    #[test]
    fn studio_keeps_transformed_contours_separate_from_popover_and_panel_profiles() {
        let mut surface = skia_safe::surfaces::raster_n32_premul((160, 96)).unwrap();
        let canvas = surface.canvas();
        canvas.translate((8.0, 4.0));
        canvas.scale((1.5, 1.5));
        let shape = crate::graphics::shape::outline(Rect::from_xywh(4.0, 6.0, 40.0, 18.0), 9.0);
        let (_, regions) = collect(|| {
            with_shell_profile(ShellProfile::Clear, || {
                with_shell_profile(ShellProfile::Contour, || push_studio_path(canvas, &shape));
                push_studio_path(canvas, &shape);
            });
            push_studio_path(canvas, &shape);
        });
        assert_eq!(regions.iter().map(|r| r.shell_profile).collect::<Vec<_>>(),
            [ShellProfile::Contour, ShellProfile::Clear, ShellProfile::Auto]);
        assert_eq!(regions[0].rect, Rect::from_xywh(14.0, 13.0, 60.0, 27.0));
        assert_eq!(regions[0].path, regions[1].path);
    }

    #[test]
    fn liquid_edge_covers_only_the_inside_of_the_shell() {
        let mut surface = skia_safe::surfaces::raster_n32_premul((120, 100)).unwrap();
        let shape = crate::graphics::shape::outline(Rect::from_xywh(10., 10., 100., 80.), 20.);
        let (_, layers) = collect(|| push_canvas_path(surface.canvas(), &shape, ShellMaterial::Legacy));
        assert_eq!(layers.len(), 2);
        assert_eq!(layers[1].layer, Layer::LiquidEdge);
        assert!(layers[1].path.contains((60., 12.)));
        assert!(!layers[1].path.contains((60., 50.)));
        assert!(!layers[1].path.contains((60., 8.)));
    }
}
