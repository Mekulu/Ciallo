use super::svg::SvgPaths;
use crate::assets::tokens::colors;
use skia_safe::{
    color_filters, images, BlurStyle, Canvas, ClipOp, Color, Data, FilterMode, Image, MaskFilter,
    MipmapMode, Paint, Path, Rect, SamplingOptions,
};
use std::collections::HashMap;

pub(crate) fn decode_raster_icon(bytes: &[u8]) -> Option<Image> {
    let image = Image::from_encoded(Data::new_copy(bytes))?;
    if image.width().max(image.height()) > 1024 {
        return None;
    }
    let image = image.make_raster_image(None, None)?;
    Some(image.with_default_mipmaps().unwrap_or(image))
}

pub(crate) fn icon_sampling() -> SamplingOptions {
    SamplingOptions::new(FilterMode::Linear, MipmapMode::Linear)
}

/// 官方 `antigravity.svg` 的精确遮罩路径与 11 层高斯模糊光斑（100% 还原 Google Antigravity 蓝为主、顶峰暖黄红晕的官方配色）
struct AntigravityArt {
    mask: Path,
    blobs: Vec<(Path, Color, f32)>,
}

impl AntigravityArt {
    fn load() -> Self {
        let mask = Path::from_svg(
            "M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z",
        )
        .expect("antigravity mask path");
        let raw_blobs: [(&str, Color, f32); 11] = [
            (
                "M-1.018-3.992c-.408 3.591 2.686 6.89 6.91 7.37 4.225.48 7.98-2.043 8.387-5.633.408-3.59-2.686-6.89-6.91-7.37-4.225-.479-7.98 2.043-8.387 5.633z",
                colors::rgb(0xff, 0xe4, 0x32),
                1.117,
            ),
            (
                "M15.269 7.747c1.058 4.557 5.691 7.374 10.348 6.293 4.657-1.082 7.575-5.653 6.516-10.21-1.058-4.556-5.691-7.374-10.348-6.292-4.657 1.082-7.575 5.653-6.516 10.21z",
                colors::rgb(0xfc, 0x41, 0x3d),
                5.4,
            ),
            (
                "M-12.443 10.804c1.338 4.703 7.36 7.11 13.453 5.378 6.092-1.733 9.947-6.95 8.61-11.652C8.282-.173 2.26-2.58-3.833-.848-9.925.884-13.78 6.1-12.443 10.804z",
                colors::rgb(0x00, 0xb9, 0x5c),
                4.591,
            ),
            (
                "M-12.443 10.804c1.338 4.703 7.36 7.11 13.453 5.378 6.092-1.733 9.947-6.95 8.61-11.652C8.282-.173 2.26-2.58-3.833-.848-9.925.884-13.78 6.1-12.443 10.804z",
                colors::rgb(0x00, 0xb9, 0x5c),
                4.591,
            ),
            (
                "M-7.608 14.703c3.352 3.424 9.126 3.208 12.896-.483 3.77-3.69 4.108-9.459.756-12.883C2.69-2.087-3.083-1.871-6.853 1.82c-3.77 3.69-4.108 9.458-.755 12.883z",
                colors::rgb(0x00, 0xb9, 0x5c),
                4.591,
            ),
            (
                "M9.932 27.617c1.04 4.482 5.384 7.303 9.7 6.3 4.316-1.002 6.971-5.448 5.93-9.93-1.04-4.483-5.384-7.304-9.7-6.301-4.316 1.002-6.971 5.448-5.93 9.93z",
                colors::rgb(0x31, 0x86, 0xff),
                4.363,
            ),
            (
                "M2.572-8.185C.392-3.329 2.778 2.472 7.9 4.771c5.122 2.3 11.042.227 13.222-4.63 2.18-4.855-.205-10.656-5.327-12.955-5.122-2.3-11.042-.227-13.222 4.63z",
                colors::rgb(0xfb, 0xbc, 0x04),
                3.954,
            ),
            (
                "M-3.267 38.686c-5.277-2.072 3.742-19.117 5.984-24.83 2.243-5.712 8.34-8.664 13.616-6.592 5.278 2.071 11.533 13.482 9.29 19.195-2.242 5.713-23.613 14.298-28.89 12.227z",
                colors::rgb(0x31, 0x86, 0xff),
                3.531,
            ),
            (
                "M28.71 17.471c-1.413 1.649-5.1.808-8.236-1.878-3.135-2.687-4.531-6.201-3.118-7.85 1.412-1.649 5.1-.808 8.235 1.878s4.532 6.2 3.119 7.85z",
                colors::rgb(0x74, 0x9b, 0xff),
                3.159,
            ),
            (
                "M18.163 9.077c5.81 3.93 12.502 4.19 14.946.577 2.443-3.612-.287-9.727-6.098-13.658-5.81-3.931-12.502-4.19-14.946-.577-2.443 3.612.287 9.727 6.098 13.658z",
                colors::rgb(0xfc, 0x41, 0x3d),
                2.669,
            ),
            (
                "M-.915 2.684c-1.44 3.473-.97 6.967 1.05 7.804 2.02.837 4.824-1.3 6.264-4.772 1.44-3.473.97-6.967-1.05-7.804-2.02-.837-4.824 1.3-6.264 4.772z",
                colors::rgb(0xff, 0xee, 0x48),
                3.303,
            ),
        ];
        let blobs = raw_blobs
            .into_iter()
            .filter_map(|(d, col, sigma)| Path::from_svg(d).map(|p| (p, col, sigma)))
            .collect();
        Self { mask, blobs }
    }
}

