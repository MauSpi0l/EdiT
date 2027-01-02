//! RNG determinista (xorshift64*) para propiedades y fuzz reproducibles.

pub struct Rng(u64);

impl Rng {
    pub fn new(semilla: u64) -> Self {
        Rng(semilla | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: usize) -> usize {
        assert!(n > 0);
        (self.next_u64() % n as u64) as usize
    }
    pub fn rango_i64(&mut self, a: i64, b: i64) -> i64 {
        assert!(b > a);
        a + (self.next_u64() % (b - a) as u64) as i64
    }
    pub fn f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}
