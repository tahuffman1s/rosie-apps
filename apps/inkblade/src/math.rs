//! Vectors and placings. x is right, y up, z away from the player.

use std::ops::{Add, Mul, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V2 {
    pub x: f32,
    pub z: f32,
}

pub const fn v2(x: f32, z: f32) -> V2 {
    V2 { x, z }
}

impl V2 {
    pub fn len(self) -> f32 {
        (self.x * self.x + self.z * self.z).sqrt()
    }
    /// This direction, one long; nothing stays nothing.
    pub fn unit(self) -> V2 {
        let l = self.len();
        if l < 1e-4 {
            V2::default()
        } else {
            self * (1.0 / l)
        }
    }
    pub fn dot(self, o: V2) -> f32 {
        self.x * o.x + self.z * o.z
    }
    /// The way a figure looks: 0 is away from the player, a quarter turn is right.
    pub fn angle(self) -> f32 {
        self.x.atan2(self.z)
    }
    pub fn at_angle(a: f32) -> V2 {
        v2(a.sin(), a.cos())
    }
    pub fn up(self, y: f32) -> V3 {
        v3(self.x, y, self.z)
    }
}

impl Add for V2 {
    type Output = V2;
    fn add(self, o: V2) -> V2 {
        v2(self.x + o.x, self.z + o.z)
    }
}
impl Sub for V2 {
    type Output = V2;
    fn sub(self, o: V2) -> V2 {
        v2(self.x - o.x, self.z - o.z)
    }
}
impl Mul<f32> for V2 {
    type Output = V2;
    fn mul(self, k: f32) -> V2 {
        v2(self.x * k, self.z * k)
    }
}

/// `a` as the turn from it to `b`, the short way round.
pub fn turn(a: f32, b: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (b - a + PI).rem_euclid(TAU) - PI
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

pub const fn v3(x: f32, y: f32, z: f32) -> V3 {
    V3 { x, y, z }
}

impl V3 {
    pub fn dot(self, o: V3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: V3) -> V3 {
        v3(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    pub fn unit(self) -> V3 {
        let l = self.dot(self).sqrt().max(1e-6);
        self * (1.0 / l)
    }
}

impl Add for V3 {
    type Output = V3;
    fn add(self, o: V3) -> V3 {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl Sub for V3 {
    type Output = V3;
    fn sub(self, o: V3) -> V3 {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Mul<f32> for V3 {
    type Output = V3;
    fn mul(self, k: f32) -> V3 {
        v3(self.x * k, self.y * k, self.z * k)
    }
}

/// Where a part is and how it is turned and stretched.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    x: V3,
    y: V3,
    z: V3,
    t: V3,
}

impl Place {
    pub fn at(t: V3) -> Place {
        Place {
            x: v3(1.0, 0.0, 0.0),
            y: v3(0.0, 1.0, 0.0),
            z: v3(0.0, 0.0, 1.0),
            t,
        }
    }
    pub fn apply(&self, p: V3) -> V3 {
        self.x * p.x + self.y * p.y + self.z * p.z + self.t
    }
    /// Moved, in its own directions.
    pub fn shift(mut self, x: f32, y: f32, z: f32) -> Place {
        self.t = self.apply(v3(x, y, z));
        self
    }
    /// Turned to look along `a` (as [`V2::angle`]).
    pub fn yaw(mut self, a: f32) -> Place {
        let (s, c) = a.sin_cos();
        (self.x, self.z) = (self.x * c - self.z * s, self.x * s + self.z * c);
        self
    }
    /// Tipped forward.
    pub fn pitch(mut self, a: f32) -> Place {
        let (s, c) = a.sin_cos();
        (self.y, self.z) = (self.y * c + self.z * s, self.z * c - self.y * s);
        self
    }
    /// Tipped to its left.
    pub fn roll(mut self, a: f32) -> Place {
        let (s, c) = a.sin_cos();
        (self.x, self.y) = (self.x * c + self.y * s, self.y * c - self.x * s);
        self
    }
    pub fn scale(mut self, x: f32, y: f32, z: f32) -> Place {
        self.x = self.x * x;
        self.y = self.y * y;
        self.z = self.z * z;
        self
    }
}

/// A small generator of random numbers (xorshift): the same seed, the same run.
#[derive(Clone, Debug)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Rng {
        Rng((seed.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995).max(1))
    }
    pub fn roll(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    /// 0 up to `n`, without it.
    pub fn below(&mut self, n: usize) -> usize {
        (self.roll() >> 8) as usize % n.max(1)
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * ((self.roll() >> 8) as f32 / (1u32 << 24) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_figure_looks_where_its_angle_says() {
        let d = v2(3.0, -4.0).unit();
        let p = Place::at(V3::default())
            .yaw(d.angle())
            .apply(v3(0.0, 0.0, 1.0));
        assert!((p.x - d.x).abs() < 1e-5 && (p.z - d.z).abs() < 1e-5);
        assert!((turn(3.0, -3.0) - 0.2831).abs() < 1e-3);
    }
}
