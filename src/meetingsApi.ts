import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Platform = "meet" | "teams" | "zoom" | "whatsapp" | "presencial" | "outra";
export type MeetingMode = "remota" | "presencial";
export type TurnOrigin = "diretor" | "outros";
export type QuestionState = "pendente" | "respondida" | "virou_email";
export type NormState = "conferida" | "pendente" | "revogada";

export interface MeetingSummary {
  id: string;
  title: string;
  client_name: string;
  platform: Platform;
  mode: MeetingMode;
  started_at: string;
  ended_at: string | null;
  scope: string;
  cost_usd: number;
  client_key: string | null;
  expires_at: string;
  pending_questions: number;
  total_questions: number;
  turns_count: number;
  /** Por que a reunião foi interrompida (transcrição caiu, app fechado). `null` = fim normal. */
  end_reason: string | null;
  /** Ata aprovada. Opcional: o backend ainda não manda; sem ele a lista não mostra o estado. */
  minutes_approved: boolean;
  /** Já foi gravada. `false` = página criada antes da reunião. */
  recorded: boolean;
}

export type NoteKind = "text" | "title" | "item" | "todo" | "question";
/** Um bloco das anotações da página. */
export interface NoteBlock {
  kind: NoteKind;
  text: string;
  /** Quando foi escrito, se a reunião estava gravando. */
  at: string | null;
  done: boolean;
  /** A pergunta criada a partir deste bloco. */
  question_id: string | null;
}
export const note = (kind: NoteKind, text: string, at: string | null = null): NoteBlock => ({ kind, text, at, done: false, question_id: null });

export interface QuestionSource {
  norm_id: string;
  title: string;
  locator: string;
  excerpt: string;
  source_url: string;
  reviewed: string;
}

export interface MeetingQuestion {
  id: string;
  seq: number;
  excerpt: string;
  at_iso: string;
  state: QuestionState;
  answer: string | null;
  sources: QuestionSource[];
}

export interface MeetingTurn {
  id: string;
  seq: number;
  origin: TurnOrigin;
  at_iso: string;
  text: string;
}

export interface MeetingDetail {
  summary: MeetingSummary;
  participants: { id: string; name: string; email: string | null }[];
  consent: { recorded_at: string; participants: string; mode: MeetingMode; notice_text: string; confirmed: boolean } | null;
  turns: MeetingTurn[];
  questions: MeetingQuestion[];
  minutes: { id: string; draft: string; approved: boolean; updated_at: string } | null;
  related_emails: { id: string; account_id: string; from_name: string; from_email: string; subject: string; date_iso: string }[];
  notes: NoteBlock[];
  /** Intervalos sem gravação, em ms desde 1970: pausas e o tempo até continuar. */
  gaps: [number, number][];
}

/** Sem título, o backend guarda "Nova gravação"; na tela, ele aparece vazio. */
export const DEFAULT_TITLE = "Nova gravação";
export const titleOf = (m: { title: string }) => (m.title.trim() === DEFAULT_TITLE ? "" : m.title.trim());
export const SILENT_MIC = "Sua voz não está sendo gravada.";

export interface CreateMeetingInput {
  title: string;
  client_name: string;
  platform: Platform;
  mode: MeetingMode;
  scope: string;
  client_key: string | null;
  participants: { name: string; email: string | null }[];
  consent_confirmed: boolean;
  consent_notice_text: string;
}

export interface NormSummary {
  id: string;
  title: string;
  subject: string;
  source: string;
  state: NormState;
  published: string;
  effective: string;
  reviewed: string;
  chunks_count: number;
  is_valid_official: boolean;
}

export interface NormDetail {
  summary: NormSummary;
  chunks: { id: string; seq: number; locator: string; text: string }[];
}

export interface NormSearchHit {
  norm_id: string;
  title: string;
  source: string;
  locator: string;
  text: string;
  is_valid_official: boolean;
}

export interface TrainingItem {
  id: string;
  norm_id: string | null;
  topic: string;
  question: string;
  reference_text: string;
  concepts: string[];
  is_builtin: boolean;
  last_gaps: number | null;
}

export interface TrainingEvaluation {
  item_id: string;
  matched: string[];
  missing: string[];
  total: number;
  reference_text: string;
}

export interface BudgetStatus {
  month: string;
  spent_usd: number;
  limit_usd: number;
  fraction: number;
  warn: boolean;
  blocked: boolean;
  unlocked: boolean;
}

export interface OpenAiSettings {
  base_url: string;
  realtime_url: string;
  transcribe_model: string;
  answer_model: string;
  embed_model: string;
  /** Endereço próprio das respostas (ex.: 9Router). Vazio = OpenAI. */
  answer_url: string;
}

export interface OpenAiStatus {
  has_key: boolean;
  masked_key: string | null;
  masked_answer_key: string | null;
  settings: OpenAiSettings;
  budget: BudgetStatus;
  /** Aviso da conferência da chave ao salvar (rede fora, modelo indisponível). */
  key_warning?: string | null;
}

export type WhisperModel = "base" | "small" | "medium" | "large_v3_turbo";
/** Motor de transcrição. Ao vivo: o Parakeet, se baixado; senão a OpenAI. */
export type EngineId = "openai" | "parakeet" | "whisper_cpu";
export type LocalEngineId = Exclude<EngineId, "openai">;

export interface TranscriptionSettings {
  /** Motor local usado em "Transcrever de novo" e nas reuniões gravadas sem a OpenAI. */
  local_engine: LocalEngineId;
  local_model: WhisperModel;
  /** Só o canal Outros vai ao vivo; o canal Eu é transcrito no fim a partir da gravação. */
  live_only_others: boolean;
}

export interface EngineInfo {
  id: EngineId;
  name: string;
  available: boolean;
  unavailable_reason?: string | null;
  downloaded: boolean;
  approx_mb: number;
  recommended: boolean;
  /** Velocidade medida neste computador ou, antes da primeira transcrição, o que esperar. */
  speed_hint?: string | null;
}

export interface AudioDevice {
  /** Nulo = padrão do Windows. */
  id: string | null;
  name: string;
}

export interface MicrophoneInfo {
  devices: AudioDevice[];
  /** Nulo = segue o padrão do Windows. */
  chosen: { id: string; name: string } | null;
  chosen_connected: boolean;
  /** Nome da entrada que a gravação usará agora; nulo se não há nenhuma. */
  in_use: string | null;
  warning: string | null;
}

export interface TranscriptionInfo {
  settings: TranscriptionSettings;
  engines: EngineInfo[];
  local_available: boolean;
  model: { model: WhisperModel; downloaded: boolean; approx_mb: number; path: string };
  cost_per_hour_local: number;
  cost_per_hour_openai: number;
}

/** Checagem antes de gravar: o que vai acontecer com a transcrição. */
export interface Readiness {
  /** `live` = ao vivo; `after` = o motor local transcreve ao encerrar; `none` = só grava. */
  outcome: "live" | "after" | "none";
  /** O motor ao vivo, com `outcome` = `live`. */
  engine: EngineId | null;
  message: string | null;
  /** Motor local a oferecer para baixar. */
  download: { engine: LocalEngineId; name: string; approx_mb: number } | null;
  /** Por que as perguntas ficarão sem resposta sugerida; nulo = haverá resposta. */
  answers_off: string | null;
  no_credits: boolean;
}

