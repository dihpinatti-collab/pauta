//! Ícone na bandeja do Windows, o flyout do clique esquerdo, a barra mínima durante a
//! gravação e os atalhos globais. Tudo aqui só lê e muda o estado ao vivo pelo
//! `LiveState`; a gravação em si continua em `commands_meetings`.
//!
//! Nova gravação nunca começa por aqui: a bandeja e o flyout só abrem a janela principal
//! no diálogo de nova reunião, onde o aviso de consentimento (LGPD) é obrigatório.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::image::Image;
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::LogicalSize;
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use tauri_plugin_positioner::{Position, WindowExt};

use crate::commands::AppState;
use crate::commands_meetings::{emit_live_state, LiveState};
use crate::error::PautaResult;
use crate::jobs::{Job, JobKind, JobState};
use crate::live_state::{badge_rgba, LiveSnapshot, TrayMode};

/// A janela principal abre o diálogo de nova reunião; carga: "presencial", "remota" ou nulo.
pub const OPEN_NEW_EVENT: &str = "pauta://open-new-meeting";
/// A janela principal pede confirmação para sair com gravação em andamento.
pub const CONFIRM_QUIT_EVENT: &str = "pauta://confirm-quit";
/// O flyout abre já com a confirmação de encerrar (pedido pelo menu da bandeja).
pub const CONFIRM_STOP_EVENT: &str = "pauta://confirm-stop";
/// A janela principal abre a gaveta da Reunião, onde a fila aparece.
pub const OPEN_DRAWER_EVENT: &str = "pauta://open-drawer";

const TRAY_ID: &str = "pauta";
const FLYOUT: &str = "flyout";
const MINIBAR: &str = "minibar";
const FLYOUT_W: f64 = 300.0;
const FLYOUT_IDLE_H: f64 = 116.0;
const FLYOUT_LIVE_H: f64 = 172.0;

/// Itens do menu que mudam com o estado e o que a bandeja precisa lembrar.
#[derive(Default)]
pub struct ShellState {
    /// Chave do último menu montado; o menu só é refeito quando ela muda.
    menu_key: Mutex<String>,
    /// Último retrato ao vivo e a hora (ms) em que chegou, para o relógio da dica.
    snap: Mutex<Option<(LiveSnapshot, i64)>>,
    /// Último estado ao vivo (modo do ícone e cliente), para recompor a dica quando a fila muda.
    live: Mutex<(Option<TrayMode>, String)>,
    /// Trabalhos abertos (na fila ou rodando), pelo id, na ordem em que chegaram.
    jobs: Mutex<BTreeMap<String, Job>>,
    /// Ícone original em RGBA, base das variações com ponto.
    base_icon: Mutex<Option<(Vec<u8>, u32, u32)>>,
    /// Reunião em que o diretor escondeu a barra mínima.
    minibar_hidden_for: Mutex<Option<String>>,
    /// O flyout some ao perder o foco; um clique no ícone logo depois não deve reabri-lo.
    flyout_hidden_at: Mutex<Option<Instant>>,
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        force_visible(&w);
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Confere no próprio Windows se a janela está visível e, se não estiver, a mostra.
/// Devolve `true` quando estava escondida. Reforço do `show()` do Tauri: se o estado
/// guardado por ele não bater com o do Windows, a janela aparece mesmo assim.
#[cfg(windows)]
pub fn force_visible(w: &tauri::WebviewWindow) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindowVisible, ShowWindow, SW_SHOW};
    let Ok(h) = w.hwnd() else { return false };
    let h = h.0 as windows_sys::Win32::Foundation::HWND;
    // SAFETY: `h` é a janela viva desta `WebviewWindow`.
    unsafe {
        if IsWindowVisible(h) != 0 {
            return false;
        }
        ShowWindow(h, SW_SHOW);
    }
    true
}

#[cfg(not(windows))]
pub fn force_visible(_w: &tauri::WebviewWindow) -> bool {
    false
}

/// Abre a janela principal no diálogo de nova reunião, com o modo já escolhido.
pub fn open_new(app: &AppHandle, mode: Option<&str>) {
    show_main(app);
    let _ = app.emit_to("main", OPEN_NEW_EVENT, mode);
}

fn toggle_pause(app: &AppHandle) {
    if app.state::<LiveState>().set_paused(None).is_ok() {
        emit_live_state(app);
    }
}

/// Sair: sem gravação, encerra já; com gravação, a janela principal confirma antes.
fn quit(app: &AppHandle) {
    if app.state::<LiveState>().is_live() {
        show_main(app);
        let _ = app.emit_to("main", CONFIRM_QUIT_EVENT, ());
    } else {
        app.exit(0);
    }
}

