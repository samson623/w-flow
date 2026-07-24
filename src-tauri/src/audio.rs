use std::{
    fs::File,
    io::{BufReader, Read},
    path::{Path, PathBuf},
};

#[cfg(not(target_os = "macos"))]
use cpal::{
    SampleFormat, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
#[cfg(not(target_os = "macos"))]
use crossbeam_channel::{Receiver, Sender, bounded};
#[cfg(not(target_os = "macos"))]
use std::{
    io::{BufWriter, Write},
    sync::{Arc, Mutex},
    thread::JoinHandle,
};

#[cfg(target_os = "macos")]
use std::ffi::{CString, c_char, c_void};

use crate::error::{AppError, AppResult};

pub struct RecordingSession {
    #[cfg(target_os = "macos")]
    native_capture: Option<NativeAudioQueue>,
    #[cfg(not(target_os = "macos"))]
    stream: Option<Stream>,
    #[cfg(not(target_os = "macos"))]
    sender: Option<Sender<Vec<f32>>>,
    #[cfg(not(target_os = "macos"))]
    writer: Option<JoinHandle<AppResult<()>>>,
    source_path: PathBuf,
    device_name: String,
    source_sample_rate: u32,
    source_channels: u16,
    #[cfg(not(target_os = "macos"))]
    errors: Arc<Mutex<Vec<String>>>,
    #[cfg(not(target_os = "macos"))]
    dropped_blocks: Arc<std::sync::atomic::AtomicU64>,
}

#[cfg(target_os = "macos")]
struct NativeAudioQueue(*mut c_void);

#[cfg(target_os = "macos")]
unsafe impl Send for NativeAudioQueue {}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn voiceflow_audio_queue_start(
        path: *const c_char,
        error: *mut c_char,
        error_capacity: usize,
    ) -> *mut c_void;
    fn voiceflow_audio_queue_stop(
        capture: *mut c_void,
        error: *mut c_char,
        error_capacity: usize,
    ) -> i32;
}

#[cfg(target_os = "macos")]
fn native_error(buffer: &[c_char]) -> String {
    let bytes = buffer
        .iter()
        .take_while(|byte| **byte != 0)
        .map(|byte| *byte as u8)
        .collect::<Vec<_>>();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(target_os = "macos")]
