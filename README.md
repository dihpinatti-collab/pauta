# Pauta — Caixa de Entrada Consolidada (Windows 11)

O **Pauta** reúne em um único livro de protocolo desktop os e-mails de três contas (Hotmail/Outlook pessoal, Gmail e IMAP corporativo/próprio), mostrando cada mensagem exatamente como chegou — sem IA, sem resumo automático, sem telemetria e sem servidor próprio.

- **Versão atual nesta branch (`feat/v1-envio`):** `v1` (`0.2.0` — leitura, resposta, encaminhamento com anexos, novo e-mail, arquivar, excluir em 2 cliques para Lixeira e preferência opcional para marcar lido no servidor).
- **Branch `fix/v0-revisao`:** preserva a entrega `v0` estritamente somente leitura com todas as 8 correções da revisão (sem código de envio).

---

## 1. Instalação, Build e Geração do Instalador via GitHub Actions

### Pré-requisitos de build local no Windows 11
- **Node.js** 20+
- **Rust** (`rustup`, target `x86_64-pc-windows-msvc`)
- **Microsoft Visual Studio 2022 Build Tools** com **"Desenvolvimento para desktop com C++"**
- **WebView2 Runtime** (nativo no Windows 11)

```powershell
npm install
npm run build              # compila frontend HTML/CSS/TS
npm run tauri dev          # abre o app em modo desenvolvimento
npm run tauri build        # gera .msi e .exe em src-tauri\target\release\bundle\
```

### Como gerar o instalador `.msi`/`.exe` pelo GitHub Actions (sem mexer no Smart App Control)
Se o Windows 11 local estiver com o Controle de Aplicativos Inteligente (*Smart App Control*) ativo, **não o desligue** (ele só pode ser reativado reinstalando o Windows). Use o workflow gratuito `.github/workflows/build-windows.yml` em `windows-latest`:

