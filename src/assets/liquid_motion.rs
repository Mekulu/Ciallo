//! Ciallo's liquid motion catalog. The desktop UI and the interactive viewer
//! import the same responses. Preview frames are on a 60 Hz simulation clock.
pub use crate::controls::kinetics::*;

pub struct Clip {
    pub id: &'static str,
    pub title: &'static str,
    pub reference: &'static str,
    pub hint: &'static str,
    pub frame: u16,
}

pub const CLIPS: [Clip; 13] = [
    Clip {
        id: "playback",
        title: "播放与暂停",
        reference: "01:30–01:36",
        hint: "点按沙丘上的播放区域，观察图标先变模糊、玻璃边缘随后消退。",
        frame: 122,
    },
    Clip {
        id: "elastic-drag",
        title: "拖动按钮",
        reference: "02:14–02:22",
        hint: "抓住按钮来回拖动，突然换向，再松手观察轮廓回弹。",
        frame: 42,
    },
    Clip {
        id: "sheet",
        title: "拉伸面板",
        reference: "02:23–02:26",
        hint: "按住底部面板再松开，观察先变宽、再收腰。也可以拖住把手反向拉回。",
        frame: 32,
    },
    Clip {
        id: "slider",
        title: "弹性滑块",
        reference: "02:49",
        hint: "拖动滑块，从快到慢改变速度，观察滑块两端的形变和回弹。",
        frame: 136,
    },
    Clip {
        id: "tools",
        title: "按钮分裂与长条",
        reference: "02:54–03:07",
        hint: "点右侧加号分出操作，再试左侧列表按钮展开整条工具栏。",
        frame: 24,
    },
    Clip {
        id: "select",
        title: "Select 分裂",
        reference: "03:08–03:11",
        hint: "点 Select 展开，选择形状，再点 Done 看三块玻璃合回去。",
        frame: 29,
    },
    Clip {
        id: "corner-menu",
        title: "边角按钮展开",
        reference: "03:12–03:16",
        hint: "点边角按钮展开菜单，随后选择一项，观察展开的起点。",
        frame: 24,
    },
    Clip {
        id: "bar-menu",
        title: "长条展开菜单",
        reference: "03:18–03:21",
        hint: "点长条展开选项，选择一行，看菜单收回原来的轮廓。",
        frame: 34,
    },
    Clip {
        id: "row-page",
        title: "列表行展开页面",
        reference: "03:27–03:30",
        hint: "点列表行打开详情，再点返回，观察页面收回到哪一行。",
        frame: 21,
    },
    Clip {
        id: "controls",
        title: "组合控件",
        reference: "03:31–03:40",
        hint: "点中央加号联动整组控件，也可以分别拖动滑块或切换开关。",
        frame: 24,
    },
    Clip {
        id: "scroll",
        title: "滚动与顶边模糊",
        reference: "05:50–05:55",
        hint: "在邮件内滚动或向上拖动，看文字和图片经过固定顶栏。",
        frame: 39,
    },
    Clip {
        id: "press-drag",
        title: "按压与拖动反馈",
        reference: "08:03–08:08",
        hint: "按住花朵上的播放键，向侧面拖动再松手，观察按压和松手时的轮廓变化。",
        frame: 42,
    },
    Clip {
        id: "merge",
        title: "工具栏分裂与融合",
        reference: "11:22–11:26",
        hint: "点右端图标将它分出，再点红色垃圾桶，让它回到工具栏。",
        frame: 18,
    },
];

/// Command-line names and one-based numeric shortcuts resolve to the same item.
pub fn clip_index(name: &str) -> Option<usize> {
    CLIPS
        .iter()
        .position(|clip| clip.id.eq_ignore_ascii_case(name))
        .or_else(|| {
            name.parse::<usize>()
                .ok()
                .filter(|n| (1..=CLIPS.len()).contains(n))
                .map(|n| n - 1)
        })
}
