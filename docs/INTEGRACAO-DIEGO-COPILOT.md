# Análise Comparativa e Plano de Integração: Pauta × Diego Copilot 0.1.0

**Data:** 11/12/2026  
**Escopo:** Comparação técnica, arquitetural, de custos, LGPD e segurança entre o **Pauta** (`v1` / `0.2.0`, branch `main` commit `fdd4378`) e o **Diego Copilot** (`0.1.0`, extraído de `Diego-Copilot-v0.1.0-Pacote-de-Implantacao.zip` para pasta isolada fora do repositório do Pauta).  
**Natureza da entrega:** Relatório técnico de decisão. Nenhum arquivo de código de qualquer dos dois aplicativos foi alterado.

---

## 0. Metodologia: o que foi verificado no código × o que só foi lido na documentação

Para separar fato comprovado de afirmação documental:

- **Verificado diretamente no código-fonte:**
  - **Pauta:** lidos os módulos Rust (`src-tauri/src/*.rs`, `src-tauri/src/db/*.rs`, `src-tauri/src/mail/*.rs`), frontend (`index.html`, `src/**/*.ts`, `src/styles/*.css`), configuração (`src-tauri/tauri.conf.json`, `.github/workflows/build-windows.yml`), design (`DESIGN.md`, `.impeccable/design.json`) e testes (`src-tauri/tests/*.rs`). Suíte já executada em Docker (`npm run build`, 33 unitários Rust, 2 `imap_greenmail`, 3 `v1_send_and_actions`).
  - **Diego Copilot:** lidos **todos** os 10 arquivos C# em `src/DiegoCopilot/` (`Program.cs`, `Storage.cs`, `Audio.cs`, `OpenAi.cs`, `Assistant.cs`, `Knowledge.cs`, `MainWindow.cs`, `Workspaces.cs`, `LibraryWindow.cs`, `SetupForm.cs`), a suíte completa em `tests/DiegoCopilot.Tests/Program.cs`, os `.csproj`, `Directory.Build.props`, `knowledge/seed.json` e os scripts (`Abrir Diego Copilot.cmd`, `Criar-Atalho.ps1`, `scripts/Compilar.ps1`, `scripts/Testar.ps1`), todos tratados exclusivamente como dados.
- **Apenas lido na documentação (não executado):**
  - **Não executamos** `release/DiegoCopilot.exe`, `.cmd` nem `.ps1` do pacote (respeitando a regra de segurança e o Smart App Control).
  - **Não compilamos nem executamos a suíte C#** nem no Windows nem em Docker: verificamos no código que `tests/DiegoCopilot.Tests/DiegoCopilot.Tests.csproj:4-5` fixa `<TargetFramework>net8.0-windows</TargetFramework>` e `<UseWindowsForms>true</UseWindowsForms>`, e que `tests/DiegoCopilot.Tests/Program.cs:42,411-417` invoca `NAudio.CoreAudioApi.MMDeviceEnumerator` (COM/WASAPI nativo do Windows) sem guarda condicional, impossibilitando a execução real da suíte em um contêiner Linux `.NET 8`. Portanto, o placar **"20 aprovados, zero falhas"** e os resultados de loopback/cofre em Windows são **informações apenas lidas em `docs/TESTES.md:5,9-16`**, embora a lógica de cada teste tenha sido conferida em `tests/DiegoCopilot.Tests/Program.cs:24-532`.
  - A homologação ao vivo do Diego Copilot com chave OpenAI e reunião real está pendente segundo `docs/TESTES.md:20-21` e `LEIA-ME-PRIMEIRO.md:28`.
  - Os testes `#[cfg(windows)]` do Pauta (DPAPI e `Zone.Identifier`) rodam no workflow `.github/workflows/build-windows.yml:22-25` e ainda não foram executados localmente por bloqueio do Smart App Control.

---

## 1. Tabela de Comparação por Função

