# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

(Mockup em HTML. O produto final previsto é um app desktop Tauri para Windows e macOS; o mockup imita uma janela de app desktop.)

## Stack

Mockup: HTML/CSS/JS estático, clicável, com dados de exemplo (escolha do usuário em 2026-12-11).

## Users

Primário: diretor de um escritório tributário brasileiro. Usa no notebook, entre e durante reuniões (Teams, Zoom, Meet, WhatsApp Desktop), com a chamada aberta ao lado. Recebe perguntas sobre a reforma tributária (IBS, CBS, IS, transição 2026–2033) que não consegue responder na hora, e demandas espalhadas em várias caixas de e-mail e no WhatsApp.

Futuro (confirmado como intenção): outros escritórios ou clientes, quando o app virar produto. O desenho deve aguentar configuração e primeiro uso por alguém que não participou do projeto.

## Product Purpose

Primordialmente, uma **caixa de entrada consolidada**: todos os e-mails de todas as contas (Microsoft/Outlook, Gmail, IMAP) caem num lugar só, como chegaram. O app não resume e não reescreve os e-mails; só os junta (decisão do usuário, 2026-12-11).

A caixa é só de e-mail; o WhatsApp fica fora do mockup (módulo separado no futuro). O agente vive numa gaveta lateral recolhível, à direita da caixa, e é um anexo dela: ouve as reuniões pelo áudio do PC (sem bot na chamada), detecta perguntas tributárias e responde sob pedido com citação literal da norma. Sucesso: nenhum e-mail se perde entre contas, e quando há dúvida tributária a resposta com fonte está a um clique.

## Positioning

O diferencial não é gravar: é responder certo. Base tributária local (LC 214/2025, regulamentos, notas técnicas, manuais RTC, calculadora oficial da RFB) com citação literal obrigatória e recusa quando não há fonte.

## Operating Context

- Captura: Meetily + Whisper local; áudio do microfone e do sistema.
- Respostas: Claude Desktop (assinatura) via MCP; Ollama local detecta perguntas e faz resumos.
- E-mail: Thunderbird com Microsoft/Outlook, Gmail e um provedor IMAP; Claude lê via conector Gmail e MCP IMAP.
- WhatsApp: extensão whatsapp-claude (não oficial), somente leitura; envio sempre manual.
- Cálculo: calculadora-rtc-regime-regular da RFB rodando no PC.

## Capabilities and Constraints

- Só software gratuito e de código aberto, mais IAs já assinadas (Claude, Microsoft 365 Family, Gemini). Sem API paga por uso.
- Sem painel que responda sozinho: a detecção é automática, a resposta é sob pedido.
- Curadoria só automática (decisão do usuário): toda resposta mostra trecho literal da norma, leva selo "não revisado" e é recusada sem fonte.
- Toda gravação exige aviso aos participantes (LGPD) e botão de pausa.
- Cota do Claude Desktop pode acabar em dia cheio; o app precisa mostrar isso.
- Nome do produto: indefinido. Mockup usa nome provisório "Pauta".

## Brand Commitments

Nenhum nome, logo ou paleta definidos. Restrição visual dada pelo usuário: estilo Mac OS clássico / Windows antigo, porém minimalista moderno; elegante, sofisticado, sóbrio e estável.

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