1. Crie um repositório privado no GitHub (ex.: `pauta`) em [https://github.com/new](https://github.com/new) **sem** README/gitignore inicial.
2. Na pasta do projeto, conecte o remoto e envie a branch desejada:
   ```powershell
   git remote add origin https://github.com/<seu-usuario>/pauta.git
   git push -u origin main
   git push -u origin fix/v0-revisao
   ```
3. No GitHub, abra a aba **Actions** → **Build Windows Installer (v0)** → clique em **Run workflow** (ou aguarde a execução automática do push).
4. Ao concluir, baixe o artefato **`pauta-windows-installers`** contendo o instalador `.msi` (WiX) e o instalador `.exe` (NSIS). Esse mesmo workflow executa `cargo test --lib` em `windows-latest`, validando inclusive os testes `#[cfg(windows)]` de DPAPI e `Zone.Identifier`.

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
| Banco SQLite (cache + livro de protocolo) | `%APPDATA%\Pauta\pauta.db` | Números de protocolo sequenciais nunca reutilizados |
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
  - `ammonia` (`4.0`) — sanitização HTML + bloqueio de imagens remotas por padrão
  - `oauth2` (`4.4`) + loopback `127.0.0.1:<porta>` resiliente a preconnect e `/favicon.ico`
  - `windows-sys` (`0.59`, MIT/Apache) — DPAPI (`CryptProtectData` / `CryptUnprotectData`) para `refresh_token` Microsoft
  - `keyring` (`3.6`, `windows-native`) — senhas curtas (Gmail/IMAP) e fallback fora do Windows
  - `rusqlite` (`0.32`, `bundled`) — cache local e livro de protocolo
  - `window-vibrancy` (`0.6`, MIT/Apache) — efeito Mica/Acrylic do Windows 11 somente na moldura (fallback `--chrome-solid`)
- **Decisões registradas:**
  - **Modo somente leitura estrito na v0:** toda caixa abre com `EXAMINE` e baixa com `BODY.PEEK[]` / `BODY.PEEK[HEADER]`.
  - **Carga preguiçosa > 5 MB:** a sincronização consulta `RFC822.SIZE` e `BODYSTRUCTURE`; mensagens acima de 5 MB baixam inicialmente apenas cabeçalho + parte de texto e hidratam o corpo/anexos sob demanda na abertura (ainda com `EXAMINE` + `BODY.PEEK[]`).
  - **IMAP sem TLS:** opção oculta na interface e recusada em builds de release (liberada apenas em debug ou com `PAUTA_ALLOW_INSECURE_IMAP=1` para testes locais).
  - **Anexos e links:** 37 extensões executáveis/perigosas são bloqueadas com opção apenas de "Mostrar na pasta"; 7 extensões ativas (`html`, `htm`, `svg`, `xml`, `docm`, `xlsm`, `pptm`) pedem confirmação explícita; links em HTML são interceptados e abertos apenas se `http`/`https`/`mailto` (com alerta se o texto visível diferir do destino real); `on_navigation` bloqueia navegação externa na janela; CSP `img-src` permite apenas `'self' data: https:`.

---

## 6. Testes Automatizados

```powershell
# Testes unitários (Windows nativo ou GitHub Actions windows-latest)
cd src-tauri
cargo test --lib

# Testes de integração v0 + v1 contra GreenMail local (Docker)
docker compose -f docker/docker-compose.test.yml up -d
cd src-tauri
cargo test --test imap_greenmail -- --ignored --test-threads=1
cargo test --test v1_send_and_actions -- --ignored --test-threads=1
docker compose -f docker/docker-compose.test.yml down
```

---

## 7. Status Honesto (v0 revisada + v1)

### Recursos entregues na v1 (`feat/v1-envio`)
- **Responder:** abre diálogo com `De` fixo na conta de origem, `Para`, `Assunto "Re: …"`, corpo vazio, botão `Enviar` desativado com corpo vazio e aviso explícito. Nenhum atalho (nem `Ctrl+Enter`), nem envio agendado ou automático dispara envio — **apenas o clique em Enviar**. Envia com `In-Reply-To`, `References` e citação abaixo do texto; marca ícone verde de respondido e exibe toast somente após confirmação SMTP (em erro, rascunho permanece aberto com mensagem em português).
- **Cópia única em Enviados:** Hotmail e Gmail gravam sozinhos pelo SMTP (sem `APPEND` duplicado); IMAP genérico consulta `HEADER Message-ID` antes de fazer `APPEND` em `Sent`.
- **Encaminhar:** envia pela conta de origem levando os anexos originais (hidratando mensagens > 5 MB sob demanda).
- **Novo e-mail:** escolha da conta de origem no diálogo.
- **Arquivar e Excluir:** Arquivar (`Arquivar` ou `e`) move para `Archive` no servidor; Excluir (botão isolado) exige 2º clique armado por 3 segundos e move para `Trash` (nunca apaga definitivamente).
- **Preferências (`Arquivo → Preferências…`):** opção **"Marcar e-mails como lidos no servidor ao abrir"** desligada por padrão.

### O que foi testado em Docker (Linux `pauta-rust-test` + GreenMail)
- `npm run build` (`tsc && vite build`): **OK** (0 erros).
- **28/28 testes unitários Rust:** protocolo, prévia, sanitização HTML, cabeçalhos de resposta/encaminhamento, `lettre` MIME + anexos + recusa de corpo vazio, DPAPI payload sem `access_token`, `TokenCache`, classificação/higienização de anexos, links externos/`on_navigation`, recusa de IMAP sem TLS em release e loopback OAuth resiliente.
- **2/2 testes GreenMail v0 (`imap_greenmail`):** mistura das 3 contas, `SEARCH SEEN` vazio, persistência de protocolo, offline e reconciliação de exclusões sem reusar protocolo.
- **1/1 teste GreenMail v1 (`v1_send_and_actions`):** resposta com `In-Reply-To`/`References` corretos na caixa do destinatário, cópia única em `Sent` (sem duplicata), encaminhamento com anexo original, mover para `Archive` e `Trash` no servidor, e preferência `mark_read_on_server` desligada por padrão.

### O que só o workflow do Windows (`windows-latest`) testa
- `secrets::tests::dpapi_roundtrip_handles_4000_char_token` (`#[cfg(windows)]`).
- `attachments::tests::writes_ntfs_zone_identifier_mark_of_the_web` (`#[cfg(windows)]`).
- Compilação desktop completa (`tauri` + `window-vibrancy` Mica/Acrylic) e empacotamento `.msi` / `.exe`.

### O que continua sem teste com conta real
- Envio/leitura ao vivo em Hotmail pessoal (OAuth2 Entra ID + `smtp-mail.outlook.com:587`) e Gmail (`smtp.gmail.com:587` com senha de app), aguardando suas contas de teste e `microsoft_client_id`.

