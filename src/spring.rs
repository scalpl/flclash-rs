//! Flutter's SpringSimulation, shared by the springs that port upstream's
//! motion: the exit flag's globe turn and the usage chart and ring.

/// Flutter's SpringSimulation for a unit mass.
#[derive(Clone, Copy)]
pub struct Spring {
    end: f64,
    // The position and velocity relative to the end.
    x0: f64,
    v0: f64,
    w0: f64,
    ratio: f64,
}

impl Spring {
    pub fn new(frequency: f64, ratio: f64, start: f64, end: f64, velocity: f64) -> Self {
        Spring { end, x0: start - end, v0: velocity, w0: frequency, ratio }
    }

    pub fn x(&self, t: f64) -> f64 {
        self.end + self.offset(t).0
    }

    pub fn dx(&self, t: f64) -> f64 {
        self.offset(t).1
    }

    fn offset(&self, t: f64) -> (f64, f64) {
        let (z, w0, x0, v0) = (self.ratio, self.w0, self.x0, self.v0);
        if z < 1.0 {
            let wd = w0 * (1.0 - z * z).sqrt();
            let decay = (-z * w0 * t).exp();
            let c1 = x0;
            let c2 = (v0 + z * w0 * x0) / wd;
            let (s, c) = (wd * t).sin_cos();
            let x = decay * (c1 * c + c2 * s);
            let dx = decay * ((c2 * wd - z * w0 * c1) * c - (c1 * wd + z * w0 * c2) * s);
            (x, dx)
        } else if z == 1.0 {
            let decay = (-w0 * t).exp();
            let c2 = v0 + w0 * x0;
            let x = decay * (x0 + c2 * t);
            (x, decay * (c2 - w0 * (x0 + c2 * t)))
        } else {
            let root = (z * z - 1.0).sqrt();
            let r1 = -w0 * (z - root);
            let r2 = -w0 * (z + root);
            let c2 = (v0 - r1 * x0) / (r2 - r1);
            let c1 = x0 - c2;
            let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
            (c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
        }
    }
}
