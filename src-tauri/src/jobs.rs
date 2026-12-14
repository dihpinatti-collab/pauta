//! Fila de trabalhos demorados: transcrever a gravação de uma reunião, transcrever o
//! canal Eu no fim da reunião e baixar um modelo local.
//!
//! Um só worker, numa thread própria com prioridade abaixo do normal e um runtime
//! tokio só dela: nada roda na thread principal (a da janela) nem no runtime dos
//! comandos. Um trabalho por vez, porque o whisper já ocupa a CPU sozinho.
//!
//! Cada trabalho fica no SQLite (tabela `jobs`); se o app fechar no meio, o trabalho
//! que estava rodando volta para a fila na próxima abertura e retoma do progresso
//! gravado. Cancelar é uma flag conferida entre falas e entre blocos do download.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use rusqlite::{params, OptionalExtension, Row};
use serde::Serialize;

use crate::db::Database;
use crate::error::{PautaError, PautaResult};
use crate::transcription::BoxFuture;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    /// "Transcrever depois": a gravação inteira, substituindo as falas.
    TranscribeRecording,
    /// "Só a outra parte ao vivo": o canal Eu, da gravação, depois do fim da reunião.
    TranscribeDirector,
    /// Baixar o modelo local do whisper (o nome do modelo vai em `arg`).
    DownloadModel,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
    Canceled,
}

impl JobKind {
    fn as_str(self) -> &'static str {
        match self {
            JobKind::TranscribeRecording => "transcribe_recording",
            JobKind::TranscribeDirector => "transcribe_director",
            JobKind::DownloadModel => "download_model",
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "transcribe_director" => JobKind::TranscribeDirector,
            "download_model" => JobKind::DownloadModel,
            _ => JobKind::TranscribeRecording,
        }
    }
}

impl JobState {
    fn as_str(self) -> &'static str {
        match self {
            JobState::Queued => "queued",
            JobState::Running => "running",
            JobState::Done => "done",
            JobState::Failed => "failed",
            JobState::Canceled => "canceled",
        }
    }
    fn parse(s: &str) -> Self {
        match s {
            "running" => JobState::Running,
            "done" => JobState::Done,
            "failed" => JobState::Failed,
            "canceled" => JobState::Canceled,
            _ => JobState::Queued,
        }
    }
    pub fn finished(self) -> bool {
        matches!(self, JobState::Done | JobState::Failed | JobState::Canceled)
    }
}

/// Um trabalho como a interface o vê (evento `pauta://jobs` e `list_jobs`).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Job {
    pub id: String,
    pub kind: JobKind,
    pub meeting_id: Option<String>,
    pub state: JobState,
    /// Progresso: falas transcritas ou bytes baixados, de `total` (0 = ainda não se sabe).
    pub done: u64,
    pub total: u64,
    pub error: Option<String>,
    pub created_at: String,
    /// Parâmetro do trabalho: o modelo, no download; o motor, na transcrição da gravação;
    /// o horário da posição zero das trilhas, no canal Eu.
    pub arg: Option<String>,
    /// Quando o trabalho começou a rodar (ms desde 1970), para a interface estimar o
    /// tempo restante. `None` enquanto está na fila. Numa retomada, é a hora da retomada.
    pub started_at: Option<i64>,
}

/// O que o worker entrega a quem executa um trabalho.
pub struct JobCtx {
    cancel: Arc<AtomicBool>,
    progress: Box<dyn Fn(u64, u64) + Send + Sync>,
    /// Progresso já gravado: na retomada depois de um reinício, o que vem antes disso
    /// já está no banco e não é refeito.
    pub resume_from: u64,
}

impl JobCtx {
    /// Contexto avulso (testes e chamadas fora da fila).
    pub fn new(cancel: Arc<AtomicBool>, resume_from: u64, progress: impl Fn(u64, u64) + Send + Sync + 'static) -> Self {
        Self { cancel, resume_from, progress: Box::new(progress) }
    }
    pub fn canceled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
    pub fn progress(&self, done: u64, total: u64) {
        (self.progress)(done, total)
    }
}

/// Executa um trabalho. Produção: `commands_meetings`; testes: motores falsos.
pub trait JobRunner: Send + Sync {
    fn run<'a>(&'a self, job: &'a Job, ctx: &'a JobCtx) -> BoxFuture<'a, PautaResult<()>>;
}

type OnChange = Arc<dyn Fn(&Job) + Send + Sync>;

