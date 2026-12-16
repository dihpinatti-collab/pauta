//! Captura de áudio em dois canais no Windows via WASAPI (`wasapi 0.16`):
//! - Microfone (canal `TurnOrigin::Diretor`, "Eu") em modo compartilhado;
//! - Saída do sistema (canal `TurnOrigin::Outros`, "Outros") via WASAPI Loopback.
//!
//! No modo presencial (`MeetingMode::Presencial`), apenas o microfone é aberto.
//! O áudio bruto nunca é gravado em disco.
//! Fora do Windows, o módulo compila com captura indisponível e erro claro em pt-BR.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::audio::gate::VoiceGateConfig;
use crate::error::{PautaError, PautaResult};
use crate::meetings::{MeetingMode, TurnOrigin};

/// Nota verificada na documentação da Microsoft sobre WASAPI Loopback com fone de ouvido:
/// o loopback captura a mistura de renderização no endpoint de saída ativo (inclusive fone),
/// evitando o vazamento acústico dos alto-falantes de volta para o microfone.
pub const HEADPHONE_LOOPBACK_NOTE: &str = "Com fone de ouvido, a captura da saída do PC (WASAPI loopback) continua funcionando normalmente e o eco acústico entre os canais desaparece.";

/// Bloco de áudio PCM16 mono 24 kHz (~100 ms) já filtrado pelo VoiceGate.
#[derive(Debug, Clone)]
pub struct AudioChunk {
    pub origin: TurnOrigin,
    pub pcm: Vec<u8>,
    pub at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    pub id: Option<String>,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct CaptureConfig {
    pub mode: MeetingMode,
    pub mic_device_id: Option<String>,
    pub output_device_id: Option<String>,
    pub gate: VoiceGateConfig,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            mode: MeetingMode::Remota,
            mic_device_id: None,
            output_device_id: None,
            gate: VoiceGateConfig::default(),
        }
    }
}

struct CaptureControl {
    paused: AtomicBool,
    stopped: AtomicBool,
    director_level_bits: AtomicU32,
    others_level_bits: AtomicU32,
    /// Microfone pedido (`None` = padrão do Windows). Pode mudar com a captura correndo.
    mic_id: Mutex<Option<String>>,
}

impl CaptureControl {
    fn new(mic_id: Option<String>) -> Self {
        Self {
            paused: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            director_level_bits: AtomicU32::new(0.0f32.to_bits()),
            others_level_bits: AtomicU32::new(0.0f32.to_bits()),
            mic_id: Mutex::new(mic_id),
        }
    }

    #[cfg(windows)]
    fn set_level(&self, origin: TurnOrigin, rms: f64) {
        let bits = (rms.clamp(0.0, 1.0) as f32).to_bits();
        match origin {
            TurnOrigin::Diretor => self.director_level_bits.store(bits, Ordering::Relaxed),
            TurnOrigin::Outros => self.others_level_bits.store(bits, Ordering::Relaxed),
        }
    }

    fn level(&self, origin: TurnOrigin) -> f64 {
        let bits = match origin {
            TurnOrigin::Diretor => self.director_level_bits.load(Ordering::Relaxed),
            TurnOrigin::Outros => self.others_level_bits.load(Ordering::Relaxed),
        };
        f32::from_bits(bits) as f64
    }
}

/// Controle da captura em execução (pausar, retomar, parar e leitura dos medidores).
pub struct CaptureHandle {
    control: Arc<CaptureControl>,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

impl CaptureHandle {
    fn new(control: Arc<CaptureControl>, workers: Vec<JoinHandle<()>>) -> Self {
        Self {
            control,
            workers: Mutex::new(workers),
        }
    }

