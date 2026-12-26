//! Integer geometry on the Logisim canvas (1 unit = 1 pixel at 100% zoom, grid = 10).

use std::fmt;

pub const GRID: i32 = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Pt {
    pub x: i32,
    pub y: i32,
}

impl Pt {
    pub const fn new(x: i32, y: i32) -> Self {
        Pt { x, y }
    }
    pub fn add(self, o: Pt) -> Pt {
        Pt::new(self.x + o.x, self.y + o.y)
    }
    pub fn sub(self, o: Pt) -> Pt {
        Pt::new(self.x - o.x, self.y - o.y)
    }
    pub fn snap(self) -> Pt {
        let s = |v: i32| (v as f32 / GRID as f32).round() as i32 * GRID;
        Pt::new(s(self.x), s(self.y))
    }
}

impl fmt::Display for Pt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({},{})", self.x, self.y)
    }
}

/// Facing direction. Component geometry is defined for `East` and rotated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Dir {
    #[default]
    East,
    West,
    North,
    South,
}

impl Dir {
    pub const ALL: [Dir; 4] = [Dir::East, Dir::South, Dir::West, Dir::North];

    /// Rotate an offset defined for an east-facing component (screen coordinates, y down).
    pub fn rotate(self, p: Pt) -> Pt {
        match self {
            Dir::East => p,
            Dir::West => Pt::new(-p.x, -p.y),
            Dir::North => Pt::new(p.y, -p.x),
            Dir::South => Pt::new(-p.y, p.x),
        }
    }

    /// Inverse of `rotate`: map an offset of a component facing `self` back to east-facing.
    pub fn unrotate(self, p: Pt) -> Pt {
        match self {
            Dir::East => p,
            Dir::West => Pt::new(-p.x, -p.y),
            Dir::North => Pt::new(-p.y, p.x),
            Dir::South => Pt::new(p.y, -p.x),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Dir::East => "east",
            Dir::West => "west",
            Dir::North => "north",
            Dir::South => "south",
        }
    }

    pub fn parse(s: &str) -> Option<Dir> {
        Some(match s {
            "east" => Dir::East,
            "west" => Dir::West,
            "north" => Dir::North,
            "south" => Dir::South,
            _ => return None,
        })
    }

    /// Next direction clockwise (used by the editor's rotate command).
    pub fn cw(self) -> Dir {
        match self {
            Dir::East => Dir::South,
            Dir::South => Dir::West,
            Dir::West => Dir::North,
            Dir::North => Dir::East,
        }
    }

    pub fn unit(self) -> Pt {
        self.rotate(Pt::new(1, 0))
    }
}

/// Axis-aligned rectangle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Rect { x, y, w, h }
    }
    pub fn from_pts(a: Pt, b: Pt) -> Rect {
        let x0 = a.x.min(b.x);
        let y0 = a.y.min(b.y);
        Rect::new(x0, y0, (a.x - b.x).abs(), (a.y - b.y).abs())
    }
    pub fn translate(self, p: Pt) -> Rect {
        Rect::new(self.x + p.x, self.y + p.y, self.w, self.h)
    }
    pub fn rotate(self, d: Dir) -> Rect {
        let a = d.rotate(Pt::new(self.x, self.y));
        let b = d.rotate(Pt::new(self.x + self.w, self.y + self.h));
        Rect::from_pts(a, b)
    }
    pub fn contains(self, p: Pt) -> bool {
        p.x >= self.x && p.x <= self.x + self.w && p.y >= self.y && p.y <= self.y + self.h
    }
    pub fn expand(self, m: i32) -> Rect {
        Rect::new(self.x - m, self.y - m, self.w + 2 * m, self.h + 2 * m)
    }
    pub fn union(self, o: Rect) -> Rect {
        let x0 = self.x.min(o.x);
        let y0 = self.y.min(o.y);
        let x1 = (self.x + self.w).max(o.x + o.w);
        let y1 = (self.y + self.h).max(o.y + o.h);
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }
    pub fn intersects(self, o: Rect) -> bool {
        self.x <= o.x + o.w
            && o.x <= self.x + self.w
            && self.y <= o.y + o.h
            && o.y <= self.y + self.h
    }
    pub fn min(self) -> Pt {
        Pt::new(self.x, self.y)
    }
    pub fn max(self) -> Pt {
        Pt::new(self.x + self.w, self.y + self.h)
    }
}

/// An axis-aligned wire segment between two grid points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Wire {
    pub a: Pt,
    pub b: Pt,
}

impl Wire {
    /// Normalised so that `a <= b`.
    pub fn new(a: Pt, b: Pt) -> Wire {
        if a <= b {
            Wire { a, b }
        } else {
            Wire { a: b, b: a }
        }
    }
    pub fn is_horizontal(&self) -> bool {
        self.a.y == self.b.y
    }
    pub fn is_axis_aligned(&self) -> bool {
        self.a.x == self.b.x || self.a.y == self.b.y
    }
    pub fn len(&self) -> i32 {
        (self.a.x - self.b.x).abs() + (self.a.y - self.b.y).abs()
    }
    pub fn is_empty(&self) -> bool {
        self.a == self.b
    }
    /// True if `p` lies on the segment (endpoints included).
    pub fn contains(&self, p: Pt) -> bool {
        if self.is_horizontal() {
            p.y == self.a.y && p.x >= self.a.x.min(self.b.x) && p.x <= self.a.x.max(self.b.x)
        } else {
            p.x == self.a.x && p.y >= self.a.y.min(self.b.y) && p.y <= self.a.y.max(self.b.y)
        }
    }
    /// True if `p` lies strictly between the endpoints.
    pub fn contains_interior(&self, p: Pt) -> bool {
        self.contains(p) && p != self.a && p != self.b
    }
    pub fn bounds(&self) -> Rect {
        Rect::from_pts(self.a, self.b)
    }
    /// Distance from a (float) point to this segment, for hit testing.
    pub fn distance_to(&self, x: f32, y: f32) -> f32 {
        let (ax, ay, bx, by) = (
            self.a.x as f32,
            self.a.y as f32,
            self.b.x as f32,
            self.b.y as f32,
        );
        let (dx, dy) = (bx - ax, by - ay);
        let l2 = dx * dx + dy * dy;
        let t = if l2 == 0.0 {
            0.0
        } else {
            (((x - ax) * dx + (y - ay) * dy) / l2).clamp(0.0, 1.0)
        };
        let (px, py) = (ax + t * dx, ay + t * dy);
        ((x - px).powi(2) + (y - py).powi(2)).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_is_quarter_turns() {
        let p = Pt::new(-30, 10);
        assert_eq!(Dir::North.rotate(Dir::North.rotate(p)), Dir::West.rotate(p));
        assert_eq!(Dir::South.rotate(Dir::North.rotate(p)), p);
        // East-facing input on the left → north-facing input below.
        assert_eq!(Dir::North.rotate(Pt::new(-30, 0)), Pt::new(0, 30));
    }
}
