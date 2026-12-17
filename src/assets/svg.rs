use skia_safe::paint::{Cap, Join, Style};
use skia_safe::{Canvas, Matrix, Paint, Path, PathBuilder, PathFillType, RRect, Rect};

/// The path-based SVG symbols shipped with the application.
pub struct SvgPaths {
    view_box: Rect,
    shapes: Vec<(Path, Style)>,
    stroke_width: f32,
}

fn attribute<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let prefix = format!(" {key}=\"");
    let (_, value) = tag.split_once(&prefix)?;
    value.split_once('"').map(|(value, _)| value)
}

fn parse_transform(raw: &str) -> Option<Matrix> {
    let raw = raw.trim();
    if let Some(inner) = raw.strip_prefix("matrix(").and_then(|s| s.strip_suffix(')')) {
        let nums: Vec<f32> = inner
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|v| !v.is_empty())
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        let [a, b, c, d, e, f]: [f32; 6] = nums.try_into().ok()?;
        // SVG matrix(a b c d e f): x' = a*x + c*y + e, y' = b*x + d*y + f
        return Some(Matrix::new_all(a, c, e, b, d, f, 0.0, 0.0, 1.0));
    }
    if let Some(inner) = raw.strip_prefix("translate(").and_then(|s| s.strip_suffix(')')) {
        let nums: Vec<f32> = inner
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|v| !v.is_empty())
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        let tx = *nums.first()?;
        let ty = nums.get(1).copied().unwrap_or(0.0);
        return Some(Matrix::translate((tx, ty)));
    }
    if let Some(inner) = raw.strip_prefix("scale(").and_then(|s| s.strip_suffix(')')) {
        let nums: Vec<f32> = inner
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|v| !v.is_empty())
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        let sx = *nums.first()?;
        let sy = nums.get(1).copied().unwrap_or(sx);
        return Some(Matrix::scale((sx, sy)));
    }
    None
}

impl SvgPaths {
    pub fn parse(source: &str, mask_only: bool) -> Option<Self> {
        let header = source.split_once("<svg")?.1.split_once('>')?.0;
        let values: Vec<f32> = attribute(header, "viewBox")?
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|v| !v.is_empty())
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        let [x, y, w, h]: [f32; 4] = values.try_into().ok()?;
        let view_box = Rect::from_xywh(x, y, w, h);
        if view_box.is_empty() {
            return None;
        }

        let default_style = if attribute(header, "fill") == Some("none") {
            Style::Stroke
        } else {
            Style::Fill
        };
        let default_even_odd = attribute(header, "fill-rule") == Some("evenodd");
        let stroke_width = attribute(header, "stroke-width")
            .and_then(|n| n.parse().ok())
            .unwrap_or(1.0);
        let mut shapes = Vec::new();
        let mut transform_stack: Vec<Matrix> = vec![Matrix::new_identity()];

        for content in source.split('<') {
            let Some((tag, _)) = content.split_once('>') else { continue };
            let trimmed = tag.trim();
            if trimmed.starts_with("/g") {
                if transform_stack.len() > 1 {
                    transform_stack.pop();
                }
                continue;
            }
            let self_closing = trimmed.ends_with('/');
            let kind = trimmed.split_whitespace().next().unwrap_or("");
            if kind == "g" {
                let mut cur = *transform_stack.last().unwrap();
                if let Some(t) = attribute(tag, "transform").and_then(parse_transform) {
                    cur = cur * t;
                }
                if !self_closing {
                    transform_stack.push(cur);
                }
                continue;
            }

            let number = |name, fallback| {
                attribute(tag, name)
                    .and_then(|s| s.parse::<f32>().ok())
                    .unwrap_or(fallback)
            };
            let path = match kind {
                "path" => attribute(tag, "d").and_then(Path::from_svg),
                "rect" => {
                    let rect = Rect::from_xywh(
                        number("x", 0.0),
                        number("y", 0.0),
                        number("width", 0.0),
                        number("height", 0.0),
                    );
                    let mut builder = PathBuilder::new();
                    let rx = number("rx", 0.0);
                    builder.add_rrect(RRect::new_rect_xy(rect, rx, number("ry", rx)), None, None);
                    Some(builder.detach())
                }
                "circle" => {
                    let mut builder = PathBuilder::new();
                    builder.add_circle((number("cx", 0.0), number("cy", 0.0)), number("r", 0.0), None);
                    Some(builder.detach())
                }
                _ => None,
            };
            let Some(mut path) = path else { continue };
            if default_even_odd || attribute(tag, "fill-rule") == Some("evenodd") {
                path = path.with_fill_type(PathFillType::EvenOdd);
            }
            let mut m = *transform_stack.last().unwrap();
            if let Some(local) = attribute(tag, "transform").and_then(parse_transform) {
                m = m * local;
            }
            if !m.is_identity() {
                path = path.make_transform(&m);
            }
            let style = if attribute(tag, "stroke") == Some("none") {
                Style::Fill
            } else {
                default_style
            };
            shapes.push((path, style));
            if mask_only {
                break;
            }
        }
        (!shapes.is_empty()).then_some(Self {
            view_box,
            shapes,
            stroke_width,
        })
    }

    pub fn draw(&self, canvas: &Canvas, cx: f32, cy: f32, size: f32, paint: &Paint) {
        let scale = size / self.view_box.width().max(self.view_box.height());
        canvas.save();
        canvas.translate((
            cx - self.view_box.center_x() * scale,
            cy - self.view_box.center_y() * scale,
        ));
        canvas.scale((scale, scale));
        let mut paint = paint.clone();
        paint.set_stroke_width(self.stroke_width);
        paint.set_stroke_cap(Cap::Round);
        paint.set_stroke_join(Join::Round);
        for (path, style) in &self.shapes {
            paint.set_style(*style);
            canvas.draw_path(path, &paint);
        }
        canvas.restore();
    }

    #[cfg(test)]
    pub(crate) fn bounds_fit_viewbox(&self) -> bool {
        let margin = self.view_box.width().max(self.view_box.height()) * 0.15;
        let allowed = self.view_box.with_outset((margin, margin));
        self.shapes.iter().all(|(p, _)| {
            let b = p.bounds();
            b.left >= allowed.left
                && b.top >= allowed.top
                && b.right <= allowed.right
                && b.bottom <= allowed.bottom
        })
    }
}
