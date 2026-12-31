//! Plays a song at any speed, following a [`Clock`].
//!
//! Speed changes use WSOLA: the song is played in short pieces taken from where the clock says,
//! nudged a little so that each one continues the waveform of the previous one. At normal speed the
//! pieces are contiguous and the sound is untouched.

use crate::clock::Clock;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::Instant;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::TrackType;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;

/// A decoded song in stereo. Samples are 16-bit to halve the memory it takes.
pub struct Song {
    samples: Vec<[i16; 2]>,
    rate: f64,
}

impl Song {
    pub fn decode(path: &Path) -> Result<Song, String> {
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(extension);
        }
        let mut format = symphonia::default::get_probe()
            .probe(&hint, stream, Default::default(), Default::default())
            .map_err(|e| e.to_string())?;
        let track = format.default_track(TrackType::Audio).ok_or("no audio track")?;
        let parameters = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or("unknown audio format")?;
        let mut decoder = symphonia::default::get_codecs()
            .make_audio_decoder(parameters, &AudioDecoderOptions::default())
            .map_err(|e| e.to_string())?;
        let track = track.id;

        let mut song = Song { samples: Vec::new(), rate: 44100.0 };
        let mut packet_samples: Vec<i16> = Vec::new();
        while let Ok(Some(packet)) = format.next_packet() {
            if packet.track_id != track {
                continue;
            }
            match decoder.decode(&packet) {
                Ok(audio) => {
                    song.rate = audio.spec().rate() as f64;
                    let channels = audio.num_planes().max(1);
                    audio.copy_to_vec_interleaved(&mut packet_samples);
                    song.samples.extend(packet_samples.chunks_exact(channels).map(|f| [f[0], f[1.min(channels - 1)]]));
                }
                // Skip damaged packets instead of losing the rest of the song.
                Err(Error::IoError(_) | Error::DecodeError(_)) => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        if song.samples.is_empty() { Err("the song is empty".into()) } else { Ok(song) }
    }

    /// Interpolated sample at a fractional frame, silent outside of the song.
    fn at(&self, position: f64) -> [f32; 2] {
        let index = position.floor();
        let t = (position - index) as f32;
        let get = |i: f64| -> [f32; 2] {
            let frame = if i < 0.0 { None } else { self.samples.get(i as usize) };
            frame.map_or([0.0; 2], |s| s.map(|v| v as f32 / 32768.0))
        };
        let (a, b) = (get(index), get(index + 1.0));
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    }

    fn mono(&self, position: f64) -> f32 {
        let [l, r] = self.at(position);
        l + r
    }
}

/// Seconds between chances to move to another part of the song.
const PIECE: f64 = 0.060;
const OVERLAP: f64 = 0.012;
/// How far to look for a matching waveform.
const SEARCH: f64 = 0.014;
/// Playback may drift this many seconds from the clock before it is corrected.
const TOLERANCE: f64 = 0.012;

struct Stretcher {
    song: Arc<Song>,
    out_rate: f64,
    /// Next song frame to play.
    position: f64,
    /// Frames of the previous piece still fading out, and where they are read from.
    fading: Option<(f64, usize)>,
    until_next: usize,
    gain: f32,
}

impl Stretcher {
    fn new(song: Arc<Song>, out_rate: f64) -> Stretcher {
        Stretcher { song, out_rate, position: f64::NEG_INFINITY, fading: None, until_next: 0, gain: 0.0 }
    }

    fn overlap(&self) -> usize {
        (OVERLAP * self.out_rate) as usize
    }

    /// Fills `out`, whose first frame will be heard when the clock is at `target` milliseconds.
    fn fill(&mut self, out: &mut [[f32; 2]], target: f64, speed: f64, pitch: f64, volume: f32) {
        // Loudness is perceived roughly as the square of the amplitude.
        let wanted = volume * volume;
        let ramp = 1.0 / (0.008 * self.out_rate) as f32;
        let step = pitch * self.song.rate / self.out_rate;
        for (i, frame) in out.iter_mut().enumerate() {
            if self.until_next == 0 {
                let seconds = target / 1000.0 + i as f64 * speed / self.out_rate;
                self.next_piece(seconds * self.song.rate, step);
            }
            self.until_next -= 1;
            let mut value = self.song.at(self.position);
            self.position += step;
            if let Some((old, left)) = self.fading {
                let t = left as f32 / self.overlap() as f32;
                let before = self.song.at(old);
                value = [value[0] + (before[0] - value[0]) * t, value[1] + (before[1] - value[1]) * t];
                self.fading = (left > 1).then_some((old + step, left - 1));
            }
            self.gain += (wanted - self.gain).clamp(-ramp, ramp);
            *frame = value.map(|v| v * self.gain);
        }
    }

    fn next_piece(&mut self, target: f64, step: f64) {
        self.until_next = (PIECE * self.out_rate) as usize;
        let drift = (target - self.position).abs() / self.song.rate;
        if drift < TOLERANCE {
            return;
        }
        let old = self.position;
        // After a jump there is nothing to match.
        self.position = if drift < 0.5 { self.best_match(old, target, step) } else { target };
        if old.is_finite() {
            self.fading = Some((old, self.overlap()));
        }
    }