pub struct JobQueue {
    db: Arc<Database>,
    /// Flags de cancelamento dos trabalhos ainda não terminados.
    cancels: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pending: Mutex<bool>,
    wake: Condvar,
    on_change: OnChange,
}

impl JobQueue {
    /// Abre a fila: o que estava rodando quando o app fechou volta para a fila.
    pub fn new(db: Arc<Database>, on_change: impl Fn(&Job) + Send + Sync + 'static) -> PautaResult<Arc<Self>> {
        db.requeue_running_jobs()?;
        Ok(Arc::new(Self {
            db,
            cancels: Mutex::new(HashMap::new()),
            pending: Mutex::new(true),
            wake: Condvar::new(),
            on_change: Arc::new(on_change),
        }))
    }

    /// Põe um trabalho no fim da fila. Se já houver um igual na fila ou rodando, devolve
    /// esse em vez de duplicar.
    pub fn enqueue(&self, kind: JobKind, meeting_id: Option<&str>, arg: Option<&str>) -> PautaResult<Job> {
        if let Some(j) = self.db.find_open_job(kind, meeting_id, arg)? {
            return Ok(j);
        }
        let job = self.db.insert_job(kind, meeting_id, arg)?;
        (self.on_change)(&job);
        *self.pending.lock().unwrap() = true;
        self.wake.notify_all();
        Ok(job)
    }

    pub fn list(&self) -> PautaResult<Vec<Job>> {
        self.db.list_jobs()
    }

    /// Na fila: sai na hora. Rodando: para na próxima fala ou no próximo bloco.
    pub fn cancel(&self, id: &str) -> PautaResult<Job> {
        let job = self.db.get_job(id)?;
        match job.state {
            JobState::Queued => {
                // Pode ter começado entre a leitura e aqui: a flag cobre esse caso.
                self.flag(id).store(true, Ordering::SeqCst);
                if self.db.cancel_queued_job(id)? {
                    let j = self.db.get_job(id)?;
                    (self.on_change)(&j);
                    return Ok(j);
                }
                self.db.get_job(id)
            }
            JobState::Running => {
                self.flag(id).store(true, Ordering::SeqCst);
                Ok(job)
            }
            _ => Ok(job),
        }
    }

    fn flag(&self, id: &str) -> Arc<AtomicBool> {
        self.cancels.lock().unwrap().entry(id.to_string()).or_default().clone()
    }

    /// Roda os trabalhos da fila, em ordem, até ela esvaziar.
    pub fn run_pending(&self, runner: &dyn JobRunner, rt: &tokio::runtime::Runtime) {
        while let Ok(Some(mut job)) = self.db.next_queued_job() {
            let cancel = self.flag(&job.id);
            if cancel.load(Ordering::SeqCst) {
                let _ = self.finish(&mut job, JobState::Canceled, None);
                continue;
            }
            job.state = JobState::Running;
            job.error = None;
            job.started_at = Some(chrono::Utc::now().timestamp_millis());
            if self.db.save_job(&job).is_err() {
                return;
            }
            (self.on_change)(&job);
            // O progresso vai para o banco e para a interface; o executor decide a
            // frequência (por fala; no download, a cada poucos MB).
            let snapshot = Arc::new(Mutex::new(job.clone()));
            let ctx = JobCtx {
                cancel: Arc::clone(&cancel),
                resume_from: job.done,
                progress: Box::new({
                    let db = Arc::clone(&self.db);
                    let snap = Arc::clone(&snapshot);
                    let notify = Arc::clone(&self.on_change);
                    move |done, total| {
                        let j = {
                            let mut j = snap.lock().unwrap();
                            j.done = done;
                            j.total = total;
                            j.clone()
                        };
                        let _ = db.save_job_progress(&j.id, done, total);
                        notify(&j);
                    }
                }),
            };
            let result = rt.block_on(runner.run(&job, &ctx));
            let latest = snapshot.lock().unwrap().clone();
            job.done = latest.done;
            job.total = latest.total;
            let (state, err) = if cancel.load(Ordering::SeqCst) {
                (JobState::Canceled, None)
            } else {
                match result {
                    Ok(()) => (JobState::Done, None),
                    Err(e) => (JobState::Failed, Some(e.to_string())),
                }
            };
            let _ = self.finish(&mut job, state, err);
        }
    }

    fn finish(&self, job: &mut Job, state: JobState, error: Option<String>) -> PautaResult<()> {
        job.state = state;
        job.error = error;
        self.db.save_job(job)?;
        self.cancels.lock().unwrap().remove(&job.id);
        (self.on_change)(job);
        Ok(())
    }

