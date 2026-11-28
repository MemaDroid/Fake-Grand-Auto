// CPU mesh building helpers: boxes, cylinders, extruded profiles and merging.

use glam::{Mat4, Vec3};

use super::renderer::Vertex;

#[derive(Default)]
pub struct MeshBuilder {
    pub verts: Vec<Vertex>,
    pub idx: Vec<u32>,
}

impl MeshBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.idx.is_empty()
    }

    fn push_vert(&mut self, pos: Vec3, nrm: Vec3, uv: [f32; 2], col: [f32; 4], tex: f32) -> u32 {
        let i = self.verts.len() as u32;
        self.verts.push(Vertex {
            pos: [pos.x, pos.y, pos.z],
            nrm: [nrm.x, nrm.y, nrm.z],
            uv,
            col,
            tex,
        });
        i
    }

    /// Adds a quad. Corners must be given counter-clockwise when looking from the normal side.
    pub fn quad(
        &mut self,
        a: Vec3,
        b: Vec3,
        c: Vec3,
        d: Vec3,
        nrm: Vec3,
        uvs: [[f32; 2]; 4],
        col: [f32; 4],
        tex: f32,
    ) {
        let base = self.verts.len() as u32;
        self.push_vert(a, nrm, uvs[0], col, tex);
        self.push_vert(b, nrm, uvs[1], col, tex);
        self.push_vert(c, nrm, uvs[2], col, tex);
        self.push_vert(d, nrm, uvs[3], col, tex);
        self.idx
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// Axis-aligned box. Tex uv scale in "tiles per meter" per axis.
    pub fn box3(&mut self, c: Vec3, size: Vec3, tex: f32, uv_per_m: f32, col: [f32; 4]) {
        self.box3_uv(c, size, tex, [uv_per_m, uv_per_m, uv_per_m], col);
    }

    pub fn box3_uv(
        &mut self,
        c: Vec3,
        size: Vec3,
        tex: f32,
        scale: [f32; 3],
        col: [f32; 4],
    ) {
        let h = size * 0.5;
        let (x0, x1) = (c.x - h.x, c.x + h.x);
        let (y0, y1) = (c.y - h.y, c.y + h.y);
        let (z0, z1) = (c.z - h.z, c.z + h.z);
        let (su, sv, sw) = (scale[0], scale[1], scale[2]);
        let w = size.x * su;
        let hh = size.y * sv;
        let d = size.z * sw;
        let o = [0.0, 0.0];
        let u = |x: f32| x;
        // +Z front
        self.quad(
            Vec3::new(x0, y0, z1),
            Vec3::new(x1, y0, z1),
            Vec3::new(x1, y1, z1),
            Vec3::new(x0, y1, z1),
            Vec3::Z,
            [[o[0], hh], [w, hh], [w, o[1]], [o[0], o[1]]],
            col,
            tex,
        );
        // -Z back
        self.quad(
            Vec3::new(x1, y0, z0),
            Vec3::new(x0, y0, z0),
            Vec3::new(x0, y1, z0),
            Vec3::new(x1, y1, z0),
            Vec3::NEG_Z,
            [[o[0], hh], [w, hh], [w, o[1]], [o[0], o[1]]],
            col,
            tex,
        );
        // +X right
        self.quad(
            Vec3::new(x1, y0, z1),
            Vec3::new(x1, y0, z0),
            Vec3::new(x1, y1, z0),
            Vec3::new(x1, y1, z1),
            Vec3::X,
            [[o[0], hh], [d, hh], [d, o[1]], [o[0], o[1]]],
            col,
            tex,
        );
        // -X left
        self.quad(
            Vec3::new(x0, y0, z0),
            Vec3::new(x0, y0, z1),
            Vec3::new(x0, y1, z1),
            Vec3::new(x0, y1, z0),
            Vec3::NEG_X,
            [[o[0], hh], [d, hh], [d, o[1]], [o[0], o[1]]],
            col,
            tex,
        );
        // +Y top
        self.quad(
            Vec3::new(x0, y1, z1),
            Vec3::new(x1, y1, z1),
            Vec3::new(x1, y1, z0),
            Vec3::new(x0, y1, z0),
            Vec3::Y,
            [[0.0, 0.0], [w, 0.0], [w, d], [0.0, d]],
            col,
            tex,
        );
        // -Y bottom
        self.quad(
            Vec3::new(x0, y0, z0),
            Vec3::new(x1, y0, z0),
            Vec3::new(x1, y0, z1),
            Vec3::new(x0, y0, z1),
            Vec3::NEG_Y,
            [[0.0, 0.0], [w, 0.0], [w, d], [0.0, d]],
            col,
            tex,
        );
        let _ = u;
    }

    /// Vertical wall quad in x/z plane facing outward from `c`.
    pub fn wall(
        &mut self,
        a: Vec3,
        b: Vec3,
        height: f32,
        nrm: Vec3,
        tex: f32,
        scale: [f32; 2],
        col: [f32; 4],
    ) {
        let len = (b - a).length() * scale[0];
        let h = height * scale[1];
        self.quad(
            a,
            b,
            b + Vec3::Y * height,
            a + Vec3::Y * height,
            nrm,
            [[0.0, h], [len, h], [len, 0.0], [0.0, 0.0]],
            col,
            tex,
        );
    }

    /// Flat quad on the ground (facing +Y) defined by center/size/rotation around Y.
    pub fn ground_quad(&mut self, c: Vec3, w: f32, d: f32, yaw: f32, tex: f32, uv: [f32; 2], col: [f32; 4]) {
        let dir = Vec3::new(yaw.sin(), 0.0, yaw.cos());
        let right = Vec3::new(dir.z, 0.0, -dir.x);
        let hw = right * (w * 0.5);
        let hd = dir * (d * 0.5);
        let y = Vec3::Y * c.y;
        let p0 = c - hw - hd + y;
        let p1 = c + hw - hd + y;
        let p2 = c + hw + hd + y;
        let p3 = c - hw + hd + y;
        self.quad(
            p3,
            p2,
            p1,
            p0,
            Vec3::Y,
            [[0.0, 0.0], [uv[0], 0.0], [uv[0], uv[1]], [0.0, uv[1]]],
            col,
            tex,
        );
    }

    pub fn cylinder(
        &mut self,
        center: Vec3,
        radius: f32,
        height: f32,
        segments: u32,
        tex_side: f32,
        tex_cap: f32,
        col: [f32; 4],
        cap_col: [f32; 4],
    ) {
        let seg = segments.max(3);
        for i in 0..seg {
            let a0 = i as f32 / seg as f32 * std::f32::consts::TAU;
            let a1 = (i + 1) as f32 / seg as f32 * std::f32::consts::TAU;
            let d0 = Vec3::new(a0.sin(), 0.0, a0.cos());
            let d1 = Vec3::new(a1.sin(), 0.0, a1.cos());
            let n0 = d0;
            let n1 = d1;
            let b0 = center + d0 * radius - Vec3::Y * height * 0.5;
            let b1 = center + d1 * radius - Vec3::Y * height * 0.5;
            let t0 = b0 + Vec3::Y * height;
            let t1 = b1 + Vec3::Y * height;
            let u0 = i as f32 / seg as f32;
            let u1 = (i + 1) as f32 / seg as f32;
            let base = self.verts.len() as u32;
            self.verts.push(Vertex { pos: b0.into(), nrm: n0.into(), uv: [u0, 1.0], col, tex: tex_side });
            self.verts.push(Vertex { pos: b1.into(), nrm: n1.into(), uv: [u1, 1.0], col, tex: tex_side });
            self.verts.push(Vertex { pos: t1.into(), nrm: n1.into(), uv: [u1, 0.0], col, tex: tex_side });
            self.verts.push(Vertex { pos: t0.into(), nrm: n0.into(), uv: [u0, 0.0], col, tex: tex_side });
            self.idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);

            // top cap
            let cb = self.verts.len() as u32;
            let ctr = center + Vec3::Y * height * 0.5;
            let cap_uv = |p: Vec3| {
                [
                    0.5 + (p.x - ctr.x) / (radius * 2.0),
                    0.5 + (p.z - ctr.z) / (radius * 2.0),
                ]
            };
            self.verts.push(Vertex { pos: ctr.into(), nrm: Vec3::Y.into(), uv: [0.5, 0.5], col: cap_col, tex: tex_cap });
            self.verts.push(Vertex { pos: t0.into(), nrm: Vec3::Y.into(), uv: cap_uv(t0), col: cap_col, tex: tex_cap });
            self.verts.push(Vertex { pos: t1.into(), nrm: Vec3::Y.into(), uv: cap_uv(t1), col: cap_col, tex: tex_cap });
            self.idx.extend_from_slice(&[cb, cb + 1, cb + 2]);
        }
    }

    /// Cylinder laid along the X axis (wheels). Caps use the given texture with circular uv.
    pub fn wheel(&mut self, center: Vec3, radius: f32, width: f32, segments: u32, tex_cap: f32, tex_tread: f32, cap_uv: [f32; 4]) {
        let seg = segments.max(6);
        let half_w = width * 0.5;
        let tread_col = [0.09, 0.09, 0.1, 0.0];
        for i in 0..seg {
            let a0 = i as f32 / seg as f32 * std::f32::consts::TAU;
            let a1 = (i + 1) as f32 / seg as f32 * std::f32::consts::TAU;
            let n0 = Vec3::new(0.0, a0.cos(), a0.sin());
            let n1 = Vec3::new(0.0, a1.cos(), a1.sin());
            let p0 = center + n0 * radius + Vec3::X * half_w;
            let p1 = center + n1 * radius + Vec3::X * half_w;
            let q0 = center + n0 * radius - Vec3::X * half_w;
            let q1 = center + n1 * radius - Vec3::X * half_w;
            let u0 = i as f32 / seg as f32 * 3.0;
            let u1 = (i + 1) as f32 / seg as f32 * 3.0;
            let base = self.verts.len() as u32;
            self.verts.push(Vertex { pos: p0.into(), nrm: n0.into(), uv: [u0, 0.0], col: tread_col, tex: tex_tread });
            self.verts.push(Vertex { pos: p1.into(), nrm: n1.into(), uv: [u1, 0.0], col: tread_col, tex: tex_tread });
            self.verts.push(Vertex { pos: q1.into(), nrm: n1.into(), uv: [u1, 1.0], col: tread_col, tex: tex_tread });
            self.verts.push(Vertex { pos: q0.into(), nrm: n0.into(), uv: [u0, 1.0], col: tread_col, tex: tex_tread });
            self.idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        // caps
        for side in [-1.0f32, 1.0] {
            let cx = center.x + half_w * side;
            let n = Vec3::X * side;
            let ctr = Vec3::new(cx, center.y, center.z);
            for i in 0..seg {
                let a0 = i as f32 / seg as f32 * std::f32::consts::TAU;
                let a1 = (i + 1) as f32 / seg as f32 * std::f32::consts::TAU;
                let p0 = Vec3::new(cx, center.y + a0.cos() * radius, center.z + a0.sin() * radius);
                let p1 = Vec3::new(cx, center.y + a1.cos() * radius, center.z + a1.sin() * radius);
                let uv = |p: Vec3| {
                    let u = 0.5 + (p.z - center.z) / (radius * 2.0);
                    let v = 0.5 - (p.y - center.y) / (radius * 2.0);
                    [
                        cap_uv[0] + u * (cap_uv[2] - cap_uv[0]),
                        cap_uv[1] + v * (cap_uv[3] - cap_uv[1]),
                    ]
                };
                let base = self.verts.len() as u32;
                self.verts.push(Vertex { pos: ctr.into(), nrm: n.into(), uv: [(cap_uv[0] + cap_uv[2]) * 0.5, (cap_uv[1] + cap_uv[3]) * 0.5], col: [1.0, 1.0, 1.0, 0.0], tex: tex_cap });
                self.verts.push(Vertex { pos: p0.into(), nrm: n.into(), uv: uv(p0), col: [1.0, 1.0, 1.0, 0.0], tex: tex_cap });
                self.verts.push(Vertex { pos: p1.into(), nrm: n.into(), uv: uv(p1), col: [1.0, 1.0, 1.0, 0.0], tex: tex_cap });
                if side > 0.0 {
                    self.idx.extend_from_slice(&[base, base + 1, base + 2]);
                } else {
                    self.idx.extend_from_slice(&[base, base + 2, base + 1]);
                }
            }
        }
    }

    /// Extrude a closed 2D profile (z, y) along X.
    pub fn extrude_profile(&mut self, profile: &[(f32, f32)], width: f32, tex: f32, uv_scale: f32, col: [f32; 4]) {
        let hw = width * 0.5;
        let n = profile.len();
        // side quads
        for i in 0..n {
            let (z0, y0) = profile[i];
            let (z1, y1) = profile[(i + 1) % n];
            let e = Vec3::new(0.0, y1 - y0, z0 - z1);
            let nrm = Vec3::new(0.0, z0 - z1, y1 - y0).normalize_or_zero();
            let _ = e;
            let u0 = ((z0 + y0) * uv_scale).abs();
            let u1 = ((z1 + y1) * uv_scale).abs();
            self.quad(
                Vec3::new(hw, y0, z0),
                Vec3::new(-hw, y0, z0),
                Vec3::new(-hw, y1, z1),
                Vec3::new(hw, y1, z1),
                nrm,
                [[u0, 0.0], [u0 + 0.5, 0.0], [u1 + 0.5, 1.0], [u1, 1.0]],
                col,
                tex,
            );
        }
        // caps: fan from centroid
        let cy = profile.iter().map(|p| p.1).sum::<f32>() / n as f32;
        let cz = profile.iter().map(|p| p.0).sum::<f32>() / n as f32;
        for side in [-1.0f32, 1.0] {
            let x = hw * side;
            let nrm = Vec3::X * side;
            let up = Vec3::new(0.0, 1.0, 0.0);
            let fwd = Vec3::new(0.0, 0.0, 1.0);
            for i in 0..n {
                let (z0, y0) = profile[i];
                let (z1, y1) = profile[(i + 1) % n];
                let p0 = Vec3::new(x, y0, z0);
                let p1 = Vec3::new(x, y1, z1);
                let c = Vec3::new(x, cy, cz);
                let uv = |p: Vec3| [0.5 + p.dot(fwd) * uv_scale, 0.5 - p.dot(up) * uv_scale];
                let base = self.verts.len() as u32;
                self.verts.push(Vertex { pos: c.into(), nrm: nrm.into(), uv: uv(c), col, tex });
                self.verts.push(Vertex { pos: p0.into(), nrm: nrm.into(), uv: uv(p0), col, tex });
                self.verts.push(Vertex { pos: p1.into(), nrm: nrm.into(), uv: uv(p1), col, tex });
                if side > 0.0 {
                    self.idx.extend_from_slice(&[base, base + 2, base + 1]);
                } else {
                    self.idx.extend_from_slice(&[base, base + 1, base + 2]);
                }
            }
        }
    }

    /// Low poly blob (tree canopy), jittered icosphere-ish sphere.
    pub fn blob(&mut self, center: Vec3, radius: Vec3, seed: u32, tex: f32, col: [f32; 4]) {
        let rings = 6;
        let segs = 8;
        let mut rng = crate::assets::Noise::new(seed);
        let mut pts = Vec::new();
        for r in 0..=rings {
            let v = r as f32 / rings as f32;
            let theta = v * std::f32::consts::PI;
            for s in 0..segs {
                let phi = s as f32 / segs as f32 * std::f32::consts::TAU;
                let jitter = 0.82 + rng.next_f() * 0.36;
                let x = theta.sin() * phi.cos() * radius.x * jitter;
                let y = theta.cos() * radius.y * jitter;
                let z = theta.sin() * phi.sin() * radius.z * jitter;
                pts.push(center + Vec3::new(x, y, z));
            }
        }
        let at = |r: usize, s: usize| pts[r * segs + s % segs];
        for r in 0..rings {
            for s in 0..segs {
                let a = at(r, s);
                let b = at(r + 1, s);
                let c = at(r + 1, s + 1);
                let d = at(r, s + 1);
                let nrm = (a - center + b - center + c - center + d - center).normalize_or_zero();
                let uv = |p: Vec3| {
                    [
                        (p.z - center.z) / (radius.z * 2.0) + 0.5,
                        (p.y - center.y) / (radius.y * 2.0) + 0.5,
                    ]
                };
                let base = self.verts.len() as u32;
                self.verts.push(Vertex { pos: a.into(), nrm: nrm.into(), uv: uv(a), col, tex });
                self.verts.push(Vertex { pos: b.into(), nrm: nrm.into(), uv: uv(b), col, tex });
                self.verts.push(Vertex { pos: c.into(), nrm: nrm.into(), uv: uv(c), col, tex });
                self.verts.push(Vertex { pos: d.into(), nrm: nrm.into(), uv: uv(d), col, tex });
                self.idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
            }
        }
    }

    /// Reverse winding for all faces so far (mirrored builds).
    pub fn flip_winding(&mut self) {
        for tri in self.idx.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
    }

    pub fn merge(&mut self, other: MeshBuilder) {
        let base = self.verts.len() as u32;
        self.verts.extend(other.verts);
        self.idx.extend(other.idx.iter().map(|i| i + base));
    }

    /// Vector of (verts, indices) per chunk — helper used by the world builder.
    pub fn append_transformed(&mut self, other: &MeshBuilder, m: Mat4) {
        let base = self.verts.len() as u32;
        let nm = m.inverse().transpose();
        for v in &other.verts {
            let p = m.transform_point3(Vec3::from(v.pos));
            let n = nm.transform_vector3(Vec3::from(v.nrm)).normalize_or_zero();
            self.verts.push(Vertex { pos: p.into(), nrm: n.into(), uv: v.uv, col: v.col, tex: v.tex });
        }
        self.idx.extend(other.idx.iter().map(|i| i + base));
    }
}
