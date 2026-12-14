//! Estado da reunião ao vivo visto de fora: relógio com pausas, o retrato que vai no
//! evento `pauta://live-state` e o que a bandeja mostra (ícone e dica).
//!
//! Independente de Tauri, para que a janela principal, o flyout, a barra mínima e o menu
//! da bandeja leiam a mesma conta e fiquem coerentes entre si.

use serde::Serialize;

/// Relógio da gravação: conta o tempo pausado para que o relógio pare na pausa.
#[derive(Debug, Clone, Default)]
pub struct LiveClock {
    pub started_at_ms: i64,
    paused_since: Option<i64>,
    paused_acc_ms: i64,
}

impl LiveClock {
    pub fn new(now_ms: i64) -> Self {
        Self { started_at_ms: now_ms, paused_since: None, paused_acc_ms: 0 }
    }

    pub fn is_paused(&self) -> bool {
        self.paused_since.is_some()
    }

    /// Pausar duas vezes (ou retomar sem pausa) não muda a conta.
    pub fn set_paused(&mut self, paused: bool, now_ms: i64) {
        match (paused, self.paused_since) {
            (true, None) => self.paused_since = Some(now_ms),
            (false, Some(since)) => {
                self.paused_acc_ms += (now_ms - since).max(0);
                self.paused_since = None;
            }
            _ => {}
        }
    }

    /// Tempo pausado até `now_ms`, contando a pausa em curso.
    pub fn paused_ms(&self, now_ms: i64) -> i64 {
        self.paused_acc_ms + self.paused_since.map(|s| (now_ms - s).max(0)).unwrap_or(0)
    }
}

/// Retrato emitido em `pauta://live-state` sempre que algo muda (início, pausa,
/// encerramento pedido, cliente reconhecido, fim). `meeting_id` nulo = nada gravando.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct LiveSnapshot {
    pub meeting_id: Option<String>,
    pub paused: bool,
    /// Encerramento pedido: o áudio parou e o Pauta está salvando e transcrevendo o fim.
    pub stopping: bool,
    pub client: String,
    /// Início da gravação em milissegundos desde 1970 (UTC).
    pub started_at: i64,
    /// Tempo pausado até o momento do retrato, contando a pausa em curso.
    pub paused_ms: i64,
    /// Reunião sigilosa: só grava, nada sai do PC; a transcrição é local, no fim.
    pub confidential: bool,
}

/// Estados do ícone da bandeja.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayMode {
    Parado,
    Gravando,
    Pausado,
    Processando,
}

impl TrayMode {
    pub fn of(s: &LiveSnapshot) -> Self {
        match (&s.meeting_id, s.stopping, s.paused) {
            (None, _, _) => Self::Parado,
            (Some(_), true, _) => Self::Processando,
            (Some(_), false, true) => Self::Pausado,
            (Some(_), false, false) => Self::Gravando,
        }
    }

    /// Dica do ícone da bandeja.
    pub fn tooltip(self, client: &str) -> String {
        let base = match self {
            Self::Parado => return "Pauta · nada gravando".into(),
            Self::Processando => return "Pauta · encerrando e salvando".into(),
            Self::Gravando => "Pauta · gravando",
            Self::Pausado => "Pauta · pausada",
        };
        let client = client.trim();
        if client.is_empty() { base.into() } else { format!("{base} · {client}") }
    }

    /// Cor do ponto pintado sobre o ícone (RGBA). `None` = ícone sem ponto.
    pub fn badge_color(self) -> Option<[u8; 4]> {
        match self {
            Self::Parado => None,
            Self::Gravando => Some([0xC4, 0x2B, 0x1C, 0xFF]),
            Self::Pausado => Some([0xB7, 0x79, 0x1F, 0xFF]),
            Self::Processando => Some([0x5B, 0x7C, 0x99, 0xFF]),
        }
    }
}

/// Pinta um ponto no canto inferior direito de um ícone RGBA (`w`×`h`), com um anel
/// branco em volta para destacar o ponto sobre qualquer fundo.
pub fn badge_rgba(rgba: &[u8], w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    if rgba.len() != (w as usize) * (h as usize) * 4 || w == 0 || h == 0 {
        return out;
    }
    let (cx, cy) = ((w * 3 / 4) as f32 + 0.5, (h * 3 / 4) as f32 + 0.5);
    let r = w.min(h) as f32 * 0.22;
    let ring = r + (w.min(h) as f32 * 0.06).max(1.0);
    for y in 0..h {
        for x in 0..w {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            let px = if d <= r { color } else if d <= ring { [0xFF, 0xFF, 0xFF, 0xFF] } else { continue };
            let i = ((y * w + x) * 4) as usize;
            out[i..i + 4].copy_from_slice(&px);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relogio_conta_pausas_e_ignora_pausa_repetida() {
        let mut c = LiveClock::new(1_000);
        assert!(!c.is_paused());
        c.set_paused(true, 2_000);
        c.set_paused(true, 2_500); // repetida: não reinicia a pausa
        assert!(c.is_paused());
        assert_eq!(c.paused_ms(3_000), 1_000, "a pausa em curso conta");
        c.set_paused(false, 4_000);
        c.set_paused(false, 4_100); // retomar sem pausa: nada muda
        assert_eq!(c.paused_ms(9_000), 2_000);
        assert_eq!(c.started_at_ms, 1_000);
    }

    #[test]
    fn modo_da_bandeja_segue_o_retrato() {
        let mut s = LiveSnapshot::default();
        assert_eq!(TrayMode::of(&s), TrayMode::Parado);
        s.meeting_id = Some("m1".into());
        assert_eq!(TrayMode::of(&s), TrayMode::Gravando);
        s.paused = true;
        assert_eq!(TrayMode::of(&s), TrayMode::Pausado);
        s.stopping = true;
        assert_eq!(TrayMode::of(&s), TrayMode::Processando, "encerrando vence pausa");
    }

    #[test]
    fn dica_mostra_estado_e_cliente() {
        assert_eq!(TrayMode::Parado.tooltip("X"), "Pauta · nada gravando");
        assert_eq!(TrayMode::Gravando.tooltip(""), "Pauta · gravando");
        assert_eq!(TrayMode::Gravando.tooltip("Cliente Exemplo"), "Pauta · gravando · Cliente Exemplo");
        assert_eq!(TrayMode::Pausado.tooltip("C"), "Pauta · pausada · C");
        assert_eq!(TrayMode::Processando.tooltip(""), "Pauta · encerrando e salvando");
        assert!(TrayMode::Parado.badge_color().is_none());
        assert!(TrayMode::Gravando.badge_color().is_some());
    }

    #[test]
    fn ponto_pintado_no_canto_sem_tocar_o_resto() {
        let (w, h) = (32u32, 32u32);
        let src = vec![10u8; (w * h * 4) as usize];
        let out = badge_rgba(&src, w, h, [200, 30, 30, 255]);
        assert_eq!(out.len(), src.len());
        let px = |x: u32, y: u32| &out[((y * w + x) * 4) as usize..((y * w + x) * 4 + 4) as usize];
        // Centro do ponto: canto inferior direito.
        let c = w * 3 / 4;
        assert_eq!(px(c, c), &[200, 30, 30, 255]);
        // Canto superior esquerdo intacto.
        assert_eq!(px(0, 0), &[10, 10, 10, 10]);
        // Tamanho errado: devolve a cópia sem pintar.
        assert_eq!(badge_rgba(&src[..8], w, h, [1, 2, 3, 4]), src[..8].to_vec());
    }
}