/** Som durante a gravação, de 0 a 1. `mic_silent` = o microfone não está gravando a voz. */
export interface LiveLevel {
  mic: number;
  computer: number | null;
  mic_silent: boolean;
}

/** Nível do teste de som, de 0 a 1. `computer` nulo = reunião presencial. */
export interface SoundLevel {
  mic: number;
  computer: number | null;
  done: boolean;
}

/** Gravações que ficaram sem transcrição e o motor que as transcreveria agora. */
export interface PendingRecordings {
  items: { meeting_id: string; client_name: string; title: string; started_at: string }[];
  engine: EngineId | null;
  billed: boolean;
}

export interface RecordingInfo {
  has_recording: boolean;
  seconds: number;
}

export interface LiveStatus {
  meeting_id: string | null;
  paused: boolean;
}

/** Retrato do estado ao vivo, emitido pelo backend em `pauta://live-state`. */
export interface LiveSnapshot {
  meeting_id: string | null;
  paused: boolean;
  /** Encerramento pedido: o Pauta está salvando e transcrevendo o fim. */
  stopping: boolean;
  client: string;
  /** Início da gravação em ms desde 1970. */
  started_at: number;
  /** Tempo pausado até o retrato, contando a pausa em curso. */
  paused_ms: number;
  /** Só grava: nenhum motor acompanha ao vivo. */
  record_only: boolean;
  /** Intervalos sem gravação já fechados, em ms desde 1970. */
  gaps: [number, number][];
}

/** Tempo gravado (sem as pausas) no instante `atMs`, para a hora das falas e das anotações. */
export function recordedAt(atMs: number, startMs: number, gaps: [number, number][]): number {
  const off = gaps.reduce((n, [a, b]) => n + Math.max(0, Math.min(b, atMs) - a), 0);
  return Math.max(0, atMs - startMs - off);
}

/** Largura do medidor, de 0 a 100, em decibéis: fala baixa já aparece e fala alta não estoura. */
export const loudness = (rms: number) => (rms > 0 ? Math.round(Math.max(6, Math.min(100, ((20 * Math.log10(rms) + 50) / 45) * 100))) : 0);

/** Tempo gravado (sem as pausas) de um retrato recebido em `receivedAt` (ms). */
export function liveElapsed(s: LiveSnapshot, receivedAt: number, now = Date.now()): number {
  const end = s.paused || s.stopping ? receivedAt : now;
  return Math.max(0, end - s.started_at - s.paused_ms);
}

export function formatClock(ms: number): string {
  const s = Math.floor(ms / 1000);
  const p = (n: number) => String(n).padStart(2, "0");
  return s >= 3600 ? `${Math.floor(s / 3600)}:${p(Math.floor((s % 3600) / 60))}:${p(s % 60)}` : `${p(Math.floor(s / 60))}:${p(s % 60)}`;
}

/** Texto de "Copiar com citação", igual ao da gaveta do Agente. */
export function citationText(q: MeetingQuestion): string {
  const refs = q.sources.map((s) => `${s.title}, ${s.locator} (${s.source_url})`).join("; ");
  return `${q.answer ?? ""}\n\nFonte: ${refs}`;
}

export type LiveUpdate =
  | { kind: "partial"; origin: TurnOrigin; text: string }
  | { kind: "turn"; turn: MeetingTurn }
  | { kind: "question"; question: MeetingQuestion }
  /** Pergunta do cliente com base na norma: a resposta está sendo buscada. A pergunta pronta
   *  chega depois em `question`, com o mesmo `at_iso`. */
  | { kind: "searching"; excerpt: string; at_iso: string }
  | { kind: "cost"; month_spent_usd: number; month_limit_usd: number; warn: boolean }
  | { kind: "error"; message: string }
  /** Nenhuma voz captada desde o início: microfone ou saída de áudio errados. */
  | { kind: "no_voice"; message: string }
  | { kind: "reconnected"; origin: TurnOrigin }
  | { kind: "ended" }
  /** Só a outra parte foi ao vivo: o canal Eu foi transcrito da gravação depois do fim. */
  | { kind: "backfilled"; turns: number };

/** ✦ no painel: a resposta aprofundada, só com o que passou na conferência das citações. */
export interface Deepening {
  why: string[];
  who: { agent: string; action: string }[];
  /** Pontos que a base não cobre. */
  gaps: string[];
  sources: QuestionSource[];
  cost_usd: number;
}

export interface ContextSuggestion {
  title: string | null;
  client_name: string | null;
  client_key: string | null;
  client_evidence: string | null;
  participants: { name: string; email: string; evidence: string }[];
}

/** Trabalho da fila (transcrição da gravação, canal Eu no fim, download do modelo). */
export type JobKind = "transcribe_recording" | "transcribe_director" | "download_model";
export type JobState = "queued" | "running" | "done" | "failed" | "canceled";
export interface Job {
  id: string;
  kind: JobKind;
  meeting_id: string | null;
  state: JobState;
  /** Falas transcritas ou bytes baixados, de `total` (0 = ainda não se sabe). */
  done: number;
  total: number;
  error: string | null;
  created_at: string;
  /** Parâmetro do trabalho (o modelo, no download; o motor, na transcrição). */
  arg: string | null;
  /** Quando começou a rodar, em ms desde 1970. Base da estimativa de tempo restante. */
  started_at?: number | null;
}

export const jobIsOpen = (j: Job) => j.state === "queued" || j.state === "running";

