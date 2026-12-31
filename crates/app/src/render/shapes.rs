//! What a frame is made of, in pixels. Nothing here touches the GPU.

use bytemuck::{Pod, Zeroable};
use rewind_core::math::Vec2;
use std::ops::Range;
use egui_wgpu::wgpu;
use std::sync::Arc;

pub type Rgba = [f32; 4];

pub fn rgb(c: [u8; 3]) -> [f32; 3] {
    c.map(|v| v as f32 / 255.0)
}

pub fn alpha(c: [f32; 3], a: f32) -> Rgba {
    [c[0], c[1], c[2], a]
}

pub fn blend(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

pub const WHITE: [f32; 3] = [1.0; 3];

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Shape {
    center: [f32; 2],
    half: [f32; 2],
    direction: [f32; 2],
    style: [f32; 2],
    color: Rgba,
    color2: Rgba,
    params: [f32; 4],
}

impl Shape {
    pub const LAYOUT: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
        0 => Float32x2, 1 => Float32x2, 2 => Float32x2, 3 => Float32x2, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4
    ];

    fn new(kind: f32, center: Vec2, half: [f32; 2], color: Rgba, params: [f32; 4]) -> Shape {
        Shape {
            center: [center.x, center.y],
            half,
            direction: [1.0, 0.0],
            style: [kind, 0.0],
            color,
            color2: color,
            params,
        }
    }

    fn round(kind: f32, center: Vec2, reach: f32, color: Rgba, params: [f32; 4]) -> Shape {
        Shape::new(kind, center, [reach + 1.0; 2], color, params)
    }

    pub fn disc(center: Vec2, radius: f32, color: Rgba) -> Shape {
        Shape::round(0.0, center, radius, color, [radius, 1.0, 0.0, 0.0])
    }

    /// A disc that goes from `inner` to `outer`; `power` pushes the change towards the edge.
    pub fn gradient(center: Vec2, radius: f32, inner: Rgba, outer: Rgba, power: f32) -> Shape {
        let shape = Shape::round(0.0, center, radius, inner, [radius, power, 0.0, 0.0]);
        Shape { color2: outer, ..shape }
    }

    pub fn ring(center: Vec2, radius: f32, thickness: f32, color: Rgba) -> Shape {
        Shape::round(1.0, center, radius + thickness, color, [radius, thickness, 0.0, 0.0])
    }

    /// Part of a ring, clockwise from the top. `sweep` is a fraction of a turn.
    pub fn arc(center: Vec2, radius: f32, thickness: f32, sweep: f32, color: Rgba) -> Shape {
        Shape::round(1.0, center, radius + thickness, color, [radius, thickness, 0.0, sweep.max(1e-4)])
    }

    pub fn glow(center: Vec2, radius: f32, power: f32, color: Rgba) -> Shape {
        let shape = Shape::round(2.0, center, radius, color, [radius, power, 0.0, 0.0]);
        Shape { style: [2.0, 1.0], ..shape }
    }

    pub fn line(from: Vec2, to: Vec2, width: f32, start: Rgba, end: Rgba) -> Shape {
        let half = from.distance(to) * 0.5;
        let direction = (to - from).direction().unwrap_or(Vec2 { x: 1.0, y: 0.0 });
        let reach = width * 0.5 + 1.0;
        let shape =
            Shape::new(3.0, from.lerp(to, 0.5), [half + reach, reach], start, [half, width * 0.5, 0.0, 0.0]);
        Shape { color2: end, direction: [direction.x, direction.y], ..shape }
    }

    pub fn cross(center: Vec2, arm: f32, width: f32, color: Rgba) -> Shape {
        Shape::round(4.0, center, arm + width, color, [arm, width * 0.5, 0.0, 0.0])
    }

    /// A chevron that points towards `direction`.
    pub fn arrow(center: Vec2, size: f32, width: f32, direction: Vec2, color: Rgba) -> Shape {
        let shape = Shape::round(5.0, center, size + width, color, [size, width * 0.5, 0.0, 0.0]);
        Shape { direction: [direction.x, direction.y], ..shape }
    }

    pub fn glyph(center: Vec2, half: [f32; 2], uv: [f32; 4], color: Rgba) -> Shape {
        Shape::new(6.0, center, half, color, uv)
    }

    pub fn frame(center: Vec2, half: [f32; 2], radius: f32, thickness: f32, color: Rgba) -> Shape {
        let reach = [half[0] + thickness + 1.0, half[1] + thickness + 1.0];
        Shape::new(7.0, center, reach, color, [half[0], half[1], radius, thickness])
    }

    pub fn additive(mut self) -> Shape {
        self.style[1] = 1.0;
        self
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Segment {
    a: [f32; 2],
    b: [f32; 2],
    reach: f32,
}

impl Segment {
    pub const LAYOUT: [wgpu::VertexAttribute; 3] =
        wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32];
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Body {
    low: [f32; 2],
    high: [f32; 2],
    radius_alpha: [f32; 2],
    color: [f32; 3],
}

impl Body {
    pub const LAYOUT: [wgpu::VertexAttribute; 4] =
        wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x2, 3 => Float32x3];
}

#[derive(Clone, Debug)]
pub enum Step {
    Shapes(Range<u32>),
    /// A slider body and the segments that form it.
    Body(u32, Range<u32>),
}

/// A picture for behind the playfield. The id tells whether it is already on the GPU.
pub struct Picture {
    pub id: u64,
    pub sharp: image::RgbaImage,
    pub blurred: image::RgbaImage,
}

#[derive(Default)]
pub struct Scene {
    pub size: [u32; 2],
    pub corner: f32,
    pub dim: f32,
    pub blur: f32,
    pub picture: Option<Arc<Picture>>,
    pub steps: Vec<Step>,
    pub shapes: Vec<Shape>,
    pub segments: Vec<Segment>,
    pub bodies: Vec<Body>,
}

/// Soft shadow around slider bodies, relative to their radius.
const SHADOW: f32 = 1.2;

impl Scene {
    pub fn add(&mut self, shape: Shape) {
        let index = self.shapes.len() as u32;
        self.shapes.push(shape);
        match self.steps.last_mut() {
            Some(Step::Shapes(range)) => range.end = index + 1,
            _ => self.steps.push(Step::Shapes(index..index + 1)),
        }
    }

    pub fn add_body(&mut self, points: &[Vec2], radius: f32, color: [f32; 3], alpha: f32) {
        let Some(&first) = points.first() else { return };
        if alpha <= 0.0 {
            return;
        }
        let reach = radius * SHADOW + 1.0;
        let start = self.segments.len() as u32;
        let (mut low, mut high) = (first, first);
        let mut previous = first;
        for &p in points {
            low = Vec2 { x: low.x.min(p.x), y: low.y.min(p.y) };
            high = Vec2 { x: high.x.max(p.x), y: high.y.max(p.y) };
            // Curves have many more points than pixels need.
            if previous.distance(p) >= 1.5 {
                self.segments.push(Segment { a: [previous.x, previous.y], b: [p.x, p.y], reach });
                previous = p;
            }
        }
        let last = points[points.len() - 1];
        self.segments.push(Segment { a: [previous.x, previous.y], b: [last.x, last.y], reach });
        self.steps.push(Step::Body(self.bodies.len() as u32, start..self.segments.len() as u32));
        self.bodies.push(Body {
            low: [low.x - reach, low.y - reach],
            high: [high.x + reach, high.y + reach],
            radius_alpha: [radius, alpha],
            color,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rewind_core::math::vec2;

    #[test]
    fn bodies_split_the_shapes_around_them() {
        let mut scene = Scene::default();
        scene.add(Shape::disc(Vec2::ZERO, 1.0, [1.0; 4]));
        scene.add(Shape::disc(Vec2::ZERO, 1.0, [1.0; 4]));
        scene.add_body(&[vec2(0.0, 0.0), vec2(0.5, 0.0), vec2(10.0, 0.0)], 5.0, WHITE, 1.0);
        scene.add(Shape::disc(Vec2::ZERO, 1.0, [1.0; 4]));
        assert!(matches!(&scene.steps[..], [Step::Shapes(a), Step::Body(0, s), Step::Shapes(b)]
            if *a == (0..2) && *b == (2..3) && s.end as usize == scene.segments.len()));
    }
}
