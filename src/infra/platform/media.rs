use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};

/// Target wire audio format for both Laptop->Android audio and Android->Laptop talkback:
/// 16 kHz, 16-bit signed little-endian mono PCM (32 KB/s, 3200 bytes per 100ms chunk).
pub const WIRE_AUDIO_SAMPLE_RATE: u32 = 16_000;

/// Plays a short audible notification chime on the laptop when camera or talkback is activated
/// (anti-silent-spying transparency).
pub fn play_security_chime() {
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::System::Diagnostics::Debug::MessageBeep;
        use windows::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK;
        let _ = MessageBeep(MB_ICONASTERISK);
    }
}

/// Captures laptop system audio (WASAPI Loopback on Windows) -> 16 kHz mono PCM16 chunks in RAM.
pub struct SystemAudioCapturer {
    stop: Arc<AtomicBool>,
    rx: Receiver<Vec<u8>>,
    handle: Option<JoinHandle<()>>,
}

impl SystemAudioCapturer {
    pub fn start() -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(8);
        let bg_stop = Arc::clone(&stop);

        #[cfg(target_os = "windows")]
        let handle = {
            let (init_tx, init_rx) = mpsc::sync_channel::<Result<(), String>>(1);
            let h = thread::spawn(move || {
                win_wasapi::run_loopback(bg_stop, tx, init_tx);
            });
            match init_rx.recv_timeout(std::time::Duration::from_secs(4)) {
                Ok(Ok(())) => Some(h),
                Ok(Err(e)) => {
                    stop.store(true, Ordering::Relaxed);
                    let _ = h.join();
                    return Err(e);
                }
                Err(_) => {
                    stop.store(true, Ordering::Relaxed);
                    return Err("WASAPI loopback init timed out".to_string());
                }
            }
        };

        #[cfg(not(target_os = "windows"))]
        let handle = {
            let _ = (bg_stop, tx);
            return Err("System audio loopback is currently supported on Windows".to_string());
        };

        Ok(Self { stop, rx, handle })
    }

    pub fn try_recv(&self) -> Option<Vec<u8>> {
        self.rx.try_recv().ok()
    }
}

impl Drop for SystemAudioCapturer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Plays incoming Android Mic PCM16 (16 kHz mono) directly to the laptop's default speaker.
/// Zero disk recording; buffers are freed immediately after playback.
pub struct SpeakerPlayer {
    #[cfg(target_os = "windows")]
    inner: win_speaker::WaveOutPlayer,
}

impl SpeakerPlayer {
    pub fn open() -> Result<Self, String> {
        #[cfg(target_os = "windows")]
        {
            Ok(Self {
                inner: win_speaker::WaveOutPlayer::open()?,
            })
        }
        #[cfg(not(target_os = "windows"))]
        {
            Err("Talkback speaker playback is currently supported on Windows".to_string())
        }
    }

    pub fn write_pcm(&mut self, pcm: &[u8]) {
        #[cfg(target_os = "windows")]
        self.inner.write_pcm(pcm);
        #[cfg(not(target_os = "windows"))]
        let _ = pcm;
    }
}

/// Captures laptop physical webcam frames as compressed JPEG in RAM (triggers hardware camera LED).
/// Zero disk recording; releasing drops IMFSourceReader and turns off the camera LED immediately.
pub struct WebcamCapturer {
    stop: Arc<AtomicBool>,
    rx: Receiver<Vec<u8>>,
    handle: Option<JoinHandle<()>>,
}

impl WebcamCapturer {
    pub fn start() -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(2);
        let bg_stop = Arc::clone(&stop);

        #[cfg(target_os = "windows")]
        let handle = {
            let (init_tx, init_rx) = mpsc::sync_channel::<Result<(), String>>(1);
            let h = thread::spawn(move || {
                win_camera::run_webcam(bg_stop, tx, init_tx);
            });
            match init_rx.recv_timeout(std::time::Duration::from_secs(6)) {
                Ok(Ok(())) => Some(h),
                Ok(Err(e)) => {
                    stop.store(true, Ordering::Relaxed);
                    let _ = h.join();
                    return Err(e);
                }
                Err(_) => {
                    stop.store(true, Ordering::Relaxed);
                    return Err("Webcam initialization timed out".to_string());
                }
            }
        };

