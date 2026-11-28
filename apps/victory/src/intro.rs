//! The BeVI Build intro: the logo, put together on the beats of its own sound,
//! in a window of its own while the title starts behind it. The letters of
//! "BeVI" come in one by one on the sound's strongest attacks, "BUILD" after
//! them, then the whole logo breathes with the sound's loudness and fades out
//! as it ends. A click or a key ends it early; `VICTORY_INTRO=0` leaves it out.
//!
//! Both files are ours (docs/asset-policy.md): the PNG is decoded by WIC, the
//! MP3 by Media Foundation and played by waveOut, whose position drives the
//! picture, so the two cannot drift apart.

use std::sync::atomic::AtomicBool;

static LOGO: &[u8] = include_bytes!("../assets/bevi-logo.png");
static SOUND: &[u8] = include_bytes!("../assets/bevi-intro.mp3");

/// Set by a click or a key in the intro's window.
static SKIPPED: AtomicBool = AtomicBool::new(false);

/// Starts the intro on a thread of its own; the caller goes on at once.
pub fn start() {
    if std::env::var("VICTORY_INTRO").as_deref() == Ok("0") {
        return;
    }
    let _ = std::thread::Builder::new().name("intro".into()).spawn(|| {
        if let Err(e) = show() {
            eprintln!("intro: {e}");
        }
    });
}

/// A picture of premultiplied colours, 0 to 1.
struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
}