impl NativeAudioQueue {
    fn start(path: &Path) -> AppResult<Self> {
        let path = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| AppError::Audio("capture path contains a NUL byte".into()))?;
        let mut error = [0 as c_char; 256];
        let capture =
            unsafe { voiceflow_audio_queue_start(path.as_ptr(), error.as_mut_ptr(), error.len()) };
        if capture.is_null() {
            let message = native_error(&error);
            return Err(AppError::Audio(if message.is_empty() {
                "native AudioQueue capture failed to start".into()
            } else {
                message
            }));
        }
        Ok(Self(capture))
    }

    fn stop(mut self) -> AppResult<()> {
        let mut error = [0 as c_char; 256];
        let result = unsafe { voiceflow_audio_queue_stop(self.0, error.as_mut_ptr(), error.len()) };
        self.0 = std::ptr::null_mut();
        if result != 0 {
            let message = native_error(&error);
            return Err(AppError::Audio(if message.is_empty() {
                format!("native AudioQueue capture failed to stop ({result})")
            } else {
                message
            }));
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
impl Drop for NativeAudioQueue {
    fn drop(&mut self) {
        if !self.0.is_null() {
            let mut error = [0 as c_char; 256];
            unsafe {
                voiceflow_audio_queue_stop(self.0, error.as_mut_ptr(), error.len());
            }
            self.0 = std::ptr::null_mut();
        }
    }
}

pub struct CapturedAudio {
    pub source_path: PathBuf,
    pub wav_path: PathBuf,
    pub samples: Vec<f32>,
    pub dropped_blocks: u64,
    pub diagnostics: AudioDiagnostics,
}

#[derive(Debug, Clone)]
pub struct AudioDiagnostics {
    pub device_name: String,
    pub source_sample_rate: u32,
    pub source_channels: u16,
    pub duration_seconds: f32,
    pub source_rms: f32,
    pub source_peak: f32,
    pub prepared_rms: f32,
    pub prepared_peak: f32,
    pub normalization_gain: f32,
}

#[cfg(not(target_os = "macos"))]
fn writer_thread(path: PathBuf, receiver: Receiver<Vec<f32>>) -> JoinHandle<AppResult<()>> {
    std::thread::spawn(move || {
        let mut writer = BufWriter::new(File::create(path)?);
        while let Ok(block) = receiver.recv() {
            for sample in block {
                writer.write_all(&sample.to_le_bytes())?;
            }
        }
        writer.flush()?;
        Ok(())
    })
}

#[cfg(any(test, not(target_os = "macos")))]
fn mono_f32(data: &[f32], channels: usize) -> Vec<f32> {
    data.chunks(channels)
        .map(|frame| frame.iter().copied().sum::<f32>() / frame.len() as f32)
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn mono_i16(data: &[i16], channels: usize) -> Vec<f32> {
    data.chunks(channels)
        .map(|frame| {
            frame
                .iter()
                .map(|sample| *sample as f32 / 32768.0)
                .sum::<f32>()
                / frame.len() as f32
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn mono_u16(data: &[u16], channels: usize) -> Vec<f32> {
    data.chunks(channels)
        .map(|frame| {
            frame
                .iter()
                .map(|sample| (*sample as f32 / 65535.0) * 2.0 - 1.0)
                .sum::<f32>()
                / frame.len() as f32
        })
        .collect()
}

fn signal_levels(samples: &[f32]) -> (f32, f32) {
    if samples.is_empty() {
        return (0.0, 0.0);
    }
    let sum_squares = samples
        .iter()
        .map(|sample| f64::from(*sample) * f64::from(*sample))
        .sum::<f64>();
    let rms = (sum_squares / samples.len() as f64).sqrt() as f32;
    let peak = samples
        .iter()
        .map(|sample| sample.abs())
        .fold(0.0_f32, f32::max);
    (rms, peak)
}

fn high_pass(source: &[f32], sample_rate: u32, cutoff_hz: f32) -> Vec<f32> {
    if source.is_empty() || cutoff_hz <= 0.0 {
        return source.to_vec();
    }
    let dt = 1.0 / sample_rate as f32;
    let rc = 1.0 / (2.0 * std::f32::consts::PI * cutoff_hz);
    let alpha = rc / (rc + dt);
    let mut output = Vec::with_capacity(source.len());
    let mut previous_input = source[0];
    let mut previous_output = 0.0_f32;
    output.push(0.0);
    for &sample in &source[1..] {
        let filtered = alpha * (previous_output + sample - previous_input);
        output.push(filtered);
        previous_input = sample;
        previous_output = filtered;
    }
    output
}

fn sinc(value: f64) -> f64 {
    if value.abs() < f64::EPSILON {
        1.0
    } else {
        let angle = std::f64::consts::PI * value;
        angle.sin() / angle
    }
}

fn resample_band_limited(source: &[f32], source_rate: u32, destination_rate: u32) -> Vec<f32> {
    if source_rate == destination_rate || source.is_empty() {
        return source.to_vec();
    }
    const HALF_TAPS: isize = 32;
    let output_len =
        ((source.len() as u64 * destination_rate as u64) / source_rate as u64) as usize;
    let ratio = source_rate as f64 / destination_rate as f64;
    let cutoff = (destination_rate as f64 / source_rate as f64).min(1.0) * 0.94;
    let mut output = Vec::with_capacity(output_len);
    for index in 0..output_len {
        let position = index as f64 * ratio;
        let center = position.floor() as isize;
        let mut weighted_sum = 0.0_f64;
        let mut weight_sum = 0.0_f64;
        for source_index in (center - HALF_TAPS + 1)..=(center + HALF_TAPS) {
            if source_index < 0 || source_index >= source.len() as isize {
                continue;
            }
            let distance = position - source_index as f64;
            let normalized_distance = distance / HALF_TAPS as f64;
            if normalized_distance.abs() > 1.0 {
                continue;
            }
            let window = 0.42
                + 0.5 * (std::f64::consts::PI * normalized_distance).cos()
                + 0.08 * (2.0 * std::f64::consts::PI * normalized_distance).cos();
            let weight = cutoff * sinc(distance * cutoff) * window;
            weighted_sum += f64::from(source[source_index as usize]) * weight;
            weight_sum += weight;
        }
        output.push(if weight_sum.abs() > f64::EPSILON {
            (weighted_sum / weight_sum) as f32
        } else {
            0.0
        });
    }
    output
}

fn active_window_rms(samples: &[f32], sample_rate: u32) -> f32 {
    let window_size = (sample_rate as usize / 50).max(1);
    let mut levels = samples
        .chunks(window_size)
        .filter(|window| window.len() == window_size)
        .map(|window| signal_levels(window).0)
        .collect::<Vec<_>>();
    if levels.is_empty() {
        return signal_levels(samples).0;
    }
    levels.sort_by(f32::total_cmp);
    levels[(levels.len() - 1) * 98 / 100]
}

fn normalize_speech(samples: &mut [f32], sample_rate: u32) -> f32 {
    let active_rms = active_window_rms(samples, sample_rate);
    if active_rms < 0.003 {
        return 1.0;
    }
    let gain = (0.08 / active_rms).clamp(1.0, 8.0);
    for sample in samples {
        *sample = (*sample * gain).clamp(-0.95, 0.95);
    }
    gain
}

fn prepare_for_whisper(source: &[f32], source_rate: u32) -> (Vec<f32>, f32) {
    let filtered = high_pass(source, source_rate, 80.0);
    let mut prepared = resample_band_limited(&filtered, source_rate, 16_000);
    let gain = normalize_speech(&mut prepared, 16_000);
    (prepared, gain)
}

#[cfg(not(target_os = "macos"))]
fn sample_format_rank(format: SampleFormat) -> u8 {
    match format {
        SampleFormat::F32 => 3,
        SampleFormat::I16 => 2,
        SampleFormat::U16 => 1,
        _ => 0,
    }
}

#[cfg(not(target_os = "macos"))]
fn select_input_config(device: &cpal::Device) -> AppResult<cpal::SupportedStreamConfig> {
    let preferred_rate = 48_000;
    let preferred = device
        .supported_input_configs()
        .map_err(|error| AppError::Audio(error.to_string()))?
        .filter(|range| {
            range.channels() == 1
                && range.min_sample_rate() <= preferred_rate
                && range.max_sample_rate() >= preferred_rate
        })
        .max_by_key(|range| sample_format_rank(range.sample_format()))
        .map(|range| range.with_sample_rate(preferred_rate));
    match preferred {
        Some(config) => Ok(config),
        None => device
            .default_input_config()
            .map_err(|error| AppError::Audio(error.to_string())),
    }
}

impl RecordingSession {
    pub fn start(source_path: PathBuf) -> AppResult<Self> {
        if let Some(parent) = source_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        #[cfg(target_os = "macos")]
        {
            let native_capture = NativeAudioQueue::start(&source_path)?;
            Ok(Self {
                native_capture: Some(native_capture),
                source_path,
                device_name: "MacBook Air Microphone (native AudioQueue)".into(),
                source_sample_rate: 48_000,
                source_channels: 1,
            })
        }
        #[cfg(not(target_os = "macos"))]
        {
            let host = cpal::default_host();
            let device = host
                .default_input_device()
                .ok_or_else(|| AppError::Audio("no default microphone is available".into()))?;
            let device_name = device
                .description()
                .map(|description| description.name().to_owned())
                .unwrap_or_else(|_| "Default microphone".into());
            let supported = select_input_config(&device)?;
            let sample_format = supported.sample_format();
            let config: StreamConfig = supported.into();
            let source_sample_rate = config.sample_rate;
            let source_channels = config.channels;
            let channels = source_channels as usize;
            let (sender, receiver) = bounded::<Vec<f32>>(64);
            let writer = writer_thread(source_path.clone(), receiver);
            let errors = Arc::new(Mutex::new(Vec::new()));
            let dropped_blocks = Arc::new(std::sync::atomic::AtomicU64::new(0));
            let stream = match sample_format {
                SampleFormat::F32 => {
                    let data_sender = sender.clone();
                    let stream_drops = Arc::clone(&dropped_blocks);
                    let callback_errors = Arc::clone(&errors);
                    device.build_input_stream(
                        config,
                        move |data: &[f32], _| {
                            if data_sender.try_send(mono_f32(data, channels)).is_err() {
                                stream_drops.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            }
                        },
                        move |error: cpal::Error| {
                            callback_errors.lock().unwrap().push(error.to_string());
                        },
                        None,
                    )
                }
                SampleFormat::I16 => {
                    let data_sender = sender.clone();
                    let stream_drops = Arc::clone(&dropped_blocks);
                    let callback_errors = Arc::clone(&errors);
                    device.build_input_stream(
                        config,
                        move |data: &[i16], _| {
                            if data_sender.try_send(mono_i16(data, channels)).is_err() {
                                stream_drops.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            }
                        },
                        move |error: cpal::Error| {
                            callback_errors.lock().unwrap().push(error.to_string());
                        },
                        None,
                    )
                }
                SampleFormat::U16 => {
                    let data_sender = sender.clone();
                    let stream_drops = Arc::clone(&dropped_blocks);
                    let callback_errors = Arc::clone(&errors);
                    device.build_input_stream(
                        config,
                        move |data: &[u16], _| {
                            if data_sender.try_send(mono_u16(data, channels)).is_err() {
                                stream_drops.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            }
                        },
                        move |error: cpal::Error| {
                            callback_errors.lock().unwrap().push(error.to_string());
                        },
                        None,
                    )
                }
                other => {
                    return Err(AppError::Audio(format!(
                        "unsupported microphone sample format: {other:?}"
                    )));
                }
            }
            .map_err(|error| AppError::Audio(error.to_string()))?;
            stream
                .play()
                .map_err(|error| AppError::Audio(error.to_string()))?;
            Ok(Self {
                stream: Some(stream),
                sender: Some(sender),
                writer: Some(writer),
                source_path,
                device_name,
                source_sample_rate,
                source_channels,
                errors,
                dropped_blocks,
            })
        }
    }

    pub fn stop(mut self) -> AppResult<CapturedAudio> {
        #[cfg(target_os = "macos")]
        let (source_samples, dropped_blocks) = {
            self.native_capture
                .take()
                .ok_or_else(|| AppError::Audio("native capture session was missing".into()))?
                .stop()?;
            (read_i16_pcm(&self.source_path)?, 0)
        };
        #[cfg(not(target_os = "macos"))]
        let (source_samples, dropped_blocks) = {
            drop(self.stream.take());
            drop(self.sender.take());
            self.writer
                .take()
                .ok_or_else(|| AppError::Audio("capture writer was missing".into()))?
                .join()
                .map_err(|_| AppError::Audio("capture writer thread panicked".into()))??;
            if let Some(error) = self.errors.lock().unwrap().first() {
                return Err(AppError::Audio(format!(
                    "microphone stream failed: {error}"
                )));
            }
            (
                read_f32_pcm(&self.source_path)?,
                self.dropped_blocks
                    .load(std::sync::atomic::Ordering::Relaxed),
            )
        };
        if source_samples.is_empty() {
            return Err(AppError::Audio(
                "the recording contains no audio samples".into(),
            ));
        }
        let (source_rms, source_peak) = signal_levels(&source_samples);
        let duration_seconds = source_samples.len() as f32 / self.source_sample_rate as f32;
        let (samples, normalization_gain) =
            prepare_for_whisper(&source_samples, self.source_sample_rate);
        let (prepared_rms, prepared_peak) = signal_levels(&samples);
        let wav_path = self.source_path.with_extension("wav");
        write_wav(&wav_path, &samples)?;
        Ok(CapturedAudio {
            source_path: self.source_path,
            wav_path,
            samples,
            dropped_blocks,
            diagnostics: AudioDiagnostics {
                device_name: self.device_name,
                source_sample_rate: self.source_sample_rate,
                source_channels: self.source_channels,
                duration_seconds,
                source_rms,
                source_peak,
                prepared_rms,
                prepared_peak,
                normalization_gain,
            },
        })
    }
}

#[cfg(any(test, not(target_os = "macos")))]
fn read_f32_pcm(path: &Path) -> AppResult<Vec<f32>> {
    let mut reader = BufReader::new(File::open(path)?);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    if bytes.len() % 4 != 0 {
        return Err(AppError::Audio("capture artifact is truncated".into()));
    }
    Ok(bytes
        .chunks_exact(4)
        .map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap()))
        .collect())
}

#[cfg(target_os = "macos")]
fn read_i16_pcm(path: &Path) -> AppResult<Vec<f32>> {
    let mut reader = BufReader::new(File::open(path)?);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    if bytes.len() % 2 != 0 {
        return Err(AppError::Audio(
            "native capture artifact is truncated".into(),
        ));
    }
    Ok(bytes
        .chunks_exact(2)
        .map(|bytes| i16::from_le_bytes(bytes.try_into().unwrap()) as f32 / 32768.0)
        .collect())
}

fn write_wav(path: &Path, samples: &[f32]) -> AppResult<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer =
        hound::WavWriter::create(path, spec).map_err(|error| AppError::Audio(error.to_string()))?;
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        writer
            .write_sample(value)
            .map_err(|error| AppError::Audio(error.to_string()))?;
    }
    writer
        .finalize()
        .map_err(|error| AppError::Audio(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcription::WhisperTranscriber;

    fn sine(sample_rate: u32, frequency: f32, duration_seconds: f32, amplitude: f32) -> Vec<f32> {
        let sample_count = (sample_rate as f32 * duration_seconds) as usize;
        (0..sample_count)
            .map(|index| {
                let phase =
                    2.0 * std::f32::consts::PI * frequency * index as f32 / sample_rate as f32;
                phase.sin() * amplitude
            })
            .collect()
    }

    #[test]
    fn resampler_preserves_duration() {
        let input = sine(48_000, 1_000.0, 1.0, 0.5);
        let output = resample_band_limited(&input, 48_000, 16_000);
        assert_eq!(output.len(), 16_000);
        let (input_rms, _) = signal_levels(&input);
        let (output_rms, _) = signal_levels(&output);
        assert!((output_rms / input_rms - 1.0).abs() < 0.02);
    }

    #[test]
    fn resampler_attenuates_content_above_destination_nyquist() {
        let input = sine(48_000, 12_000.0, 1.0, 0.5);
        let output = resample_band_limited(&input, 48_000, 16_000);
        let (input_rms, _) = signal_levels(&input);
        let (output_rms, _) = signal_levels(&output[256..]);
        assert!(output_rms < input_rms * 0.03, "{input_rms} -> {output_rms}");
    }

    #[test]
    fn high_pass_reduces_rumble_without_removing_speech() {
        let rumble = sine(48_000, 20.0, 1.0, 0.5);
        let speech = sine(48_000, 1_000.0, 1.0, 0.5);
        let filtered_rumble = high_pass(&rumble, 48_000, 80.0);
        let filtered_speech = high_pass(&speech, 48_000, 80.0);
        let (rumble_rms, _) = signal_levels(&rumble[4_800..]);
        let (filtered_rumble_rms, _) = signal_levels(&filtered_rumble[4_800..]);
        let (speech_rms, _) = signal_levels(&speech[4_800..]);
        let (filtered_speech_rms, _) = signal_levels(&filtered_speech[4_800..]);
        assert!(filtered_rumble_rms < rumble_rms * 0.3);
        assert!(filtered_speech_rms > speech_rms * 0.95);
    }

    #[test]
    fn normalization_lifts_quiet_speech_without_clipping() {
        let mut quiet = sine(16_000, 1_000.0, 1.0, 0.01);
        quiet[500] = 0.9;
        let gain = normalize_speech(&mut quiet, 16_000);
        let (rms, peak) = signal_levels(&quiet);
        assert_eq!(gain, 8.0);
        assert!(rms > 0.05);
        assert!(peak <= 0.95);
    }

    #[test]
    fn stereo_downmixes_to_mono() {
        assert_eq!(mono_f32(&[1.0, -1.0, 0.5, 0.5], 2), vec![0.0, 0.5]);
    }

    #[test]
    #[ignore = "requires a real microphone and VOICEFLOW_TEST_CAPTURE_PATH"]
    fn captures_live_microphone_diagnostic() {
        let source_path = PathBuf::from(std::env::var("VOICEFLOW_TEST_CAPTURE_PATH").unwrap());
        let duration_seconds = std::env::var("VOICEFLOW_TEST_CAPTURE_SECONDS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(10);
        let _ = std::fs::remove_file(&source_path);
        let _ = std::fs::remove_file(source_path.with_extension("wav"));

        let session = RecordingSession::start(source_path).unwrap();
        println!("LIVE_CAPTURE_STARTED duration={duration_seconds}");
        std::thread::sleep(std::time::Duration::from_secs(duration_seconds));
        let captured = session.stop().unwrap();
        println!(
            "LIVE_CAPTURE_COMPLETE device={} rate={} channels={} duration={:.2} source_rms={:.6} source_peak={:.6} prepared_rms={:.6} prepared_peak={:.6} gain={:.3} dropped_blocks={} wav={}",
            captured.diagnostics.device_name,
            captured.diagnostics.source_sample_rate,
            captured.diagnostics.source_channels,
            captured.diagnostics.duration_seconds,
            captured.diagnostics.source_rms,
            captured.diagnostics.source_peak,
            captured.diagnostics.prepared_rms,
            captured.diagnostics.prepared_peak,
            captured.diagnostics.normalization_gain,
            captured.dropped_blocks,
            captured.wav_path.display(),
        );

        if let Ok(model_path) = std::env::var("VOICEFLOW_TEST_MODEL") {
            let transcript =
                WhisperTranscriber::transcribe(Path::new(&model_path), &captured.samples).unwrap();
            println!("LIVE_CAPTURE_TRANSCRIPT={transcript}");
        }
    }

    #[test]
    #[ignore = "requires VOICEFLOW_TEST_RECOVERY_PCM, VOICEFLOW_TEST_RECOVERY_SAMPLE_RATE, and VOICEFLOW_TEST_MODEL"]
    fn transcribes_recovery_pcm_fixture() {
        let pcm_path = std::env::var("VOICEFLOW_TEST_RECOVERY_PCM").unwrap();
        let source_rate = std::env::var("VOICEFLOW_TEST_RECOVERY_SAMPLE_RATE")
            .unwrap()
            .parse::<u32>()
            .unwrap();
        let model_path = std::env::var("VOICEFLOW_TEST_MODEL").unwrap();
        let samples = read_f32_pcm(Path::new(&pcm_path)).unwrap();
        let (source_rms, source_peak) = signal_levels(&samples);
        let (samples, gain) = prepare_for_whisper(&samples, source_rate);
        let (prepared_rms, prepared_peak) = signal_levels(&samples);
        println!(
            "RECOVERY_LEVELS=source_rms:{source_rms:.6},source_peak:{source_peak:.6},prepared_rms:{prepared_rms:.6},prepared_peak:{prepared_peak:.6},gain:{gain:.3}"
        );
        let result = WhisperTranscriber::transcribe(Path::new(&model_path), &samples);
        if std::env::var("VOICEFLOW_TEST_EXPECT_NON_SPEECH").as_deref() == Ok("1") {
            let error = result.expect_err("expected non-speech audio to be rejected");
            let message = error.to_string();
            println!("RECOVERY_GAIN={gain} RECOVERY_ERROR={message}");
            assert!(message.contains("only non-speech audio"));
            return;
        }
        let transcript = result.unwrap();
        println!("RECOVERY_GAIN={gain} RECOVERY_TRANSCRIPT={transcript}");

        if let Ok(expected_terms) = std::env::var("VOICEFLOW_TEST_EXPECTED_TERMS") {
            let normalized = transcript.to_lowercase().replace('-', " ");
            for term in expected_terms.split(',').map(str::trim) {
                assert!(
                    normalized.contains(term),
                    "missing {term:?} in {transcript:?}"
                );
            }
        }
    }
}