    pub fn pause(&self) {
        self.control.paused.store(true, Ordering::SeqCst);
        self.control
            .director_level_bits
            .store(0.0f32.to_bits(), Ordering::Relaxed);
        self.control
            .others_level_bits
            .store(0.0f32.to_bits(), Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.control.paused.store(false, Ordering::SeqCst);
    }

    pub fn is_paused(&self) -> bool {
        self.control.paused.load(Ordering::SeqCst)
    }

    pub fn is_stopped(&self) -> bool {
        self.control.stopped.load(Ordering::SeqCst)
    }

    /// Troca o microfone sem parar a captura: ela reabre no novo em até 2,5 s.
    pub fn set_microphone(&self, id: Option<String>) {
        *self.control.mic_id.lock().unwrap() = id;
    }

    /// O microfone pedido agora.
    pub fn microphone(&self) -> Option<String> {
        self.control.mic_id.lock().unwrap().clone()
    }

    /// Nível RMS mais recente do canal (0.0 a 1.0) para o medidor da gaveta ao vivo.
    pub fn latest_level(&self, origin: TurnOrigin) -> f64 {
        self.control.level(origin)
    }

    /// Sinaliza parada imediata e aguarda o encerramento das threads de captura.
    pub fn stop(&self) {
        self.control.stopped.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.workers.lock() {
            for handle in guard.drain(..) {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for CaptureHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Divide um fluxo unificado de `AudioChunk` em dois receptores por canal
/// (`TurnOrigin::Diretor` e `TurnOrigin::Outros`), prontos para o motor `live::run_live`.
pub fn demux_chunks_to_channels(
    mut rx: mpsc::Receiver<AudioChunk>,
    channel_capacity: usize,
) -> (mpsc::Receiver<Vec<u8>>, mpsc::Receiver<Vec<u8>>) {
    let cap = channel_capacity.max(4);
    let (dir_tx, dir_rx) = mpsc::channel::<Vec<u8>>(cap);
    let (oth_tx, oth_rx) = mpsc::channel::<Vec<u8>>(cap);

    tokio::spawn(async move {
        while let Some(chunk) = rx.recv().await {
            let res = match chunk.origin {
                TurnOrigin::Diretor => dir_tx.send(chunk.pcm).await,
                TurnOrigin::Outros => oth_tx.send(chunk.pcm).await,
            };
            if res.is_err() && dir_tx.is_closed() && oth_tx.is_closed() {
                break;
            }
        }
    });

    (dir_rx, oth_rx)
}

/// Lista os microfones ativos disponíveis (com "Padrão do Windows" na primeira posição).
pub fn list_input_devices() -> PautaResult<Vec<AudioDeviceInfo>> {
    platform::list_input_devices()
}

/// Nome da entrada que a gravação abriria agora com esta escolha (`None` = não há entrada).
pub fn input_in_use(mic_device_id: Option<&str>) -> Option<String> {
    platform::input_in_use(mic_device_id)
}

/// Lista os dispositivos de saída ativos disponíveis para WASAPI Loopback.
pub fn list_output_devices() -> PautaResult<Vec<AudioDeviceInfo>> {
    platform::list_output_devices()
}

/// Inicia a captura em tempo real (microfone + saída loopback no modo remoto; só microfone no modo presencial).
/// Entrega blocos de ~100 ms em PCM16 mono 24 kHz já filtrados pelo `VoiceGate` em `tx`.
pub fn start_capture(
    config: CaptureConfig,
    tx: mpsc::Sender<AudioChunk>,
) -> PautaResult<CaptureHandle> {
    platform::start_capture(config, tx)
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::time::{Duration, Instant};
    use wasapi::{Device, DeviceCollection, DeviceState, Direction, Role, SampleType, ShareMode};

    use crate::audio::gate::{InputFormat, PcmResampler, SampleFormat, VoiceGate};

    fn default_choice() -> AudioDeviceInfo {
        AudioDeviceInfo {
            id: None,
            name: "Padrão do Windows".into(),
        }
    }

    fn channel_label(origin: TurnOrigin) -> &'static str {
        match origin {
            TurnOrigin::Diretor => "microfone",
            TurnOrigin::Outros => "saída do sistema (loopback)",
        }
    }

    fn list_devices_for(direction: Direction) -> PautaResult<Vec<AudioDeviceInfo>> {
        let _ = wasapi::initialize_mta();
        let mut out = vec![default_choice()];
        let collection = DeviceCollection::new(&direction).map_err(|e| {
            PautaError::Config(format!(
                "Não foi possível listar os dispositivos de áudio do Windows: {e}"
            ))
        })?;
        let count = collection.get_nbr_devices().unwrap_or(0);
        for idx in 0..count {
            if let Ok(dev) = collection.get_device_at_index(idx) {
                if !matches!(dev.get_state(), Ok(DeviceState::Active)) {
                    continue;
                }
                let id = match dev.get_id() {
                    Ok(v) if !v.is_empty() => v,
                    _ => continue,
                };
                let name = dev
                    .get_friendlyname()
                    .or_else(|_| dev.get_description())
                    .unwrap_or_else(|_| "Dispositivo de áudio".into());
                out.push(AudioDeviceInfo { id: Some(id), name });
            }
        }
        Ok(out)
    }

    pub fn list_input_devices() -> PautaResult<Vec<AudioDeviceInfo>> {
        list_devices_for(Direction::Capture)
    }

    pub fn list_output_devices() -> PautaResult<Vec<AudioDeviceInfo>> {
        list_devices_for(Direction::Render)
    }

    pub fn input_in_use(mic_device_id: Option<&str>) -> Option<String> {
        let _ = wasapi::initialize_mta();
        let dev = open_device(TurnOrigin::Diretor, mic_device_id).ok()?;
        Some(dev.get_friendlyname().unwrap_or_else(|_| "Dispositivo de áudio".into()))
    }

    /// Abre o dispositivo escolhido. Desconectado, usa o padrão do Windows: a reunião não
    /// pode deixar de ser gravada (a tela avisa a troca antes de gravar).
    fn open_device(origin: TurnOrigin, device_id: Option<&str>) -> PautaResult<Device> {
        match open_exact_device(origin, device_id) {
            Err(_) if device_id.is_some() => open_exact_device(origin, None),
            r => r,
        }
    }

    fn open_exact_device(origin: TurnOrigin, device_id: Option<&str>) -> PautaResult<Device> {
        let direction = match origin {
            TurnOrigin::Diretor => Direction::Capture,
            TurnOrigin::Outros => Direction::Render,
        };
        let label = channel_label(origin);

        let Some(target_id) = device_id.map(str::trim).filter(|s| !s.is_empty()) else {
            return wasapi::get_default_device_for_role(&direction, &Role::Multimedia)
                .or_else(|_| wasapi::get_default_device(&direction))
                .map_err(|e| {
                    PautaError::Config(format!(
                        "Nenhum dispositivo padrão ativo encontrado para {label}: {e}"
                    ))
                });
        };

        let collection = DeviceCollection::new(&direction).map_err(|e| {
            PautaError::Config(format!("Falha ao consultar dispositivos para {label}: {e}"))
        })?;
        let count = collection.get_nbr_devices().unwrap_or(0);
        for idx in 0..count {
            if let Ok(dev) = collection.get_device_at_index(idx) {
                if dev.get_id().ok().as_deref() == Some(target_id) {
                    if !matches!(dev.get_state(), Ok(DeviceState::Active)) {
                        return Err(PautaError::Config(format!(
                            "O dispositivo selecionado para {label} está desconectado ou inativo."
                        )));
                    }
                    return Ok(dev);
                }
            }
        }

        Err(PautaError::Config(format!(
            "O dispositivo selecionado para {label} não foi encontrado no Windows."
        )))
    }

    fn wavefmt_to_input_format(wf: &wasapi::WaveFormat) -> PautaResult<InputFormat> {
        let bits = wf.get_bitspersample();
        let sub = wf.get_subformat().map_err(|e| {
            PautaError::Config(format!("Formato de áudio WASAPI não suportado: {e}"))
        })?;
        let sample_format = match (sub, bits) {
            (SampleType::Float, 32) => SampleFormat::F32,
            (SampleType::Int, 16) => SampleFormat::I16,
            (SampleType::Int, 24) => SampleFormat::I24,
            (SampleType::Int, 32) => SampleFormat::I32,
            _ => {
                return Err(PautaError::Config(format!(
                    "Formato de áudio WASAPI não suportado ({sub:?}, {bits} bits)."
                )));
            }
        };
        let fmt = InputFormat {
            sample_rate: wf.get_samplespersec(),
            channels: wf.get_nchannels(),
            block_align: wf.get_blockalign() as usize,
            sample_format,
        };
        fmt.validate()?;
        Ok(fmt)
    }

    pub fn start_capture(
        config: CaptureConfig,
        tx: mpsc::Sender<AudioChunk>,
    ) -> PautaResult<CaptureHandle> {
        let _ = wasapi::initialize_mta();

        // Valida os dispositivos antes de criar as threads para devolver erro imediato em pt-BR.
        let _ = open_device(TurnOrigin::Diretor, config.mic_device_id.as_deref())?;
        if config.mode == MeetingMode::Remota {
            let _ = open_device(TurnOrigin::Outros, config.output_device_id.as_deref())?;
        }

        let control = Arc::new(CaptureControl::new(config.mic_device_id.clone()));
        let mut workers = Vec::new();
        let started_at = Instant::now();

        {
            let ctrl = control.clone();
            let tx_mic = tx.clone();
            let gate_cfg = config.gate.clone();
            let handle = std::thread::Builder::new()
                .name("pauta-audio-mic".into())
                .spawn(move || {
                    capture_loop(TurnOrigin::Diretor, None, gate_cfg, started_at, ctrl, tx_mic);
                })
                .map_err(|e| {
                    PautaError::Internal(format!("Falha ao criar thread de captura do microfone: {e}"))
                })?;
            workers.push(handle);
        }

        if config.mode == MeetingMode::Remota {
            let ctrl = control.clone();
            let tx_out = tx;
            let dev_id = config.output_device_id.clone();
            let gate_cfg = config.gate.clone();
            let handle = std::thread::Builder::new()
                .name("pauta-audio-loopback".into())
                .spawn(move || {
                    capture_loop(TurnOrigin::Outros, dev_id, gate_cfg, started_at, ctrl, tx_out);
                })
                .map_err(|e| {
                    PautaError::Internal(format!(
                        "Falha ao criar thread de captura da saída do sistema: {e}"
                    ))
                })?;
            workers.push(handle);
        }

        Ok(CaptureHandle::new(control, workers))
    }

    fn capture_loop(
        origin: TurnOrigin,
        device_id: Option<String>,
        gate_cfg: VoiceGateConfig,
        started_at: Instant,
        control: Arc<CaptureControl>,
        tx: mpsc::Sender<AudioChunk>,
    ) {
        let _ = wasapi::initialize_mta();
        let mut backoff_ms = 300u64;
        // Último erro registrado: a mesma falha repetida no backoff entra no log uma vez só.
        let mut last_err = String::new();

        // O microfone pode ser trocado no meio: a escolha é relida a cada abertura.
        let wanted = || match origin {
            TurnOrigin::Diretor => control.mic_id.lock().unwrap().clone(),
            TurnOrigin::Outros => device_id.clone(),
        };
        while !control.stopped.load(Ordering::SeqCst) && !tx.is_closed() {
            match run_single_session(
                origin,
                &wanted,
                &gate_cfg,
                started_at,
                &control,
                &tx,
            ) {
                Ok(()) => break,
                Err(e) => {
                    // Dispositivo desconectado, alterado ou invalidado: tenta reabrir com backoff.
                    let msg = e.to_string();
                    if msg != last_err {
                        log::warn!("captura de áudio ({}) falhou: {msg}", channel_label(origin));
                        last_err = msg;
                    }
                    control.set_level(origin, 0.0);
                    let mut slept = 0u64;
                    while slept < backoff_ms && !control.stopped.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(50));
                        slept += 50;
                    }
                    backoff_ms = (backoff_ms * 2).min(3_000);
                }
            }
        }
        control.set_level(origin, 0.0);
    }

    fn run_single_session(
        origin: TurnOrigin,
        wanted: &dyn Fn() -> Option<String>,
        gate_cfg: &VoiceGateConfig,
        started_at: Instant,
        control: &CaptureControl,
        tx: &mpsc::Sender<AudioChunk>,
    ) -> PautaResult<()> {
        let device = open_device(origin, wanted().as_deref())?;
        log::info!(
            "captura de áudio ({}) aberta em: {}",
            channel_label(origin),
            device.get_friendlyname().unwrap_or_default()
        );
        let active_id = device.get_id().ok();
        let mut audio_client = device.get_iaudioclient().map_err(|e| {
            PautaError::Internal(format!(
                "Falha ao abrir cliente WASAPI para {}: {e}",
                channel_label(origin)
            ))
        })?;
        let wavefmt = audio_client.get_mixformat().map_err(|e| {
            PautaError::Config(format!(
                "Falha ao ler formato de áudio de {}: {e}",
                channel_label(origin)
            ))
        })?;
        let input_fmt = wavefmt_to_input_format(&wavefmt)?;
        let (default_period, _) = audio_client.get_periods().unwrap_or((100_000, 100_000));
        let buffer_hns = (default_period * 4).max(400_000); // mínimo 40 ms

        // Para Direction::Render (loopback), initialize_client com &Direction::Capture e
        // &ShareMode::Shared ativa automaticamente AUDCLNT_STREAMFLAGS_LOOPBACK na wasapi 0.16.
        audio_client
            .initialize_client(
                &wavefmt,
                buffer_hns,
                &Direction::Capture,
                &ShareMode::Shared,
                false,
            )
            .map_err(|e| {
                PautaError::Internal(format!(
                    "Falha ao inicializar fluxo WASAPI para {}: {e}",
                    channel_label(origin)
                ))
            })?;

        let h_event = audio_client.set_get_eventhandle().map_err(|e| {
            PautaError::Internal(format!(
                "Falha ao configurar evento WASAPI para {}: {e}",
                channel_label(origin)
            ))
        })?;
        let capture_client = audio_client.get_audiocaptureclient().map_err(|e| {
            PautaError::Internal(format!(
                "Falha ao obter leitor WASAPI para {}: {e}",
                channel_label(origin)
            ))
        })?;

        audio_client.start_stream().map_err(|e| {
            PautaError::Internal(format!(
                "Falha ao iniciar gravação WASAPI para {}: {e}",
                channel_label(origin)
            ))
        })?;

        let mut resampler = PcmResampler::new(input_fmt)?;
        let mut gate = VoiceGate::new(gate_cfg.clone());
        let mut raw_buf = Vec::<u8>::new();
        let mut last_device_check = Instant::now();
        let mut was_paused = false;

        let res = loop {
            if control.stopped.load(Ordering::SeqCst) || tx.is_closed() {
                break Ok(());
            }

            // Em loopback, o Windows não dispara eventos durante silêncio total: timeout é normal.
            let _ = h_event.wait_for_event(100);

            let paused = control.paused.load(Ordering::SeqCst);
            if paused && !was_paused {
                gate.reset();
                resampler.reset();
                control.set_level(origin, 0.0);
            }
            was_paused = paused;

            loop {
                let next_frames = match capture_client.get_next_nbr_frames() {
                    Ok(Some(n)) if n > 0 => n as usize,
                    Ok(_) => break,
                    Err(e) => {
                        let _ = audio_client.stop_stream();
                        return Err(PautaError::Internal(format!(
                            "Dispositivo de {} interrompido: {e}",
                            channel_label(origin)
                        )));
                    }
                };

                let needed = next_frames * input_fmt.block_align;
                if raw_buf.len() < needed {
                    raw_buf.resize(needed, 0);
                }

                let (frames_read, flags) = match capture_client.read_from_device(&mut raw_buf[..needed]) {
                    Ok(pair) => pair,
                    Err(e) => {
                        let _ = audio_client.stop_stream();
                        return Err(PautaError::Internal(format!(
                            "Erro ao ler áudio de {}: {e}",
                            channel_label(origin)
                        )));
                    }
                };
                if frames_read == 0 {
                    break;
                }
                if paused {
                    continue;
                }

                let byte_len = (frames_read as usize) * input_fmt.block_align;
                if flags.silent {
                    raw_buf[..byte_len].fill(0);
                }

                let chunks = resampler.push_chunks(&raw_buf[..byte_len]);
                for pcm_chunk in chunks {
                    let now_ms = started_at.elapsed().as_millis() as u64;
                    let decision = gate.process(&pcm_chunk, now_ms);
                    control.set_level(origin, decision.rms);
                    for out_pcm in decision.chunks {
                        if tx
                            .blocking_send(AudioChunk {
                                origin,
                                pcm: out_pcm,
                                at_ms: now_ms,
                            })
                            .is_err()
                        {
                            let _ = audio_client.stop_stream();
                            return Ok(());
                        }
                    }
                }
            }

            if !paused {
                let now_ms = started_at.elapsed().as_millis() as u64;
                let tick_out = gate.tick(now_ms);
                if !tick_out.speaking {
                    control.set_level(origin, 0.0);
                }
            }

            // A cada 2,5 s: o padrão do Windows mudou, o microfone escolhido voltou ou foi trocado?
            if last_device_check.elapsed() >= Duration::from_millis(2_500) {
                last_device_check = Instant::now();
                if let Ok(current) = open_device(origin, wanted().as_deref()) {
                    if current.get_id().ok() != active_id {
                        let _ = audio_client.stop_stream();
                        return Err(PautaError::Internal(
                            "O dispositivo de áudio em uso mudou no Windows.".into(),
                        ));
                    }
                }
            }
        };

        let _ = audio_client.stop_stream();
        res
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub fn list_input_devices() -> PautaResult<Vec<AudioDeviceInfo>> {
        Ok(vec![AudioDeviceInfo {
            id: None,
            name: "Padrão do Windows".into(),
        }])
    }

    pub fn input_in_use(_mic_device_id: Option<&str>) -> Option<String> {
        None
    }

    pub fn list_output_devices() -> PautaResult<Vec<AudioDeviceInfo>> {
        Ok(vec![AudioDeviceInfo {
            id: None,
            name: "Padrão do Windows".into(),
        }])
    }

    pub fn start_capture(
        _config: CaptureConfig,
        _tx: mpsc::Sender<AudioChunk>,
    ) -> PautaResult<CaptureHandle> {
        Err(PautaError::Config(
            "Captura de áudio WASAPI disponível apenas no Windows 11.".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn non_windows_capture_returns_clear_error() {
        let (tx, _rx) = mpsc::channel(4);
        let err = match start_capture(CaptureConfig::default(), tx) {
            Ok(_) => panic!("captura WASAPI não deve iniciar fora do Windows"),
            Err(e) => e,
        };
        assert!(err.to_string().contains("Windows"));
        assert_eq!(list_input_devices().unwrap().len(), 1);
        assert_eq!(list_output_devices().unwrap().len(), 1);
    }

    #[test]
    fn capture_handle_controls_pause_resume_and_stop() {
        let ctrl = Arc::new(CaptureControl::new(None));
        let handle = CaptureHandle::new(ctrl, Vec::new());

        assert!(!handle.is_paused());
        assert!(!handle.is_stopped());

        handle.pause();
        assert!(handle.is_paused());
        assert_eq!(handle.latest_level(TurnOrigin::Diretor), 0.0);
        assert_eq!(handle.latest_level(TurnOrigin::Outros), 0.0);

        handle.resume();
        assert!(!handle.is_paused());

        handle.stop();
        assert!(handle.is_stopped());
    }

    #[tokio::test]
    async fn demux_routes_director_and_others_chunks_separately() {
        let (tx, rx) = mpsc::channel(8);
        let (mut dir_rx, mut oth_rx) = demux_chunks_to_channels(rx, 8);

        tx.send(AudioChunk {
            origin: TurnOrigin::Diretor,
            pcm: vec![1, 2, 3, 4],
            at_ms: 100,
        })
        .await
        .unwrap();
        tx.send(AudioChunk {
            origin: TurnOrigin::Outros,
            pcm: vec![9, 8, 7, 6],
            at_ms: 200,
        })
        .await
        .unwrap();
        drop(tx);

        assert_eq!(dir_rx.recv().await.unwrap(), vec![1, 2, 3, 4]);
        assert_eq!(oth_rx.recv().await.unwrap(), vec![9, 8, 7, 6]);
        assert!(dir_rx.recv().await.is_none());
        assert!(oth_rx.recv().await.is_none());
    }
}
