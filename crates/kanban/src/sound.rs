//! Short sounds for events: built-in ones made in code, or files the user uploaded.
use crate::media::decoder;
use crate::prefs::SoundEvent;
use rodio::buffer::SamplesBuffer;
use rodio::{DeviceSinkBuilder, Player, nz};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const MAX_BYTES: u64 = 10 * 1024 * 1024;
/// Longer sounds are faded out and cut off here.
pub const MAX_PLAY: Duration = Duration::from_secs(10);
const FADE: Duration = Duration::from_millis(500);
pub const EXTENSIONS: [&str; 4] = ["wav", "mp3", "ogg", "flac"];
const RATE: u32 = 44_100;

/// Checks `src` and copies it into the data folder's `sounds/`; returns the copy's name.
pub fn import(src: &Path, data_dir: &Path) -> Result<String, String> {
    let name = src.file_name().unwrap_or_default().to_string_lossy();
    let bad = |e: String| format!("Couldn't read “{name}”: {e}");
    let ext = src.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if !EXTENSIONS.contains(&ext.as_str()) {
        return Err(format!("“{name}” isn't a WAV, MP3, OGG or FLAC file"));
    }
    let len = std::fs::metadata(src).map_err(|e| bad(e.to_string()))?.len();
    if len > MAX_BYTES {
        return Err(format!("That file is {} MB; sounds can be up to 10 MB", len.div_ceil(1024 * 1024)));
    }
    decoder(src).map_err(bad)?;
    let bytes = std::fs::read(src).map_err(|e| bad(e.to_string()))?;
    let file = format!("{}.{ext}", kanban_core::ids::new_id());
    kanban_core::storage::atomic_write(&data_dir.join("sounds").join(&file), &bytes).map_err(|e| format!("Couldn't save “{name}”: {e}"))?;
    Ok(file)
}

/// The path of an uploaded sound, if `name` is a plain file name.
pub fn file(data_dir: &Path, name: &str) -> Option<PathBuf> {
    (!name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', ':'])).then(|| data_dir.join("sounds").join(name))
}

/// Sine notes one after another, each rising quickly and fading to nothing.
fn builtin(e: SoundEvent) -> SamplesBuffer {
    let (notes, ms): (&[f32], u32) = match e {
        SoundEvent::Moved => (&[520.0], 90),
        SoundEvent::Done => (&[523.0, 659.0, 784.0], 110),
        SoundEvent::Claude => (&[880.0, 1175.0], 120),
        SoundEvent::Notification => (&[740.0, 587.0], 160),
    };
    let n = RATE * ms / 1000;
    let rise = (RATE / 200) as f32;
    let note = |hz: f32| {
        (0..n).map(move |i| {
            let i = i as f32;
            let loud = (i / rise).min(1.0) * (1.0 - i / n as f32);
            0.5 * loud * (std::f32::consts::TAU * hz * i / RATE as f32).sin()
        })
    };
    SamplesBuffer::new(nz!(1), nz!(44_100), notes.iter().copied().flat_map(note).collect::<Vec<f32>>())
}

/// How loud a sound still is after playing for `at`.
fn gain(at: Duration) -> f32 {
    (MAX_PLAY.saturating_sub(at).as_secs_f32() / FADE.as_secs_f32()).min(1.0)
}

/// `play` on a thread of its own: closing the app doesn't wait for it, and the sound device's
/// COM setup stays off the threads that show notifications.
pub async fn start(e: SoundEvent, custom: Option<PathBuf>, volume: u8) -> Result<Option<String>, String> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || tx.send(play(e, custom, volume)));
    rx.await.unwrap_or_else(|_| Err("the sound player crashed".into()))
}

