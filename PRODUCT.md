# Product

<!-- impeccable:product-schema 1 -->

## Platform

desktop (Windows 11)

App Tauri 2 para Windows 11, versão 0.5.0. O HTML começou como mockup e hoje é a interface do app; em `npm run dev` ele roda no navegador com dados de exemplo.

## Stack

Tauri 2 + Rust (SQLite com dados sensíveis cifrados por DPAPI, captura WASAPI) e interface em HTML/CSS/TypeScript sem framework. Servidor MCP `pauta-mcp` no mesmo crate.

## Users

Primário: diretor de um escritório tributário brasileiro. Usa no notebook, entre e durante reuniões (Teams, Zoom, Meet, WhatsApp Desktop), com a chamada aberta ao lado. Recebe perguntas sobre a reforma tributária (IBS, CBS, IS, transição 2026–2033) que não consegue responder na hora, e demandas espalhadas em várias caixas de e-mail e no WhatsApp.

Futuro (confirmado como intenção): outros escritórios ou clientes, quando o app virar produto. O desenho deve aguentar configuração e primeiro uso por alguém que não participou do projeto.

## Product Purpose

Primordialmente, o lugar das **reuniões com clientes** (decisão do usuário, 2026-12-14, que substitui a de 2026-12-11): o app abre em Reuniões, e cada reunião é uma página, a mesma antes, durante e depois da gravação (decisão do usuário, 2026-12-16, que substitui a tela de três etapas). A **caixa de entrada consolidada** continua como seção secundária: todos os e-mails de todas as contas (Microsoft/Outlook, Gmail, IMAP) caem num lugar só, como chegaram. O app não resume e não reescreve os e-mails; só os junta (decisão do usuário, 2026-12-11).

A caixa é só de e-mail; o WhatsApp fica fora (módulo separado no futuro). Durante a reunião, o app ouve pelo áudio do PC (sem bot na chamada), transcreve, detecta perguntas tributárias e mostra a resposta com citação literal da norma. O diretor anota na página, e cada anotação guarda a hora da gravação. Fora da janela principal, a **janelinha** fica no canto da tela, sobre a chamada e fora da captura de tela: relógio, som, pausar, encerrar, a última pergunta com a resposta, a última fala e um campo para anotar. Um ponto vermelho no botão do Pauta na barra de tarefas mostra que está gravando. Sucesso: começar a gravar em dois cliques, perceber na hora quando o microfone não está captando, nunca perder o andamento de uma transcrição, e a resposta com fonte a um clique.

## Positioning

O diferencial não é gravar: é responder certo. Base tributária local (LC 214/2025, regulamentos, notas técnicas, manuais RTC, calculadora oficial da RFB) com citação literal obrigatória e recusa quando não há fonte.

## Operating Context

- Captura: o próprio Pauta grava microfone e som do sistema (WASAPI), em dois canais, e guarda o áudio cifrado no PC (local-first).
- Transcrição: ao vivo neste PC pelo Parakeet, sem custo e sem enviar áudio; sem o modelo baixado, pela OpenAI Realtime (paga, com teto mensal). Sem nenhum dos dois, a reunião só grava e é transcrita depois. Toda reunião segue o mesmo fluxo: não há reunião "sigilosa" (removida a pedido do usuário, 2026-12-14).
- Ata e resumo: Claude Desktop/Claude Code pela assinatura, via o servidor MCP `pauta-mcp`, que lê as reuniões e só grava rascunho de ata (aprovar continua no Pauta).
- Respostas com fonte durante a reunião: OpenAI (exceção paga aprovada, com teto mensal).
- E-mail: Thunderbird com Microsoft/Outlook, Gmail e um provedor IMAP; Claude lê via conector Gmail e MCP IMAP.
- WhatsApp: extensão whatsapp-claude (não oficial), somente leitura; envio sempre manual.
- Cálculo: calculadora-rtc-regime-regular da RFB rodando no PC.

## Capabilities and Constraints

- Só software gratuito e de código aberto, mais IAs já assinadas (Claude, Microsoft 365 Family, Gemini). A OpenAI é a única API paga por uso: exceção aprovada pelo diretor, opcional, com teto mensal; o caminho padrão (transcrição local + Ata pelo MCP) não tem custo por uso.
- Sem painel que responda sozinho: a detecção é automática, a resposta é sob pedido.
- Curadoria só automática (decisão do usuário): toda resposta mostra trecho literal da norma, leva selo "não revisado" e é recusada sem fonte.
- Toda gravação exige aviso aos participantes (LGPD) e botão de pausa.
- Cota do Claude Desktop pode acabar em dia cheio; o app precisa mostrar isso.
- Nome do produto: indefinido. Mockup usa nome provisório "Pauta".

## Brand Commitments

Nome provisório "Pauta" e ícone próprio (microfone com @). Direção visual dada pelo usuário em 2026-12-16: experiência alinhada com a do Notion, calma e centrada na página. Substitui a direção anterior (Mac OS clássico e Windows antigo).

## Evidence on Hand

Nenhum dado real. Todo conteúdo do mockup é exemplo e deve parecer exemplo plausível (não inventar clientes reais, números oficiais ou artigos com redação falsa apresentada como literal).

## Product Principles

1. Fonte antes de fluência: sem citação, sem resposta.
2. Nada sai sem o diretor: envio, resposta e gravação passam por clique dele.
3. Local primeiro: dados de reunião e de clientes ficam no PC.
4. Um lugar para tudo que está pendente, venha de onde vier.
5. Calmo sob pressão: usado no meio de uma reunião, o app não pode distrair.

## Accessibility & Inclusion

Interface em português do Brasil. Leitura rápida em tela de notebook; contraste AA no mínimo.
