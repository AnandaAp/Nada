use std::collections::VecDeque;
use std::io::{self, Read, Seek, SeekFrom};
use std::num::NonZero;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use rodio::buffer::SamplesBuffer;
use rodio::{ChannelCount, DeviceSinkBuilder, MixerDeviceSink, Player, Sample, SampleRate, Source};
use rust_h264::decoder::{ChromaFormat, Frame as H264Frame, OrderedDecoder as H264OrderedDecoder};
use rust_h264::nal::{parse_avcc, parse_avcc_config};
use symphonia::default::{register_enabled_codecs, register_enabled_formats};
use symphonia_core::codecs::audio::AudioDecoderOptions;
use symphonia_core::codecs::registry::CodecRegistry;
use symphonia_core::codecs::video::well_known::extra_data::VIDEO_EXTRA_DATA_ID_AVC_DECODER_CONFIG;
use symphonia_core::codecs::video::well_known::CODEC_ID_H264;
use symphonia_core::codecs::CodecParameters;
use symphonia_core::common::Tier;
use symphonia_core::errors::Error as SymphoniaError;
use symphonia_core::formats::probe::{Hint, Probe};
use symphonia_core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia_core::io::{MediaSource, MediaSourceStream};
use symphonia_core::meta::MetadataOptions;
use symphonia_core::units::{Time, TimeBase};
use symphonia_opus::OpusDecoder;

use crate::eq::{EqSettings, FiveBandEq};

// ============================================================================
// HTTP Range Seekable MediaSource for Local StreamProxy
// ============================================================================

const WINDOW_SIZE: usize = 256 * 1024;

pub struct HttpRangeSource {
    client: reqwest::blocking::Client,
    url: String,
    pos: u64,
    total_len: Option<u64>,
    buf_start: u64,
    buf: Vec<u8>,
    cancel: Arc<AtomicBool>,
}

impl HttpRangeSource {
    #[allow(dead_code)]
    pub fn open(url: &str, cancel: Arc<AtomicBool>) -> Result<Self, String> {
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| format!("http client build failed: {e}"))?;
        Self::open_with_client(client, url, cancel)
    }

    pub fn open_with_client(
        client: reqwest::blocking::Client,
        url: &str,
        cancel: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let end = (WINDOW_SIZE as u64).saturating_sub(1);
        let resp = client
            .get(url)
            .header(reqwest::header::RANGE, format!("bytes=0-{end}"))
            .send()
            .map_err(|e| format!("stream open failed: {e}"))?;

        if !resp.status().is_success() && resp.status().as_u16() != 206 {
            return Err(format!("stream HTTP {}", resp.status()));
        }

        let total_len = parse_total_from_headers(resp.headers()).or_else(|| resp.content_length());
        let bytes = resp
            .bytes()
            .map_err(|e| format!("stream initial read failed: {e}"))?;

        Ok(Self {
            client,
            url: url.to_string(),
            pos: 0,
            total_len,
            buf_start: 0,
            buf: bytes.to_vec(),
            cancel,
        })
    }

    fn refill(&mut self, at: u64) -> io::Result<()> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        if let Some(total) = self.total_len {
            if at >= total {
                self.buf_start = at;
                self.buf.clear();
                return Ok(());
            }
        }

        let max_end = at + (WINDOW_SIZE as u64) - 1;
        let end = self
            .total_len
            .map(|t| max_end.min(t.saturating_sub(1)))
            .unwrap_or(max_end);

        let resp = self
            .client
            .get(&self.url)
            .header(reqwest::header::RANGE, format!("bytes={at}-{end}"))
            .send()
            .map_err(|e| io::Error::new(io::ErrorKind::BrokenPipe, e.to_string()))?;

        if resp.status().as_u16() == 416 {
            self.buf_start = at;
            self.buf.clear();
            return Ok(());
        }
        if !resp.status().is_success() && resp.status().as_u16() != 206 {
            return Err(io::Error::new(
                io::ErrorKind::Other,
                format!("HTTP {}", resp.status()),
            ));
        }

        if self.total_len.is_none() {
            self.total_len = parse_total_from_headers(resp.headers());
        }

        let bytes = resp
            .bytes()
            .map_err(|e| io::Error::new(io::ErrorKind::BrokenPipe, e.to_string()))?;

        self.buf_start = at;
        self.buf.clear();
        self.buf.extend_from_slice(&bytes);
        Ok(())
    }
}

fn parse_total_from_headers(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    if let Some(cr) = headers
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
    {
        if let Some((_, total_str)) = cr.rsplit_once('/') {
            let trimmed = total_str.trim();
            if trimmed != "*" {
                if let Ok(total) = trimmed.parse::<u64>() {
                    return Some(total);
                }
            }
        }
    }
    None
}

impl Read for HttpRangeSource {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if self.cancel.load(Ordering::Acquire) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        if let Some(total) = self.total_len {
            if self.pos >= total {
                return Ok(0);
            }
        }

        let buf_end = self.buf_start + self.buf.len() as u64;
        if self.pos < self.buf_start || self.pos >= buf_end {
            self.refill(self.pos)?;
            if self.buf.is_empty() {
                return Ok(0);
            }
        }

