//! The video player in pages: Windows' own media engine, so every format Windows plays works and the app
//! carries none of it. The engine runs on a thread of its own and leaves its newest picture in `Now`.
use iced::widget::image::Handle;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmap, IWICImagingFactory, WICBitmapCacheOnLoad};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::core::{BSTR, implement};

/// iced shows pictures under 2 MB at once; a larger one would leave a gap while it's sent to the graphics card.
/// shortcut: so a video is shown at 960×540 at most; draw it with a texture of its own if that looks soft.
const MAX_PIXELS: f32 = 960.0 * 540.0;
/// A file that shows nothing by then can't be played here.
const PATIENCE: Duration = Duration::from_secs(8);

/// What the player has to show.
#[derive(Debug, Clone, Default)]
pub struct Now {
    pub frame: Option<Handle>,
    pub length: Option<Duration>,
    pub at: Duration,
    pub paused: bool,
    pub ended: bool,
    pub error: Option<String>,
}

enum Do {
    Play(bool),
    Seek(Duration),
}

/// The one video that's playing or paused.
pub struct Video {
    pub path: PathBuf,
    now: Arc<Mutex<Now>>,
    /// Playing stops when this is dropped.
    tell: Sender<Do>,
    thread: std::thread::JoinHandle<()>,
}

fn lock(now: &Mutex<Now>) -> MutexGuard<'_, Now> {
    now.lock().unwrap_or_else(|e| e.into_inner())
}

impl Video {
    pub fn start(path: &Path, at: Duration, paused: bool) -> Video {
        let now = Arc::new(Mutex::new(Now { at, paused, ..Now::default() }));
        let (tell, told) = channel();
        let (file, shared) = (path.to_path_buf(), now.clone());
        let thread = std::thread::spawn(move || {
            if let Err(e) = run(&file, at, paused, &shared, &told) {
                lock(&shared).error = Some(e);
            }
        });
        Video { path: path.into(), now, tell, thread }
    }

    pub fn now(&self) -> Now {
        lock(&self.now).clone()
    }

    /// Stops, and waits until the file is let go.
    pub fn stop(self) {
        drop(self.tell);
        let _ = self.thread.join();
    }

    /// Pauses, or plays on (from the start, once it has ended).
    pub fn toggle(&self) {
        let mut now = lock(&self.now);
        now.paused = !now.paused && !now.ended;
        let _ = self.tell.send(Do::Play(!now.paused));
        now.ended = false;
    }

    pub fn seek(&self, at: Duration) {
        let mut now = lock(&self.now);
        (now.at, now.ended) = (at, false);
        let _ = self.tell.send(Do::Seek(at));
    }
}

