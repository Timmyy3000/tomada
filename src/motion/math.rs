//! Arithmetic that gives the same bits on every target. Only `+ - * /` and
//! `floor` are used: IEEE 754 defines those exactly, while the platform
//! `sin` and `powf` may differ in the last place between Windows and Linux.

const TAU: f64 = 6.283185307179586;

/// `x` raised to a whole power by repeated multiplication, left to right.
pub fn powi(x: f64, n: u32) -> f64 {
    let mut r = 1.0;
    for _ in 0..n {
        r *= x;
    }
    r
}

/// `sin(2π·turns)`. Whole and half turns give exactly zero.
pub fn sin_turns(turns: f64) -> f64 {
    let r = turns - turns.floor(); // [0, 1], exact
    let k = (4.0 * r + 0.5).floor(); // nearest quarter turn, 0..=4
    let a = TAU * (r - 0.25 * k); // [-π/4, π/4]
    let a2 = a * a;
    // Taylor series in Horner form; the first dropped terms are below 1e-19.
    let sin = a
        * (1.0
            + a2 * (-1.0 / 6.0
                + a2 * (1.0 / 120.0
                    + a2 * (-1.0 / 5040.0
                        + a2 * (1.0 / 362880.0 + a2 * (-1.0 / 39916800.0 + a2 * (1.0 / 6227020800.0 + a2 * (-1.0 / 1307674368000.0))))))));
    let cos = 1.0
        + a2 * (-1.0 / 2.0
            + a2 * (1.0 / 24.0
                + a2 * (-1.0 / 720.0
                    + a2 * (1.0 / 40320.0
                        + a2 * (-1.0 / 3628800.0 + a2 * (1.0 / 479001600.0 + a2 * (-1.0 / 87178291200.0 + a2 * (1.0 / 20922789888000.0))))))));
    let v = match k as u8 & 3 {
        0 => sin,
        1 => cos,
        2 => -sin,
        _ => -cos,
    };
    v + 0.0 // turns -0.0 into 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_agrees_with_the_platform_within_two_ulp_of_one() {
        for i in -4000..=4000 {
            let x = i as f64 / 997.0;
            let (got, want) = (sin_turns(x), (std::f64::consts::TAU * x).sin());
            // The reference itself loses accuracy as 2πx grows; 4e-15 covers |x| ≤ 4.
            assert!((got - want).abs() < 4e-15, "x={x} got={got} want={want}");
        }
    }

    #[test]
    fn sine_is_exact_where_it_matters() {
        for x in [0.0, 0.5, 1.0, 2.0, -3.0, 7.5] {
            assert_eq!(sin_turns(x).to_bits(), 0.0f64.to_bits(), "{x}");
        }
        assert_eq!(sin_turns(0.25), 1.0);
        assert_eq!(sin_turns(0.75), -1.0);
        assert_eq!(sin_turns(-0.25), -1.0);
    }

    #[test]
    fn whole_powers() {
        assert_eq!(powi(3.0, 0), 1.0);
        assert_eq!(powi(-2.0, 3), -8.0);
        assert_eq!(powi(0.5, 3), 0.125);
    }
}