        let rel = (self.pos - self.buf_start) as usize;
        let avail = self.buf.len().saturating_sub(rel);
        let n = avail.min(out.len());
        out[..n].copy_from_slice(&self.buf[rel..rel + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for HttpRangeSource {
    fn seek(&mut self, style: SeekFrom) -> io::Result<u64> {
        let next: i64 = match style {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::Current(off) => (self.pos as i64).saturating_add(off),
            SeekFrom::End(off) => {
                let total = self.total_len.ok_or_else(|| {
                    io::Error::new(io::ErrorKind::Unsupported, "unknown stream length")
                })?;
                (total as i64).saturating_add(off)
            }
        };
        if next < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "negative seek position",
            ));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}

impl MediaSource for HttpRangeSource {
    fn is_seekable(&self) -> bool {
        self.total_len.is_some()
    }

    fn byte_len(&self) -> Option<u64> {
        self.total_len
    }
}

// ============================================================================
// Codec Registry + Probe Factory
// ============================================================================

fn build_codec_registry() -> CodecRegistry {
    let mut registry = CodecRegistry::new();
    register_enabled_codecs(&mut registry);
    registry.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);
    registry
}

fn build_probe() -> Probe {
    let mut probe = Probe::new();
    register_enabled_formats(&mut probe);
    probe
}

fn open_format_reader(
    client: &reqwest::blocking::Client,
    url: &str,
    mime: &str,
    cancel: Arc<AtomicBool>,
) -> Result<Box<dyn FormatReader>, String> {
    let mut hint = Hint::new();
    let clean_mime = mime.split(';').next().unwrap_or("").trim();
    if !clean_mime.is_empty() {
        hint.mime_type(clean_mime);
    }
    if clean_mime.contains("mp4") || clean_mime.contains("m4a") {
        hint.with_extension("mp4");
    } else if clean_mime.contains("webm") || clean_mime.contains("opus") {
        hint.with_extension("webm");
    }

    let mss = if let Some(local_path) = url.strip_prefix("local://") {
        let base_dir = crate::offline::offline_dir()
            .canonicalize()
            .map_err(|e| format!("Direktori luring tidak valid: {e}"))?;
        let p = std::path::Path::new(local_path)
            .canonicalize()
            .map_err(|e| format!("File luring tidak ditemukan: {e}"))?;
        if !p.starts_with(&base_dir) {
            return Err("Akses file luring di luar direktori diizinkan ditolak.".to_string());
        }
        if clean_mime.is_empty() {
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                hint.with_extension(ext);
            }
        }
        let file = std::fs::File::open(&p)
            .map_err(|e| format!("Gagal membuka file luring: {e}"))?;
        MediaSourceStream::new(Box::new(file), Default::default())
    } else {
        let source = HttpRangeSource::open_with_client(client.clone(), url, cancel)?;
        MediaSourceStream::new(Box::new(source), Default::default())
    };

    let probe = build_probe();
    probe
        .probe(
            &hint,
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| format!("format probe failed: {e}"))
}

// ============================================================================
// Decoded Video RGBA Frame & YUV -> RGBA Conversion
// ============================================================================

#[derive(Clone)]
pub struct VideoRgbaFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
    pub pts_secs: f64,
}

pub fn yuv_frame_to_rgba(frame: &H264Frame) -> (u32, u32, Vec<u8>) {
    let w = frame.width as usize;
    let h = frame.height as usize;
    let cw = (w / 2).max(1);
    let shift_y = match frame.chroma_format {
        ChromaFormat::Yuv420 => 1usize,
        ChromaFormat::Yuv422 => 0usize,
    };
    let shift_bd = frame.bit_depth.saturating_sub(8) as u32;

    let mut rgba = vec![255u8; w * h * 4];

    if frame.bit_depth <= 8 {
        let required_y = w.saturating_mul(h);
        let required_c = if w == 0 || h == 0 {
            0
        } else {
            ((h - 1) >> shift_y)
                .saturating_mul(cw)
                .saturating_add((w - 1) >> 1)
                .saturating_add(1)
        };
        if w > 0
            && h > 0
            && frame.y.len() >= required_y
            && frame.u.len() >= required_c
            && frame.v.len() >= required_c
        {
            let c_row_len = ((w - 1) >> 1) + 1;
            for (y, rgba_row) in rgba.chunks_exact_mut(w * 4).enumerate() {
                let cy = y >> shift_y;
                let y_row = &frame.y[y * w..(y + 1) * w];
                let c_off = cy * cw;
                let u_row = &frame.u[c_off..c_off + c_row_len];
                let v_row = &frame.v[c_off..c_off + c_row_len];

                let mut pair_chunks = rgba_row.chunks_exact_mut(8);
                let mut y_pairs = y_row.chunks_exact(2);
                for (((out, yp), &u_raw), &v_raw) in pair_chunks
                    .by_ref()
                    .zip(y_pairs.by_ref())
                    .zip(u_row.iter())
                    .zip(v_row.iter())
                {
                    let uv = u_raw as i32 - 128;
                    let vv = v_raw as i32 - 128;
                    let r_chr = 459 * vv + 128;
                    let g_chr = -55 * uv - 136 * vv + 128;
                    let b_chr = 541 * uv + 128;

                    let c0 = (yp[0] as i32 - 16).max(0) * 298;
                    out[0] = ((c0 + r_chr) >> 8).clamp(0, 255) as u8;
                    out[1] = ((c0 + g_chr) >> 8).clamp(0, 255) as u8;
                    out[2] = ((c0 + b_chr) >> 8).clamp(0, 255) as u8;

                    let c1 = (yp[1] as i32 - 16).max(0) * 298;
                    out[4] = ((c1 + r_chr) >> 8).clamp(0, 255) as u8;
                    out[5] = ((c1 + g_chr) >> 8).clamp(0, 255) as u8;
                    out[6] = ((c1 + b_chr) >> 8).clamp(0, 255) as u8;
                }
                if let Some(&y_last) = y_pairs.remainder().first() {
                    let out = pair_chunks.into_remainder();
                    let uv = u_row[w >> 1] as i32 - 128;
                    let vv = v_row[w >> 1] as i32 - 128;
                    let c = (y_last as i32 - 16).max(0) * 298;
                    out[0] = ((c + 459 * vv + 128) >> 8).clamp(0, 255) as u8;
                    out[1] = ((c - 55 * uv - 136 * vv + 128) >> 8).clamp(0, 255) as u8;
                    out[2] = ((c + 541 * uv + 128) >> 8).clamp(0, 255) as u8;
                }
            }
        } else {
            for y in 0..h {
                let cy = y >> shift_y;
                let y_row = y * w;
                let c_row = cy * cw;
                for x in 0..w {
                    let cx = x >> 1;
                    let yv = *frame.y.get(y_row + x).unwrap_or(&16) as i32;
                    let uv = *frame.u.get(c_row + cx).unwrap_or(&128) as i32 - 128;
                    let vv = *frame.v.get(c_row + cx).unwrap_or(&128) as i32 - 128;

                    // BT.709 limited-range integer approximation
                    let c = (yv - 16).max(0) * 298;
                    let r = ((c + 459 * vv + 128) >> 8).clamp(0, 255) as u8;
                    let g = ((c - 55 * uv - 136 * vv + 128) >> 8).clamp(0, 255) as u8;
                    let b = ((c + 541 * uv + 128) >> 8).clamp(0, 255) as u8;

                    let out = (y_row + x) * 4;
                    rgba[out] = r;
                    rgba[out + 1] = g;
                    rgba[out + 2] = b;
                }
            }
        }
    } else {
        for y in 0..h {
            let cy = y >> shift_y;
            let y_row = y * w;
            let c_row = cy * cw;
            for x in 0..w {
                let cx = x >> 1;
                let yv = (frame.sample(&frame.y, y_row + x) >> shift_bd) as i32;
                let uv = (frame.sample(&frame.u, c_row + cx) >> shift_bd) as i32 - 128;
                let vv = (frame.sample(&frame.v, c_row + cx) >> shift_bd) as i32 - 128;

                let c = (yv - 16).max(0) * 298;
                let r = ((c + 459 * vv + 128) >> 8).clamp(0, 255) as u8;
                let g = ((c - 55 * uv - 136 * vv + 128) >> 8).clamp(0, 255) as u8;
                let b = ((c + 541 * uv + 128) >> 8).clamp(0, 255) as u8;

                let out = (y_row + x) * 4;
                rgba[out] = r;
                rgba[out + 1] = g;
                rgba[out + 2] = b;
            }
        }
    }

    (frame.width, frame.height, rgba)
}