export interface MeetingsApi {
  detectCallPlatform(): Promise<Platform | null>;
  suggestContext(meetingId: string): Promise<ContextSuggestion>;
  updateMeetingInfo(meetingId: string, title: string | null, platform: Platform | null): Promise<void>;
  addParticipant(meetingId: string, name: string, email: string | null): Promise<void>;
  setMeetingClient(meetingId: string, clientName: string, clientKey: string | null): Promise<void>;
  /** Texto do aviso LGPD: com chave, o da OpenAI; sem chave, o local. */
  getLgpdNotice(): Promise<string>;
  listMeetings(search: string, onlyPending: boolean): Promise<MeetingSummary[]>;
  listMeetingsForEmail(email: string): Promise<MeetingSummary[]>;
  getMeeting(meetingId: string): Promise<MeetingDetail>;
  createMeeting(input: CreateMeetingInput): Promise<MeetingSummary>;
  deleteMeeting(meetingId: string): Promise<void>;
  setQuestionState(questionId: string, value: QuestionState): Promise<void>;
  /** ✦ Aprofundar a resposta (chamada paga, sob demanda). */
  deepenQuestion(meetingId: string, questionId: string): Promise<Deepening>;
  saveMinutes(meetingId: string, draft: string, approved: boolean): Promise<unknown>;
  getLiveStatus(): Promise<LiveStatus>;
  /** Salva a página inteira. A janelinha só acrescenta, com `addNote`. */
  saveNotes(meetingId: string, blocks: NoteBlock[]): Promise<void>;
  addNote(meetingId: string, block: NoteBlock): Promise<void>;
  onNoteAdded(handler: (e: { meeting_id: string; block: NoteBlock }) => void): Promise<UnlistenFn>;
  /** Pergunta do cliente anotada à mão. Com `questionId`, só corrige o texto. */
  saveNotedQuestion(meetingId: string, questionId: string | null, text: string, atIso: string): Promise<MeetingQuestion>;
  /** Grava a página. `notice`: o aviso aos participantes, que fica com a reunião. Numa
   *  reunião encerrada, continua a gravação. */
  startLive(meetingId: string, notice?: string): Promise<LiveStatus>;
  pauseLive(paused: boolean): Promise<LiveStatus>;
  stopLive(): Promise<void>;
  /** Gravação local da reunião (blocos cifrados, uma trilha por canal). */
  getRecordingInfo(meetingId: string): Promise<RecordingInfo>;
  /** "Transcrever de novo": põe a transcrição da gravação na fila, com o motor escolhido. Devolve o id do trabalho. */
  transcribeRecording(meetingId: string, engine?: EngineId): Promise<string>;
  getTranscriptionInfo(): Promise<TranscriptionInfo>;
  setTranscriptionSettings(settings: TranscriptionSettings): Promise<TranscriptionInfo>;
  getMicrophoneInfo(): Promise<MicrophoneInfo>;
  /** Microfone das gravações; nulo volta ao padrão do Windows. */
  chooseMicrophone(deviceId: string | null): Promise<MicrophoneInfo>;
  /** Põe o download de um motor local na fila (só depois do consentimento). Devolve o id do trabalho. */
  downloadLocalModel(engine: LocalEngineId): Promise<string>;
  getReadiness(): Promise<Readiness>;
  /** Confere os créditos na OpenAI (uma chamada mínima) e devolve a checagem atualizada. */
  checkCredits(): Promise<Readiness>;
  /** Mede microfone e som do computador por até 20 s; os níveis chegam em `onSoundLevel`. */
  startSoundTest(mode: MeetingMode): Promise<void>;
  stopSoundTest(): Promise<void>;
  onSoundLevel(handler: (l: SoundLevel) => void): Promise<UnlistenFn>;
  getPendingRecordings(): Promise<PendingRecordings>;
  /** Põe todas as gravações sem transcrição na fila. Devolve quantas entraram. */
  transcribePending(): Promise<number>;
  listJobs(): Promise<Job[]>;
  cancelJob(jobId: string): Promise<Job>;
  /** Cada trabalho alterado (evento `pauta://jobs`). Para a lista inteira, use `onJobs`. */
  onJob(handler: (job: Job) => void): Promise<UnlistenFn>;
  onLive(handler: (u: LiveUpdate) => void): Promise<UnlistenFn>;
  getLiveState(): Promise<LiveSnapshot>;
  onLiveState(handler: (s: LiveSnapshot) => void): Promise<UnlistenFn>;
  onLiveLevel(handler: (l: LiveLevel) => void): Promise<UnlistenFn>;
  /** Janelinha: abrir a partir da página, e ajustar a altura ao conteúdo. */
  openPanel(): Promise<void>;
  fitPanel(height: number): Promise<void>;
  /** Bandeja e atalhos: abrir a janela principal, nova gravação (só abre o diálogo), sair. */
  showMainWindow(): Promise<void>;
  openNewRecording(mode: MeetingMode | null): Promise<void>;
  /** Mostra a janela principal na reunião (o "Revisar" do painel). */
  openMeetingInMain(meetingId: string): Promise<void>;
  onOpenMeeting(handler: (meetingId: string) => void): Promise<UnlistenFn>;
  quitApp(): Promise<void>;
  onOpenNewMeeting(handler: (mode: MeetingMode | null) => void): Promise<UnlistenFn>;
  onConfirmQuit(handler: () => void): Promise<UnlistenFn>;
  /** "Fila" no menu da bandeja: abrir a Fila de trabalhos. */
  onOpenDrawer(handler: () => void): Promise<UnlistenFn>;
  listNorms(): Promise<NormSummary[]>;
  getNorm(normId: string): Promise<NormDetail>;
  saveNorm(input: unknown): Promise<NormDetail>;
  deleteNorm(normId: string): Promise<void>;
  searchNorms(query: string, onlyValid: boolean): Promise<NormSearchHit[]>;
  importNormFile(input: {
    file_name: string; bytes: number[]; title: string; subject: string; source: string; published: string; effective: string;
  }): Promise<NormDetail>;
  listTraining(): Promise<TrainingItem[]>;
  submitTraining(itemId: string, answer: string): Promise<TrainingEvaluation>;
  getOpenAiStatus(): Promise<OpenAiStatus>;
  setOpenAiKey(key: string): Promise<OpenAiStatus>;
  deleteOpenAiKey(): Promise<OpenAiStatus>;
  setAnswerKey(key: string): Promise<OpenAiStatus>;
  deleteAnswerKey(): Promise<OpenAiStatus>;
  setOpenAiSettings(settings: OpenAiSettings): Promise<OpenAiStatus>;
  setMonthlyLimit(limitUsd: number): Promise<BudgetStatus>;
  unlockBudget(): Promise<BudgetStatus>;
}