pub struct IconLibrary {
    agents: HashMap<&'static str, SvgPaths>,
    antigravity: AntigravityArt,
    zcode: Option<Image>,
    qq: Option<Image>,
    workspace: [SvgPaths; 4],
}

impl IconLibrary {
    pub fn load() -> Self {
        let assets = [
            ("antigravity", include_str!("../../assets/icons/antigravity.svg")),
            ("claude", include_str!("../../assets/icons/claude.svg")),
            ("codex", include_str!("../../assets/icons/codex.svg")),
            ("copilot", include_str!("../../assets/icons/copilot.svg")),
            ("cursor", include_str!("../../assets/icons/cursor.svg")),
            ("dsh", include_str!("../../assets/icons/dsh.svg")),
            ("factory", include_str!("../../assets/icons/factory.svg")),
            ("grok", include_str!("../../assets/icons/grok.svg")),
            ("kimi", include_str!("../../assets/icons/kimi.svg")),
            ("minimax", include_str!("../../assets/icons/minimax.svg")),
            ("omp", include_str!("../../assets/icons/omp.svg")),
            ("opencode", include_str!("../../assets/icons/opencode.svg")),
            ("openrouter", include_str!("../../assets/icons/openrouter.svg")),
            ("reasonix", include_str!("../../assets/icons/reasonix.svg")),
            ("workbuddy", include_str!("../../assets/icons/workbuddy.svg")),
        ];
        let agents = assets.into_iter().filter_map(|(id, source)| {
            SvgPaths::parse(source, id == "antigravity").map(|svg| (id, svg))
        }).collect();
        let zcode = images::deferred_from_encoded_data(
            Data::new_copy(include_bytes!("../../assets/icons/zcode.png")),
            None,
        );
        let workspace = [
            include_str!("../../assets/icons/ui/overview.svg"),
            include_str!("../../assets/icons/ui/folder.svg"),
            include_str!("../../assets/icons/ui/clipboard.svg"),
            include_str!("../../assets/icons/ui/gauge.svg"),
        ].map(|source| SvgPaths::parse(source, false).expect("bundled workspace icon"));
        Self {
            qq: decode_raster_icon(include_bytes!("../../assets/icons/qq.png")),
            agents,
            antigravity: AntigravityArt::load(),
            zcode,
            workspace,
        }
    }

    pub fn draw_workspace_tab(&self, canvas: &Canvas, tab: usize, cx: f32, cy: f32, color: Color) {
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        paint.set_color(color);
        self.workspace[tab].draw(canvas, cx, cy, 16.0, &paint);
    }

