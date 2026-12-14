//! Uma cópia só do Pauta por sessão do Windows.
//!
//! Abrir o Pauta de novo (atalho, menu Iniciar) não sobe um segundo processo: a segunda
//! cópia acorda a primeira, que mostra a janela principal, e sai. Duas cópias brigavam
//! pelos atalhos globais e pela bandeja, e a segunda encerrava, na abertura, a reunião que
//! a primeira estava gravando (`close_orphan_meetings`).
//!
//! Mecanismo: um mutex nomeado diz se já há uma cópia; um evento nomeado, de reinício
//! automático, é o "mostre a janela" que a segunda cópia dispara.

/// Nome usado pelo app; os testes usam nomes próprios.
pub const APP_NAME: &str = "br.com.pauta.desktop";

/// A cópia que ficou com o mutex. Fica viva até o processo sair.
pub struct Primary {
    #[cfg(windows)]
    event: usize,
}

/// Tenta ser a cópia principal. `None`: já havia outra cópia, que foi avisada para
/// mostrar a janela; quem chamou deve sair sem abrir nada.
pub fn acquire(name: &str) -> Option<Primary> {
    imp::acquire(name)
}

impl Primary {
    /// Chama `show` (numa thread própria) cada vez que outra cópia for aberta.
    pub fn on_second_launch(self, show: impl Fn() + Send + 'static) {
        imp::wait(self, show);
    }
}

#[cfg(windows)]
mod imp {
    use super::Primary;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject, INFINITE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn acquire(name: &str) -> Option<Primary> {
        let event_name = wide(&format!("Local\\{name}.mostrar"));
        let mutex_name = wide(&format!("Local\\{name}.instancia"));
        // SAFETY: chamadas Win32 com nomes terminados em zero; os handles ficam abertos de
        // propósito até o fim do processo (o Windows os fecha na saída).
        unsafe {
            // O evento vem antes do mutex: quando o mutex já existe, o evento também existe.
            let event = CreateEventW(std::ptr::null(), 0, 0, event_name.as_ptr());
            let mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
            if mutex.is_null() {
                // Sem mutex não há como saber; melhor abrir do que não abrir.
                return Some(Primary { event: event as usize });
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                // Deixa a cópia principal trazer a janela para a frente.
                AllowSetForegroundWindow(ASFW_ANY);
                if !event.is_null() {
                    SetEvent(event);
                }
                return None;
            }
            Some(Primary { event: event as usize })
        }
    }

    pub fn wait(p: Primary, show: impl Fn() + Send + 'static) {
        if p.event == 0 {
            return;
        }
        std::thread::spawn(move || loop {
            // SAFETY: o handle do evento continua aberto pelo resto do processo.
            let r = unsafe { WaitForSingleObject(p.event as _, INFINITE) };
            if r != 0 {
                log::warn!("instância única: espera pelo aviso falhou ({r})");
                return;
            }
            show();
        });
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Primary;

    pub fn acquire(_name: &str) -> Option<Primary> {
        Some(Primary {})
    }

    pub fn wait(_p: Primary, _show: impl Fn() + Send + 'static) {}
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn second_copy_wakes_the_first_and_does_not_start() {
        let name = format!("pauta-teste-{}", std::process::id());
        let first = acquire(&name).expect("a primeira cópia abre");
        let (tx, rx) = mpsc::channel();
        first.on_second_launch(move || {
            let _ = tx.send(());
        });
        assert!(acquire(&name).is_none(), "a segunda cópia não abre");
        rx.recv_timeout(Duration::from_secs(2)).expect("a primeira cópia foi avisada");
        assert!(acquire(&name).is_none());
        rx.recv_timeout(Duration::from_secs(2)).expect("avisa de novo a cada abertura");
    }
}
