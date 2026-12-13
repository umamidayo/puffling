//! The audio player in pages.
use std::time::Duration;

/// `1:05`, or `1:02:05` from an hour up.
pub fn clock(d: Duration) -> String {
    let s = d.as_secs();
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_reads_like_a_player() {
        let at = |s| clock(Duration::from_secs(s));
        assert_eq!([at(0), at(65), at(3725)], ["0:00", "1:05", "1:02:05"]);
    }
}
