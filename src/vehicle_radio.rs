//! Optional Windows audio output; radio selection and HUD metadata do not require a device.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rodio::{buffer::SamplesBuffer, Decoder, OutputStream, OutputStreamHandle, Sink, Source};

use crate::assets_loader::{asset_roots, read_bounded};

const RATE: u32 = 24_000;
const MAX_TRACK_BYTES: u64 = 24 * 1024 * 1024;
const MAX_TRACKS_PER_PROGRAM: usize = 64;
const MAX_DIR_ENTRIES: usize = 256;
const MAX_EFFECT_VOICES: usize = 8;
// -1 fades to silence and then holds the source position. 0 is a muted but running source.
const HOLD: f32 = -1.0;

struct Station {
    dir: &'static str,
    name: &'static str,
    fallback: &'static str,
}

const STATIONS: [Station; 4] = [
    Station { dir: "audio/radio/neon", name: "Neon FM", fallback: "Electric Avenue Lights" },
    Station { dir: "audio/radio/drive", name: "Drive 104", fallback: "Overpass" },
    Station { dir: "audio/radio/afterhours", name: "After Hours", fallback: "Last Train Home" },
    Station { dir: "audio/radio/horizon", name: "Horizon Radio", fallback: "Open Roads" },
];
const MENU: Station = Station { dir: "audio/menu", name: "FGA", fallback: "City at Dusk" };

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    Shot,
    Horn,
    Explosion,
    Step,
    Punch,
    Reload,
    Door,
    Hit,
    Pickup,
}

const EFFECTS: [Effect; 9] = [
    Effect::Shot, Effect::Horn, Effect::Explosion, Effect::Step, Effect::Punch,
    Effect::Reload, Effect::Door, Effect::Hit, Effect::Pickup,
];

pub struct AudioMixer {
    programs: [Program; STATIONS.len()],
    menu: Program,
    selected: usize,
    enabled: bool,
    in_car: bool,
    paused: bool,
    in_menu: bool,
    volumes: [f32; 3],
    engine_pitch: f32,
    engine: Option<Voice>,
    siren: Option<Voice>,
    effects: [Vec<f32>; 9],
    effect_files: [Option<PathBuf>; 9],
    active_effects: RefCell<Vec<Voice>>,
    // Drop sinks before dropping the device stream.
    output: Option<(OutputStream, OutputStreamHandle)>,
}

impl AudioMixer {
    pub fn new() -> Self {
        Self::with_output(&asset_roots(), OutputStream::try_default().ok())
    }

    fn with_output(roots: &[PathBuf], output: Option<(OutputStream, OutputStreamHandle)>) -> Self {
        let mut mixer = Self {
            programs: std::array::from_fn(|i| Program::new(roots, &STATIONS[i], i)),
            menu: Program::new(roots, &MENU, STATIONS.len()),
            selected: 0,
            enabled: true,
            in_car: false,
            paused: false,
            in_menu: false,
            volumes: [1.0; 3],
            engine_pitch: 0.8,
            engine: None,
            siren: None,
            effects: std::array::from_fn(|_| Vec::new()),
            effect_files: std::array::from_fn(|i| find_audio(roots, effect_stem(EFFECTS[i]))),
            active_effects: RefCell::new(Vec::new()),
            output,
        };
        if let Some((_, handle)) = &mixer.output {
            mixer.engine = loop_voice(handle, HOLD, find_audio(roots, "sfx/engine").as_deref(), engine_loop());
            mixer.siren = loop_voice(handle, HOLD, find_audio(roots, "sfx/siren").as_deref(), siren_loop());
            mixer.effects = EFFECTS.map(synthesize_effect);
        }
        mixer
    }