        #[cfg(not(target_os = "windows"))]
        let handle = {
            let _ = (bg_stop, tx);
            return Err("Remote webcam viewing is currently supported on Windows".to_string());
        };

        Ok(Self { stop, rx, handle })
    }

    pub fn try_recv(&self) -> Option<Vec<u8>> {
        // Drain to newest JPEG frame so camera stays low-latency
        let mut latest = None;
        while let Ok(f) = self.rx.try_recv() {
            latest = Some(f);
        }
        latest
    }
}

impl Drop for WebcamCapturer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(target_os = "windows")]
mod win_wasapi {
    use super::WIRE_AUDIO_SAMPLE_RATE;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::SyncSender;
    use std::time::Duration;
    use windows::Win32::Media::Audio::{
        AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, IAudioCaptureClient, IAudioClient,
        IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
    };
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    };

    const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

    pub fn run_loopback(
        stop: Arc<AtomicBool>,
        tx: SyncSender<Vec<u8>>,
        init_tx: SyncSender<Result<(), String>>,
    ) {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let res = run_loopback_inner(&stop, &tx, &init_tx);
            if let Err(e) = res {
                let _ = init_tx.send(Err(e));
            }
            CoUninitialize();
        }
    }

    unsafe fn run_loopback_inner(
        stop: &Arc<AtomicBool>,
        tx: &SyncSender<Vec<u8>>,
        init_tx: &SyncSender<Result<(), String>>,
    ) -> Result<(), String> {
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
                .map_err(|e| format!("MMDeviceEnumerator: {e}"))?;
        let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }
            .map_err(|e| format!("GetDefaultAudioEndpoint: {e}"))?;
        let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }
            .map_err(|e| format!("Activate IAudioClient: {e}"))?;
        let pwfx = unsafe { client.GetMixFormat() }.map_err(|e| format!("GetMixFormat: {e}"))?;
        if pwfx.is_null() {
            return Err("GetMixFormat returned null".to_string());
        }
        let wf = unsafe { *pwfx };
        let src_rate = wf.nSamplesPerSec.max(8000);
        let channels = (wf.nChannels as usize).max(1);
        let bits = wf.wBitsPerSample;
        let tag = wf.wFormatTag;
        let is_float = tag == WAVE_FORMAT_IEEE_FLOAT || (tag == WAVE_FORMAT_EXTENSIBLE && bits == 32);

        let init_res = unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                2_000_000, // 200ms buffer
                0,
                pwfx,
                None,
            )
        };
        unsafe { CoTaskMemFree(Some(pwfx as _)) };
        init_res.map_err(|e| format!("IAudioClient::Initialize: {e}"))?;

        let capture: IAudioCaptureClient =
            unsafe { client.GetService() }.map_err(|e| format!("IAudioCaptureClient: {e}"))?;
        unsafe { client.Start() }.map_err(|e| format!("IAudioClient::Start: {e}"))?;
        let _ = init_tx.send(Ok(()));

        let ratio = (src_rate as f64) / (WIRE_AUDIO_SAMPLE_RATE as f64);
        let mut phase = 0.0f64;
        let mut out_pcm: Vec<u8> = Vec::with_capacity(3200);

        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(15));
            loop {
                let Ok(pkt_len) = (unsafe { capture.GetNextPacketSize() }) else {
                    break;
                };
                if pkt_len == 0 {
                    break;
                }
                let mut data_ptr = std::ptr::null_mut();
                let mut num_frames = 0u32;
                let mut flags = 0u32;
                if unsafe {
                    capture.GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                }
                .is_err()
                {
                    break;
                }

                let frames = num_frames as usize;
                let silent = (flags & 0x2) != 0 || data_ptr.is_null();
                let mut f_idx = phase;
                while (f_idx as usize) < frames {
                    let i = f_idx as usize;
                    let sample_i16: i16 = if silent {
                        0
                    } else if is_float && bits == 32 {
                        let ptr = data_ptr as *const f32;
                        let mut sum = 0.0f32;
                        for ch in 0..channels {
                            sum += unsafe { *ptr.add(i * channels + ch) };
                        }
                        let avg = (sum / channels as f32).clamp(-1.0, 1.0);
                        (avg * 32767.0) as i16
                    } else if bits == 16 {
                        let ptr = data_ptr as *const i16;
                        let mut sum = 0i32;
                        for ch in 0..channels {
                            sum += i32::from(unsafe { *ptr.add(i * channels + ch) });
                        }
                        (sum / channels as i32).clamp(-32768, 32767) as i16
                    } else {
                        0
                    };
                    out_pcm.extend_from_slice(&sample_i16.to_le_bytes());
                    if out_pcm.len() >= 3200 {
                        let chunk = std::mem::replace(&mut out_pcm, Vec::with_capacity(3200));
                        let _ = tx.try_send(chunk);
                    }
                    f_idx += ratio;
                }
                phase = (f_idx - frames as f64).max(0.0);
                let _ = unsafe { capture.ReleaseBuffer(num_frames) };
            }
        }
        let _ = unsafe { client.Stop() };
        Ok(())
    }
}

