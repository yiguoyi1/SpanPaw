//! Only reconstruct boundaries in paint order. A BT/ET pair delimits a
//! text object, not a line. Matrices include enclosing Form transformations.
use super::{Problem, Result};
use lopdf::{Dictionary, Object};

#[derive(Clone, Copy)]
pub(super) struct Matrix([f64; 6]);
impl Default for Matrix {
    fn default() -> Self {
        Self([1., 0., 0., 1., 0., 0.])
    }
}
pub(super) fn number(args: &[Object], i: usize) -> Result<f64> {
    let n = f64::from(args.get(i).ok_or(Problem::Invalid)?.as_float()?);
    if n.is_finite() {
        Ok(n)
    } else {
        Err(Problem::Invalid)
    }
}

impl Matrix {
    pub fn read(args: &[Object]) -> Result<Self> {
        let mut m = [0.0; 6];
        for (i, v) in m.iter_mut().enumerate() {
            *v = number(args, i)?;
        }
        Ok(Self(m))
    }
    pub fn concat(self, rhs: Self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let [u, v, w, x, y, z] = rhs.0;
        Self([
            a * u + c * v,
            b * u + d * v,
            a * w + c * x,
            b * w + d * x,
            a * y + c * z + e,
            b * y + d * z + f,
        ])
    }
}

#[derive(Clone, Copy)]
pub(super) struct State<'a> {
    pub font: Option<&'a Dictionary>,
    pub size: f64,
    pub hscale: f64,
    pub leading: f64,
    pub char_space: f64,
    pub word_space: f64,
    pub matrix: Matrix,
}
impl Default for State<'_> {
    fn default() -> Self {
        Self {
            font: None,
            size: 1.,
            hscale: 1.,
            leading: 0.,
            char_space: 0.,
            word_space: 0.,
            matrix: Matrix::default(),
        }
    }
}
#[derive(Default)]
pub(super) struct Cursor {
    line: Matrix,
    pub advance: f64,
    positioned: bool,
    pub shown: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Pen {
    x: f64,
    y: f64,
    dir_x: f64,
    dir_y: f64,
    width: f64,
    height: f64,
    positioned: bool,
}

impl Cursor {
    pub fn set(&mut self, line: Matrix) {
        self.line = line;
        self.positioned = true;
        self.advance = 0.0;
    }
    pub fn offset(&mut self, x: f64, y: f64) {
        self.set(self.line.concat(Matrix([1., 0., 0., 1., x, y])));
    }
    pub fn position(&self, state: State<'_>) -> Result<Pen> {
        let [a, b, c, d, e, f] = state.matrix.concat(self.line).0;
        let norm = a.hypot(b).max(1e-8);
        let sign = (state.hscale * state.size).signum();
        let pen = Pen {
            x: e + a * self.advance,
            y: f + b * self.advance,
            dir_x: sign * a / norm,
            dir_y: sign * b / norm,
            width: (state.size * state.hscale).abs() * norm,
            height: state.size.abs() * c.hypot(d),
            positioned: self.positioned,
        };
        if ![pen.x, pen.y, pen.width, pen.height]
            .iter()
            .all(|v| v.is_finite())
        {
            return Err(Problem::Invalid);
        }
        Ok(pen)
    }
}

// Word can insert a quarter-em of tracking at a Han/Latin boundary
// without any space character in the text. Ignore only that small inferred
// gap. A literal space, a wider column gap or a line change still wins.
fn mixed_run(left: &str, right: &str) -> bool {
    use crate::encoding::han;
    let latin = |c: char| c.is_ascii_alphanumeric();
    left.ends_with(han) && right.starts_with(latin)
        || left.ends_with(latin) && right.starts_with(han)
}

impl Pen {
    /// Decide on a separator after decoding the new run. Return the start of
    /// its actual glyphs, excluding any inserted separator from edit ranges.
    pub fn separate(
        &self,
        last: Option<Pen>,
        new_object: bool,
        out: &mut String,
        at: usize,
    ) -> usize {
        let Some(prev) = last else { return at };
        let (left, right) = out.split_at(at);
        if left.is_empty() || right.is_empty() || left.ends_with('\n') {
            return at;
        }
        let delta = (self.x - prev.x, self.y - prev.y);
        let along = prev.dir_x * delta.0 + prev.dir_y * delta.1;
        let across = (prev.dir_x * delta.1 - prev.dir_y * delta.0).abs();
        let em = prev.width.min(self.width).max(1e-5);
        let gap = 0.15 * em;
        // A raised or lowered glyph (and the return to the baseline) can
        // shift by a fraction of the body font. Only use the larger height
        // at a contiguous pen position, never across columns or a line reset.
        let height = if along.abs() <= gap {
            prev.height.max(self.height)
        } else {
            prev.height.min(self.height)
        }
        .max(1e-5);
        let parallel = self.dir_x * prev.dir_x + self.dir_y * prev.dir_y;
        // With no positioning instructions there is no evidence to join
        // unrelated text objects. Keep their old line boundary.
        if (new_object && !(prev.positioned && self.positioned))
            || parallel < 0.94
            || across > 0.45 * height
            || along < -0.85 * prev.width.max(self.width)
        {
            out.insert(at, '\n');
        } else if along > gap
            && !left.ends_with(char::is_whitespace)
            && !right.starts_with(char::is_whitespace)
            && !(along <= 0.34 * em && mixed_run(left, right))
        {
            out.insert(at, ' ');
        } else {
            return at;
        }
        at + 1
    }
}