fn on_menu(app: &AppHandle, ev: MenuEvent) {
    match ev.id().as_ref() {
        "nova" => open_new(app, None),
        "pausar" => toggle_pause(app),
        "encerrar" => {
            // A confirmação acontece no flyout, ancorado na bandeja.
            show_flyout(app);
            let _ = app.emit_to(FLYOUT, CONFIRM_STOP_EVENT, ());
        }
        "abrir" => show_main(app),
        "fila" => {
            show_main(app);
            let _ = app.emit_to("main", OPEN_DRAWER_EVENT, ());
        }
        "sair" => quit(app),
        _ => {}
    }
}

fn show_flyout(app: &AppHandle) {
    let Some(w) = app.get_webview_window(FLYOUT) else { return };
    let _ = w.move_window(Position::TrayCenter);
    let _ = w.show();
    let _ = w.set_focus();
}

fn toggle_flyout(app: &AppHandle) {
    let Some(w) = app.get_webview_window(FLYOUT) else { return };
    if w.is_visible().unwrap_or(false) {
        let _ = w.hide();
        return;
    }
    let st = app.state::<ShellState>();
    let just_hidden = st.flyout_hidden_at.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_millis(250));
    if !just_hidden {
        show_flyout(app);
    }
}

fn icon_for(app: &AppHandle, mode: TrayMode) -> Option<Image<'static>> {
    let st = app.state::<ShellState>();
    let base = st.base_icon.lock().unwrap();
    let (rgba, w, h) = base.as_ref()?;
    let px = match mode.badge_color() {
        Some(c) => badge_rgba(rgba, *w, *h, c),
        None => rgba.clone(),
    };
    Some(Image::new_owned(px, *w, *h))
}

/// Monta a bandeja, o flyout (escondido) e os atalhos globais. Chamado no `setup`.
pub fn setup(app: &tauri::App) -> tauri::Result<()> {
    let handle = app.handle();
    app.manage(ShellState::default());
    let st = handle.state::<ShellState>();
    if let Some(icon) = handle.default_window_icon() {
        *st.base_icon.lock().unwrap() = Some((icon.rgba().to_vec(), icon.width(), icon.height()));
    }

    let menu = build_menu(handle, false, false, None)?;

    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Pauta")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu)
        .on_tray_icon_event(|tray: &TrayIcon, ev| {
            tauri_plugin_positioner::on_tray_event(tray.app_handle(), &ev);
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                toggle_flyout(tray.app_handle());
            }
        });
    if let Some(icon) = icon_for(handle, TrayMode::Parado) {
        tray = tray.icon(icon);
    }
    tray.build(app)?;

    let flyout = WebviewWindowBuilder::new(app, FLYOUT, WebviewUrl::App("flyout.html".into()))
        .title("Pauta")
        .inner_size(FLYOUT_W, FLYOUT_IDLE_H)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .on_navigation(|url| crate::links::is_allowed_app_origin(url))
        .build()?;
    let fh = handle.clone();
    let fw = flyout.clone();
    flyout.on_window_event(move |e| {
        if let WindowEvent::Focused(false) = e {
            let _ = fw.hide();
            *fh.state::<ShellState>().flyout_hidden_at.lock().unwrap() = Some(Instant::now());
        }
    });

    let pause_key = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyP);
    let new_key = Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyG);
    handle.plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(move |app, sc, ev| {
                if ev.state() != ShortcutState::Pressed {
                    return;
                }
                if *sc == pause_key {
                    toggle_pause(app);
                } else if *sc == new_key {
                    open_new(app, None);
                }
            })
            .build(),
    )?;
    // Outro programa pode já ter o atalho; o Pauta segue sem ele.
    for key in [pause_key, new_key] {
        if let Err(e) = handle.global_shortcut().register(key) {
            log::warn!("atalho global {key:?} indisponível: {e}");
        }
    }
    // Trabalhos que voltaram para a fila na abertura (o worker sobe antes da bandeja).
    if let Some(q) = handle.try_state::<std::sync::Arc<crate::jobs::JobQueue>>() {
        for j in q.list().unwrap_or_default() {
            on_job(handle, &j);
        }
    }
    // O relógio da dica anda sem eventos: reescreve a dica a cada 30 s enquanto grava.
    let tick = handle.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            refresh_icon(&tick);
        }
    });
    Ok(())
}