#[cfg(target_os = "windows")]
mod win_speaker {
    use super::WIRE_AUDIO_SAMPLE_RATE;
    use std::collections::VecDeque;
    use windows::Win32::Media::Audio::{
        HWAVEOUT, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE, waveOutClose,
        waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader, waveOutWrite,
    };

    struct QueuedBuf {
        hdr: Box<WAVEHDR>,
        _data: Vec<u8>,
    }

    pub struct WaveOutPlayer {
        hwo: HWAVEOUT,
        queue: VecDeque<QueuedBuf>,
    }

    impl WaveOutPlayer {
        pub fn open() -> Result<Self, String> {
            let wf = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: 1,
                nSamplesPerSec: WIRE_AUDIO_SAMPLE_RATE,
                nAvgBytesPerSec: WIRE_AUDIO_SAMPLE_RATE * 2,
                nBlockAlign: 2,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            let mut hwo = HWAVEOUT::default();
            let res = unsafe {
                waveOutOpen(
                    Some(&mut hwo),
                    WAVE_MAPPER,
                    &wf,
                    0,
                    0,
                    windows::Win32::Media::Audio::CALLBACK_NULL,
                )
            };
            if res != 0 {
                return Err(format!("waveOutOpen failed (MMRESULT={res})"));
            }
            Ok(Self {
                hwo,
                queue: VecDeque::new(),
            })
        }

        fn reclaim_done(&mut self) {
            while let Some(front) = self.queue.front() {
                if (front.hdr.dwFlags & WHDR_DONE) != 0 {
                    let mut done = self.queue.pop_front().unwrap();
                    unsafe {
                        let _ = waveOutUnprepareHeader(
                            self.hwo,
                            done.hdr.as_mut(),
                            std::mem::size_of::<WAVEHDR>() as u32,
                        );
                    }
                } else {
                    break;
                }
            }
        }

        pub fn write_pcm(&mut self, pcm: &[u8]) {
            self.reclaim_done();
            if pcm.is_empty() || self.queue.len() >= 12 {
                return;
            }
            let mut data = pcm.to_vec();
            let mut hdr = Box::new(WAVEHDR {
                lpData: windows::core::PSTR(data.as_mut_ptr()),
                dwBufferLength: data.len() as u32,
                ..Default::default()
            });
            let sz = std::mem::size_of::<WAVEHDR>() as u32;
            unsafe {
                if waveOutPrepareHeader(self.hwo, hdr.as_mut(), sz) == 0
                    && waveOutWrite(self.hwo, hdr.as_mut(), sz) == 0
                {
                    self.queue.push_back(QueuedBuf { hdr, _data: data });
                }
            }
        }
    }