    fn canonical_id(id: &str) -> &str {
        match id {
            "agy" => "antigravity",
            "moonshot" => "kimi",
            other => other,
        }
    }

    pub fn draw_qq(&self, canvas: &Canvas, cx: f32, cy: f32, size: f32) {
        if let Some(image) = &self.qq {
            let rect = Rect::from_xywh(cx - size * 0.5, cy - size * 0.5, size, size);
            canvas.draw_image_rect_with_sampling_options(image, None, rect, icon_sampling(), &Paint::default());
        }
    }

    pub fn draw_agent(&self, canvas: &Canvas, id: &str, cx: f32, cy: f32, size: f32, tint: Color) {
        self.draw_agent_styled(canvas, id, cx, cy, size, tint, false);
    }

    /// 带单色弱化开关的官方 Agent 徽标渲染（用于芯片未选中态的柔和灰阶呈现）
    pub fn draw_agent_styled(
        &self,
        canvas: &Canvas,
        id: &str,
        cx: f32,
        cy: f32,
        size: f32,
        tint: Color,
        monochrome: bool,
    ) {
        let key = Self::canonical_id(id);
        if key == "zcode" {
            if let Some(image) = &self.zcode {
                let factor = size / image.width().max(image.height()) as f32;
                let (w, h) = (image.width() as f32 * factor, image.height() as f32 * factor);
                let rect = Rect::from_xywh(cx - w * 0.5, cy - h * 0.5, w, h);
                let mut paint = Paint::default();
                paint.set_anti_alias(true);
                if monochrome {
                    // 灰度去饱和 + 降低亮度以匹配未选中芯片风格
                    let m: [f32; 20] = [
                        0.21, 0.42, 0.07, 0.0, 0.0,
                        0.21, 0.42, 0.07, 0.0, 0.0,
                        0.21, 0.42, 0.07, 0.0, 0.0,
                        0.0,  0.0,  0.0,  0.55, 0.0,
                    ];
                    paint.set_color_filter(color_filters::matrix_row_major(&m, None));
                }
                canvas.draw_image_rect(image, None, rect, &paint);
                return;
            }
        }
        let Some(svg) = self.agents.get(key) else {
            // 兜底极简圆点
            let mut p = Paint::default();
            p.set_anti_alias(true);
            p.set_color(tint);
            canvas.draw_circle((cx, cy), size * 0.34, &p);
            return;
        };

        if key == "antigravity" && !monochrome {
            // 100% 忠实还原官方 antigravity.svg 的遮罩 + 11 层高斯模糊光斑
            let art = &self.antigravity;
            let scale = size / 24.0;
            canvas.save();
            canvas.translate((cx - 12.0 * scale, cy - 12.0 * scale));
            canvas.scale((scale, scale));
            canvas.clip_path(&art.mask, ClipOp::Intersect, true);
            // 底层先铺一层谷歌主蓝作为光斑衬底，避免边缘透黑
            let mut base = Paint::default();
            base.set_anti_alias(true);
            base.set_color(colors::rgb(0x31, 0x86, 0xff));
            canvas.draw_path(&art.mask, &base);
            for (path, col, sigma) in &art.blobs {
                let mut bp = Paint::default();
                bp.set_anti_alias(true);
                bp.set_color(*col);
                bp.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, *sigma, false));
                canvas.draw_path(path, &bp);
            }
            canvas.restore();
            return;
        }

        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        paint.set_color(tint);
        svg.draw(canvas, cx, cy, size, &paint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_agent_and_workspace_icons_load() {
        let icons = IconLibrary::load();
        assert_eq!(icons.agents.len(), 15);
        assert_eq!(icons.workspace.len(), 4);
        assert!(icons.zcode.is_some());
        assert!(icons.qq.is_some());
        for (id, svg) in &icons.agents {
            assert!(svg.bounds_fit_viewbox(), "agent icon `{id}` overflows its viewBox");
        }
    }
}
