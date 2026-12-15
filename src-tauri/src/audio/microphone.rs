//! Microfone do Pauta: qual foi escolhido em Preferências, qual a gravação vai usar e o
//! aviso quando esse não serve. O Windows às vezes tem a "Mixagem estéreo" como entrada
//! padrão: ela grava o som do computador, e a fala dos outros sairia como sendo do diretor.

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::audio::capture::{self, AudioDeviceInfo};
use crate::db::Database;
use crate::error::{PautaError, PautaResult};

const SETTINGS_KEY: &str = "microphone";

/// O microfone escolhido. O nome fica guardado para a tela citar um microfone desconectado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChosenMicrophone {
    pub id: String,
    pub name: String,
}

/// O que as telas mostram antes de gravar e em Preferências.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MicrophoneInfo {
    /// Entradas ativas no Windows; a primeira é "Padrão do Windows" (`id` nulo).
    pub devices: Vec<AudioDeviceInfo>,
    /// `None` = segue o padrão do Windows.
    pub chosen: Option<ChosenMicrophone>,
    /// O escolhido está entre as entradas ativas (sempre `true` sem escolha).
    pub chosen_connected: bool,
    /// Nome da entrada que a gravação usará agora.
    pub in_use: Option<String>,
    pub warning: Option<String>,
}

/// Entradas que gravam o som do próprio computador, e não uma voz. O Windows não marca
/// esse tipo de entrada de forma confiável: o que a identifica é o nome dado pelo driver.
pub fn records_computer_audio(name: &str) -> bool {
    let n = name.to_lowercase();
    ["mixagem estéreo", "mixagem estereo", "stereo mix", "mezcla estéreo", "wave out mix", "what u hear", "what you hear"]
        .iter()
        .any(|k| n.contains(k))
}

fn describe(
    devices: Vec<AudioDeviceInfo>,
    chosen: Option<ChosenMicrophone>,
    in_use: Option<String>,
) -> MicrophoneInfo {
    let chosen_connected = chosen
        .as_ref()
        .map_or(true, |c| devices.iter().any(|d| d.id.as_deref() == Some(c.id.as_str())));
    let mut parts = Vec::new();
    match &in_use {
        None => parts.push("Nenhum microfone encontrado no Windows. Conecte um para gravar.".to_string()),
        Some(name) => {
            if let (Some(c), false) = (&chosen, chosen_connected) {
                parts.push(format!("O microfone escolhido ({}) está desconectado; será usado: {name}.", c.name));
            }
            if records_computer_audio(name) {
                parts.push("Esta entrada grava o som do computador, não a sua voz.".to_string());
                let other = devices.iter().any(|d| d.id.is_some() && !records_computer_audio(&d.name));
                parts.push(
                    if other { "Escolha outro microfone." } else { "Conecte um microfone ou headset." }
                        .to_string(),
                );
            }
        }
    }
    let warning = (!parts.is_empty()).then(|| parts.join(" "));
    MicrophoneInfo { devices, chosen, chosen_connected, in_use, warning }
}

/// Consulta o Windows: chamar fora da thread da janela.
pub fn microphone_info(db: &Database) -> PautaResult<MicrophoneInfo> {
    let chosen = db.get_microphone()?;
    let devices = capture::list_input_devices()?;
    let in_use = capture::input_in_use(chosen.as_ref().map(|c| c.id.as_str()));
    Ok(describe(devices, chosen, in_use))
}

/// Grava a escolha. `None` volta ao padrão do Windows.
pub fn choose_microphone(db: &Database, id: Option<&str>) -> PautaResult<MicrophoneInfo> {
    let chosen = match id {
        None => None,
        Some(id) => {
            let found = capture::list_input_devices()?.into_iter().find(|d| d.id.as_deref() == Some(id));
            let name = found.map(|d| d.name).ok_or_else(|| {
                PautaError::Config("Este microfone não está mais conectado. Escolha outro.".into())
            })?;
            Some(ChosenMicrophone { id: id.to_string(), name })
        }
    };
    db.set_microphone(chosen.as_ref())?;
    microphone_info(db)
}

impl Database {
    pub fn get_microphone(&self) -> PautaResult<Option<ChosenMicrophone>> {
        let conn = self.lock()?;
        let raw: Option<String> = conn
            .query_row("SELECT value FROM app_preferences WHERE key = ?1", params![SETTINGS_KEY], |r| r.get(0))
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn set_microphone(&self, mic: Option<&ChosenMicrophone>) -> PautaResult<()> {
        let conn = self.lock()?;
        match mic {
            None => conn.execute("DELETE FROM app_preferences WHERE key = ?1", params![SETTINGS_KEY])?,
            Some(m) => {
                let json = serde_json::to_string(m).map_err(|e| PautaError::Internal(e.to_string()))?;
                conn.execute(
                    "INSERT INTO app_preferences (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![SETTINGS_KEY, json],
                )?
            }
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIX: &str = "Mixagem estéreo (Realtek(R) Audio)";
    const HEADSET: &str = "Microfone (Headset USB)";

    fn dev(id: Option<&str>, name: &str) -> AudioDeviceInfo {
        AudioDeviceInfo { id: id.map(str::to_string), name: name.into() }
    }

    fn headset() -> ChosenMicrophone {
        ChosenMicrophone { id: "h".into(), name: HEADSET.into() }
    }

    #[test]
    fn recognizes_inputs_that_record_the_computer() {
        assert!(records_computer_audio(MIX));
        assert!(records_computer_audio("MIXAGEM ESTÉREO"));
        assert!(records_computer_audio("Stereo Mix (Realtek High Definition Audio)"));
        assert!(!records_computer_audio(HEADSET));
        assert!(!records_computer_audio("Microfone estéreo (Webcam)"));
    }

    #[test]
    fn good_microphone_has_no_warning() {
        let list = vec![dev(None, "Padrão do Windows"), dev(Some("m"), MIX), dev(Some("h"), HEADSET)];
        let i = describe(list, Some(headset()), Some(HEADSET.into()));
        assert!(i.chosen_connected);
        assert_eq!(i.warning, None);
    }

    #[test]
    fn stereo_mix_warns_and_the_advice_depends_on_other_inputs() {
        let only = describe(vec![dev(None, "Padrão do Windows"), dev(Some("m"), MIX)], None, Some(MIX.into()));
        let w = only.warning.unwrap();
        assert!(w.contains("som do computador") && w.contains("Conecte"), "{w}");

        let list = vec![dev(None, "Padrão do Windows"), dev(Some("m"), MIX), dev(Some("h"), HEADSET)];
        let w = describe(list, None, Some(MIX.into())).warning.unwrap();
        assert!(w.contains("Escolha outro microfone"), "{w}");
    }

    #[test]
    fn disconnected_choice_and_no_input_are_reported() {
        let list = vec![dev(None, "Padrão do Windows"), dev(Some("w"), "Microfone (Webcam)")];
        let i = describe(list, Some(headset()), Some("Microfone (Webcam)".into()));
        assert!(!i.chosen_connected);
        assert!(i.warning.unwrap().contains(HEADSET));

        let none = describe(vec![dev(None, "Padrão do Windows")], None, None);
        assert!(none.warning.unwrap().contains("Nenhum microfone"));
    }

    #[test]
    fn choice_round_trips_and_clears() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.get_microphone().unwrap(), None);
        db.set_microphone(Some(&headset())).unwrap();
        assert_eq!(db.get_microphone().unwrap(), Some(headset()));
        db.set_microphone(None).unwrap();
        assert_eq!(db.get_microphone().unwrap(), None);
    }
}
