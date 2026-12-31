//! How different two colors look: ΔE by the formula CIEDE2000. Below 2 the difference is barely
//! visible, and above 25 it is clear.
//!
//! Each step is computed in the same order as in the Python server's `domain/color.py`, so both
//! give the same number but for the last digits.

/// A color by its lightness, and how red (or green) and yellow (or blue) it is: CIELAB.
#[derive(Clone, Copy, Debug)]
pub struct Lab {
    light: f64,
    a: f64,
    b: f64,
}

/// White daylight (D65).
const WHITE: [f64; 3] = [0.95047, 1.0, 1.08883];

impl Lab {
    /// The color `RRGGBB`. What follows, such as how transparent it is, doesn't count. None: it
    /// isn't written like that.
    pub fn of(hex: &str) -> Option<Self> {
        let channel = |at: usize| {
            let digits = hex.get(at..at + 2)?;
            u8::from_str_radix(digits, 16).ok().map(linear)
        };
        let (r, g, b) = (channel(0)?, channel(2)?, channel(4)?);
        let x = 0.4124564 * r + 0.3575761 * g + 0.1804375 * b;
        let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
        let z = 0.0193339 * r + 0.1191920 * g + 0.9503041 * b;
        let [x, y, z] = [x / WHITE[0], y / WHITE[1], z / WHITE[2]].map(evened);
        Some(Self {
            light: 116.0 * y - 16.0,
            a: 500.0 * (x - y),
            b: 200.0 * (y - z),
        })
    }
}

/// How much light one of a screen's three colors gives.
fn linear(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Equal steps in what this gives look like equal steps to the eye.
fn evened(light: f64) -> f64 {
    if light > 216.0 / 24389.0 {
        light.powf(1.0 / 3.0)
    } else {
        (24389.0 / 27.0 * light + 16.0) / 116.0
    }
}

/// ΔE. The names are those of the formula, in Sharma, Wu and Dalal (2005).
pub fn difference(one: Lab, two: Lab) -> f64 {
    let c_bar = (one.a.hypot(one.b) + two.a.hypot(two.b)) / 2.0;
    let g = 0.5 * (1.0 - strength(c_bar));
    let (a1, a2) = ((1.0 + g) * one.a, (1.0 + g) * two.a);
    let (c1, c2) = (a1.hypot(one.b), a2.hypot(two.b));
    let (h1, h2) = (hue(one.b, a1), hue(two.b, a2));
    let gray = c1 * c2 == 0.0;

    let turn = if gray {
        0.0
    } else if (h2 - h1).abs() <= 180.0 {
        h2 - h1
    } else if h2 - h1 > 180.0 {
        h2 - h1 - 360.0
    } else {
        h2 - h1 + 360.0
    };
    let (d_light, d_c) = (two.light - one.light, c2 - c1);
    let d_h = 2.0 * (c1 * c2).sqrt() * (turn / 2.0).to_radians().sin();

    let light_bar = (one.light + two.light) / 2.0;
    let c_bar = (c1 + c2) / 2.0;
    let h_bar = if gray {
        h1 + h2
    } else if (h1 - h2).abs() <= 180.0 {
        (h1 + h2) / 2.0
    } else if h1 + h2 < 360.0 {
        (h1 + h2 + 360.0) / 2.0
    } else {
        (h1 + h2 - 360.0) / 2.0
    };

    let t = 1.0 - 0.17 * (h_bar - 30.0).to_radians().cos()
        + 0.24 * (2.0 * h_bar).to_radians().cos()
        + 0.32 * (3.0 * h_bar + 6.0).to_radians().cos()
        - 0.20 * (4.0 * h_bar - 63.0).to_radians().cos();
    let d_theta = 30.0 * (-((h_bar - 275.0) / 25.0).powi(2)).exp();
    let r_c = 2.0 * strength(c_bar);
    let from_middle = (light_bar - 50.0).powi(2);
    let s_light = 1.0 + 0.015 * from_middle / (20.0 + from_middle).sqrt();
    let s_c = 1.0 + 0.045 * c_bar;
    let s_h = 1.0 + 0.015 * c_bar * t;
    let r_t = -(2.0 * d_theta).to_radians().sin() * r_c;

    let (light, c, h) = (d_light / s_light, d_c / s_c, d_h / s_h);
    (light.powi(2) + c.powi(2) + h.powi(2) + r_t * c * h).sqrt()
}

/// From 0 for a gray to nearly 1 for a strong color.
fn strength(c: f64) -> f64 {
    let c7 = c.powf(7.0);
    (c7 / (c7 + 25_f64.powf(7.0))).sqrt()
}

/// Which color it is, as an angle in degrees from 0 to 360. A gray has none, which is 0.
fn hue(b: f64, a: f64) -> f64 {
    if a == 0.0 && b == 0.0 {
        0.0
    } else {
        b.atan2(a).to_degrees().rem_euclid(360.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pairs from the paper's test data, which cover each branch, and its results.
    #[test]
    fn differences_are_those_of_the_paper() {
        for (one, two, expected) in [
            ((50.0, 2.6772, -79.7751), (50.0, 0.0, -82.7485), 2.0425),
            ((50.0, 0.0, 0.0), (50.0, -1.0, 2.0), 2.3669),
            ((50.0, 2.49, -0.001), (50.0, -2.49, 0.0009), 7.1792),
            ((50.0, 2.49, -0.001), (50.0, -2.49, 0.0011), 7.2195),
            ((50.0, -0.001, 2.49), (50.0, 0.0011, -2.49), 4.7461),
            ((50.0, 2.5, 0.0), (56.0, -27.0, -3.0), 31.9030),
            (
                (60.2574, -34.0099, 36.2677),
                (60.4626, -34.1751, 39.4387),
                1.2644,
            ),
            (
                (22.7233, 20.0904, -46.694),
                (23.0331, 14.973, -42.5619),
                2.0373,
            ),
            ((2.0776, 0.0795, -1.135), (0.9033, -0.0636, -0.5514), 0.9082),
        ] {
            let lab = |(light, a, b)| Lab { light, a, b };
            for found in [
                difference(lab(one), lab(two)),
                difference(lab(two), lab(one)),
            ] {
                assert!((found - expected).abs() < 0.00005, "{one:?}: {found}");
            }
        }
    }

    #[test]
    fn a_color_is_written_in_hexadecimal() {
        let red = Lab::of("FF0000FF").unwrap();
        assert!((red.light - 53.24).abs() < 0.01, "{red:?}");
        assert!((red.a - 80.09).abs() < 0.01, "{red:?}");
        assert!((red.b - 67.20).abs() < 0.01, "{red:?}");
        assert_eq!(difference(red, Lab::of("ff0000").unwrap()), 0.0);
        assert!(Lab::of("red").is_none());
    }
}
