# Roteiro de homologação do Pauta em Windows 11 real

Adaptado do `VALIDACAO-WINDOWS.md` do Diego Copilot. Serve para a versão do Pauta com gravação de reuniões (botão **Nova gravação**, opções **Na sala** e **Chamada neste PC**).

## Por que não usar o Windows Sandbox

Use uma máquina Windows 11 física (ou uma VM com placa de som real), com fone e microfone. O **Windows Sandbox não serve**: o áudio dele passa pela Área de Trabalho Remota e não recebe o som de uma chamada feita no computador principal. A captura "Chamada neste PC" (loopback do Windows) ficaria muda e o teste seria inválido.

## Antes de começar

- Windows 11 com o Smart App Control **ligado** (é o cenário do caso 10), fone, microfone e uma segunda pessoa para as chamadas.
- Instalador do release a homologar (`Pauta_<versão>_x64-setup.exe`) e a versão anotada em cada caso.
- Chave de um projeto OpenAI com limite de gasto configurado no painel da OpenAI. Os testes de motor OpenAI gastam crédito: faça só com autorização do diretor.
- Uma conta OpenAI de teste **sem créditos** (caso 3).
- Reunião de teste autorizada: avise os participantes de que há gravação.
- Anote: versão do Windows, versão do Pauta, dispositivos de áudio, rede e horário.
- O motor é escolhido em **Arquivo › Preferências › Transcrição** (Local ou OpenAI). O instalador oficial já traz o motor local, que é o padrão. Se ele aparecer desabilitado, o build foi feito sem a feature `whisper`: anote a versão e marque os testes do motor local como "Não se aplica".
- Para o motor local, baixe o modelo antes (mesma tela, botão **Baixar…**, 671 MB para o Parakeet, o recomendado).
- A gravação local cifrada é sempre feita. O áudio fica em `%APPDATA%\Pauta\recordings\<id da reunião>`, e o botão **Transcrever depois** aparece na aba **Transcrição** da reunião encerrada.

Preencha as tabelas de resultado ao fim de cada caso (campo **Resultado**: OK ou Falhou).

## Caso 1. Na sala (Meet, Teams e Zoom)

Pré-condição: Pauta instalado; microfone funcionando; reunião presencial ou conversa na mesma sala, com o app de reunião aberto ao lado.

1. Abra o Pauta e vá à seção Reuniões.
2. Clique em **Nova reunião** e, em Onde, escolha **Na sala, presencial**.
3. Leia o aviso ao lado do botão e clique em **Gravar**.
4. Fale e peça a outra pessoa que fale. Repita a frase: "Podemos retificar dezembro para atualizar o PUC de Cofins, PER/DCOMP e EFD-Contribuições?".
5. Confira a conversa no painel da direita e o nível do microfone na barra do pé da página.
6. Abra **Perguntas** e confira que só a fala do outro lado vira pergunta do cliente.
7. Clique em **Encerrar** e confira o bloco **Ata** na página.
8. Repita com o motor Local whisper e com o OpenAI Realtime.

Esperado: a fala sai na transcrição em poucos segundos; sem eco; o aviso é mostrado antes de gravar; ao encerrar, a ata é gerada.

| Aplicativo | Motor | Resultado (OK/Falhou) | Observação | Versão do Pauta |
|---|---|---|---|---|
| Meet | Local whisper | | | |
| Meet | OpenAI Realtime | | | |
| Teams | Local whisper | | | |
| Teams | OpenAI Realtime | | | |
| Zoom | Local whisper | | | |
| Zoom | OpenAI Realtime | | | |

## Caso 2. Chamada neste PC (Meet, Teams e Zoom)

Pré-condição: fone ligado; chamada em andamento no computador, com a outra pessoa falando.