    impl Drop for WaveOutPlayer {
        fn drop(&mut self) {
            unsafe {
                let _ = waveOutReset(self.hwo);
            }
            let sz = std::mem::size_of::<WAVEHDR>() as u32;
            while let Some(mut item) = self.queue.pop_front() {
                unsafe {
                    let _ = waveOutUnprepareHeader(self.hwo, item.hdr.as_mut(), sz);
                }
            }
            unsafe {
                let _ = waveOutClose(self.hwo);
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod win_camera {
    use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::SyncSender;
    use std::time::{Duration, Instant};
    use windows::Win32::Media::MediaFoundation::{
        IMFActivate, IMFAttributes, IMFMediaSource, IMFMediaType, IMFSourceReader,
        MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
        MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION, MFCreateAttributes, MFCreateMediaType,
        MFCreateSourceReaderFromMediaSource, MFEnumDeviceSources, MFMediaType_Video, MFShutdown,
        MFStartup, MFSTARTUP_NOSOCKET, MFVideoFormat_RGB24, MFVideoFormat_RGB32,
    };
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};

    pub fn run_webcam(
        stop: Arc<AtomicBool>,
        tx: SyncSender<Vec<u8>>,
        init_tx: SyncSender<Result<(), String>>,
    ) {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                let _ = init_tx.send(Err(format!("MFStartup: {e}")));
                CoUninitialize();
                return;
            }
            if let Err(e) = run_webcam_inner(&stop, &tx, &init_tx) {
                let _ = init_tx.send(Err(e));
            }
            let _ = MFShutdown();
            CoUninitialize();
        }
    }

    unsafe fn run_webcam_inner(
        stop: &Arc<AtomicBool>,
        tx: &SyncSender<Vec<u8>>,
        init_tx: &SyncSender<Result<(), String>>,
    ) -> Result<(), String> {
        let mut attrs: Option<IMFAttributes> = None;
        unsafe { MFCreateAttributes(&mut attrs, 1) }.map_err(|e| format!("MFCreateAttributes: {e}"))?;
        let attrs = attrs.ok_or_else(|| "MFCreateAttributes null".to_string())?;
        unsafe {
            attrs.SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )
        }
        .map_err(|e| format!("SetGUID vidcap: {e}"))?;

        let mut devices_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count = 0u32;
        unsafe { MFEnumDeviceSources(&attrs, &mut devices_ptr, &mut count) }
            .map_err(|e| format!("MFEnumDeviceSources: {e}"))?;
        if count == 0 || devices_ptr.is_null() {
            return Err("Kamera laptop tidak ditemukan".to_string());
        }
        let devices = unsafe { std::slice::from_raw_parts(devices_ptr, count as usize) };
        let first_act = devices[0]
            .as_ref()
            .ok_or_else(|| "Webcam device handle null".to_string())?;
        let source: IMFMediaSource =
            unsafe { first_act.ActivateObject() }.map_err(|e| format!("ActivateObject webcam: {e}"))?;
        for d in devices {
            drop(d.clone());
        }
        unsafe { CoTaskMemFree(Some(devices_ptr as _)) };

        // Enable video processing so MF converts any native format (YUY2/NV12/MJPG) to RGB24
        let mut rd_attrs: Option<IMFAttributes> = None;
        unsafe { MFCreateAttributes(&mut rd_attrs, 1) }.map_err(|e| format!("MFCreateAttributes rd: {e}"))?;
        let rd_attrs = rd_attrs.ok_or_else(|| "rd_attrs null".to_string())?;
        let _ = unsafe { rd_attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1) };

