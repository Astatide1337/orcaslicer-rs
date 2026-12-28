//! std::mt19937 and the libstdc++ uniform distributions used by ContextData.
pub struct Generator {
    state: [u32; 624],
    index: usize,
}
impl Default for Generator {
    fn default() -> Self {
        Self::new(5489)
    }
}
impl Generator {
    pub fn new(seed: u32) -> Self {
        let mut state = [0; 624];
        state[0] = seed;
        for i in 1..624 {
            let x = state[i - 1];
            state[i] = 1812433253u32.wrapping_mul(x ^ (x >> 30)).wrapping_add(i as u32)
        }
        Self { state, index: 624 }
    }
    fn next(&mut self) -> u32 {
        if self.index == 624 {
            for i in 0..624 {
                let y = (self.state[i] & 0x80000000) | (self.state[(i + 1) % 624] & 0x7fffffff);
                self.state[i] = self.state[(i + 397) % 624] ^ (y >> 1) ^ if y & 1 != 0 { 0x9908b0df } else { 0 };
            }
            self.index = 0;
        }
        let mut x = self.state[self.index];
        self.index += 1;
        x ^= x >> 11;
        x ^= (x << 7) & 0x9d2c5680;
        x ^= (x << 15) & 0xefc60000;
        x ^ (x >> 18)
    }
    pub fn real(&mut self, a: f64, b: f64) -> f64 {
        let base = 4294967296.;
        let u = (self.next() as f64 + self.next() as f64 * base) / (base * base);
        u.min(1f64.next_down()) * (b - a) + a
    }
    pub fn integer(&mut self, a: i32, b: i32) -> i32 {
        let width = b.wrapping_sub(a).wrapping_add(1) as u32;
        if width == 0 {
            return a.wrapping_add(self.next() as i32);
        }
        loop {
            let x = self.next() as u64 * width as u64;
            if x as u32 >= width.wrapping_neg() % width {
                return a.wrapping_add((x >> 32) as i32);
            }
        }
    }
}
