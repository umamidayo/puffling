//! The audio player in pages: one clip at a time.
use crate::media::decoder;
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The one clip that's playing or paused.
pub struct Playing {
    pub path: PathBuf,
    player: Player,
    /// Sound stops when this is dropped.
    _out: MixerDeviceSink,
    start: Duration,
}

impl Playing {
    pub fn start(path: &Path, at: Duration, paused: bool) -> Result<Playing, String> {
        let mut clip = decoder(path)?;
        // `Player::try_seek` can hang for good on an MP3 that states the wrong length, so jump before playing.
        if at > Duration::ZERO {
            clip.try_seek(at).map_err(|e| e.to_string())?;
        }
        let mut out = DeviceSinkBuilder::open_default_sink().map_err(|e| e.to_string())?;
        out.log_on_drop(false);
        let player = Player::connect_new(out.mixer());
        if paused {
            player.pause();
        }
        player.append(clip);
        Ok(Playing { path: path.into(), player, _out: out, start: at })
    }

    pub fn position(&self) -> Duration {
        self.start + self.player.get_pos()
    }

    pub fn paused(&self) -> bool {
        self.player.is_paused()
    }

    pub fn toggle(&self) {
        if self.paused() { self.player.play() } else { self.player.pause() }
    }

    pub fn ended(&self) -> bool {
        self.player.empty()
    }
}

/// `at` seconds, kept clear of the clip's end: past it, a clip sits silent and never ends.
pub fn seek_target(at: f32, total: Option<Duration>) -> Duration {
    let at = Duration::try_from_secs_f32(at).unwrap_or_default();
    total.map_or(at, |t| at.min(t.saturating_sub(Duration::from_millis(100))))
}

/// `1:05`, or `1:02:05` from an hour up.
pub fn clock(d: Duration) -> String {
    let s = d.as_secs();
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review Focus 3.
    #[test]
    fn seeking_stays_clear_of_the_end() {
        let total = Some(Duration::from_secs(10));
        assert_eq!(seek_target(10.0, total), Duration::from_millis(9900));
        assert_eq!(seek_target(99.0, total), Duration::from_millis(9900));
        assert_eq!(seek_target(-1.0, total), Duration::ZERO);
        assert_eq!(seek_target(f32::NAN, total), Duration::ZERO);
        assert_eq!(seek_target(5.0, Some(Duration::from_millis(50))), Duration::ZERO);
    }

    #[test]
    fn unplayable_clip_is_an_error_not_a_crash() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.mp3");
        std::fs::write(&p, b"nope").unwrap();
        assert!(Playing::start(&p, Duration::ZERO, false).is_err());
    }

    #[test]
    #[ignore = "needs a sound device; run by hand"]
    fn plays_seeks_and_ends() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.wav");
        std::fs::write(&p, crate::media::wav(2)).unwrap();
        let clip = Playing::start(&p, Duration::from_millis(1900), false).unwrap();
        assert!(!clip.ended());
        std::thread::sleep(Duration::from_secs(1));
        assert!(clip.ended());
        let clip = Playing::start(&p, Duration::from_secs(1), true).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(clip.paused() && clip.position() == Duration::from_secs(1));
        clip.toggle();
        std::thread::sleep(Duration::from_millis(400));
        assert!(clip.position() > Duration::from_secs(1) && !clip.ended());
    }

    #[test]
    fn clock_reads_like_a_player() {
        let at = |s| clock(Duration::from_secs(s));
        assert_eq!([at(0), at(65), at(3725)], ["0:00", "1:05", "1:02:05"]);
    }
}
