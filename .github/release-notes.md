Versão de teste do Pauta para Windows 11: caixa de entrada consolidada e seção Reuniões.

## Novidades da 0.5.0
- Barra de título do Windows, com minimizar, maximizar e fechar no lugar de costume. Fechar continua mandando o Pauta para a bandeja.
- Ícone novo: um microfone cuja cabeça é um arroba.
- Respostas por um endereço próprio compatível com a OpenAI, com chave e modelo separados (Reuniões › OpenAI e custos › Avançado).
- Conta da OpenAI sem créditos: o app mostra o motivo e desliga só a transcrição ao vivo; a gravação continua.

**Ainda sem teste com conta real:** a transcrição ao vivo com créditos na OpenAI e as respostas pelo endereço próprio dentro do app.

## Novidades da 0.4.0
- Reuniões gravadas e cifradas neste computador; se a transcrição cair, a gravação continua e dá para **Transcrever depois**.
- Erros da transcrição aparecem com o motivo, acima dos diálogos, e a reunião não cai junto. Reconexão automática.
- Motor de transcrição escolhido em Preferências › Transcrição (local ou OpenAI), com custo por hora de cada um. O motor local (whisper.cpp) é o padrão: baixe o modelo uma vez em Preferências › Transcrição e a transcrição passa a rodar sem internet e sem custo.
- Opção "Transcrever ao vivo só a outra parte".
- Ata pelo Claude da sua assinatura: servidor MCP `pauta-mcp` (artefato `pauta-mcp` do build; instruções em `docs/MCP.md`).
- Logs sem chaves em Ajuda › Abrir pasta de logs.

## Como instalar
1. Baixe `Pauta_..._x64-setup.exe` abaixo (o `.msi` é a alternativa para instalação gerenciada).
2. Execute. Se este release não tiver assinatura digital (há um aviso no topo destas notas quando é o caso), o Windows mostra "O Windows protegeu o computador": clique em **Mais informações** e depois em **Executar assim mesmo**.
3. Sem assinatura e com o **Smart App Control** ligado, o Windows bloqueia a instalação sem opção de continuar. Não desligue o Smart App Control (ele só volta reinstalando o Windows): use outra máquina ou aguarde o release assinado.

## Primeiro uso
- E-mail: Arquivo › Adicionar conta… (Gmail com senha de app; Hotmail exige o registro no Microsoft Entra descrito no README).
- Reuniões: Arquivo › Preferências › Transcrição… para o motor; Reuniões › OpenAI e custos… para a chave e o teto (só se usar a OpenAI); Reuniões › Base de normas… para importar e conferir as normas.
- Nada é enviado sem o clique em **Enviar**. O uso da OpenAI gasta crédito e respeita o teto mensal.

## Assinatura de código / Code signing
Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/). Enquanto os segredos da SignPath não estiverem cadastrados, os instaladores saem sem assinatura e estas notas trazem um aviso no topo. Regras e privacidade: [CODE_SIGNING_POLICY.md](https://github.com/dihpinatti-collab/pauta/blob/main/CODE_SIGNING_POLICY.md).
