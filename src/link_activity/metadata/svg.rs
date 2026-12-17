use skia_safe::{images, AlphaType, ColorType, Data, Image, ImageInfo};
use windows::core::{w, Interface};
use windows::Win32::Graphics::{
    Direct2D::{Common::*, *},
    Direct3D::D3D_DRIVER_TYPE_WARP,
    Direct3D11::{D3D11CreateDevice, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION},
    Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, IDXGIDevice},
};
use windows::Win32::UI::Shell::SHCreateMemStream;

pub(super) fn decode(bytes: &[u8]) -> Option<Image> {
    let xml = std::str::from_utf8(bytes).ok()?.trim_start_matches('\u{feff}').trim_start();
    let xml = if xml.starts_with("<?xml") { xml.split_once("?>")?.1.trim_start() } else { xml };
    let mut xml = xml;
    while xml.starts_with("<!--") {
        xml = xml.split_once("-->")?.1.trim_start();
    }
    if !xml.strip_prefix("<svg")?.starts_with(|c: char| c == '>' || c.is_ascii_whitespace()) {
        return None;
    }

    const SIDE: u32 = 96;
    let stride = SIDE as usize * 4;
    let size = D2D_SIZE_U { width: SIDE, height: SIDE };
    let viewport = D2D_SIZE_F { width: SIDE as f32, height: SIDE as f32 };

    // Direct2D rasterizes the SVG off the UI thread. WARP works without a hardware context.
    let pixels = unsafe {
        let mut d3d = None;
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, Default::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None, D3D11_SDK_VERSION, Some(&mut d3d), None, None).ok()?;
        let dxgi = d3d?.cast::<IDXGIDevice>().ok()?;
        let device = D2D1CreateDevice(&dxgi, None).ok()?;
        let context = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE).ok()?
            .cast::<ID2D1DeviceContext5>().ok()?;
        let stream = SHCreateMemStream(Some(bytes))?;
        let document = context.CreateSvgDocument(&stream, viewport).ok()?;
        normalize_viewport(&document.GetRoot().ok()?, viewport).ok()?;

        let mut properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
            ..Default::default()
        };
        let target = context.CreateBitmap(size, None, 0, &properties).ok()?;
        context.SetTarget(&target);
        context.BeginDraw();
        context.Clear(None);
        context.DrawSvgDocument(&document);
        context.EndDraw(None, None).ok()?;

        properties.bitmapOptions = D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
        let readable = context.CreateBitmap(size, None, 0, &properties).ok()?;
        readable.CopyFromBitmap(None, &target, None).ok()?;
        let mapped = readable.Map(D2D1_MAP_OPTIONS_READ).ok()?;
        let mut pixels = Vec::with_capacity(stride * SIDE as usize);
        for row in 0..SIDE as usize {
            let start = mapped.bits.add(row * mapped.pitch as usize);
            pixels.extend_from_slice(std::slice::from_raw_parts(start, stride));
        }
        readable.Unmap().ok()?;
        pixels
    };
    if pixels.chunks_exact(4).all(|pixel| pixel[3] == 0) { return None; }
    let info = ImageInfo::new((SIDE as i32, SIDE as i32), ColorType::BGRA8888, AlphaType::Premul, None);
    let image = images::raster_from_data(&info, Data::new_copy(&pixels), stride)?;
    Some(image.with_default_mipmaps().unwrap_or(image))
}

unsafe fn normalize_viewport(root: &ID2D1SvgElement, viewport: D2D_SIZE_F) -> windows::core::Result<()> {
    let get_length = |name, fallback| {
        let mut length = D2D1_SVG_LENGTH::default();
        if root.GetAttributeValue2(name, D2D1_SVG_ATTRIBUTE_POD_TYPE_LENGTH,
            (&mut length as *mut D2D1_SVG_LENGTH).cast(), std::mem::size_of_val(&length) as u32).is_ok()
            && length.units == D2D1_SVG_LENGTH_UNITS_NUMBER && length.value > 0.0 {
            length.value
        } else {
            fallback
        }
    };
    let mut bounds = D2D1_SVG_VIEWBOX::default();
    let size = std::mem::size_of_val(&bounds) as u32;
    if root.GetAttributeValue2(w!("viewBox"), D2D1_SVG_ATTRIBUTE_POD_TYPE_VIEWBOX,
        (&mut bounds as *mut D2D1_SVG_VIEWBOX).cast(), size).is_err()
        || bounds.width <= 0.0 || bounds.height <= 0.0 {
        bounds.width = get_length(w!("width"), viewport.width);
        bounds.height = get_length(w!("height"), viewport.height);
        root.SetAttributeValue2(w!("viewBox"), D2D1_SVG_ATTRIBUTE_POD_TYPE_VIEWBOX,
            (&bounds as *const D2D1_SVG_VIEWBOX).cast(), size)?;
    }
    for name in [w!("width"), w!("height")] {
        root.SetAttributeValue3(name, D2D1_SVG_ATTRIBUTE_STRING_TYPE_SVG, w!("100%"))?;
    }
    Ok(())
}