    /// `dt` is seconds, `speed` is world units/sec, and `siren` is an intensity (0 = off).
    /// Volumes are `[music, radio, sfx]`, each in 0..=1.
    pub fn update(&mut self, dt: f32, in_car: bool, paused: bool, speed: f32, siren: f32, volumes: [f32; 3]) {
        self.in_car = in_car;
        self.paused = paused;
        self.volumes = volumes.map(unit);
        let gameplay = !paused && !self.in_menu;
        let siren = if gameplay { unit(siren) } else { 0.0 };
        self.update_programs(siren);

        let sfx = self.volumes[2];
        let speed = if speed.is_finite() { (speed.abs() / 34.0).min(1.0) } else { 0.0 };
        let blend = 1.0 - (-10.0 * if dt.is_finite() { dt.clamp(0.0, 0.25) } else { 0.0 }).exp();
        self.engine_pitch += (0.8 + 1.7 * speed - self.engine_pitch) * blend;
        if let Some(voice) = &self.engine {
            voice.sink.set_speed(self.engine_pitch);
            voice.level(if gameplay && in_car { sfx * (0.075 + 0.105 * speed) } else { HOLD });
        }
        if let Some(voice) = &self.siren {
            voice.level(if siren > 0.0 { sfx * 0.18 * siren } else { HOLD });
        }
        self.active_effects.get_mut().retain(|voice| {
            voice.level(if gameplay { sfx * 0.23 } else { 0.0 });
            !voice.sink.empty()
        });
    }

    pub fn station(&self) -> Option<usize> {
        self.enabled.then_some(self.selected)
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.prepare_hud();
    }

    pub fn select_station(&mut self, station: usize) {
        if !self.programs.is_empty() {
            self.selected = station % self.programs.len();
            self.prepare_hud();
        }
    }

    /// Enable the separate menu-music bus. Call before `update` when switching game modes.
    pub fn set_menu(&mut self, active: bool) {
        self.in_menu = active;
    }

    /// Advance by signed station steps and turn the radio on. Zero is a no-op.
    pub fn cycle(&mut self, direction: i32) {
        if direction != 0 {
            let count = self.programs.len() as i32;
            self.selected = (self.selected + direction.rem_euclid(count) as usize) % self.programs.len();
            self.enabled = true;
            self.prepare_hud();
        }
    }

    pub fn toggle(&mut self) {
        self.enabled = !self.enabled;
        self.prepare_hud();
    }

    /// Returns `(station, file stem or synthesized title)` while tuned in a car.
    pub fn now_playing(&self) -> Option<(&'static str, &str)> {
        if !self.enabled || !self.in_car || self.in_menu {
            return None;
        }
        let program = &self.programs[self.selected];
        Some((program.station.name, program.title.as_deref().unwrap_or(program.station.fallback)))
    }

    pub fn play(&self, effect: Effect) {
        self.play_variant(effect, 1.0);
    }

    pub fn play_variant(&self, effect: Effect, speed: f32) {
        if self.paused || self.in_menu || self.volumes[2] == 0.0 {
            return;
        }
        let Some((_, handle)) = &self.output else { return };
        let mut voices = self.active_effects.borrow_mut();
        voices.retain(|voice| !voice.sink.empty());
        if voices.len() < MAX_EFFECT_VOICES {
            let index = effect as usize;
            let voice = if let Some(source) = self.effect_files[index].as_ref().and_then(|path| LocalTrack::open(path)) {
                Voice::new(handle, self.volumes[2] * 0.23, source)
            } else {
                Voice::new(handle, self.volumes[2] * 0.23, pcm(self.effects[index].clone()))
            };
            if let Some(voice) = voice {
                voice.sink.set_speed(if speed.is_finite() { speed.clamp(0.5, 2.0) } else { 1.0 });
                voices.push(voice);
            }
        }
    }

    fn prepare_hud(&mut self) {
        if self.enabled && self.in_car && !self.in_menu {
            let program = &mut self.programs[self.selected];
            if program.title.is_none() {
                program.start(self.output.as_ref().map(|(_, handle)| handle));
            }
        }
    }

    fn update_programs(&mut self, siren: f32) {
        self.prepare_hud();
        let handle = self.output.as_ref().map(|(_, handle)| handle);
        let radio = self.enabled && self.in_car && !self.paused && !self.in_menu;
        for (i, program) in self.programs.iter_mut().enumerate() {
            let active = radio && i == self.selected;
            program.update(handle, active, self.volumes[1] * (0.38 - 0.13 * siren));
        }
        self.menu.update(handle, self.in_menu, self.volumes[0] * 0.32);
    }
}

