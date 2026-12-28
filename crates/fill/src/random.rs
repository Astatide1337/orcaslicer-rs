//! libstdc++ mt19937_64 and uniform integer distribution.
pub(crate) struct Random {
    state: [u64; 312],
    i: usize,
}
impl Random {
    pub(crate) fn new(seed: u64) -> Self {
        let mut state = [0u64; 312];
        state[0] = seed;
        for i in 1..312 {
            let a = state[i - 1];
            state[i] = 6364136223846793005u64.wrapping_mul(a ^ (a >> 62)).wrapping_add(i as u64)
        }
        Self { state, i: 0 }
    }
    pub(crate) fn draw(&mut self) -> u64 {
        let i = self.i;
        let j = (i + 1) % 312;
        let bits = (self.state[i] & !0x7fffffff) | (self.state[j] & 0x7fffffff);
        let mut x = self.state[(i + 156) % 312] ^ (bits >> 1) ^ if bits & 1 == 1 { 0xb5026f5aa96619e9 } else { 0 };
        self.state[i] = x;
        self.i = j;
        x ^= (x >> 29) & 0x5555555555555555;
        x ^= (x << 17) & 0x71d67fffeda60000;
        x ^= (x << 37) & 0xfff7eee000000000;
        x ^ (x >> 43)
    }
    pub(crate) fn index(&mut self, n: usize) -> usize {
        let n = n as u64;
        loop {
            let product = self.draw() as u128 * n as u128;
            if product as u64 >= n.wrapping_neg() % n {
                return (product >> 64) as usize;
            }
        }
    }
}