const realApi: MeetingsApi = {
  detectCallPlatform: () => invoke("detect_call_platform"),
  suggestContext: (meetingId) => invoke("suggest_meeting_context", { meetingId }),
  updateMeetingInfo: (meetingId, title, platform) => invoke("update_meeting_info", { meetingId, title, platform }),
  addParticipant: (meetingId, name, email) => invoke("add_meeting_participant", { meetingId, name, email }),
  setMeetingClient: (meetingId, clientName, clientKey) => invoke("set_meeting_client", { meetingId, clientName, clientKey }),
  getLgpdNotice: () => invoke("get_lgpd_notice"),
  listMeetings: (search, onlyPending) => invoke("list_meetings", { search: search || null, onlyPending }),
  listMeetingsForEmail: (email) => invoke("list_meetings_for_email", { email }),
  getMeeting: (meetingId) => invoke("get_meeting", { meetingId }),
  createMeeting: (input) => invoke("create_meeting", { input }),
  deleteMeeting: (meetingId) => invoke("delete_meeting", { meetingId }),
  setQuestionState: (questionId, value) => invoke("set_question_state", { questionId, value }),
  deepenQuestion: (meetingId, questionId) => invoke("deepen_question", { meetingId, questionId }),
  saveMinutes: (meetingId, draft, approved) => invoke("save_minutes", { meetingId, draft, approved }),
  getLiveStatus: () => invoke("get_live_status"),
  saveNotes: (meetingId, blocks) => invoke("save_notes", { meetingId, blocks }),
  addNote: (meetingId, block) => invoke("add_note", { meetingId, block }),
  onNoteAdded: (handler) => listen<{ meeting_id: string; block: NoteBlock }>("pauta://note-added", (e) => handler(e.payload)),
  saveNotedQuestion: (meetingId, questionId, text, atIso) => invoke("save_noted_question", { meetingId, questionId, text, atIso }),
  startLive: (meetingId, notice) => invoke("start_live_meeting", { meetingId, notice: notice ?? null }),
  pauseLive: (paused) => invoke("pause_live_meeting", { paused }),
  stopLive: () => invoke("stop_live_meeting"),
  getRecordingInfo: (meetingId) => invoke("get_recording_info", { meetingId }),
  transcribeRecording: (meetingId, engine) => invoke("transcribe_recording", { meetingId, engine: engine ?? null }),
  getTranscriptionInfo: () => invoke("get_transcription_info"),
  setTranscriptionSettings: (settings) => invoke("set_transcription_settings", { settings }),
  getMicrophoneInfo: () => invoke("get_microphone_info"),
  chooseMicrophone: (deviceId) => invoke("choose_microphone", { deviceId }),
  downloadLocalModel: (engine) => invoke("download_local_model", { engine }),
  getReadiness: () => invoke("get_recording_readiness"),
  checkCredits: () => invoke("check_openai_credits"),
  startSoundTest: (mode) => invoke("start_sound_test", { mode }),
  stopSoundTest: () => invoke("stop_sound_test"),
  onSoundLevel: (handler) => listen<SoundLevel>("pauta://sound-level", (e) => handler(e.payload)),
  getPendingRecordings: () => invoke("get_pending_recordings"),
  transcribePending: () => invoke("transcribe_pending_recordings"),
  listJobs: () => invoke("list_jobs"),
  cancelJob: (jobId) => invoke("cancel_job", { jobId }),
  onJob: (handler) => listen<Job>("pauta://jobs", (e) => handler(e.payload)),
  onLive: (handler) => listen<LiveUpdate>("pauta://meeting-live", (e) => handler(e.payload)),
  getLiveState: () => invoke("get_live_state"),
  onLiveState: (handler) => listen<LiveSnapshot>("pauta://live-state", (e) => handler(e.payload)),
  onLiveLevel: (handler) => listen<LiveLevel>("pauta://live-level", (e) => handler(e.payload)),
  openPanel: () => invoke("open_panel"),
  fitPanel: (height) => invoke("fit_panel", { height }),
  showMainWindow: () => invoke("show_main_window"),
  openNewRecording: (mode) => invoke("open_new_recording", { mode }),
  openMeetingInMain: (meetingId) => invoke("open_meeting_in_main", { meetingId }),
  onOpenMeeting: (handler) => listen<string>("pauta://open-meeting", (e) => handler(e.payload)),
  quitApp: () => invoke("quit_app"),
  onOpenNewMeeting: (handler) => listen<MeetingMode | null>("pauta://open-new-meeting", (e) => handler(e.payload)),
  onConfirmQuit: (handler) => listen("pauta://confirm-quit", () => handler()),
  onOpenDrawer: (handler) => listen("pauta://open-drawer", () => handler()),
  listNorms: () => invoke("list_norms"),
  getNorm: (normId) => invoke("get_norm", { normId }),
  saveNorm: (input) => invoke("save_norm", { input }),
  deleteNorm: (normId) => invoke("delete_norm", { normId }),
  searchNorms: (query, onlyValid) => invoke("search_norms", { query, onlyValid }),
  importNormFile: (input) => invoke("import_norm_file", { input }),
  listTraining: () => invoke("list_training"),
  submitTraining: (itemId, answer) => invoke("submit_training_answer", { itemId, answer }),
  getOpenAiStatus: () => invoke("get_openai_status"),
  setOpenAiKey: (key) => invoke("set_openai_key", { key }),
  deleteOpenAiKey: () => invoke("delete_openai_key"),
  setAnswerKey: (key) => invoke("set_answer_key", { key }),
  deleteAnswerKey: () => invoke("delete_answer_key"),
  setOpenAiSettings: (settings) => invoke("set_openai_settings", { settings }),
  setMonthlyLimit: (limitUsd) => invoke("set_monthly_limit", { limitUsd }),
  unlockBudget: () => invoke("unlock_budget"),
};

