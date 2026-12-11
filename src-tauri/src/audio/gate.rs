//! Conversão de PCM para 24 kHz mono PCM16, filtro passa-altas e VoiceGate com
//! histerese e hangover configurável (~600 ms).
//!
//! Silêncio não gera pacotes de saída — reduz o envio de áudio para a API Realtime
//! e o custo da reunião.

use std::collections::VecDeque;

use crate::error::{PautaError, PautaResult};

/// Taxa exigida pela OpenAI Realtime de transcrição (PCM16 mono little-endian).
pub const REALTIME_SAMPLE_RATE: u32 = 24_000;
/// Dois bytes por amostra (i16 little-endian).
pub const BYTES_PER_SAMPLE: usize = 2;
/// 48.000 bytes/s a 24 kHz mono PCM16.
pub const BYTES_PER_SECOND: usize = (REALTIME_SAMPLE_RATE as usize) * BYTES_PER_SAMPLE;
/// Duração nominal de cada bloco entregue ao consumidor (~100 ms).
pub const CHUNK_DURATION_MS: u64 = 100;
/// 4.800 bytes = 2.400 amostras = 100 ms a 24 kHz mono PCM16.
pub const CHUNK_BYTES: usize = (BYTES_PER_SECOND * CHUNK_DURATION_MS as usize) / 1000;

/// Limiar RMS padrão para abrir o portão de voz (fala humana típica acima do ruído de sala).
pub const DEFAULT_OPEN_THRESHOLD: f64 = 0.015;
/// Razão de histerese: o portão só fecha quando o RMS cai abaixo de `open * 0.60`.
pub const DEFAULT_HYSTERESIS_RATIO: f64 = 0.60;
/// Hangover padrão (~600 ms): mantém o portão aberto em pausas curtas entre palavras.
pub const DEFAULT_HANGOVER_MS: u64 = 600;
/// Pré-rolagem padrão (200 ms = 2 blocos de 100 ms) para não cortar o ataque da primeira sílaba.
pub const DEFAULT_PRE_ROLL_BYTES: usize = CHUNK_BYTES * 2;
/// Segmento máximo contínuo antes de sinalizar commit (12 s).
pub const DEFAULT_MAX_SEGMENT_BYTES: usize = 12 * BYTES_PER_SECOND;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleFormat {
    I16,
    I24,
    I32,
    F32,
}