/// Ícone, dica e menu da bandeja e a barra mínima acompanham o estado ao vivo.
pub fn on_live_state(app: &AppHandle, s: &LiveSnapshot) {
    let mode = TrayMode::of(s);
    let Some(st) = app.try_state::<ShellState>() else { return };
    *st.live.lock().unwrap() = (Some(mode), s.client.clone());
    let live = matches!(mode, TrayMode::Gravando | TrayMode::Pausado);
    *st.snap.lock().unwrap() = Some((s.clone(), now_ms()));
    refresh_icon(app);
    refresh_menu(app);
    if let Some(w) = app.get_webview_window(FLYOUT) {
        let _ = w.set_size(LogicalSize::new(FLYOUT_W, if live { FLYOUT_LIVE_H } else { FLYOUT_IDLE_H }));
    }

    // Criar e fechar janelas fora da thread do comando: no Windows, criar janela dentro
    // de um comando síncrono trava.
    let app = app.clone();
    match s.meeting_id.clone() {
        None => {
            *st.minibar_hidden_for.lock().unwrap() = None;
            tauri::async_runtime::spawn(async move {
                if let Some(w) = app.get_webview_window(MINIBAR) {
                    let _ = w.destroy();
                }
            });
        }
        Some(id) => {
            let hidden = st.minibar_hidden_for.lock().unwrap().as_deref() == Some(id.as_str());
            let wanted = app.try_state::<AppState>().map(|a| a.db.get_show_minibar().unwrap_or(true)).unwrap_or(true);
            if hidden || !wanted || app.get_webview_window(MINIBAR).is_some() {
                return;
            }
            tauri::async_runtime::spawn(async move {
                if app.get_webview_window(MINIBAR).is_none() {
                    if let Err(e) = open_minibar(&app) {
                        log::warn!("barra mínima não abriu: {e}");
                    }
                }
            });
        }
    }
}

fn open_minibar(app: &AppHandle) -> tauri::Result<()> {
    let (w, h) = (360.0, 40.0);
    let mut b = WebviewWindowBuilder::new(app, MINIBAR, WebviewUrl::App("minibar.html".into()))
        .title("Pauta · gravação")
        .inner_size(w, h)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .on_navigation(|url| crate::links::is_allowed_app_origin(url));
    if let Some(m) = app.primary_monitor()? {
        let scale = m.scale_factor();
        let width = m.size().width as f64 / scale;
        let x = m.position().x as f64 / scale + (width - w) / 2.0;
        let y = m.position().y as f64 / scale + 8.0;
        b = b.position(x, y);
    }
    b.build()?;
    Ok(())
}

// ---------- Comandos das janelas novas ----------

#[tauri::command]
pub fn show_main_window(app: AppHandle) {
    show_main(&app);
}

/// `mode`: "presencial", "remota" ou nulo. Só abre o diálogo; o aviso LGPD acontece lá.
#[tauri::command]
pub fn open_new_recording(app: AppHandle, mode: Option<String>) {
    let mode = mode.filter(|m| m == "presencial" || m == "remota");
    open_new(&app, mode.as_deref());
}

/// Esconde a barra mínima até o fim desta reunião.
#[tauri::command]
pub fn hide_minibar(app: AppHandle, shell: State<'_, ShellState>, live: State<'_, LiveState>) {
    *shell.minibar_hidden_for.lock().unwrap() = live.snapshot().meeting_id;
    tauri::async_runtime::spawn(async move {
        if let Some(w) = app.get_webview_window(MINIBAR) {
            let _ = w.destroy();
        }
    });
}

/// Sair de verdade. Com gravação, pede o fim e espera até 5 s para o áudio ser salvo.
#[tauri::command]
pub async fn quit_app(app: AppHandle) -> PautaResult<()> {
    let live = app.state::<LiveState>();
    if live.request_stop() {
        emit_live_state(&app);
        for _ in 0..50 {
            if !live.is_live() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    app.exit(0);
    Ok(())
}

/// Texto curto de um trabalho para a dica e o menu: "transcrevendo 40%".
fn job_text(j: &Job) -> String {
    let what = match j.kind {
        JobKind::DownloadModel => "baixando o modelo",
        JobKind::TranscribeRecording | JobKind::TranscribeDirector => "transcrevendo",
    };
    if j.state == JobState::Running && j.total > 0 {
        format!("{what} {}%", (j.done * 100 / j.total).min(100))
    } else {
        what.to_string()
    }
}

/// Ícone e dica: a reunião ao vivo manda; sem ela, a fila aberta mostra "processando".
fn refresh_icon(app: &AppHandle) {
    let Some(st) = app.try_state::<ShellState>() else { return };
    let (live_mode, client) = st.live.lock().unwrap().clone();
    let live_mode = live_mode.unwrap_or(TrayMode::Parado);
    let jobs = st.jobs.lock().unwrap();
    let (mode, tip) = if live_mode == TrayMode::Parado && !jobs.is_empty() {
        let first = jobs.values().find(|j| j.state == JobState::Running).or_else(|| jobs.values().next()).unwrap();
        let more = if jobs.len() > 1 { format!(" · {} na fila", jobs.len()) } else { String::new() };
        (TrayMode::Processando, format!("Pauta · {}{more}", job_text(first)))
    } else {
        (live_mode, live_tip(&st, live_mode, &client))
    };
    drop(jobs);
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(tip));
        if let Some(icon) = icon_for(app, mode) {
            let _ = tray.set_icon(Some(icon));
        }
    }
}