impl Picture {
    fn sample(&self, x: f32, y: f32) -> [f32; 4] {
        let (x, y) = (x - 0.5, y - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let at = |x: f32, y: f32| -> [f32; 4] {
            if x < 0.0 || y < 0.0 || x >= self.width as f32 || y >= self.height as f32 {
                return [0.0; 4];
            }
            self.pixels[y as usize * self.width + x as usize]
        };
        let (a, b, c, d) = (at(x0, y0), at(x0 + 1.0, y0), at(x0, y0 + 1.0), at(x0 + 1.0, y0 + 1.0));
        std::array::from_fn(|i| {
            (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy
        })
    }

    fn over(&mut self, x: usize, y: usize, src: [f32; 4]) {
        let dst = &mut self.pixels[y * self.width + x];
        let keep = 1.0 - src[3];
        for i in 0..4 {
            dst[i] = src[i] + dst[i] * keep;
        }
    }
}

/// A part of the logo that comes in on its own: a letter, or "BUILD".
struct Part {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
    /// Its mean colour, for the ring that comes with it.
    colour: [f32; 3],
}

/// The rows and columns of `logo` with something in them, cut where nothing is.
fn parts(logo: &Picture) -> Vec<Part> {
    let solid = |x: usize, y: usize| logo.pixels[y * logo.width + x][3] > 0.06;
    let runs = |filled: &dyn Fn(usize) -> bool, len: usize, gap: usize| -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        let mut start = None;
        for i in 0..=len {
            let on = i < len && filled(i);
            match (on, start) {
                (true, None) => start = Some(i),
                (false, Some(s)) => {
                    match out.last_mut() {
                        Some(last) if s - last.1 < gap => last.1 = i,
                        _ => out.push((s, i)),
                    }
                    start = None;
                }
                _ => {}
            }
        }
        out
    };
    let rows = runs(&|y| (0..logo.width).any(|x| solid(x, y)), logo.height, 6);
    let mut out = Vec::new();
    for (n, &(top, bottom)) in rows.iter().enumerate() {
        // The last line ("BUILD") comes in whole; the others letter by letter.
        let columns = if n + 1 == rows.len() && rows.len() > 1 {
            runs(&|x| (top..bottom).any(|y| solid(x, y)), logo.width, usize::MAX)
        } else {
            let mut c = runs(&|x| (top..bottom).any(|y| solid(x, y)), logo.width, 1);
            // Specks beside a letter go with it.
            let mut i = 0;
            while i < c.len() {
                if c[i].1 - c[i].0 < 12 && c.len() > 1 {
                    let j = if i == 0 { 1 } else { i - 1 };
                    c[j] = (c[j].0.min(c[i].0), c[j].1.max(c[i].1));
                    c.remove(i);
                } else {
                    i += 1;
                }
            }
            c
        };
        for (left, right) in columns {
            let (mut sum, mut weight) = ([0.0f32; 3], 0.0f32);
            for y in top..bottom {
                for x in left..right {
                    let p = logo.pixels[y * logo.width + x];
                    for i in 0..3 {
                        sum[i] += p[i];
                    }
                    weight += p[3];
                }
            }
            let colour = sum.map(|s| s / weight.max(1e-3));
            out.push(Part { left, top, right, bottom, colour });
        }
    }
    out
}

/// Loudness every 10 ms, 0 to 1, and the times of the `count` strongest
/// attacks in the first part of the sound (in order, at least 150 ms apart).
fn beats(samples: &[i16], channels: usize, rate: u32, count: usize) -> (Vec<f32>, Vec<f32>) {
    let step = (rate as usize / 100).max(1) * channels;
    let mut loud: Vec<f32> = samples
        .chunks(step)
        .map(|c| (c.iter().map(|&s| (s as f32 / 32768.0).powi(2)).sum::<f32>() / c.len() as f32).sqrt())
        .collect();
    let most = loud.iter().copied().fold(1e-6f32, f32::max);
    loud.iter_mut().for_each(|l| *l /= most);
    let len = loud.len();
    let mut rises: Vec<(f32, usize)> = (1..len * 7 / 10)
        .map(|i| {
            let before = loud[i.saturating_sub(8)..i].iter().sum::<f32>() / i.min(8) as f32;
            ((loud[i] - before).max(0.0), i)
        })
        .collect();
    rises.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut picked: Vec<usize> = Vec::new();
    for (strength, i) in rises {
        if picked.len() == count || strength < 0.05 {
            break;
        }
        if picked.iter().all(|&p| p.abs_diff(i) >= 15) {
            picked.push(i);
        }
    }
    picked.sort_unstable();
    let mut times: Vec<f32> = picked.iter().map(|&i| i as f32 / 100.0).collect();
    // Too few attacks: the rest spread evenly after the last one.
    let total = len as f32 / 100.0;
    let end = total * 0.6;
    while times.len() < count {
        let from = times.last().copied().unwrap_or(0.1);
        let left = (count - times.len()) as f32;
        times.push(from + (end - from).max(0.3) / left);
    }
    (loud, times)
}

fn ease_out_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    1.0 + t * t * (2.7 * t + 1.7)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The panel behind the logo: a light card with round corners and a shadow.
fn panel(width: usize, height: usize, margin: f32) -> Picture {
    let radius = margin * 0.9;
    let (w, h) = (width as f32, height as f32);
    let (half_w, half_h) = ((w - 2.0 * margin) / 2.0, (h - 2.0 * margin) / 2.0);
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let (px, py) = (x as f32 + 0.5 - w / 2.0, y as f32 + 0.5 - h / 2.0);
            let (qx, qy) = (px.abs() - half_w + radius, py.abs() - half_h + radius);
            let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            let distance = outside + qx.max(qy).min(0.0) - radius;
            let card = (0.5 - distance).clamp(0.0, 1.0);
            let shade = 0.30 * (1.0 - ((distance + 4.0 - py * 0.1) / margin).clamp(0.0, 1.0)).powi(2);
            let down = (py / h + 0.5).clamp(0.0, 1.0);
            let light = [1.0 - 0.06 * down, 1.0 - 0.10 * down, 1.0 - 0.02 * down];
            let alpha = card + shade * (1.0 - card);
            pixels.push([light[2] * card, light[1] * card, light[0] * card, alpha]);
        }
    }
    Picture { width, height, pixels }
}

