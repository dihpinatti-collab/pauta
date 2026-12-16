//! Ícone na bandeja do Windows, o painel do clique esquerdo e os atalhos globais.
//!
//! O painel junta o que eram o flyout e a barra mínima: gravar (com o aviso LGPD à vista),
//! Pausar/Retomar, Encerrar, os cartões de pergunta e a conversa ao vivo. Fica ancorado
//! acima da bandeja, por cima das outras janelas, e fora da captura de tela (quem vê a
//! tela compartilhada não vê o painel). Tudo aqui só lê e muda o estado ao vivo pelo
//! `LiveState`; a gravação em si continua em `commands_meetings`.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::image::Image;
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

use crate::commands::AppState;
use crate::commands_meetings::{emit_live_state, LiveState};
use crate::error::PautaResult;
use crate::jobs::{Job, JobKind, JobState};
use crate::live_state::{badge_rgba, dot_rgba, LiveSnapshot, TrayMode};

/// A janela principal abre o diálogo de nova reunião; carga: "presencial", "remota" ou nulo.
pub const OPEN_NEW_EVENT: &str = "pauta://open-new-meeting";
/// A janela principal pede confirmação para sair com gravação em andamento.
pub const CONFIRM_QUIT_EVENT: &str = "pauta://confirm-quit";
/// A janela principal abre uma reunião; carga: o id.
pub const OPEN_MEETING_EVENT: &str = "pauta://open-meeting";
/// A janela principal abre a gaveta da Reunião, onde a fila aparece.
pub const OPEN_DRAWER_EVENT: &str = "pauta://open-drawer";

const TRAY_ID: &str = "pauta";
const PANEL: &str = "painel";
const PANEL_W: f64 = 348.0;
/// Margem entre o painel e as bordas da área de trabalho (acima da barra de tarefas).
const PANEL_MARGIN: f64 = 12.0;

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
    /// Reunião para a qual o painel já abriu sozinho (abre uma vez por gravação).
    panel_opened_for: Mutex<Option<String>>,
    /// Sem gravação, o painel some ao perder o foco; um clique no ícone logo depois não deve reabri-lo.
    panel_hidden_at: Mutex<Option<Instant>>,
    /// Quando o painel foi mostrado pela última vez (a perda de foco logo em seguida não o fecha).
    panel_shown_at: Mutex<Option<Instant>>,
    /// Altura que o conteúdo do painel pede; `None` = ainda não informada.
    panel_h: Mutex<Option<f64>>,
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        force_visible(&w);
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
    // Mostrar a janela cria de novo o botão dela na barra de tarefas, sem o ponto.
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        taskbar_dot(&app);
    });
}

/// Ponto sobre o botão do Pauta na barra de tarefas: vermelho gravando, âmbar em pausa.
#[cfg(windows)]
fn taskbar_dot(app: &AppHandle) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
    let (Some(w), Some(st)) = (app.get_webview_window("main"), app.try_state::<ShellState>()) else { return };
    let mode = st.live.lock().unwrap().0.unwrap_or(TrayMode::Parado);
    let color = matches!(mode, TrayMode::Gravando | TrayMode::Pausado).then(|| mode.badge_color()).flatten();
    let px = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as u32;
    if let Err(e) = w.set_overlay_icon(color.map(|c| Image::new_owned(dot_rgba(px, c), px, px))) {
        log::warn!("ponto na barra de tarefas indisponível: {e}");
    }
}

#[cfg(not(windows))]
fn taskbar_dot(_app: &AppHandle) {
    let _ = dot_rgba;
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
        // O painel grava direto, com o aviso LGPD à vista.
        "nova" => show_panel(app, true),
        "pausar" => toggle_pause(app),
        "encerrar" => {
            // Um clique só; o painel mostra que encerrou e oferece continuar gravando.
            if app.state::<LiveState>().request_stop() {
                emit_live_state(app);
            }
            show_panel(app, true);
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

/// Encaixa o painel no canto da área de trabalho do monitor principal, acima da bandeja,
/// com a altura que o conteúdo pede.
fn place_panel(w: &tauri::WebviewWindow) {
    let Ok(Some(m)) = w.primary_monitor() else { return };
    let scale = m.scale_factor();
    let area = m.work_area();
    let (ax, ay) = (area.position.x as f64 / scale, area.position.y as f64 / scale);
    let (aw, ah) = (area.size.width as f64 / scale, area.size.height as f64 / scale);
    let wanted = *w.state::<ShellState>().panel_h.lock().unwrap();
    let h = wanted.unwrap_or(320.0).clamp(96.0, (ah - 2.0 * PANEL_MARGIN).max(96.0));
    let _ = w.set_size(tauri::LogicalSize::new(PANEL_W, h));
    let _ = w.set_position(tauri::LogicalPosition::new(ax + aw - PANEL_W - PANEL_MARGIN, ay + ah - h - PANEL_MARGIN));
}

/// Mostra o painel. `focus`: tomar o foco (clique na bandeja) ou não (abriu sozinho ao gravar).
fn show_panel(app: &AppHandle, focus: bool) {
    let Some(w) = app.get_webview_window(PANEL) else { return };
    place_panel(&w);
    *app.state::<ShellState>().panel_shown_at.lock().unwrap() = Some(Instant::now());
    let _ = w.show();
    if focus {
        let _ = w.set_focus();
    }
}

fn toggle_panel(app: &AppHandle) {
    let Some(w) = app.get_webview_window(PANEL) else { return };
    if w.is_visible().unwrap_or(false) {
        let _ = w.hide();
        return;
    }
    let st = app.state::<ShellState>();
    let just_hidden = st.panel_hidden_at.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_millis(250));
    if !just_hidden {
        show_panel(app, true);
    }
}

/// Tira a janela da captura de tela: no compartilhamento, o cliente não vê o painel.
#[cfg(windows)]
fn exclude_from_capture(w: &tauri::WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};
    let Ok(h) = w.hwnd() else { return };
    let ok = unsafe { SetWindowDisplayAffinity(h.0 as windows_sys::Win32::Foundation::HWND, WDA_EXCLUDEFROMCAPTURE) };
    if ok == 0 {
        log::warn!("o painel não pôde ser tirado da captura de tela (Windows anterior ao 10 2004?)");
    }
}

