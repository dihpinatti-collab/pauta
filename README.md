# Pauta — Caixa de Entrada Consolidada (Windows 11)

O **Pauta** reúne em um único livro de protocolo desktop os e-mails de três contas (Hotmail/Outlook pessoal, Gmail e IMAP corporativo/próprio), mostrando cada mensagem exatamente como chegou — sem IA, sem resumo automático, sem telemetria e sem servidor próprio.

- **Versão atual:** `v0` (somente leitura — nenhuma alteração no servidor).
- **Próxima fase:** `v1` (responder, encaminhar, novo e-mail, arquivar e excluir com confirmação).

---

## 1. Instalação e Execução

### Pré-requisitos de build no Windows 11
- **Node.js** 20+
- **Rust** (`rustup`, target `x86_64-pc-windows-msvc`)
- **Microsoft Visual Studio 2022 Build Tools** com a carga de trabalho **"Desenvolvimento para desktop com C++"** (fornece `cl.exe`, `link.exe` e SDK do Windows necessários para compilar `tauri`, `rusqlite` e empacotar o instalador)
- **WebView2 Runtime** (já nativo no Windows 11)

### Comandos
```powershell
npm install
npm run build              # compila frontend HTML/CSS/TS
npm run tauri dev          # abre o app em modo desenvolvimento
npm run tauri build        # gera instaladores .msi e .exe em src-tauri\target\release\bundle\
```

---

## 2. Como registrar o app no Microsoft Entra (para Hotmail / Outlook pessoal)

> Desde **16/09/2024**, a Microsoft não aceita senha nem senha de app em IMAP/SMTP de contas pessoais. O Pauta usa **OAuth2 com PKCE** (cliente público, sem segredo).

