//! Captura de áudio em tempo real (WASAPI dois canais) e VoiceGate local.

pub mod capture;
pub mod gate;
pub mod microphone;
pub mod recording;
pub mod sound_test;

pub use capture::{
    demux_chunks_to_channels, list_input_devices, list_output_devices, start_capture, AudioChunk,
    AudioDeviceInfo, CaptureConfig, CaptureHandle, HEADPHONE_LOOPBACK_NOTE,
};
pub use gate::{
    rms_pcm16, GateOutput, InputFormat, PcmResampler, SampleFormat, VoiceGate, VoiceGateConfig,
    BYTES_PER_SAMPLE, BYTES_PER_SECOND, CHUNK_BYTES, CHUNK_DURATION_MS, DEFAULT_HANGOVER_MS,
    DEFAULT_HYSTERESIS_RATIO, DEFAULT_OPEN_THRESHOLD, REALTIME_SAMPLE_RATE,
};