| Função | Pauta (`main`, v1 / `0.2.0`) | Diego Copilot (`0.1.0`) | Lacuna |
|---|---|---|---|
| **Caixa de entrada** | **Implementada.** Junta Hotmail/Outlook (XOAUTH2), Gmail (senha de app) e IMAP genérico numa lista ordenada por `date_ts DESC, id DESC`, sem número de protocolo (`src-tauri/src/db/queries.rs:137-180`, `src-tauri/src/mail/imap.rs:171-208,390-598`, `src/ui/mailList.ts:24-115`). Sincronização somente-leitura (`EXAMINE` + `BODY.PEEK[]`), busca local, carga preguiçosa > 5 MB, anexos seguros e links isolados. | **Inexistente.** Não lê e-mail; possui apenas uma pasta local `knowledge/inbox` para importação manual de arquivos (`Storage.cs:71`, `LibraryWindow.cs:20-25,106-119`). | Nenhum dos dois vincula automaticamente e-mails de um cliente às reuniões desse cliente. |
| **Envio** | **Implementado.** Responder, Encaminhar (com anexos originais) e Novo e-mail via `lettre` SMTP, cabeçalhos `In-Reply-To`/`References`, cópia única em Enviados (`APPEND` deduplicado em IMAP genérico), Arquivar/Excluir com `UID MOVE`/`UIDPLUS` e proibição de `EXPUNGE` sem UID (`src-tauri/src/mail/smtp.rs`, `src-tauri/src/mail/imap.rs:714-932`, `src/ui/composerModal.ts`). Só envia com clique explícito em Enviar. | **Inexistente.** Não envia e-mails nem mensagens (`MainWindow.cs`, `Workspaces.cs`). | Sem lacuna no e-mail; falta apenas manter a regra de nunca enviar ata/resumo de reunião automaticamente. |
| **Agenda** | **Inexistente** (explicitamente fora do escopo atual). | **Inexistente.** Não integra calendário nem compromissos. | Fora do escopo imediato; no futuro pode cruzar compromissos com e-mails e reuniões. |
| **Captura de reunião** | **Inexistente.** Só possui aba lateral `Agente · Ctrl+J` desativada com `"Em breve"` (`index.html:164-174`). | **Implementada (Windows WASAPI).** Dois canais simultâneos: microfone (`WasapiCapture`) e saída do PC (`WasapiLoopbackCapture`), modo presencial só microfone (`MainWindow.cs:15,231-251`), conversão PCM16 mono 24 kHz + filtro passa-altas (`Audio.cs:41-103`) e detector local de voz `VoiceGate` (`Audio.cs:107-168`). Reabertura automática de canal e detecção de troca do dispositivo padrão a cada 2,5 s (`Audio.cs:176-197,292-297`). | Pauta não captura áudio; Diego Copilot não faz diarização individual de participantes (`Audio.cs`, `MainWindow.cs:140`, `docs/TECNICO.md:9,38`) e aguarda homologação real de 2 canais simultâneos (`docs/TESTES.md:21`). |
| **Transcrição** | **Inexistente.** | **Implementada via OpenAI Realtime (paga).** Um `ClientWebSocket` por canal para `wss://api.openai.com/v1/realtime?intent=transcription` com `gpt-live-transcribe`, idioma `pt`, vocabulário tributário e `turn_detection: null` (commit manual pelo `VoiceGate`) (`Audio.cs:212-222,300-350`). Supressão textual de eco entre microfone e saída (`Assistant.cs:24-26`, `MainWindow.cs:275-281`). | **Conflito direto com a regra de software gratuito:** custo estimado de US\$ 1,02/h por canal (US\$ 2,04/h com 2 canais contínuos; `Storage.cs:25`, `README.md:30` do pacote). Falta opção gratuita/local (Whisper). |
| **Perguntas do cliente** | **Inexistente.** | **Implementada (híbrida local + API).** Regex local de perguntas (`Question`), termos de risco/decisão (`Material`) e filtro social (`Social`) em `Signals` (`Assistant.cs:5-31`), deduplicação de 100 s (`MainWindow.cs:285-286`), mais classificação `ShouldIntervene` pela API OpenAI nos casos ambíguos (`Assistant.cs:44-53`, `MainWindow.cs:310`). | Não registra lista estruturada de perguntas por reunião no `SessionRecord` (`Storage.cs:14`) — apenas `Turn[]` brutos e resumo opcional. |
| **Resposta com fonte** | **Inexistente** (apenas desenho visual no `DESIGN.md:471-476`: bloco de citação + selo `"Não revisado"` + recusa tracejada). | **Implementada via OpenAI Responses (paga).** `gpt-5.4-mini` em streaming SSE com `store: false`, 3 perfis (`Tecnico`, `Diretoria`, `Negociacao`), 4 blocos fixos (`O QUE RESPONDER`, `FUNDAMENTAÇÃO`, `ATENÇÃO`, `ARGUMENTO ESTRATÉGICO`) (`OpenAi.cs:74-164`, `Assistant.cs:35-119`). Validação pós-geração `Adviser.Ground` exige citação `[n]` de fonte oficial vigente conferida há ≤ 120 dias; sem fonte válida, anexa aviso `Unverified` (`Knowledge.cs:15-19`, `Assistant.cs:102-119`). Pesquisa web restrita a `OfficialDomains` (`OpenAi.cs:16-27,93-98`). | Usa API paga da OpenAI; `Adviser.Ground` valida índice citado mas não comprova aderência semântica do texto gerado ao trecho oficial; no Pauta o `DESIGN.md:474-476` exige recusa total sem resposta quando não há fonte (Diego Copilot ainda dá uma fala prudente com aviso, `Assistant.cs:41-42`). |
| **Base de normas** | **Inexistente.** | **Implementada localmente.** Armazenada em `%LOCALAPPDATA%\Diego-Copilot\knowledge\library.json` (`MainWindow.cs:9`) com versionamento (`Revision`), revogação, metadados (publicação, vigência, conferência, classificação `Pendente`/`Interpretacao`/`Oficial`) e busca léxica + cosseno opcional (`Knowledge.cs:11-137`). Importa `.txt`, `.md`, `.csv`, `.pdf` (PdfPig), `.docx`, `.xlsx` e exportações do ChatGPT (`.zip`/`.json`) (`Knowledge.cs:139-359`). Embute 10 registros iniciais sobre Reforma Tributária/CBS 2027 em `knowledge/seed.json:1-192`. | Sem OCR para PDF digitalizado (`Knowledge.cs:170`, `docs/TECNICO.md:38`); embeddings usam API paga `text-embedding-3-small` (`Storage.cs:23`, `LibraryWindow.cs:180-199`); dados em JSON monolítico (sem SQLite/FTS5). |
| **Treinamento** | **Inexistente.** | **Implementado.** Aba `Treinamento` com 6 exercícios fixos de transição tributária em `PracticeBank.Initial` (`Assistant.cs:161-184`) + exercícios importados de conversas ChatGPT (`LibraryWindow.cs:148-155`), correção local por termos-chave + priorização de lacunas em `practice.json`, e avaliação opcional via OpenAI (`Workspaces.cs:150-235`). | Fora do escopo central de caixa de entrada + reuniões do Pauta; pode permanecer secundário ou opcional. |
| **Histórico de reuniões** | **Inexistente** (apenas decisão de produto: seção `Reuniões` análoga à `Entrada`, com escopo, transcrição e perguntas do cliente, sem número de protocolo). | **Implementado parcialmente.** Aba `Sessões` com `SessionStore` em `%LOCALAPPDATA%\Diego-Copilot\sessions\<guid>.json` (`MainWindow.cs:10`, `Storage.cs:89-117`, `Workspaces.cs:76-148`). **Retenção padrão = 0 dias** (`Storage.cs:29`): nada é salvo em disco até o usuário mudar em Configurar. `SessionRecord` guarda só `Id`, `At`, `Profile`, `Turns[]` e `Summary` (`Storage.cs:14`). | Faltam campos essenciais para o Pauta: título/escopo da reunião, cliente/participantes (para cruzar com e-mails), perguntas identificadas, registro de consentimento e retenção configurada para histórico útil. |
| **Consentimento** | **Inexistente** (não grava áudio). `DESIGN.md:467` prevê aviso LGPD com escudo verde na gaveta. | **Checkbox obrigatório antes de iniciar** (`MainWindow.cs:16,203,396,467`), desmarcado automaticamente ao encerrar a reunião (`MainWindow.cs:396`). Confirmações explícitas (`Ui.Confirm`) antes de cada envio manual à OpenAI (`Workspaces.cs:63-66,113,206`, `LibraryWindow.cs:183`). | Apenas autodeclaração local: não persiste log de consentimento (quem autorizou, data/hora, canal), não notifica participantes remotos e transmite áudio de terceiros para servidores da OpenAI (`Audio.cs:218,311`). |
| **Cofre de segredos** | **Híbrido seguro:** senhas curtas (Gmail/IMAP) no Windows Credential Manager (`PautaDesktopMail` via `keyring`, `src-tauri/src/secrets.rs:11,214-228`); `refresh_token` Microsoft cifrado com **DPAPI** (`CryptProtectData`) em `%APPDATA%\Pauta\secrets\<id>.bin` (`secrets.rs:130-252`); `access_token` só em memória (`TokenCache`, `secrets.rs:36-85`). | **Windows Credential Manager via P/Invoke** (`advapi32.dll` `CredWriteW`/`CredReadW`/`CredDeleteW`) em `Diego-Copilot/OpenAI` (`Storage.cs:119-195`). Valida formato `sk-...` (`Storage.cs:174`) e zera buffer nativo no `finally` (`Storage.cs:187`). | Dois cofres independentes em alvos diferentes (`PautaDesktopMail` + DPAPI `.bin` vs `Diego-Copilot/OpenAI`). Diego Copilot mantém `meetingKey` em string gerenciada durante toda a reunião (`MainWindow.cs:61,206,395`). |
| **Testes** | **Verificados e executados:** 33 unitários Rust + 2 GreenMail IMAP + 3 GreenMail v1 SMTP/ações em Docker Linux (`src-tauri/tests/imap_greenmail.rs`, `src-tauri/tests/v1_send_and_actions.rs`), mais 2 testes `#[cfg(windows)]` no CI (`.github/workflows/build-windows.yml:22-25`). | **Lidos no código (`tests/DiegoCopilot.Tests/Program.cs:24-532`) e no relatório (`docs/TESTES.md:5`):** runner próprio em console com 16 testes simulados + 4 condicionais/hardware (20 aprovados segundo `docs/TESTES.md:5`, todos com dados/HTTP simulados ou loopback local; **não reexecutados nesta análise**). | Ambos carecem de testes ao vivo com contas/serviços reais em produção (Hotmail/Gmail reais no Pauta; OpenAI Realtime/Responses e reunião real de 2 canais no Diego Copilot). |
| **Instalador** | **Tauri 2 (`.msi` WiX + `.exe` NSIS)** em PT-BR (`src-tauri/tauri.conf.json:20-36`), gerado automaticamente pelo GitHub Actions `windows-latest` (`.github/workflows/build-windows.yml:11-34`). | **Executável portátil autocontido** (`release/DiegoCopilot.exe`, 73,6 MB, `DiegoCopilot.csproj:5-6`, `scripts/Compilar.ps1:14-18`), sem instalador `.msi`, sem CI/workflow de build e **sem assinatura digital** (bloqueado pelo Smart App Control). | Ambos precisam de assinatura de código se forem distribuídos a terceiros sem alertas; Diego Copilot não tem pipeline CI nem instalador formal. |