/* Simulação usada APENAS fora do Tauri (verificação visual no navegador). */
function createMock(): MeetingsApi {
  const today = new Date();
  const at = (daysAgo: number, hh: number, mm: number) =>
    new Date(today.getFullYear(), today.getMonth(), today.getDate() - daysAgo, hh, mm).toISOString();
  const notice =
    "Esta reunião será transcrita ao vivo. O áudio será enviado aos servidores da OpenAI (EUA) durante a chamada e a transcrição fica guardada cifrada neste computador por 90 dias.";
  const cite: QuestionSource = {
    norm_id: "n1",
    title: "LC 214/2025",
    locator: "art. 381",
    excerpt: "[Trecho de exemplo da base legal — no app vem da norma conferida.]",
    source_url: "https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp214.htm",
    reviewed: "2026-12-10",
  };
  const details: MeetingDetail[] = [
    {
      summary: {
        id: "m1", title: "Transição CBS 2027 e cláusula de reajuste", client_name: "Cliente Exemplo Ltda",
        platform: "teams", mode: "remota", started_at: at(0, 14, 0), ended_at: at(0, 14, 42),
        scope: "Revisar a cláusula 7.2 do contrato de fornecimento e créditos de uso e consumo.",
        cost_usd: 0.84, client_key: "clienteexemplo.com.br", expires_at: at(-90, 14, 0),
        pending_questions: 1, total_questions: 2, turns_count: 8, end_reason: null, minutes_approved: false, recorded: true,
      },
      participants: [{ id: "p1", name: "Marina Lopes", email: "marina@clienteexemplo.com.br" }],
      consent: { recorded_at: at(0, 14, 0), participants: "Marina Lopes", mode: "remota", notice_text: notice, confirmed: true },
      turns: [
        { id: "t1", seq: 1, origin: "outros", at_iso: at(0, 14, 2), text: "Queremos alinhar a cláusula 7.2 antes de assinar." },
        { id: "t2", seq: 2, origin: "diretor", at_iso: at(0, 14, 4), text: "Vamos separar o impacto da transição e a regra de crédito." },
        { id: "t3", seq: 3, origin: "outros", at_iso: at(0, 14, 9), text: "Perfeito. O fornecedor quer repassar a CBS cheia já em janeiro." },
        { id: "t4", seq: 4, origin: "diretor", at_iso: at(0, 14, 12), text: "Em 2027 a CBS entra com alíquota plena, então o repasse precisa estar no contrato." },
        { id: "t5", seq: 5, origin: "outros", at_iso: at(0, 14, 15), text: "E o estoque que compramos em 2026?" },
        { id: "t6", seq: 6, origin: "outros", at_iso: at(0, 14, 18), text: "Temos crédito de CBS sobre o estoque de abertura?" },
        { id: "t7", seq: 7, origin: "diretor", at_iso: at(0, 14, 21), text: "Há regra específica para o estoque de abertura; vou conferir o artigo." },
        { id: "t8", seq: 8, origin: "outros", at_iso: at(0, 14, 26), text: "Precisamos ajustar o preço líquido já na renovação de janeiro?" },
      ],
      questions: [
        { id: "q1", seq: 1, excerpt: "Temos crédito de CBS sobre o estoque de abertura?", at_iso: at(0, 14, 18), state: "respondida",
          answer: "Pode haver crédito sobre o estoque de abertura, observados inventário e escrituração [1].", sources: [cite] },
        { id: "q2", seq: 2, excerpt: "Precisamos ajustar o preço líquido já na renovação de janeiro?", at_iso: at(0, 14, 26), state: "pendente",
          answer: "Sim, se o contrato não prever o repasse: o preço líquido muda com a alíquota da CBS a partir de 2027 [1].", sources: [cite] },
      ],
      minutes: { id: "a1", draft: "Escopo: revisão da cláusula 7.2.\nPendências: enviar minuta revisada (Diretor).", approved: false, updated_at: at(0, 15, 0) },
      related_emails: [
        { id: "e1", account_id: "gmail", from_name: "Marina Lopes", from_email: "marina@clienteexemplo.com.br", subject: "Contrato — cláusula 7.2", date_iso: at(1, 9, 10) },
      ],
      notes: [note("title", "Pontos da reunião"), note("item", "Cláusula 7.2: repasse da CBS", at(0, 14, 9)), { ...note("todo", "Enviar a minuta revisada", at(0, 14, 13)), done: true }, note("todo", "Conferir o artigo do estoque de abertura", at(0, 14, 21)), note("text", "")],
      gaps: [],
    },
    {
      summary: {
        id: "m2", title: "Impacto do split payment no capital de giro", client_name: "Varejo Sul Ltda",
        platform: "presencial", mode: "presencial", started_at: at(1, 16, 0), ended_at: at(1, 16, 50),
        scope: "Simular a retenção na liquidação financeira.", cost_usd: 0.52, client_key: null, expires_at: at(-89, 16, 0),
        pending_questions: 0, total_questions: 0, turns_count: 0,
        end_reason: "A conta da OpenAI está sem créditos ou atingiu a cota da API. (insufficient_quota)", minutes_approved: false, recorded: true,
      },
      participants: [{ id: "p2", name: "Paulo Mendes", email: null }],
      consent: { recorded_at: at(1, 16, 0), participants: "Paulo Mendes", mode: "presencial", notice_text: notice, confirmed: true },
      turns: [], questions: [], minutes: null, related_emails: [], notes: [], gaps: [],
    },
    {
      summary: {
        id: "m3", title: "Imposto Seletivo e frota", client_name: "Grupo Gama Logística",
        platform: "meet", mode: "remota", started_at: at(3, 10, 0), ended_at: at(3, 10, 38),
        scope: "Incidência do Imposto Seletivo sobre a renovação da frota.", cost_usd: 0, client_key: null, expires_at: at(-87, 10, 0),
        pending_questions: 0, total_questions: 0, turns_count: 2, end_reason: null, minutes_approved: true, recorded: true,
      },
      participants: [], consent: { recorded_at: at(3, 10, 0), participants: "", mode: "remota", notice_text: notice, confirmed: true },
      turns: [
        { id: "t31", seq: 1, origin: "outros", at_iso: at(3, 10, 3), text: "A troca dos caminhões entra no Imposto Seletivo?" },
        { id: "t32", seq: 2, origin: "diretor", at_iso: at(3, 10, 5), text: "Veículos de carga têm tratamento próprio; vou mandar a referência." },
      ],
      questions: [], minutes: { id: "a3", draft: "Escopo: Imposto Seletivo na frota.\nEncaminhamento: enviar a referência por e-mail.", approved: true, updated_at: at(3, 11, 0) },
      related_emails: [], notes: [], gaps: [],
    },
    {
      summary: {
        id: "m4", title: "Regime de transição 2029–2032", client_name: "Épsilon Engenharia",
        platform: "zoom", mode: "remota", started_at: at(5, 9, 30), ended_at: at(5, 10, 25),
        scope: "", cost_usd: 1.1, client_key: null, expires_at: at(-85, 9, 30),
        pending_questions: 0, total_questions: 0, turns_count: 0, end_reason: null, minutes_approved: true, recorded: true,
      },
      participants: [], consent: null, turns: [], questions: [],
      minutes: { id: "a4", draft: "Assuntos: transição 2029–2032.", approved: true, updated_at: at(5, 11, 0) }, related_emails: [], notes: [], gaps: [],
    },
  ];
  const norms: NormSummary[] = [
    { id: "n1", title: "LC 214/2025 — IBS, CBS e Imposto Seletivo", subject: "Reforma", source: cite.source_url, state: "conferida",
      published: "2025-01-16", effective: "2025-01-16", reviewed: "2026-12-10", chunks_count: 4, is_valid_official: true },
    { id: "n2", title: "EC 132/2023 — Reforma Tributária", subject: "Reforma", source: "https://www.planalto.gov.br/ccivil_03/constituicao/emendas/emc/emc132.htm",
      state: "pendente", published: "2023-12-20", effective: "2023-12-20", reviewed: "", chunks_count: 3, is_valid_official: false },
  ];
  const training: TrainingItem[] = [
    { id: "tr1", norm_id: "n1", topic: "Estoque de abertura", question: "O contribuinte pode apurar crédito de CBS sobre o estoque existente na extinção do PIS e da Cofins?",
      reference_text: "LC 214/2025, art. 381", concepts: ["estoque", "inventario", "escrituracao"], is_builtin: true, last_gaps: null },
  ];
  const budget: BudgetStatus = { month: "2026-12", spent_usd: 14.2, limit_usd: 50, fraction: 0.284, warn: false, blocked: false, unlocked: false };
  const settings: OpenAiSettings = {
    base_url: "https://api.openai.com/v1", realtime_url: "wss://api.openai.com/v1/realtime?intent=transcription",
    transcribe_model: "gpt-live-transcribe", answer_model: "gpt-5.4-mini", embed_model: "text-embedding-3-small", answer_url: "",
  };
  const find = (id: string) => details.find((d) => d.summary.id === id)!;
  const fail = (msg: string) => Promise.reject(msg);
  const pendingOf = (d: MeetingDetail) => d.questions.filter((q) => q.state === "pendente").length;
  // Gravação simulada: uma conversa roteirizada para ver o fluxo sem microfone nem OpenAI.
  let liveHandler: ((u: LiveUpdate) => void) | null = null;
  let stateHandler: ((s: LiveSnapshot) => void) | null = null;
  const idle: LiveSnapshot = { meeting_id: null, paused: false, stopping: false, client: "", started_at: 0, paused_ms: 0, record_only: false, gaps: [] };
  let mockState: LiveSnapshot = { ...idle };
  let mockPausedAt = 0;
  const snapshot = (): LiveSnapshot => {
    const closed = mockState.gaps.reduce((n, [a, b]) => n + b - a, 0);
    return { ...mockState, gaps: [...mockState.gaps], paused_ms: closed + (mockPausedAt ? Date.now() - mockPausedAt : 0) };
  };
  const emitState = () => stateHandler?.(snapshot());
  let levelTimer = 0;
  let levelHandler: ((l: LiveLevel) => void) | null = null;
  let tSettings: TranscriptionSettings = { local_engine: "parakeet", local_model: "small", live_only_others: false };
  // Demonstração: o padrão do Windows é a Mixagem estéreo, para mostrar o aviso.
  const MIX = "Mixagem estéreo (Realtek Audio)";
  const MICS: AudioDevice[] = [
    { id: null, name: "Padrão do Windows" },
    { id: "mix", name: MIX },
    { id: "headset", name: "Microfone (Headset USB)" },
  ];
  let micId: string | null = null;
  const micInfo = (): MicrophoneInfo => {
    const chosen = MICS.find((m) => m.id !== null && m.id === micId);
    const in_use = chosen?.name ?? MIX;
    return {
      devices: MICS,
      chosen: chosen ? { id: chosen.id!, name: chosen.name } : null,
      chosen_connected: true,
      in_use,
      warning: in_use === MIX ? "Esta entrada grava o som do computador, não a sua voz. Escolha outro microfone." : null,
    };
  };
  const ENGINES: EngineInfo[] = [
    { id: "openai", name: "OpenAI", available: true, downloaded: true, approx_mb: 0, recommended: false, speed_hint: "Em tempo real, na nuvem." },
    { id: "parakeet", name: "Parakeet", available: true, downloaded: false, approx_mb: 671, recommended: true, speed_hint: "O mais rápido e o mais preciso dos locais." },
    { id: "whisper_cpu", name: "Whisper no processador", available: true, downloaded: false, approx_mb: 465, recommended: false, speed_hint: "Mais lento." },
  ];
  // Demonstração: conta sem créditos e nenhum motor local baixado, o pior caso da checagem.
  const mockReady = (): Readiness => {
    const ready = (id: EngineId) => ENGINES.some((e) => e.id === id && e.downloaded);
    const base = {
      engine: null, no_credits: true,
      answers_off: "Perguntas sem resposta sugerida: a conta da OpenAI está sem créditos. Elas ficam guardadas nas pendentes.",
      download: { engine: "parakeet" as const, name: "Parakeet", approx_mb: 671 },
    };
    if (ready("parakeet")) return { ...base, outcome: "live", engine: "parakeet", message: null, download: null };
    if (ready("whisper_cpu")) return { ...base, outcome: "after", message: "A conversa não aparece durante a reunião: o Whisper transcreve ao encerrar." };
    return { ...base, outcome: "none", message: "A reunião só será gravada. Dá para transcrever depois, com o motor deste computador." };
  };
  const mockPending = (): PendingRecordings => {
    const items = details
      .filter((d) => d.summary.recorded && d.summary.ended_at && !d.summary.turns_count && !jobs.some((j) => j.meeting_id === d.summary.id && jobIsOpen(j)))
      .map((d) => ({ meeting_id: d.summary.id, client_name: d.summary.client_name, title: d.summary.title, started_at: d.summary.started_at }));
    return { items, engine: ENGINES.find((e) => e.id !== "openai" && e.downloaded)?.id ?? null, billed: false };
  };
  let soundHandler: ((l: SoundLevel) => void) | null = null;
  let soundTimer = 0;
  const endSound = (mode: MeetingMode = "remota") => {
    if (!soundTimer) return;
    window.clearInterval(soundTimer);
    soundTimer = 0;
    soundHandler?.({ mic: 0, computer: mode === "remota" ? 0 : null, done: true });
  };
  // Fila simulada: um trabalho por vez, com progresso e cancelamento. As falas novas só
  // substituem as atuais quando a transcrição termina.
  const jobs: Job[] = [];
  const jobHandlers = new Set<(j: Job) => void>();
  const canceled = new Set<string>();
  const emitJob = (j: Job) => jobHandlers.forEach((h) => h({ ...j }));
  let jobsBusy = false;
  const sleep = (ms: number) => new Promise((r) => window.setTimeout(r, ms));
  const runJobs = async () => {
    if (jobsBusy) return;
    jobsBusy = true;
    for (let j = jobs.find((x) => x.state === "queued"); j; j = jobs.find((x) => x.state === "queued")) {
      j.state = "running";
      j.started_at = Date.now();
      const download = j.kind === "download_model";
      const eng = ENGINES.find((e) => e.id === j!.arg);
      j.total = download ? (eng?.approx_mb ?? 500) * 1048576 : 35;
      emitJob(j);
      const d = j.meeting_id ? details.find((x) => x.summary.id === j!.meeting_id) : undefined;
      const fresh: MeetingTurn[] = [];
      const steps = download ? 20 : j.total;
      for (let i = 1; i <= steps && !canceled.has(j.id); i++) {
        await sleep(download ? 250 : 400);
        fresh.push({ id: `t${Date.now()}${i}`, seq: i, origin: i % 2 ? "outros" : "diretor", at_iso: new Date().toISOString(), text: `Fala transcrita da gravação, número ${i}.` });
        j.done = download ? Math.round((j.total * i) / steps) : i;
        emitJob(j);
      }
      j.state = canceled.has(j.id) ? "canceled" : "done";
      if (j.state === "done" && download && eng) eng.downloaded = true;
      if (j.state === "done" && d && j.kind === "transcribe_recording") {
        d.turns = fresh;
        d.summary.turns_count = fresh.length;
      }
      emitJob(j);
    }
    jobsBusy = false;
  };
  const enqueue = (kind: JobKind, meetingId: string | null, arg: string | null): string => {
    const open = jobs.find((x) => jobIsOpen(x) && x.kind === kind && x.meeting_id === meetingId && x.arg === arg);
    if (open) return open.id;
    const j: Job = { id: `j${Date.now()}-${jobs.length}`, kind, meeting_id: meetingId, state: "queued", done: 0, total: 0, error: null, created_at: new Date().toISOString(), arg, started_at: null };
    jobs.push(j);
    emitJob(j);
    void runJobs();
    return j.id;
  };
  const tInfo = (): TranscriptionInfo => {
    const ch = tSettings.live_only_others ? 1 : 2;
    const local = ENGINES.find((e) => e.id === tSettings.local_engine)!;
    return {
      settings: { ...tSettings },
      engines: ENGINES.map((e) => ({ ...e })),
      local_available: true,
      model: { model: tSettings.local_model, downloaded: local.downloaded, approx_mb: local.approx_mb, path: "" },
      cost_per_hour_local: 0,
      cost_per_hour_openai: 0.017 * 60 * ch,
    };
  };
  let liveId: string | null = null;
  let liveTimers: number[] = [];
  // A busca e a pergunta pronta compartilham o horário da fala, como no backend.
  let askedAt = "";
  const script: [number, LiveUpdate | (() => LiveUpdate)][] = [
    [2500, { kind: "partial", origin: "outros", text: "Bom dia, aqui é a Marina, da Cliente…" }],
    [4500, () => turn("outros", "Bom dia, aqui é a Marina, da Cliente Exemplo.")],
    [8000, () => turn("diretor", "Bom dia, Marina. Pode falar.")],
    [12000, () => turn("outros", "Como fica a cláusula 7.2 na transição do IBS?")],
    [12200, () => ({ kind: "searching", excerpt: "Como fica a cláusula 7.2 na transição do IBS?", at_iso: (askedAt = new Date().toISOString()) })],
    [14000, () => ({
      kind: "question",
      question: { id: `q${Date.now()}`, seq: 1, excerpt: "Como fica a cláusula 7.2 na transição do IBS?", at_iso: askedAt, state: "pendente", answer: "Na transição, o contrato deve prever o repasse do IBS conforme o cronograma de alíquotas [1].", sources: [cite] },
    })],
    [15000, { kind: "cost", month_spent_usd: 14.31, month_limit_usd: 50, warn: false }],
    [18000, () => turn("diretor", "Isso. O cronograma vai de 2029 a 2032.")],
    [22000, () => turn("outros", "E o crédito do estoque de abertura entra quando?")],
  ];
  const turn = (origin: "outros" | "diretor", text: string): LiveUpdate => {
    const d = find(liveId!);
    const t = { id: `t${Date.now()}`, seq: d.turns.length + 1, origin, at_iso: new Date().toISOString(), text };
    d.turns.push(t);
    d.summary.turns_count = d.turns.length;
    return { kind: "turn", turn: t };
  };
  return {
    detectCallPlatform: async () => "teams",
    suggestContext: async (id) => {
      const d = find(id);
      const said = d.turns.some((t) => /marina/i.test(t.text));
      const known = d.participants.some((p) => p.email === "marina@clienteexemplo.com.br");
      return {
        title: d.summary.title === DEFAULT_TITLE && d.questions[0] ? "Como fica a cláusula 7.2 na transição do IBS" : null,
        client_name: said && !d.summary.client_name ? "Cliente Exemplo Ltda" : null,
        client_key: said && !d.summary.client_name ? "clienteexemplo.com.br" : null,
        client_evidence: said && !d.summary.client_name ? "3 e-mail(s) de @clienteexemplo.com.br na Entrada" : null,
        participants: said && !known ? [{ name: "Marina Lopes", email: "marina@clienteexemplo.com.br", evidence: "“Marina” foi dito na conversa; 3 e-mail(s) de marina@clienteexemplo.com.br na Entrada" }] : [],
      };
    },
    updateMeetingInfo: async (id, title, platform) => {
      const d = find(id);
      if (title) d.summary.title = title;
      if (platform) d.summary.platform = platform;
    },
    addParticipant: async (id, name, email) => {
      find(id).participants.push({ id: `p${Date.now()}`, name, email });
    },
    setMeetingClient: async (id, name, key) => {
      find(id).summary.client_name = name;
      find(id).summary.client_key = key;
    },
    getLgpdNotice: async () =>
      "Esta reunião será gravada e transcrita neste computador. O áudio fica gravado cifrado neste computador e não é enviado a nenhum serviço externo. O áudio e a transcrição ficam guardados por 90 dias e podem ser excluídos a qualquer momento.",
    listMeetings: async (search, onlyPending) =>
      details
        .map((d) => ({ ...d.summary }))
        .filter((m) => !onlyPending || m.pending_questions > 0)
        .filter((m) => !search || `${m.client_name} ${m.title} ${m.scope}`.toLowerCase().includes(search.toLowerCase())),
    listMeetingsForEmail: async (email) => {
      const e = email.toLowerCase();
      const dom = e.split("@")[1] ?? "";
      return details
        .filter((d) => d.participants.some((p) => p.email && (p.email === e || p.email.endsWith(`@${dom}`))))
        .map((d) => d.summary);
    },
    getMeeting: async (id) => {
      const d = details.find((x) => x.summary.id === id);
      return d ? structuredClone(d) : fail("Reunião não encontrada.");
    },
    createMeeting: async (input) => {
      const now = new Date();
      const summary: MeetingSummary = {
        id: `m${now.getTime()}`, title: input.title || DEFAULT_TITLE, client_name: input.client_name, platform: input.platform, mode: input.mode,
        started_at: now.toISOString(), ended_at: null, scope: input.scope, cost_usd: 0, client_key: null,
        expires_at: new Date(now.getTime() + 90 * 86400000).toISOString(), pending_questions: 0, total_questions: 0, turns_count: 0, end_reason: null,
        minutes_approved: false, recorded: input.consent_confirmed,
      };
      details.unshift({ summary, participants: [], consent: null, turns: [], questions: [], minutes: null, related_emails: [], notes: [], gaps: [] });
      return { ...summary };
    },
    deleteMeeting: async (id) => {
      const i = details.findIndex((d) => d.summary.id === id);
      if (i >= 0) details.splice(i, 1);
    },
    setQuestionState: async (qid, value) => {
      for (const d of details)
        for (const q of d.questions)
          if (q.id === qid) {
            q.state = value;
            d.summary.pending_questions = pendingOf(d);
          }
    },
    saveMinutes: async (id, draft, approved) => {
      const d = find(id);
      d.minutes = { id: "a", draft, approved, updated_at: new Date().toISOString() };
      d.summary.minutes_approved = approved;
    },
    getLiveStatus: async () => ({ meeting_id: liveId, paused: false }),
    saveNotes: async (id, blocks) => {
      find(id).notes = structuredClone(blocks);
    },
    addNote: async (id, block) => {
      find(id).notes.push({ ...block });
    },
    onNoteAdded: async () => () => {},
    saveNotedQuestion: async (id, qid, text, at_iso) => {
      const d = find(id);
      let q = d.questions.find((x) => x.id === qid);
      if (q) q.excerpt = text;
      else {
        q = { id: `q${Date.now()}`, seq: d.questions.length + 1, excerpt: text, at_iso, state: "pendente", answer: null, sources: [] };
        d.questions.push(q);
      }
      d.summary.total_questions = d.questions.length;
      d.summary.pending_questions = pendingOf(d);
      return { ...q };
    },
    startLive: async (id, notice) => {
      const m = find(id);
      const now = Date.now();
      const again = m.summary.ended_at;
      if (again) m.gaps.push([Date.parse(again), now]);
      else m.summary.started_at = new Date(now).toISOString();
      if (notice) m.consent = { recorded_at: new Date(now).toISOString(), participants: "", mode: m.summary.mode, notice_text: notice, confirmed: true };
      Object.assign(m.summary, { recorded: true, ended_at: null, end_reason: null });
      liveId = id;
      const only = mockReady().outcome !== "live";
      let n = 0;
      levelTimer = window.setInterval(() => {
        n++;
        const talk = (k: number) => (mockPausedAt ? 0 : 0.02 + 0.08 * Math.abs(Math.sin(n / k)));
        const broken = micInfo().warning !== null;
        levelHandler?.({ mic: broken ? 0 : n % 60 < 25 ? talk(3) : 0, computer: n % 60 > 30 ? talk(4) : 0, mic_silent: broken && n > 20 });
      }, 120);
      liveTimers = (only || again ? [] : script).map(([ms, u]) =>
        window.setTimeout(() => {
          const ev = typeof u === "function" ? u() : u;
          if (ev.kind === "question") {
            const d = find(id);
            d.questions.push(ev.question);
            d.summary.total_questions = d.questions.length;
            d.summary.pending_questions = pendingOf(d);
          }
          liveHandler?.(ev);
        }, ms),
      );
      mockState = { ...idle, meeting_id: id, client: m.summary.client_name, started_at: Date.parse(m.summary.started_at), record_only: only, gaps: m.gaps };
      mockPausedAt = 0;
      emitState();
      return { meeting_id: id, paused: false };
    },
    pauseLive: async (paused) => {
      const now = Date.now();
      if (paused && !mockPausedAt) mockPausedAt = now;
      if (!paused && mockPausedAt) mockState.gaps.push([mockPausedAt, now]), (mockPausedAt = 0);
      mockState.paused = paused;
      emitState();
      return { meeting_id: liveId, paused };
    },
    stopLive: async () => {
      liveTimers.forEach((t) => window.clearTimeout(t));
      window.clearInterval(levelTimer);
      mockState.stopping = true;
      emitState();
      await sleep(500);
      const id = liveId;
      if (id) {
        const m = find(id);
        if (mockPausedAt) m.gaps.push([mockPausedAt, Date.now()]);
        m.summary.ended_at = new Date().toISOString();
        if (!m.turns.length && ENGINES[1].downloaded) enqueue("transcribe_recording", id, "parakeet");
      }
      liveId = null;
      liveHandler?.({ kind: "ended" });
      mockState = { ...idle };
      mockPausedAt = 0;
      emitState();
    },
    getLiveState: async () => snapshot(),
    onLiveLevel: async (h) => {
      levelHandler = h;
      return () => (levelHandler = null);
    },
    openPanel: async () => {},
    fitPanel: async () => {},
    onLiveState: async (h) => {
      stateHandler = h;
      return () => (stateHandler = null);
    },
    showMainWindow: async () => {},
    openNewRecording: async () => {},
    openMeetingInMain: async () => {},
    onOpenMeeting: async () => () => {},
    deepenQuestion: async () => {
      await new Promise((r) => setTimeout(r, 1500));
      return {
        why: ["Exemplo da demonstração: na transição, o crédito acompanha o tributo efetivamente pago na aquisição."],
        who: [{ agent: "Cliente", action: "separar as notas por período antes do fechamento." }],
        gaps: ["Prazo da separação."],
        sources: [],
        cost_usd: 0,
      };
    },
    quitApp: async () => {},
    onOpenNewMeeting: async () => () => {},
    onConfirmQuit: async () => () => {},
    onOpenDrawer: async () => () => {},
    getRecordingInfo: async (id) =>
      details.some((d) => d.summary.id === id && d.summary.ended_at) ? { has_recording: true, seconds: 1840 } : { has_recording: false, seconds: 0 },
    transcribeRecording: async (id, engine) => enqueue("transcribe_recording", id, engine ?? tSettings.local_engine),
    getTranscriptionInfo: async () => tInfo(),
    setTranscriptionSettings: async (st) => {
      tSettings = { ...st };
      return tInfo();
    },
    getMicrophoneInfo: async () => micInfo(),
    chooseMicrophone: async (id) => {
      micId = id;
      return micInfo();
    },
    downloadLocalModel: async (engine) => enqueue("download_model", null, engine),
    getReadiness: async () => mockReady(),
    checkCredits: async () => (await sleep(600), mockReady()),
    // Demonstração: só o microfone capta; o som do computador fica mudo.
    startSoundTest: async (mode) => {
      endSound(mode);
      let n = 0;
      soundTimer = window.setInterval(() => {
        if (++n > 80) return endSound(mode);
        soundHandler?.({ mic: n % 25 < 15 ? 0.02 + 0.08 * Math.abs(Math.sin(n / 3)) : 0, computer: mode === "remota" ? 0 : null, done: false });
      }, 100);
    },
    stopSoundTest: async () => endSound(),
    onSoundLevel: async (h) => {
      soundHandler = h;
      return () => (soundHandler = null);
    },
    getPendingRecordings: async () => mockPending(),
    transcribePending: async () => {
      const p = mockPending();
      if (!p.engine) return fail("Nenhum motor de transcrição está pronto. Baixe o motor local em Preferências.");
      p.items.forEach((i) => enqueue("transcribe_recording", i.meeting_id, p.engine));
      return p.items.length;
    },
    listJobs: async () => jobs.map((j) => ({ ...j })),
    cancelJob: async (id) => {
      const j = jobs.find((x) => x.id === id)!;
      if (j.state === "queued") {
        j.state = "canceled";
        emitJob(j);
      } else if (j.state === "running") canceled.add(id);
      return { ...j };
    },
    onJob: async (h) => {
      jobHandlers.add(h);
      return () => jobHandlers.delete(h);
    },
    onLive: async (h) => {
      liveHandler = h;
      return () => (liveHandler = null);
    },
    listNorms: async () => norms,
    getNorm: async (id) => ({ summary: norms.find((n) => n.id === id)!, chunks: [] }),
    saveNorm: () => fail("Prévia no navegador."),
    deleteNorm: () => fail("Prévia no navegador."),
    searchNorms: async (query) =>
      query.trim()
        ? [{ norm_id: "n1", title: "LC 214/2025", source: "https://www.planalto.gov.br/ccivil_03/leis/lcp/lcp214.htm", locator: "art. 26", text: "Exemplo da API simulada: trecho da norma que mencionaria “" + query + "”.", is_valid_official: true }]
        : [],
    importNormFile: () => fail("Prévia no navegador: importação só no app."),
    listTraining: async () => training,
    submitTraining: async (itemId, answer) => {
      const it = training.find((t) => t.id === itemId)!;
      const norm = answer.normalize("NFD").replace(/[̀-ͯ]/g, "").toLowerCase();
      const matched = it.concepts.filter((c) => norm.includes(c));
      return { item_id: itemId, matched, missing: it.concepts.filter((c) => !matched.includes(c)), total: it.concepts.length, reference_text: it.reference_text };
    },
    getOpenAiStatus: async () => ({ has_key: false, masked_key: null, masked_answer_key: null, settings, budget }),
    setOpenAiKey: () => fail("Prévia no navegador: a chave só é guardada no app."),
    setAnswerKey: () => fail("Prévia no navegador: a chave só é guardada no app."),
    deleteAnswerKey: async () => ({ has_key: false, masked_key: null, masked_answer_key: null, settings, budget }),
    deleteOpenAiKey: async () => ({ has_key: false, masked_key: null, masked_answer_key: null, settings, budget }),
    setOpenAiSettings: async () => ({ has_key: false, masked_key: null, masked_answer_key: null, settings, budget }),
    setMonthlyLimit: async (v) => ({ ...budget, limit_usd: v }),
    unlockBudget: async () => budget,
  };
}

