# Pauta — Caixa de Entrada Consolidada (Windows 11)

O **Pauta** reúne em um único livro de protocolo desktop os e-mails de três contas (Hotmail/Outlook pessoal, Gmail e IMAP corporativo/próprio), mostrando cada mensagem exatamente como chegou — sem IA, sem resumo automático, sem telemetria e sem servidor próprio.

- **Versão atual nesta branch (`fix/v0-revisao`):** `v0` (somente leitura — nenhuma alteração no servidor, com todas as 8 correções da revisão aplicadas).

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

# Teste de integração IMAP contra GreenMail local (Docker)
docker compose -f docker/docker-compose.test.yml up -d
cd src-tauri
cargo test --test imap_greenmail -- --ignored --test-threads=1
docker compose -f docker/docker-compose.test.yml down
```

---

## 7. Status Honesto da Entrega v0 (pós-revisão `fix/v0-revisao`)

### O que cada item da revisão resolveu
1. **Tokens Microsoft (DPAPI + cache em memória):** apenas `refresh_token` é persistido, cifrado via DPAPI em `%APPDATA%\Pauta\secrets\<account_id>.bin`; `access_token` vive só em memória com lock por conta (`tokio::sync::Mutex`) e grava rotação de `refresh_token`.
2. **Anexos seguros + `Zone.Identifier`:** bloqueio de 37 extensões (incluindo dupla extensão e pontos/espaços no fim), confirmação para 7 extensões ativas, higienização de nomes reservados do Windows (`CON`, `NUL`, `COM1` etc.) e gravação de `<arquivo>:Zone.Identifier` (`ZoneId=3`).
3. **Links externos + CSP + `on_navigation`:** interceptação delegada em `.email-html-body` com detecção de link mascarado, comando Rust restrito a `http`/`https`/`mailto`, `on_navigation` travado à origem do app e `http:` removido de `img-src`.
4. **Interface fiel ao mockup aprovado + `window-vibrancy`:** `mockup/index.html`, `DESIGN.md`, `PRODUCT.md` e `.impeccable/design.json` oficiais incorporados; layout, tokens, carimbo com animação apenas na primeira abertura, marcas por forma (quadrado, anel, losango vazado) e Mica/Acrylic com fallback `--chrome-solid`. Comparado em 1440×900 contra o mockup — únicas diferenças são as previstas na v0 (botão `Sincronizar`, ações v1 desativadas com dica `"Disponível na v1"`, aba `Agente · Ctrl+J` desativada com `"Em breve"`, tamanho dos anexos no chip e ausência do rótulo `"Mockup · dados de exemplo"`).
5. **Remoções/movimentações no servidor:** reconciliação por `UID SEARCH ALL` marcando `removed_at_server` sem apagar a linha nem reusar protocolo; remapeamento por `dedup_key` em mudança de `UIDVALIDITY`.
6. **Remoção de "Sem TLS":** opção removida de `index.html` e recusada no backend em release (salvo `PAUTA_ALLOW_INSECURE_IMAP=1` para testes).
7. **Loopback OAuth resiliente:** laço de aceitação responde `404` a `/favicon.ico`, ignora preconnect vazio e usa `http://127.0.0.1:<porta>`.
8. **Carga preguiçosa > 5 MB:** consulta prévia de `RFC822.SIZE` e `BODYSTRUCTURE`, download parcial inicial e hidratação sob demanda sempre com `BODY.PEEK`.

### O que foi testado em Docker (Linux `pauta-rust-test` + GreenMail)
- `npm run build` (`tsc && vite build`): **OK** (0 erros).
- **26/26 testes unitários Rust:** protocolo sequencial/persistente, extração de prévia sem saudação, preferência `text/plain` vs HTML-only, `ammonia` + bloqueio de imagens remotas, cabeçalhos de resposta, JSON do `refresh_token` sem `access_token`, expiração do `TokenCache`, classificação/higienização de anexos, validação de links externos e `on_navigation`, recusa de IMAP sem TLS em release e loopback OAuth com preconnect + `/favicon.ico`.
- **2/2 testes de integração no GreenMail:** sincronização mista das 3 contas com `SEARCH SEEN` vazio (nada alterado no servidor), persistência de protocolo ao reabrir SQLite, modo offline, e exclusão no servidor sumindo da lista sem reusar número de protocolo.

### O que só o workflow do Windows (`windows-latest`) testa
- `secrets::tests::dpapi_roundtrip_handles_4000_char_token` (`#[cfg(windows)]`).
- `attachments::tests::writes_ntfs_zone_identifier_mark_of_the_web` (`#[cfg(windows)]`).
- Compilação desktop completa com `tauri` + `window-vibrancy` (Mica/Acrylic) e empacotamento dos instaladores `.msi` e `.exe`.

### O que continua sem teste com conta real
- Login ao vivo no Hotmail pessoal (requer seu `microsoft_client_id` no Entra ID) e no Gmail (requer senha de app de conta de teste), respeitando a regra de nunca tocar nas contas reais do diretor sem autorização.