struct Program {
    station: &'static Station,
    style: usize,
    files: Vec<PathBuf>,
    next: usize,
    title: Option<String>,
    voice: Option<Voice>,
}

impl Program {
    fn new(roots: &[PathBuf], station: &'static Station, style: usize) -> Self {
        let mut files = Vec::new();
        for root in roots {
            let Ok(entries) = fs::read_dir(root.join(station.dir)) else { continue };
            let mut local: Vec<_> = entries.take(MAX_DIR_ENTRIES).filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| audio_extension(path).is_some())
                .collect();
            local.sort();
            files.extend(local.into_iter().take(MAX_TRACKS_PER_PROGRAM - files.len()));
        }
        Self { station, style, files, next: 0, title: None, voice: None }
    }

    fn start(&mut self, handle: Option<&OutputStreamHandle>) {
        while !self.files.is_empty() {
            let path = &self.files[self.next];
            if let Some(source) = LocalTrack::open(path) {
                self.title = path.file_stem().map(|s| s.to_string_lossy().into_owned());
                self.voice = handle.and_then(|handle| Voice::new(handle, HOLD, source));
                self.next = (self.next + 1) % self.files.len();
                return;
            }
            // Skip unusable entries on subsequent passes, too.
            self.files.remove(self.next);
            if self.next == self.files.len() {
                self.next = 0;
            }
        }
        self.title = Some(self.station.fallback.to_owned());
        self.voice = handle.and_then(|handle| {
            Voice::new(handle, HOLD, pcm(synthesize_music(self.style)).repeat_infinite())
        });
    }

    fn update(&mut self, handle: Option<&OutputStreamHandle>, active: bool, volume: f32) {
        if active && (self.title.is_none() || self.voice.as_ref().is_some_and(|v| v.sink.empty())) {
            self.start(handle);
        }
        if let Some(voice) = &self.voice {
            voice.level(if active { volume } else { HOLD });
        }
    }
}

#[derive(Clone, Copy)]
enum AudioFormat { Vorbis, Mp3 }

fn audio_extension(path: &Path) -> Option<AudioFormat> {
    let ext = path.extension()?.to_str()?;
    if ext.eq_ignore_ascii_case("ogg") {
        Some(AudioFormat::Vorbis)
    } else if ext.eq_ignore_ascii_case("mp3") {
        Some(AudioFormat::Mp3)
    } else {
        None
    }
}

fn effect_stem(effect: Effect) -> &'static str {
    match effect {
        Effect::Shot => "sfx/shot",
        Effect::Horn => "sfx/horn",
        Effect::Explosion => "sfx/explosion",
        Effect::Step => "sfx/step",
        Effect::Punch => "sfx/punch",
        Effect::Reload => "sfx/reload",
        Effect::Door => "sfx/door",
        Effect::Hit => "sfx/hit",
        Effect::Pickup => "sfx/pickup",
    }
}

fn find_audio(roots: &[PathBuf], stem: &str) -> Option<PathBuf> {
    for root in roots {
        for ext in ["ogg", "mp3"] {
            let path = root.join("audio").join(format!("{stem}.{ext}"));
            if LocalTrack::open(&path).is_some() {
                return Some(path);
            }
        }
    }
    None
}

fn valid_layout(channels: u16, rate: u32) -> bool {
    (1..=2).contains(&channels) && (8_000..=96_000).contains(&rate)
}

fn vorbis_layout(bytes: &[u8]) -> Option<(u16, u32)> {
    // Vorbis puts the identification packet first, after the Ogg page segment table.
    let start = 27 + usize::from(*bytes.get(26)?);
    let ident = bytes.get(start..start + 30)?;
    if !bytes.starts_with(b"OggS") || !ident.starts_with(b"\x01vorbis") {
        return None;
    }
    Some((u16::from(ident[11]), u32::from_le_bytes(ident[12..16].try_into().ok()?)))
}