1. Inicie a chamada no app (Meet, Teams ou Zoom).
2. No Pauta, clique em **Nova reunião** e confira em Onde o programa da chamada, **neste PC**.
3. Clique em **Gravar**.
4. Peça à pessoa remota que fale por 30 segundos; fale você também.
5. Confira que a voz remota (saída do PC) e a sua (microfone) aparecem na transcrição, cada uma no seu canal, sem eco.
6. Teste a gravação local: encerre, abra o menu **…** da página, clique em **Transcrever de novo** e confira que as falas são refeitas a partir da gravação.
7. Confira o bloco **Ata** na página.

Esperado: os dois lados transcritos; sem eco; gravação local íntegra, se ativa.

| Aplicativo | Motor | Voz remota OK | Seu microfone OK | Transcrever depois OK | Observação | Versão |
|---|---|---|---|---|---|---|
| Meet | Local whisper | | | | | |
| Meet | OpenAI Realtime | | | | | |
| Teams | Local whisper | | | | | |
| Teams | OpenAI Realtime | | | | | |
| Zoom | Local whisper | | | | | |
| Zoom | OpenAI Realtime | | | | | |

## Caso 3. Conta da OpenAI sem créditos

Pré-condição: chave de uma conta OpenAI sem saldo cadastrada em Reuniões › OpenAI e custos.

1. Em **Preferências › Transcrição**, escolha **OpenAI**. Clique em **Nova gravação** e em **Avisei, gravar**.
2. Fale por 30 segundos.
3. Observe a tela durante e depois.
4. Encerre a gravação.

Esperado: erro claro (sem crédito/cota) e **persistente** na tela, não só um aviso que some; a gravação **continua** (áudio guardado) e pode ser transcrita depois (**Transcrever depois** ou motor local); nenhuma chave aparece na mensagem.

| Resultado (OK/Falhou) | Mensagem exibida | Gravação continuou? | Observação | Versão |
|---|---|---|---|---|
| | | | | |

## Caso 4. Queda de rede por 10 segundos

Pré-condição: gravação em andamento com OpenAI Realtime.

1. Durante a gravação, desligue o Wi-Fi (ou desconecte o cabo) por 10 segundos.
2. Religue a rede.
3. Continue falando por 30 segundos.
4. Encerre e confira a transcrição.

Esperado: aviso de conexão perdida; reconexão automática sem precisar reiniciar; falas depois da queda transcritas; o trecho sem rede não é duplicado. Com o motor local a queda não deve afetar nada.

| Motor | Reconectou sozinho? | Trecho perdido (s) | Resultado (OK/Falhou) | Observação | Versão |
|---|---|---|---|---|---|
| OpenAI Realtime | | | | | |
| Local whisper | | | | | |

## Caso 5. Troca do dispositivo de áudio padrão durante a gravação

Pré-condição: dois dispositivos de saída e dois de entrada (por exemplo fone USB e alto-falante).

1. Inicie uma gravação em **Chamada neste PC**.
2. Em Configurações › Sistema › Som, troque a saída padrão para outro dispositivo.
3. Fale e reproduza áudio por 30 segundos.
4. Troque o microfone padrão e repita.
5. Em Preferências › Transcrição, escolha o microfone do fone, grave, desconecte o fone e reconecte.

Esperado: o Pauta recupera o canal (mesmo que com pequena lacuna) ou avisa com clareza; não trava; a transcrição segue.

| Troca feita | Recuperou? | Lacuna (s) | Resultado (OK/Falhou) | Observação | Versão |
|---|---|---|---|---|---|
| Saída padrão | | | | | |
| Entrada padrão | | | | | |
| Desconexão do fone | | | | | |

## Caso 6. Reunião de mais de 2 horas

Pré-condição: tomada ligada; suspensão desativada; orçamento OpenAI suficiente se usar o motor OpenAI.

1. Inicie uma gravação e deixe por mais de 2 horas, com silêncio e falas periódicas.
2. A cada 30 minutos anote o uso de memória do Pauta no Gerenciador de Tarefas.
3. Ao fim, encerre e confira a transcrição, a aba **Ata** e o tamanho do arquivo de gravação local.

Esperado: sem queda de sessão sem reconectar; memória estável (sem crescimento contínuo); sem trechos perdidos; custo coerente.

