//! Vectors and boxes.

pub type V3 = [f64; 3];
/// Minimum corner, then maximum corner.
pub type Aabb = [f64; 6];

#[inline]
pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
pub fn scale(a: V3, f: f64) -> V3 {
    [a[0] * f, a[1] * f, a[2] * f]
}

#[inline]
pub fn mul(a: V3, b: V3) -> V3 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}

#[inline]
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
pub fn len2(a: V3) -> f64 {
    dot(a, a)
}

#[inline]
pub fn len(a: V3) -> f64 {
    len2(a).sqrt()
}

/// Squared horizontal length.
#[inline]
pub fn flat2(a: V3) -> f64 {
    a[0] * a[0] + a[2] * a[2]
}

#[inline]
pub fn dist2(a: V3, b: V3) -> f64 {
    len2(sub(a, b))
}

/// `Vec3.normalize`: too short vectors become zero.
#[inline]
pub fn unit(a: V3) -> V3 {
    let l = len(a);
    if l < 1.0e-5f32 as f64 { [0.0; 3] } else { [a[0] / l, a[1] / l, a[2] / l] }
}

#[inline]
pub fn shifted(b: Aabb, by: V3) -> Aabb {
    [b[0] + by[0], b[1] + by[1], b[2] + by[2], b[3] + by[0], b[4] + by[1], b[5] + by[2]]
}

/// Stretches the box in the direction of `by`.
#[inline]
pub fn expand(mut b: Aabb, by: V3) -> Aabb {
    for a in 0..3 {
        if by[a] < 0.0 { b[a] += by[a] } else { b[a + 3] += by[a] }
    }
    b
}

#[inline]
pub fn inflate(b: Aabb, by: V3) -> Aabb {
    [b[0] - by[0], b[1] - by[1], b[2] - by[2], b[3] + by[0], b[4] + by[1], b[5] + by[2]]
}

#[inline]
pub fn grow(b: Aabb, by: f64) -> Aabb {
    inflate(b, [by; 3])
}

#[inline]
pub fn overlap(a: &Aabb, b: &Aabb) -> bool {
    a[0] < b[3] && a[3] > b[0] && a[1] < b[4] && a[4] > b[1] && a[2] < b[5] && a[5] > b[2]
}

#[inline]
pub fn inside(b: &Aabb, p: V3) -> bool {
    p[0] >= b[0] && p[0] < b[3] && p[1] >= b[1] && p[1] < b[4] && p[2] >= b[2] && p[2] < b[5]
}

#[inline]
pub fn center(b: &Aabb) -> V3 {
    [(b[0] + b[3]) / 2.0, (b[1] + b[4]) / 2.0, (b[2] + b[5]) / 2.0]
}

/// Squared distance from a point to the nearest part of a box.
pub fn dist2_to(b: &Aabb, p: V3) -> f64 {
    (0..3).map(|a| (b[a] - p[a]).max(p[a] - b[a + 3]).max(0.0).powi(2)).sum()
}

/// `AABB.clip`: where the line from `a` to `b` first enters one of the boxes, as a fraction of the way,
/// with the axis and sign of the face that was hit.
pub fn clip(boxes: impl Iterator<Item = Aabb>, a: V3, b: V3) -> Option<(f64, usize, bool)> {
    let d = sub(b, a);
    let mut best = 1.0;
    let mut hit = None;
    for bx in boxes {
        for axis in 0..3 {
            if d[axis].abs() <= 1e-7 {
                continue;
            }
            let positive = d[axis] < 0.0;
            let plane = if positive { bx[axis + 3] } else { bx[axis] };
            let t = (plane - a[axis]) / d[axis];
            let (u, v) = [(1, 2), (2, 0), (0, 1)][axis];
            let (pu, pv) = (a[u] + t * d[u], a[v] + t * d[v]);
            if t > 0.0 && t < best && bx[u] - 1e-7 < pu && pu < bx[u + 3] + 1e-7 && bx[v] - 1e-7 < pv && pv < bx[v + 3] + 1e-7 {
                best = t;
                hit = Some((t, axis, positive));
            }
        }
    }
    hit
}