---

## 2. Sobreposições e Conflitos

### 2.1 Pilhas tecnológicas incompatíveis
- **Pauta:** Rust + Tauri 2 + HTML/CSS/TypeScript puros (`src-tauri/Cargo.toml`, `package.json`, `src-tauri/src/lib.rs:44-123`). Compila para binário nativo leve usando WebView2 já embutido no Windows 11.
- **Diego Copilot:** C# + .NET 8 (`net8.0-windows`) + WinForms + `NAudio.Wasapi 2.2.1` + `PdfPig 0.1.14` (`src/DiegoCopilot/DiegoCopilot.csproj:4-14`). Empacota o runtime inteiro num `.exe` de 73,6 MB (`release/DiegoCopilot.exe`).
- **Conflito:** não compartilham código compilável diretamente. Embutir o `.NET 8` inteiro como sidecar dentro do Pauta dobraria o instalador (+70 MB), obrigaria manter duas linguagens/toolchains e exigiria IPC local autenticado entre processos.

### 2.2 Onde cada aplicativo guarda dados e segredos
| Item | Pauta | Diego Copilot | Conflito |
|---|---|---|---|
| **Pasta raiz** | `%APPDATA%\Pauta` (`Roaming`, `src-tauri/src/config.rs:14-29`) | `%LOCALAPPDATA%\Diego-Copilot` (`Local`, ou `DIEGO_COPILOT_DATA`, `Storage.cs:68-69`) | Pastas distintas (`Roaming` vs `Local`) e mecanismos diferentes de override. |
| **Persistência** | SQLite versionado (`pauta.db`, `PRAGMA user_version = 2`, `src-tauri/src/db/mod.rs:11,41-168`) | Arquivos JSON avulsos em texto puro (`config.json`, `knowledge/library.json`, `sessions/<guid>.json`, `practice*.json`, `MainWindow.cs:7-10`, `Workspaces.cs:13-17`) | Modelos de dados incompatíveis; Pauta já tem transações ACID e integridade referencial, enquanto o Diego Copilot reescreve o JSON inteiro da biblioteca a cada salvamento (`Knowledge.cs:72,84`). |
| **Segredos** | Keyring `PautaDesktopMail` + DPAPI `.bin` em `%APPDATA%\Pauta\secrets\` (`src-tauri/src/secrets.rs:11,113-252`) | Credential Manager `Diego-Copilot/OpenAI` (`Storage.cs:121,156-195`) | Dois cofres distintos para gerenciar, rotacionar e limpar na desinstalação. |
| **Configuração** | `%APPDATA%\Pauta\pauta.config.json` (`config.rs:50-85`) + tabela `app_preferences` no SQLite (`db/queries.rs:549-569`) | `%LOCALAPPDATA%\Diego-Copilot\config.json` (`Storage.cs:70`) | Duas telas de configuração e dois arquivos independentes. |

### 2.3 Visual radicalmente diferente
- **Pauta (`DESIGN.md:4-41,293-307`):** tema claro "Mail Register Under Glass", moldura em vidro fosco Windows 11 Mica/Acrylic (`#ECF1F5`), papel opaco branco (`#FFFFFF`), única cor de destaque azul-névoa (`#5B7C99` / `#46647F`), tipografia plataforma (`Segoe UI Variable Text`) e numerais monoespaçados.
- **Diego Copilot (`Program.cs:50-58,133-140`):** WinForms clássico em **tema escuro fixo** (`Bg = #131B21`, `Panel = #1B2830`, `Ink = #EBF4F1`, `Accent = #69E3B6` verde-menta), `TabControl` com 5 abas, `RichTextBox` e `MessageBox.Show` nativo do Windows (`Program.cs:149-153`).
- **Conflito:** abrir os dois lado a lado quebra a unidade visual do `DESIGN.md`. Reproduzir o `DESIGN.md` em WinForms (vidro fosco seletivo, container queries, animações suaves, carimbo rotacionado `-2deg`) é inviável sem reescrever a UI inteira.

