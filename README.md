# Pauta — Caixa de Entrada Consolidada (Windows 11)

O **Pauta** reúne em uma única caixa de entrada desktop os e-mails de três contas (Hotmail/Outlook pessoal, Gmail e IMAP corporativo/próprio), mostrando cada mensagem exatamente como chegou — sem IA no conteúdo, sem resumo automático, sem telemetria e sem servidor próprio.

Desde a `0.4.0`, a seção **Reuniões** é *local-first*: o áudio é gravado cifrado neste computador, a transcrição pode ser feita aqui mesmo (Parakeet ou whisper.cpp) e a Ata pode ser escrita pelo Claude da sua assinatura via MCP (`docs/MCP.md`). A OpenAI vira opção, não requisito.

- **Versão atual (`main`):** `v1` (`0.2.0`) consolidada — leitura somente-leitura na sincronização (`EXAMINE` + `BODY.PEEK`), envio explícito via SMTP (`Responder`, `Encaminhar` com anexos e `Novo e-mail`), `Arquivar`/`Excluir` seguros (`UID MOVE` / `UIDPLUS` sem `EXPUNGE` global), diálogos nativos do app, caixa de entrada com indicador de não lido e carimbo de recebimento (data, hora e conta), sem numeração sequencial inventada.
- **Histórico de branches:** `main` → `fix/v0-revisao` → `feat/v1-envio` → `fix/v1-revisao` → avanço em `main` via fast-forward.

---

## 1. Passo que só você pode dar (GitHub + Instalador Windows)

Este repositório local ainda **não tem remoto** e o Smart App Control do Windows 11 bloqueia a execução local de binários Rust não assinados — **não o desligue** (ele só volta reinstalando o Windows). Para gerar e baixar o instalador `.msi`/`.exe`:

