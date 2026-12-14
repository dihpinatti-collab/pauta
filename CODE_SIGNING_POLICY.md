# Política de assinatura de código / Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

## O que é assinado

Só o que o GitHub Actions compila a partir deste repositório público, em uma tag `v*`:

- `pauta.exe`, antes de entrar nos instaladores;
- os instaladores `Pauta_<versão>_x64_pt-BR.msi` e `Pauta_<versão>_x64-setup.exe`.

Nada compilado em máquina pessoal é enviado para assinatura. O workflow está em `.github/workflows/build-windows.yml` e as configurações de artefato em `.signpath/`.

## Papéis

- Autores e revisores (committers and reviewers): os membros com escrita em [dihpinatti-collab/pauta](https://github.com/dihpinatti-collab/pauta/graphs/contributors).
- Aprovadores (approvers): o dono da organização `dihpinatti-collab`. Cada pedido de assinatura de release é aprovado à mão na SignPath.

Todos usam autenticação em dois fatores no GitHub e na SignPath.

## Privacidade / Privacy policy

Este programa não envia informação a outros sistemas em rede, exceto nos casos abaixo, todos pedidos pelo usuário:

- os servidores de e-mail das contas que o usuário cadastra (Outlook/Hotmail pela Microsoft, Gmail e IMAP), para ler e enviar as mensagens dele;
- a API da OpenAI, só quando o usuário inicia uma gravação de reunião ou pede uma resposta, com a chave dele, para transcrever e responder. O aviso de transcrição é mostrado e confirmado antes de cada gravação.

Os dados ficam no computador do usuário (`%APPDATA%\Pauta`), com as partes sensíveis cifradas pelo DPAPI do Windows.

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it: the e-mail servers of the accounts the user adds, and the OpenAI API when the user starts a meeting recording or asks for an answer.

## Como ligar a assinatura (administrador do repositório)

Os segredos são cadastrados pelo administrador do repositório, não por pull request. Sem eles o build de tag `v*` segue, mas publica instaladores sem assinatura e o release leva um aviso nas notas (e um `::warning::` no log do job).

### 1. Obter os valores na SignPath

1. Entre em [app.signpath.io](https://app.signpath.io/) com a conta da organização aprovada pela SignPath Foundation.
2. Confirme que existem o projeto `pauta`, a política de assinatura `release-signing` e as configurações de artefato `app` e `installers` (conteúdo em `.signpath/app.xml` e `.signpath/installers.xml`), com este repositório como origem confiável.
3. `SIGNPATH_ORGANIZATION_ID`: o ID da organização, exibido na página da organização (Organization) na SignPath.
4. `SIGNPATH_API_TOKEN`: em Utilizadores/Users, crie um usuário de CI (ou use o seu) com permissão de submeter pedidos na política `release-signing`, e gere o token de API. O token aparece uma só vez: copie na hora.

### 2. Cadastrar no GitHub

Pela interface: repositório → Settings → Secrets and variables → Actions → New repository secret. Crie um segredo para cada nome, com o valor obtido acima.

Pela linha de comando (pede o valor sem gravá-lo no histórico):

```
gh secret set SIGNPATH_API_TOKEN --repo dihpinatti-collab/pauta
gh secret set SIGNPATH_ORGANIZATION_ID --repo dihpinatti-collab/pauta
```

### 3. Segredos e variáveis que o workflow lê

`.github/workflows/build-windows.yml` usa apenas:

- `secrets.SIGNPATH_API_TOKEN` (também decide se a assinatura roda: `SIGN` fica `true` só em tag `v*` com este segredo preenchido);
- `secrets.SIGNPATH_ORGANIZATION_ID`;
- `github.token` (token automático do GitHub, para criar o release; não se cadastra).

Nenhum `vars.*` é usado. Os identificadores `project-slug: pauta`, `signing-policy-slug: release-signing` e `artifact-configuration-slug: app` / `installers` estão fixos no workflow e precisam bater com os da SignPath.

### 4. Disparar

Crie e envie uma nova tag `v*` (por exemplo `git tag v0.3.3 && git push origin v0.3.3`). Uma tag já publicada sem assinatura não é reassinada: apague o release e a tag, ou use uma versão nova. O build para em cada assinatura (executável e instaladores) até o aprovador liberar o pedido na SignPath.

### 5. Conferir

Baixe o instalador do release e, no PowerShell:

```
Get-AuthenticodeSignature .\Pauta_<versão>_x64-setup.exe | Format-List Status, SignerCertificate
```

`Status` deve ser `Valid`. Repita para o `.msi` e para o `pauta.exe` instalado. Por fim, instale numa máquina com o Smart App Control ligado: a instalação deve seguir sem bloqueio.