// ============================================================================
// Media Engine State & Controller
// ============================================================================

#[derive(Clone, Debug)]
pub struct StreamInput {
    pub url: String,
    pub mime: String,
}

#[derive(Clone, Debug)]
pub struct PlayRequest {
    pub session_id: u64,
    pub audio_candidates: Vec<StreamInput>,
    pub muxed_candidates: Vec<StreamInput>,
    pub video_candidates: Vec<StreamInput>,
    pub want_video: bool,
    pub start_pos_secs: f64,
    pub autoplay: bool,
}

#[derive(Clone, Default)]
pub struct MediaSnapshot {
    pub session_id: u64,
    pub playing: bool,
    pub loading: bool,
    pub buffering: bool,
    pub ended: bool,
    pub has_video: bool,
    pub video_active: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub error: Option<String>,
    pub latest_frame: Option<VideoRgbaFrame>,
}

enum EngineCmd {
    Play(PlayRequest),
    SetPaused(bool),
    Seek(f64),
    SetVolume(f32),
    SetVideoEnabled(bool),
    Stop,
}

pub struct MediaEngine {
    cmd_tx: mpsc::Sender<EngineCmd>,
    shared: Arc<Mutex<MediaSnapshot>>,
    active_cancel: Arc<Mutex<Arc<AtomicBool>>>,
    eq_state: Arc<Mutex<EqSettings>>,
    eq_version: Arc<AtomicU64>,
}

impl MediaEngine {
    pub fn start(
        repaint: Option<Arc<dyn Fn() + Send + Sync>>,
        on_ended: Option<Arc<dyn Fn(u64) + Send + Sync>>,
        proxy_token: String,
    ) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<EngineCmd>();
        let shared = Arc::new(Mutex::new(MediaSnapshot::default()));
        let active_cancel = Arc::new(Mutex::new(Arc::new(AtomicBool::new(false))));
        let eq_state = Arc::new(Mutex::new(EqSettings::default()));
        let eq_version = Arc::new(AtomicU64::new(0));

        let shared_bg = shared.clone();
        let cancel_bg = active_cancel.clone();
        let eq_state_bg = eq_state.clone();
        let eq_version_bg = eq_version.clone();

        std::thread::Builder::new()
            .name("nada-media-coordinator".to_string())
            .spawn(move || {
                run_media_coordinator(
                    cmd_rx,
                    shared_bg,
                    cancel_bg,
                    eq_state_bg,
                    eq_version_bg,
                    repaint,
                    on_ended,
                    proxy_token,
                );
            })
            .expect("failed to spawn media coordinator thread");

        Self {
            cmd_tx,
            shared,
            active_cancel,
            eq_state,
            eq_version,
        }
    }

    pub fn play(&self, req: PlayRequest) {
        {
            let mut cancel_slot = self.active_cancel.lock().unwrap();
            cancel_slot.store(true, Ordering::Release);
            *cancel_slot = Arc::new(AtomicBool::new(false));
        }
        {
            let mut snap = self.shared.lock().unwrap();
            snap.session_id = req.session_id;
            snap.loading = true;
            snap.buffering = false;
            snap.ended = false;
            snap.error = None;
            snap.position_secs = req.start_pos_secs;
            if !req.want_video {
                snap.latest_frame = None;
                snap.video_active = false;
            }
        }
        let _ = self.cmd_tx.send(EngineCmd::Play(req));
    }

    pub fn set_paused(&self, paused: bool) {
        let _ = self.cmd_tx.send(EngineCmd::SetPaused(paused));
    }

    pub fn seek(&self, secs: f64) {
        let _ = self.cmd_tx.send(EngineCmd::Seek(secs.max(0.0)));
    }

    pub fn set_volume(&self, vol: f32) {
        let _ = self.cmd_tx.send(EngineCmd::SetVolume(vol.clamp(0.0, 1.0)));
    }

    pub fn set_eq(&self, mut eq: EqSettings) {
        eq.sanitize();
        *self.eq_state.lock().unwrap() = eq;
        self.eq_version.fetch_add(1, Ordering::Release);
    }

    pub fn set_video_enabled(&self, enabled: bool) {
        let _ = self.cmd_tx.send(EngineCmd::SetVideoEnabled(enabled));
    }

    pub fn stop(&self) {
        self.active_cancel
            .lock()
            .unwrap()
            .store(true, Ordering::Release);
        let _ = self.cmd_tx.send(EngineCmd::Stop);
    }

    pub fn snapshot(&self) -> MediaSnapshot {
        self.shared.lock().unwrap().clone()
    }
}

struct ActiveWorker {
    cancel: Arc<AtomicBool>,
    video_cancel: Arc<AtomicBool>,
    seek_tx: mpsc::Sender<f64>,
    pause_flag: Arc<AtomicBool>,
}

fn notify_ui(repaint: &Option<Arc<dyn Fn() + Send + Sync>>) {
    if let Some(cb) = repaint {
        cb();
    }
}