/// Plays the uploaded sound, or the built-in one, and waits for it to end. A newer sound cuts it off.
/// `Ok(Some(why))`: the uploaded one failed, so the built-in one played. `Err`: no sound device.
pub fn play(e: SoundEvent, custom: Option<PathBuf>, volume: u8) -> Result<Option<String>, String> {
    static NEWEST: AtomicU64 = AtomicU64::new(0);
    let me = NEWEST.fetch_add(1, Ordering::Relaxed) + 1;
    let mut out = DeviceSinkBuilder::open_default_sink().map_err(|e| e.to_string())?;
    out.log_on_drop(false);
    let player = Player::connect_new(out.mixer());
    let volume = f32::from(volume.min(100)) / 100.0;
    player.set_volume(volume);
    let broken = match custom.map(|p| decoder(&p)) {
        Some(Ok(clip)) => {
            player.append(clip);
            None
        }
        Some(Err(why)) => {
            player.append(builtin(e));
            Some(why)
        }
        None => {
            player.append(builtin(e));
            None
        }
    };
    let start = Instant::now();
    while !player.empty() && start.elapsed() < MAX_PLAY {
        if NEWEST.load(Ordering::Relaxed) != me {
            return Ok(broken);
        }
        player.set_volume(volume * gain(start.elapsed()));
        std::thread::sleep(Duration::from_millis(20));
    }
    // The player is empty before the device has played the last of it.
    std::thread::sleep(Duration::from_millis(250));
    Ok(broken)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::wav;

    fn sounds(d: &Path) -> usize {
        std::fs::read_dir(d.join("sounds")).map_or(0, |e| e.count())
    }

    #[test]
    fn import_copies_under_a_new_name() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("Ding.WAV");
        std::fs::write(&src, wav(1)).unwrap();
        let name = import(&src, d.path()).unwrap();
        assert!(name.ends_with(".wav") && !name.contains("Ding"), "{name}");
        assert_eq!(std::fs::read(file(d.path(), &name).unwrap()).unwrap(), wav(1));
    }

    #[test]
    fn import_refuses_bad_files() {
        let d = tempfile::tempdir().unwrap();
        for (name, bytes, says) in [
            ("x.mp3", b"just text".to_vec(), "Couldn't read “x.mp3”"),
            ("x.txt", wav(1), "WAV, MP3, OGG or FLAC"),
            ("x.wav", vec![0; 11 * 1024 * 1024], "10 MB"),
        ] {
            let src = d.path().join(name);
            std::fs::write(&src, bytes).unwrap();
            let e = import(&src, d.path()).unwrap_err();
            assert!(e.contains(says), "{e}");
        }
        assert!(import(&d.path().join("gone.wav"), d.path()).is_err());
        assert_eq!(sounds(d.path()), 0);
    }

    #[test]
    fn names_outside_sounds_are_refused() {
        for bad in ["..\\x.wav", "a/b.wav", "C:x.wav", ".x", ""] {
            assert_eq!(file(Path::new("C:/d"), bad), None, "{bad}");
        }
    }

    #[test]
    fn long_sounds_fade_and_stop() {
        let g = |ms| gain(Duration::from_millis(ms));
        assert_eq!((g(0), g(9000), g(10_000), g(60_000)), (1.0, 1.0, 0.0, 0.0));
        assert!(g(9750) > 0.0 && g(9750) < 1.0);
    }

    #[test]
    fn builtin_sounds_are_short_and_different() {
        let all: Vec<Vec<f32>> = SoundEvent::ALL.map(|e| builtin(e).collect()).to_vec();
        for (i, s) in all.iter().enumerate() {
            let ms = s.len() * 1000 / RATE as usize;
            assert!((80..=600).contains(&ms), "{ms} ms");
            assert!(s.iter().all(|x| x.abs() <= 1.0) && s.iter().any(|x| x.abs() > 0.2));
            assert!(s[0].abs() < 0.01 && s[s.len() - 1].abs() < 0.01, "clicks");
            assert!(!all[..i].contains(s));
        }
    }

    #[test]
    #[ignore = "needs a sound device; run by hand"]
    fn closing_the_app_doesnt_wait_for_a_sound() {
        let d = tempfile::tempdir().unwrap();
        let long = d.path().join("long.wav");
        std::fs::write(&long, wav(5)).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.spawn(start(SoundEvent::Moved, Some(long), 0));
        std::thread::sleep(Duration::from_millis(300));
        let closing = Instant::now();
        drop(rt);
        assert!(closing.elapsed() < Duration::from_secs(1), "{:?}", closing.elapsed());
    }

    #[test]
    #[ignore = "needs a sound device; run by hand"]
    fn plays_builtin_and_falls_back() {
        for e in SoundEvent::ALL {
            assert_eq!(play(e, None, 10), Ok(None));
        }
        assert!(matches!(play(SoundEvent::Moved, Some("C:/gone.wav".into()), 10), Ok(Some(_))));
    }
}