#[cfg(windows)]
fn show() -> windows::core::Result<()> {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    // SAFETY: this thread's own COM apartment.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let logo = decode::png(LOGO)?;
    let parts = parts(&logo);
    if parts.is_empty() {
        return Ok(());
    }
    let sound = decode::mp3(SOUND).ok();
    let (loud, times) = match &sound {
        Some((rate, channels, samples)) => beats(samples, *channels as usize, *rate, parts.len()),
        None => (vec![0.0; 450], (0..parts.len()).map(|i| 0.4 + i as f32 * 0.45).collect()),
    };
    let total = loud.len() as f32 / 100.0;
    // Diagnostics: the frames as pictures, every quarter second, no window.
    if let Ok(folder) = std::env::var("VICTORY_INTRO_FRAMES") {
        println!("intro: {} parts, {total:.2} s, in at {times:.2?}", parts.len());
        let (width, height) = (760, 440);
        let card = panel(width, height, 34.0);
        let mut picture = Picture { width, height, pixels: vec![[0.0; 4]; width * height] };
        for n in 0..(total * 4.0) as usize + 1 {
            let t = n as f32 / 4.0;
            let alpha = frame(&mut picture, &card, &logo, &parts, &loud, &times, total, t);
            let _ = std::fs::write(format!("{folder}/intro-{n:03}.bmp"), bmp(&picture, alpha));
        }
        return Ok(());
    }
    window::run(&logo, &parts, &loud, &times, total, sound.as_ref())
}

/// Plays the intro and returns when it ends (`victory intro`).
pub fn play() {
    if let Err(e) = show() {
        eprintln!("intro: {e}");
    }
}