struct LocalTrack {
    decoder: Decoder<Cursor<Vec<u8>>>,
    tail: VecDeque<i16>,
    channels: u16,
    rate: u32,
    edge: usize,
    played: usize,
    eof: bool,
}

impl LocalTrack {
    fn open(path: &Path) -> Option<Self> {
        let bytes = read_bounded(path, MAX_TRACK_BYTES)?;
        let format = audio_extension(path)?;
        if matches!(format, AudioFormat::Vorbis) {
            let (channels, rate) = vorbis_layout(&bytes)?;
            if !valid_layout(channels, rate) {
                return None;
            }
        }
        // Snapshotting the bounded file keeps decoder seek/re-probe independent of file edits.
        let reader = Cursor::new(bytes);
        let mut decoder = match format {
            AudioFormat::Vorbis => Decoder::new_vorbis(reader),
            AudioFormat::Mp3 => Decoder::new_mp3(reader),
        }.ok()?;
        let (channels, rate) = (decoder.channels(), decoder.sample_rate());
        if !valid_layout(channels, rate) {
            return None;
        }
        // Eight milliseconds of lookahead lets us de-click even an unexpected EOF.
        let edge = (rate as usize / 125) * channels as usize;
        let mut tail = VecDeque::with_capacity(edge);
        for _ in 0..edge {
            tail.push_back(decoder.next()?);
        }
        Some(Self { decoder, tail, channels, rate, edge, played: 0, eof: false })
    }
}

impl Iterator for LocalTrack {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let tail_len = self.tail.len();
        let sample = self.tail.pop_front()?;
        if !self.eof {
            match self.decoder.next() {
                Some(next) if self.decoder.channels() == self.channels && self.decoder.sample_rate() == self.rate => self.tail.push_back(next),
                _ => self.eof = true,
            }
        }
        let channels = self.channels as usize;
        let end = if self.eof { tail_len.saturating_sub(1) / channels } else { self.edge / channels };
        let fade = (self.played / channels).min(end) as f32 / (self.edge / channels) as f32;
        self.played = (self.played + 1).min(self.edge);
        Some(sample as f32 * (fade / 32_768.0))
    }
}

impl Source for LocalTrack {
    fn current_frame_len(&self) -> Option<usize> { None }
    fn channels(&self) -> u16 { self.channels }
    fn sample_rate(&self) -> u32 { self.rate }
    fn total_duration(&self) -> Option<Duration> { self.decoder.total_duration() }
}

struct Voice {
    sink: Sink,
    target: Arc<AtomicU32>,
}

impl Voice {
    fn new<S: Source<Item = f32> + Send + 'static>(handle: &OutputStreamHandle, level: f32, source: S) -> Option<Self> {
        let sink = Sink::try_new(handle).ok()?;
        let target = Arc::new(AtomicU32::new(level.to_bits()));
        sink.append(Fader {
            channels: source.channels(),
            channel: 0,
            rate: source.sample_rate(),
            source,
            target: Arc::clone(&target),
            gain: 0.0,
            held: false,
        });
        Some(Self { sink, target })
    }

    fn level(&self, level: f32) {
        self.target.store(level.to_bits(), Ordering::Relaxed);
    }
}

fn loop_voice(handle: &OutputStreamHandle, level: f32, file: Option<&Path>, fallback: Vec<f32>) -> Option<Voice> {
    if let Some(source) = file.and_then(LocalTrack::open) {
        Voice::new(handle, level, source.repeat_infinite())
    } else {
        Voice::new(handle, level, pcm(fallback).repeat_infinite())
    }
}

/// Change gain on the audio thread, once per PCM frame (both stereo channels share one gain).
/// A fully faded inactive voice produces silence without consuming its playlist or restarting.
struct Fader<S> {
    source: S,
    target: Arc<AtomicU32>,
    gain: f32,
    held: bool,
    channels: u16,
    channel: u16,
    rate: u32,
}

