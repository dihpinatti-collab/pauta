//! Teste de som antes de gravar: abre a mesma captura da gravação por alguns segundos e
//! avisa a tela do nível de cada canal. Nada é gravado nem enviado.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::mpsc;

use crate::audio::capture::{start_capture, CaptureConfig};
use crate::error::PautaResult;
use crate::meetings::{MeetingMode, TurnOrigin};

/// Tempo de sobra para falar e tocar um som; depois o teste se encerra sozinho.
const MAX: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_millis(100);

/// Nível de cada canal, de 0 a 1. Só sobe com som que a gravação guardaria: o mesmo
/// filtro de silêncio está no caminho. `computer` é `None` na reunião presencial.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SoundLevel {
    pub mic: f64,
    pub computer: Option<f64>,
    /// O teste terminou (tempo esgotado, parado ou gravação iniciada).
    pub done: bool,
}

/// O teste em andamento, se houver.
#[derive(Default)]
pub struct SoundTest(Mutex<Option<Arc<AtomicBool>>>);

impl SoundTest {
    /// Para o teste em andamento, se houver.
    pub fn stop(&self) {
        if let Some(flag) = self.0.lock().unwrap().take() {
            flag.store(true, Ordering::SeqCst);
        }
    }

    /// Um teste por vez: começar outro encerra o anterior.
    fn begin(&self) -> Arc<AtomicBool> {
        self.stop();
        let flag = Arc::new(AtomicBool::new(false));
        *self.0.lock().unwrap() = Some(flag.clone());
        flag
    }

    /// Abre a captura e devolve na hora; os níveis saem por `on_level` até o fim.
    pub fn start(
        &self,
        mode: MeetingMode,
        mic_device_id: Option<String>,
        on_level: impl Fn(SoundLevel) + Send + 'static,
    ) -> PautaResult<()> {
        let stop = self.begin();
        let (tx, mut rx) = mpsc::channel(64);
        let capture = start_capture(CaptureConfig { mode, mic_device_id, ..Default::default() }, tx)?;
        std::thread::Builder::new().name("pauta-teste-de-som".into()).spawn(move || {
            let t0 = Instant::now();
            let level = |done| SoundLevel {
                mic: if done { 0.0 } else { capture.latest_level(TurnOrigin::Diretor) },
                computer: (mode == MeetingMode::Remota).then(|| if done { 0.0 } else { capture.latest_level(TurnOrigin::Outros) }),
                done,
            };
            while t0.elapsed() < MAX && !stop.load(Ordering::SeqCst) {
                // O áudio é descartado: só o nível interessa.
                while rx.try_recv().is_ok() {}
                on_level(level(false));
                std::thread::sleep(EVERY);
            }
            let end = level(true);
            // Fechar o receptor primeiro: uma captura esperando espaço nele não terminaria.
            drop(rx);
            capture.stop();
            on_level(end);
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_test_ends_the_previous_one() {
        let t = SoundTest::default();
        let first = t.begin();
        let second = t.begin();
        assert!(first.load(Ordering::SeqCst));
        assert!(!second.load(Ordering::SeqCst));
        t.stop();
        assert!(second.load(Ordering::SeqCst));
        t.stop();
    }
}