/// `picture` faded by `alpha`, over black, as a BMP file.
fn bmp(picture: &Picture, alpha: f32) -> Vec<u8> {
    let (w, h) = (picture.width as u32, picture.height as u32);
    let mut out = Vec::with_capacity(54 + (w * h * 4) as usize);
    out.extend_from_slice(b"BM");
    for v in [54 + w * h * 4, 0, 54, 40, w] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&(-(h as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for p in &picture.pixels {
        out.extend(p.iter().map(|c| (c * alpha).clamp(0.0, 1.0)).map(|c| (c * 255.0 + 0.5) as u8).take(3));
        out.push(255);
    }
    out
}

#[cfg(not(windows))]
fn show() -> Result<(), String> {
    Ok(())
}

/// What the intro looks like `t` seconds in, drawn over `card`.
#[allow(clippy::too_many_arguments)]
fn frame(
    out: &mut Picture,
    card: &Picture,
    logo: &Picture,
    parts: &[Part],
    loud: &[f32],
    times: &[f32],
    total: f32,
    t: f32,
) -> f32 {
    out.pixels.copy_from_slice(&card.pixels);
    // Lengths below are for a 760-pixel-wide window.
    let k = out.width as f32 / 760.0;
    // Where the logo's drawn parts go: centred, as large as the card allows.
    let (left, top) = (parts.iter().map(|p| p.left).min().unwrap_or(0), parts.iter().map(|p| p.top).min().unwrap_or(0));
    let (right, bottom) =
        (parts.iter().map(|p| p.right).max().unwrap_or(1), parts.iter().map(|p| p.bottom).max().unwrap_or(1));
    let (lw, lh) = ((right - left) as f32, (bottom - top) as f32);
    let fit = (out.width as f32 * 0.68 / lw).min(out.height as f32 * 0.55 / lh);
    // Breathing with the sound once every part is in.
    let level = {
        let i = ((t * 100.0) as usize).min(loud.len().saturating_sub(1));
        let window = &loud[i.saturating_sub(6)..=i];
        window.iter().sum::<f32>() / window.len() as f32
    };
    let all_in = times.last().copied().unwrap_or(0.0) + 0.35;
    let breath = 1.0 + 0.035 * level * smooth((t - all_in) / 0.3);
    let ending = smooth((t - (total - 0.7)) / 0.7);
    let scale = fit * breath * (1.0 + 0.05 * ending);
    let (cx, cy) = (out.width as f32 / 2.0, out.height as f32 / 2.0 + 6.0 * k);
    let (lcx, lcy) = (left as f32 + lw / 2.0, top as f32 + lh / 2.0);
    let last = parts.len() - 1;
    for (n, part) in parts.iter().enumerate() {
        let since = t - times[n];
        if since <= 0.0 {
            continue;
        }
        let (alpha, own, lift) = if n == last && parts.len() > 1 {
            // "BUILD" slides up into place.
            let p = smooth(since / 0.45);
            (p, 1.0, (1.0 - p) * 26.0 * k)
        } else {
            (smooth(since / 0.12), 0.35 + 0.65 * ease_out_back(since / 0.38), (1.0 - smooth(since / 0.3)) * -14.0 * k)
        };
        // The part's centre on the card, and the box it covers there.
        let (pcx, pcy) = ((part.left + part.right) as f32 / 2.0, (part.top + part.bottom) as f32 / 2.0);
        let (dcx, dcy) = (cx + (pcx - lcx) * scale, cy + (pcy - lcy) * scale + lift);
        let s = scale * own;
        let (half_w, half_h) = ((part.right - part.left) as f32 / 2.0 * s + 2.0, (part.bottom - part.top) as f32 / 2.0 * s + 2.0);
        let x0 = (dcx - half_w).max(0.0) as usize;
        let x1 = ((dcx + half_w) as usize + 1).min(out.width);
        let y0 = (dcy - half_h).max(0.0) as usize;
        let y1 = ((dcy + half_h) as usize + 1).min(out.height);
        for y in y0..y1 {
            for x in x0..x1 {
                let sx = pcx + (x as f32 + 0.5 - dcx) / s;
                let sy = pcy + (y as f32 + 0.5 - dcy) / s;
                if sx < part.left as f32 || sx >= part.right as f32 || sy < part.top as f32 || sy >= part.bottom as f32 {
                    continue;
                }
                let p = logo.sample(sx, sy).map(|c| c * alpha);
                out.over(x, y, p);
            }
        }
        // A ring that opens from the part as it comes in.
        let ring = since / 0.6;
        if ring < 1.0 {
            let radius = (half_w.max(half_h) * 0.6) + ring * 120.0 * k;
            let width = (7.0 * (1.0 - ring) + 1.5) * k;
            let strength = 0.45 * (1.0 - ring).powi(2);
            let reach = radius + width + 1.0;
            let (rx0, rx1) = ((dcx - reach).max(0.0) as usize, ((dcx + reach) as usize + 1).min(out.width));
            let (ry0, ry1) = ((dcy - reach).max(0.0) as usize, ((dcy + reach) as usize + 1).min(out.height));
            for y in ry0..ry1 {
                for x in rx0..rx1 {
                    let d = ((x as f32 + 0.5 - dcx).powi(2) + (y as f32 + 0.5 - dcy).powi(2)).sqrt();
                    let a = strength * (1.0 - ((d - radius).abs() / width).clamp(0.0, 1.0)).powi(2);
                    if a > 0.0 {
                        let c = part.colour;
                        out.over(x, y, [c[0] * a, c[1] * a, c[2] * a, a]);
                    }
                }
            }
        }
    }
    // The whole window's opacity.
    smooth(t / 0.25) * (1.0 - ending)
}

#[cfg(windows)]
mod decode {
    use super::Picture;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::core::Result;

    fn stream(bytes: &'static [u8]) -> Result<(IWICImagingFactory, IWICStream)> {
        // SAFETY: COM is set up on this thread; `bytes` lives for the run.
        unsafe {
            let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = factory.CreateStream()?;
            stream.InitializeFromMemory(bytes)?;
            Ok((factory, stream))
        }
    }

    pub(super) fn png(bytes: &'static [u8]) -> Result<Picture> {
        let (factory, stream) = stream(bytes)?;
        // SAFETY: COM calls on objects of this thread, into a buffer of the size asked.
        unsafe {
            let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
            let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &decoder.GetFrame(0)?)?;
            let (mut width, mut height) = (0, 0);
            source.GetSize(&mut width, &mut height)?;
            let mut bytes = vec![0u8; width as usize * height as usize * 4];
            source.CopyPixels(std::ptr::null(), width * 4, &mut bytes)?;
            let pixels = bytes.chunks_exact(4).map(|p| std::array::from_fn(|i| p[i] as f32 / 255.0)).collect();
            Ok(Picture { width: width as usize, height: height as usize, pixels })
        }
    }

    /// The sound as 16-bit samples: (rate, channels, samples).
    pub(super) fn mp3(bytes: &'static [u8]) -> Result<(u32, u16, Vec<i16>)> {
        let (_factory, stream) = stream(bytes)?;
        // SAFETY: Media Foundation calls on objects of this thread; the
        // buffer is read only between its Lock and Unlock.
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
            let result = (|| {
                let reader = MFCreateSourceReaderFromByteStream(&MFCreateMFByteStreamOnStream(&stream)?, None)?;
                let audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
                reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
                reader.SetStreamSelection(audio, true)?;
                let wanted = MFCreateMediaType()?;
                wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
                wanted.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                reader.SetCurrentMediaType(audio, None, &wanted)?;
                let got = reader.GetCurrentMediaType(audio)?;
                let channels = got.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? as u16;
                let rate = got.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
                let mut samples = Vec::new();
                loop {
                    let (mut flags, mut sample) = (0u32, None);
                    reader.ReadSample(audio, 0, None, Some(&raw mut flags), None, Some(&raw mut sample))?;
                    if let Some(sample) = sample {
                        let buffer = sample.ConvertToContiguousBuffer()?;
                        let (mut data, mut len) = (std::ptr::null_mut(), 0u32);
                        buffer.Lock(&mut data, None, Some(&raw mut len))?;
                        let bytes = std::slice::from_raw_parts(data, len as usize);
                        samples.extend(bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])));
                        buffer.Unlock()?;
                    }
                    if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                        break;
                    }
                }
                Ok((rate, channels, samples))
            })();
            let _ = MFShutdown();
            result
        }
    }
}

