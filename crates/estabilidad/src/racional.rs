//! Aritmética racional exacta para fps y tiempo: sin deriva de float en
//! proyectos de 8 h. Overflow = error tipado, nunca wrap silencioso.
use crate::{Error, Resultado};
use std::cmp::Ordering;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Racional {
    num: i64,
    den: i64, // siempre > 0, fracción reducida
}

fn mcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.abs()
}

impl Racional {
    pub fn nuevo(num: i64, den: i64) -> Resultado<Self> {
        Self::desde_i128(num as i128, den as i128)
    }
    fn desde_i128(num: i128, den: i128) -> Resultado<Self> {
        if den == 0 {
            return Err(Error("racional con denominador cero".into()));
        }
        let (num, den) = if den < 0 { (-num, -den) } else { (num, den) };
        let g = mcd(num, den).max(1);
        let (num, den) = (num / g, den / g);
        Ok(Racional {
            num: i64::try_from(num).map_err(|_| Error("racional fuera de rango i64".into()))?,
            den: i64::try_from(den).map_err(|_| Error("racional fuera de rango i64".into()))?,
        })
    }
    pub fn entero(v: i64) -> Self {
        Racional { num: v, den: 1 }
    }
    pub fn num(&self) -> i64 {
        self.num
    }
    pub fn den(&self) -> i64 {
        self.den
    }
    pub fn sumar(self, otro: Racional) -> Resultado<Self> {
        Self::desde_i128(
            self.num as i128 * otro.den as i128 + otro.num as i128 * self.den as i128,
            self.den as i128 * otro.den as i128,
        )
    }
    pub fn restar(self, otro: Racional) -> Resultado<Self> {
        self.sumar(Racional {
            num: otro
                .num
                .checked_neg()
                .ok_or_else(|| Error("racional fuera de rango i64".into()))?,
            den: otro.den,
        })
    }
    pub fn mul(self, otro: Racional) -> Resultado<Self> {
        Self::desde_i128(
            self.num as i128 * otro.num as i128,
            self.den as i128 * otro.den as i128,
        )
    }
    pub fn div(self, otro: Racional) -> Resultado<Self> {
        if otro.num == 0 {
            return Err(Error("división racional por cero".into()));
        }
        Self::desde_i128(
            self.num as i128 * otro.den as i128,
            self.den as i128 * otro.num as i128,
        )
    }
    pub fn cmp_racional(&self, otro: &Racional) -> Ordering {
        (self.num as i128 * otro.den as i128).cmp(&(otro.num as i128 * self.den as i128))
    }
    /// Redondeo a entero, mitad alejándose de cero (documentado).
    pub fn redondear(&self) -> i64 {
        let (n, d) = (self.num as i128, self.den as i128);
        let cociente = n / d;
        let resto = n % d;
        let ajuste = if 2 * resto.abs() >= d {
            if n >= 0 { 1 } else { -1 }
        } else {
            0
        };
        (cociente + ajuste) as i64
    }
    pub fn a_f64(&self) -> f64 {
        self.num as f64 / self.den as f64
    }
}
