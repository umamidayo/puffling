//! Several people changing one board: what happens to a change that arrives after others.
pub mod change;
pub mod fit;
pub mod list;
pub mod mirror;
pub mod referee;
pub mod space;
pub mod text;
pub mod wire;
#[cfg(test)]
mod together;

/// A repeatable source of chance for tests.
#[cfg(test)]
pub(crate) struct Dice(pub u64);

#[cfg(test)]
impl Dice {
    /// 0 to `n` - 1.
    pub fn roll(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n.max(1) as u64) as usize
    }
}
