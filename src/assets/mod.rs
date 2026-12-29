pub mod fonts;
pub mod icons;
pub mod liquid_motion;
mod svg;
pub mod tokens;

use std::rc::Rc;

/// 群岛原生资产总库：统一承载多语种字体、官方 SVG 矢量图标与原版动效曲线
pub struct AssetLibrary {
    pub fonts: fonts::FontSystem,
    pub icons: icons::IconLibrary,
}

impl AssetLibrary {
    pub fn load() -> Rc<Self> {
        Rc::new(Self {
            fonts: fonts::FontSystem::load(),
            icons: icons::IconLibrary::load(),
        })
    }
}
