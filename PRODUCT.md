# Product

<!-- impeccable:product-schema 1 -->

## Platform

desktop (Windows 11)

App Tauri 2 para Windows 11, versão 0.4.0. O HTML começou como mockup e hoje é a interface do app; em `npm run dev` ele roda no navegador com dados de exemplo.

## Stack

Tauri 2 + Rust (SQLite com dados sensíveis cifrados por DPAPI, captura WASAPI) e interface em HTML/CSS/TypeScript sem framework. Servidor MCP `pauta-mcp` no mesmo crate.

## Users

Primário: diretor de um escritório tributário brasileiro. Usa no notebook, entre e durante reuniões (Teams, Zoom, Meet, WhatsApp Desktop), com a chamada aberta ao lado. Recebe perguntas sobre a reforma tributária (IBS, CBS, IS, transição 2026–2033) que não consegue responder na hora, e demandas espalhadas em várias caixas de e-mail e no WhatsApp.

Futuro (confirmado como intenção): outros escritórios ou clientes, quando o app virar produto. O desenho deve aguentar configuração e primeiro uso por alguém que não participou do projeto.

## Product Purpose

Primordialmente, uma **caixa de entrada consolidada**: todos os e-mails de todas as contas (Microsoft/Outlook, Gmail, IMAP) caem num lugar só, como chegaram. O app não resume e não reescreve os e-mails; só os junta (decisão do usuário, 2026-12-11).

A caixa é só de e-mail; o WhatsApp fica fora do mockup (módulo separado no futuro). O agente vive numa gaveta lateral recolhível, à direita da caixa, e é um anexo dela: ouve as reuniões pelo áudio do PC (sem bot na chamada), detecta perguntas tributárias e responde sob pedido com citação literal da norma. Sucesso: nenhum e-mail se perde entre contas, e quando há dúvida tributária a resposta com fonte está a um clique.

## Positioning

O diferencial não é gravar: é responder certo. Base tributária local (LC 214/2025, regulamentos, notas técnicas, manuais RTC, calculadora oficial da RFB) com citação literal obrigatória e recusa quando não há fonte.

## Operating Context

- Captura: o próprio Pauta grava microfone e som do sistema (WASAPI), em dois canais, e guarda o áudio cifrado no PC (local-first).
- Transcrição: motor local whisper.cpp (padrão quando compilado com ele, sem custo, sem enviar áudio) ou OpenAI Realtime (pago, opcional). Escolha em Preferências › Transcrição.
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
