use super::*;
use crate::assets::fonts::FontSystem;

/// The same clock drives every editor in the island window. Inactive editors
/// don't request any frames. Typing starts a fresh, visible half-cycle.
#[derive(Default)]
pub(crate) struct CaretBlink {
    phase: f32,
}

impl CaretBlink {
    pub(super) fn visible(&self) -> bool { self.phase < 0.5 }

    pub(super) fn input(&mut self, event: &InputEvent) {
        if matches!(event, InputEvent::MouseDown(..) | InputEvent::MouseUp(..)
            | InputEvent::TextInput(_) | InputEvent::ImeComposing(_) | InputEvent::KeyBackspace
            | InputEvent::KeyHorizontal(_) | InputEvent::KeyHome | InputEvent::KeyEnd
            | InputEvent::KeyDelete | InputEvent::KeyEnter | InputEvent::KeyChar(_)
            | InputEvent::WindowBlur)
        {
            self.phase = 0.0;
        }
    }

    pub(super) fn tick(&mut self, dt: f32, focused: bool) -> bool {
        let before = self.visible();
        self.phase = if focused { (self.phase + dt) % 1.0 } else { 0.0 };
        focused && self.visible() != before
    }
}

pub(crate) fn draw_caret(canvas: &Canvas, x: f32, cy: f32, height: f32, alpha: f32) {
    let ink = UiCtx::current().color(ColorRole::FocusRing);
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_color(ink.with_a((ink.a() as f32 * alpha).round() as u8));
    canvas.draw_round_rect(Rect::from_xywh(x, cy - height * 0.5, 1.35, height), 0.65, 0.65, &paint);
}

#[derive(Clone, Copy)]
pub(crate) struct FieldStyle {
    pub(crate) scale: TextScale,
    pub(crate) accent: AccentRole,
    pub(crate) centered: bool,
    pub(crate) height: f32,
}

impl FieldStyle {
    pub(crate) fn line(scale: TextScale) -> Self {
        Self { scale, accent: AccentRole::Blue, centered: false, height: 17.0 }
    }
}

#[derive(Default)]
pub(crate) struct Field {
    pub(crate) text: String,
    pub(crate) preedit: String,
    pub(crate) caret: usize,
    pub(crate) selected: bool,
}

impl Field {
    pub(crate) fn at_end(text: String, preedit: &str) -> Self {
        Self { caret: text.len(), text, preedit: preedit.to_owned(), selected: false }
    }

    pub(crate) fn blur(&mut self) {
        self.selected = false;
        self.preedit.clear();
    }

    fn insert(&mut self, input: &str, max_chars: usize) {
        let retained = if self.selected {
            0
        } else {
            self.text.chars().count()
        };
        let input: String = input
            .chars()
            .filter(|ch| !ch.is_control())
            .take(max_chars.saturating_sub(retained))
            .collect();
        if input.is_empty() {
            return;
        }
        if self.selected {
            self.text.clear();
            self.caret = 0;
            self.selected = false;
        }
        self.text.insert_str(self.caret, &input);
        self.caret += input.len();
    }

    pub(crate) fn on_key(&mut self, event: &InputEvent, max_chars: usize) -> bool {
        match event {
            InputEvent::TextInput(text) => {
                self.preedit.clear();
                self.insert(text, max_chars);
            }
            InputEvent::ImeComposing(text) => self.preedit.clone_from(text),
            InputEvent::KeyBackspace if self.preedit.is_empty() => {
                if self.selected {
                    self.text.clear();
                    self.caret = 0;
                    self.selected = false;
                } else if let Some((previous, _)) =
                    self.text[..self.caret].char_indices().next_back()
                {
                    self.text.drain(previous..self.caret);
                    self.caret = previous;
                }
            }
            InputEvent::KeyDelete if self.preedit.is_empty() => {
                if self.selected {
                    self.text.clear();
                    self.caret = 0;
                    self.selected = false;
                } else if let Some(ch) = self.text[self.caret..].chars().next() {
                    self.text.drain(self.caret..self.caret + ch.len_utf8());
                }
            }
            InputEvent::KeyHome if self.preedit.is_empty() => {
                self.caret = 0;
                self.selected = false;
            }
            InputEvent::KeyEnd if self.preedit.is_empty() => {
                self.caret = self.text.len();
                self.selected = false;
            }
            InputEvent::KeyHorizontal(right) if self.preedit.is_empty() => {
                self.caret = if self.selected {
                    if *right {
                        self.text.len()
                    } else {
                        0
                    }
                } else if *right {
                    self.caret
                        + self.text[self.caret..]
                            .chars()
                            .next()
                            .map_or(0, char::len_utf8)
                } else {
                    self.text[..self.caret]
                        .char_indices()
                        .next_back()
                        .map_or(0, |(index, _)| index)
                };
                self.selected = false;
            }
            InputEvent::KeyChar('A') if crate::window::shelf_modifiers().0 => self.selected = true,
            InputEvent::KeyChar('C') if crate::window::shelf_modifiers().0 => {
                if !self.text.is_empty() {
                    let _ = crate::clipboard_store::write_text_to_clipboard(&self.text);
                }
            }
            InputEvent::KeyChar('X') if crate::window::shelf_modifiers().0 => {
                if !self.text.is_empty() {
                    let _ = crate::clipboard_store::write_text_to_clipboard(&self.text);
                    if self.selected {
                        self.text.clear();
                        self.caret = 0;
                        self.selected = false;
                    }
                }
            }
            InputEvent::KeyChar('V') if crate::window::shelf_modifiers().0 => {
                if let Some((kind, text, _, _)) = crate::clipboard_store::read_system_clipboard() {
                    if kind == "text" {
                        self.insert(&text, max_chars);
                    }
                }
            }
            InputEvent::KeyChar(_)
            | InputEvent::KeySpace
            | InputEvent::KeyHorizontal(_)
            | InputEvent::KeyBackspace
            | InputEvent::KeyDelete
            | InputEvent::KeyHome
            | InputEvent::KeyEnd
            | InputEvent::KeyArrowUp
            | InputEvent::KeyArrowDown => {}
            _ => return false,
        }
        true
    }

