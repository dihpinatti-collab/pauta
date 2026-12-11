//! Teto de gasto mensal da API da OpenAI, persistido no SQLite (`api_usage`).
//!
//! Regras (decisão do diretor, 11/12/2026):
//! - teto padrão de US$ 50 por mês;
//! - aviso aos 80%;
//! - no teto, toda chamada paga é recusada ANTES de sair, até o diretor liberar;
//! - o gasto não zera ao reiniciar o app (diferente do Diego Copilot).
//!
//! O custo é calculado pelo consumo que a própria API devolve (tokens e segundos de
//! áudio) multiplicado por uma tabela de preços configurável.

use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::error::{PautaError, PautaResult};

pub const DEFAULT_MONTHLY_LIMIT_USD: f64 = 50.0;
pub const WARN_FRACTION: f64 = 0.80;
const PRICING_PREF_KEY: &str = "openai_pricing";

/// Tabela de preços em US$. Valores de referência; o diretor ajusta em Preferências
/// conforme a página oficial de preços da OpenAI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Pricing {
    /// Transcrição ao vivo, por minuto de áudio enviado.
    pub audio_usd_per_minute: f64,
    /// Texto de entrada, por milhão de tokens.
    pub input_usd_per_mtok: f64,
    /// Texto de saída, por milhão de tokens.
    pub output_usd_per_mtok: f64,
    /// Vetores (embeddings), por milhão de tokens.
    pub embed_usd_per_mtok: f64,
}

impl Default for Pricing {
    fn default() -> Self {
        Self {
            audio_usd_per_minute: 0.017,
            input_usd_per_mtok: 0.75,
            output_usd_per_mtok: 4.50,
            embed_usd_per_mtok: 0.02,
        }
    }
}

/// Consumo devolvido pela API numa chamada.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct UsageDelta {
    pub audio_seconds: f64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub embed_tokens: u64,
}