#[cfg(windows)]
mod window {
    use super::{Part, Picture, SKIPPED};
    use std::sync::atomic::Ordering::Relaxed;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::Media::Audio::*;
    use windows_sys::Win32::Media::{MMTIME, TIME_SAMPLES};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    unsafe extern "system" fn proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if matches!(message, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_KEYDOWN) {
            SKIPPED.store(true, Relaxed);
            return 0;
        }
        // SAFETY: the arguments Windows gave us.
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    /// The sound, playing.
    struct Playing {
        out: HWAVEOUT,
        header: Box<WAVEHDR>,
        _samples: Vec<i16>,
        rate: u32,
    }

    impl Playing {
        fn start(rate: u32, channels: u16, samples: &[i16]) -> Option<Playing> {
            let mut samples = samples.to_vec();
            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: channels,
                nSamplesPerSec: rate,
                nAvgBytesPerSec: rate * channels as u32 * 2,
                nBlockAlign: channels * 2,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let mut out: HWAVEOUT = std::ptr::null_mut();
            // SAFETY: the header and the samples it points at are kept in
            // `Playing` until the device is reset and closed in its drop.
            unsafe {
                if waveOutOpen(&mut out, WAVE_MAPPER, &format, 0, 0, CALLBACK_NULL) != 0 {
                    return None;
                }
                let mut header = Box::new(std::mem::zeroed::<WAVEHDR>());
                header.lpData = samples.as_mut_ptr().cast();
                header.dwBufferLength = (samples.len() * 2) as u32;
                let size = std::mem::size_of::<WAVEHDR>() as u32;
                if waveOutPrepareHeader(out, &mut *header, size) != 0 || waveOutWrite(out, &mut *header, size) != 0 {
                    waveOutClose(out);
                    return None;
                }
                Some(Playing { out, header, _samples: samples, rate })
            }
        }

        /// Seconds played, and whether it is all played.
        fn at(&self) -> (f32, bool) {
            // SAFETY: an open device; a zeroed MMTIME asking for samples.
            unsafe {
                let mut time: MMTIME = std::mem::zeroed();
                time.wType = TIME_SAMPLES;
                waveOutGetPosition(self.out, &mut time, std::mem::size_of::<MMTIME>() as u32);
                let done = std::ptr::read_unaligned(std::ptr::addr_of!(self.header.dwFlags)) & WHDR_DONE != 0;
                (time.u.sample as f32 / self.rate as f32, done)
            }
        }
    }

    impl Drop for Playing {
        fn drop(&mut self) {
            // SAFETY: the device opened in `start`, with its one header.
            unsafe {
                waveOutReset(self.out);
                waveOutUnprepareHeader(self.out, &mut *self.header, std::mem::size_of::<WAVEHDR>() as u32);
                waveOutClose(self.out);
            }
        }
    }