    pub(crate) fn draw(
        &self,
        canvas: &Canvas,
        fonts: &FontSystem,
        area: Rect,
        style: FieldStyle,
        hint: &str,
        focused: bool,
        caret_on: bool,
    ) -> Option<(f32, f32)> {
        let ctx = UiCtx::current();
        let spec = ctx.text(style.scale, TextInk::Role(TextRole::Primary));
        let replacing = self.selected && !self.preedit.is_empty();
        let (before, after) = if replacing {
            ("", "")
        } else {
            self.text.split_at(self.caret)
        };
        let input = format!("{before}{}{after}", self.preedit);
        let before_w = if self.preedit.is_empty() { 0.0 } else { fonts.measure_width(before, &spec) };
        let caret = fonts.measure_width(&input[..before.len() + self.preedit.len()], &spec);
        let width = fonts.measure_width(&input, &spec).ceil() + 4.0;
        let centered = if style.centered { ((area.width() - width) * 0.5).max(0.0) } else { 0.0 };
        let shift = if focused { (caret - area.width() + 2.0).max(0.0) } else { 0.0 };
        let x = area.left + centered - shift;
        let cy = area.center_y();
        canvas.save();
        canvas.clip_rect(area, ClipOp::Intersect, true);
        if input.is_empty() {
            if !focused {
                fonts.draw_text_centered_y(
                    canvas, hint, x, cy, area.width(),
                    &ctx.text(style.scale, TextInk::Role(TextRole::Tertiary)),
                );
            }
        } else {
            if self.selected && self.preedit.is_empty() {
                let mut paint = Paint::default();
                paint.set_color(ctx.color(ColorRole::SelectionFill));
                canvas.draw_rect(Rect::from_xywh(x, cy - style.height * 0.5, width, style.height), &paint);
            }
            fonts.draw_text_centered_y(canvas, &input, x, cy, width, &spec);
            if !self.preedit.is_empty() && caret > before_w {
                let mut ul = Paint::default();
                ul.set_color(theme::status_icon(theme::fill_accent(style.accent)));
                canvas.draw_rect(
                    Rect::from_xywh(x + before_w, cy + style.height * 0.5 - 1.5, caret - before_w, 1.2),
                    &ul,
                );
            }
        }
        if focused && (!self.selected || replacing || input.is_empty()) && caret_on {
            draw_caret(canvas, x + caret, cy, style.height - 2.0, 1.0);
        }
        canvas.restore();
        focused.then_some((x + caret, area.bottom + 4.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_only_invalidates_on_focused_edges_and_restarts_when_typing() {
        let mut blink = CaretBlink::default();
        assert!(!blink.tick(0.75, false));
        assert!(blink.visible());
        assert!(!blink.tick(0.49, true));
        assert!(blink.tick(0.02, true));
        assert!(!blink.visible());
        blink.input(&InputEvent::MouseMove(100., 20.));
        assert!(!blink.visible());
        for event in [InputEvent::MouseUp(10., 12.), InputEvent::TextInput("新".into()),
            InputEvent::ImeComposing("zi".into()), InputEvent::KeyBackspace, InputEvent::KeyHorizontal(false)] {
            blink.input(&event);
            assert!(blink.visible());
            assert!(blink.tick(0.5, true));
            assert!(!blink.visible());
        }
        assert!(blink.tick(0.5, true));
        assert!(blink.visible());
        assert!(!blink.tick(0.7, false));
    }
}