    /// Liga o worker numa thread própria, de prioridade baixa.
    pub fn start(self: &Arc<Self>, runner: Arc<dyn JobRunner>) -> std::io::Result<std::thread::JoinHandle<()>> {
        let q = Arc::clone(self);
        std::thread::Builder::new().name("pauta-trabalhos".into()).spawn(move || {
            lower_thread_priority();
            // As threads de bloqueio deste runtime (onde o whisper roda e o modelo é
            // carregado) também ficam abaixo do normal.
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .on_thread_start(lower_thread_priority)
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    log::error!("fila de trabalhos não iniciou: {e}");
                    return;
                }
            };
            loop {
                {
                    let mut p = q.pending.lock().unwrap();
                    while !*p {
                        p = q.wake.wait(p).unwrap();
                    }
                    *p = false;
                }
                q.run_pending(runner.as_ref(), &rt);
            }
        })
    }
}

/// Prioridade abaixo do normal para a thread atual: a janela e os comandos (prioridade
/// normal) passam na frente do whisper e do download.
pub fn lower_thread_priority() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

// ---------- Banco ----------

const JOB_COLUMNS: &str = "id, kind, meeting_id, state, done, total, error, created_at, arg, started_at";

fn job_from_row(r: &Row<'_>) -> rusqlite::Result<Job> {
    Ok(Job {
        id: r.get(0)?,
        kind: JobKind::parse(&r.get::<_, String>(1)?),
        meeting_id: r.get(2)?,
        state: JobState::parse(&r.get::<_, String>(3)?),
        done: r.get::<_, i64>(4)? as u64,
        total: r.get::<_, i64>(5)? as u64,
        error: r.get(6)?,
        created_at: r.get(7)?,
        arg: r.get(8)?,
        started_at: r.get(9)?,
    })
}

impl Database {
    fn insert_job(&self, kind: JobKind, meeting_id: Option<&str>, arg: Option<&str>) -> PautaResult<Job> {
        let id = uuid::Uuid::new_v4().to_string();
        let now = chrono::Utc::now().to_rfc3339();
        self.lock()?.execute(
            "INSERT INTO jobs (id, kind, meeting_id, state, done, total, created_at, updated_at, arg)
             VALUES (?1, ?2, ?3, 'queued', 0, 0, ?4, ?4, ?5)",
            params![id, kind.as_str(), meeting_id, now, arg],
        )?;
        self.get_job(&id)
    }

    pub fn get_job(&self, id: &str) -> PautaResult<Job> {
        self.lock()?
            .query_row(&format!("SELECT {JOB_COLUMNS} FROM jobs WHERE id = ?1"), params![id], job_from_row)
            .optional()?
            .ok_or_else(|| PautaError::NotFound("Trabalho não encontrado.".into()))
    }

    fn find_open_job(&self, kind: JobKind, meeting_id: Option<&str>, arg: Option<&str>) -> PautaResult<Option<Job>> {
        Ok(self
            .lock()?
            .query_row(
                &format!(
                    "SELECT {JOB_COLUMNS} FROM jobs WHERE kind = ?1 AND meeting_id IS ?2 AND arg IS ?3
                     AND state IN ('queued', 'running') ORDER BY seq LIMIT 1"
                ),
                params![kind.as_str(), meeting_id, arg],
                job_from_row,
            )
            .optional()?)
    }

