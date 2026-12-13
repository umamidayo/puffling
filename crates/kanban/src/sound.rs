//! Short sounds for events: built-in ones, or files the user uploaded.
use crate::media::decoder;
use crate::prefs::SoundEvent;
use rodio::{Decoder, DeviceSinkBuilder, Player, Source};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const MAX_BYTES: u64 = 10 * 1024 * 1024;
/// Longer sounds are faded out and cut off here.
pub const MAX_PLAY: Duration = Duration::from_secs(10);
const FADE: Duration = Duration::from_millis(500);
pub const EXTENSIONS: [&str; 4] = ["wav", "mp3", "ogg", "flac"];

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

/// The built-in sounds. Those heard often have a few takes, which take turns.
fn takes(e: SoundEvent) -> &'static [&'static [u8]] {
    macro_rules! ogg {
        ($($name:literal),*) => { &[$(include_bytes!(concat!("../assets/sounds/", $name, ".ogg"))),*] };
    }
    match e {
        SoundEvent::Moved => ogg!("moved-1", "moved-2", "moved-3"),
        SoundEvent::Done => ogg!("done"),
        SoundEvent::Claude => ogg!("ai-1", "ai-2", "ai-3"),
        SoundEvent::Notification => ogg!("notification"),
    }
}

/// The `nth` sound played. Takes also differ a little in speed, as real cards do.
fn builtin(e: SoundEvent, nth: u64) -> impl Source + Send + 'static {
    let takes = takes(e);
    let speed = if takes.len() > 1 { [1.0, 0.97, 1.03, 0.985][nth as usize % 4] } else { 1.0 };
    Decoder::try_from(Cursor::new(takes[nth as usize % takes.len()])).expect("checked by a test").speed(speed)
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

/// Plays the uploaded sound, or the built-in one, and waits for it to end. A newer sound fades it out.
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
            player.append(builtin(e, me));
            Some(why)
        }
        None => {
            player.append(builtin(e, me));
            None
        }
    };
    let start = Instant::now();
    while !player.empty() && start.elapsed() < MAX_PLAY {
        if NEWEST.load(Ordering::Relaxed) != me {
            let loud = player.volume();
            for left in (0..8).rev() {
                player.set_volume(loud * left as f32 / 8.0);
                std::thread::sleep(Duration::from_millis(10));
            }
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
    fn builtin_sounds_start_at_once_and_fade_out() {
        for e in SoundEvent::ALL {
            for nth in 0..takes(e).len() as u64 {
                let clip = builtin(e, nth);
                let (rate, n) = (clip.sample_rate().get() as usize, clip.channels().get() as usize);
                let s: Vec<f32> = clip.step_by(n).collect();
                let loudest = s.iter().fold(0.0, |a: f32, x| a.max(x.abs()));
                assert!((0.05..=1.0).contains(&loudest), "{e:?} {nth}: {loudest}");
                let begins = s.iter().position(|x| x.abs() > loudest * 0.1).unwrap() * 1000 / rate;
                assert!(begins < 40 && s.len() < 3 * rate, "{e:?} {nth}: begins after {begins} ms, {} samples", s.len());
                assert!(s[0].abs() < 0.02 && s[s.len() - 1].abs() < 0.02, "{e:?} {nth} clicks");
            }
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
            let t = Instant::now();
            drop(DeviceSinkBuilder::open_default_sink().unwrap());
            println!("{e:?}: the device opens in {:?}", t.elapsed());
            assert_eq!(play(e, None, 10), Ok(None));
        }
        assert!(matches!(play(SoundEvent::Moved, Some("C:/gone.wav".into()), 10), Ok(Some(_))));
    }
}
