//! Slider path approximation. Port of `SliderPath` and `PathApproximator` from osu!lazer.

use crate::math::{Vec2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathType {
    Linear,
    PerfectCurve,
    Catmull,
    Bezier,
    BSpline(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct ControlPoint {
    pub pos: Vec2,
    /// Set on the points that start a new segment.
    pub kind: Option<PathType>,
}

/// A slider path flattened to line segments, relative to the slider's position.
#[derive(Clone, Debug, Default)]
pub struct SliderPath {
    points: Vec<Vec2>,
    lengths: Vec<f64>,
}

const CATMULL_DETAIL: usize = 50;
const BEZIER_TOLERANCE: f32 = 0.25;
const ARC_TOLERANCE: f32 = 0.1;

impl SliderPath {
    pub fn new(control: &[ControlPoint], expected_distance: Option<f64>) -> Self {
        let (points, optimised) = calculate_path(control);
        let mut path = SliderPath { points, lengths: Vec::new() };
        path.calculate_lengths(expected_distance, optimised);
        path
    }

    pub fn distance(&self) -> f64 {
        self.lengths.last().copied().unwrap_or(0.0)
    }

    pub fn points(&self) -> &[Vec2] {
        &self.points
    }

    pub fn position_at(&self, progress: f64) -> Vec2 {
        let d = progress.clamp(0.0, 1.0) * self.distance();
        self.interpolate(self.lengths.partition_point(|&l| l < d), d)
    }

    /// The part of the path between two progress values, used to draw snaking sliders.
    pub fn slice(&self, from: f64, to: f64) -> Vec<Vec2> {
        let (d0, d1) = (from.clamp(0.0, 1.0) * self.distance(), to.clamp(0.0, 1.0) * self.distance());
        let start = self.lengths.partition_point(|&l| l < d0);
        let end = self.lengths.partition_point(|&l| l <= d1);
        let mut out = vec![self.interpolate(start, d0)];
        if start < end {
            out.extend_from_slice(&self.points[start..end.min(self.points.len())]);
        }
        out.push(self.interpolate(end, d1));
        out
    }

    fn calculate_lengths(&mut self, expected: Option<f64>, optimised: f64) {
        let mut total = optimised;
        self.lengths.push(0.0);
        for pair in self.points.windows(2) {
            total += (pair[1] - pair[0]).length() as f64;
            self.lengths.push(total);
        }

        let Some(expected) = expected else { return };
        if total == expected {
            return;
        }
        let n = self.points.len();
        // osu!stable does not extend a slider whose last two points are equal.
        if n >= 2 && self.points[n - 1] == self.points[n - 2] && expected > total {
            self.lengths.push(total);
            return;
        }

        self.lengths.pop();
        let mut end = n as isize - 1;
        if total > expected {
            while self.lengths.last().is_some_and(|&l| l >= expected) {
                self.lengths.pop();
                self.points.remove(end as usize);
                end -= 1;
            }
        }
        if end <= 0 {
            self.lengths.push(0.0);
            return;
        }
        let end = end as usize;
        let previous = self.points[end - 1];
        let dir = (self.points[end] - previous).direction().unwrap_or(Vec2::ZERO);
        let last = self.lengths.last().copied().unwrap_or(0.0);
        self.points[end] = previous + dir * (expected - last) as f32;
        self.lengths.push(expected);
    }

    fn interpolate(&self, i: usize, d: f64) -> Vec2 {
        let (Some(&first), Some(&last)) = (self.points.first(), self.points.last()) else {
            return Vec2::ZERO;
        };
        if i == 0 {
            return first;
        }
        if i >= self.points.len() {
            return last;
        }
        let (p0, p1) = (self.points[i - 1], self.points[i]);
        let (d0, d1) = (self.lengths[i - 1], self.lengths[i]);
        if (d0 - d1).abs() <= 1e-7 {
            return p0;
        }
        p0 + (p1 - p0) * ((d - d0) / (d1 - d0)) as f32
    }
}

fn calculate_path(control: &[ControlPoint]) -> (Vec<Vec2>, f64) {
    let mut out: Vec<Vec2> = Vec::new();
    let mut optimised = 0.0;
    let vertices: Vec<Vec2> = control.iter().map(|c| c.pos).collect();
    let mut start = 0;
    for i in 0..control.len() {
        if control[i].kind.is_none() && i < control.len() - 1 {
            continue;
        }
        let segment = &vertices[start..=i];
        let kind = control[start].kind.unwrap_or(PathType::Linear);
        if segment.len() == 1 {
            out.push(segment[0]);
        } else {
            let sub = sub_path(segment, kind, &mut optimised);
            let skip = usize::from(!out.is_empty() && out.last() == sub.first());
            out.extend_from_slice(&sub[skip..]);
        }
        start = i;
    }
    (out, optimised)
}

fn sub_path(points: &[Vec2], kind: PathType, optimised: &mut f64) -> Vec<Vec2> {
    match kind {
        PathType::Linear => points.to_vec(),
        PathType::PerfectCurve => circular_arc(points).unwrap_or_else(|| b_spline(points, points.len())),
        PathType::Catmull => optimise_catmull(&catmull(points), optimised),
        PathType::Bezier => b_spline(points, points.len()),
        PathType::BSpline(degree) => b_spline(points, degree),
    }
}

fn circular_arc(points: &[Vec2]) -> Option<Vec<Vec2>> {
    let &[a, b, c] = points else { return None };
    if ((b.y - a.y) * (c.x - a.x) - (b.x - a.x) * (c.y - a.y)).abs() <= 1e-3 {
        return None;
    }
    let d = 2.0 * (a.x * (b - c).y + b.x * (c - a).y + c.x * (a - b).y);
    let (a2, b2, c2) = (a.length_sq(), b.length_sq(), c.length_sq());
    let centre =
        vec2(a2 * (b - c).y + b2 * (c - a).y + c2 * (a - b).y, a2 * (c - b).x + b2 * (a - c).x + c2 * (b - a).x) / d;
    let (da, dc) = (a - centre, c - centre);
    let radius = da.length();
    let theta_start = (da.y as f64).atan2(da.x as f64);
    let mut theta_end = (dc.y as f64).atan2(dc.x as f64);
    while theta_end < theta_start {
        theta_end += std::f64::consts::TAU;
    }
    let mut direction = 1.0;
    let mut range = theta_end - theta_start;
    let ortho = vec2((c - a).y, -(c - a).x);
    if ortho.dot(b - a) < 0.0 {
        direction = -1.0;
        range = std::f64::consts::TAU - range;
    }

    let amount = if 2.0 * radius <= ARC_TOLERANCE {
        2
    } else {
        ((range / (2.0 * ((1.0 - ARC_TOLERANCE / radius) as f64).acos())).ceil() as usize).max(2)
    };
    if amount >= 1000 {
        return None;
    }
    Some(
        (0..amount)
            .map(|i| {
                let theta = theta_start + direction * (i as f64 / (amount - 1) as f64) * range;
                centre + vec2(theta.cos() as f32, theta.sin() as f32) * radius
            })
            .collect(),
    )
}

fn catmull(p: &[Vec2]) -> Vec<Vec2> {
    let mut out = Vec::with_capacity(p.len() * CATMULL_DETAIL * 2);
    for i in 0..p.len() - 1 {
        let v1 = if i > 0 { p[i - 1] } else { p[i] };
        let v2 = p[i];
        let v3 = p[i + 1];
        let v4 = if i + 2 < p.len() { p[i + 2] } else { v3 + v3 - v2 };
        for c in 0..CATMULL_DETAIL {
            out.push(catmull_point(v1, v2, v3, v4, c as f32 / CATMULL_DETAIL as f32));
            out.push(catmull_point(v1, v2, v3, v4, (c + 1) as f32 / CATMULL_DETAIL as f32));
        }
    }
    out
}

fn catmull_point(a: Vec2, b: Vec2, c: Vec2, d: Vec2, t: f32) -> Vec2 {
    let (t2, t3) = (t * t, t * t * t);
    let axis = |a: f32, b: f32, c: f32, d: f32| {
        0.5 * (2.0 * b + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3)
    };
    vec2(axis(a.x, b.x, c.x, d.x), axis(a.y, b.y, c.y, d.y))
}

/// Keeps vertices that are 6px apart, like osu!stable does, so that "bulbs" do not lengthen the path.
fn optimise_catmull(sub: &[Vec2], optimised: &mut f64) -> Vec<Vec2> {
    let mut out = Vec::new();
    let mut last_start: Option<Vec2> = None;
    let mut removed = 0.0f64;
    for (i, &p) in sub.iter().enumerate() {
        let Some(start) = last_start else {
            out.push(p);
            last_start = Some(p);
            continue;
        };
        let from_start = start.distance(p) as f64;
        removed += sub[i - 1].distance(p) as f64;
        if from_start > 6.0 || (i + 1) % (CATMULL_DETAIL * 2) == 0 || i == sub.len() - 1 {
            out.push(p);
            *optimised += removed - from_start;
            last_start = None;
            removed = 0.0;
        }
    }
    out
}

fn b_spline(points: &[Vec2], degree: usize) -> Vec<Vec2> {
    if points.len() < 2 {
        return points.to_vec();
    }
    let degree = degree.clamp(1, points.len() - 1);
    let mut stack = b_spline_to_bezier(points, degree);
    let mut out = Vec::new();
    while let Some(parent) = stack.pop() {
        if is_flat(&parent) {
            approximate(&parent, &mut out);
        } else {
            let (left, right) = subdivide(&parent);
            stack.push(right);
            stack.push(left);
        }
    }
    out.push(points[points.len() - 1]);
    out
}

/// Splits a B-spline into bezier segments, stacked so that the first one is popped first.
fn b_spline_to_bezier(points: &[Vec2], degree: usize) -> Vec<Vec<Vec2>> {
    let count = points.len() - 1;
    if degree == count {
        return vec![points.to_vec()];
    }
    let mut p = points.to_vec();
    let mut segments = Vec::new();
    for i in 0..count - degree {
        let mut sub = vec![Vec2::ZERO; degree + 1];
        sub[0] = p[i];
        // Boehm's algorithm: insert knots until the segment stands on its own.
        for j in 0..degree - 1 {
            sub[j + 1] = p[i + 1];
            for k in 1..degree - j {
                let l = k.min(count - degree - i) as f32;
                p[i + k] = (p[i + k] * l + p[i + k + 1]) / (l + 1.0);
            }
        }
        sub[degree] = p[i + 1];
        segments.push(sub);
    }
    segments.push(p[count - degree..].to_vec());
    segments.reverse();
    segments
}

fn is_flat(p: &[Vec2]) -> bool {
    p.windows(3).all(|w| (w[0] - w[1] * 2.0 + w[2]).length_sq() <= BEZIER_TOLERANCE * BEZIER_TOLERANCE * 4.0)
}

fn subdivide(p: &[Vec2]) -> (Vec<Vec2>, Vec<Vec2>) {
    let count = p.len();
    let mut mid = p.to_vec();
    let mut left = vec![Vec2::ZERO; count];
    let mut right = vec![Vec2::ZERO; count];
    for i in 0..count {
        left[i] = mid[0];
        right[count - i - 1] = mid[count - i - 1];
        for j in 0..count - i - 1 {
            mid[j] = (mid[j] + mid[j + 1]) / 2.0;
        }
    }
    (left, right)
}

fn approximate(p: &[Vec2], out: &mut Vec<Vec2>) {
    let count = p.len();
    let (mut l, r) = subdivide(p);
    l.extend_from_slice(&r[1..]);
    out.push(p[0]);
    for i in 1..count - 1 {
        let k = 2 * i;
        out.push((l[k - 1] + l[k] * 2.0 + l[k + 1]) * 0.25);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cp(x: f32, y: f32, kind: Option<PathType>) -> ControlPoint {
        ControlPoint { pos: vec2(x, y), kind }
    }

    #[test]
    fn linear_path_is_cut_to_the_expected_length() {
        let path = SliderPath::new(&[cp(0.0, 0.0, Some(PathType::Linear)), cp(100.0, 0.0, None)], Some(60.0));
        assert_eq!(path.distance(), 60.0);
        assert_eq!(path.position_at(0.5), vec2(30.0, 0.0));
        assert_eq!(path.position_at(1.0), vec2(60.0, 0.0));
    }

    #[test]
    fn linear_path_is_extended_to_the_expected_length() {
        let path = SliderPath::new(&[cp(0.0, 0.0, Some(PathType::Linear)), cp(100.0, 0.0, None)], Some(150.0));
        assert_eq!(path.position_at(1.0), vec2(150.0, 0.0));
    }

    #[test]
    fn perfect_curve_stays_on_the_circle() {
        let path = SliderPath::new(
            &[cp(0.0, 0.0, Some(PathType::PerfectCurve)), cp(50.0, 50.0, None), cp(100.0, 0.0, None)],
            None,
        );
        for p in path.points() {
            assert!((p.distance(vec2(50.0, 0.0)) - 50.0).abs() < 0.01);
        }
        assert!((path.distance() - 157.08).abs() < 0.5);
    }

    #[test]
    fn bezier_keeps_its_endpoints() {
        let path =
            SliderPath::new(&[cp(0.0, 0.0, Some(PathType::Bezier)), cp(50.0, 100.0, None), cp(100.0, 0.0, None)], None);
        assert_eq!(path.points().first(), Some(&vec2(0.0, 0.0)));
        assert_eq!(path.points().last(), Some(&vec2(100.0, 0.0)));
    }

    #[test]
    fn slice_covers_the_requested_part() {
        let path = SliderPath::new(&[cp(0.0, 0.0, Some(PathType::Linear)), cp(100.0, 0.0, None)], None);
        let part = path.slice(0.25, 0.75);
        assert_eq!(part.first(), Some(&vec2(25.0, 0.0)));
        assert_eq!(part.last(), Some(&vec2(75.0, 0.0)));
    }
}