    pub(super) fn run(
        logo: &Picture,
        parts: &[Part],
        loud: &[f32],
        times: &[f32],
        total: f32,
        sound: Option<&(u32, u16, Vec<i16>)>,
    ) -> windows::core::Result<()> {
        // Sharp on screens scaled above 100%.
        // SAFETY: this thread's own DPI awareness.
        let dpi = unsafe {
            windows_sys::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
                windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            );
            windows_sys::Win32::UI::HiDpi::GetDpiForSystem()
        };
        let k = (dpi as f32 / 96.0).clamp(1.0, 3.0);
        let (width, height) = ((760.0 * k) as usize, (440.0 * k) as usize);
        let card = super::panel(width, height, 34.0 * k);
        let mut picture = Picture { width, height, pixels: vec![[0.0; 4]; width * height] };
        // SAFETY: a window, a DIB section and a memory DC of this thread,
        // all let go before it returns; `bits` is the section's own memory.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class: Vec<u16> = "BeVI Build intro\0".encode_utf16().collect();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                ..std::mem::zeroed()
            };
            RegisterClassW(&wc);
            let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let at = POINT { x: (sw - width as i32) / 2, y: (sh - height as i32) / 2 };
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                class.as_ptr(),
                WS_POPUP,
                at.x,
                at.y,
                width as i32,
                height as i32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return Ok(());
            }
            let screen = GetDC(std::ptr::null_mut());
            let memory = CreateCompatibleDC(screen);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width as i32;
            info.bmiHeader.biHeight = -(height as i32);
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            let old = SelectObject(memory, bitmap);
            let size = SIZE { cx: width as i32, cy: height as i32 };
            let origin = POINT { x: 0, y: 0 };

            let playing = sound.and_then(|(rate, channels, samples)| Playing::start(*rate, *channels, samples));
            let began = std::time::Instant::now();
            let mut shown = false;
            loop {
                let (t, done) = match &playing {
                    Some(p) => p.at(),
                    None => {
                        let t = began.elapsed().as_secs_f32();
                        (t, t >= total)
                    }
                };
                if done || t >= total + 0.2 || SKIPPED.load(Relaxed) || began.elapsed().as_secs_f32() > total + 3.0 {
                    break;
                }
                let alpha = super::frame(&mut picture, &card, logo, parts, loud, times, total, t);
                let out = std::slice::from_raw_parts_mut(bits.cast::<u8>(), width * height * 4);
                for (o, p) in out.chunks_exact_mut(4).zip(&picture.pixels) {
                    for i in 0..4 {
                        o[i] = (p[i].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    }
                }
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: (alpha.clamp(0.0, 1.0) * 255.0) as u8,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                UpdateLayeredWindow(hwnd, screen, &at, &size, memory, &origin, 0, &blend, ULW_ALPHA);
                if !shown {
                    ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    shown = true;
                }
                let mut message: MSG = std::mem::zeroed();
                while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                std::thread::sleep(std::time::Duration::from_millis(12));
            }
            drop(playing);
            DestroyWindow(hwnd);
            SelectObject(memory, old);
            DeleteObject(bitmap);
            DeleteDC(memory);
            ReleaseDC(std::ptr::null_mut(), screen);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_are_cut_apart_and_beats_found() {
        // Two letters on a line and a line under them.
        let (width, height) = (60, 40);
        let mut pixels = vec![[0.0f32; 4]; width * height];
        for (x0, x1, y0, y1) in [(5, 20, 5, 15), (35, 55, 5, 15), (10, 50, 25, 35)] {
            for y in y0..y1 {
                for x in x0..x1 {
                    pixels[y * width + x] = [0.5, 0.2, 0.4, 1.0];
                }
            }
        }
        let found = parts(&Picture { width, height, pixels });
        let boxes: Vec<_> = found.iter().map(|p| (p.left, p.right, p.top, p.bottom)).collect();
        assert_eq!(boxes, vec![(5, 20, 5, 15), (35, 55, 5, 15), (10, 50, 25, 35)]);

        // Silence, then two loud bursts: the attacks are at the bursts.
        let rate = 1000;
        let mut samples = vec![0i16; 3000];
        for at in [500usize, 1200] {
            for s in &mut samples[at..at + 200] {
                *s = 20000;
            }
        }
        let (loud, times) = beats(&samples, 1, rate, 3);
        assert_eq!(loud.len(), 300);
        assert!((times[0] - 0.5).abs() < 0.02 && (times[1] - 1.2).abs() < 0.02, "{times:?}");
        assert_eq!(times.len(), 3);
    }
}