### 2.4 Custo (regra do projeto × arquitetura do Diego Copilot)
- **Regra do Pauta:** apenas software gratuito e de código aberto + IAs já assinadas (Claude, Microsoft 365 Family, Google AI Pro).
- **Diego Copilot (`Storage.cs:21-28`, `README.md:30-32` do pacote):** depende integralmente da **OpenAI API paga** para funcionar ao vivo:
  - Transcrição (`gpt-live-transcribe`): **US\$ 0,017/min** = **US\$ 1,02/hora por canal** (**US\$ 2,04/hora** se microfone e saída enviarem áudio contínuo; na prática, com o `VoiceGate` suprimindo silêncio, tende a ficar entre **US\$ 0,70 e US\$ 1,40/hora de reunião**).
  - Respostas e classificação (`gpt-5.4-mini`): **US\$ 0,75/M tokens entrada** + **US\$ 4,50/M tokens saída** (~US\$ 0,09 para 30 respostas, mais classificação de falas ambíguas e resumo final).
  - Busca web oficial: **+US\$ 0,01 por chamada** (`OpenAi.cs:153`) + tokens de entrada da busca (`OpenAi.cs:100`).
  - Embeddings (`text-embedding-3-small`): **US\$ 0,02/M tokens** (opcional).
  - Exemplo mensal para um diretor com **20 horas de reunião/mês**: ~**US\$ 15 a US\$ 35/mês** (~R\$ 85 a R\$ 200/mês) só de OpenAI API — **fora** das assinaturas existentes (Claude, Microsoft 365 Family, Google AI Pro).
- **Nota:** essa escolha é uma decisão pendente do diretor (Seção 5); a Opção D detalha a alternativa 100% gratuita.

### 2.5 LGPD e fluxo do áudio/dados dos clientes
| Cenário | Para onde vai o áudio dos clientes | Para onde vai o texto/transcrição | Aviso e consentimento |
|---|---|---|---|
| **Pauta hoje (e-mail)** | Não captura áudio. | Fica apenas no SQLite local e nos servidores IMAP/SMTP que o diretor já usa (`imap.rs`, `smtp.rs`). Nenhuma IA recebe e-mails. | Não aplicável a gravação. |
| **Diego Copilot hoje (OpenAI API)** | **Servidores da OpenAI (EUA)** em tempo real via WebSocket `wss://api.openai.com/v1/realtime?intent=transcription` (`Audio.cs:218,311`), **sem parâmetro `store: false`** no `SessionUpdate` (`Audio.cs:316-350`). Captura **toda a saída de áudio do Windows** no dispositivo selecionado (`Audio.cs:204`). | Últimas 5–12 falas + perguntas vão para `https://api.openai.com/v1/responses` com `store: false` (`OpenAi.cs:87`, `Assistant.cs:51,91`); se `LocalSources` estiver ligado, trechos internos do escritório também vão (`SetupForm.cs:45`). Transcrição só vai para disco se `RetentionDays > 0` (`Storage.cs:93`), em JSON texto puro. | Checkbox local obrigatório antes de iniciar (`MainWindow.cs:16,203`), resetado ao encerrar (`MainWindow.cs:396`), mas **sem log persistido** de quem consentiu, data/hora ou base legal. |
| **Integração com transcrição local (Opção D)** | **Não sai do computador do diretor.** Processado em memória local (`whisper.cpp`) e descartado imediatamente após gerar o texto. | Fica no SQLite local do Pauta (opcionalmente com retenção configurável). Só vai para IA externa se o diretor acionar consulta ou resumo — com aviso claro do destino e sem enviar e-mails sem pedido. | O Pauta deve exigir confirmação antes de gravar, exibir indicador visual permanente na barra/gaveta (`DESIGN.md:464,467`) e **gravar o registro de consentimento** (timestamp, escopo, modo) junto à reunião no SQLite. |

---

## 3. Opções de Integração

### Opção A — Lado a lado (dois apps; Pauta lê sessões salvas do Diego Copilot)

O Diego Copilot continua capturando e transcrevendo reuniões como aplicativo separado; o Pauta ganha a seção **Reuniões** (análoga à `Entrada`, sem número de protocolo) que lê os arquivos de sessão do Diego Copilot e os relaciona aos e-mails do mesmo cliente.