const isTauriRuntime =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in (window as unknown as Record<string, unknown>);

export const meetingsApi: MeetingsApi = isTauriRuntime ? realApi : createMock();
/** Modo de demonstração: fora do Tauri, com dados de exemplo. */
export const isDemo = !isTauriRuntime;

/**
 * Assina a fila de trabalhos: chama `handler` com a lista inteira (na ordem da fila) logo
 * ao assinar e a cada trabalho alterado, que vem em `changed`. Serve à tela da reunião,
 * às Preferências e a quem mais mostrar a fila (lateral, bandeja).
 */
export async function onJobs(handler: (jobs: Job[], changed: Job | null) => void): Promise<UnlistenFn> {
  let list: Job[] = [];
  let ready = false;
  const early: Job[] = [];
  const apply = (j: Job) => {
    const i = list.findIndex((x) => x.id === j.id);
    if (i >= 0) list[i] = j;
    else list.push(j);
  };
  const off = await meetingsApi.onJob((j) => {
    if (!ready) return void early.push(j);
    apply(j);
    handler([...list], j);
  });
  list = await meetingsApi.listJobs().catch(() => []);
  early.forEach(apply);
  ready = true;
  handler([...list], null);
  return off;
}

/** Posição na fila (1 = o que está rodando ou o próximo). */
export const jobPosition = (jobs: Job[], id: string) => jobs.filter(jobIsOpen).findIndex((j) => j.id === id) + 1;
