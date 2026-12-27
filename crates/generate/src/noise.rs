//! Random numbers that are the same on every device, so that a seed gives the same result.

/// `splitmix64`, by Sebastiano Vigna (public domain).
pub(crate) struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Noise {
        Noise(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// From 0 (not included) to 1.
    #[expect(clippy::cast_precision_loss)]
    pub fn uniform(&mut self) -> f64 {
        ((self.next() >> 11) as f64 + 1.0) / (1_u64 << 53) as f64
    }

    /// `count` numbers of the normal distribution (Box and Muller).
    #[expect(clippy::cast_possible_truncation)]
    pub fn normal(&mut self, count: usize) -> Vec<f32> {
        let mut numbers = Vec::with_capacity(count + 1);
        while numbers.len() < count {
            let radius = (-2.0 * self.uniform().ln()).sqrt();
            let angle = std::f64::consts::TAU * self.uniform();
            numbers.push((radius * angle.cos()) as f32);
            numbers.push((radius * angle.sin()) as f32);
        }
        numbers.truncate(count);
        numbers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_gives_the_same_normal_numbers_again() {
        let numbers = Noise::new(7).normal(20_001);
        assert_eq!(numbers, Noise::new(7).normal(20_001));
        assert_ne!(numbers, Noise::new(8).normal(20_001));
        let count = 20_001.0;
        let mean = numbers.iter().sum::<f32>() / count;
        let spread = numbers.iter().map(|n| (n - mean).powi(2)).sum::<f32>() / count;
        assert!(
            mean.abs() < 0.03 && (spread - 1.0).abs() < 0.05,
            "{mean} {spread}"
        );
    }
}