    /// Trabalhos abertos e os 30 últimos terminados, na ordem da fila.
    pub fn list_jobs(&self) -> PautaResult<Vec<Job>> {
        let conn = self.lock()?;
        let mut st = conn.prepare(&format!(
            "SELECT {JOB_COLUMNS} FROM jobs WHERE state IN ('queued', 'running')
                OR seq IN (SELECT seq FROM jobs WHERE state NOT IN ('queued', 'running') ORDER BY seq DESC LIMIT 30)
             ORDER BY seq"
        ))?;
        let rows = st.query_map([], job_from_row)?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    fn next_queued_job(&self) -> PautaResult<Option<Job>> {
        Ok(self
            .lock()?
            .query_row(
                &format!("SELECT {JOB_COLUMNS} FROM jobs WHERE state = 'queued' ORDER BY seq LIMIT 1"),
                [],
                job_from_row,
            )
            .optional()?)
    }

    fn save_job(&self, j: &Job) -> PautaResult<()> {
        self.lock()?.execute(
            "UPDATE jobs SET state = ?2, done = ?3, total = ?4, error = ?5, updated_at = ?6, started_at = ?7 WHERE id = ?1",
            params![j.id, j.state.as_str(), j.done as i64, j.total as i64, j.error, chrono::Utc::now().to_rfc3339(), j.started_at],
        )?;
        Ok(())
    }

    fn save_job_progress(&self, id: &str, done: u64, total: u64) -> PautaResult<()> {
        self.lock()?.execute(
            "UPDATE jobs SET done = ?2, total = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, done as i64, total as i64, chrono::Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    fn cancel_queued_job(&self, id: &str) -> PautaResult<bool> {
        let n = self.lock()?.execute(
            "UPDATE jobs SET state = 'canceled', updated_at = ?2 WHERE id = ?1 AND state = 'queued'",
            params![id, chrono::Utc::now().to_rfc3339()],
        )?;
        Ok(n > 0)
    }

    /// Abertura do app: o que rodava volta para a fila (com o progresso já gravado) e
    /// saem os trabalhos terminados há mais de 7 dias.
    fn requeue_running_jobs(&self) -> PautaResult<()> {
        let conn = self.lock()?;
        conn.execute("UPDATE jobs SET state = 'queued' WHERE state = 'running'", [])?;
        let cutoff = (chrono::Utc::now() - chrono::Duration::days(7)).to_rfc3339();
        conn.execute(
            "DELETE FROM jobs WHERE state IN ('done', 'failed', 'canceled') AND updated_at < ?1",
            params![cutoff],
        )?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn force_job_running(&self, id: &str, done: u64, total: u64) {
        self.lock()
            .unwrap()
            .execute("UPDATE jobs SET state = 'running', done = ?2, total = ?3 WHERE id = ?1", params![id, done as i64, total as i64])
            .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
    }

    fn queue(db: &Arc<Database>) -> (Arc<JobQueue>, Arc<Mutex<Vec<Job>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = Arc::clone(&seen);
        let q = JobQueue::new(Arc::clone(db), move |j| s.lock().unwrap().push(j.clone())).unwrap();
        (q, seen)
    }

    /// Anota a ordem de execução; o trabalho com `arg = "falha"` falha.
    struct Recorder(Mutex<Vec<String>>);
    impl JobRunner for Recorder {
        fn run<'a>(&'a self, job: &'a Job, _ctx: &'a JobCtx) -> BoxFuture<'a, PautaResult<()>> {
            Box::pin(async move {
                self.0.lock().unwrap().push(job.arg.clone().unwrap_or_default());
                if job.arg.as_deref() == Some("falha") {
                    return Err(PautaError::Config("motor recusou".into()));
                }
                Ok(())
            })
        }
    }

    #[test]
    fn runs_jobs_in_order_one_at_a_time_and_records_failures() {
        let db = Arc::new(Database::open_in_memory().unwrap());
        let (q, seen) = queue(&db);
        let a = q.enqueue(JobKind::DownloadModel, None, Some("a")).unwrap();
        q.enqueue(JobKind::DownloadModel, None, Some("falha")).unwrap();
        q.enqueue(JobKind::DownloadModel, None, Some("c")).unwrap();
        // O mesmo trabalho ainda aberto não entra duas vezes.
        assert_eq!(q.enqueue(JobKind::DownloadModel, None, Some("a")).unwrap().id, a.id);
        let r = Recorder(Mutex::new(Vec::new()));
        q.run_pending(&r, &runtime());
        assert_eq!(*r.0.lock().unwrap(), vec!["a", "falha", "c"]);
        let states: Vec<(Option<String>, JobState)> = q.list().unwrap().into_iter().map(|j| (j.arg, j.state)).collect();
        assert_eq!(
            states,
            vec![
                (Some("a".into()), JobState::Done),
                (Some("falha".into()), JobState::Failed),
                (Some("c".into()), JobState::Done)
            ]
        );
        assert!(q.list().unwrap()[1].error.as_deref().unwrap().contains("motor recusou"));
        // A interface soube de cada passo: 3 na fila, 3 rodando, 3 terminados.
        assert_eq!(seen.lock().unwrap().len(), 9);
    }

    #[test]
    fn records_when_the_job_started_running() {
        let db = Arc::new(Database::open_in_memory().unwrap());
        let (q, seen) = queue(&db);
        let j = q.enqueue(JobKind::DownloadModel, None, Some("a")).unwrap();
        assert_eq!(j.started_at, None, "na fila ainda não começou");
        let before = chrono::Utc::now().timestamp_millis();
        q.run_pending(&Recorder(Mutex::new(Vec::new())), &runtime());
        let running = seen.lock().unwrap().iter().find(|j| j.state == JobState::Running).cloned().unwrap();
        let started = running.started_at.expect("rodando tem início");
        assert!(started >= before);
        assert_eq!(db.get_job(&j.id).unwrap().started_at, Some(started));
    }

    /// Dez "falas"; na terceira o usuário clica em Cancelar.
    struct Steps {
        queue: std::sync::OnceLock<Arc<JobQueue>>,
        ran: Mutex<u64>,
    }
    impl JobRunner for Steps {
        fn run<'a>(&'a self, job: &'a Job, ctx: &'a JobCtx) -> BoxFuture<'a, PautaResult<()>> {
            Box::pin(async move {
                for i in ctx.resume_from..10 {
                    if ctx.canceled() {
                        return Ok(());
                    }
                    if i == 2 && job.arg.as_deref() == Some("cancelar") {
                        self.queue.get().unwrap().cancel(&job.id).unwrap();
                    }
                    *self.ran.lock().unwrap() += 1;
                    ctx.progress(i + 1, 10);
                }
                Ok(())
            })
        }
    }

    #[test]
    fn cancel_stops_a_running_job_between_steps_and_removes_a_queued_one() {
        let db = Arc::new(Database::open_in_memory().unwrap());
        let (q, _) = queue(&db);
        let running = q.enqueue(JobKind::TranscribeRecording, Some("m1"), Some("cancelar")).unwrap();
        let queued = q.enqueue(JobKind::TranscribeRecording, Some("m2"), None).unwrap();
        assert_eq!(q.cancel(&queued.id).unwrap().state, JobState::Canceled);
        let r = Steps { queue: std::sync::OnceLock::new(), ran: Mutex::new(0) };
        let _ = r.queue.set(Arc::clone(&q));
        q.run_pending(&r, &runtime());
        assert_eq!(*r.ran.lock().unwrap(), 3, "parou na fala seguinte ao clique");
        let j = db.get_job(&running.id).unwrap();
        assert_eq!((j.state, j.done, j.total), (JobState::Canceled, 3, 10));
        assert_eq!(db.get_job(&queued.id).unwrap().state, JobState::Canceled);
    }

    #[test]
    fn progress_is_saved_and_announced() {
        let db = Arc::new(Database::open_in_memory().unwrap());
        let (q, seen) = queue(&db);
        let j = q.enqueue(JobKind::TranscribeRecording, Some("m1"), None).unwrap();
        let r = Steps { queue: std::sync::OnceLock::new(), ran: Mutex::new(0) };
        q.run_pending(&r, &runtime());
        let progress: Vec<(u64, u64)> = seen
            .lock()
            .unwrap()
            .iter()
            .filter(|x| x.state == JobState::Running)
            .map(|x| (x.done, x.total))
            .collect();
        assert_eq!(progress.first(), Some(&(0, 0)));
        assert!(progress.contains(&(5, 10)));
        let j = db.get_job(&j.id).unwrap();
        assert_eq!((j.state, j.done, j.total), (JobState::Done, 10, 10));
    }

    #[test]
    fn running_job_goes_back_to_the_queue_and_resumes_after_restart() {
        let db = Arc::new(Database::open_in_memory().unwrap());
        let (q, _) = queue(&db);
        let j = q.enqueue(JobKind::TranscribeRecording, Some("m1"), None).unwrap();
        // O app fechou com o trabalho rodando, na fala 4 de 10.
        db.force_job_running(&j.id, 4, 10);
        drop(q);
        let (q, _) = queue(&db);
        let back = db.get_job(&j.id).unwrap();
        assert_eq!((back.state, back.done), (JobState::Queued, 4));
        let r = Steps { queue: std::sync::OnceLock::new(), ran: Mutex::new(0) };
        q.run_pending(&r, &runtime());
        assert_eq!(*r.ran.lock().unwrap(), 6, "só as falas que faltavam");
        assert_eq!(db.get_job(&j.id).unwrap().state, JobState::Done);
    }

    #[test]
    fn worker_thread_runs_jobs_enqueued_later() {
        let db = Arc::new(Database::open_in_memory().unwrap());
        let (q, _) = queue(&db);
        q.start(Arc::new(Recorder(Mutex::new(Vec::new())))).unwrap();
        let j = q.enqueue(JobKind::DownloadModel, None, Some("x")).unwrap();
        let t = std::time::Instant::now();
        while db.get_job(&j.id).unwrap().state != JobState::Done {
            assert!(t.elapsed() < std::time::Duration::from_secs(5), "o worker não pegou o trabalho");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