impl<S: Source<Item = f32>> Iterator for Fader<S> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.channel == 0 {
            let target = f32::from_bits(self.target.load(Ordering::Relaxed));
            let step = 2.4 / self.rate as f32;
            let delta = target.max(0.0) - self.gain;
            self.gain = if delta.abs() <= step { target.max(0.0) } else { self.gain + delta.signum() * step };
            self.held = target < 0.0 && self.gain == 0.0;
        }
        self.channel = (self.channel + 1) % self.channels;
        if self.held { Some(0.0) } else { self.source.next().map(|sample| sample * self.gain) }
    }
}

impl<S: Source<Item = f32>> Source for Fader<S> {
    fn current_frame_len(&self) -> Option<usize> { None }
    fn channels(&self) -> u16 { self.channels }
    fn sample_rate(&self) -> u32 { self.rate }
    fn total_duration(&self) -> Option<Duration> { None }
}

fn pcm(samples: Vec<f32>) -> SamplesBuffer<f32> {
    SamplesBuffer::new(1, RATE, samples)
}

fn unit(value: f32) -> f32 {
    if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
}

fn wave(cycles: f32) -> f32 {
    (TAU * cycles).sin()
}

fn noise(state: &mut u32) -> f32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    (*state >> 8) as f32 / 8_388_608.0 - 1.0
}

fn generate(seconds: f32, mut signal: impl FnMut(f32) -> f32) -> Vec<f32> {
    (0..(seconds * RATE as f32) as usize).map(|i| signal(i as f32 / RATE as f32)).collect()
}

fn engine_loop() -> Vec<f32> {
    generate(0.5, |t| 0.51 * wave(42.0 * t) + 0.21 * wave(84.0 * t) + 0.12 * wave(126.0 * t) * wave(14.0 * t))
}

fn siren_loop() -> Vec<f32> {
    // An integer number of carrier cycles and one modulation cycle per loop.
    generate(1.5, |t| {
        let p = 660.0 * t - 49.0 * wave(t / 1.5 + 0.25);
        0.68 * wave(p) + 0.12 * wave(2.0 * p)
    })
}

fn synthesize_effect(effect: Effect) -> Vec<f32> {
    let duration = match effect {
        Effect::Shot => 0.24, Effect::Horn => 0.42, Effect::Explosion => 1.1,
        Effect::Step => 0.12, Effect::Punch => 0.18, Effect::Reload => 0.24,
        Effect::Door => 0.2, Effect::Hit => 0.16, Effect::Pickup => 0.28,
    };
    let mut rng = 0x334f_73d1;
    let mut low = 0.0;
    generate(duration, |t| {
        let n = noise(&mut rng);
        low += 0.07 * (n - low);
        let envelope = unit(t / 0.004) * unit((duration - t) / 0.05);
        let sample = match effect {
            Effect::Shot => (0.63 * n + 0.37 * wave(155.0 * t / (1.0 + 8.0 * t))) * (-25.0 * t).exp(),
            Effect::Horn => 0.46 * wave(392.0 * t) + 0.30 * wave(493.88 * t) + 0.08 * wave(784.0 * t),
            Effect::Explosion => (0.80 * low + 0.18 * n + 0.45 * wave(87.0 * t / (1.0 + 1.7 * t))) * (-4.2 * t).exp(),
            Effect::Step => (0.48 * low + 0.2 * n + 0.17 * wave(74.0 * t)) * (-34.0 * t).exp(),
            Effect::Punch => (0.32 * low + 0.55 * wave(96.0 * t / (1.0 + 2.0 * t))) * (-23.0 * t).exp(),
            Effect::Reload => (0.2 * n * (t * 95.0).sin() + 0.28 * wave(1280.0 * t) * (-28.0 * t).exp()) * unit(t / 0.01) * unit((duration - t) / 0.04),
            Effect::Door => (0.24 * low + 0.14 * wave(180.0 * t / (1.0 + t))) * (-15.0 * t).exp(),
            Effect::Hit => (0.3 * low + 0.22 * n + 0.2 * wave(68.0 * t)) * (-18.0 * t).exp(),
            Effect::Pickup => (0.3 * wave(659.25 * t) + 0.24 * wave(987.77 * t)) * (-9.0 * t).exp() * unit(t / 0.012),
        };
        sample * envelope
    })
}

