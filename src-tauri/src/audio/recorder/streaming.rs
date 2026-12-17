use super::{pcm16, Arc, AudioRecorder, StdMutex, FOUNDRY_RATE};

// A cursor over the same capture used for the waveform. Only one bounded chunk
// is in flight; the audio callback never waits on the network.
pub(crate) struct StreamingAudio {
    buffer: Arc<StdMutex<Vec<f32>>>,
    rate: Arc<StdMutex<u32>>,
    channels: Arc<StdMutex<u16>>,
    offset: usize,
    samples: Vec<f32>,
}

pub(super) fn capture_limit(rate: usize, channels: usize) -> usize {
    // Allow 30 seconds for network setup plus two seconds of waveform history.
    32 * rate * channels
}

impl AudioRecorder {
    pub(crate) fn finish_stream(&mut self) -> Result<(), String> {
        let stopped = self.finish_recording_thread();
        let buffer = std::mem::take(&mut self.buffer);
        stopped?;
        let rate = *self
            .source_sample_rate
            .lock()
            .map_err(|_| "Missing sample rate")? as usize;
        let channels = *self
            .source_channels
            .lock()
            .map_err(|_| "Missing channel count")? as usize;
        if buffer.lock().map_err(|_| "Audio capture failed")?.len() < rate * channels / 2 {
            return Err(
                "Recording too short. Please hold the key for at least 0.5 seconds.".into(),
            );
        }
        Ok(())
    }

    pub(crate) fn streaming_audio(&self) -> StreamingAudio {
        StreamingAudio {
            buffer: self.buffer.clone(),
            rate: self.source_sample_rate.clone(),
            channels: self.source_channels.clone(),
            offset: 0,
            samples: Vec::new(),
        }
    }
}

impl StreamingAudio {
    pub(crate) fn next_chunk(&mut self, finished: bool) -> Result<Option<Vec<u8>>, String> {
        let mut data = self.buffer.lock().map_err(|_| "Audio capture failed")?;
        let channels = *self.channels.lock().map_err(|_| "Missing channel count")? as usize;
        let rate = *self.rate.lock().map_err(|_| "Missing sample rate")? as usize;
        let frames = self.offset + data.len() / channels;
        let target = FOUNDRY_RATE as usize;
        let available = frames * target / rate;
        if available < target / 2 {
            return if finished {
                Err("Recording too short. Please hold the key for at least 0.5 seconds.".into())
            } else {
                Ok(None)
            };
        }
        let start = self.samples.len();
        if data.len() >= capture_limit(rate, channels) || available > start + 30 * target {
            return Err("Foundry audio upload fell more than 30 seconds behind.".into());
        }
        let end = available.min(start + target / 10);
        // Keep the fractional phase across callbacks. Include one look-ahead
        // frame for interpolation, padding only after the final callback.
        let first = start * rate / target;
        let last = (end * rate / target + 2).min(frames);
        let raw = data[(first - self.offset) * channels..(last - self.offset) * channels].to_vec();
        if first >= self.offset + 2 * rate {
            // Retain at least one second for the live level meter and duration check.
            let discard = first - self.offset - rate;
            data.drain(..discard * channels);
            self.offset += discard;
        }
        drop(data);
        let mono = |frame: usize| {
            let offset = (frame - first) * channels;
            raw[offset..offset + channels].iter().sum::<f32>() / channels as f32
        };
        let mut bytes = Vec::with_capacity((end - start) * 2);
        for index in start..end {
            let frame = index * rate / target;
            let fraction = (index * rate % target) as f32 / target as f32;
            if frame + 1 == frames && fraction != 0.0 && !finished {
                break;
            }
            let sample =
                mono(frame) * (1.0 - fraction) + mono((frame + 1).min(frames - 1)) * fraction;
            self.samples.push(sample);
            bytes.extend_from_slice(&pcm16(sample).to_le_bytes());
        }
        Ok((!bytes.is_empty()).then_some(bytes))
    }

    pub(crate) fn into_samples(self) -> Vec<f32> {
        self.samples
    }

    #[cfg(test)]
    pub(crate) fn synthetic() -> Self {
        let audio = AudioRecorder::new_dummy().streaming_audio();
        *audio.rate.lock().unwrap() = FOUNDRY_RATE;
        audio
    }

    #[cfg(test)]
    pub(crate) fn source(&self) -> Arc<StdMutex<Vec<f32>>> {
        self.buffer.clone()
    }

    #[cfg(test)]
    pub(crate) fn push(&self, data: &[f32]) {
        self.buffer.lock().unwrap().extend_from_slice(data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::recorder::samples_to_wav;

    #[test]
    fn arbitrary_callback_boundaries_preserve_stereo_phase_and_wav_tail() {
        for rate in [16000, 44100, 48000] {
            let recorder = AudioRecorder::new_dummy();
            *recorder.source_sample_rate.lock().unwrap() = rate;
            *recorder.source_channels.lock().unwrap() = 2;
            let mut audio = recorder.streaming_audio();
            let mut sent = Vec::new();
            let frames = 4 * rate as usize + 7;
            let source: Vec<f32> = (0..frames)
                .flat_map(|i| [i as f32 / frames as f32, 0.0])
                .collect();
            for chunk in source.chunks(1235) {
                audio.push(chunk);
                while let Some(bytes) = audio.next_chunk(false).unwrap() {
                    assert!(bytes.len() <= 4800);
                    sent.extend(bytes);
                }
            }
            assert!(!sent.is_empty());
            assert!(audio.buffer.lock().unwrap().len() < 5 * rate as usize);
            while let Some(bytes) = audio.next_chunk(true).unwrap() {
                sent.extend(bytes);
            }
            let samples = audio.into_samples();
            assert_eq!(samples.len(), frames * 24000 / rate as usize);
            for (i, sample) in samples.iter().enumerate() {
                let position = (i as f64 * rate as f64 / 24000.0).min((frames - 1) as f64);
                assert!((*sample - position as f32 / frames as f32 / 2.0).abs() < 1e-6);
            }
            let wav = samples_to_wav(&samples, FOUNDRY_RATE).unwrap();
            let reader = hound::WavReader::new(wav.as_slice()).unwrap();
            assert_eq!(reader.into_inner(), sent);
        }
    }

    #[test]
    fn release_before_connection_keeps_the_final_buffer_isolated() {
        let mut recorder = AudioRecorder::new_dummy();
        let mut first = recorder.streaming_audio();
        first.push(&[0.25; 8000]);
        recorder.finish_stream().unwrap();
        let next = recorder.streaming_audio();
        next.push(&[0.5; 300]);
        assert!(recorder.finish_stream().unwrap_err().contains("short"));
        while first.next_chunk(true).unwrap().is_some() {}
        assert_eq!(first.into_samples(), vec![0.25; 12000]);
    }

    #[test]
    fn short_release_and_backlog_never_send_truncated_audio() {
        let mut audio = AudioRecorder::new_dummy().streaming_audio();
        audio.push(&[0.25; 7999]);
        assert!(audio.next_chunk(false).unwrap().is_none());
        assert!(audio.next_chunk(true).unwrap_err().contains("short"));
        audio.push(&vec![0.0; 16000 * 30]);
        assert!(audio.next_chunk(false).unwrap_err().contains("behind"));
    }
}