/// Um trabalho da fila mudou: atualiza o item "Trabalhos na fila", o ícone e a dica.
pub fn on_job(app: &AppHandle, job: &Job) {
    let Some(st) = app.try_state::<ShellState>() else { return };
    {
        let mut jobs = st.jobs.lock().unwrap();
        if matches!(job.state, JobState::Queued | JobState::Running) {
            jobs.insert(job.id.clone(), job.clone());
        } else {
            jobs.remove(&job.id);
        }
    }
    refresh_menu(app);
    refresh_icon(app);
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Tempo gravado (sem pausas) do último retrato, como "H:MM:SS".
fn live_clock(st: &ShellState) -> String {
    let Some((s, at)) = st.snap.lock().unwrap().clone() else { return String::new() };
    let end = if s.paused || s.stopping { at } else { now_ms() };
    let secs = ((end - s.started_at - s.paused_ms).max(0)) / 1000;
    format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

/// Dica: gravando mostra cliente e relógio; senão, "Pauta".
fn live_tip(st: &ShellState, mode: TrayMode, client: &str) -> String {
    match mode {
        TrayMode::Gravando | TrayMode::Pausado => {
            let client = client.trim();
            let who = if client.is_empty() { "Pauta" } else { client };
            let state = if mode == TrayMode::Pausado { " · pausada" } else { "" };
            format!("{who} · {}{state}", live_clock(st))
        }
        TrayMode::Processando => mode.tooltip(client),
        TrayMode::Parado => "Pauta".into(),
    }
}

/// Texto da linha da fila no menu; nulo quando não há trabalho.
fn fila_text(jobs: &BTreeMap<String, Job>) -> Option<String> {
    match jobs.len() {
        0 => None,
        1 => Some(format!("Fila: {}", job_text(jobs.values().next().unwrap()))),
        n => Some(format!("Fila: {n} trabalhos")),
    }
}

/// Menu enxuto: Abrir, Nova gravação (parado) ou Pausar/Retomar e Encerrar (gravando),
/// a fila só com trabalho, separador e Sair.
fn build_menu(app: &AppHandle, live: bool, paused: bool, fila: Option<&str>) -> tauri::Result<Menu<Wry>> {
    let abrir = MenuItem::with_id(app, "abrir", "Abrir o Pauta", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let sair = MenuItem::with_id(app, "sair", "Sair", true, None::<&str>)?;
    let nova = MenuItem::with_id(app, "nova", "Nova gravação", true, None::<&str>)?;
    let pausar = MenuItem::with_id(app, "pausar", if paused { "Retomar" } else { "Pausar" }, true, None::<&str>)?;
    let encerrar = MenuItem::with_id(app, "encerrar", "Encerrar", true, None::<&str>)?;
    let fila_item = match fila {
        Some(t) => Some(MenuItem::with_id(app, "fila", t, true, None::<&str>)?),
        None => None,
    };
    let mut items: Vec<&dyn tauri::menu::IsMenuItem<Wry>> = vec![&abrir];
    if live {
        items.push(&pausar);
        items.push(&encerrar);
    } else {
        items.push(&nova);
    }
    if let Some(f) = fila_item.as_ref() {
        items.push(f);
    }
    items.push(&sep);
    items.push(&sair);
    Menu::with_items(app, &items)
}

/// Refaz o menu da bandeja quando o estado ou a fila mudam.
fn refresh_menu(app: &AppHandle) {
    let Some(st) = app.try_state::<ShellState>() else { return };
    let (live, paused) = match st.live.lock().unwrap().0 {
        Some(TrayMode::Gravando) => (true, false),
        Some(TrayMode::Pausado) => (true, true),
        _ => (false, false),
    };
    let fila = fila_text(&st.jobs.lock().unwrap());
    let key = format!("{live}|{paused}|{}", fila.as_deref().unwrap_or(""));
    {
        let mut last = st.menu_key.lock().unwrap();
        if *last == key {
            return;
        }
        *last = key;
    }
    if let (Some(tray), Ok(menu)) = (app.tray_by_id(TRAY_ID), build_menu(app, live, paused, fila.as_deref())) {
        let _ = tray.set_menu(Some(menu));
    }
}