fn synthesize_music(style: usize) -> Vec<f32> {
    let (bpm, roots, melody, beat_strength) = match style {
        0 => (118.0, [0, -3, -5, -2], [0, 7, 12, 7, 3, 10, 7, 12], 1.0),
        1 => (143.0, [2, 2, -3, 0], [0, 0, 7, 12, 10, 7, 0, 3], 1.15),
        2 => (84.0, [-5, 0, -2, -7], [7, 10, 14, 10, 0, 3, 7, 5], 0.38),
        3 => (102.0, [5, 0, 2, -3], [0, 4, 7, 12, 9, 7, 4, 2], 0.68),
        _ => (76.0, [-3, 0, 2, -5], [12, 7, 4, 7, 9, 4, 2, 7], 0.12),
    };
    let beat = 60.0 / bpm;
    let duration = 16.0 * beat;
    let hz = |note: i32| 65.406 * 2.0_f32.powf(note as f32 / 12.0);
    let mut rng = 0x6ac4_79a9;
    generate(duration, |t| {
        let b = t / beat;
        let chord = b as usize / 4 % roots.len();
        let eighth = (b * 2.0) as usize;
        let root = roots[chord];
        let t8 = (b * 2.0).fract() * beat * 0.5;
        let t4 = b.fract() * beat;
        let attack = unit(t8 / 0.012);
        let bass_phase = hz(root) * t8;
        let bass = (wave(bass_phase) + 0.22 * wave(2.0 * bass_phase)) * (-7.0 * t8).exp();
        let lead_phase = hz(root + 24 + melody[eighth % melody.len()]) * t8;
        let lead = (wave(lead_phase) + if style < 2 { 0.24 * wave(3.0 * lead_phase) } else { 0.0 }) * (-10.0 * t8).exp();
        let step_end = unit((beat * 0.5 - t8) / 0.016);
        let kick = wave(58.0 * t4 + 1.4 * (1.0 - (-36.0 * t4).exp())) * (-19.0 * t4).exp();
        let hat = noise(&mut rng) * (-42.0 * t8).exp() * if eighth % 2 == 1 { 1.0 } else { 0.28 };
        let edge = unit(t / 0.023) * unit((duration - t) / 0.045);
        edge * ((bass * 0.22 + lead * 0.13) * attack * step_end + beat_strength * (0.16 * kick + 0.065 * hat * attack))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radio_hud_works_without_an_output_stream() {
        let mut mixer = AudioMixer::with_output(&[], None);
        assert_eq!(mixer.now_playing(), None);
        mixer.update(0.016, true, false, 0.0, 0.0, [1.0; 3]);
        assert_eq!(mixer.now_playing(), Some((STATIONS[0].name, STATIONS[0].fallback)));
        mixer.cycle(-1);
        assert_eq!(mixer.now_playing(), Some((STATIONS[3].name, STATIONS[3].fallback)));
        mixer.toggle();
        assert_eq!(mixer.now_playing(), None);
        mixer.cycle(1);
        assert_eq!(mixer.now_playing(), Some((STATIONS[0].name, STATIONS[0].fallback)));
        mixer.set_menu(true);
        assert_eq!(mixer.now_playing(), None);
        mixer.set_enabled(false);
        assert_eq!(mixer.station(), None);
        mixer.set_enabled(true);
        assert_eq!(mixer.station(), Some(0));
        mixer.play(Effect::Horn);
    }

    #[test]
    fn a_held_voice_does_not_advance_its_source() {
        let control = Arc::new(AtomicU32::new(HOLD.to_bits()));
        let mut fader = Fader {
            source: pcm(vec![0.5]), target: Arc::clone(&control), gain: 0.0,
            held: false, channels: 1, channel: 0, rate: RATE,
        };
        assert_eq!(fader.next(), Some(0.0));
        assert_eq!(fader.next(), Some(0.0));
        control.store(1.0_f32.to_bits(), Ordering::Relaxed);
        assert!(fader.next().is_some_and(|sample| sample > 0.0));
        assert_eq!(fader.next(), None);
    }
}