| Motor | Duração | Memória inicial / final (MB) | Trechos perdidos | Resultado (OK/Falhou) | Observação | Versão |
|---|---|---|---|---|---|---|
| Local whisper | | | | | | |
| OpenAI Realtime | | | | | | |

## Caso 7. Latência de cada motor (mediana e p90)

Método de medição:

1. Faça 10 falas curtas, inéditas, de uma frase, com 3 segundos de pausa entre elas, em **Na sala** com fone.
2. Para cada fala, grave a tela (ou use cronômetro). Meça do **fim da fala** até a **primeira aparição do texto** na transcrição, em segundos.
3. Registre as 10 medidas por motor. Calcule a **mediana** (média dos 5º e 6º valores ordenados) e o **p90** (o 9º valor ordenado, em 10 medidas).
4. Repita com a mesma frase para os dois motores, na mesma máquina.

Esperado: OpenAI Realtime em poucos segundos; Local whisper dentro do que o diretor aceitar (defina o limite antes). Registre também CPU durante a transcrição local.

| Motor | Medidas (s) | Mediana (s) | p90 (s) | CPU média (%) | Observação | Versão |
|---|---|---|---|---|---|---|
| Local whisper | | | | | | |
| OpenAI Realtime | | | | | | |

## Caso 8. Erros de transcrição nos termos técnicos

Pré-condição: frases ditas em voz natural, três vezes cada termo, com os dois motores.

1. Dite as frases: "PIS e Cofins no regime não cumulativo", "CBS e IBS na reforma tributária", "PUC de Cofins", "EFD-Contribuições do mês", "PER/DCOMP de ressarcimento", "classificar o NCM do produto", "alterar o CST para 50".
2. Em cada motor, confira como cada termo apareceu na transcrição.
3. Preencha: Certo, ou o que saiu no lugar (por exemplo "pis cofins" por "PIS e Cofins").

| Termo | Local whisper (certo / como saiu) | OpenAI Realtime (certo / como saiu) |
|---|---|---|
| PIS | | |
| Cofins | | |
| CBS | | |
| IBS | | |
| PUC | | |
| EFD-Contribuições | | |
| PER/DCOMP | | |
| NCM | | |
| CST | | |

Observação geral e versão do Pauta: ______________

## Caso 9. Custo mostrado pelo Pauta x painel da OpenAI

Pré-condição: projeto OpenAI de teste sem outro uso no dia; registro do custo atual em Reuniões › OpenAI e custos antes de começar.

1. Anote o gasto do mês mostrado pelo Pauta e o do painel de uso da OpenAI (usage) antes.
2. Faça uma gravação de 10 minutos com o motor OpenAI.
3. Aguarde alguns minutos (o painel da OpenAI atrasa) e anote os dois gastos de novo.
4. Compare o aumento do Pauta com o aumento do painel.

Esperado: valores próximos (diferença pequena e explicável pelo arredondamento ou atraso do painel). Diferença grande deve virar chamado.

| Gasto Pauta antes | Gasto Pauta depois | Painel OpenAI antes | Painel OpenAI depois | Diferença (%) | Resultado (OK/Falhou) | Versão |
|---|---|---|---|---|---|---|
| | | | | | | |

## Caso 10. Instalação assinada com Smart App Control ligado

Pré-condição: Windows 11 com Smart App Control ligado (Segurança do Windows › Controle de aplicativos e navegador); release com instalador assinado.

1. Baixe o `Pauta_<versão>_x64-setup.exe` do release.
2. No PowerShell: `Get-AuthenticodeSignature .\Pauta_<versão>_x64-setup.exe | Format-List Status, SignerCertificate`.
3. Execute o instalador.
4. Abra o Pauta instalado e verifique `pauta.exe` do mesmo modo.
5. Se o release saiu sem assinatura (as notas trazem o aviso), registre "Falhou: bloqueado pelo Smart App Control" e consulte CODE_SIGNING_POLICY.md.