        let reader: IMFSourceReader =
            unsafe { MFCreateSourceReaderFromMediaSource(&source, &rd_attrs) }
                .map_err(|e| format!("MFCreateSourceReader: {e}"))?;

        let out_type: IMFMediaType =
            unsafe { MFCreateMediaType() }.map_err(|e| format!("MFCreateMediaType: {e}"))?;
        let mut bpp: usize = 4;
        unsafe {
            out_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| format!("SetGUID major: {e}"))?;
            // Try RGB32 (BGRA, universally supported by MF video processor) first, then RGB24
            out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(|e| format!("SetGUID RGB32: {e}"))?;
            if reader
                .SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &out_type)
                .is_err()
            {
                bpp = 3;
                out_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB24)
                    .map_err(|e| format!("SetGUID RGB24: {e}"))?;
                reader
                    .SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, None, &out_type)
                    .map_err(|e| format!("SetCurrentMediaType RGB32/RGB24 failed: {e}"))?;
            }
        }

        let cur_type = unsafe {
            reader.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
        }
        .map_err(|e| format!("GetCurrentMediaType: {e}"))?;
        let packed = unsafe { cur_type.GetUINT64(&MF_MT_FRAME_SIZE) }
            .map_err(|e| format!("GetUINT64 frame_size: {e}"))?;
        let raw_w = ((packed >> 32) as usize).max(160);
        let raw_h = ((packed & 0xFFFF_FFFF) as usize).max(120);

        // Target max 480px width for smooth 5G streaming
        let out_w = raw_w.min(480);
        let out_h = ((raw_h * out_w) / raw_w).max(90);

        let _ = init_tx.send(Ok(()));

        let mut rgb_out = vec![0u8; out_w * out_h * 3];
        let mut jpeg_buf = Vec::with_capacity(24 * 1024);
        let mut last_send = Instant::now() - Duration::from_secs(1);

        while !stop.load(Ordering::Relaxed) {
            let mut flags = 0u32;
            let mut sample = None;
            let r = unsafe {
                reader.ReadSample(
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                    0,
                    None,
                    Some(&mut flags),
                    None,
                    Some(&mut sample),
                )
            };
            if r.is_err() {
                std::thread::sleep(Duration::from_millis(40));
                continue;
            }
            if last_send.elapsed() < Duration::from_millis(125) {
                continue; // ~8 fps cap
            }
            let Some(smp) = sample else {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            let Ok(buf) = (unsafe { smp.ConvertToContiguousBuffer() }) else {
                continue;
            };
            let mut ptr = std::ptr::null_mut();
            let mut cur_len = 0u32;
            if unsafe { buf.Lock(&mut ptr, None, Some(&mut cur_len)) }.is_err() || ptr.is_null() {
                continue;
            }
            let needed = raw_w * raw_h * bpp;
            if (cur_len as usize) >= needed {
                let raw = unsafe { std::slice::from_raw_parts(ptr as *const u8, needed) };
                for y in 0..out_h {
                    let sy = (y * raw_h) / out_h;
                    let src_row = sy * raw_w * bpp;
                    let dst_row = y * out_w * 3;
                    for x in 0..out_w {
                        let sx = (x * raw_w) / out_w;
                        let s = src_row + sx * bpp;
                        let d = dst_row + x * 3;
                        rgb_out[d] = raw[s + 2];     // R
                        rgb_out[d + 1] = raw[s + 1]; // G
                        rgb_out[d + 2] = raw[s];     // B
                    }
                }
                jpeg_buf.clear();
                let mut enc = Encoder::new(&mut jpeg_buf, 55);
                enc.set_sampling_factor(SamplingFactor::F_2_2);
                if enc.encode(&rgb_out, out_w as u16, out_h as u16, ColorType::Rgb).is_ok() {
                    let _ = tx.try_send(jpeg_buf.clone());
                    last_send = Instant::now();
                }
            }
            let _ = unsafe { buf.Unlock() };
        }
        let _ = unsafe { source.Shutdown() };
        Ok(())
    }
}
