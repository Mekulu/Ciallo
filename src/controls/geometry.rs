#[derive(Clone, Copy, Debug, Default)]
pub struct Box2 {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Box2 {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn center(self) -> [f32; 2] {
        [self.x + self.w * 0.5, self.y + self.h * 0.5]
    }
    pub fn size(self) -> [f32; 2] {
        [self.w, self.h]
    }
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
    pub fn hit(self, [x, y]: [f32; 2]) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }
    pub fn expand(self, x: f32, y: f32) -> Self {
        Self::new(self.x - x, self.y - y, self.w + x * 2.0, self.h + y * 2.0)
    }
    pub fn translate(self, [x, y]: [f32; 2]) -> Self {
        Self::new(self.x + x, self.y + y, self.w, self.h)
    }
    pub fn around([x, y]: [f32; 2], w: f32, h: f32) -> Self {
        Self::new(x - w / 2.0, y - h / 2.0, w, h)
    }
    pub fn rect(self) -> skia_safe::Rect {
        skia_safe::Rect::from_xywh(self.x, self.y, self.w, self.h)
    }
}