- **Onde e em que formato o Diego Copilot grava hoje:**
  - Pasta: `%LOCALAPPDATA%\Diego-Copilot\sessions\` (ou `%DIEGO_COPILOT_DATA%\sessions\`, `Storage.cs:68-69`, `MainWindow.cs:10`).
  - Arquivo: `<Guid>.json` (`Storage.cs:93`), serializado com `JsonSerializerDefaults.Web` (camelCase, `Storage.cs:67`).
  - Estrutura atual (`Storage.cs:13-14`):
    ```json
    {
      "id": "uuid",
      "at": "2026-12-11T14:00:00-03:00",
      "profile": 0,
      "turns": [{ "origin": 1, "text": "...", "at": "..." }],
      "summary": "opcional ou null"
    }
    ```
- **O que precisaria mudar no Diego Copilot para isso funcionar:**
  1. **Retenção:** hoje `RetentionDays = 0` (`Storage.cs:29`) impede salvar qualquer arquivo em disco (`Storage.cs:93`). Teria de passar a salvar (ex.: retenção padrão 30–90 dias ou botão explícito "Exportar para o Pauta"), além de parar de apagar arquivos silenciosamente dentro de `SessionStore.List()` (`Storage.cs:103-110`).
  2. **Formato estável versionado (`schemaVersion: 1`):** `SessionRecord` atual usa enums numéricos (`Profile`, `AudioOrigin`, `Storage.cs:10,12`) e não tem `title`, `clientName`, `clientEmailOrDomain`, `scope`, `detectedQuestions[]`, `consentRecordedAt` nem `endedAt`. Sem esses campos, o Pauta não consegue exibir o escopo nem vincular a reunião aos e-mails do cliente sem heurística frágil.
  3. **Pasta compartilhada controlada:** definir diretório de troca explícito (ex.: `%APPDATA%\Pauta\reunioes-import\` com escrita atômica `.tmp` → rename) para que o Pauta importe para seu SQLite e não dependa de `DIEGO_COPILOT_DATA`.
- **Esforço estimado:** **4 a 6 dias úteis** (1–2 dias de contrato/ajuste no Diego Copilot + 3–4 dias para seção `Reuniões`, importador e vínculo por cliente no Pauta).
- **Risco:** **Médio.** Quebra silenciosa se o Diego Copilot atualizar schema; usuário precisa abrir e operar dois aplicativos com visuais opostos; o executável C# continua bloqueado pelo Smart App Control sem CI/assinatura; o custo pago da OpenAI permanece.
- **O que se ganha:** menor esforço imediato para ter histórico de reuniões visível junto aos e-mails no Pauta; captura WASAPI do Diego Copilot entra em uso sem reescrever áudio em Rust agora.
- **O que se perde:** experiência unificada (`DESIGN.md`), um único instalador, um único cofre, solução de custo gratuito e controle ponta-a-ponta de LGPD/segurança no processo de captura.

---

### Opção B — Pauta absorve as reuniões (portar para Rust + Tauri 2 + HTML/CSS/TS)

O Pauta incorpora a seção **Reuniões** (análoga à `Entrada`, com escopo, transcrição, perguntas do cliente e vínculo aos e-mails) e a gaveta lateral do **Agente** (já prevista no `DESIGN.md:463-476`), tudo em Rust/SQLite/HTML+CSS+TS num único instalador `.msi`/`.exe`.

- **O que se reaproveita diretamente como lógica ou dados (sem código C#):**
  - `knowledge/seed.json` (10 normas/guias da Reforma Tributária CBS 2027, `seed.json:1-192`) — importável direto para o SQLite do Pauta.
  - Regras de detecção de perguntas, risco e conversa social (`Signals` em `Assistant.cs:5-31`: regexes `Question`, `Material`, `Social`, janela de eco 5 s / similaridade ≥ 0,72 e repetição ≥ 0,82).
  - Regras de governança de fonte oficial (`Knowledge.cs:15-19`: HTTPS + domínio oficial + não revogada + conferida há ≤ 120 dias + vigência ≤ hoje; e checagem de citação em `Assistant.cs:102-119`, endurecida para cumprir a *Cited-or-Refused Rule* do `DESIGN.md:492`).
  - Algoritmo de chunking com sobreposição (`Importer.Split`, 1.350 caracteres com overlap de 120, `Knowledge.cs:174-193`) e busca híbrida léxica + cosseno (`Knowledge.cs:105-136`, podendo evoluir para SQLite FTS5).
  - Lógica do detector de voz local `VoiceGate` (RMS, ruído adaptativo, pré-buffer de ~166 ms, pausa de 400–450 ms, corte a cada 12 s, `Audio.cs:107-168`).
  - Vocabulário tributário de apoio à transcrição (`Audio.cs:319-320`: PIS, Cofins, CBS, IBS, PUC, PER/DCOMP, EFD-Contribuições, SPED, IRPJ, CSLL, ICMS, NCM, CST, Sintonia, Confia).
  - Prompts de resposta por perfil e de ata em lotes (`Assistant.cs:35-42,80-89,124-153`).
- **O que precisa ser reescrito (em Rust + TS):**
  - Captura WASAPI compartilhado + WASAPI Loopback + enumeração de dispositivos e reconexão em Rust (ex.: crate `wasapi` MIT/Apache sobre `windows` ou `cpal` + `windows-sys`) e conversor PCM16 mono (`16 kHz` se Whisper local, `24 kHz` se OpenAI Realtime).
  - Motor de transcrição (ver Opção D para Whisper local gratuito, ou cliente WebSocket opcional se o diretor optar por API paga).
  - Extratores locais de documentos (PDF com `pdf-extract`/`lopdf` ou `pdfium-render`, DOCX/XLSX via `zip` + `quick-xml` com limite real de bytes descompactados para evitar ZIP bomb).
  - Tabelas SQLite no `pauta.db` (`meetings`, `meeting_turns`, `meeting_questions`, `meeting_consents`, `knowledge_docs`, `knowledge_passages`) em migração versionada (`PRAGMA user_version = 3`).
  - Interface completa da seção **Reuniões** e da gaveta **Agente** em HTML/CSS/TS seguindo 100% o `DESIGN.md`.
- **Esforço estimado:** **15 a 22 dias úteis** (divisível em entregas incrementais: Fase 1 — seção Reuniões + SQLite + base de normas + captura WASAPI + transcrição local/pós-reunião: 9–12 dias; Fase 2 — transcrição contínua/ao vivo + gaveta Agente com citação/recusa: 6–10 dias).
- **Risco:** **Médio-baixo (arquitetural), médio (áudio Windows).** A captura WASAPI Loopback em Rust exigirá homologação real no Windows 11 (mesma pendência que o Diego Copilot já tem em `docs/TESTES.md:21`), e testes de áudio real só validam em máquina Windows física.
- **O que se ganha:** um único aplicativo, um único instalador `.msi`/`.exe` via GitHub Actions, 100% fiel ao `DESIGN.md`, zero número de protocolo, um único banco SQLite e um único cofre DPAPI/keyring, integração nativa entre e-mails e reuniões do mesmo cliente, e liberdade total para rodar 100% grátis/local (Opção D).
- **O que se perde:** descarta a interface WinForms e o código C# do Diego Copilot (mantendo seu conhecimento de domínio e regras de negócio); prazo inicial maior que a Opção A.

---

### Opção C — Diego Copilot absorve a caixa de entrada (portar o Pauta para C#)

Portar toda a caixa de entrada do Pauta (IMAP, SMTP, OAuth2 PKCE, SQLite, sanitizador HTML, anexos, visual) para C#/.NET 8/WinForms ou WebView2 dentro do Diego Copilot.

- **O que se perde do que já foi revisado e testado no Pauta:**
  - Todo o backend Rust já auditado em duas revisões independentes (`fix/v0-revisao`, `fix/v1-revisao`, `main` `fdd4378`):
    - **33 testes unitários Rust + 5 testes de integração GreenMail** (IMAP `EXAMINE` + `BODY.PEEK`, `UID MOVE` / `UIDPLUS`, proibição de `EXPUNGE` sem UID, `APPEND` deduplicado, migração SQLite `user_version = 2`);
    - **Cofre DPAPI + `TokenCache`** (`src-tauri/src/secrets.rs:36-252`), que resolve o limite de 2.560 bytes do Windows Credential Manager para tokens Microsoft;
    - **Loopback OAuth2 PKCE resiliente** a preconnect e `/favicon.ico` (`src-tauri/src/mail/oauth.rs`);
    - **Sanitização HTML com `ammonia`**, bloqueio de imagens remotas, remoção de `target`, interceptação de `click`/`auxclick`, `on_navigation` e `on_new_window(Deny)` (`src-tauri/src/lib.rs:76-77`, `src-tauri/src/links.rs`);
    - **Política de anexos** com 57 extensões bloqueadas, 15 sob confirmação e escrita de NTFS `:Zone.Identifier` (`src-tauri/src/attachments.rs:9-177`);
    - **Frontend completo fiel ao `DESIGN.md`** com comparativo visual aprovado em `1440×900` e `390×844` (`docs/capturas/`) e efeito Mica/Acrylic (`src-tauri/src/lib.rs:81-97`);
    - **Workflow GitHub Actions** já pronto gerando `.msi` e `.exe` (`.github/workflows/build-windows.yml`).
  - WinForms não reproduz o `DESIGN.md` sem embutir WebView2 — o que recriaria exatamente o que o Tauri 2 já entrega pronto com muito menos overhead.
- **Esforço estimado:** **20 a 30 dias úteis** (reescrita total do Pauta + nova bateria de revisão de segurança + novo pipeline CI).
- **Risco:** **Alto.** Alta probabilidade de reintroduzir bugs já corrigidos nas revisões do Pauta (EXPUNGE global, links abrindo janelas, limite de token no Credential Manager, quebra de contraste/layout) e manteria a dependência paga da OpenAI.
- **O que se ganha:** aproveita `NAudio.Wasapi` e `PdfPig` já escritos em C#.
- **O que se perde:** praticamente todo o investimento já validado no Pauta e a aderência nativa ao `DESIGN.md`. **Não recomendada.**

---

### Opção D — Transcrição e respostas gratuitas (transversal às opções A, B ou C)

Como eliminar a API paga da OpenAI mantendo qualidade tributária e privacidade LGPD:

#### 1. Troca da transcrição OpenAI Realtime por transcrição local gratuita
- **Alternativa D1 — `whisper.cpp` (MIT) embutido no Pauta via `whisper-rs` (ou executável/biblioteca local):**
  - Captura WASAPI + Loopback + `VoiceGate` converte para **PCM16 mono 16 kHz** (formato nativo do Whisper).
  - Usa modelos open-source (ex.: `ggml-small-q5_1` ~190 MB, `ggml-medium-q5_0` ~540 MB ou `ggml-large-v3-turbo-q5_0` ~574 MB) com `initial_prompt` carregando os termos tributários (`PIS, Cofins, CBS, IBS, PUC, PER/DCOMP, EFD-Contribuições, SPED, IRPJ, CSLL, ICMS, NCM, CST, Sintonia, Confia` — reaproveitados de `Audio.cs:319-320`).
  - **Áudio:** 100% local no Windows do diretor (nunca sai pela internet).
- **Alternativa D2 — Meetily (open-source, MIT, arquitetura Tauri + Rust + `whisper.cpp`):**
  - Já implementa captura de microfone + loopback do sistema + `whisper.cpp` em pilha muito próxima à do Pauta (Rust/Tauri). Serve como referência técnica ou base auditável de captura/transcrição local, evitando reinventar a roda.
- **Efeito na latência e na qualidade:**
  - **OpenAI Realtime (`gpt-live-transcribe`, pago):** latência típica ~1–2 s por turno; boa precisão em PT-BR com vocabulário customizado; **US\$ 1,02/h por canal**; áudio vai para servidores da OpenAI.
  - **Whisper local em notebook Windows 11 com GPU (NVIDIA/AMD/Intel Vulkan/DirectML):** `large-v3-turbo` transcreve blocos de 4–8 s em **0,5–1,5 s** — quase ao vivo, qualidade excelente em PT-BR (muito próxima à OpenAI).
  - **Whisper local só em CPU (sem GPU dedicada):** `small` processa blocos de 5 s em **~2–4 s** (utilizável quase ao vivo, mas erra mais siglas fiscais raras); `large-v3-turbo` em CPU leva **~6–15 s** por bloco — **deixa de ser ao vivo** e funciona melhor no modo **pós-reunião** (transcreve a reunião inteira logo após encerrar, com alta precisão e sem atrapalhar a videochamada).

#### 2. Troca das respostas OpenAI (`gpt-5.4-mini`) por opções sem custo extra de API
- **Modelo local gratuito (Ollama / `llama.cpp` com Qwen 2.5 7B–14B ou Gemma 3 12B):**
  - Roda 100% no computador, usando a busca local no SQLite + `seed.json` + normas importadas.
  - **Custo:** R\$ 0. **LGPD:** 100% local.
  - **Limitação:** sem GPU com ≥ 8 GB VRAM, a resposta demora **10–30 s** (não cumpre a meta de 3 s ao vivo durante a fala; excelente para consulta sob demanda e ata pós-reunião).
- **IAs já assinadas (Claude, Google AI Pro, Microsoft 365 Family):**
  - **Fato importante:** assinaturas de usuário final (Claude Pro, Google AI Pro/Gemini Advanced, Microsoft 365 Copilot) **não liberam chave de API gratuita** para chamada automática em segundo plano (exceto o *free tier* da Gemini Developer API, que tem limites rígidos e política de uso de dados que exige atenção sob LGPD).
  - **Como usar sem violar a regra de custo:** o Pauta faz toda a busca local na base oficial de normas e monta um botão **"Copiar pergunta + trechos oficiais"** (já higienizado e com as citações `[1]`, `[2]` conferidas nos últimos 120 dias) para o diretor colar no Claude/Gemini/Copilot com 1 clique.
  - **O que deixa de ser ao vivo:** a resposta automática na tela em ≤ 3 s sem intervenção humana deixa de existir nesse modo; em troca, o custo é **R\$ 0**, a qualidade de raciocínio tributário do Claude/Gemini assinados é superior à do `gpt-5.4-mini`, e **nada sai automaticamente** sem o diretor colar e enviar.
- **Esforço estimado adicional da Opção D (sobre a Opção B):** **+4 a 6 dias úteis** para integrar `whisper.cpp`/`whisper-rs` local (gestão do modelo GGML + fila de transcrição + modo pós-reunião/quase-ao-vivo) e o exportador de contexto para IAs assinadas ou Ollama local.
- **Risco:** **Baixo a médio.** Principal risco técnico é desempenho em PC sem GPU dedicada (mitigado oferecendo escolha entre modelo `small` rápido e `large-v3-turbo` pós-reunião).

---

## 4. Recomendação

**Recomendação: Opção B (Pauta absorve as reuniões) combinada com a Opção D (transcrição local gratuita via `whisper.cpp`), mantendo o conector de API como plugável opcional caso o diretor decida pagar por tempo real.**

**Por quê:**
- Preserva integralmente o que já está revisado, testado e aprovado no Pauta (`DESIGN.md`, Tauri 2, SQLite, DPAPI, GitHub Actions `.msi`/`.exe`, zero número de protocolo).
- Evita manter duas pilhas (Rust + C#), dois cofres, dois bancos e um `.exe` WinForms não assinado bloqueado pelo Smart App Control.
- Respeita a regra de software gratuito/open-source e dá a melhor postura de **LGPD** (áudio dos clientes nunca sai do computador na transcrição local).
- Reaproveita todo o ativo intelectual de valor do Diego Copilot (`seed.json`, regexes de `Signals`, regra dos 120 dias de fonte oficial, lógica de `VoiceGate`, estrutura de perfis e ata).

**Primeiro passo concreto (sem escrever código antes das decisões do diretor):**
1. Colher as 5 decisões do diretor (Seção 5).
2. Especificar a migração SQLite `user_version = 3` do Pauta com as tabelas de **Reuniões** (escopo, consentimento registrado, transcrição, perguntas do cliente e vínculo opcional por domínio/e-mail do cliente) e **Base de normas** (importando `knowledge/seed.json`), e validar um protótipo de captura WASAPI Loopback + `whisper.cpp` em uma reunião de teste controlada no Windows 11.

---

## 5. Decisões para o Diretor

Cada decisão abaixo só pode ser tomada pelo diretor antes de iniciar qualquer implementação.

### Decisão 1 — Custo e privacidade da transcrição das reuniões
Como você quer transformar o áudio das reuniões em texto?

- **A) Transcrição 100% local e gratuita no seu PC (Whisper local)**
  - *Impacto:* custo zero; o áudio dos clientes nunca sai do seu computador (máxima segurança LGPD). Sem placa de vídeo dedicada, pode levar alguns segundos extras ou ficar pronta logo após o fim da reunião.
- **B) Pagar a OpenAI por hora de reunião (como está no Diego Copilot hoje)**
  - *Impacto:* transcrição aparece quase na hora (~1–2 segundos), mas custa cerca de US\$ 1 a US\$ 2 por hora de reunião (estimativa de R\$ 85 a R\$ 200/mês para 20 h/mês) e o áudio dos clientes é enviado aos servidores da OpenAI nos EUA.
- **C) Começar local e gratuito, deixando a OpenAI como opção desligada para ativar só se precisar**
  - *Impacto:* você não paga nada no dia a dia e protege o áudio dos clientes por padrão; se no futuro quiser velocidade máxima numa reunião específica, pode ligar a chave paga conscientemente.

### Decisão 2 — Respostas durante a reunião (ao vivo) ou depois da reunião?
O agente precisa responder enquanto o cliente ainda está falando, ou pode ajudar na consulta sob demanda e na ata depois?

- **A) Só depois da reunião (e sob demanda quando você perguntar)**
  - *Impacto:* funciona 100% de graça no seu PC sem travar a videochamada, com transcrição de alta precisão e zero risco de distração na tela durante a fala.
- **B) Ao vivo durante a reunião, só com base local e modelo gratuito no PC**
  - *Impacto:* custo zero e sigilo total, mas exige computador potente (idealmente com placa de vídeo) e as respostas podem levar de 5 a 20 segundos em vez de 3 segundos.
- **C) Ao vivo em até 3 segundos usando API paga**
  - *Impacto:* é o único modo que entrega sugestão rápida durante a conversa, mas exige pagar por uso de API e enviar trechos da conversa do cliente para nuvem externa.

### Decisão 3 — Onde gerar respostas e atas com IA?
Quando você quiser ajuda de IA para responder uma pergunta tributária ou montar a ata da reunião, qual caminho prefere?

- **A) Usar as IAs que você já assina (Claude / Google AI Pro / Microsoft 365) via botão "Copiar com fontes oficiais"**
  - *Impacto:* custo zero adicional e qualidade máxima de raciocínio tributário; você controla exatamente o que cola e nada sai do Pauta sozinho. Não é automático em tempo real.
- **B) Rodar uma IA local gratuita instalada no seu PC (ex.: Ollama)**
  - *Impacto:* custo zero e nada sai do computador (LGPD total), mas consome bastante memória RAM/GPU e tem qualidade menor que Claude/Gemini em questões tributárias complexas.
- **C) Pagar uma API de IA (ex.: OpenAI ou Anthropic API) integrada dentro do Pauta**
  - *Impacto:* resposta e ata aparecem direto dentro do Pauta sem copiar e colar, mas gera cobrança mensal por uso e envia o texto da consulta para o provedor escolhido.

### Decisão 4 — Guardar ou não as transcrições das reuniões?
Por padrão, o Diego Copilot apaga a transcrição ao fechar o aplicativo (retenção de 0 dias). Como o Pauta deve tratar o histórico de reuniões?

- **A) Guardar no seu PC por um prazo automático (ex.: 90 dias) e permitir excluir qualquer reunião com um clique**
  - *Impacto:* viabiliza a seção "Reuniões" no Pauta ligada aos e-mails do cliente, reduzindo acúmulo antigo de dados pessoais sob a LGPD.
- **B) Guardar no seu PC sem expiração automática (até você excluir manualmente)**
  - *Impacto:* histórico completo de longo prazo para consultar decisões antigas de clientes, mas aumenta a responsabilidade de proteção do disco e descarte manual pela LGPD.
- **C) Não guardar transcrição bruta — salvar apenas o resumo/escopo e as perguntas aprovadas por você**
  - *Impacto:* minimiza dados pessoais armazenados (melhor prática de minimização da LGPD), mas você perde o texto literal palavra por palavra depois que fechar a reunião.

### Decisão 5 — O que entra na primeira entrega de Reuniões no Pauta?
Para não atrasar o uso prático, qual escopo você prefere primeiro?

- **A) Seção "Reuniões" (escopo, transcrição, perguntas do cliente, consentimento e vínculo com e-mails) + base de normas oficial (`seed.json`), sem a aba de Treinamento**
  - *Impacto:* entrega mais rápida e focada no que você usa todo dia no escritório, mantendo o Pauta simples e alinhado ao `DESIGN.md`.
- **B) Tudo do item A + a aba de Treinamento tributário portada do Diego Copilot**
  - *Impacto:* concentra tudo num só aplicativo, mas adiciona ~3 a 4 dias extras de desenvolvimento e mais telas para manter.
- **C) Primeiro só importar/visualizar reuniões gravadas no Diego Copilot (Opção A) antes de decidir portar a captura**
  - *Impacto:* entrega rápida (4–6 dias) para testar o valor da seção Reuniões junto aos e-mails, mas exige continuar operando dois apps e manter a conta paga da OpenAI durante o teste.

---

## 6. Riscos de Segurança Encontrados no Código do Diego Copilot

Achados verificados diretamente no código-fonte de `Diego-Copilot-v0.1.0` (sem nenhuma alteração feita no código):

| # | Severidade | Arquivo e linha | Achado verificado | Impacto |
|---|---|---|---|---|
| **1** | **Alto** | `Audio.cs:204,218,311,316-350` | Streaming contínuo de PCM16 (microfone + toda a saída de áudio do Windows) para `wss://api.openai.com/v1/realtime?intent=transcription` **sem nenhum parâmetro `store: false`** no payload `SessionUpdate` (`Audio.cs:333-350`), diferente do que é feito em `/v1/responses` (`OpenAi.cs:87`). Além disso, `WasapiLoopbackCapture` captura qualquer som do PC (outras abas, notificações, chamadas). | Exposição de áudio bruto de clientes e terceiros fora do Brasil/ambiente local, com retenção sujeita à política padrão do endpoint Realtime na conta OpenAI. |
| **2** | **Alto** | `Knowledge.cs:227-228,285-307` | Proteção contra ZIP bomb confia no cabeçalho não confiável `entry.Length` (`entry.Length > EntryLimit`). Enquanto `Word`/`Excel` têm mitigação parcial por `XmlReaderSettings.MaxCharactersInDocument` (`Knowledge.cs:222`), `Conversations()` passa o stream descompactado direto para `JsonDocument.Parse(stream)` (`Knowledge.cs:293-294,303`) sem wrapper limitador de bytes lidos. | Um arquivo `.zip` malicioso com tamanho declarado adulterado no cabeçalho central pode descompactar gigabytes em memória e derrubar o processo por exaustão de RAM (DoS). |
| **3** | **Alto** | `Storage.cs:68-69`, `LibraryWindow.cs:21-25`, `Program.cs:164-165` | `Disk.Root` aceita sem validação a variável de ambiente `DIEGO_COPILOT_DATA` (`Storage.cs:68`). Clicar em "Abrir pasta inbox" passa `Disk.Inbox` para `Process.Start(new ProcessStartInfo(path) { UseShellExecute = true })` (`LibraryWindow.cs:24`, `Program.cs:164-165`). | Se `DIEGO_COPILOT_DATA` for alterada para um caminho UNC (`\\servidor\compartilhamento`) ou pasta compartilhada, a abertura da pasta pode vazar credenciais NTLM do Windows ou redirecionar leitura/gravação de `config.json`, biblioteca e sessões para local não confiável. |
| **4** | **Alto** | `Storage.cs:68-86,93`, `MainWindow.cs:9-10,407-409`, `Workspaces.cs:13-17` | Transcrições completas (`sessions/<guid>.json`), resumos, biblioteca (`knowledge/library.json`) e exercícios importados do ChatGPT ficam em **JSON em texto puro** sem criptografia em repouso (sem DPAPI) e sem restrição explícita de ACL além da herança do diretório. Exclusões usam `File.Delete` (`Storage.cs:105,110,116`) e a expiração só roda quando `SessionStore.List()` é chamado (`Storage.cs:96-114`), não em segundo plano. | Qualquer processo/malware sob o mesmo usuário (ou backup não cifrado do perfil) lê integralmente transcrições confidenciais de clientes; arquivos vencidos permanecem em disco se o usuário não reabrir a lista de sessões. |
| **5** | **Médio** | `OpenAi.cs:16-27`, `Program.cs:155-165`, `knowledge/seed.json:52` | `OfficialDomains` inclui o domínio raiz genérico `"gov.br"` (`OpenAi.cs:17`), fazendo com que **qualquer** subdomínio `*.gov.br` (dezenas de milhares de portais não tributários ou com open redirect) seja aceito por `IsOfficial()`. O próprio `seed.json:52` depende disso para aceitar `legis.senado.gov.br` (em vez de `senado.leg.br`). Além disso, `BindOfficialLinks` confia em `RichTextBox.DetectUrls = true` (`Program.cs:111`) e abre o link com `UseShellExecute = true` (`Program.cs:164-165`). | Enfraquece a fronteira de confiança de "fonte oficial tributária" e permite redirecionamento via eventual open redirect em subdomínio `*.gov.br` para destino malicioso no navegador. |
| **6** | **Médio** | `Storage.cs:197-217`, `MainWindow.cs:66,179-183`, `Audio.cs:306`, `SetupForm.cs:42,76-79` | O controle de orçamento (`Budget`) existe **apenas em memória RAM** e é zerado toda vez que o app é fechado/reaberto ou quando qualquer configuração é alterada em `SetupForm` (`MainWindow.cs:182`: `budget = new Budget(settings)`). Além disso, depende de tarifas digitadas manualmente (`SetupForm.cs:52`) e não da fatura real da OpenAI. | O teto de US\$ 3 pode ser ultrapassado facilmente em múltiplos reinícios, alterações de configuração ou desatualização das tarifas cadastradas. |
| **7** | **Médio** | `MainWindow.cs:16,203,396`, `Storage.cs:14` | Consentimento LGPD é apenas um checkbox booleano volátil (`consent.Checked`) sem persistência de prova (timestamp, participantes, escopo, modalidade de processamento) em `SessionRecord` (`Storage.cs:14`). | Sem trilha de auditoria para demonstrar conformidade caso um cliente questione a gravação/envio do áudio. |
| **8** | **Médio** | `Assistant.cs:40-42,93-119` | `Adviser.Ground` valida apenas se o texto da IA contém `[n]` correspondente a um índice de fonte oficial recuperada (`Assistant.cs:104-106`), sem verificar se o conteúdo afirmado corresponde ao trecho citado; no modo `web = true` (`Assistant.cs:93-98`), basta existir 1 link em `*.gov.br` para suprimir o aviso `Unverified`. | Risco de alucinação tributária "carimbada" como fundamentada se o modelo citar `[1]` fora de contexto ou anexar um link oficial genérico. |
| **9** | **Médio** | `DiegoCopilot.csproj:5-6`, `release/DiegoCopilot.exe`, `scripts/Compilar.ps1` | Executável autocontido de 73,6 MB distribuído **sem assinatura digital Authenticode** e sem pipeline CI reproduzível. Bloqueado pelo Smart App Control do Windows 11. | Inviabiliza implantação limpa em máquinas Windows 11 protegidas pelo Smart App Control e dificulta verificação de proveniência pelo usuário final. |
| **10** | **Baixo** | `Storage.cs:167`, `MainWindow.cs:61,206,233,244,305` | Apesar de `WindowsCredential.Save` zerar o buffer nativo (`Storage.cs:187`), `WindowsCredential.Load` devolve uma `string` gerenciada imutável (que permanece no heap do .NET até coleta de lixo) e `MainWindow.meetingKey` retém a chave OpenAI em memória durante toda a reunião, repassando-a a closures de `LiveAudio` e `OpenAi`. | Superfície ampliada caso haja dump de memória do processo durante ou logo após uma reunião. |
| **11** | **Baixo** | `Knowledge.cs:149-151,334-336` | A triagem automática de conteúdo pessoal na importação de conversas ChatGPT usa apenas uma lista fixa de 11 expressões (`"meu cachorro"`, `"minha esposa"`, etc.), sem detecção de CPF, CNPJ, e-mail, telefone ou nomes de clientes. | Mitigado parcialmente pela revisão manual obrigatória em `ConversationForm` (`LibraryWindow.cs:281-333`), mas sujeito a erro humano ao importar conversas com dados sensíveis de terceiros. |
