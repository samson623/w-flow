use std::path::Path;

use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::error::{AppError, AppResult};

pub struct WhisperTranscriber;

const NON_SPEECH_LABELS: &[&str] = &[
    "background noise",
    "beeping",
    "blank_audio",
    "blank audio",
    "buzzing",
    "clapping",
    "clicking",
    "crowd murmuring",
    "inaudible",
    "muffled speaking",
    "music",
    "no speech",
    "noise",
    "silence",
    "side conversation",
    "unintelligible",
    "whistle blowing",
];

const NON_SPEECH_TERMS: &[&str] = &[
    "applause",
    "beep",
    "buzz",
    "clap",
    "click",
    "cough",
    "inaudible",
    "laugh",
    "murmur",
    "music",
    "noise",
    "silence",
    "speaking",
    "static",
    "unintelligible",
    "whistle",
    "wind",
];

fn is_non_speech_label(label: &str) -> bool {
    NON_SPEECH_LABELS.contains(&label) || NON_SPEECH_TERMS.iter().any(|term| label.contains(term))
}

fn has_spoken_content(transcript: &str) -> bool {
    let characters = transcript.chars().collect::<Vec<_>>();
    let mut remaining = String::new();
    let mut index = 0;
    while index < characters.len() {
        let (opening, closing) = match characters[index] {
            '[' => ('[', ']'),
            '(' => ('(', ')'),
            _ => {
                remaining.push(characters[index]);
                index += 1;
                continue;
            }
        };
        let Some(relative_end) = characters[index + 1..]
            .iter()
            .position(|character| *character == closing)
        else {
            remaining.push(opening);
            index += 1;
            continue;
        };
        let end = index + 1 + relative_end;
        let label = characters[index + 1..end]
            .iter()
            .collect::<String>()
            .trim()
            .to_lowercase();
        if is_non_speech_label(&label) {
            index = end + 1;
            continue;
        }
        remaining.extend(&characters[index..=end]);
        index = end + 1;
    }
    remaining.chars().any(char::is_alphanumeric)
}

impl WhisperTranscriber {
    pub fn transcribe(model_path: &Path, samples: &[f32]) -> AppResult<String> {
        if !model_path.is_file() {
            return Err(AppError::Transcription(format!(
                "local model is not installed: {}",
                model_path.display()
            )));
        }
        if samples.len() < 1_600 {
            return Err(AppError::Transcription("recording is too short".into()));
        }
        let context = WhisperContext::new_with_params(
            model_path
                .to_str()
                .ok_or_else(|| AppError::Transcription("model path is not valid UTF-8".into()))?,
            WhisperContextParameters::default(),
        )
        .map_err(|error| AppError::Transcription(error.to_string()))?;
        let mut state = context
            .create_state()
            .map_err(|error| AppError::Transcription(error.to_string()))?;
        let mut params = FullParams::new(SamplingStrategy::BeamSearch {
            beam_size: 5,
            patience: -1.0,
        });
        params.set_language(Some("en"));
        params.set_translate(false);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_no_timestamps(true);
        params.set_n_threads(
            std::thread::available_parallelism()
                .map(|value| value.get())
                .unwrap_or(4)
                .min(8) as i32,
        );
        state
            .full(params, samples)
            .map_err(|error| AppError::Transcription(error.to_string()))?;
        let transcript = state
            .as_iter()
            .map(|segment| segment.to_string())
            .collect::<Vec<_>>()
            .join("")
            .trim()
            .to_owned();
        if transcript.is_empty() {
            return Err(AppError::Transcription(
                "local transcription produced no text; the audio remains recoverable".into(),
            ));
        }
        if !has_spoken_content(&transcript) {
            return Err(AppError::Transcription(
                "local transcription contained only non-speech audio; the audio remains recoverable"
                    .into(),
            ));
        }
        Ok(transcript)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_speech_only_transcripts() {
        assert!(!has_spoken_content("[ Inaudible ]"));
        assert!(!has_spoken_content("(muffled speaking) (muffled speaking)"));
        assert!(!has_spoken_content("(beeping)"));
        assert!(!has_spoken_content("(crowd murmuring) (whistle blowing)"));
        assert!(!has_spoken_content("(buzzing) (clapping) (clicking)"));
        assert!(!has_spoken_content("[BLANK_AUDIO]"));
        assert!(!has_spoken_content("[SIDE CONVERSATION]"));
    }

    #[test]
    fn accepts_transcripts_with_spoken_content() {
        assert!(has_spoken_content("The amber lighthouse."));
        assert!(has_spoken_content("Hello (background noise) world"));
        assert!(has_spoken_content("Dictate [Action Item] literally"));
    }

    #[test]
    #[ignore = "requires VOICEFLOW_TEST_MODEL and VOICEFLOW_TEST_WAV fixture paths"]
    fn transcribes_real_local_audio_fixture() {
        let model = std::env::var("VOICEFLOW_TEST_MODEL").unwrap();
        let wav = std::env::var("VOICEFLOW_TEST_WAV").unwrap();
        let mut reader = hound::WavReader::open(wav).unwrap();
        let spec = reader.spec();
        assert_eq!(spec.channels, 1);
        assert_eq!(spec.sample_rate, 16_000);
        assert_eq!(spec.bits_per_sample, 16);
        let samples = reader
            .samples::<i16>()
            .map(|sample| sample.unwrap() as f32 / 32768.0)
            .collect::<Vec<_>>();
        let transcript = WhisperTranscriber::transcribe(Path::new(&model), &samples).unwrap();
        let normalized = transcript.to_lowercase().replace('-', " ");
        assert!(normalized.contains("voice flow"), "{transcript}");
        assert!(normalized.contains("audio"), "{transcript}");
    }
}