#[cfg(not(windows))]
fn exclude_from_capture(_w: &tauri::WebviewWindow) {}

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

/// O desenho feito para o tamanho da bandeja (16 px em 100%): reduzido pelo Windows, borra.
fn tray_base_icon(app: &AppHandle) -> Option<Image<'static>> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
        match unsafe { GetSystemMetrics(SM_CXSMICON) } {
            16 => return Some(tauri::include_image!("icons/bandeja-16.png")),
            20 => return Some(tauri::include_image!("icons/bandeja-20.png")),
            24 => return Some(tauri::include_image!("icons/bandeja-24.png")),
            _ => {}
        }
    }
    app.default_window_icon().map(|i| Image::new_owned(i.rgba().to_vec(), i.width(), i.height()))
}

/// Monta a bandeja, o painel (escondido) e os atalhos globais. Chamado no `setup`.
pub fn setup(app: &tauri::App) -> tauri::Result<()> {
    let handle = app.handle();
    app.manage(ShellState::default());
    let st = handle.state::<ShellState>();
    if let Some(icon) = tray_base_icon(handle) {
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
                toggle_panel(tray.app_handle());
            }
        });
    if let Some(icon) = icon_for(handle, TrayMode::Parado) {
        tray = tray.icon(icon);
    }
    tray.build(app)?;

    let panel = WebviewWindowBuilder::new(app, PANEL, WebviewUrl::App("painel.html".into()))
        .title("Pauta")
        .inner_size(PANEL_W, 600.0)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        .on_navigation(|url| crate::links::is_allowed_app_origin(url))
        .build()?;
    exclude_from_capture(&panel);
    let ph = handle.clone();
    let pw = panel.clone();
    panel.on_window_event(move |e| {
        // Sem gravação, o painel é um menu: some ao perder o foco. Gravando, fica à vista
        // até o diretor recolhê-lo.
        // Logo depois de abrir, o Windows às vezes devolve o foco a quem o tinha: essa perda
        // não conta, senão o painel fecharia sozinho antes de o diretor o ver.
        if let WindowEvent::Focused(false) = e {
            let st = ph.state::<ShellState>();
            let just_shown = st.panel_shown_at.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_millis(500));
            if !just_shown && !ph.state::<LiveState>().is_live() {
                let _ = pw.hide();
                *ph.state::<ShellState>().panel_hidden_at.lock().unwrap() = Some(Instant::now());
            }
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
                    show_panel(app, true);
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

/// Ícone, dica e menu da bandeja acompanham o estado ao vivo; o painel abre sozinho uma
/// vez no começo de cada gravação (se a preferência estiver ligada).
pub fn on_live_state(app: &AppHandle, s: &LiveSnapshot) {
    let mode = TrayMode::of(s);
    let Some(st) = app.try_state::<ShellState>() else { return };
    *st.live.lock().unwrap() = (Some(mode), s.client.clone());
    *st.snap.lock().unwrap() = Some((s.clone(), now_ms()));
    refresh_icon(app);
    refresh_menu(app);
    let Some(id) = s.meeting_id.clone() else {
        *st.panel_opened_for.lock().unwrap() = None;
        return;
    };
    let mut opened = st.panel_opened_for.lock().unwrap();
    if opened.as_deref() == Some(id.as_str()) {
        return;
    }
    *opened = Some(id);
    drop(opened);
    let wanted = app.try_state::<AppState>().map(|a| a.db.get_show_minibar().unwrap_or(true)).unwrap_or(true);
    if wanted {
        show_panel(app, false);
    }
}

// ---------- Comandos das janelas novas ----------

/// O painel diz a altura do seu conteúdo; a janela acompanha, presa ao canto de baixo.
#[tauri::command]
pub fn fit_panel(app: AppHandle, height: f64) {
    if !height.is_finite() {
        return;
    }
    *app.state::<ShellState>().panel_h.lock().unwrap() = Some(height.ceil());
    if let Some(w) = app.get_webview_window(PANEL) {
        place_panel(&w);
    }
}

/// Abre a janelinha a partir da página (botão na barra da gravação).
#[tauri::command]
pub fn open_panel(app: AppHandle) {
    show_panel(&app, true);
}

#[tauri::command]
pub fn show_main_window(app: AppHandle) {
    show_main(&app);
}

/// "Revisar" no painel: a janela principal abre a reunião que acabou de ser gravada.
#[tauri::command]
pub fn open_meeting_in_main(app: AppHandle, meeting_id: String) {
    show_main(&app);
    let _ = app.emit_to("main", OPEN_MEETING_EVENT, meeting_id);
}

/// `mode`: "presencial", "remota" ou nulo. Só abre o diálogo; o aviso LGPD acontece lá.
#[tauri::command]
pub fn open_new_recording(app: AppHandle, mode: Option<String>) {
    let mode = mode.filter(|m| m == "presencial" || m == "remota");
    open_new(&app, mode.as_deref());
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
    taskbar_dot(app);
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