1. **Crie o repositório no GitHub:** acesse [https://github.com/new](https://github.com/new), crie um repositório privado (ex.: `pauta`) **sem** README, `.gitignore` ou licença.
2. **Envie o código:** na pasta do projeto, execute:
   ```powershell
   git remote add origin https://github.com/<seu-usuario>/pauta.git
   git push -u origin main
   ```
3. **Baixe o instalador do workflow:** no GitHub, abra a aba **Actions** → **Build Windows Installer** → aguarde a execução automática (ou clique em **Run workflow**).
4. Ao concluir, baixe o artefato **`pauta-windows-installers`** com os instaladores `.msi` (WiX) e `.exe` (NSIS). O mesmo workflow executa `cargo test --lib` em `windows-latest`, cobrindo os testes `#[cfg(windows)]` de DPAPI e `Zone.Identifier`.

### Build local (em Windows 11 sem bloqueio de binários locais)
- **Pré-requisitos:** Node.js 20+, Rust (`x86_64-pc-windows-msvc`), Visual Studio 2022 Build Tools (C++) e WebView2 Runtime (nativo no Windows 11).
```powershell
npm install
npm run build              # compila frontend HTML/CSS/TS
npm run tauri dev          # abre o app em modo desenvolvimento
npm run tauri build        # gera .msi e .exe em src-tauri\target\release\bundle\
```

---

## 2. Como registrar o app no Microsoft Entra (Hotmail / Outlook pessoal)

> Desde **16/09/2024**, a Microsoft não aceita senha nem senha de app em IMAP/SMTP de contas pessoais. O Pauta usa **OAuth2 com PKCE** (cliente público, sem segredo).

1. Acesse [https://portal.azure.com](https://portal.azure.com) com uma conta Microsoft gratuita.
2. Abra **Microsoft Entra ID** → **Registros de aplicativo** (*App registrations*) → **Novo registro** (*New registration*).
3. Preencha:
   - **Nome:** `Pauta Desktop`.
   - **Tipos de conta com suporte:** **Somente contas pessoais da Microsoft** (*Personal Microsoft accounts only*).
   - **URI de Redirecionamento:** selecione **Aplicativos móveis e da área de trabalho** (*Public client/native*) e informe `http://127.0.0.1` (o Entra aceita qualquer porta efêmera em loopback para clientes públicos; o Pauta usa `http://127.0.0.1:<porta>` para evitar divergência IPv4/IPv6 de `localhost`).
4. Clique em **Registrar** e copie o **ID do aplicativo (cliente)** (*Application (client) ID*).
5. Crie `%APPDATA%\Pauta\pauta.config.json` (modelo em `pauta.config.example.json`):
   ```json
   {
     "microsoft_client_id": "SEU-APPLICATION-CLIENT-ID-AQUI"
   }
   ```
6. No Pauta → **Adicionar conta…** → **Outlook** → informe o e-mail e clique em **Entrar com Microsoft**.

---

## 3. Como gerar a Senha de App do Gmail

> O Pauta não usa OAuth do Google nesta versão porque apps não verificados têm login que expira a cada 7 dias.

1. Acesse [https://myaccount.google.com/security](https://myaccount.google.com/security).
2. Confirme que a **Verificação em duas etapas** está ativada.
3. Busque **Senhas de app**, crie uma senha chamada `Pauta Windows` e copie os **16 caracteres**.
4. No Pauta → **Adicionar conta…** → **Gmail**, informe seu e-mail e cole a senha de app.

---

## 4. Onde ficam os dados e segredos

| Dado | Localização | Proteção |
|---|---|---|
| Banco SQLite (cache local de mensagens, anexos e reuniões) | `%APPDATA%\Pauta\pauta.db` (+ `pauta.db-wal` e `pauta.db-shm`) | Schema versionado (`PRAGMA user_version = 4`); exclusões no servidor limpam o cache local correspondente em transação. Modo WAL: as gravações entram primeiro no `pauta.db-wal` e só passam ao `pauta.db` no checkpoint, por isso a data de modificação do `.db` pode não mudar durante o uso |
| Falas, perguntas, respostas e atas das reuniões | Colunas `*_enc` do `pauta.db` | Cifradas com DPAPI por coluna; apagadas automaticamente 90 dias depois (na abertura e a cada 6 h) |
| Áudio gravado das reuniões | `%APPDATA%\Pauta\recordings\<id da reunião>\eu` e `\outros` | Uma trilha por canal, em blocos de ~30 s (`000001.blk`…) cifrados com DPAPI; apagado com a reunião e pela retenção de 90 dias |
| Modelos dos motores locais | `%APPDATA%\Pauta\models\` (`parakeet-tdt-0.6b-v3-int8\` e `ggml-<modelo>.bin`) | Baixados só com consentimento (Preferências › Transcrição); dado público, sem cifra |
| Logs do app (sem chaves; rotação de 5 MB) | `%LOCALAPPDATA%\br.com.pauta.desktop\logs` | Menu Ajuda → Abrir pasta de logs |
| Chave da OpenAI | `%APPDATA%\Pauta\secrets\openai.bin` | Cifrada com DPAPI; a interface mostra só `sk-…` e os 4 últimos caracteres |
| Chave das respostas (opcional) | `%APPDATA%\Pauta\secrets\respostas.bin` | Só quando as respostas usam endereço próprio, como o 9Router. Cifrada com DPAPI; a chave da OpenAI nunca é enviada a esse endereço |
| Refresh token Microsoft (OAuth2) | `%APPDATA%\Pauta\secrets\<account_id>.bin` | Cifrado com **DPAPI do Windows** (`CryptProtectData`, escopo do usuário; sem limite de 2560 bytes). **Nunca** grava `access_token` em disco |
| Access token Microsoft | Apenas em memória (`TokenCache`) | Renovado automaticamente na abertura e serializado por conta (`tokio::sync::Mutex`) |
| Senhas Gmail e IMAP | **Gerenciador de Credenciais do Windows** (`PautaDesktopMail`) | Via crate `keyring` (`windows-native`) |
| Client ID Microsoft Entra | `%APPDATA%\Pauta\pauta.config.json` | Apenas ID público (sem segredo) |
| Anexos abertos | `%TEMP%\Pauta\anexos\<message_id>\` | Nome higienizado + fluxo NTFS `:Zone.Identifier` (`ZoneId=3`, Mark of the Web) |

---

## 5. Crates e Decisões Técnicas

- **Stack:** Tauri 2 (Rust) + HTML, CSS e TypeScript puros (zero framework de UI).
- **Crates principais (100% gratuitas e open-source):**
  - `async-imap` (`0.10`, `runtime-tokio`) + `tokio-native-tls` (Windows SChannel nativo)
  - `lettre` (`0.11`, `tokio1-native-tls`) — envio SMTP (XOAUTH2 para Hotmail, STARTTLS/TLS para Gmail e IMAP) com `In-Reply-To`, `References` e anexos originais no encaminhamento
  - `mail-parser` (`0.9`) — `text/plain` preferido sobre HTML real
  - `ammonia` (`4.0`) — sanitização HTML, remoção de `target` em links e bloqueio de imagens remotas por padrão
  - `oauth2` (`4.4`) + loopback `127.0.0.1:<porta>` resiliente a preconnect e `/favicon.ico`
  - `windows-sys` (`0.59`, MIT/Apache) — DPAPI (`CryptProtectData` / `CryptUnprotectData`) para `refresh_token` Microsoft
  - `keyring` (`3.6`, `windows-native`) — senhas curtas (Gmail/IMAP) e fallback fora do Windows
  - `rusqlite` (`0.32`, `bundled`) — cache local e migrações via `PRAGMA user_version`
- **Decisões registradas:**
  - **Sincronização estritamente somente leitura:** toda caixa abre com `EXAMINE` e baixa com `BODY.PEEK[]` / `BODY.PEEK[HEADER]`. E-mails apagados ou movidos no servidor (ou com `UIDVALIDITY` antigo) são removidos do cache local junto com seus anexos em transação, sem tocar no servidor.
  - **Ordenação da caixa:** `date_ts` decrescente (mais recente primeiro) com `id` como desempate; ordenação alternativa por Remetente.
  - **Carga preguiçosa > 5 MB:** a sincronização consulta `RFC822.SIZE` e `BODYSTRUCTURE`; mensagens acima de 5 MB baixam inicialmente apenas cabeçalho + parte de texto e hidratam corpo/anexos sob demanda na abertura (ainda com `EXAMINE` + `BODY.PEEK[]`).
  - **IMAP sem TLS:** opção oculta na interface e recusada em builds de release (liberada apenas em debug ou com `PAUTA_ALLOW_INSECURE_IMAP=1` para testes locais).
  - **Anexos e links:** 57 extensões executáveis/perigosas são bloqueadas com opção apenas de "Mostrar na pasta"; 15 extensões ativas (`html`, `htm`, `svg`, `xml`, `docm`, `xlsm`, `pptm`, `dotm`, `xltm`, `potm`, `ppsm`, `sldm`, `mht`, `mhtml`, `xhtml`) pedem confirmação explícita em diálogo próprio do app; links em HTML têm `target` removido pelo `ammonia`, interceptam `click` e `auxclick`, abrem apenas `http`/`https`/`mailto` (com diálogo próprio se texto visível e destino divergirem); `on_navigation` bloqueia navegação externa e `on_new_window` recusa janelas novas (`NewWindowResponse::Deny`); CSP `img-src` permite apenas `'self' data: https:`.
  - **Movimentação segura (Arquivar e Excluir):** lê `CAPABILITY` da sessão; usa `UID MOVE` (RFC 6851) quando disponível, cai para `UID COPY` + `UID STORE \Deleted` + `UID EXPUNGE <uid>` (RFC 4315) quando só há `UIDPLUS`, e recusa sem alterar servidor/banco se o servidor não suportar nenhum dos dois. `move_message_on_server_with_override` (`#[doc(hidden)]`) apenas restringe a estratégia às capacidades anunciadas pelo servidor, jamais amplia. `session.expunge()` sem UID é proibido em todo `src-tauri/src`.
  - **Envio explícito:** nenhum caminho envia e-mail sem o clique do diretor em **Enviar** (sem envio por atalho, sincronização ou retry automático). `mark_read_on_server` vem desligada por padrão.

---

## 6. Testes Automatizados

```powershell
# Build frontend
npm run build

# Testes unitários (Windows nativo ou GitHub Actions windows-latest)
cd src-tauri
cargo test --lib

# Testes de integração IMAP + SMTP contra GreenMail local (Docker)
docker compose -f docker/docker-compose.test.yml up -d
cd src-tauri
cargo test --test imap_greenmail -- --ignored --test-threads=1
cargo test --test v1_send_and_actions -- --ignored --test-threads=1
docker compose -f docker/docker-compose.test.yml down
```

---

## 7. Status Honesto

### O que foi testado em Docker (Linux `pauta-rust-test` + GreenMail 2.1.3)
- **`npm run build` (`tsc && vite build`):** **OK** (0 erros) e `0` ocorrências de `window.confirm`/`window.alert` em `src/`.
- **33/33 testes unitários Rust (`cargo test --no-default-features --lib`):**
  - Migração versionada SQLite (`PRAGMA user_version` → 2) preservando mensagens ativas, estado de leitura/resposta e anexos ao remover o esquema legado;
  - Extração de prévia e preferência por `text/plain`;
  - Sanitização HTML (`ammonia`), remoção de `target="_blank"` e bloqueio de imagens remotas;
  - Cabeçalhos de resposta/encaminhamento (`In-Reply-To`, `References`, citação);
  - `lettre` MIME + anexos + recusa de corpo vazio ou destinatário inválido + isolamento de `sync.rs` sem SMTP;
  - Seleção de movimentação `MOVE`/`UIDPLUS`/`Unsupported`, restrição estrita em `resolve_move_strategy` (nunca amplia capacidades) e proibição de `EXPUNGE` sem UID em `src-tauri/src/`;
  - Payload DPAPI sem `access_token`, `TokenCache`, classificação/higienização de 57 extensões bloqueadas e 15 de confirmação, links externos/`on_navigation`, recusa de IMAP sem TLS em release e loopback OAuth resiliente.
- **2/2 testes de integração GreenMail (`imap_greenmail`):**
  1. `greenmail_sync_preserves_server_unseen_state_and_dedup` — mistura das 3 contas ordenadas por hora, `SEARCH SEEN` vazio no servidor, reabertura sem duplicação e tratamento de conta offline.
  2. `greenmail_deleted_message_and_attachments_disappear_on_next_sync` — exclusão no servidor remove mensagem e anexos do cache local na sincronização seguinte preservando as demais e mantendo `SEARCH SEEN` vazio.
- **3/3 testes de integração GreenMail (`v1_send_and_actions`):**
  1. `v1_reply_threads_correctly_saves_once_in_sent_forwards_attachment_and_moves` — thread `In-Reply-To`/`References`, cópia única em `Sent`, encaminhamento com anexo original, mover para `Archive` e `Trash`, `mark_read_on_server` desligado por padrão.
  2. `v1_archive_and_delete_preserve_other_deleted_flagged_messages` — cobre `MOVE` (RFC 6851), `UIDPLUS` (RFC 4315) e recusa em servidor sem suporte, provando que outra mensagem marcada com `\Deleted` sem expunge permanece intacta na `INBOX`.
  3. `v1_smtp_failure_does_not_mark_message_replied` — falha SMTP mantém a mensagem não marcada como respondida.
- **Conferência visual (`docs/capturas/`):** capturas lado a lado do modo navegador (`npm run dev`, dados de demonstração) e de `_originais/mockup-index.html` a `1440×900` e `390×844` (`app-1440x900.png`, `mockup-1440x900.png`, `app-390x844.png`, `mockup-390x844.png`).

### O que só o workflow do GitHub Actions (`windows-latest`) testa
- `secrets::tests::dpapi_roundtrip_handles_4000_char_token` (`#[cfg(windows)]`).
- `attachments::tests::writes_ntfs_zone_identifier_mark_of_the_web` (`#[cfg(windows)]`).
- Compilação desktop completa (`tauri` 2.13 com `on_new_window(NewWindowResponse::Deny)`) e geração dos instaladores `.msi` / `.exe`.

### O que ficou sem testar
- Leitura, movimentação (`MOVE`) e envio ao vivo com contas reais de teste em Hotmail pessoal (OAuth2 Entra ID + `outlook.office365.com:993` / `smtp-mail.outlook.com:587`) e Gmail (`imap.gmail.com:993` / `smtp.gmail.com:587` com senha de app).
- Conferência manual interativa dos diálogos nativos dentro da janela Tauri instalada no Windows 11.
- Agenda continua fora de escopo. Reuniões: ver a seção 8.

---

## 8. Reuniões (branch `feat/reunioes`)

O Pauta abre em **Reuniões**, uma tabela com as vistas Todas, Por cliente e Com pendência. Cada reunião é **uma página**, a mesma antes, durante e depois da gravação. **Nova reunião** (`Ctrl+N`) abre a página em branco: título, cliente, onde é a conversa e as anotações, com **Gravar** logo abaixo. O aviso LGPD aparece como texto junto de **Gravar**; clicar em Gravar confirma que os participantes foram avisados.

**Anotações:** escreva em qualquer ponto da página. `/` abre o menu de blocos (texto, título, lista, a fazer, pergunta do cliente); `#`, `-` e `[]` também funcionam. Gravando, cada bloco guarda a hora da gravação, e clicar na hora abre a conversa naquele ponto. **Perguntas** e **Conversa** ficam no painel da direita, que pode ser escondido.

**Gravando:** a barra no pé da página mostra o relógio, o nível do microfone e o do computador, Pausar e Encerrar. Se o microfone ficar mudo, ela avisa "Sua voz não está sendo gravada." e oferece trocar de microfone. Encerrar vale no primeiro clique, e o aviso seguinte traz **Continuar gravando**, que retoma a mesma reunião. O botão do Pauta na barra de tarefas do Windows ganha um ponto vermelho.

A **janelinha** (ícone da bandeja, menu Nova gravação ou `Ctrl+Alt+G`) grava sem abrir a janela principal. Gravando, ela abre sozinha no canto da tela (Preferências › Abrir a janelinha ao começar a gravar), com relógio, som, pausar, encerrar, a última pergunta com a resposta, a última fala e um campo **Anotar…**, que escreve na página da reunião. Fica fora da captura de tela: quem vê a tela compartilhada não a vê. **Aprofundar**, na página, detalha uma resposta (por quê, quem faz o quê, fontes) numa chamada paga, só sob demanda; frase sem citação conferida é descartada. O botão **Mais**, na lateral, reúne a fila de trabalhos, OpenAI e custos, atalhos e sobre. Exceção paga aprovada pelo diretor: OpenAI, teto de US$ 50/mês.

### Como funciona
- **Dois canais:** Eu (microfone do diretor) e Outros (áudio do computador). Só falas do canal Outros viram pergunta do cliente.
- **Aviso obrigatório:** o texto fica à vista ao lado de **Gravar** e é guardado com a reunião. Muda com o motor: com o local, diz que o áudio não sai do computador; com a OpenAI, que o áudio também vai à OpenAI (EUA). Os dois dizem que áudio e transcrição ficam cifrados por 90 dias e podem ser excluídos.
- **Gravação local:** sempre ligada. O áudio de cada canal vai primeiro para a gravação cifrada e só depois para a transcrição, que nunca segura a captura. Se a transcrição cair (rede, créditos, chave), a reunião continua gravando; ao final, **Transcrever de novo** (menu "…" da página) refaz as falas a partir da gravação, com o motor escolhido; as falas atuais só são trocadas quando a nova transcrição termina.
- **Ao vivo:** com o Parakeet baixado, a conversa é transcrita neste computador enquanto a reunião acontece, sem custo. Sem ele, pela OpenAI, se houver chave e créditos. Sem nenhum dos dois, a reunião só grava e é transcrita depois; a gravação fica na lista como "sem transcrição". As **respostas** às perguntas precisam da OpenAI em qualquer caso; sem créditos, as perguntas aparecem sem resposta e ficam pendentes.
- **Antes de gravar:** a tela diz o que vai acontecer com a transcrição e, se não houver nenhuma, oferece baixar o motor local ali mesmo. A OpenAI não informa o saldo, então o Pauta confere os créditos com uma chamada mínima (um vetor de uma palavra, muito abaixo de um centavo, que entra no teto), no máximo a cada 10 minutos. "Testar" mede o microfone e o som do computador pelo mesmo caminho da gravação, sem gravar nada.
- **Gravações sem transcrição:** a lista de reuniões mostra quantas são e transcreve todas de uma vez quando há um motor pronto (o local primeiro; pela OpenAI, só depois de confirmar, porque é paga).
- **Motores de transcrição** (Preferências › Transcrição), atrás da interface `TranscriptionEngine`:
  - **Local (Parakeet TDT 0.6b v3, sherpa-onnx)**: o recomendado, sem custo e sem enviar áudio. Modelo da NVIDIA (CC-BY-4.0), 671 MB, baixado do Hugging Face numa revisão fixa. Num áudio de teste em português de 4 min 50 s, num PC de 12 núcleos lógicos: 21 s e 13% de palavras erradas, contra 91 s e 20% do whisper `small`. As siglas novas (CBS, IBS) ainda saem erradas nos dois.
  - **Local (whisper.cpp, `whisper-rs`)**: idioma `pt`, `initial_prompt` com o vocabulário tributário. Precisa do modelo baixado (base 148 MB, small 488 MB, medium 1,5 GB ou large-v3-turbo q5_0 574 MB, o de melhor qualidade em português e o mais lento em CPU, indicado para "Transcrever de novo"). O instalador oficial já vem com os dois motores. A tela mostra a velocidade medida neste computador na última transcrição de cada um.
  - A placa de vídeo não é usada: nos testes, o whisper com CUDA numa GT 1030 levou 53 s no mesmo áudio, mais que o Parakeet no processador, e exigiria centenas de MB de bibliotecas.
  - **OpenAI Realtime**: `session.update` tipo `transcription`, PCM 24 kHz, idioma `pt` e dica de vocabulário. Cerca de US$ 1,02 por hora por canal ao vivo.
  - O fim de cada fala vem do silêncio local. Um filtro descarta no canal Outros o eco da fala do diretor.
- **Economia:** "Transcrever ao vivo só a outra parte" manda ao vivo só o canal Outros; o canal Eu é transcrito da gravação no fim da reunião e encaixado pelo horário.
- **Erros e quedas:** toda falha da transcrição aparece com o motivo, num aviso persistente acima dos diálogos. Quedas reconectam com espera crescente (1 s a 20 s); chave recusada ou conta sem créditos desligam só a transcrição, nunca a reunião. A chave é conferida ao salvar e antes de gravar (`GET /v1/models/{modelo}`). Reunião que caiu fica "Interrompida — motivo".
- **Ata pelo Claude:** o servidor MCP `pauta-mcp` (stdio) lê reuniões, transcrições e normas e só grava rascunho de ata. Instalação: `docs/MCP.md`.
- **Perguntas:** a classificação é local e sem custo. Pergunta repetida não é respondida de novo. A busca usa só normas **conferidas**, de domínio oficial (lista fechada), revisadas há no máximo 120 dias e já vigentes. Sem base válida, a pergunta fica pendente e nada vai à OpenAI.
- **Respostas:** Responses API com `store: false`. A IA recebe só os trechos numerados. Toda citação `[n]` é conferida contra o trecho; resposta sem citação conferida é descartada. A resposta é sempre sugestão (selo "Não revisado").
- **Pergunta para e-mail:** monta um rascunho no compositor. Nada sai sem o clique em **Enviar**.
- **Teto:** o gasto fica no SQLite e não zera ao reiniciar. Aviso aos 80%. No teto, toda chamada paga é recusada antes de sair, e a reunião ao vivo para de enviar áudio. O diretor pode liberar o mês em Reuniões › OpenAI e custos. O áudio enviado entra no teto a cada 30 s.
- **Base de normas:** importa PDF, DOCX, XLSX, TXT e MD com limite real de bytes. Tudo entra **pendente**. Só depois de conferir o texto na fonte o diretor marca "Conferi hoje". A base de exemplo própria (LC 214/2025, EC 132/2023, orientação RFB) também entra pendente, porque os trechos são resumos e não texto literal. O `seed.json` do Diego Copilot só pode ser importado depois da autorização do autor.
- **Treinamento:** exercícios ligados à base, com correção local por conceitos. Os de mais lacunas aparecem primeiro.

### Motores locais: build com whisper e Parakeet
Os motores locais ficam nas features `whisper` e `parakeet` do Cargo. O CI do instalador compila e testa com as duas (passo obrigatório), e transcreve um áudio de exemplo com o modelo do Parakeet de verdade. A feature `parakeet` baixa no build a biblioteca pronta do sherpa-onnx (release oficial no GitHub, 130 MB); o CI confere o SHA-256 dela antes. O `whisper-rs` compila o whisper.cpp e precisa de CMake e do `libclang` (LLVM). Sem `GGML_NATIVE=OFF`, o whisper.cpp seria otimizado para a CPU de quem compila e poderia travar ("instrução ilegal") em outras máquinas; com ele, usa a base AVX/AVX2/FMA, presente em todo PC com Windows 11. Build local igual ao do CI:

```powershell
winget install LLVM.LLVM Kitware.CMake
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
$env:GGML_NATIVE = "OFF"
npm run tauri build -- --features whisper,parakeet
```

Sem as features (`npm run tauri build` puro), o app funciona igual, mas Preferências › Transcrição oferece só a OpenAI.

O `.cargo/config.toml` da raiz liga o runtime C/C++ estático (`+crt-static` e `CMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded`). Sem isso, o whisper.cpp faz o `pauta.exe` exigir `MSVCP140.dll` (Visual C++ Redistributable) e o app trava na abertura em PCs sem ele, como o Windows Sandbox. O CI confere as dependências do exe com `dumpbin /dependents`.

### Status honesto
- **Testado (Windows, sem chamada real):** 133 testes unitários Rust em `cargo test --no-default-features --lib`, mais os de antes (Docker: 94/94). Incluem teto e persistência do gasto, chave cifrada, `store: false`, protocolo Realtime contra servidor WebSocket falso, filtro de eco, pipeline de perguntas (diretor ignorado, repetição, base inválida sem custo, citação inventada descartada), motor ao vivo com dois canais, pausa e recusa no teto, normas, importadores e treinamento.
- **Compilação desktop:** `cargo check --features desktop` OK em Docker Linux com as bibliotecas do Tauri.
- **Telas:** conferidas no navegador (`npm run dev`, dados de exemplo).
- **Captura ligada à reunião ao vivo:** **Iniciar reunião** abre o microfone e a saída do PC (WASAPI loopback) e envia cada canal à transcrição. Na reunião presencial só há microfone, e o áudio dele vai para o canal Outros, para as perguntas do cliente serem detectadas.
- **Novos testes da 0.4.0:** servidor que fecha logo após abrir vira erro com o motivo, reconecta e a reunião não cai; falha permanente desliga só a transcrição; gravação continua durante a queda e "Transcrever depois" refaz as falas; reunião só gravada guarda o motivo; duração e status "Interrompida"; motor local sem a feature recusa com mensagem clara; MCP com banco em memória.
- **Não testado:** a velocidade do Parakeet dentro do app no Windows (medida só fora dele, num contêiner Linux no mesmo PC) e a gravação com headset de verdade. Roteiro: `docs/HOMOLOGACAO-WINDOWS.md`.
- **Não testado:** o ramo Windows da captura (`wasapi`) não compila no Docker Linux. Ele só é compilado no workflow `windows-latest` e só funciona de fato no Windows 11, com dispositivos reais.

### Homologação real (só com autorização do diretor; gasta crédito da OpenAI)
1. Confirmar na documentação oficial da OpenAI os nomes atuais dos modelos e ajustar em Reuniões › OpenAI e custos. Padrões: `gpt-live-transcribe`, `gpt-5.4-mini` e `text-embedding-3-small`.
2. Conferir na página de preços os valores por minuto de áudio e por milhão de tokens. Ajustar a tabela se mudar (`Pricing`, preferência `openai_pricing`).
3. Cadastrar a chave de um projeto OpenAI com limite de gasto também configurado no painel da OpenAI.
4. Fazer uma reunião de teste interna de 5 minutos, com fone de ouvido, e conferir: a transcrição dos dois canais, a ausência de eco, uma pergunta com resposta citada e o custo registrado.
5. Conferir que, depois de 90 dias, a reunião some, ou testar com a data do sistema avançada numa máquina de teste.

## 9. Licença e assinatura

O Pauta é código aberto, sob a licença MIT (`LICENSE`). Os instaladores das tags `v*` são assinados de graça pela SignPath Foundation, para o Windows (inclusive com o Controle de Aplicativos Inteligente ligado) aceitar o app sem aviso. Regras, papéis e privacidade: `CODE_SIGNING_POLICY.md`.

Para ligar a assinatura, depois de o projeto ser aceito na SignPath:

1. Na SignPath, criar o projeto `pauta`, a política `release-signing` e as configurações de artefato `app` e `installers` (copiar de `.signpath/app.xml` e `.signpath/installers.xml`), com este repositório como origem confiável.
2. No GitHub, em Settings › Secrets and variables › Actions, cadastrar `SIGNPATH_API_TOKEN` e `SIGNPATH_ORGANIZATION_ID`.
3. Criar uma tag `v*`. O build para em cada assinatura até alguém aprovar o pedido na SignPath.

Sem os segredos, o build continua gerando instaladores sem assinatura.