fn run_media_coordinator(
    cmd_rx: mpsc::Receiver<EngineCmd>,
    shared: Arc<Mutex<MediaSnapshot>>,
    cancel_slot: Arc<Mutex<Arc<AtomicBool>>>,
    eq_state: Arc<Mutex<EqSettings>>,
    eq_version: Arc<AtomicU64>,
    repaint: Option<Arc<dyn Fn() + Send + Sync>>,
    on_ended: Option<Arc<dyn Fn(u64) + Send + Sync>>,
    proxy_token: String,
) {
    let mut default_headers = reqwest::header::HeaderMap::new();
    if !proxy_token.is_empty() {
        if let Ok(mut val) = reqwest::header::HeaderValue::from_str(&proxy_token) {
            val.set_sensitive(true);
            default_headers.insert(
                reqwest::header::HeaderName::from_static("x-nada-proxy-token"),
                val,
            );
        }
    }
    let http_client = reqwest::blocking::Client::builder()
        .default_headers(default_headers)
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(15))
        .build()
        .expect("failed to build shared media HTTP client");

    let mut sink_opt: Option<MixerDeviceSink> = DeviceSinkBuilder::open_default_sink().ok();
    let mut player_opt: Option<Arc<Player>> = sink_opt
        .as_ref()
        .map(|s| Arc::new(Player::connect_new(&s.mixer())));
    let mut volume: f32 = 0.8;
    if let Some(p) = &player_opt {
        p.set_volume(volume);
    }

    let mut active: Option<ActiveWorker> = None;

    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            EngineCmd::Play(req) => {
                if let Some(prev) = active.take() {
                    prev.cancel.store(true, Ordering::Release);
                    prev.video_cancel.store(true, Ordering::Release);
                }
                if sink_opt.is_none() {
                    sink_opt = DeviceSinkBuilder::open_default_sink().ok();
                }
                if let Some(sink) = &sink_opt {
                    if let Some(old_p) = player_opt.take() {
                        old_p.stop();
                    }
                    let new_p = Arc::new(Player::connect_new(&sink.mixer()));
                    new_p.set_volume(volume);
                    if !req.autoplay {
                        new_p.pause();
                    }
                    player_opt = Some(new_p);
                }

                let cancel = cancel_slot.lock().unwrap().clone();
                let video_cancel = Arc::new(AtomicBool::new(!req.want_video));
                let (seek_tx, seek_rx) = mpsc::channel::<f64>();
                let pause_flag = Arc::new(AtomicBool::new(!req.autoplay));
                let clock = Arc::new(AudioClock::new(req.start_pos_secs));

                active = Some(ActiveWorker {
                    cancel: cancel.clone(),
                    video_cancel: video_cancel.clone(),
                    seek_tx,
                    pause_flag: pause_flag.clone(),
                });

                let player_clone = player_opt.clone();
                let shared_clone = shared.clone();
                let repaint_clone = repaint.clone();
                let on_ended_clone = on_ended.clone();
                let client_clone = http_client.clone();
                let eq_state_clone = eq_state.clone();
                let eq_version_clone = eq_version.clone();

                std::thread::Builder::new()
                    .name(format!("nada-decode-{}", req.session_id))
                    .spawn(move || {
                        run_playback_session(
                            req,
                            client_clone,
                            player_clone,
                            clock,
                            pause_flag,
                            seek_rx,
                            cancel,
                            video_cancel,
                            shared_clone,
                            repaint_clone,
                            on_ended_clone,
                            eq_state_clone,
                            eq_version_clone,
                        );
                    })
                    .ok();
            }
            EngineCmd::SetPaused(paused) => {
                if let Some(w) = &active {
                    w.pause_flag.store(paused, Ordering::Release);
                }
                if let Some(p) = &player_opt {
                    if paused {
                        p.pause();
                    } else {
                        p.play();
                    }
                }
                {
                    let mut snap = shared.lock().unwrap();
                    snap.playing = !paused;
                }
                notify_ui(&repaint);
            }
            EngineCmd::Seek(secs) => {
                if let Some(w) = &active {
                    let _ = w.seek_tx.send(secs);
                }
                {
                    let mut snap = shared.lock().unwrap();
                    snap.position_secs = secs;
                    snap.ended = false;
                }
                notify_ui(&repaint);
            }
            EngineCmd::SetVolume(v) => {
                volume = v;
                if let Some(p) = &player_opt {
                    p.set_volume(volume);
                }
            }
            EngineCmd::SetVideoEnabled(enabled) => {
                if !enabled {
                    if let Some(w) = &active {
                        w.video_cancel.store(true, Ordering::Release);
                    }
                    {
                        let mut snap = shared.lock().unwrap();
                        snap.video_active = false;
                        snap.latest_frame = None;
                    }
                    notify_ui(&repaint);
                }
            }
            EngineCmd::Stop => {
                if let Some(prev) = active.take() {
                    prev.cancel.store(true, Ordering::Release);
                    prev.video_cancel.store(true, Ordering::Release);
                }
                if let Some(p) = &player_opt {
                    p.clear();
                    p.pause();
                }
                {
                    let mut snap = shared.lock().unwrap();
                    snap.playing = false;
                    snap.loading = false;
                    snap.buffering = false;
                    snap.latest_frame = None;
                    snap.video_active = false;
                }
                notify_ui(&repaint);
            }
        }
    }
}

// ============================================================================
// Audio + Video Decode Session (Hardware-Sample-Locked Audio Clock + H.264)
// ============================================================================

struct AudioClock {
    epoch: AtomicU64,
    anchor_pts_us: AtomicU64,
    played_us: AtomicU64,
    anchored: AtomicBool,
}

impl AudioClock {
    fn new(start_secs: f64) -> Self {
        Self {
            epoch: AtomicU64::new(1),
            anchor_pts_us: AtomicU64::new((start_secs.max(0.0) * 1_000_000.0) as u64),
            played_us: AtomicU64::new(0),
            anchored: AtomicBool::new(false),
        }
    }

    fn reset(&self, media_secs: f64) -> u64 {
        let next_epoch = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        self.anchor_pts_us
            .store((media_secs.max(0.0) * 1_000_000.0) as u64, Ordering::Release);
        self.played_us.store(0, Ordering::Release);
        self.anchored.store(false, Ordering::Release);
        next_epoch
    }

    fn current_epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    fn anchor_first_packet(&self, pkt_secs: f64) {
        if !self.anchored.swap(true, Ordering::AcqRel) && pkt_secs.is_finite() && pkt_secs >= 0.0 {
            self.anchor_pts_us
                .store((pkt_secs * 1_000_000.0) as u64, Ordering::Release);
        }
    }

    fn add_played_us(&self, epoch: u64, delta_us: u64) {
        if delta_us > 0 && self.epoch.load(Ordering::Acquire) == epoch {
            self.played_us.fetch_add(delta_us, Ordering::Relaxed);
        }
    }

    fn current_secs(&self) -> f64 {
        let base = self.anchor_pts_us.load(Ordering::Acquire);
        let played = self.played_us.load(Ordering::Acquire);
        (base.saturating_add(played)) as f64 / 1_000_000.0
    }
}

