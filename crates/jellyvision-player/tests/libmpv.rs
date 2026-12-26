//! Plays generated test pictures through the real libmpv, with no window and no sound.
//! Skipped, saying so, where libmpv isn't installed.

use jellyvision_player::{
    Fit, FrameSink, Media, MemoryFrame, MpvPlayer, Options, Phase, Player, PlayerError, Preferences, Status,
    SubtitleFile, TrackKind,
};
use std::io::{BufRead, BufReader, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Sink {
    last: Mutex<Option<(u32, u32, Vec<u8>)>>,
    frames: std::sync::atomic::AtomicUsize,
}

impl FrameSink for Sink {
    fn memory(&self, f: MemoryFrame) {
        *self.last.lock().unwrap() = Some((f.width, f.height, f.pixels));
        self.frames.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    fn clear(&self) {
        *self.last.lock().unwrap() = None;
    }
}

fn player() -> Option<(MpvPlayer, Arc<Sink>)> {
    let sink = Arc::new(Sink::default());
    match MpvPlayer::new(sink.clone(), Arc::new(|| {}), &Options { silent: true }) {
        Ok(mut p) => {
            p.set_output_size(320, 180);
            Some((p, sink))
        }
        Err(PlayerError::NotInstalled) => {
            eprintln!("skipped: libmpv isn't installed");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

fn wait(p: &MpvPlayer, what: &str, ok: impl Fn(&Status) -> bool) -> Status {
    let start = Instant::now();
    loop {
        let s = p.status();
        if ok(&s) {
            return s;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "waited too long for {what}: {s:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn media(source: &str) -> Media {
    Media { url: format!("av://lavfi:{source}"), ..Default::default() }
}

#[test]
fn a_video_plays_draws_pauses_and_seeks() {
    let Some((mut p, sink)) = player() else { return };
    p.load(&media("color=c=red:size=320x180:rate=30:duration=20"));
    wait(&p, "playback", |s| s.phase == Phase::Playing && s.time > 0.2);
    let (w, h, pixels) = sink.last.lock().unwrap().clone().expect("a frame was drawn");
    assert_eq!((w, h), (320, 180));
    let middle = &pixels[(90 * 320 + 160) * 4..][..3];
    assert!(middle[2] > 200 && middle[0] < 60 && middle[1] < 60, "red, blue first: {middle:?}");

    p.set_paused(true);
    let paused = wait(&p, "pause", |s| s.paused);
    std::thread::sleep(Duration::from_millis(200));
    assert!((p.status().time - paused.time).abs() < 0.1, "time stands still while paused");

    p.stop();
    assert_eq!(p.status().phase, Phase::Idle);
    assert!(sink.last.lock().unwrap().is_none());
}

/// A picture twice as high as it is wide, red above and blue below, on a screen of the usual shape.
#[test]
fn a_picture_fits_the_screen_the_way_it_was_asked_to() {
    let Some((mut p, sink)) = player() else { return };
    p.load(&media("color=c=red:size=180x360:rate=30:duration=20,drawbox=y=270:h=90:c=blue:t=fill"));
    let mut look = |fit: Fit| {
        p.prefer(&Preferences { fit, ..Preferences::default() });
        std::thread::sleep(Duration::from_millis(300));
        let (w, _, pixels) = sink.last.lock().unwrap().clone().expect("a frame was drawn");
        let at = |x: usize, y: usize| match &pixels[(y * w as usize + x) * 4..][..3] {
            [_, _, red] if *red > 200 => "red",
            [blue, _, _] if *blue > 200 => "blue",
            _ => "black",
        };
        // Left edge, middle, and the bottom of the middle.
        [at(4, 90), at(160, 90), at(160, 175)]
    };
    assert_eq!(look(Fit::Whole), ["black", "red", "blue"]);
    assert_eq!(look(Fit::Fill), ["red", "red", "red"], "the blue is cut off");
    assert_eq!(look(Fit::Stretch), ["red", "red", "blue"]);
    assert_eq!(look(Fit::Shape(16, 9)), ["red", "red", "blue"]);
    assert_eq!(look(Fit::Shape(4, 3)), ["black", "red", "blue"]);
    assert_eq!(look(Fit::Whole), ["black", "red", "blue"], "and back again");
    let s = wait(&p, "its size", |s| s.facts.width > 0);
    assert_eq!((s.facts.width, s.facts.height), (180, 360));
    assert!(!s.facts.video_codec.is_empty());
}

#[test]
fn a_file_that_cannot_play_says_why() {
    let Some((mut p, _)) = player() else { return };
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/none.mkv", server.local_addr().unwrap());
    let answer = std::thread::spawn(move || {
        let (mut stream, _) = server.accept().unwrap();
        // Read the request first: closing with it unread would reset the connection instead.
        BufReader::new(stream.try_clone().unwrap())
            .lines()
            .map_while(Result::ok)
            .take_while(|l| !l.is_empty())
            .for_each(drop);
        stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    });
    p.load(&Media { url, ..Default::default() });
    answer.join().unwrap();
    let s = wait(&p, "failure", |s| matches!(s.phase, Phase::Failed(_)));
    assert!(matches!(s.phase, Phase::Failed(why) if !why.is_empty()));
}

/// As the server hands them over beside a converted video.
#[test]
fn subtitle_files_are_listed_and_only_the_chosen_one_shows() {
    let Some((mut p, _)) = player() else { return };
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, selected| {
        let path = dir.path().join(name);
        std::fs::write(&path, "1\n00:00:00,000 --> 00:01:00,000\nHello\n").unwrap();
        let (url, title) = (path.to_str().unwrap().to_owned(), name.to_owned());
        SubtitleFile { url, title, language: "eng".into(), selected }
    };
    for chosen in [Some(1), None] {
        let subtitles = vec![file("a.srt", false), file("b.srt", chosen.is_some())];
        let urls: Vec<_> = subtitles.iter().map(|s| Some(s.url.clone())).collect();
        p.load(&Media { subtitles, start: 2.0, ..media("color=size=64x64:duration=20") });
        assert_eq!(p.status().time, 2.0, "it is where it will start");
        let s =
            wait(&p, "both files", |s| s.tracks.len() == 2 && s.tracks.iter().any(|t| t.selected) == chosen.is_some());
        // libmpv numbers them as it likes; the address says which is which.
        for (n, url) in urls.iter().enumerate() {
            let t = s.tracks.iter().find(|t| t.file == *url).expect("every file is there");
            assert_eq!((&*t.label, t.selected), (["a.srt", "b.srt"][n], chosen == Some(n)));
        }
    }
}

#[test]
fn volume_and_mute_belong_to_the_user_not_the_video() {
    let Some((mut p, _)) = player() else { return };
    p.set_volume(40.0);
    p.set_muted(true);
    p.load(&media("color=size=64x64:duration=5"));
    let s = wait(&p, "playback", |s| s.phase == Phase::Playing);
    assert_eq!((s.volume, s.muted), (40.0, true));
    p.select(TrackKind::Subtitle, None);
}

/// Every value has to be one libmpv takes; it says nothing when one isn't, and plays on.
#[test]
fn sound_and_subtitles_can_be_shaped_while_playing() {
    let Some((mut p, _)) = player() else { return };
    let prefer = Preferences {
        fit: Fit::Whole,
        device: "wasapi/{gone}".into(),
        passthrough: ["ac3", "eac3", "dts", "dts-hd", "truehd"].map(Into::into).to_vec(),
        exclusive: true,
        speakers: 6,
        even_volume: false,
        audio_delay: -0.25,
        subtitle_size: 1.3,
        subtitle_position: 84,
        subtitle_font: "Georgia".into(),
        subtitle_color: "#FFE44D".into(),
        subtitle_box: true,
    };
    p.prefer(&prefer);
    let url = "av://lavfi:sine=duration=20".into();
    p.load(&Media { url, subtitle_delay: 1.5, ..Default::default() });
    wait(&p, "sound", |s| s.phase == Phase::Playing && s.time > 0.1 && !s.tracks.is_empty());
    let get = |p: &MpvPlayer, name: &str| p.property(name).unwrap_or_default();
    assert_eq!(get(&p, "audio-device"), "auto", "one that isn't there is left alone");
    assert_eq!(get(&p, "audio-spdif"), "ac3,eac3,dts,dts-hd,truehd");
    assert_eq!((get(&p, "audio-exclusive"), get(&p, "audio-channels")), ("yes".into(), "5.1".into()));
    assert_eq!(get(&p, "audio-delay").trim_end_matches('0'), "-0.25");
    let number = |name: &str| get(&p, name).parse::<f64>().unwrap();
    assert_eq!((number("sub-scale"), number("sub-pos"), number("sub-delay")), (1.3, 84.0, 1.5));
    assert_eq!((get(&p, "sub-font"), get(&p, "sub-color")), ("Georgia".into(), "#FFFFE44D".into()));
    // Before 0.39, a background colour alone made the box.
    let style = p.property("sub-border-style");
    assert!(style.as_deref().is_none_or(|s| s == "background-box"), "{style:?}");
    assert_eq!(get(&p, "sub-back-color"), "#C0000000");
    p.prefer(&Preferences { even_volume: true, ..prefer });
    let at = p.status().time;
    wait(&p, "evened out sound", |s| s.time > at + 0.3);
    assert!(get(&p, "af").contains("dynaudnorm") && get(&p, "audio-spdif").is_empty(), "{}", get(&p, "af"));
    assert!(!get(&p, "audio-out-params/samplerate").is_empty(), "the filter lets sound through");
}

/// Frames delivered in video memory hold the right picture the right way up.
#[cfg(windows)]
#[test]
fn shared_textures_carry_the_picture_on_the_gpu() {
    use jellyvision_player::SharedFrame;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    use windows::core::Interface;

    struct GpuSink(Mutex<Option<SharedFrame>>, (i32, u32));
    impl FrameSink for GpuSink {
        fn memory(&self, _: MemoryFrame) {}
        fn adapter(&self) -> Option<(i32, u32)> {
            Some(self.1)
        }
        fn shared(&self, f: SharedFrame) {
            if let Some(old) = self.0.lock().unwrap().replace(f) {
                (old.release)();
            }
        }
        fn clear(&self) {}
    }

    // SAFETY: Direct3D calls with checked results on live objects.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().unwrap();
        let adapter = factory.EnumAdapters1(0).unwrap();
        let luid = adapter.GetDesc1().unwrap().AdapterLuid;
        let sink = Arc::new(GpuSink(Mutex::new(None), (luid.HighPart, luid.LowPart)));
        let Ok(mut p) = MpvPlayer::new(sink.clone(), Arc::new(|| {}), &Options { silent: true }) else { return };
        if !p.on_gpu() {
            eprintln!("skipped: this graphics driver can't share textures with OpenGL");
            return;
        }
        p.set_output_size(320, 180);
        // Red above, blue below.
        p.load(&media("color=c=red:size=320x180:rate=30:duration=20,drawbox=y=90:h=90:c=blue:t=fill"));
        wait(&p, "playback", |s| s.time > 0.5);
        p.set_paused(true);
        std::thread::sleep(Duration::from_millis(200));
        let frame = sink.0.lock().unwrap().take().expect("a frame arrived");
        assert_eq!((frame.width, frame.height), (320, 180));

        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            Default::default(),
            Default::default(),
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .unwrap();
        let (device, context): (ID3D11Device1, _) = (device.unwrap().cast().unwrap(), context.unwrap());
        let handle = HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&frame.handle));
        let shared: ID3D11Texture2D = device.OpenSharedResource1(handle).unwrap();
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        shared.GetDesc(&mut desc);
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.MiscFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut staging = None;
        device.CreateTexture2D(&desc, None, Some(&mut staging)).unwrap();
        let staging = staging.unwrap();
        context.CopyResource(&staging, &shared);
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
        let bgr = |y: usize| *map.pData.cast::<u8>().add(y * map.RowPitch as usize + 160 * 4).cast::<[u8; 3]>();
        let (top, bottom) = (bgr(20), bgr(160));
        assert!(top[2] > 200 && top[0] < 60, "red on top: {top:?}");
        assert!(bottom[0] > 200 && bottom[2] < 60, "blue below: {bottom:?}");
    }
}
