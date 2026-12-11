# PRODUCT.md — Princípios do Pauta

## Missão
Reunir numa única caixa de entrada desktop (Windows 11) os e-mails de três contas de um diretor de escritório tributário (Hotmail/Outlook pessoal, Gmail e IMAP próprio), preservando a fidelidade documental de cada mensagem em formato de livro de protocolo.

## Princípios Inegociáveis
1. **Fidelidade absoluta:** o app exibe os e-mails exatamente como chegaram. Nunca resume, nunca reescreve, nunca classifica com IA.
2. **Nada sai sem clique explícito em Enviar:** não existe envio automático, agendado, por atalho ou por agente. (Aplicável a partir da v1.)
3. **v0 estritamente somente leitura no servidor:** na v0, toda leitura usa `EXAMINE` e `BODY.PEEK[]`. Nenhuma mensagem é marcada como lida, movida ou apagada no servidor.
4. **Protocolo local imutável:** cada mensagem recebe um número sequencial único na primeira vez em que entra no cache local, nunca reutilizado.
5. **Privacidade e soberania local:** zero servidor próprio, zero conta de usuário, zero telemetria, zero API paga. Segredos residem exclusivamente no Gerenciador de Credenciais do Windows (`keyring`).
6. **Resiliência offline e isolamento de falhas:** sem internet o cache continua navegável; falha numa conta mostra status próprio sem interromper as demais.
7. **Fora do escopo atual:**
   - Agente de reforma tributária (fica apenas a aba `Agente · Ctrl+J` visível e desativada com `Em breve`).
   - WhatsApp.
   - Infraestrutura SaaS (cobrança, multi-tenant, nuvem).