/// Wraps a `SamplesBuffer` and advances `AudioClock` in lockstep with the actual samples
/// consumed by rodio's audio output mixer thread (auto-pauses on pause or buffer underrun).
struct TrackedSamples {
    inner: SamplesBuffer,
    clock: Arc<AudioClock>,
    epoch: u64,
    samples_per_sec: u64,
    pending_samples: u64,
    rem_num: u64,
}

impl TrackedSamples {
    fn new(inner: SamplesBuffer, clock: Arc<AudioClock>, epoch: u64, rate: u32, ch: u16) -> Self {
        Self {
            inner,
            clock,
            epoch,
            samples_per_sec: (rate as u64 * ch as u64).max(1),
            pending_samples: 0,
            rem_num: 0,
        }
    }

    #[inline]
    fn flush_played(&mut self) {
        if self.pending_samples > 0 {
            let num = self.pending_samples * 1_000_000 + self.rem_num;
            let us = num / self.samples_per_sec;
            self.rem_num = num % self.samples_per_sec;
            self.pending_samples = 0;
            self.clock.add_played_us(self.epoch, us);
        }
    }
}

impl Drop for TrackedSamples {
    fn drop(&mut self) {
        self.flush_played();
    }
}

impl Iterator for TrackedSamples {
    type Item = Sample;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let item = self.inner.next();
        if item.is_some() {
            self.pending_samples += 1;
            if self.pending_samples >= 256 {
                self.flush_played();
            }
        } else {
            self.flush_played();
        }
        item
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl Source for TrackedSamples {
    #[inline]
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }

    #[inline]
    fn channels(&self) -> ChannelCount {
        self.inner.channels()
    }

    #[inline]
    fn sample_rate(&self) -> SampleRate {
        self.inner.sample_rate()
    }

    #[inline]
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
}

struct ReadySignal {
    pair: Arc<(Mutex<bool>, Condvar)>,
}

impl ReadySignal {
    fn new() -> Self {
        Self {
            pair: Arc::new((Mutex::new(false), Condvar::new())),
        }
    }

    fn clone_signal(&self) -> Self {
        Self {
            pair: Arc::clone(&self.pair),
        }
    }

    fn signal(&self) {
        let (lock, cv) = &*self.pair;
        let mut ready = lock.lock().unwrap();
        if !*ready {
            *ready = true;
            cv.notify_all();
        }
    }

    fn wait_or_cancel(&self, cancel: &AtomicBool, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let (lock, cv) = &*self.pair;
        let mut ready = lock.lock().unwrap();
        while !*ready && !cancel.load(Ordering::Acquire) {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let step = (deadline - now).min(Duration::from_millis(50));
            let (g, _) = cv.wait_timeout(ready, step).unwrap();
            ready = g;
        }
    }
}

struct ReadyGuard(ReadySignal);

impl ReadyGuard {
    fn signal(&self) {
        self.0.signal();
    }
}

impl Drop for ReadyGuard {
    fn drop(&mut self) {
        self.0.signal();
    }
}

fn select_avc_candidates(candidates: &[StreamInput]) -> Vec<StreamInput> {
    let mut avc: Vec<StreamInput> = candidates
        .iter()
        .filter(|c| c.mime.contains("avc1") || c.mime.contains("video/mp4"))
        .cloned()
        .collect();
    if avc.is_empty() {
        avc = candidates.to_vec();
    }
    avc
}

struct VideoCancelOnDrop(Arc<AtomicBool>);