/// The first picture of a video, and how long it is.
pub fn poster(path: &Path) -> Result<(Handle, Option<Duration>), String> {
    let video = Video::start(path, Duration::ZERO, true);
    let start = Instant::now();
    loop {
        let now = video.now();
        match (now.frame, now.error) {
            (Some(f), _) => return Ok((f, now.length)),
            (_, Some(e)) => return Err(e),
            _ if start.elapsed() > PATIENCE => return Err("Windows can't show it".into()),
            _ => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

/// The size a video is shown at: its own, or the largest that still shows at once.
fn fitted(w: u32, h: u32) -> (u32, u32) {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let by = (MAX_PIXELS / (w * h)).sqrt().min(1.0);
    ((w * by).max(1.0) as u32, (h * by).max(1.0) as u32)
}

#[implement(IMFMediaEngineNotify)]
struct Events(Sender<(u32, usize)>);

impl IMFMediaEngineNotify_Impl for Events_Impl {
    fn EventNotify(&self, event: u32, param1: usize, _: u32) -> windows::core::Result<()> {
        let _ = self.0.send((event, param1));
        Ok(())
    }
}

/// Windows' media parts, given back when done.
struct Parts;

impl Parts {
    fn start() -> windows::core::Result<Parts> {
        // SAFETY: both are undone on this same thread, by `Drop`.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                CoUninitialize();
                return Err(e);
            }
        }
        Ok(Parts)
    }
}

impl Drop for Parts {
    fn drop(&mut self) {
        // SAFETY: undoes `start`.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

struct Engine(IMFMediaEngine);

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: the last call made to the engine.
        let _ = unsafe { self.0.Shutdown() };
    }
}

fn run(path: &Path, at: Duration, paused: bool, now: &Mutex<Now>, told: &Receiver<Do>) -> Result<(), String> {
    let say = |e: windows::core::Error| format!("Windows can't play it ({})", e.message().trim().trim_end_matches('.'));
    // Dropped last, after everything made with it.
    let _parts = Parts::start().map_err(say)?;
    let (send, events) = channel();
    let (engine, wic) = open(path, send).map_err(say)?;
    let mut canvas: Option<(IWICBitmap, u32, u32)> = None;
    let (mut shown, start) = (i64::MIN, Instant::now());
    let mut play = !paused;
    loop {
        // SAFETY: plain calls on objects this thread made; `rect` outlives the call that reads it.
        unsafe {
            while let Ok((event, param)) = events.try_recv() {
                match MF_MEDIA_ENGINE_EVENT(event as i32) {
                    MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA => {
                        let length = Duration::try_from_secs_f64(engine.0.GetDuration()).ok();
                        lock(now).length = length;
                        if !engine.0.HasVideo().as_bool() {
                            return Err("Windows can't show its picture".into());
                        }
                        let (mut w, mut h) = (0, 0);
                        engine.0.GetNativeVideoSize(Some(&mut w), Some(&mut h)).map_err(say)?;
                        let (w, h) = fitted(w, h);
                        canvas = Some((wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad).map_err(say)?, w, h));
                        if at > Duration::ZERO {
                            engine.0.SetCurrentTime(at.as_secs_f64()).map_err(say)?;
                        }
                        if play {
                            engine.0.Play().map_err(say)?;
                        }
                    }
                    MF_MEDIA_ENGINE_EVENT_ERROR => {
                        return Err(match MF_MEDIA_ENGINE_ERR(param as i32) {
                            MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED => "Windows can't play this kind".into(),
                            _ => "it's damaged".into(),
                        });
                    }
                    MF_MEDIA_ENGINE_EVENT_ENDED => {
                        play = false;
                        let mut n = lock(now);
                        (n.ended, n.paused) = (true, true);
                    }
                    _ => {}
                }
            }
            if let Some((bitmap, w, h)) = &canvas
                && let Ok(t) = engine.0.OnVideoStreamTick()
                && t != shown
                && t >= 0
            {
                let rect = windows::Win32::Foundation::RECT { left: 0, top: 0, right: *w as i32, bottom: *h as i32 };
                if engine.0.TransferVideoFrame(bitmap, None, &rect, None).is_ok() {
                    shown = t;
                    let mut pixels = vec![0u8; (w * h * 4) as usize];
                    bitmap.CopyPixels(std::ptr::null(), w * 4, &mut pixels).map_err(say)?;
                    for p in pixels.as_chunks_mut::<4>().0 {
                        p.swap(0, 2);
                        p[3] = 255;
                    }
                    lock(now).frame = Some(Handle::from_rgba(*w, *h, pixels));
                }
            }
            if canvas.is_some() && !engine.0.IsSeeking().as_bool() {
                let at = Duration::try_from_secs_f64(engine.0.GetCurrentTime()).unwrap_or_default();
                lock(now).at = at;
            }
            if shown == i64::MIN && start.elapsed() > PATIENCE {
                return Err("Windows can't show it".into());
            }
            match told.recv_timeout(Duration::from_millis(if play { 5 } else { 15 })) {
                Ok(Do::Play(on)) => {
                    play = on;
                    // Before the file is open, `play` is enough.
                    if canvas.is_some() {
                        if on { engine.0.Play() } else { engine.0.Pause() }.map_err(say)?;
                    }
                }
                Ok(Do::Seek(at)) => engine.0.SetCurrentTime(at.as_secs_f64()).map_err(say)?,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
    }
}

fn open(path: &Path, events: Sender<(u32, usize)>) -> windows::core::Result<(Engine, IWICImagingFactory)> {
    // SAFETY: plain COM calls; everything passed in outlives them.
    unsafe {
        let factory: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
        let wic = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let mut made = None;
        MFCreateAttributes(&mut made, 2)?;
        let wants = made.ok_or_else(windows::core::Error::empty)?;
        let notify: IMFMediaEngineNotify = Events(events).into();
        wants.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
        wants.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
        let engine = Engine(factory.CreateInstance(0, &wants)?);
        engine.0.SetPreload(MF_MEDIA_ENGINE_PRELOAD_AUTOMATIC)?;
        engine.0.SetSource(&BSTR::from(path.to_string_lossy().as_ref()))?;
        Ok((engine, wic))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_is_shown_small_enough_to_show_at_once() {
        assert_eq!(fitted(640, 360), (640, 360));
        for (w, h) in [(1920, 1080), (1080, 1920), (3840, 1600), (100_000, 2)] {
            let (a, b) = fitted(w, h);
            assert!(a * b * 4 < 2 * 1024 * 1024, "{a}×{b}");
        }
        assert_eq!(fitted(0, 0), (1, 1));
    }

    #[test]
    fn a_damaged_video_says_so() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.mp4");
        std::fs::write(&p, b"not a video").unwrap();
        assert!(poster(&p).is_err());
        assert!(poster(&d.path().join("gone.mp4")).is_err());
    }

    /// `VIDEO_DIR` holds the videos to try.
    #[test]
    #[ignore = "needs videos and a sound device; run by hand"]
    fn plays_pauses_seeks_and_ends() {
        let dir = std::env::var("VIDEO_DIR").unwrap();
        for f in std::fs::read_dir(dir).unwrap().flatten() {
            let t = Instant::now();
            match poster(&f.path()) {
                Ok((Handle::Rgba { width, height, .. }, length)) => println!("{:?}: {width}×{height}, {length:?}, first picture after {:?}", f.file_name(), t.elapsed()),
                other => {
                    println!("{:?}: {other:?}", f.file_name());
                    continue;
                }
            }
            let v = Video::start(&f.path(), Duration::ZERO, false);
            let (mut frames, mut last) = (0, None);
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(1500) {
                let id = v.now().frame.map(|f| f.id());
                frames += usize::from(id != last);
                last = id;
                std::thread::sleep(Duration::from_millis(4));
            }
            println!("  {frames} pictures in 1.5 s, at {:?}", v.now().at);
            v.toggle();
            std::thread::sleep(Duration::from_millis(300));
            let a = v.now().at;
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!(a, v.now().at, "paused");
            let last = v.now().frame.map(|f| f.id());
            v.seek(Duration::from_millis(500));
            std::thread::sleep(Duration::from_millis(700));
            assert_ne!(last, v.now().frame.map(|f| f.id()), "a paused video shows where it was dragged to");
            println!("  dragged to {:?}", v.now().at);
            v.toggle();
            std::thread::sleep(Duration::from_secs(5));
            assert!(v.now().ended, "{:?}", v.now().at);
            v.toggle();
            std::thread::sleep(Duration::from_millis(600));
            let n = v.now();
            assert!(!n.ended && !n.paused && n.at < Duration::from_secs(2), "plays again from the start: {:?}", n.at);
        }
    }
}