    /// Position near `target` whose waveform looks most like what comes after `old`.
    fn best_match(&self, old: f64, target: f64, step: f64) -> f64 {
        const SKIP: usize = 4;
        let length = self.overlap() / SKIP;
        let reference: Vec<f32> = (0..length).map(|i| self.song.mono(old + (i * SKIP) as f64 * step)).collect();
        let reach = (SEARCH * self.song.rate) as i64;
        let score = |offset: i64| {
            let (mut product, mut energy) = (0.0f32, 1e-6f32);
            for (i, r) in reference.iter().enumerate() {
                let v = self.song.mono(target + offset as f64 + (i * SKIP) as f64 * step);
                product += r * v;
                energy += v * v;
            }
            product / energy.sqrt()
        };
        let best = |offsets: &mut dyn Iterator<Item = i64>| {
            offsets.map(|o| (o, score(o))).max_by(|a, b| a.1.total_cmp(&b.1)).map_or(0, |b| b.0)
        };
        let rough = best(&mut (-reach..=reach).step_by(SKIP));
        target + best(&mut (rough - SKIP as i64 + 1..rough + SKIP as i64)) as f64
    }
}

/// Keeps the sound playing for as long as it exists.
pub struct Output {
    _stream: cpal::Stream,
    offset: Arc<AtomicI32>,
}

impl Output {
    /// `offset` delays the song by that many milliseconds.
    pub fn start(song: Song, clock: Clock, offset: i32) -> Result<Output, String> {
        let device = cpal::default_host().default_output_device().ok_or("there is no audio device")?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        let offset = Arc::new(AtomicI32::new(offset));
        let player = Player { song: Arc::new(song), clock, offset: offset.clone() };
        let stream = match config.sample_format() {
            SampleFormat::F32 => player.stream::<f32>(&device, config.into()),
            SampleFormat::I16 => player.stream::<i16>(&device, config.into()),
            SampleFormat::I32 => player.stream::<i32>(&device, config.into()),
            SampleFormat::U8 => player.stream::<u8>(&device, config.into()),
            SampleFormat::U16 => player.stream::<u16>(&device, config.into()),
            other => return Err(format!("the audio device uses an unsupported format ({other})")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Output { _stream: stream, offset })
    }

    pub fn set_offset(&self, offset: i32) {
        self.offset.store(offset, Ordering::Relaxed);
    }
}

struct Player {
    song: Arc<Song>,
    clock: Clock,
    offset: Arc<AtomicI32>,
}

impl Player {
    fn stream<T: SizedSample + FromSample<f32>>(
        self,
        device: &cpal::Device,
        config: cpal::StreamConfig,
    ) -> Result<cpal::Stream, cpal::Error> {
        let channels = config.channels as usize;
        let mut stretcher = Stretcher::new(self.song, config.sample_rate as f64);
        let mut buffer: Vec<[f32; 2]> = Vec::new();
        device.build_output_stream(
            config,
            move |out: &mut [T], info: &cpal::OutputCallbackInfo| {
                let state = self.clock.state();
                let times = info.timestamp();
                let latency = times.playback.duration_since(times.callback).as_secs_f64() * 1000.0;
                let offset = self.offset.load(Ordering::Relaxed) as f64;
                let target = state.position_at(Instant::now()) + latency * state.speed - offset * state.speed;
                let volume = if state.playing { state.volume } else { 0.0 };
                buffer.resize(out.len() / channels, [0.0; 2]);
                stretcher.fill(&mut buffer, target, state.speed, state.pitch, volume);
                for (frame, value) in out.chunks_exact_mut(channels).zip(&buffer) {
                    for (channel, sample) in frame.iter_mut().enumerate() {
                        let v = if channels == 1 {
                            (value[0] + value[1]) * 0.5
                        } else {
                            *value.get(channel).unwrap_or(&0.0)
                        };
                        *sample = T::from_sample(v);
                    }
                }
            },
            |error| eprintln!("audio: {error}"),
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frequency: f64) -> Arc<Song> {
        let value = |i: usize| ((i as f64 * frequency * std::f64::consts::TAU / 44100.0).sin() * 16000.0) as i16;
        Arc::new(Song { samples: (0..44100 * 4).map(|i| [value(i); 2]).collect(), rate: 44100.0 })
    }

    fn play(song: Arc<Song>, speed: f64, pitch: f64) -> Vec<f32> {
        let mut stretcher = Stretcher::new(song, 48000.0);
        let mut out = vec![[0.0; 2]; 48000];
        for (n, block) in out.chunks_mut(480).enumerate() {
            stretcher.fill(block, 500.0 + n as f64 * 10.0 * speed, speed, pitch, 1.0);
        }
        out.iter().map(|f| f[0]).collect()
    }

    fn frequency(samples: &[f32]) -> f64 {
        let crossings = samples.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        crossings as f64 * 48000.0 / samples.len() as f64
    }

    #[test]
    fn speed_keeps_the_pitch_unless_asked_to_shift_it() {
        for speed in [0.75, 1.0, 1.5] {
            let kept = frequency(&play(sine(440.0), speed, 1.0));
            assert!((kept - 440.0).abs() < 6.0, "{speed}: {kept}");
            let shifted = frequency(&play(sine(440.0), speed, speed));
            assert!((shifted - 440.0 * speed).abs() < 6.0, "{speed}: {shifted}");
        }
    }

    #[test]
    fn pieces_join_without_clicks() {
        let out = play(sine(440.0), 1.5, 1.0);
        let largest = out[4800..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        // The steepest step of the sine itself is about 0.028.
        assert!(largest < 0.045, "{largest}");
    }
}