1. Acesse [https://portal.azure.com](https://portal.azure.com) com uma conta Microsoft gratuita (não precisa de cartão de crédito para o Entra ID).
2. No menu superior ou barra de busca, abra **Microsoft Entra ID** → **Registros de aplicativo** (**App registrations**) → **Novo registro** (**New registration**).
3. Preencha:
   - **Nome:** `Pauta Desktop` (ou qualquer nome de sua preferência).
   - **Tipos de conta com suporte:** marque **Somente contas pessoais da Microsoft** (*Personal Microsoft accounts only*).
   - **URI de Redirecionamento (opcional):** selecione **Aplicativos móveis e da área de trabalho** (*Public client/native (mobile & desktop)*) e informe `http://127.0.0.1` (ou `http://localhost`; o Pauta escuta em `http://127.0.0.1:<porta>` para evitar divergência IPv4/IPv6).
4. Clique em **Registrar**.
5. Na página **Visão geral** do aplicativo criado, copie o **ID do aplicativo (cliente)** (*Application (client) ID*).
6. Em **Permissões de API** (*API permissions*) → **Adicionar uma permissão** → **Microsoft Graph** (ou Exchange/Outlook) → **Permissões delegadas**, confirme que a conta pode conceder:
   - `offline_access`
   - `https://outlook.office.com/IMAP.AccessAsUser.All`
   - `https://outlook.office.com/SMTP.Send`
   *(As permissões delegadas de escopo Outlook são solicitadas diretamente no consentimento da tela de login.)*
7. Crie o arquivo `%APPDATA%\Pauta\pauta.config.json` (copie `pauta.config.example.json`) com o conteúdo:
   ```json
   {
     "microsoft_client_id": "SEU-APPLICATION-CLIENT-ID-AQUI"
   }
   ```
8. Abra o Pauta → **Adicionar conta…** → **Hotmail / Outlook** → informe seu e-mail e clique em **Entrar com Microsoft**. O navegador abrirá para o login oficial e retornará automaticamente ao Pauta via `http://localhost:<porta>`.

---

## 3. Como gerar a Senha de App do Gmail

> Nesta versão o Pauta **não** usa OAuth do Google porque aplicativos não verificados têm tokens que vencem a cada 7 dias.

1. Acesse [https://myaccount.google.com/security](https://myaccount.google.com/security) logado na sua conta Gmail.
2. Confirme que a **Verificação em duas etapas** (*2-Step Verification*) está **ativada** (obrigatório para senhas de app).
3. No campo de busca da Conta Google (topo), digite **Senhas de app** (*App passwords*) e abra a tela.
4. Digite o nome `Pauta Windows` e clique em **Criar**.
5. O Google exibirá uma senha de **16 letras**. Copie-a.
6. No Pauta → **Adicionar conta…** → **Gmail**, informe seu e-mail e cole essa senha de 16 caracteres.
   - O Pauta conecta em `imap.gmail.com:993` (TLS) somente leitura e grava a senha exclusivamente no **Gerenciador de Credenciais do Windows**.

---

## 4. Onde ficam os dados e segredos

| Dado | Localização | Observação |
|---|---|---|
| Banco SQLite (cache + livro de protocolo) | `%APPDATA%\Pauta\pauta.db` | Números de protocolo sequenciais nunca reutilizados |
| Configuração do Client ID Microsoft | `%APPDATA%\Pauta\pauta.config.json` | Contém apenas o Client ID público (sem segredos) |
| Senhas e tokens OAuth2 | **Gerenciador de Credenciais do Windows** (serviço `PautaDesktopMail`) | Via crate `keyring` (`windows-native`). Nada em texto puro, nada em log |
| Anexos abertos | `%TEMP%\Pauta\anexos\<message_id>\` | Salvos sob demanda ao clicar e abertos com o programa padrão |

---

## 5. Arquitetura, Crates e Decisões Técnicas

- **Stack:** Tauri 2 (Rust) + HTML, CSS e TypeScript puros (Vite apenas para empacotamento; zero framework de UI).
- **Crates principais:**
  - `async-imap` (`0.10`, `runtime-tokio`) + `tokio-native-tls` (usa Windows SChannel nativo, sem depender de OpenSSL)
  - `mail-parser` (`0.9`) — parsing MIME completo (`text/plain` preferido sobre HTML)
  - `ammonia` (`4.0`) — sanitização de HTML com filtro de atributos que bloqueia imagens remotas (`http://`, `https://`, `//`) por padrão
  - `oauth2` (`4.4`) + listener TCP loopback (`127.0.0.1:0`) — PKCE para cliente público Microsoft
  - `keyring` (`3.6`, `windows-native`) — Gerenciador de Credenciais do Windows
  - `rusqlite` (`0.32`, `bundled`) — SQLite embutido em `%APPDATA%\Pauta\pauta.db`
  - `lettre` — reservada para a v1 (envio SMTP); na v0 nenhum código de envio é incluído para reforçar a garantia de somente leitura.
- **Decisões registradas:**
  - **Limite inicial de sincronização:** na primeira carga de cada pasta, o Pauta baixa as **150 mensagens mais recentes** e depois acompanha incrementalmente (`UID last_uid+1:*`), evitando travamentos em caixas com dezenas de milhares de mensagens.
  - **Garantia estrita de somente leitura na v0:** toda caixa é aberta exclusivamente com `EXAMINE` (nunca `SELECT`) e baixada com `BODY.PEEK[]` (nunca `BODY[]` ou `RFC822`). O estado "Lido" e o carimbo `LIDO hh:mm` vivem apenas no SQLite local.
  - **Arquivos visuais base:** como `mockup/index.html`, `DESIGN.md` e `PRODUCT.md` não estavam presentes no computador no momento da execução, foram consolidados no repositório seguindo exatamente os tokens (`#5B7C99`, `#46647F`, vidro só na moldura, marcas por forma quadrado/anel/losango) e regras do briefing.

---

## 6. Testes Automatizados

### Testes unitários (protocolo, prévia, sanitização HTML, cabeçalhos de resposta)
```powershell
cd src-tauri
cargo test --lib
```

### Teste de integração IMAP contra GreenMail local (Docker)
Sobe um servidor IMAP/SMTP local, injeta e-mails em 3 contas (Hotmail, Gmail, IMAP), sincroniza via `EXAMINE` + `BODY.PEEK[]`, comprova que **nenhuma mensagem ficou `\Seen` no servidor**, valida persistência dos números de protocolo ao reabrir o banco e testa comportamento offline:
```powershell
docker compose -f docker/docker-compose.test.yml up -d
cd src-tauri
cargo test --test imap_greenmail -- --ignored --nocapture
docker compose -f docker/docker-compose.test.yml down
```

---

## 7. Status Honesto da Entrega v0 (o que ficou pronto e o que falta)

### Pronto e validado
- Código completo v0 (backend Rust + frontend HTML/CSS/TS puro sem framework de UI).
- Frontend compilado sem erros (`npm run build` — `tsc && vite build`).
- **16/16 testes unitários aprovados** (atribuição/persistência de protocolo, extração de prévia sem saudação, preferência `text/plain`, sanitização HTML com `ammonia` + bloqueio de imagens remotas, montagem de cabeçalhos de resposta).
- **1/1 teste de integração IMAP aprovado contra GreenMail em Docker** (3 contas misturadas ordenadas por hora, comprovação via `SEARCH SEEN` de zero alteração no servidor, persistência de protocolo ao reabrir SQLite, tratamento offline sem travar).

### O que NÃO ficou pronto nesta máquina (e como resolver)
1. **Instalador `.msi`/`.exe` não gerado localmente:** o **Controle de Aplicativos Inteligente do Windows 11** (*Smart App Control*) nesta máquina bloqueou a execução dos `build_script_build.exe` não assinados gerados pelo Cargo (`os error 4551`).
   - *Como gerar:* rodar `npm run tauri build` em um Windows sem bloqueio de binários locais de build, **ou** disparar o workflow gratuito `.github/workflows/build-windows.yml` no GitHub Actions (`windows-latest`), que gera e publica `.msi` e `.exe`.
2. **Arquivos externos `mockup/index.html`, `DESIGN.md` e `PRODUCT.md`:** não existiam neste computador; foram recriados no repositório seguindo exatamente os tokens (`#5B7C99`, `#46647F`, vidro só na moldura, marcas por forma quadrado/anel/losango) e regras do briefing. Se os originais existirem em outra máquina, basta substituí-los e ajustar eventuais detalhes de CSS.
3. **Teste real com contas Hotmail (Entra ID) e Gmail (senha de app):** código OAuth2 PKCE loopback e Gmail TLS está implementado e compilado, mas o teste ao vivo depende do seu `microsoft_client_id` em `%APPDATA%\Pauta\pauta.config.json` e das suas contas de teste (conforme regra do briefing de não usar credenciais reais sem pedido).
4. **v1 (envio, resposta, encaminhar, arquivar, excluir, marcar lido no servidor):** intencionalmente fora da v0; aguardando validação da v0 para iniciar.

