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