impl SampleFormat {
    pub fn bytes_per_sample(&self) -> usize {
        match self {
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I32 | Self::F32 => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub block_align: usize,
    pub sample_format: SampleFormat,
}

impl InputFormat {
    pub fn validate(&self) -> PautaResult<()> {
        if self.sample_rate == 0 {
            return Err(PautaError::Config(
                "Taxa de amostragem do dispositivo de áudio é inválida (0 Hz).".into(),
            ));
        }
        if self.channels == 0 {
            return Err(PautaError::Config(
                "Número de canais do dispositivo de áudio é inválido (0).".into(),
            ));
        }
        let min_align = (self.channels as usize) * self.sample_format.bytes_per_sample();
        if self.block_align < min_align {
            return Err(PautaError::Config(format!(
                "Formato WASAPI inconsistente: block_align {} menor que {} bytes.",
                self.block_align, min_align
            )));
        }
        Ok(())
    }
}

/// Converte amostras nativas do dispositivo (N canais, I16/I24/I32/F32, qualquer taxa)
/// para PCM16 mono 24 kHz com filtro passa-altas (remoção de DC/zumbido grave) e
/// acumulador de blocos de ~100 ms (`CHUNK_BYTES`).
pub struct PcmResampler {
    input: InputFormat,
    phase: f64,
    acc_sum: f32,
    acc_count: u32,
    prev_in: f32,
    prev_hp: f32,
    pending: Vec<u8>,
}

impl PcmResampler {
    pub fn new(input: InputFormat) -> PautaResult<Self> {
        input.validate()?;
        Ok(Self {
            input,
            phase: 0.0,
            acc_sum: 0.0,
            acc_count: 0,
            prev_in: 0.0,
            prev_hp: 0.0,
            pending: Vec::with_capacity(CHUNK_BYTES * 2),
        })
    }

    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.acc_sum = 0.0;
        self.acc_count = 0;
        self.prev_in = 0.0;
        self.prev_hp = 0.0;
        self.pending.clear();
    }

    /// Converte bytes brutos no formato nativo diretamente para PCM16 mono 24 kHz.
    pub fn convert(&mut self, raw: &[u8]) -> Vec<u8> {
        let frame_bytes = self.input.block_align;
        if frame_bytes == 0 || raw.len() < frame_bytes {
            return Vec::new();
        }
        let frames = raw.len() / frame_bytes;
        let est_samples =
            ((frames as f64) * (REALTIME_SAMPLE_RATE as f64) / (self.input.sample_rate as f64))
                .ceil() as usize
                + 2;
        let mut out = Vec::with_capacity(est_samples * BYTES_PER_SAMPLE);

        let channels = self.input.channels as usize;
        let bps = self.input.sample_format.bytes_per_sample();
        let inv_channels = 1.0 / (channels as f32);
        let in_rate = self.input.sample_rate as f64;
        let out_rate = REALTIME_SAMPLE_RATE as f64;

        for frame_idx in 0..frames {
            let base = frame_idx * frame_bytes;
            let mut mono = 0.0f32;
            for ch in 0..channels {
                let start = base + ch * bps;
                let s = decode_sample(&raw[start..start + bps], self.input.sample_format);
                mono += s;
            }
            mono = if mono.is_finite() {
                mono * inv_channels
            } else {
                0.0
            };

            // Filtro passa-altas de 1ª ordem (remove offset DC e ruído sub-40 Hz).
            let hp = 0.99 * (self.prev_hp + mono - self.prev_in);
            self.prev_in = mono;
            self.prev_hp = if hp.is_finite() { hp } else { 0.0 };

            self.phase += out_rate;
            self.acc_sum += self.prev_hp;
            self.acc_count += 1;

            while self.phase >= in_rate {
                self.phase -= in_rate;
                let val = if self.acc_count > 0 {
                    self.acc_sum / (self.acc_count as f32)
                } else {
                    self.prev_hp
                };
                let sample_i16 = (val.clamp(-1.0, 1.0) * 32767.0).round() as i16;
                out.extend_from_slice(&sample_i16.to_le_bytes());
                self.acc_sum = 0.0;
                self.acc_count = 0;
            }
        }

        out
    }

    /// Converte os bytes brutos e retorna todos os blocos completos de 100 ms (`CHUNK_BYTES`).
    pub fn push_chunks(&mut self, raw: &[u8]) -> Vec<Vec<u8>> {
        let converted = self.convert(raw);
        if converted.is_empty() {
            return Vec::new();
        }
        self.pending.extend_from_slice(&converted);
        let mut chunks = Vec::new();
        while self.pending.len() >= CHUNK_BYTES {
            let chunk: Vec<u8> = self.pending.drain(..CHUNK_BYTES).collect();
            chunks.push(chunk);
        }
        chunks
    }

    /// Drena o resto pendente (< 100 ms) ao encerrar a captura, se houver amostras válidas.
    pub fn drain_remainder(&mut self) -> Option<Vec<u8>> {
        if self.pending.len() < BYTES_PER_SAMPLE {
            self.pending.clear();
            return None;
        }
        let even_len = self.pending.len() & !1;
        let out = self.pending.drain(..even_len).collect();
        self.pending.clear();
        Some(out)
    }
}

fn decode_sample(bytes: &[u8], fmt: SampleFormat) -> f32 {
    match fmt {
        SampleFormat::I16 => {
            let v = i16::from_le_bytes([bytes[0], bytes[1]]);
            (v as f32) / 32768.0
        }
        SampleFormat::I24 => {
            // Alinha 24 bits assinados para o topo de i32 e normaliza por 2^31.
            let v = ((bytes[0] as i32) << 8)
                | ((bytes[1] as i32) << 16)
                | ((bytes[2] as i32) << 24);
            (v as f32) / 2_147_483_648.0
        }
        SampleFormat::I32 => {
            let v = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            (v as f32) / 2_147_483_648.0
        }
        SampleFormat::F32 => {
            let v = f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
            if v.is_finite() { v } else { 0.0 }
        }
    }
}

/// Calcula o nível RMS normalizado (0.0 a 1.0) de um buffer PCM16 little-endian.
pub fn rms_pcm16(pcm: &[u8]) -> f64 {
    let samples = pcm.len() / BYTES_PER_SAMPLE;
    if samples == 0 {
        return 0.0;
    }
    let mut sum_sq = 0.0f64;
    for pair in pcm.chunks_exact(BYTES_PER_SAMPLE) {
        let s = i16::from_le_bytes([pair[0], pair[1]]) as f64 / 32768.0;
        sum_sq += s * s;
    }
    (sum_sq / (samples as f64)).sqrt()
}

#[derive(Debug, Clone)]
pub struct VoiceGateConfig {
    /// Limiar RMS mínimo para abrir o portão (entrada em estado de fala).
    pub open_threshold: f64,
    /// Fator de histerese aplicado ao limiar de fechamento (`close = open * ratio`).
    pub hysteresis_ratio: f64,
    /// Tempo (ms) que o portão permanece aberto após a última voz detectada.
    pub hangover_ms: u64,
    /// Quantidade máxima de bytes de pré-rolagem mantidos antes da detecção de voz.
    pub pre_roll_bytes: usize,
    /// Limite de bytes contínuos antes de solicitar commit intermediário.
    pub max_segment_bytes: usize,
    /// Se verdadeiro, acompanha lentamente o piso de ruído ambiente enquanto o portão está fechado.
    pub adaptive_noise_floor: bool,
}

impl Default for VoiceGateConfig {
    fn default() -> Self {
        Self {
            open_threshold: DEFAULT_OPEN_THRESHOLD,
            hysteresis_ratio: DEFAULT_HYSTERESIS_RATIO,
            hangover_ms: DEFAULT_HANGOVER_MS,
            pre_roll_bytes: DEFAULT_PRE_ROLL_BYTES,
            max_segment_bytes: DEFAULT_MAX_SEGMENT_BYTES,
            adaptive_noise_floor: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GateOutput {
    /// Blocos PCM16 aprovados para envio (vazio quando em silêncio).
    pub chunks: Vec<Vec<u8>>,
    /// Indica que um trecho de fala terminou (ou atingiu o limite de segmento).
    pub commit: bool,
    /// RMS medido no bloco atual (0.0 a 1.0), útil para o medidor visual.
    pub rms: f64,
    /// Estado atual do portão após processar o bloco.
    pub speaking: bool,
}

/// Detector local de atividade de voz (VAD) baseado em energia RMS com histerese
/// e hangover de ~600 ms. Bloqueia silêncio antes de qualquer envio pela rede.
pub struct VoiceGate {
    config: VoiceGateConfig,
    pre_roll: VecDeque<Vec<u8>>,
    pre_roll_len: usize,
    noise_floor: f64,
    speaking: bool,
    last_voice_ms: u64,
    sent_bytes: usize,
}

impl VoiceGate {
    pub fn new(mut config: VoiceGateConfig) -> Self {
        config.open_threshold = config.open_threshold.clamp(0.001, 0.5);
        config.hysteresis_ratio = config.hysteresis_ratio.clamp(0.2, 0.95);
        Self {
            config,
            pre_roll: VecDeque::new(),
            pre_roll_len: 0,
            noise_floor: 0.002,
            speaking: false,
            last_voice_ms: 0,
            sent_bytes: 0,
        }
    }

    pub fn with_threshold(open_threshold: f64) -> Self {
        Self::new(VoiceGateConfig {
            open_threshold,
            ..Default::default()
        })
    }

    pub fn is_speaking(&self) -> bool {
        self.speaking
    }

    pub fn reset(&mut self) {
        self.pre_roll.clear();
        self.pre_roll_len = 0;
        self.speaking = false;
        self.last_voice_ms = 0;
        self.sent_bytes = 0;
    }

    fn effective_thresholds(&self) -> (f64, f64) {
        let open = if self.config.adaptive_noise_floor {
            self.config.open_threshold.max(self.noise_floor * 2.8)
        } else {
            self.config.open_threshold
        };
        let close = open * self.config.hysteresis_ratio;
        (open, close)
    }

    /// Processa um bloco PCM16 mono 24 kHz no instante `now_ms`.
    pub fn process(&mut self, pcm: &[u8], now_ms: u64) -> GateOutput {
        let rms = rms_pcm16(pcm);
        let (open_thr, close_thr) = self.effective_thresholds();

        if !self.speaking {
            if self.config.adaptive_noise_floor && rms < open_thr {
                self.noise_floor = 0.96 * self.noise_floor + 0.04 * rms;
            }
            if rms >= open_thr {
                let mut chunks = Vec::with_capacity(self.pre_roll.len() + 1);
                while let Some(prev) = self.pre_roll.pop_front() {
                    self.sent_bytes += prev.len();
                    chunks.push(prev);
                }
                self.pre_roll_len = 0;
                self.speaking = true;
                self.last_voice_ms = now_ms;
                self.sent_bytes += pcm.len();
                chunks.push(pcm.to_vec());

                let mut commit = false;
                if self.sent_bytes >= self.config.max_segment_bytes {
                    self.sent_bytes = 0;
                    commit = true;
                }
                return GateOutput {
                    chunks,
                    commit,
                    rms,
                    speaking: true,
                };
            }

            // Silêncio fora de fala: guarda só pré-rolagem limitada e não envia nada.
            self.push_pre_roll(pcm);
            return GateOutput {
                chunks: Vec::new(),
                commit: false,
                rms,
                speaking: false,
            };
        }

        // Já está em fala: usa o limiar inferior (histerese) para evitar chaveamento.
        if rms >= close_thr {
            self.last_voice_ms = now_ms;
            self.sent_bytes += pcm.len();
            let mut commit = false;
            if self.sent_bytes >= self.config.max_segment_bytes {
                self.sent_bytes = 0;
                commit = true;
            }
            return GateOutput {
                chunks: vec![pcm.to_vec()],
                commit,
                rms,
                speaking: true,
            };
        }

        // Energia caiu abaixo do limiar de fechamento: respeita o hangover de ~600 ms.
        let elapsed_silent = now_ms.saturating_sub(self.last_voice_ms);
        if elapsed_silent < self.config.hangover_ms {
            self.sent_bytes += pcm.len();
            return GateOutput {
                chunks: vec![pcm.to_vec()],
                commit: false,
                rms,
                speaking: true,
            };
        }

        // Hangover esgotado: fecha o portão, pede commit e não envia o bloco de silêncio.
        let had_audio = self.sent_bytes > 0;
        self.speaking = false;
        self.sent_bytes = 0;
        self.push_pre_roll(pcm);
        GateOutput {
            chunks: Vec::new(),
            commit: had_audio,
            rms,
            speaking: false,
        }
    }

    /// Chamado periodicamente quando o dispositivo não entrega novos blocos (ex.: loopback ocioso),
    /// para garantir que o portão feche ao fim do hangover.
    pub fn tick(&mut self, now_ms: u64) -> GateOutput {
        if self.speaking && now_ms.saturating_sub(self.last_voice_ms) >= self.config.hangover_ms {
            let had_audio = self.sent_bytes > 0;
            self.speaking = false;
            self.sent_bytes = 0;
            return GateOutput {
                chunks: Vec::new(),
                commit: had_audio,
                rms: 0.0,
                speaking: false,
            };
        }
        GateOutput {
            chunks: Vec::new(),
            commit: false,
            rms: 0.0,
            speaking: self.speaking,
        }
    }

    fn push_pre_roll(&mut self, pcm: &[u8]) {
        if self.config.pre_roll_bytes == 0 || pcm.is_empty() {
            return;
        }
        self.pre_roll_len += pcm.len();
        self.pre_roll.push_back(pcm.to_vec());
        while self.pre_roll_len > self.config.pre_roll_bytes {
            if let Some(dropped) = self.pre_roll.pop_front() {
                self.pre_roll_len = self.pre_roll_len.saturating_sub(dropped.len());
            } else {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn sine_pcm16(sample_rate: u32, duration_ms: u64, freq_hz: f64, amplitude: f64) -> Vec<u8> {
        let count = ((sample_rate as u64) * duration_ms / 1000) as usize;
        let mut out = Vec::with_capacity(count * 2);
        for i in 0..count {
            let t = (i as f64) / (sample_rate as f64);
            let sample = (amplitude * (2.0 * PI * freq_hz * t).sin() * 32767.0).round() as i16;
            out.extend_from_slice(&sample.to_le_bytes());
        }
        out
    }

    #[test]
    fn silence_is_never_emitted_by_voice_gate() {
        let mut gate = VoiceGate::new(VoiceGateConfig::default());
        let zero_chunk = vec![0u8; CHUNK_BYTES];
        let low_hum = sine_pcm16(REALTIME_SAMPLE_RATE, CHUNK_DURATION_MS, 200.0, 0.002);

        for step in 0..20 {
            let t = step * CHUNK_DURATION_MS;
            let input = if step % 2 == 0 { &zero_chunk } else { &low_hum };
            let out = gate.process(input, t);
            assert!(out.chunks.is_empty(), "silêncio não deve ser enviado (passo {step})");
            assert!(!out.commit);
            assert!(!out.speaking);
        }
    }

    #[test]
    fn speech_opens_gate_includes_preroll_and_sends_chunks() {
        let mut gate = VoiceGate::new(VoiceGateConfig::default());
        let silence = vec![0u8; CHUNK_BYTES];
        let voice = sine_pcm16(REALTIME_SAMPLE_RATE, CHUNK_DURATION_MS, 440.0, 0.20);

        // 300 ms de silêncio preenchem pré-rolagem (200 ms = 2 blocos) sem enviar nada.
        for step in 0..3 {
            let out = gate.process(&silence, step * 100);
            assert!(out.chunks.is_empty());
        }

        // Chega fala: envia os 2 blocos de pré-rolagem + bloco atual.
        let out = gate.process(&voice, 300);
        assert!(out.speaking);
        assert_eq!(out.chunks.len(), 3);
        assert!(out.rms > 0.10);

        // Próximo bloco de fala envia só o bloco atual.
        let out2 = gate.process(&voice, 400);
        assert!(out2.speaking);
        assert_eq!(out2.chunks.len(), 1);
    }

    #[test]
    fn short_speech_holds_600ms_hangover_then_commits_and_stops() {
        let mut gate = VoiceGate::new(VoiceGateConfig {
            hangover_ms: 600,
            pre_roll_bytes: 0,
            adaptive_noise_floor: false,
            ..Default::default()
        });
        let voice = sine_pcm16(REALTIME_SAMPLE_RATE, CHUNK_DURATION_MS, 500.0, 0.18);
        let silence = vec![0u8; CHUNK_BYTES];

        // Fala curta de 200 ms (t = 0 e t = 100).
        let o0 = gate.process(&voice, 0);
        assert!(o0.speaking && o0.chunks.len() == 1);
        let o1 = gate.process(&voice, 100);
        assert!(o1.speaking && o1.chunks.len() == 1);

        // Silêncio entre t = 200 e t = 600 (100..500 ms após última voz em t = 100):
        // continua aberto pelo hangover de 600 ms.
        for t in [200u64, 300, 400, 500, 600] {
            let out = gate.process(&silence, t);
            assert!(out.speaking, "deve manter portão aberto durante hangover em t={t}");
            assert_eq!(out.chunks.len(), 1);
            assert!(!out.commit);
        }

        // Em t = 700 (600 ms após last_voice_ms = 100): fecha e faz commit sem mandar o silêncio.
        let close_out = gate.process(&silence, 700);
        assert!(!close_out.speaking);
        assert!(close_out.commit);
        assert!(close_out.chunks.is_empty());

        // Silêncio posterior não gera envio nem commit.
        let after = gate.process(&silence, 800);
        assert!(!after.speaking);
        assert!(!after.commit);
        assert!(after.chunks.is_empty());
    }

    #[test]
    fn hysteresis_keeps_gate_open_between_close_and_open_thresholds() {
        let mut gate = VoiceGate::new(VoiceGateConfig {
            open_threshold: 0.04,
            hysteresis_ratio: 0.5, // close_threshold = 0.02
            hangover_ms: 600,
            pre_roll_bytes: 0,
            adaptive_noise_floor: false,
            ..Default::default()
        });

        // Sinal médio com RMS ~0.028 (acima de close=0.02, abaixo de open=0.04).
        let mid = sine_pcm16(REALTIME_SAMPLE_RATE, CHUNK_DURATION_MS, 440.0, 0.04);
        let mid_rms = rms_pcm16(&mid);
        assert!(mid_rms > 0.02 && mid_rms < 0.04, "RMS médio esperado: {mid_rms}");

        // Com portão fechado, sinal médio NÃO abre o portão.
        let o_closed = gate.process(&mid, 0);
        assert!(!o_closed.speaking);
        assert!(o_closed.chunks.is_empty());

        // Sinal forte abre o portão.
        let loud = sine_pcm16(REALTIME_SAMPLE_RATE, CHUNK_DURATION_MS, 440.0, 0.15);
        assert!(gate.process(&loud, 100).speaking);

        // Uma vez aberto, o mesmo sinal médio mantém o portão aberto por mais de 1 segundo!
        for step in 2..15 {
            let out = gate.process(&mid, step * 100);
            assert!(out.speaking, "histerese deve manter o portão aberto no passo {step}");
            assert_eq!(out.chunks.len(), 1);
            assert!(!out.commit);
        }
    }

    #[test]
    fn resamples_48khz_mono_to_24khz_pcm16_in_100ms_chunks() {
        let mut resampler = PcmResampler::new(InputFormat {
            sample_rate: 48_000,
            channels: 1,
            block_align: 2,
            sample_format: SampleFormat::I16,
        })
        .unwrap();

        // 200 ms a 48 kHz mono = 9.600 amostras = 19.200 bytes.
        let input = sine_pcm16(48_000, 200, 1_000.0, 0.5);
        assert_eq!(input.len(), 19_200);

        let chunks = resampler.push_chunks(&input);
        // Deve produzir exatamente 2 blocos de 100 ms (4.800 bytes cada) a 24 kHz.
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].len(), CHUNK_BYTES);
        assert_eq!(chunks[1].len(), CHUNK_BYTES);

        // Energia do seno de 1 kHz deve ser preservada (amplitude 0.5 => RMS ~0.353).
        let rms = rms_pcm16(&chunks[1]);
        assert!((rms - 0.353).abs() < 0.03, "RMS pós-reamostragem inesperado: {rms}");
    }

    #[test]
    fn downmixes_stereo_48khz_f32_to_mono_24khz_pcm16() {
        let mut resampler = PcmResampler::new(InputFormat {
            sample_rate: 48_000,
            channels: 2,
            block_align: 8,
            sample_format: SampleFormat::F32,
        })
        .unwrap();

        // 100 ms a 48 kHz estéreo F32: canal esquerdo com seno 0.8, direito em 0.0 -> mono 0.4.
        let frames = 4_800usize;
        let mut raw = Vec::with_capacity(frames * 8);
        for i in 0..frames {
            let t = (i as f64) / 48_000.0;
            let left = (0.8 * (2.0 * PI * 600.0 * t).sin()) as f32;
            let right = 0.0f32;
            raw.extend_from_slice(&left.to_le_bytes());
            raw.extend_from_slice(&right.to_le_bytes());
        }

        let chunks = resampler.push_chunks(&raw);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].len(), CHUNK_BYTES);

        // Mono deve ter metade da amplitude (0.4 => RMS ~0.283).
        let rms = rms_pcm16(&chunks[0]);
        assert!((rms - 0.283).abs() < 0.03, "RMS estéreo->mono inesperado: {rms}");

        // Agora canais em fase oposta (+x, -x) devem se cancelar no downmix mono (~0).
        let mut cancel_resampler = PcmResampler::new(InputFormat {
            sample_rate: 48_000,
            channels: 2,
            block_align: 8,
            sample_format: SampleFormat::F32,
        })
        .unwrap();
        let mut raw_cancel = Vec::with_capacity(frames * 8);
        for i in 0..frames {
            let t = (i as f64) / 48_000.0;
            let s = (0.6 * (2.0 * PI * 600.0 * t).sin()) as f32;
            raw_cancel.extend_from_slice(&s.to_le_bytes());
            raw_cancel.extend_from_slice(&(-s).to_le_bytes());
        }
        let cancel_chunks = cancel_resampler.push_chunks(&raw_cancel);
        assert_eq!(cancel_chunks.len(), 1);
        assert!(rms_pcm16(&cancel_chunks[0]) < 0.001);
    }

    #[test]
    fn resamples_44100hz_stereo_to_24khz_100ms_chunks() {
        let mut resampler = PcmResampler::new(InputFormat {
            sample_rate: 44_100,
            channels: 2,
            block_align: 4,
            sample_format: SampleFormat::I16,
        })
        .unwrap();

        // 500 ms a 44.1 kHz estéreo I16 => deve gerar 5 blocos de 100 ms (ou 4 + resto quase completo).
        let frames = 22_050usize;
        let mut raw = Vec::with_capacity(frames * 4);
        for i in 0..frames {
            let t = (i as f64) / 44_100.0;
            let s = (0.4 * (2.0 * PI * 440.0 * t).sin() * 32767.0).round() as i16;
            raw.extend_from_slice(&s.to_le_bytes());
            raw.extend_from_slice(&s.to_le_bytes());
        }

        let chunks = resampler.push_chunks(&raw);
        assert!(chunks.len() >= 4 && chunks.len() <= 5);
        for ch in &chunks {
            assert_eq!(ch.len(), CHUNK_BYTES);
        }
    }
}