Esperado: `Status` igual a `Valid`; a instalação segue sem bloqueio; o Pauta abre.

| Arquivo | Status da assinatura | Instalou? | Resultado (OK/Falhou) | Observação | Versão |
|---|---|---|---|---|---|
| Instalador .exe | | | | | |
| Instalador .msi (se testado) | | | | | |
| pauta.exe instalado | | | | | |

## Caso 11. Pasta de logs sem chaves

Pré-condição: caso 3 e caso 4 já executados (geram mensagens de erro).

1. No Pauta, abra **Ajuda › Abrir pasta de logs**.
2. Abra os arquivos mais recentes no Bloco de Notas.
3. Procure por `sk-`, `Bearer`, `api_key`, `token`, `password` e pelos 4 últimos caracteres da sua chave.
4. Procure também texto de falas (a transcrição não deve ir para o log).

Esperado: nenhuma chave, token, senha nem conteúdo de fala no log; os erros dos casos 3 e 4 aparecem de forma legível.

| Termo procurado | Encontrado? | Resultado (OK/Falhou) | Observação | Versão |
|---|---|---|---|---|
| sk- | | | | |
| Bearer / token | | | | |
| api_key / password | | | | |
| Texto de falas | | | | |

## Caso 12. Checagem, teste de som e gravações sem transcrição

1. Sem motor local baixado e com a conta **sem créditos**, abra **Nova reunião**.
   Esperado: aviso de que a reunião vai ficar sem transcrição, com **Baixar o Parakeet** e **Conferir os créditos de novo**.
2. Clique em **Testar o som**. Fale e toque um vídeo no computador.
   Esperado: os dois medidores se mexem e os dois canais mostram "Com som". Com o microfone mudo, o teste termina em "Sem som". Nada aparece em `recordings`.
3. Grave duas reuniões curtas assim mesmo e encerre.
   Esperado: a lista de reuniões mostra "2 gravações ficaram sem transcrição".
4. Clique em **Baixar o Parakeet e transcrever**.
   Esperado: o progresso do download aparece, as duas reuniões são transcritas em seguida e a faixa some.
5. Abra **Preferências › Transcrição**.
   Esperado: o Parakeet mostra a velocidade medida neste computador (só depois de transcrever pelo menos 20 s de áudio).

| Passo | Resultado | Observações |
|---|---|---|
| 1 | | |
| 2 | | |
| 3 | | |
| 4 | | |
| 5 | | |

## Caso 13. Página, janelinha e barra de tarefas

1. Comece a gravar e olhe o botão do Pauta na barra de tarefas.
   Esperado: ponto vermelho no botão; some ao encerrar.
2. Olhe o canto de baixo, à direita, da tela.
   Esperado: a janelinha abriu sozinha, sobre a chamada, com a altura do conteúdo. Compartilhe a tela: a outra pessoa não vê a janelinha.
3. Escreva uma anotação na página e outra em **Anotar…**, na janelinha.
   Esperado: as duas aparecem na página, com a hora da gravação. Clicar na hora abre a conversa naquele ponto.
4. Deixe o microfone mudo no Windows por 10 segundos e depois religue.
   Esperado: "Sua voz não está sendo gravada." na página e na janelinha; some quando o som volta.
5. Clique em **Encerrar** e, em seguida, em **Continuar gravando**.
   Esperado: a mesma reunião volta a gravar; a hora das novas anotações continua de onde parou.
6. Com o Parakeet baixado, grave 5 minutos de conversa.
   Esperado: as falas aparecem em poucos segundos, sem custo e sem travar a chamada.

| Passo | Resultado | Observações |
|---|---|---|
| 1 | | |
| 2 | | |
| 3 | | |
| 4 | | |
| 5 | | |
| 6 | | |

## Fechamento

Ao fim, exclua as reuniões de teste (e os arquivos de gravação local). Resuma: casos OK, casos Falhou, chamados abertos e quem homologou (nome, data, máquina, versão do Windows e do Pauta).