impl Drop for VideoCancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn run_playback_session(
    req: PlayRequest,
    client: reqwest::blocking::Client,
    player: Option<Arc<Player>>,
    clock: Arc<AudioClock>,
    pause_flag: Arc<AtomicBool>,
    seek_rx: mpsc::Receiver<f64>,
    cancel: Arc<AtomicBool>,
    video_cancel: Arc<AtomicBool>,
    shared: Arc<Mutex<MediaSnapshot>>,
    repaint: Option<Arc<dyn Fn() + Send + Sync>>,
    on_ended: Option<Arc<dyn Fn(u64) + Send + Sync>>,
    eq_state: Arc<Mutex<EqSettings>>,
    eq_version: Arc<AtomicU64>,
) {
    let _video_cancel_guard = VideoCancelOnDrop(video_cancel.clone());
    let has_video = !req.video_candidates.is_empty() || !req.muxed_candidates.is_empty();

    // Build audio source candidates: prefer dedicated audio streams, fallback to muxed mp4 audio
    let mut audio_pool = req.audio_candidates.clone();
    for m in &req.muxed_candidates {
        audio_pool.push(m.clone());
    }

    let mut opened_audio: Option<(Box<dyn FormatReader>, u32, Option<TimeBase>, Option<f64>)> =
        None;
    let mut last_err = String::from("Stream audio tidak tersedia");

    for cand in &audio_pool {
        if cancel.load(Ordering::Acquire) {
            return;
        }
        match open_format_reader(&client, &cand.url, &cand.mime, cancel.clone()) {
            Ok(reader) => {
                if let Some(track) = reader
                    .tracks()
                    .iter()
                    .find(|t| t.codec_params.as_ref().is_some_and(|cp| cp.is_audio()))
                {
                    let track_id = track.id;
                    let tb = track.time_base;
                    let dur = track
                        .duration
                        .and_then(|d| tb.and_then(|t| t.calc_duration(d)))
                        .map(|t| t.as_secs_f64());
                    opened_audio = Some((reader, track_id, tb, dur));
                    break;
                } else {
                    last_err = "Track audio tidak ditemukan di container".to_string();
                }
            }
            Err(e) => {
                last_err = e;
            }
        }
    }

    let Some((mut audio_reader, audio_track_id, audio_tb, detected_dur)) = opened_audio else {
        let mut snap = shared.lock().unwrap();
        if snap.session_id == req.session_id {
            snap.loading = false;
            snap.playing = false;
            snap.error = Some(last_err);
        }
        notify_ui(&repaint);
        return;
    };

    let codec_params = match audio_reader
        .tracks()
        .iter()
        .find(|t| t.id == audio_track_id)
        .and_then(|t| t.codec_params.as_ref())
        .and_then(|cp| match cp {
            CodecParameters::Audio(a) => Some(a.clone()),
            _ => None,
        }) {
        Some(p) => p,
        None => {
            let mut snap = shared.lock().unwrap();
            if snap.session_id == req.session_id {
                snap.loading = false;
                snap.error = Some("Codec audio tidak didukung".to_string());
            }
            notify_ui(&repaint);
            return;
        }
    };

    let registry = build_codec_registry();
    let mut audio_decoder = match registry
        .make_audio_decoder(&codec_params, &AudioDecoderOptions::default())
    {
        Ok(d) => d,
        Err(e) => {
            let mut snap = shared.lock().unwrap();
            if snap.session_id == req.session_id {
                snap.loading = false;
                snap.error = Some(format!("Gagal membuat decoder audio: {e}"));
            }
            notify_ui(&repaint);
            return;
        }
    };

    if req.start_pos_secs > 0.05 {
        if let Some(secs_time) = f64_to_symphonia_time(req.start_pos_secs) {
            let _ = audio_reader.seek(
                SeekMode::Coarse,
                SeekTo::Time {
                    time: secs_time,
                    track_id: Some(audio_track_id),
                },
            );
            audio_decoder.reset();
        }
    }

    clock.reset(req.start_pos_secs);

    // Spawn companion H.264 video decoder thread when want_video is enabled
    let (vid_seek_tx, vid_seek_rx) = mpsc::channel::<f64>();
    let mut video_active = false;
    let mut video_ready_wait: Option<ReadySignal> = None;
    if req.want_video && has_video && !video_cancel.load(Ordering::Acquire) {
        let mut vid_pool = select_avc_candidates(&req.video_candidates);
        vid_pool.extend(select_avc_candidates(&req.muxed_candidates));
        if !vid_pool.is_empty() {
            video_active = true;
            let ready_sig = ReadySignal::new();
            let ready_worker = ready_sig.clone_signal();
            video_ready_wait = Some(ready_sig);
            let clock_v = clock.clone();
            let pause_v = pause_flag.clone();
            let cancel_v = cancel.clone();
            let video_cancel_v = video_cancel.clone();
            let shared_v = shared.clone();
            let repaint_v = repaint.clone();
            let start_pos = req.start_pos_secs;
            let session_id = req.session_id;
            let client_v = client.clone();

            std::thread::Builder::new()
                .name(format!("nada-video-{session_id}"))
                .spawn(move || {
                    run_video_worker(
                        session_id,
                        client_v,
                        vid_pool,
                        start_pos,
                        clock_v,
                        pause_v,
                        vid_seek_rx,
                        cancel_v,
                        video_cancel_v,
                        shared_v,
                        repaint_v,
                        ready_worker,
                    );
                })
                .ok();
        }
    }

    // Hold audio start until the first video frame is decoded so A/V start in sync
    if let Some(wait_sig) = video_ready_wait {
        wait_sig.wait_or_cancel(&cancel, Duration::from_secs(10));
        if cancel.load(Ordering::Acquire) {
            return;
        }
    }

    {
        let mut snap = shared.lock().unwrap();
        if snap.session_id == req.session_id {
            snap.loading = false;
            snap.playing = req.autoplay;
            snap.has_video = has_video;
            snap.video_active = video_active && !video_cancel.load(Ordering::Acquire);
            if let Some(d) = detected_dur {
                if d > 0.0 {
                    snap.duration_secs = d;
                }
            }
        }
    }
    notify_ui(&repaint);

    let mut interleaved: Vec<f32> = Vec::new();
    let mut last_ui_tick = Instant::now();
    let mut audio_eof = false;
    let mut eq_filters: Vec<FiveBandEq> = Vec::new();
    let mut eq_enabled = false;
    let mut eq_cached_version: u64 = u64::MAX;
    let mut eq_cached_rate: u32 = 0;
    let mut eq_cached_ch: u16 = 0;

    while !cancel.load(Ordering::Acquire) {
        // Process any pending seek requests (keep only the latest)
        let mut latest_seek: Option<f64> = None;
        while let Ok(target) = seek_rx.try_recv() {
            latest_seek = Some(target);
        }
        if let Some(target_secs) = latest_seek {
            if let Some(p) = &player {
                p.clear();
                if pause_flag.load(Ordering::Acquire) {
                    p.pause();
                } else {
                    p.play();
                }
            }
            if let Some(t) = f64_to_symphonia_time(target_secs) {
                let _ = audio_reader.seek(
                    SeekMode::Coarse,
                    SeekTo::Time {
                        time: t,
                        track_id: Some(audio_track_id),
                    },
                );
                audio_decoder.reset();
            }
            clock.reset(target_secs);
            audio_eof = false;
            eq_cached_version = u64::MAX;
            let _ = vid_seek_tx.send(target_secs);
            {
                let mut snap = shared.lock().unwrap();
                if snap.session_id == req.session_id {
                    snap.position_secs = target_secs;
                    snap.ended = false;
                }
            }
            notify_ui(&repaint);
        }

        let is_paused = pause_flag.load(Ordering::Acquire);
        let cur_pos = clock.current_secs();

        if last_ui_tick.elapsed() >= Duration::from_millis(120) {
            let mut snap = shared.lock().unwrap();
            if snap.session_id == req.session_id {
                snap.position_secs = cur_pos;
                snap.playing = !is_paused;
            }
            drop(snap);
            notify_ui(&repaint);
            last_ui_tick = Instant::now();
        }

        // Throttle decode queue so memory stays tiny (~8-12 chunks ahead, ~200ms)
        if let Some(p) = &player {
            if p.len() > 16 {
                std::thread::sleep(Duration::from_millis(15));
                continue;
            }
        } else if is_paused {
            std::thread::sleep(Duration::from_millis(30));
            continue;
        }

        if audio_eof {
            let drained = player.as_ref().map(|p| p.empty()).unwrap_or(true);
            if drained {
                let should_notify_ended = {
                    let mut snap = shared.lock().unwrap();
                    if snap.session_id == req.session_id {
                        snap.playing = false;
                        snap.ended = true;
                        true
                    } else {
                        false
                    }
                };
                notify_ui(&repaint);
                if should_notify_ended {
                    if let Some(cb) = &on_ended {
                        cb(req.session_id);
                    }
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
            continue;
        }

        match audio_reader.next_packet() {
            Ok(Some(packet)) => {
                if packet.track_id != audio_track_id {
                    continue;
                }
                if let Ok(decoded) = audio_decoder.decode(&packet) {
                    if let Some(pkt_secs) = audio_tb
                        .and_then(|tb| tb.calc_time(packet.pts))
                        .map(|t| t.as_secs_f64())
                    {
                        clock.anchor_first_packet(pkt_secs);
                    }
                    let rate = decoded.spec().rate();
                    let ch = decoded.spec().channels().count() as u16;
                    if rate > 0 && ch > 0 {
                        interleaved.clear();
                        decoded.copy_to_vec_interleaved(&mut interleaved);
                        if !interleaved.is_empty() {
                            let ver = eq_version.load(Ordering::Acquire);
                            if ver != eq_cached_version
                                || rate != eq_cached_rate
                                || ch != eq_cached_ch
                            {
                                let cfg = eq_state.lock().unwrap().clone();
                                eq_enabled =
                                    cfg.enabled && cfg.gains_db.iter().any(|&g| g.abs() > 0.01);
                                if eq_enabled {
                                    eq_filters = (0..ch as usize)
                                        .map(|_| FiveBandEq::new(rate as f32, cfg.gains_db))
                                        .collect();
                                } else {
                                    eq_filters.clear();
                                }
                                eq_cached_version = ver;
                                eq_cached_rate = rate;
                                eq_cached_ch = ch;
                            }
                            if eq_enabled && eq_filters.len() == ch as usize {
                                let ch_usize = ch as usize;
                                for (idx, sample) in interleaved.iter_mut().enumerate() {
                                    let c = idx % ch_usize;
                                    *sample = eq_filters[c].process(*sample).clamp(-1.0, 1.0);
                                }
                            }
                            let epoch = clock.current_epoch();
                            if let Some(p) = &player {
                                if let (Some(nz_ch), Some(nz_rate)) =
                                    (NonZero::new(ch), NonZero::new(rate))
                                {
                                    let buf = SamplesBuffer::new(
                                        nz_ch,
                                        nz_rate,
                                        std::mem::take(&mut interleaved),
                                    );
                                    let tracked = TrackedSamples::new(
                                        buf,
                                        clock.clone(),
                                        epoch,
                                        rate,
                                        ch,
                                    );
                                    p.append(tracked);
                                }
                            } else {
                                let dur_us = (interleaved.len() as u64 * 1_000_000)
                                    / (rate as u64 * ch as u64).max(1);
                                std::thread::sleep(Duration::from_micros(dur_us.min(50_000)));
                                clock.add_played_us(epoch, dur_us);
                            }
                        }
                    }
                }
            }
            Ok(None) => {
                audio_eof = true;
            }
            Err(SymphoniaError::IoError(err))
                if err.kind() == io::ErrorKind::UnexpectedEof =>
            {
                audio_eof = true;
            }
            Err(SymphoniaError::ResetRequired) => {
                audio_decoder.reset();
            }
            Err(_) => {
                audio_eof = true;
            }
        }
    }
}

fn run_video_worker(
    session_id: u64,
    client: reqwest::blocking::Client,
    candidates: Vec<StreamInput>,
    start_pos_secs: f64,
    clock: Arc<AudioClock>,
    pause_flag: Arc<AtomicBool>,
    seek_rx: mpsc::Receiver<f64>,
    cancel: Arc<AtomicBool>,
    video_cancel: Arc<AtomicBool>,
    shared: Arc<Mutex<MediaSnapshot>>,
    repaint: Option<Arc<dyn Fn() + Send + Sync>>,
    ready_sig: ReadySignal,
) {
    // Always unblock audio on early exit/error so audio never hangs
    let ready_guard = ReadyGuard(ready_sig);
    let mut first_frame_signaled = false;
    let mut opened: Option<(Box<dyn FormatReader>, u32, Option<TimeBase>, Vec<u8>)> = None;

    let is_cancelled = || cancel.load(Ordering::Acquire) || video_cancel.load(Ordering::Acquire);

    for cand in &candidates {
        if is_cancelled() {
            return;
        }
        let Ok(reader) = open_format_reader(&client, &cand.url, &cand.mime, video_cancel.clone()) else {
            continue;
        };
        let found = reader.tracks().iter().find_map(|t| {
            let Some(CodecParameters::Video(vp)) = &t.codec_params else {
                return None;
            };
            if vp.codec != CODEC_ID_H264 {
                return None;
            }
            let avcc = vp
                .extra_data
                .iter()
                .find(|ed| ed.id == VIDEO_EXTRA_DATA_ID_AVC_DECODER_CONFIG)
                .map(|ed| ed.data.to_vec())?;
            Some((t.id, t.time_base, avcc))
        });

        if let Some((track_id, tb, avcc)) = found {
            opened = Some((reader, track_id, tb, avcc));
            break;
        }
    }

    let Some((mut reader, track_id, time_base, avcc_bytes)) = opened else {
        let mut snap = shared.lock().unwrap();
        if snap.session_id == session_id {
            snap.video_active = false;
        }
        notify_ui(&repaint);
        return;
    };

    let Ok(avcc) = parse_avcc_config(&avcc_bytes) else {
        return;
    };
    let length_size = avcc.length_size;

    let mut h264: H264OrderedDecoder<f64> = H264OrderedDecoder::with_max_depth(6);
    let feed_sps_pps = |dec: &mut H264OrderedDecoder<f64>| {
        if let Ok(cfg) = parse_avcc_config(&avcc_bytes) {
            for sps in &cfg.sps_nals {
                let _ = dec.decode_nal_with_meta(sps, 0.0);
            }
            for pps in &cfg.pps_nals {
                let _ = dec.decode_nal_with_meta(pps, 0.0);
            }
        }
    };
    feed_sps_pps(&mut h264);

    if start_pos_secs > 0.05 {
        if let Some(t) = f64_to_symphonia_time(start_pos_secs) {
            let _ = reader.seek(
                SeekMode::Coarse,
                SeekTo::Time {
                    time: t,
                    track_id: Some(track_id),
                },
            );
        }
    }

    // Frames emitted by OrderedDecoder are already in exact display order with true per-frame PTS
    let mut frame_queue: VecDeque<(f64, H264Frame)> = VecDeque::new();
    let mut last_presented_pts: f64 = -1.0;
    let mut video_eof = false;
    let mut pending_seek: Option<f64> = None;

    while !is_cancelled() {
        while let Ok(t) = seek_rx.try_recv() {
            pending_seek = Some(t);
        }
        if let Some(target_secs) = pending_seek.take() {
            video_eof = false;
            frame_queue.clear();
            last_presented_pts = -1.0;
            h264 = H264OrderedDecoder::with_max_depth(6);
            feed_sps_pps(&mut h264);
            if let Some(t) = f64_to_symphonia_time(target_secs) {
                let _ = reader.seek(
                    SeekMode::Coarse,
                    SeekTo::Time {
                        time: t,
                        track_id: Some(track_id),
                    },
                );
            }
        }

        let paused = pause_flag.load(Ordering::Acquire);
        // Compensate ~45ms WASAPI hardware output buffer so video matches heard audio
        let audio_secs = (clock.current_secs() - 0.045).max(0.0);

        // Present ready frames in display order
        if let Some((next_pts, _)) = frame_queue.front() {
            let diff = *next_pts - audio_secs;
            if diff <= 0.020 {
                let (pts, yuv) = frame_queue.pop_front().unwrap();
                // Skip converting late frames if > 200ms behind master audio clock and more frames queued
                if diff >= -0.200 || frame_queue.is_empty() {
                    let (w, h, rgba) = yuv_frame_to_rgba(&yuv);
                    let vf = VideoRgbaFrame {
                        width: w,
                        height: h,
                        rgba: Arc::from(rgba),
                        pts_secs: pts,
                    };
                    if !is_cancelled() {
                        let mut snap = shared.lock().unwrap();
                        if snap.session_id == session_id && !is_cancelled() {
                            snap.latest_frame = Some(vf);
                        }
                    }
                    notify_ui(&repaint);
                }
                continue;
            } else if paused || frame_queue.len() >= 6 || video_eof {
                std::thread::sleep(Duration::from_millis((diff * 500.0).clamp(5.0, 25.0) as u64));
                continue;
            }
        } else if video_eof {
            match seek_rx.recv_timeout(Duration::from_millis(200)) {
                Ok(t) => pending_seek = Some(t),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            continue;
        } else if paused {
            std::thread::sleep(Duration::from_millis(25));
            continue;
        }

        // Decode next H.264 packet
        match reader.next_packet() {
            Ok(Some(packet)) => {
                if packet.track_id != track_id {
                    continue;
                }
                let pkt_secs = time_base
                    .and_then(|tb| tb.calc_time(packet.pts))
                    .map(|t| t.as_secs_f64())
                    .unwrap_or(audio_secs);

                let nals = parse_avcc(&packet.data, length_size);
                for nal in &nals {
                    if let Ok(emitted) = h264.decode_nal_with_meta(nal, pkt_secs) {
                        for (frame, raw_pts) in emitted {
                            // Keep display timestamps monotonic across B-frame DTS/PTS variance (~1-2 frames)
                            let pts = if last_presented_pts >= 0.0 && raw_pts < last_presented_pts {
                                last_presented_pts + 0.033
                            } else {
                                raw_pts
                            };
                            last_presented_pts = pts;

                            if !first_frame_signaled {
                                first_frame_signaled = true;
                                let (w, h, rgba) = yuv_frame_to_rgba(&frame);
                                if !is_cancelled() {
                                    let mut snap = shared.lock().unwrap();
                                    if snap.session_id == session_id && !is_cancelled() {
                                        snap.latest_frame = Some(VideoRgbaFrame {
                                            width: w,
                                            height: h,
                                            rgba: Arc::from(rgba),
                                            pts_secs: pts,
                                        });
                                    }
                                }
                                notify_ui(&repaint);
                                ready_guard.signal();
                            } else {
                                frame_queue.push_back((pts, frame));
                            }
                        }
                    }
                }
            }
            Ok(None) => {
                for (frame, pts) in h264.flush_with_meta() {
                    frame_queue.push_back((pts, frame));
                }
                video_eof = true;
            }
            Err(SymphoniaError::IoError(err))
                if err.kind() == io::ErrorKind::UnexpectedEof =>
            {
                for (frame, pts) in h264.flush_with_meta() {
                    frame_queue.push_back((pts, frame));
                }
                video_eof = true;
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(40));
            }
        }
    }
}

fn f64_to_symphonia_time(secs: f64) -> Option<Time> {
    let clamped = secs.max(0.0);
    let whole = clamped.floor() as i64;
    let nanos = ((clamped - clamped.floor()) * 1_000_000_000.0)
        .round()
        .clamp(0.0, 999_999_999.0) as u32;
    Time::try_new(whole, nanos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yuv420_to_rgba_converts_neutral_luma_and_chroma() {
        let w = 4u32;
        let h = 4u32;
        let frame = H264Frame {
            width: w,
            height: h,
            y: vec![128u8; (w * h) as usize],
            u: vec![128u8; ((w / 2) * (h / 2)) as usize],
            v: vec![128u8; ((w / 2) * (h / 2)) as usize],
            pic_order_cnt: 0,
            chroma_format: ChromaFormat::Yuv420,
            bit_depth: 8,
        };
        let (rw, rh, rgba) = yuv_frame_to_rgba(&frame);
        assert_eq!(rw, 4);
        assert_eq!(rh, 4);
        assert_eq!(rgba.len(), 64);
        // Neutral chroma (128,128) produces greyscale R == G == B
        assert_eq!(rgba[0], rgba[1]);
        assert_eq!(rgba[1], rgba[2]);
        assert_eq!(rgba[3], 255);
    }

    #[test]
    fn yuv420_to_rgba_handles_odd_width_and_short_plane_fallback() {
        let frame_odd = H264Frame {
            width: 5,
            height: 2,
            y: vec![100u8; 10],
            u: vec![128u8; 2], // cw = 2, cx in 0..=2 -> requires 3 samples!
            v: vec![128u8; 2],
            pic_order_cnt: 0,
            chroma_format: ChromaFormat::Yuv420,
            bit_depth: 8,
        };
        let (rw, rh, rgba_odd) = yuv_frame_to_rgba(&frame_odd);
        assert_eq!((rw, rh), (5, 2));
        assert_eq!(rgba_odd.len(), 40);

        let frame_exact_odd = H264Frame {
            width: 5,
            height: 2,
            y: vec![128u8; 10],
            u: vec![128u8; 3],
            v: vec![128u8; 3],
            pic_order_cnt: 0,
            chroma_format: ChromaFormat::Yuv420,
            bit_depth: 8,
        };
        let (_, _, rgba_exact) = yuv_frame_to_rgba(&frame_exact_odd);
        assert_eq!(rgba_exact.len(), 40);
        assert_eq!(rgba_exact[16], rgba_exact[17]);
        assert_eq!(rgba_exact[19], 255);
    }

    #[test]
    fn parse_content_range_total_extracts_size() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::CONTENT_RANGE,
            "bytes 0-262143/4194304".parse().unwrap(),
        );
        assert_eq!(parse_total_from_headers(&headers), Some(4_194_304));
    }
}
