use skia_safe::{canvas::SrcRectConstraint, images, surfaces, Canvas, Color, FilterMode, Image, Paint, Rect, SamplingOptions};
use std::{path::Path, time::{Duration, Instant}};

pub const CELL_W: f32 = 192.0;
pub const CELL_H: f32 = 208.0;
pub const SCALES: [f32; 3] = [0.4, 0.55, 0.75];

pub fn size_index(scale: f32) -> usize {
    if scale < 0.475 { 0 } else if scale > 0.65 { 2 } else { 1 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell(pub u8, pub u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clip { Idle, Right, Left, Wave, Jump, Failed, Waiting, Running, Review }

impl Clip {
    fn spec(self) -> (u8, u64, u64) {
        match self {
            Self::Idle => (0, 6, 260),
            Self::Right => (1, 8, 110),
            Self::Left => (2, 8, 110),
            Self::Wave => (3, 4, 180),
            Self::Jump => (4, 5, 130),
            Self::Failed => (5, 8, 160),
            Self::Waiting => (6, 6, 200),
            Self::Running => (7, 6, 140),
            Self::Review => (8, 6, 180),
        }
    }

    pub fn travel(dx: i32) -> Self {
        if dx < 0 { Self::Left } else { Self::Right }
    }

    fn duration(self) -> u64 {
        let (_, frames, ms) = self.spec();
        frames * ms
    }

    pub fn cell(self, elapsed: u64) -> (Cell, u64) {
        let (row, frames, ms) = self.spec();
        let cycle = frames * ms;
        let mut time = elapsed % cycle;
        if self == Self::Idle {
            time = elapsed % (cycle + 4000);
            if time >= cycle { return (Cell(row, 0), cycle + 4000 - time); }
        }
        (Cell(row, (time / ms) as u8), ms - time % ms)
    }
}

pub fn look_cell(dx: f32, dy: f32) -> Cell {
    let angle = dx.atan2(-dy).to_degrees().rem_euclid(360.0);
    direction_cell((angle / 22.5).round() as u8 % 16)
}

pub fn direction_cell(direction: u8) -> Cell {
    Cell(9 + direction / 8, direction % 8)
}

pub struct Animator {
    mood: Clip,
    mood_at: Instant,
    reaction: Option<(Clip, Instant, u64)>,
}

impl Animator {
    pub fn new(now: Instant) -> Self {
        Self { mood: Clip::Idle, mood_at: now, reaction: None }
    }

    pub fn set_mood(&mut self, mood: Clip, now: Instant) -> bool {
        if self.mood != mood {
            self.mood = mood;
            self.mood_at = now;
            true
        } else {
            false
        }
    }

    pub fn react(&mut self, clip: Clip, now: Instant) {
        self.reaction = Some((clip, now, if clip == Clip::Wave { 2 } else { 1 }));
    }

    pub fn reacts(&self, now: Instant) -> bool {
        self.reaction.is_some_and(|(clip, at, times)| elapsed(now, at) < clip.duration() * times)
    }

    pub fn idle(&self) -> bool { self.mood == Clip::Idle }

    pub fn frame(&self, now: Instant, travel: Option<(Clip, Instant)>, walk: Option<(Clip, Instant)>,
        look: Option<(Cell, Instant)>, still: bool) -> (Cell, Instant) {
        if let Some((cell, until)) = look.filter(|(_, until)| now < *until) {
            if travel.is_none() && !self.reacts(now) && walk.is_none() && self.idle() && !still {
                return (cell, until);
            }
        }
        let (clip, at) = travel.or_else(|| self.reaction
            .filter(|_| self.reacts(now)).map(|(clip, at, _)| (clip, at)))
            .or(walk).unwrap_or((self.mood, self.mood_at));
        let (cell, wait) = if still && travel.is_none() && !self.reacts(now) {
            (Cell(self.mood.spec().0, 0), 4000)
        } else {
            clip.cell(elapsed(now, at))
        };
        (cell, now + Duration::from_millis(wait))
    }
}

fn elapsed(now: Instant, at: Instant) -> u64 { now.saturating_duration_since(at).as_millis() as u64 }

pub fn rows(version: u8) -> i32 { if version == 1 { 9 } else { 11 } }

pub fn cell_rect(w: i32, h: i32, version: u8, Cell(row, col): Cell) -> Rect {
    let cw = w as f32 / 8.0;
    let ch = h as f32 / rows(version) as f32;
    Rect::from_xywh(cw * f32::from(col), ch * f32::from(row), cw, ch)
}

pub struct Sheet {
    pub image: Image,
    pub version: u8,
}

impl Sheet {
    pub fn load(path: &Path, version: u8) -> Option<Self> {
        let dimensions = (1536, rows(version) * 208);
        let image = std::fs::read(path).ok()
            .and_then(|bytes| images::deferred_from_encoded_data(skia_safe::Data::new_copy(&bytes), None))
            .filter(|image| image.dimensions() == dimensions.into())
            .and_then(|image| image.make_raster_image(None, skia_safe::image::CachingHint::Disallow))
            .or_else(|| crate::live_sources::decode_image_via_wic(path, dimensions))?;
        Some(Self { image, version })
    }

    pub fn draw(&self, canvas: &Canvas, cell: Cell, target: Rect) {
        let src = cell_rect(self.image.width(), self.image.height(), self.version, cell);
        draw_part(canvas, &self.image, Some(&src), target);
    }

    pub fn thumbnail(&self) -> Option<Image> {
        let cell = cell_rect(self.image.width(), self.image.height(), self.version, Cell(0, 0));
        let side = cell.width().min(cell.height()) * 0.58;
        let head = Rect::from_xywh(cell.center_x() - side / 2.0, cell.height() * 0.34 - side / 2.0, side, side);
        let mut surface = surfaces::raster_n32_premul((88, 88))?;
        // design-allow: color preserve alpha outside the sprite thumbnail
        surface.canvas().clear(Color::TRANSPARENT);
        draw_part(surface.canvas(), &self.image, Some(&head), Rect::from_wh(88.0, 88.0));
        Some(surface.image_snapshot())
    }
}

pub fn draw_part(canvas: &Canvas, image: &Image, source: Option<&Rect>, target: Rect) {
    canvas.draw_image_rect_with_sampling_options(
        image, source.map(|rect| (rect, SrcRectConstraint::Strict)), target,
        SamplingOptions::from(FilterMode::Linear), &Paint::default(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_and_look_directions() {
        assert_eq!(cell_rect(1536, 1872, 1, Cell(8, 7)), Rect::from_xywh(1344.0, 1664.0, CELL_W, CELL_H));
        assert_eq!(cell_rect(1536, 2288, 2, Cell(10, 7)), Rect::from_xywh(1344.0, 2080.0, CELL_W, CELL_H));
        for direction in 0..16 {
            let a = (f32::from(direction) * 22.5).to_radians();
            assert_eq!(look_cell(a.sin(), -a.cos()), direction_cell(direction));
        }
        for (angle, direction) in [(11.24_f32, 0), (11.26, 1), (348.74, 15), (348.76, 0)] {
            let a = angle.to_radians();
            assert_eq!(look_cell(a.sin(), -a.cos()), direction_cell(direction));
        }
    }

    #[test]
    fn idle_deadline_and_frame_priority() {
        assert_eq!(Clip::Idle.cell(1559), (Cell(0, 5), 1));
        assert_eq!(Clip::Idle.cell(1560), (Cell(0, 0), 4000));
        assert_eq!(Clip::Idle.cell(5559), (Cell(0, 0), 1));
        let now = Instant::now();
        let mut animation = Animator::new(now);
        let look = Some((Cell(9, 2), now + Duration::from_secs(1)));
        let walk = Some((Clip::Left, now));
        assert_eq!(animation.frame(now, None, None, None, false).0, Cell(0, 0));
        assert_eq!(animation.frame(now, None, None, look, false).0, Cell(9, 2));
        assert_eq!(animation.frame(now, None, walk, look, false).0, Cell(2, 0));
        animation.react(Clip::Jump, now);
        assert_eq!(animation.frame(now, None, walk, look, false).0, Cell(4, 0));
        assert_eq!(animation.frame(now, Some((Clip::Right, now)), walk, look, false).0, Cell(1, 0));
    }
}