impl UsageDelta {
    pub fn cost_usd(&self, p: &Pricing) -> f64 {
        self.audio_seconds / 60.0 * p.audio_usd_per_minute
            + self.input_tokens as f64 / 1e6 * p.input_usd_per_mtok
            + self.output_tokens as f64 / 1e6 * p.output_usd_per_mtok
            + self.embed_tokens as f64 / 1e6 * p.embed_usd_per_mtok
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BudgetStatus {
    pub month: String,
    pub spent_usd: f64,
    pub limit_usd: f64,
    /// Fração gasta (0.0 a 1.0+).
    pub fraction: f64,
    /// Passou de 80%.
    pub warn: bool,
    /// Atingiu o teto e o diretor ainda não liberou.
    pub blocked: bool,
    pub unlocked: bool,
}

pub fn month_key(now: DateTime<Utc>) -> String {
    now.format("%Y-%m").to_string()
}

pub const BLOCKED_MESSAGE: &str =
    "Teto mensal da OpenAI atingido. As chamadas pagas estão pausadas até você liberar em Preferências.";

impl Database {
    fn ensure_usage_row(&self, month: &str) -> PautaResult<()> {
        let conn = self.lock()?;
        // O limite do mês novo herda o último limite configurado.
        let last_limit: Option<f64> = conn
            .query_row(
                "SELECT limit_usd FROM api_usage ORDER BY month_ym DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        conn.execute(
            "INSERT OR IGNORE INTO api_usage (month_ym, spent_usd, limit_usd, updated_at)
             VALUES (?1, 0.0, ?2, ?3)",
            params![
                month,
                last_limit.unwrap_or(DEFAULT_MONTHLY_LIMIT_USD),
                Utc::now().to_rfc3339()
            ],
        )?;
        Ok(())
    }

    pub fn budget_status_at(&self, now: DateTime<Utc>) -> PautaResult<BudgetStatus> {
        let month = month_key(now);
        self.ensure_usage_row(&month)?;
        let conn = self.lock()?;
        let (spent, limit, unlocked): (f64, f64, i64) = conn.query_row(
            "SELECT spent_usd, limit_usd, override_unlocked FROM api_usage WHERE month_ym = ?1",
            params![month],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let fraction = if limit > 0.0 { spent / limit } else { 1.0 };
        let unlocked = unlocked != 0;
        Ok(BudgetStatus {
            month,
            spent_usd: spent,
            limit_usd: limit,
            fraction,
            warn: fraction >= WARN_FRACTION,
            blocked: spent >= limit && !unlocked,
            unlocked,
        })
    }

    pub fn budget_status(&self) -> PautaResult<BudgetStatus> {
        self.budget_status_at(Utc::now())
    }

    /// Recusa a chamada paga antes de sair quando o teto foi atingido.
    pub fn ensure_budget_allows_at(&self, now: DateTime<Utc>) -> PautaResult<BudgetStatus> {
        let status = self.budget_status_at(now)?;
        if status.blocked {
            return Err(PautaError::BudgetBlocked(BLOCKED_MESSAGE.into()));
        }
        Ok(status)
    }

    pub fn ensure_budget_allows(&self) -> PautaResult<BudgetStatus> {
        self.ensure_budget_allows_at(Utc::now())
    }

    /// Soma o consumo informado pela API e devolve o custo da chamada em US$.
    pub fn record_api_usage_at(
        &self,
        now: DateTime<Utc>,
        delta: &UsageDelta,
    ) -> PautaResult<f64> {
        let pricing = self.get_pricing()?;
        let cost = delta.cost_usd(&pricing);
        let month = month_key(now);
        self.ensure_usage_row(&month)?;
        let conn = self.lock()?;
        conn.execute(
            "UPDATE api_usage SET
                spent_usd = spent_usd + ?2,
                audio_seconds = audio_seconds + ?3,
                input_tokens = input_tokens + ?4,
                output_tokens = output_tokens + ?5,
                embed_tokens = embed_tokens + ?6,
                updated_at = ?7
             WHERE month_ym = ?1",
            params![
                month,
                cost,
                delta.audio_seconds,
                delta.input_tokens as i64,
                delta.output_tokens as i64,
                delta.embed_tokens as i64,
                now.to_rfc3339()
            ],
        )?;
        Ok(cost)
    }

    pub fn record_api_usage(&self, delta: &UsageDelta) -> PautaResult<f64> {
        self.record_api_usage_at(Utc::now(), delta)
    }

    /// Ajusta o teto do mês corrente (e dos próximos). Abaixar o teto desfaz a liberação.
    pub fn set_monthly_limit_at(&self, now: DateTime<Utc>, limit_usd: f64) -> PautaResult<BudgetStatus> {
        if !(limit_usd.is_finite() && limit_usd > 0.0 && limit_usd <= 10_000.0) {
            return Err(PautaError::Config("Teto mensal deve ficar entre US$ 0,01 e US$ 10.000.".into()));
        }
        let month = month_key(now);
        self.ensure_usage_row(&month)?;
        {
            let conn = self.lock()?;
            conn.execute(
                "UPDATE api_usage SET limit_usd = ?2, override_unlocked = 0, updated_at = ?3 WHERE month_ym = ?1",
                params![month, limit_usd, now.to_rfc3339()],
            )?;
        }
        self.budget_status_at(now)
    }

    /// Liberação explícita do diretor depois de atingir o teto (vale só para o mês corrente).
    pub fn unlock_budget_for_month_at(&self, now: DateTime<Utc>) -> PautaResult<BudgetStatus> {
        let month = month_key(now);
        self.ensure_usage_row(&month)?;
        {
            let conn = self.lock()?;
            conn.execute(
                "UPDATE api_usage SET override_unlocked = 1, updated_at = ?2 WHERE month_ym = ?1",
                params![month, now.to_rfc3339()],
            )?;
        }
        self.budget_status_at(now)
    }

    pub fn get_pricing(&self) -> PautaResult<Pricing> {
        let conn = self.lock()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM app_preferences WHERE key = ?1",
                params![PRICING_PREF_KEY],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default())
    }

    pub fn set_pricing(&self, pricing: &Pricing) -> PautaResult<()> {
        let values = [
            pricing.audio_usd_per_minute,
            pricing.input_usd_per_mtok,
            pricing.output_usd_per_mtok,
            pricing.embed_usd_per_mtok,
        ];
        if values.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err(PautaError::Config("Preços devem ser números não negativos.".into()));
        }
        let json = serde_json::to_string(pricing).map_err(|e| PautaError::Internal(e.to_string()))?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO app_preferences (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![PRICING_PREF_KEY, json],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(y: i32, m: u32, d: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, 12, 0, 0).unwrap()
    }

    #[test]
    fn cost_uses_pricing_table() {
        let p = Pricing::default();
        let one_hour_two_channels = UsageDelta { audio_seconds: 7200.0, ..Default::default() };
        let c = one_hour_two_channels.cost_usd(&p);
        assert!((c - 2.04).abs() < 1e-9, "custo {c}");
        let text = UsageDelta { input_tokens: 1_000_000, output_tokens: 1_000_000, ..Default::default() };
        assert!((text.cost_usd(&p) - 5.25).abs() < 1e-9);
    }

    #[test]
    fn spending_persists_warns_at_80_and_blocks_at_limit() {
        let db = Database::open_in_memory().unwrap();
        let now = at(2026, 12, 11);
        let s = db.budget_status_at(now).unwrap();
        assert_eq!(s.limit_usd, DEFAULT_MONTHLY_LIMIT_USD);
        assert!(!s.warn && !s.blocked);

        // 39 US$ de texto de saída: 78% -> sem aviso
        db.record_api_usage_at(now, &UsageDelta { output_tokens: 8_666_667, ..Default::default() }).unwrap();
        assert!(!db.budget_status_at(now).unwrap().warn);

        // +2 US$ -> 82%: aviso, ainda permitido
        db.record_api_usage_at(now, &UsageDelta { output_tokens: 444_445, ..Default::default() }).unwrap();
        let s = db.ensure_budget_allows_at(now).unwrap();
        assert!(s.warn && !s.blocked);

        // Estoura o teto: recusa antes de sair
        db.record_api_usage_at(now, &UsageDelta { output_tokens: 3_000_000, ..Default::default() }).unwrap();
        let err = db.ensure_budget_allows_at(now).unwrap_err();
        assert!(matches!(err, PautaError::BudgetBlocked(_)));

        // Liberação do diretor vale para o mês corrente
        let s = db.unlock_budget_for_month_at(now).unwrap();
        assert!(!s.blocked && s.unlocked);
        assert!(db.ensure_budget_allows_at(now).is_ok());

        // Mês seguinte começa zerado, sem liberação, com o mesmo teto
        let next = db.budget_status_at(at(2027, 1, 2)).unwrap();
        assert_eq!(next.spent_usd, 0.0);
        assert!(!next.unlocked);
        assert_eq!(next.limit_usd, DEFAULT_MONTHLY_LIMIT_USD);
    }

    #[test]
    fn spending_survives_reopening_the_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pauta.db");
        let now = at(2026, 12, 11);
        {
            let db = Database::open(&path).unwrap();
            db.record_api_usage_at(now, &UsageDelta { audio_seconds: 600.0, ..Default::default() }).unwrap();
        }
        let db = Database::open(&path).unwrap();
        let s = db.budget_status_at(now).unwrap();
        assert!((s.spent_usd - 0.17).abs() < 1e-9, "gasto {}", s.spent_usd);
    }

    #[test]
    fn new_limit_applies_and_resets_unlock() {
        let db = Database::open_in_memory().unwrap();
        let now = at(2026, 12, 11);
        db.unlock_budget_for_month_at(now).unwrap();
        let s = db.set_monthly_limit_at(now, 100.0).unwrap();
        assert_eq!(s.limit_usd, 100.0);
        assert!(!s.unlocked);
        assert!(db.set_monthly_limit_at(now, -1.0).is_err());
        assert_eq!(db.budget_status_at(at(2027, 2, 1)).unwrap().limit_usd, 100.0);
    }

    #[test]
    fn pricing_round_trips_and_rejects_negative() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.get_pricing().unwrap(), Pricing::default());
        let p = Pricing { audio_usd_per_minute: 0.02, ..Pricing::default() };
        db.set_pricing(&p).unwrap();
        assert_eq!(db.get_pricing().unwrap(), p);
        assert!(db.set_pricing(&Pricing { input_usd_per_mtok: -1.0, ..Pricing::default() }).is_err());
    }
}
