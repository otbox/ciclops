# Documento de Design: Funil de Atendimento pelo WhatsApp

| Campo | Valor |
|-------|-------|
| Feature | whatsapp-support-funnel |
| Fluxo | requirements-first (requisitos, depois design, depois tarefas) |
| Base | requirements.md: Requisitos 1 a 16, premissas P1 a P28, questões Q1 a Q9 |
| Estado | Rascunho para revisão do usuário. Produção bloqueada por Q6 (base legal, responsável e canal do Titular) |
| Idioma | Português. As palavras-chave EARS permanecem em inglês, como no documento de requisitos |

Marcação usada neste documento: **A confirmar** indica decisão assumida para permitir o desenho, que o usuário deve validar. Itens que dependem de Q6 ou Q9 não recebem resposta inventada.

## 1. Visão geral

### 1.1 Objetivo

O Funil transforma as mensagens recebidas no Numero_WhatsApp em Atendimentos. Operadores autenticados veem a Fila no Portal, assumem os Atendimentos e respondem. As respostas seguem ao Cliente pelo WhatsApp. As funções pessoais do wh-bot (tarefas, lembretes, cardápio do RU e sincronização ICS) continuam no mesmo número, sobre a mesma sessão Baileys (Requisito 16.4).

O sistema é um único processo Node.js 20 ou superior, instalado no servidor do usuário. O processo mantém a única sessão Baileys, o banco SQLite, o Portal, as funções pessoais e os agendadores. Um proxy reverso faz o HTTPS na frente.

### 1.2 Decisões principais

| Área | Escolha | Motivo resumido |
|------|---------|-----------------|
| Processo | Um processo Node.js | Uma sessão Baileys só pode ter um dono (Requisito 16.4). |
| Banco | SQLite em modo WAL, driver better-sqlite3 | Volume baixo (P12), um servidor, transações síncronas e simples de validar. |
| PDFs | Arquivos em disco, referenciados pelo banco | Exclusão real do conteúdo na retenção e backup separado (seção 4.3). |
| Portal | Fastify, HTML e JavaScript sem etapa de build | Poucas telas, validação de entrada por esquema, pouca superfície. |
| Tempo real | Server-Sent Events (SSE) | Só o servidor envia alertas. Mais simples que WebSocket (seção 10). |
| Senha | scrypt, do módulo crypto do Node | Sem dependência nativa. Parâmetros de referência da OWASP (seção 9.3). |
| HTTPS | Caddy na frente do processo | Certificado automático. Ver seção 16. |
| Reuso do wh-bot | Cópia dos módulos reutilizados, no commit de referência | Uma só árvore de dependências. O wh-bot não é alterado (seção 3). |
| Envio | Sem limite diário de Mensagens de saída. Intervalo de 3 segundos entre envios mantido (P7, P8) | Decisão do usuário. O volume é controlado pela operação humana dos Operadores. A pausa por bloqueio (13.7) continua valendo. |

### 1.3 Fora deste design

- Recursos fora da versão 1: resposta automática, horário de expediente, anexos enviados pelo Operador, relatórios e integrações (ver "Fora do escopo" nos requisitos).
- Respostas para Q6 (base legal, responsável, canal do Titular) e Q9 (retenção do Registro_Auditoria). O design deixa os pontos marcados e não os decide.

Premissas de Q1 e Q2 usadas neste design:

- **Q1 (A confirmar):** o Portal é um aplicativo separado, dentro do mesmo processo do funil. Não é módulo do LibreChat, que fica fora deste desenho.
- **Q2 (resolvida no requisito):** há um Administrador, que cria, ativa, desativa e redefine logins. Os demais usuários são Operadores. Não há outros papéis na versão 1. Se o Administrador também atende, é a decisão D21.

## 2. Arquitetura

### 2.1 Componentes

```mermaid
flowchart LR
    WA(["WhatsApp"]) <--> CON["Conector Baileys<br/>sessão única"]
    CON --> ROT["Roteador de entrada"]
    ROT --> DOM["Domínio do Atendimento<br/>transições e auditoria"]
    ROT --> PES["Funções pessoais<br/>módulos do wh-bot"]
    DOM --> DB[("SQLite WAL")]
    DOM --> ARQ[("Arquivos de PDF")]
    DOM --> BUS["Barramento de eventos"]
    PES --> GW["Gateway de envio<br/>Fila_Saida e Limitador"]
    GW --> CON
    GW --> DB
    PORT["Portal HTTP e SSE<br/>Fastify"] --> DOM
    PORT --> GW
    BUS --> PORT
    AGD["Agendador<br/>retenção, LGPD, backup"] --> DOM
    AGD --> ARQ
    CAD["Caddy HTTPS"] --> PORT
    OP(["Operador e Administrador<br/>navegador"]) --> CAD
    PES --> GOO(["Google Calendar e Tasks"])
```

Responsabilidades:

- **Conector Baileys**: único dono da sessão WhatsApp. Recebe eventos, envia pedidos de envio e informa o estado da sessão.
- **Roteador de entrada**: aplica a ordem de decisão da seção 6 e entrega cada mensagem ao destino certo.
- **Domínio do Atendimento**: regras de estado, transições, atribuição e auditoria. Toda mudança passa por aqui.
- **Funções pessoais**: tarefas, lembretes, RU e ICS, reutilizados do wh-bot (seção 3).
- **Gateway de envio**: Fila_Saida, Limitador_Envio, tentativas e status de entrega (seção 7).
- **Portal**: rotas HTTP, sessões, páginas e fluxo de SSE.
- **Agendador**: retenção, retentativas de exclusão, Aviso_Privacidade, limpeza e backups.
- **Barramento de eventos**: avisa o Portal depois de cada commit. Fica só em memória, pois o processo é único.

### 2.2 Por que um processo

Escolha: um processo para tudo.

- A sessão Baileys precisa de um dono (Requisito 16.4). Dois processos com a mesma sessão disputariam a conexão.
- Os alertas nascem de eventos do WhatsApp e de commits do banco. O barramento em memória entrega o alerta em milissegundos, bem dentro dos 5 segundos dos Requisitos 3.1 e 5.5.
- O SQLite aceita um escritor por vez. Com um processo, a serialização é feita pelo próprio driver, sem trava entre processos.
- Carga de referência (P12): 100 Atendimentos novos por dia. Não há limite diário de mensagens (P8). O intervalo de 3 segundos (P7) limita a taxa de envio. Um processo sobra.

Alternativa rejeitada: Portal em processo separado, compartilhando o banco, com um canal para pedidos de envio e alertas. Isso exigiria comunicação entre processos e um segundo ponto de falha, sem ganho no volume previsto. As fronteiras de módulo deixam essa separação possível no futuro.

Custo aceito: um erro não tratado no Portal pode derrubar também a conexão WhatsApp. Por isso os manipuladores HTTP têm captura de erro própria, e o systemd reinicia o processo (seção 16).

### 2.3 Inicialização e desligamento

Ordem de inicialização:

1. Carregar a configuração reutilizada (`loadConfig` do wh-bot) e o arquivo `funil.json` (seção 12). Um arquivo inválido não derruba o processo. Ele bloqueia os envios e gera alerta (Requisito 13.9).
2. Abrir o banco, aplicar migrações e limpar arquivos órfãos de PDF.
3. Tratar tentativas que ficaram "em envio" antes de uma queda (seção 7.5).
4. Iniciar o Portal, ligado somente em 127.0.0.1.
5. Iniciar o agendador e o Limitador_Envio.
6. Iniciar o Conector. O estado inicial da Sessao_WhatsApp é reconectando.

Guarda de produção: se `FUNIL_AMBIENTE=producao` e o texto do Aviso_Privacidade ainda contém o marcador `[A DEFINIR`, o processo não inicia. Essa guarda aplica o bloqueio de Q6 no código, não só em documento.

Desligamento (SIGTERM): o Portal deixa de aceitar pedidos de escrita (HTTP 503), o processo aguarda até 30 segundos a tentativa de envio em andamento, encerra as conexões SSE e fecha o banco. O systemd recebe `TimeoutStopSec=40`.

### 2.4 Sessão WhatsApp

A Sessao_WhatsApp tem os três estados dos Requisitos 12.1 a 12.8. O bloqueio suspeito (Requisito 13.7) é um indicador separado, que pausa os envios sem criar um quarto estado.

```mermaid
stateDiagram-v2
    [*] --> reconectando: início do processo
    reconectando --> conectada: conexão aberta
    conectada --> reconectando: queda recuperável
    reconectando --> desconectada: 401 pareamento necessário
    conectada --> desconectada: 401 pareamento necessário
    conectada --> desconectada: 403 bloqueio suspeito
    reconectando --> desconectada: 403 bloqueio suspeito
    conectada --> desconectada: 440 sessão substituída
```

Códigos de desconexão, conferidos no Baileys 6.7.24 instalado (`DisconnectReason`):

| Código | Nome no Baileys | Tratamento |
|--------|-----------------|------------|
| 408 | connectionLost, timedOut | Recuperável. Reconectando com atraso crescente. |
| 428 | connectionClosed | Recuperável. |
| 500 | badSession | Desconectada. Sessão inválida. **A confirmar** se exige novo pareamento. |
| 503 | unavailableService | Recuperável. |
| 515 | restartRequired | Recuperável e imediata. Acontece após o pareamento. |
| 401 | loggedOut | Desconectada. Sem reconexão automática. Alerta de pareamento necessário. O QR continua impresso no terminal, como no wh-bot. |
| 403 | forbidden | Desconectada, com indicador de bloqueio suspeito (Requisito 13.7). Sem reconexão automática. **A confirmar** em teste de laboratório (seção 15.5). |
| 411 | multideviceMismatch | Desconectada. Alerta para revisão manual. |
| 440 | connectionReplaced | Desconectada. Outro aparelho assumiu a sessão. Sem reconexão automática, para não disputar a sessão. |

A lista de códigos que indicam restrição fica em `funil.json` (seção 12), com padrão `[403]`. O Baileys não documenta o significado de 403 como bloqueio. Por isso a lista é configurável e o padrão precisa de confirmação.

Backoff de reconexão: começa em 2 segundos e dobra até 60 segundos, como no `connection.js` do wh-bot.

## 3. Reuso do wh-bot

### 3.1 Módulos reutilizados, adaptados e substituídos

Legenda: **Reutilizado** = cópia sem alteração. **Adaptado** = código novo derivado do módulo original. **Substituído** = o funil tem componente próprio. O wh-bot continua intacto em todos os casos. Nenhum arquivo do wh-bot é alterado.

| Módulo do wh-bot | Classificação | Uso no funil | Muda? |
|------------------|---------------|--------------|-------|
| src/config.js | Reutilizado | `loadConfig` fornece ADMIN_NUMBER, caminhos do Google, ICS, Gemini e DATA_DIR. | Não |
| src/logger.js | Reutilizado | Logs. `scrub` continua apenas nos logs (ver 3.2, item 4). | Não |
| src/time.js | Reutilizado | Fuso America/Sao_Paulo, dia civil, formatação. | Não |
| src/whatsapp/identity.js | Reutilizado | `isIgnoredChat`, `isAdminMessage`, `isSelfChat`, `digitsOf`. | Não |
| src/ru/cardapio.js | Reutilizado | Consulta e formatação do cardápio RU. | Não |
| src/ru/comandos.js | Reutilizado | `parseRuCommand` e `responderRu`, para /ru de qualquer remetente. | Não |
| src/ai/intent.js | Reutilizado, uso restrito | Só recebe texto do Administrador. Mensagem de Cliente nunca vai ao Gemini (LGPD, Q6). | Não |
| src/reminders/store.js | Reutilizado | Lembretes em `reminders.json`, de um só escritor. | Não |
| src/reminders/scheduler.js | Reutilizado | Envia lembretes ao Administrador pelo Gateway (classe pessoal, seção 7.3). | Não |
| src/google/auth.js | Reutilizado | Token e cliente OAuth. | Não |
| src/google/tasks.js | Reutilizado | Tarefas no Google Tasks. | Não |
| src/google/calendar.js | Reutilizado | Eventos no Google Calendar. | Não |
| src/ics/fetch.js, parse.js, classify.js | Reutilizado | Download e leitura do ICS. Achado 12 (só primeira ocorrência) mantido. | Não |
| src/ics/sync.js | Reutilizado | Sincronização. `notify` é injetado e passa pelo Gateway. Achado 11 (DTEND literal) mantido. | Não |
| src/whatsapp/connection.js | Adaptado | Conector do funil. Ganha estados, eventos para o Gateway, filtro de `append` e troca de `process.exit` por estado. | Sim, no funil |
| src/whatsapp/outbox.js | Substituído | O Gateway (seção 7) faz o envio, com Fila_Saida e tentativas. A ideia de registrar ids enviados é mantida. | Sim |
| src/bot/router.js | Adaptado | O ramo do Administrador e o cooldown são reaproveitados. O ramo que responde RU a qualquer remetente é removido. | Sim, no funil |
| src/index.js | Substituído | Novo entrypoint (`server.js`) que compõe o funil. O entrypoint do wh-bot não roda junto. | Sim |
| deploy/wh-bot.service | Base do deploy | Modelo da unit do systemd (seção 16). | Não |

### 3.2 Problemas do wh-bot que o funil corrige

1. **O roteador responde a todo remetente.** Em `router.js`, o ramo `if (!admin)` envia `RU_AJUDA` a qualquer mensagem de quem não é o Administrador. Isso fere 1.1, 16.3 e a decisão de não haver resposta automática (P13). No funil, só mensagens `/ru` recebem resposta, do módulo RU (16.2).
2. **Mensagens offline são descartadas.** `connection.js` processa só `type === 'notify'`. O Baileys 6.7.24 emite como `append` as mensagens marcadas como offline (`lib/Socket/messages-recv.js`, linha 699: `node.attrs.offline ? 'append' : 'notify'`). Mensagens que chegam logo após a reconexão, caso R-2 e Requisito 12.7, seriam perdidas. O funil aceita `append` recente (seção 6.4).
3. **Texto cortado em 4.000 caracteres.** `outbox.js` corta textos sem aviso. Isso conflita com 4.1 e 4.12, que aceitam até 4.096. O funil não corta: valida no Portal e recusa o envio acima do limite.
4. **Segredos trocados no texto enviado.** `outbox.js` passa o texto por `scrub`, que troca qualquer valor registrado como segredo (URL do ICS, chave do Gemini, tokens) por `***`. Uma resposta do Operador que contenha um desses textos chegaria ao Cliente com asteriscos. No funil, `scrub` fica só nos logs.
5. **Desconexão encerra o processo.** No `loggedOut`, `connection.js` chama `process.exit`. Com o Portal no mesmo processo, a queda precisa virar estado e alerta (Requisito 12.3), não saída.
6. **Conexão sem estados.** `connection.js` não expõe conectada, desconectada ou reconectando. O funil recebe esses estados por callback.
7. **Duas sessões no mesmo número.** `index.js` cria a própria conexão. Se o wh-bot rodar junto com o funil, haverá duas sessões (viola 16.4). Na implantação, o `wh-bot.service` é desativado (seção 16).
8. **Sem commit de referência.** `git log` no wh-bot responde que a branch `main` não tem commits. Os módulos reutilizados existem só no diretório de trabalho, e as funções FEAT-001 a FEAT-003 (R-4) também não têm commit. A cópia para o funil exige um commit de referência antes (D8).
9. **Caminho do `.env`.** `config.js` lê `.env` da raiz do wh-bot. O funil herda esse caminho. A implantação aponta a unit do systemd para esse arquivo (seção 16).
10. **Envio ao Gemini.** `intent.js` envia o texto ao Gemini. Por isso só recebe mensagens do Administrador. Mensagens de Cliente nunca passam por ele.

### 3.3 Módulos novos do funil

Estrutura proposta em `funil/` (local a confirmar). Os módulos copiados ficam em `vendor/wh-bot/`, no commit de referência.

```
funil/
  vendor/wh-bot/src/            cópia dos módulos reutilizados (3.1), sem alteração
  src/server.js                 entrypoint, composição (substitui wh-bot/src/index.js)
  src/config/funil-config.js    valida funil.json (Requisitos 13.4 e 13.9)
  src/dominio/transicoes.js     tabela TRANSICOES e validação (Requisito 5.4)
  src/dominio/atendimento.js    assumir, transferir, devolver, encerrar, reabrir
  src/dominio/status.js         ordem de Status_Entrega (Requisito 4.11)
  src/dominio/texto.js          validação de 1 a 4.096 caracteres (4.1 e 4.12)
  src/entrada/roteador.js       pipeline de entrada (seção 6)
  src/entrada/midia.js          PDF, documento, mídia por tipo (Requisito 8)
  src/whatsapp/conexao.js       adaptado de connection.js
  src/whatsapp/eventos.js       mapeamento de status e de tipos de mensagem
  src/envio/gateway.js          Fila_Saida, despacho e tentativas (seção 7)
  src/envio/limitador.js        intervalo e pausas (seção 7.3)
  src/pessoal/roteamento.js     adaptado do ramo do Administrador em router.js
  src/pessoal/index.js          liga as funções pessoais ao Gateway
  src/lgpd/aviso.js             Aviso_Privacidade (11.1)
  src/lgpd/retencao.js          retenção de 180 dias (11.3)
  src/lgpd/exclusao.js          eliminação e exportação de pedidos do Titular (11.4)
  src/lgpd/exportacao.js        ZIP legível (11.5)
  src/portal/app.js             Fastify, cabeçalhos e erros
  src/portal/rotas/*.js         rotas por área (seção 9.2)
  src/portal/auth.js            senha, sessão e CSRF (seção 9.3)
  src/portal/sse.js             fluxo de eventos (seção 10)
  src/eventos/barramento.js     EventEmitter com tipos de evento
  src/persistencia/db.js        abertura, PRAGMAs, transações e migrações
  src/persistencia/migracoes/001-inicial.sql
  src/persistencia/repositorios/*.js   acesso às tabelas
  src/arquivos/pdfs.js          armazenamento e remoção de PDFs (seção 4.3)
  src/agenda/jobs.js            agendador: retenção, backups, limpeza
  src/auditoria/registro.js     escrita e leitura do Registro_Auditoria
  test/                         unitários, propriedades, integração
```

## 4. Armazenamento

### 4.1 Escolha do banco: SQLite com WAL

| Critério | SQLite em modo WAL | PostgreSQL |
|----------|--------------------|------------|
| Operação | Um arquivo, sem servidor extra | Serviço a administrar |
| Volume de P12 | Ordem de milhares de linhas por dia, longe dos limites do SQLite | Sobra capacidade |
| Concorrência | Um escritor por vez, leituras concorrentes no WAL. Suficiente para 5 Operadores | Adequada |
| Invariantes | Índice único parcial, CHECK e BEGIN IMMEDIATE | Equivalentes |
| Exclusão de dados (LGPD) | Exige `secure_delete=ON` e VACUUM periódico | Autovacuum |
| Backup | `db.backup()` online, sem parar o processo | `pg_dump` |

Decisão: SQLite. Reavaliar se o volume passar de 10 vezes P12 ou se o Portal for para outra máquina.

Driver: **better-sqlite3**. É síncrono, o que torna cada transação previsível dentro do processo. Compila binário nativo para a versão do Node instalada, por isso a instalação deve ser testada em Node 20 e 22 no servidor (**A confirmar**). O módulo `node:sqlite` do Node 22 foi descartado, pois o wh-bot aceita Node 20 e a API ainda é experimental.

### 4.2 Modelo de dados

Convenções: chaves primárias inteiras, exceto `cliente.id`, que é UUID interno (é o identificador que aparece nos registros de acesso, seção 11.2). Todo instante é inteiro em milissegundos desde a época Unix (UTC), com sufixo `_ms`. A exibição converte para America/Sao_Paulo.

```sql
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
PRAGMA secure_delete = ON;   -- sobrescreve páginas liberadas (14.4 e 14.5)
PRAGMA busy_timeout = 5000;

CREATE TABLE configuracao (
  chave TEXT PRIMARY KEY,
  valor TEXT NOT NULL,
  atualizado_em_ms INTEGER NOT NULL
);

CREATE TABLE sequencia (
  nome TEXT PRIMARY KEY,                -- 'fila' e 'numero_atendimento'
  valor INTEGER NOT NULL
);

CREATE TABLE operador (
  id INTEGER PRIMARY KEY,
  login TEXT NOT NULL UNIQUE COLLATE NOCASE,
  nome TEXT NOT NULL,
  administrador INTEGER NOT NULL DEFAULT 0 CHECK (administrador IN (0,1)),
  ativo INTEGER NOT NULL DEFAULT 1 CHECK (ativo IN (0,1)),
  senha_hash TEXT NOT NULL,             -- scrypt, seção 9.3
  troca_senha_obrigatoria INTEGER NOT NULL DEFAULT 1,
  falhas_login INTEGER NOT NULL DEFAULT 0,
  bloqueado_ate_ms INTEGER,
  criado_em_ms INTEGER NOT NULL,
  desativado_em_ms INTEGER
);

CREATE TABLE sessao (
  id_hash TEXT PRIMARY KEY,             -- SHA-256 do token do cookie
  operador_id INTEGER NOT NULL REFERENCES operador(id),
  csrf_hash TEXT NOT NULL,
  criada_em_ms INTEGER NOT NULL,
  ultima_requisicao_ms INTEGER NOT NULL,
  encerrada_em_ms INTEGER,
  motivo_encerramento TEXT              -- logout, expiracao, desativacao, redefinicao
);
CREATE INDEX ix_sessao_ativa ON sessao(operador_id) WHERE encerrada_em_ms IS NULL;

CREATE TABLE cliente (
  id TEXT PRIMARY KEY,                  -- UUID interno
  jid_contato TEXT NOT NULL UNIQUE,     -- 5511...@s.whatsapp.net, ou @lid se o telefone não veio (C11)
  tipo_contato TEXT NOT NULL CHECK (tipo_contato IN ('telefone','lid')),
  nome_informado TEXT,                  -- nome do perfil no WhatsApp (Dado_Pessoal, D20)
  aviso_estado TEXT NOT NULL DEFAULT 'nao_enviado'
    CHECK (aviso_estado IN ('nao_enviado','em_envio','enviado','falhou')),
  criado_em_ms INTEGER NOT NULL
);

CREATE TABLE atendimento (
  id INTEGER PRIMARY KEY,
  numero_exibicao INTEGER NOT NULL UNIQUE,   -- número mostrado no Portal e nos alertas (3.1)
  cliente_id TEXT NOT NULL REFERENCES cliente(id) ON DELETE CASCADE,
  estado TEXT NOT NULL CHECK (estado IN ('aguardando','em_atendimento','aguardando_cliente','encerrado')),
  operador_id INTEGER REFERENCES operador(id),
  fila_seq INTEGER,                          -- ordem de entrada na Fila (2.2)
  entrou_fila_em_ms INTEGER,
  criado_em_ms INTEGER NOT NULL,
  encerrado_em_ms INTEGER,
  CHECK ((estado IN ('em_atendimento','aguardando_cliente')) = (operador_id IS NOT NULL)),
  CHECK ((estado = 'aguardando') = (fila_seq IS NOT NULL AND entrou_fila_em_ms IS NOT NULL)),
  CHECK ((estado = 'encerrado') = (encerrado_em_ms IS NOT NULL))
);

-- CP-1: no máximo um Atendimento não encerrado por Cliente (Requisito 1.4)
CREATE UNIQUE INDEX ux_atendimento_aberto ON atendimento(cliente_id) WHERE estado <> 'encerrado';
CREATE INDEX ix_atendimento_fila ON atendimento(fila_seq) WHERE estado = 'aguardando';
CREATE INDEX ix_atendimento_operador ON atendimento(operador_id) WHERE operador_id IS NOT NULL;
CREATE INDEX ix_atendimento_encerrado ON atendimento(encerrado_em_ms) WHERE estado = 'encerrado';

CREATE TABLE mensagem (
  id INTEGER PRIMARY KEY,
  atendimento_id INTEGER NOT NULL REFERENCES atendimento(id) ON DELETE CASCADE,
  direcao TEXT NOT NULL CHECK (direcao IN ('entrada','saida')),
  tipo TEXT NOT NULL CHECK (tipo IN ('texto','pdf','midia','documento','outro','aviso')),
  tipo_detalhe TEXT,                         -- imagem, audio, video, figurinha, contato... (sem conteúdo)
  conteudo TEXT,                             -- texto ou link. NULL em mídia
  chat_jid TEXT,                             -- parte da chave de deduplicação (entrada)
  whatsapp_id TEXT,                          -- id no WhatsApp (entrada, e saída após confirmação)
  operador_id INTEGER REFERENCES operador(id),
  criada_em_ms INTEGER NOT NULL,
  status_entrega TEXT CHECK (status_entrega IN ('pendente','enviada','entregue','lida','falhou')),
  motivo_falha TEXT,
  pdf_nome TEXT,                             -- nome original (metadado, Requisito 8.2)
  pdf_bytes INTEGER,
  pdf_estado TEXT CHECK (pdf_estado IN ('pendente_download','disponivel','indisponivel')),
  pdf_caminho TEXT,                          -- caminho relativo ao diretório de PDFs
  pdf_motivo TEXT,
  CHECK ((direcao = 'saida') = (status_entrega IS NOT NULL)),
  UNIQUE (chat_jid, whatsapp_id)             -- CP-12: sem duplicata do mesmo id do WhatsApp (1.5)
);
CREATE INDEX ix_mensagem_atendimento ON mensagem(atendimento_id, criada_em_ms);
CREATE INDEX ix_mensagem_pdf ON mensagem(pdf_estado) WHERE pdf_estado IS NOT NULL;

CREATE TABLE fila_saida (
  mensagem_id INTEGER PRIMARY KEY REFERENCES mensagem(id) ON DELETE CASCADE,
  ordem INTEGER NOT NULL UNIQUE,             -- ordem de registro (CP-16)
  destino_jid TEXT NOT NULL,                 -- copiado do Cliente no registro (CP-4)
  politica TEXT NOT NULL CHECK (politica IN ('padrao','aviso')),
  tentativas INTEGER NOT NULL DEFAULT 0,
  proxima_em_ms INTEGER NOT NULL,            -- não enviar antes deste instante
  em_envio INTEGER NOT NULL DEFAULT 0 CHECK (em_envio IN (0,1)),
  ultimo_motivo TEXT
);
CREATE INDEX ix_fila_saida_destino ON fila_saida(destino_jid, ordem);

CREATE TABLE tentativa_envio (
  id INTEGER PRIMARY KEY,
  mensagem_id INTEGER REFERENCES mensagem(id) ON DELETE CASCADE,
  iniciada_em_ms INTEGER NOT NULL,           -- instante de início (base do Requisito 13.1)
  encerrada_em_ms INTEGER,
  resultado TEXT CHECK (resultado IN
    ('confirmada','recusada','sem_confirmacao','confirmacao_tardia','interrompida')),
  motivo TEXT
);

CREATE TABLE limitador_estado (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  ultimo_inicio_ms INTEGER,                  -- início da última tentativa (13.1)
  envios_liberados INTEGER NOT NULL DEFAULT 1 CHECK (envios_liberados IN (0,1)),
  restricao_motivo TEXT,                     -- código recebido do WhatsApp (13.7)
  restricao_em_ms INTEGER
);

CREATE TABLE envio_diario (
  dia TEXT PRIMARY KEY,                      -- AAAA-MM-DD no fuso America/Sao_Paulo
  tentativas INTEGER NOT NULL DEFAULT 0      -- contador para o relatório diário no Portal (13.5), sem limite (P8); conta retentativas e reenvios (4.7, 4.8)
);

CREATE TABLE solicitacao_titular (
  id INTEGER PRIMARY KEY,
  tipo TEXT NOT NULL CHECK (tipo IN ('eliminacao','acesso')),
  cliente_id TEXT,                           -- zerado quando a eliminação é concluída
  operador_id INTEGER NOT NULL REFERENCES operador(id),
  registrada_em_ms INTEGER NOT NULL,
  prazo_em_ms INTEGER NOT NULL,              -- registrada + 15 dias corridos (14.5, 14.6)
  estado TEXT NOT NULL CHECK (estado IN ('pendente','concluida','exclusao_pendente')),
  tentativas INTEGER NOT NULL DEFAULT 0,
  proxima_em_ms INTEGER,
  concluida_em_ms INTEGER,
  exportacao_caminho TEXT
);

CREATE TABLE arquivo_pendente_exclusao (
  caminho TEXT PRIMARY KEY,                  -- PDF ou ZIP a remover depois do commit
  registrado_em_ms INTEGER NOT NULL
);

CREATE TABLE registro_auditoria (
  id INTEGER PRIMARY KEY,
  ocorrido_em_ms INTEGER NOT NULL,
  origem TEXT NOT NULL CHECK (origem IN ('operador','funil')),
  operador_id INTEGER REFERENCES operador(id),        -- NULL quando a origem é o funil
  acao TEXT NOT NULL CHECK (acao IN (
    'criar_atendimento','assumir','transferir','devolver_fila','encerrar','reabrir',
    'mudanca_estado','registrar_mensagem_saida','acesso_dados','pedido_registrado',
    'exclusao_concluida','exclusao_pendente','exportacao_gerada','envios_liberados',
    'envios_bloqueados','operador_criado','operador_desativado','operador_redefinido')),
  atendimento_id INTEGER,                    -- sem chave estrangeira: o registro sobrevive (Q9)
  mensagem_id INTEGER,
  solicitacao_id INTEGER,
  cliente_ref TEXT,                          -- UUID interno, só em acesso_dados (11.2)
  estado_novo TEXT,
  CHECK ((origem = 'operador') = (operador_id IS NOT NULL))
);
CREATE INDEX ix_auditoria_atendimento ON registro_auditoria(atendimento_id, ocorrido_em_ms);
```

Pontos de atenção do modelo:

- **Invariantes no banco.** O índice `ux_atendimento_aberto` garante um Atendimento não encerrado por Cliente, mesmo se o código falhar (Requisito 1.4). O CHECK de `atendimento` impede um Atendimento em Aguardando com Operador, ou Em atendimento sem Operador.
- **Ordem da Fila.** A ordem vem de `fila_seq`, um contador monotônico em `sequencia`, e não do relógio. Assim, um ajuste de relógio não embaralha a Fila. `entrou_fila_em_ms` é guardado para exibição (Requisito 2.1).
- **Deduplicação.** `UNIQUE (chat_jid, whatsapp_id)` impede duas Mensagens com o mesmo id (Requisito 1.5). A chave combina chat e id, porque o id sozinho não é garantido como globalmente único.
- **Auditoria sem chave estrangeira.** `registro_auditoria` guarda ids de Atendimento e Mensagem sem FK. Assim o registro continua existindo depois da retenção (seção 11.6, Q9).
- **Mensagem de saída do Aviso.** Usa `tipo = 'aviso'` e fica vinculada ao primeiro Atendimento do Cliente. Sai junto com ele na retenção.

### 4.3 Armazenamento de PDFs

Decisão: PDFs em arquivos, fora do banco, em `FUNIL_DATA_DIR/pdfs/AAAA/<mensagem_id>.pdf`. O nome do arquivo usa o id da Mensagem, sem nome de Cliente ou nome original. Diretórios com permissão 0700 e arquivos 0600.

Motivos:

- **Exclusão real.** A retenção e a eliminação removem o arquivo. Com BLOB, a remoção só libera páginas do banco, que continuam no arquivo até o VACUUM. Em um banco com dados pessoais, isso é difícil de comprovar.
- **Backup.** PDFs de 16 MB inchariam o banco e cada cópia diária. Em arquivo, o backup do banco e o backup dos PDFs são separados e podem ter frequências diferentes.
- **Consistência.** Banco e arquivo não compartilham transação. A seção 5.7 define a ordem das operações e a compensação para isso.

Alternativa rejeitada: BLOB no SQLite. Simples de manter a consistência, mas torna a exclusão dependente de VACUUM e aumenta o backup.

Acesso: o Portal entrega o PDF por rota autenticada, com `Content-Disposition: attachment`, `X-Content-Type-Options: nosniff` e registro de acesso (seção 11.2). Não há URL pública.

### 4.4 Horários

- Todo instante é gravado em UTC, como inteiro em milissegundos (`_ms`), conforme Requisitos 2.1 e 11.1.
- A exibição usa `time.js` do wh-bot (`formatDateTimeBR`), em America/Sao_Paulo.
- O dia civil do contador diário de envios (Requisito 13.5) vem de `zonedParts`, com a chave `AAAA-MM-DD` em `envio_diario`. Esse contador não limita envios (P8).
- Os prazos de 24 horas (reabertura) e de 180 dias (retenção) são contagens de milissegundos a partir do instante gravado.

### 4.5 Estado do wh-bot que o funil continua usando

| Dado | Local | Tratamento |
|------|-------|------------|
| Lembretes | `DATA_DIR/reminders.json` | Reutilizado. Um só escritor, o processo do funil. |
| Token Google | `token.json` ou variável `GOOGLE_TOKEN` | Reutilizado. |
| Sessão Baileys | `AUTH_DIR` (credenciais e chaves) | Reutilizado. O mesmo diretório é usado pelo funil. Não manter duas cópias ativas. |
| Tarefas e eventos | Google Tasks e Calendar | Estado remoto. Nada é guardado localmente. |

Migrar os lembretes para o SQLite fica como opção futura, sem prazo. Isso evita mudar código reutilizado nesta fase (D9).

## 5. Concorrência e atomicidade

### 5.1 Modelo de execução

- O processo é único e o better-sqlite3 é síncrono. Cada transação roda por inteiro sem intercalação com outras escritas do mesmo processo.
- Mesmo assim, rotas HTTP e eventos do WhatsApp se intercalam nos pontos `await`. Por isso cada ação lê o estado de novo dentro da transação antes de decidir.
- Toda transação abre com `BEGIN IMMEDIATE`, que pega a trava de escrita logo no início. Assim não há erro SQLITE_BUSY por promoção de leitura para escrita.
- Regra: nenhum `await` dentro de uma transação. Chamadas ao WhatsApp, ao Google e leituras de arquivo ficam fora dela.
- Helper: `db.transaction(fn).immediate()`. Se `fn` lançar erro, a transação faz ROLLBACK inteiro, incluindo a auditoria (Requisito 11.7).

### 5.2 Assumir: atribuição atômica

O pedido de assumir é um UPDATE condicional. Só a primeira escrita casa a condição, e as demais recebem zero linhas alteradas (Requisito 2.4).

```sql
BEGIN IMMEDIATE;
-- leitura do estado e do responsável atuais, para a mensagem de recusa
SELECT estado, operador_id FROM atendimento WHERE id = :id;
-- o Operador precisa estar ativo (Requisito 2.3)
SELECT ativo FROM operador WHERE id = :op;
UPDATE atendimento
   SET estado = 'em_atendimento', operador_id = :op,
       fila_seq = NULL, entrou_fila_em_ms = NULL
 WHERE id = :id AND estado = 'aguardando';     -- CAS: só um pedido casa
-- se changes = 0: ROLLBACK e resposta 409 com o estado e o responsável atuais (2.4, 2.5)
INSERT INTO registro_auditoria
  (ocorrido_em_ms, origem, operador_id, acao, atendimento_id)
  VALUES (:agora, 'operador', :op, 'assumir', :id);   -- mesma transação (11.1, 11.7)
COMMIT;
```

Com dois pedidos concorrentes, um vence. O outro recebe 409 com o nome do responsável, sem nova atribuição e sem segundo registro de auditoria (CP-2).

### 5.3 Demais ações

Todas seguem o mesmo padrão: leitura, UPDATE com condição de estado e de responsável, auditoria na mesma transação.

| Ação | Condição no UPDATE | Efeito adicional na mesma transação |
|------|--------------------|--------------------------------------|
| Transferir | `operador_id = :atual AND estado IN ('em_atendimento','aguardando_cliente')`, destinatário ativo e diferente do atual (6.2) | Auditoria `transferir` |
| Devolver à Fila | `operador_id = :op AND estado IN (...)` | Novo `fila_seq` da `sequencia`, `entrou_fila_em_ms = agora`, `operador_id = NULL`, auditoria `devolver_fila` (6.3) |
| Encerrar, a partir de Aguardando | `estado = 'aguardando'`, qualquer Operador ativo (P6) | `fila_seq = NULL`, `encerrado_em_ms = agora`, auditoria `encerrar` (7.2) |
| Encerrar, a partir de Em atendimento ou Aguardando cliente | `operador_id = :op` e estado correspondente (7.1) | Igual ao anterior. Itens da Fila_Saida pendentes do Atendimento saem (7.7) |
| Reabrir | `estado = 'encerrado' AND encerrado_em_ms >= :agora - 86400000` (7.4, 7.5) | Novo `fila_seq`, `encerrado_em_ms = NULL`, auditoria `reabrir` |

Reabertura com outro Atendimento aberto: o UPDATE falha no índice único parcial `ux_atendimento_aberto`. O código traduz o erro SQLITE_CONSTRAINT_UNIQUE para a mensagem do Requisito 7.6 e não grava nada. A regra fica no banco, não só no código (CP-14).

Encerramento com envio em andamento: a Fila_Saida pendente do Atendimento é removida e as mensagens viram falhou, com motivo "Atendimento encerrado antes do envio" (7.7). A tentativa que já está em andamento segue até o resultado. Se for confirmada, a mensagem fica enviada, porque o fato prevalece sobre o status (C15).

### 5.4 Tabela de transições

A tabela do Requisito 5 vira dados no código. Toda mudança de estado passa por `proximaTransicao`, e o UPDATE repete o estado de origem na condição.

```js
// dominio/transicoes.js: uma linha por transição do Requisito 5, mais a linha de 6.6
export const TRANSICOES = [
  { de: null,                 para: 'aguardando',         papel: 'funil',       gatilho: 'mensagem_cliente_sem_atendimento' },
  { de: 'aguardando',        para: 'em_atendimento',     papel: 'operador',    gatilho: 'assumir' },
  { de: 'em_atendimento',    para: 'aguardando_cliente', papel: 'funil',       gatilho: 'mensagem_saida' },
  { de: 'aguardando_cliente',para: 'em_atendimento',     papel: 'funil',       gatilho: 'mensagem_cliente' },
  { de: 'em_atendimento',    para: 'aguardando',         papel: 'responsavel', gatilho: 'devolver' },
  { de: 'aguardando_cliente',para: 'aguardando',         papel: 'responsavel', gatilho: 'devolver' },
  { de: 'em_atendimento',    para: 'em_atendimento',     papel: 'responsavel', gatilho: 'transferir' },
  { de: 'aguardando_cliente',para: 'aguardando_cliente', papel: 'responsavel', gatilho: 'transferir' },
  { de: 'aguardando',        para: 'encerrado',          papel: 'operador',    gatilho: 'encerrar' },
  { de: 'em_atendimento',    para: 'encerrado',          papel: 'responsavel', gatilho: 'encerrar' },
  { de: 'aguardando_cliente',para: 'encerrado',          papel: 'responsavel', gatilho: 'encerrar' },
  { de: 'encerrado',         para: 'aguardando',         papel: 'operador',    gatilho: 'reabrir' },
  // Adicionada: Requisito 6.6, devolução automática quando o Operador é desativado (C5)
  { de: 'em_atendimento',    para: 'aguardando',         papel: 'funil',       gatilho: 'operador_desativado' },
  { de: 'aguardando_cliente',para: 'aguardando',         papel: 'funil',       gatilho: 'operador_desativado' },
];
```

Eventos que não mudam o estado não aparecem na tabela. São eles: mensagem de Cliente em Aguardando ou Em atendimento (sem mudança), mensagem de saída em Aguardando cliente (fica Aguardando cliente, Requisito 5.2) e mensagem do Cliente em Encerrado (vira Atendimento novo, Requisito 1.3).

Qualquer par (de, para, gatilho) fora dessa lista é recusado com erro, sem alteração (Requisito 5.4). A propriedade CP-3 testa exatamente isso.

### 5.5 Auditoria na mesma transação

- Ação de Operador: a linha de auditoria é inserida na mesma transação da ação (11.1). Se o INSERT falhar, o ROLLBACK desfaz a ação e o Portal mostra erro de auditoria (11.7, CP-10).
- Mudança automática de estado (mensagem do Cliente, mensagem de saída, criação, desativação): registro com `origem = 'funil'` e `operador_id = NULL` (11.3). A criação de Atendimento também gera esse registro, pois o Requisito 11.3 cita mudança de estado e a criação é a primeira.
- Acesso a dados pessoais: registro `acesso_dados` (seção 11.2).

### 5.6 Status_Entrega monotônico

A ordem é pendente, enviada, entregue, lida (Requisito 4.11). Falhou não está na ordem. Ele é estado terminal, com uma saída: o reenvio pedido pelo Operador (4.8). A atualização só avança o status:

```sql
UPDATE mensagem
   SET status_entrega = :novo
 WHERE id = :id
   AND status_entrega <> 'falhou'
   AND CASE status_entrega
         WHEN 'pendente'  THEN 0
         WHEN 'enviada'   THEN 1
         WHEN 'entregue'  THEN 2
         WHEN 'lida'      THEN 3
       END < :rank_novo;
```

Um evento com rank igual ou menor não altera a linha (4.11). Um evento para mensagem falhou também não altera (C3). Esse comportamento é o alvo da propriedade CP-7.

### 5.7 Operações fora do banco

O banco não cobre arquivos nem o WhatsApp. Estas são as regras para não perder ou duplicar dados:

- **PDF recebido.** (1) Gravar a Mensagem com `pdf_estado = 'pendente_download'` e metadados, em commit. Esse passo cabe em 2 segundos (Requisito 15.2). (2) Baixar o arquivo. (3) Gravar em arquivo temporário, fazer fsync e renomear. (4) Atualizar a linha para `disponivel`, com caminho e tamanho, em commit. Se o download falhar, a linha vai para `indisponivel` com o motivo. Na partida, linhas em `pendente_download` com mais de 5 minutos viram `indisponivel`, para cobrir queda no meio.
- **Eliminação e retenção.** (1) Em uma transação, apagar as linhas e gravar o caminho de cada arquivo em `arquivo_pendente_exclusao`. (2) Depois do commit, apagar os arquivos. (3) Remover o registro de `arquivo_pendente_exclusao` apenas quando o arquivo sumir. Se o processo cair entre (1) e (2), a limpeza da partida retoma a remoção.
- **Envio ao WhatsApp.** A tentativa é gravada (início) antes da chamada e o resultado é gravado depois. Nada é gravado dentro do intervalo da chamada. Uma queda no meio deixa a tentativa como interrompida (seção 7.5).
- **Mensagem recebida que não consegue ser gravada.** Vai para um arquivo de spool em `FUNIL_DATA_DIR/spool/`, com fsync, e um laço regrava o arquivo no banco até conseguir. Assim o Requisito 15.3 vale mesmo com falha de disco ou do banco. O spool é apagado só depois da gravação confirmada.

## 6. Pipeline de entrada

### 6.1 Ordem de decisão

Cada evento `messages.upsert` passa pelos passos abaixo, nesta ordem. A ordem segue a lista pedida no escopo, com dois passos extras no começo: o descarte de eco do próprio funil e o descarte de eventos sem conteúdo. Esses dois precisam vir antes, para que as respostas do próprio funil não sejam tratadas como mensagens de entrada.

| Passo | Verificação | Resultado se verdadeiro | Referência |
|-------|-------------|-------------------------|------------|
| 0a | Mensagem enviada pelo próprio número, fora do chat do Administrador (`fromMe`). Inclui os envios do Gateway, que o `outbox` já sabe reconhecer | Descartar | 1.6, 16.1 |
| 0b | Tipo sem conteúdo: protocolo, reação, distribuição de chave | Descartar | 1.1 |
| 0c | Evento `append` que não é recente (seção 6.4) | Descartar, sem tratamento | 12.7 |
| 1 | Já existe Mensagem com (chat_jid, whatsapp_id) | Descartar sem alterar nada | 1.5 |
| 2 | Chat de grupo, transmissão, newsletter ou status (`@g.us`, `@broadcast`, `@newsletter`) | Descartar sem criar nada | 1.6 |
| 3 | Remetente é o Administrador (`isAdminMessage`) | Encaminhar às funções pessoais | 16.1 |
| 4 | Texto começa com `/ru` (`parseRuCommand`) | Responder pelo módulo RU. Não há gravação no funil | 16.2 |
| 5 | Demais mensagens do Cliente | Seção 6.2 | 1.1 a 1.3, 16.3 |

O passo 1 é só uma leitura. Para grupo, transmissão e comando /ru nada foi gravado, então a consulta não encontra nada e não tem efeito. Assim o passo 1 não viola 16.2, que proíbe criar ou alterar registros para /ru.

Mensagens do Cliente sem texto, como imagem ou PDF, também chegam ao passo 5 e seguem a seção 6.3.

### 6.2 Criação e anexação do Atendimento

| Situação do Cliente | Ação | Referência |
|---------------------|------|------------|
| Sem Atendimento não encerrado e sem histórico | Criar Atendimento em Aguardando, incluir na Fila, gravar Mensagem de entrada, gravar auditoria `criar_atendimento` (origem funil). Criar também o Aviso_Privacidade (11.1) | 1.1, 1.7, 14.1 |
| Último Atendimento encerrado, sem aberto | Criar Atendimento novo, como acima. Sem Aviso se o Cliente já tiver mensagens | 1.3, P1 |
| Atendimento em Aguardando ou Em atendimento | Anexar a Mensagem, sem mudança de estado | 1.2 |
| Atendimento em Aguardando cliente | Anexar, e mudar para Em atendimento, com auditoria de origem funil | 5.3 |

Tudo acontece em uma transação (seção 5.1). Dois eventos do mesmo Cliente chegando juntos não criam dois Atendimentos abertos, porque a transação é serial e o índice único impede a segunda linha (CP-1).

### 6.3 Tipos de mensagem

| Tipo recebido (Baileys) | Registro | Conteúdo guardado | Referência |
|-------------------------|----------|-------------------|------------|
| `conversation`, `extendedTextMessage` | `texto` | Texto. Um link é texto comum (8.1) | 8.1, P26 |
| `documentMessage` com mimetype `application/pdf` e tamanho até o limite (P27) | `pdf` | PDF em arquivo, nome e tamanho como metadados | 8.2 |
| `documentMessage` com PDF acima do limite | `documento`, `tipo_detalhe` = pdf_acima_do_limite | Nada. Não baixa o arquivo | 8.4 |
| `documentMessage` que não é PDF | `documento` | Nada | 8.4 |
| `imageMessage`, `audioMessage`, `videoMessage`, `stickerMessage` | `midia` com tipo | Nada. Sem legenda e sem nome de arquivo | 8.5 |
| `contactMessage`, `locationMessage`, enquete | `outro` com tipo | Nada | Lacuna (C4) |
| `reactionMessage`, `protocolMessage`, `senderKeyDistributionMessage` | Descartado no passo 0b | Nada | 1.1 |

Decisões desta tabela:

- **Verificação do PDF.** Antes do download, o tamanho declarado (`fileLength`) e o mimetype são conferidos. Depois do download, o arquivo precisa começar com `%PDF-`. Se o mimetype mentir, o registro vira `documento` e o arquivo é apagado. Essa checagem é desenho próprio, não exigida pelo requisito (**A confirmar**, D16).
- **Falha de download de um PDF aceito.** O registro fica `indisponivel` com motivo. O Portal mostra "arquivo não disponível" junto ao tipo. O requisito não cobre esse caso (**A confirmar**).
- **Mídia com Atendimento.** Imagem, áudio, vídeo e figurinha também abrem Atendimento quando não há um aberto. O Requisito 1 só cita texto, mas 8.2 manda vincular o PDF "conforme o Requisito 1", e 14.1 fala da primeira Mensagem. Por isso o design trata mídia como entrada válida (C4, D14).

### 6.4 Eventos `append`

O Baileys entrega como `append` as mensagens offline, que chegam logo após uma reconexão (Requisito 12.7). Ele também entrega como `append` o histórico, que não deve virar Atendimento novo.

Regra adotada: um evento `append` é processado só se a mensagem tiver timestamp dentro de `janelaEventosOfflineMinutos` (padrão 10, **A confirmar**) e não estiver gravada. Eventos mais antigos são descartados. O dedupe do passo 1 cobre as repetições.

Limite a validar em teste real: o Baileys não expõe, no evento, a flag de offline. A regra por timestamp é uma aproximação (seção 15.5).

### 6.5 Sequência: mensagem de Cliente

```mermaid
sequenceDiagram
    autonumber
    participant C as Cliente
    participant WA as WhatsApp
    participant CN as Conector
    participant RT as Roteador
    participant DB as SQLite
    participant BUS as Barramento
    C->>WA: Mensagem de texto
    WA->>CN: messages.upsert (notify)
    CN->>RT: mensagem recebida
    RT->>RT: passos 0a a 0c (eco, conteúdo, append recente)
    RT->>DB: já existe (chat, id do WhatsApp)?
    DB-->>RT: não
    RT->>RT: grupo, transmissão ou status? não
    RT->>RT: remetente é o Administrador? não
    RT->>RT: comando /ru? não
    RT->>DB: BEGIN IMMEDIATE
    RT->>DB: cria ou anexa Atendimento e grava Mensagem
    RT->>DB: transição de estado, se houver
    RT->>DB: auditoria com origem funil
    RT->>DB: COMMIT
    RT->>BUS: fila, atendimento e mensagem
```

## 7. Pipeline de saída

### 7.1 Registro da resposta do Operador

O Portal recebe o texto e grava a Mensagem de saída em uma única transação. Só então o Gateway a enxerga.

Passos, na ordem:

1. Validar o texto: sem espaços nas bordas, entre 1 e 4.096 caracteres (Requisitos 4.1 e 4.12, CP-22). Se falhar, responder erro e manter o texto na tela.
2. Validar a sessão, o CSRF e o papel do usuário (seção 9.3).
3. `BEGIN IMMEDIATE`. Reler o Atendimento. Exigir `operador_id = :op` e estado em Em atendimento ou Aguardando cliente. Caso contrário, recusar sem gravar nada (4.9, 7.3, CP-15).
4. Inserir a Mensagem com `direcao = 'saida'`, `status_entrega = 'pendente'`, `operador_id`.
5. Inserir em `fila_saida` com `ordem` da sequência `fila`, `destino_jid` copiado de `cliente.jid_contato` e `politica = 'padrao'`.
6. Se o estado era Em atendimento, mudar para Aguardando cliente. Gravar auditoria `mudanca_estado` com origem funil (5.2, 11.3).
7. Gravar auditoria `registrar_mensagem_saida` com o Operador, o Atendimento e a Mensagem (11.2).
8. `COMMIT`. Se qualquer passo falhar, `ROLLBACK`, nada é enfileirado, e o Portal mostra erro de auditoria ou de estado (11.7).
9. Publicar no barramento: nova Mensagem pendente, e mudança de estado se houver (4.2, 5.5).

Como o destino é copiado no passo 5, o envio depois não depende de o Atendimento ainda estar aberto no momento da tentativa (CP-4).

### 7.2 Fila_Saida e ordem de envio

- A ordem é a coluna `ordem`, crescente, atribuída no registro (12.6, CP-16).
- Um item é **elegível** quando: `em_envio = 0`, `proxima_em_ms <= agora`, e não existe item anterior, na fila, com o mesmo `destino_jid`. A última condição mantém a ordem das mensagens de um mesmo Cliente.
- Itens com retentativa agendada não bloqueiam os demais Clientes. Essa é a decisão D12. A alternativa é o bloqueio de cabeça de fila: mais estrito, mas um Aviso de 5 minutos atrasaria todos os outros envios.
- Entre os elegíveis, vence o menor `ordem`. Aviso_Privacidade tem prioridade sobre `padrao` (seção 11.1), para cumprir o prazo de 60 segundos.

### 7.3 Limitador_Envio

O Limitador decide se a próxima tentativa pode começar agora. Ele usa o instante de início da tentativa, como o Requisito 13.1 pede.

Regras, todas verdadeiras para iniciar uma tentativa:

- **R1 intervalo (13.1, P7):** `agora - limitador_estado.ultimo_inicio_ms >= intervaloEnvioSegundos * 1000`.
- **R2 dia civil: retirada (P8).** Não há teto diário de envios. O contador `envio_diario` existe só para o relatório do Portal (13.5). Nenhuma tentativa é recusada nem adiada por causa dele.
- **R3 sessão (12.4):** Sessao_WhatsApp conectada.
- **R4 pausa por bloqueio (13.7, 13.10):** `limitador_estado.envios_liberados = 1`.
- **R5 configuração (13.9):** configuração válida.
- **R6 serial:** no máximo uma tentativa em andamento por vez, em todo o processo.

Escopo (D10, C7): todo envio de texto da sessão passa pelo Limitador, inclusive as respostas do RU, os lembretes e os resumos do ICS, porque todos usam o mesmo número. Só a Fila_Saida é persistida. As mensagens pessoais ficam em memória, e um reinício perde os envios pessoais pendentes. Os lembretes não marcados como enviados são reenviados pelo scheduler (`markSent` só roda após o envio).

Algoritmo do despacho:

```js
// envio/gateway.js (resumo). Um laço, sem concorrência interna.
async function laco() {
  for (;;) {
    if (!podeEnviar()) { await aguardarMudanca(); continue; }           // R3 a R5
    const espera = ultimoInicio() + intervaloMs() - agora();           // R1
    if (espera > 0) { await dormir(espera); continue; }
    const item = proximoElegivel(agora());   // seção 7.2
    if (!item) { await aguardarAte(proximaEntrega()); continue; }
    await iniciarTentativa(item);            // transação curta: contagem, início, em_envio = 1
    const resultado = await enviarComTimeout(item, 30_000);   // P17, fora de transação
    await registrarResultado(item, resultado);                // transação curta
  }
}
```

### 7.4 Tentativas, confirmação e retentativas

| Situação | Ação |
|----------|------|
| Tentativa 1 | Iniciada quando R1 a R6 permitem |
| Recusa do Conector (erro do Baileys) | Registrar `recusada` e o motivo |
| Sem confirmação em 30 segundos (P17) | Registrar `sem_confirmacao`. Conta como tentativa recusada (4.7) |
| Confirmação de servidor recebida | Registrar `confirmada`, gravar `whatsapp_id`, status enviada, remover da fila (4.4) |
| Falha, e ainda há retentativa | `proxima_em_ms = agora + atraso`, `em_envio = 0` |
| Falha na última tentativa | Status falhou, motivo gravado, removido da fila (4.7) |

Política padrão (D11), com total de 4 tentativas, sendo 1 inicial e 3 retentativas (P9):

| Após a falha da tentativa | Espera até a próxima |
|---------------------------|----------------------|
| 1 | 3 segundos (P18, mínimo de 3 segundos antes da primeira repetição) |
| 2 | 15 segundos |
| 3 | 60 segundos |
| 4 | sem nova tentativa: falhou |

Cada retentativa continua sujeita a R1 e R3 a R6. Retentativas e reenvios entram no contador diário do relatório (13.5), sem limite (P8).

Política do Aviso_Privacidade (14.7, P20): 1 inicial e 3 reenvios com intervalo de 5 minutos. Ao falhar, o Portal mostra erro (**A confirmar**, D13).

Reenvio pelo Operador (4.8): só para mensagem em falhou, dentro de Atendimento em Em atendimento ou Aguardando cliente. Volta para pendente, zera a contagem de tentativas e entra no fim da fila (ordem nova).

### 7.5 Confirmação tardia e reinício

**Confirmação tardia.** Se o `sendMessage` resolver depois dos 30 segundos, a resposta ainda é válida:

- Gravar `confirmacao_tardia` na tentativa.
- Se a mensagem ainda estiver pendente, com retentativa agendada, gravar o `whatsapp_id`, marcar enviada e remover a retentativa da fila.
- Se já estiver falhou, manter falhou, gravar o registro e avisar em log. A mensagem pode ter chegado ao Cliente, e o Portal não muda esse status (C2, C3).

**Reinício no meio de uma tentativa.** Na partida, itens com `em_envio = 1` viram tentativa `interrompida`, contam como tentativa falha e seguem a política normal. Pode haver envio duplicado se o WhatsApp tiver aceitado a mensagem antes da queda (C2).

### 7.6 Eventos de status

O Conector recebe `messages.update` com o status de envio. O mapeamento usa os nomes do enum do Baileys (`WebMessageInfo.Status`):

| Status do WhatsApp | Status_Entrega alvo | Observação |
|--------------------|---------------------|------------|
| SERVER_ACK | enviada | Confirmação do servidor (4.4) |
| DELIVERY_ACK | entregue | Entregue ao aparelho do Cliente (4.5) |
| READ | lida | Depende de confirmações de leitura do Cliente (P14, 4.6) |
| PLAYED, ERROR | sem mudança | PLAYED é de áudio. ERROR vai para o log |

A mensagem é localizada por `(destino_jid, key.id)`. Um evento com id desconhecido é ignorado. A atualização usa o SQL monotônico da seção 5.6. Quando o status muda, o Portal recebe o evento em até 5 segundos (4.10).

### 7.7 Pausas e liberação

| Causa | Efeito no envio | Efeito no Portal | Referência |
|-------|-----------------|------------------|------------|
| Sessão desconectada ou reconectando | Nenhum envio. Nenhuma tentativa conta. Status continua pendente | Pendente nas mensagens da fila, sem enviada, entregue, lida ou falhou | 12.4, 12.5 |
| Bloqueio ou restrição (código da lista, 13.7) | `envios_liberados = 0`. Nenhum envio, mesmo após reconexão | Alerta de bloqueio em até 10 segundos | 13.7, 13.10 |
| Liberação pelo Administrador | `envios_liberados = 1` e auditoria `envios_liberados` | Alerta removido | 13.10, C6 |
| Configuração inválida | Nenhum envio. Mensagens continuam pendentes | Alerta com a chave inválida | 13.9 |

A liberação após bloqueio é um controle novo no Portal, para o qual o Requisito 13.10 não define tela (C6). Ela aparece na área de administração (seção 9.2).

### 7.8 Sequência: resposta do Operador

```mermaid
sequenceDiagram
    autonumber
    participant OP as Operador
    participant PT as Portal
    participant DB as SQLite
    participant GW as Gateway
    participant CN as Conector
    participant WA as WhatsApp
    participant BUS as Barramento
    OP->>PT: texto da resposta (POST com CSRF)
    PT->>PT: sessão, papel e tamanho entre 1 e 4.096
    PT->>DB: BEGIN IMMEDIATE
    PT->>DB: Mensagem pendente e item na Fila_Saida
    PT->>DB: estado Aguardando cliente, se estava Em atendimento
    PT->>DB: auditoria registrar_mensagem_saida
    PT->>DB: COMMIT
    PT->>BUS: mensagem pendente
    GW->>DB: escolhe item elegível e registra início da tentativa
    GW->>CN: sendMessage para o destino da Fila_Saida
    CN->>WA: envio
    WA-->>CN: confirmação do servidor
    CN-->>GW: id do WhatsApp
    GW->>DB: enviada, sai da fila, tentativa confirmada
    WA-->>CN: DELIVERY_ACK
    CN->>DB: entregue
    WA-->>CN: READ
    CN->>DB: lida
```

## 8. Saúde da conexão

Estados da Sessao_WhatsApp e transições: ver seção 2.4. Esta seção trata dos alertas.

| Evento | Alerta no Portal | Prazo | Referência |
|--------|------------------|-------|------------|
| Mudança de estado | Estado atual para todos os Operadores | 10 segundos | 12.1 |
| Login de Operador | Estado atual no momento do login | 10 segundos | 12.2 |
| Entrada em desconectada | Alerta de desconexão, mantido até conectada | 10 segundos | 12.3, 15.5 |
| Fora de conectada por 300 segundos | Alerta de falha persistente, mantido até conectada | 10 segundos após o limite | 12.8, P23 |
| Bloqueio suspeito (código da lista) | Alerta de bloqueio, e envios pausados | 10 segundos | 13.7 |

O contador de 300 segundos começa quando o estado sai de conectada, inclusive na partida do processo. Ele para quando a sessão volta a conectada. O contador é reiniciado a cada saída de conectada, sem acumular.

Restrição com reconexão automática suspensa: após 403, o Conector não tenta reconectar sozinho. O Administrador pode pedir uma tentativa manual no Portal (**A confirmar**, D22). Reconectar em loop durante um bloqueio pode agravá-lo.

Mensagens recebidas durante a queda: o funil processa o que o WhatsApp reenviar (12.7). Não há garantia de que o WhatsApp reenvie tudo, o que é o risco R-2. A seção 15.5 lista o teste real necessário.

## 9. Portal: stack, rotas e acesso

### 9.1 Stack

| Camada | Escolha | Alternativas | Motivo |
|--------|---------|--------------|--------|
| Servidor HTTP | Fastify 5 (versão a fixar na instalação) | Express, `node:http` puro, Next.js | Esquema JSON em cada rota valida a entrada, que é a fronteira de confiança. `app.inject` permite testar rotas sem porta. |
| Interface | HTML e módulos JavaScript, sem build | React com Vite, Vue | Poucas telas e um só servidor. Sem etapa de build, menos dependências. |
| Sessão | Tabela `sessao` com cookie opaco | JWT | Revogação imediata na desativação (10.5) exige estado no servidor. |
| Senha | scrypt (módulo `crypto` do Node) | argon2id, bcrypt | Sem dependência nativa. argon2id é a primeira escolha da OWASP e pode substituir o scrypt se o build nativo for aceitável (D6). |
| Tempo real | SSE | WebSocket, polling | Seção 10. |
| Exportação | `archiver` (ZIP em streaming) | `yazl`, geração de PDF | Streaming evita carregar PDFs grandes na memória. |
| Proxy HTTPS | Caddy | nginx com certbot | Seção 16. |

### 9.2 Rotas

Perfis: **Op** = Operador autenticado. **Adm** = Administrador (`administrador = 1`). Todas as rotas `/api` exigem sessão válida (10.1). Rotas de escrita exigem CSRF.

| Método e rota | Perfil | Função | Referência |
|---------------|--------|--------|------------|
| GET /login, POST /login | público | Tela e autenticação | 10.1, 10.2 |
| POST /logout | Op | Encerra a sessão | 10.3 |
| POST /api/senha | Op | Troca de senha, obrigatória no primeiro acesso | D23 |
| GET /api/fila | Op | Fila em ordem de entrada, contagem e Operadores | 2.2, 3.2, 10.7 |
| GET /api/atendimentos/:id | Op | Atendimento, Mensagens e status. Registra acesso | 4.2, 11.2 |
| GET /api/atendimentos/:id/auditoria | Op | Registro de auditoria, do mais novo ao mais antigo | 11.6 |
| POST /api/atendimentos/:id/assumir | Op | Assumir | 2.3 a 2.5 |
| POST /api/atendimentos/:id/transferir | Op responsável | Transferir a outro Operador ativo | 6.1, 6.2 |
| POST /api/atendimentos/:id/devolver | Op responsável | Devolver à Fila | 6.3 |
| POST /api/atendimentos/:id/encerrar | Op | Encerrar | 7.1, 7.2 |
| POST /api/atendimentos/:id/reabrir | Op | Reabrir em até 24 horas | 7.4 a 7.6 |
| POST /api/atendimentos/:id/mensagens | Op responsável | Enviar texto ao Cliente | 4.1, 4.9, 4.12 |
| POST /api/mensagens/:id/reenviar | Op responsável | Reenviar mensagem falhou | 4.8 |
| GET /api/mensagens/:id/pdf | Op | Baixar PDF. Registra acesso | 8.3, 11.2 |
| GET /api/clientes?numero= | Op | Buscar Cliente pelo número. Registra acesso | 14.5 |
| POST /api/titulares/solicitacoes | Op | Registrar pedido de eliminação ou de acesso | 14.5, 14.6 |
| GET /api/solicitacoes/:id/exportacao | Op | Baixar ZIP da exportação | 14.6 |
| GET /api/estado | Op | Estado da sessão WhatsApp, contagem diária de envios, alertas | 12.2, 13.5 |
| GET /eventos | Op | Fluxo SSE (seção 10) | 3.1, 5.5 |
| GET/POST /api/administracao/operadores | Adm | Listar e criar Operador (senha temporária) | 10.5, Q2 |
| POST /api/administracao/operadores/:id/desativar | Adm | Desativar (seção 9.4) | 10.5, 10.6 |
| POST /api/administracao/operadores/:id/ativar | Adm | Reativar. Não restaura atribuições | Q2 |
| POST /api/administracao/operadores/:id/redefinir-senha | Adm | Nova senha temporária, encerra sessões | Q2 |
| POST /api/administracao/envios/liberar | Adm | Libera envios após bloqueio | 13.10, C6 |
| GET /api/auditoria | Adm, Op | Somente leitura, sem escrita | 11.5 |

Não há rota de upload. Operador não envia arquivos (8.6).

### 9.3 Autenticação, senha e sessão

- **Primeiro acesso.** O banco nasce sem Administrador. Um script de linha de comando cria o primeiro Administrador. Depois disso, o Administrador cria os demais logins pelo Portal.
- **Senha temporária.** O Administrador cria o login com senha temporária de 16 caracteres, mostrada uma vez. O primeiro acesso obriga a troca. A senha escolhida tem no mínimo 12 caracteres (**A confirmar**, D23).
- **Hash.** scrypt com N = 2^17, r = 8, p = 1, chave de 64 bytes, sal de 16 bytes aleatórios por senha, `maxmem` de 256 MiB. Formato guardado: `scrypt$N$r$p$sal$hash` em base64. A comparação usa `timingSafeEqual`. Cada hash ocupa cerca de 128 MiB durante o cálculo, então no máximo 2 hashes rodam ao mesmo tempo (fila interna). O custo real precisa ser medido no servidor (seção 15.4).
- **Login.** A resposta de erro é igual para login inexistente e senha errada, sem revelar qual deles falhou. Limite por IP com `@fastify/rate-limit`. Por login, 5 falhas seguidas bloqueiam por 15 minutos (**A confirmar**, D23).
- **Token de sessão.** 32 bytes aleatórios em cookie `__Host-funil_sessao`, com `HttpOnly`, `Secure`, `SameSite=Strict` e `Path=/`. O banco guarda só o SHA-256 do token (`id_hash`). Um vazamento do banco não entrega sessões válidas.
- **Expiração.** Cada requisição autenticada atualiza `ultima_requisicao_ms`. Sessão com 30 minutos sem requisição é encerrada com motivo `expiracao`, e a próxima requisição recebe 401 (10.2, 10.3, CP-23). O fluxo SSE não conta como requisição, mas verifica a expiração a cada heartbeat e fecha quando a sessão expirou.
- **401 sem dados.** Requisição sem sessão válida recebe 401 com `{"erro":"autenticacao_necessaria"}`. O corpo não traz nenhum dado de Atendimento, Mensagem, Fila ou auditoria (10.2).
- **CSRF.** Token aleatório por sessão, guardado com hash em `csrf_hash`, enviado no cabeçalho `X-CSRF-Token` em toda escrita. `SameSite=Strict` é a segunda barreira.
- **Redefinição de senha.** Encerra todas as sessões do Operador com motivo `redefinicao`.

### 9.4 Desativação de Operador

Uma única transação, para que não exista estado intermediário:

1. `operador.ativo = 0` e `desativado_em_ms = agora`.
2. Encerrar todas as sessões ativas do Operador (`motivo = desativacao`).
3. Para cada Atendimento não encerrado cujo `operador_id` é o desativado: estado vai para Aguardando, `operador_id = NULL`, novo `fila_seq`, `entrou_fila_em_ms = agora`. Auditoria `devolver_fila` com origem funil (6.6, 11.3).
4. Auditoria `operador_desativado`.
5. Após o commit, o barramento fecha os fluxos SSE do Operador. Isso ocorre em menos de 1 minuto (10.5), na prática em milissegundos.

A reativação não devolve Atendimentos. Eles continuam na Fila ou com outro Operador.

### 9.5 Transporte seguro e cabeçalhos

- O processo escuta só em `127.0.0.1`. Somente o Caddy alcança a porta.
- O processo confia no cabeçalho `X-Forwarded-Proto` só quando a conexão vem de `127.0.0.1`. Sem `https`, recusa a requisição com mensagem de conexão não segura (14.9). Mensagens e Dados_Pessoais nunca são retornados por HTTP simples.
- `Strict-Transport-Security` com `max-age` de 6 meses (**A confirmar**).
- `Content-Security-Policy: default-src 'self'; frame-ancestors 'none'`.
- `Cache-Control: no-store` em todas as rotas `/api` e em `/eventos`.
- `X-Content-Type-Options: nosniff` e `Referrer-Policy: no-referrer`.
- Links de mensagem são criados só para `http:` e `https:`, com `rel="noopener noreferrer"`. O texto é inserido com `textContent`, nunca com HTML.

## 10. Tempo real

### 10.1 Escolha: SSE

Escolha: Server-Sent Events em `GET /eventos`, e requisições HTTP comuns para as ações.

Motivos:

- Os alertas vão só do servidor para o navegador. Não há fluxo de mensagens do cliente para o servidor pelo mesmo canal.
- Ações continuam como POST com CSRF e códigos HTTP, o que mantém a autenticação e a validação em um só caminho.
- O EventSource do navegador reconecta sozinho. Ao reconectar, o cliente pede um instantâneo da Fila.
- Passa pelo Caddy com HTTPS, sem configuração extra além de desligar o buffer da rota.

Alternativa: WebSocket. Seria necessário se o cliente precisasse enviar dados em tempo real. Não é o caso. O custo é uma camada de autenticação e CSRF própria para o canal.

Limite conhecido: em HTTP/1.1, o navegador limita conexões por origem. Com HTTPS e HTTP/2 o limite não é problema para 5 Operadores com uma aba cada (P12).

### 10.2 Eventos

| Evento | Quando é disparado | Destinatários | Prazo | Referência |
|--------|--------------------|---------------|-------|------------|
| `instantaneo` | Ao conectar o fluxo: Fila atual e um alerta por Atendimento da Fila | Operador da conexão | 5 segundos | 3.4 |
| `fila` | Entrada ou saída de Atendimento da Fila | Todos | 5 segundos | 2.6, 3.2 |
| `alerta_atendimento` | Inclusão na Fila por criação ou reabertura | Operadores com sessão ativa | 5 segundos | 3.1, 15.1 |
| `atendimento` | Mudança de estado ou de responsável | Todos | 5 segundos | 5.5, 6.1 |
| `mensagem` | Nova saída, mudança de status ou falha | Todos | 1 segundo (nova) e 5 segundos (status) | 4.2, 4.10, 8.3, 8.4 |
| `whatsapp` | Mudança de estado da sessão, alerta de desconexão ou de falha persistente | Todos | 10 segundos | 12.1, 12.3, 12.8 |
| `contagem` | Contagem diária de envios para o relatório (sem alerta de limite) | Todos | 5 segundos | 13.5 |
| `envios` | Bloqueio, liberação ou configuração inválida | Todos | 10 segundos | 13.7, 13.9 |
| `aviso` | Falha de entrega do Aviso_Privacidade | Todos | 10 segundos | 14.7 |
| `sessao` | Sessão expirada ou revogada | Próprio Operador | Imediato | 10.3, 10.5 |

Implementação: o barramento é um `EventEmitter` em memória. Cada evento é publicado depois do COMMIT, nunca dentro da transação, para que o Portal só mostre dados gravados. Um heartbeat (comentário SSE) sai a cada 15 segundos. Nele também se verifica a expiração da sessão.

Alertas dispensados pelo Operador (3.1) ficam apenas no navegador. O servidor não guarda essa informação.

## 11. LGPD e operação de dados

### 11.1 Aviso_Privacidade

- **Gatilho (14.1).** Primeira mensagem de um Cliente que não tem mensagens gravadas. O Aviso entra na Fila_Saida na mesma transação que cria o Atendimento. A regra de primeiro contato usa `cliente.aviso_estado`.
- **Prazo.** Envio em até 60 segundos. Com prioridade de Aviso (seção 7.2), o prazo depende de tentativas em andamento e da espera de R1, de no máximo 30 segundos cada tentativa.
- **Conteúdo.** Texto configurável em `funil.json`, com três campos: `texto`, `canalDireitos` e `responsavel`. Os valores atuais são marcadores `[A DEFINIR - Q6]`. O texto final não é inventado aqui.
- **Sem link.** Pelo Requisito 10.4, o Aviso não contém link, exceto o canal de direitos do Titular, cuja forma é definida por Q6.
- **Falha (14.7).** Política do Aviso (seção 7.4). Após a última falha, `aviso_estado = falhou` e o Portal mostra erro.
- **Uma vez por Cliente (P20).** Enquanto o Cliente existir, o Aviso não se repete. Depois da eliminação, o Cliente é recriado e o Aviso volta a ser enviado (C17).
- **Bloqueio de produção.** A guarda da seção 2.3 impede a inicialização com o marcador presente. Esse é o bloqueio de Q6 aplicado no código.

### 11.2 Acesso aos Dados_Pessoais e registro

- Toda requisição de leitura que expõe Dados_Pessoais grava `acesso_dados` com o Operador, o instante, o Atendimento e `cliente_ref`. São elas: abrir um Atendimento, baixar PDF, buscar Cliente, gerar exportação e ver a auditoria de um Cliente (14.2). Cada requisição gera um registro (C19).
- `cliente_ref` é o UUID interno de `cliente.id`. Ele não contém número nem nome.

Conflito a decidir (C1): o Requisito 14.2 pede a identificação do Cliente no registro de acesso. O Requisito 11.4 e o 14.5 proíbem Dados_Pessoais no Registro_Auditoria. O UUID evita o número, mas dado pseudonimizado continua sendo dado pessoal pela LGPD. A decisão cabe ao usuário, junto com Q6.

### 11.3 Retenção de 180 dias (P10)

- Job diário às 03:00 de America/Sao_Paulo, e também na partida.
- Seleciona Atendimentos com `estado = 'encerrado' AND encerrado_em_ms <= agora - 180 dias`.
- Para cada um, em uma transação: apaga Mensagens (com PDFs e registros de tentativa, por cascata), apaga o Atendimento e, se o Cliente não tiver outro Atendimento, apaga o Cliente. Caminhos de PDF vão para `arquivo_pendente_exclusao`.
- Depois do commit, apaga os arquivos e verifica (seção 11.4, passo 3).
- Se algo falhar, nova tentativa a cada hora. Após 24 horas sem sucesso, alerta no Portal (14.4 dá 24 horas de folga).
- A contagem reinicia a cada encerramento. Um Atendimento reaberto e encerrado de novo tem prazo novo (C14).

### 11.4 Eliminação a pedido do Titular (14.5, 14.8, P21)

1. **Registro.** O Operador informa o Cliente e registra o pedido. Em uma transação: cria `solicitacao_titular` (tipo `eliminacao`, prazo de 15 dias corridos) e grava `pedido_registrado` com o id da solicitação. O registro de auditoria não guarda o Cliente.
2. **Execução.** O job roda logo após o registro. Ele espera até 30 segundos o fim de uma tentativa de envio em andamento para esse Cliente. Depois, em uma transação: remove itens da Fila_Saida do Cliente, apaga Mensagens, PDFs, Atendimentos, o Cliente e os ZIPs de exportação do Cliente, e grava os caminhos em `arquivo_pendente_exclusao`.
3. **Verificação.** Depois do commit, apaga os arquivos e confirma: nenhuma linha com o Cliente, nenhum arquivo nos caminhos, `arquivo_pendente_exclusao` vazio para esses caminhos. Se tudo confirmar, a solicitação vira `concluida`, `cliente_id` é zerado e a auditoria `exclusao_concluida` é gravada com o id da solicitação.
4. **Repetição (P21).** Se a verificação falhar, repetir a cada 1 hora, até 3 vezes. Depois disso, a solicitação vira `exclusao_pendente`, o Portal mostra erro de exclusão pendente (14.8) e a auditoria `exclusao_pendente` é gravada sem Dados_Pessoais.
5. **Prazo.** Se a solicitação passar de `prazo_em_ms` sem conclusão, o Portal mostra alerta crítico (**A confirmar**).

Efeito sobre backups: a eliminação não altera backups já feitos. Essa lacuna depende de Q6 e da retenção de backup (D19).

### 11.5 Exportação (14.6)

- Gerada sob demanda, dentro do prazo de 15 dias. Em ZIP com `index.html` e uma pasta `anexos/`.
- `index.html` lista cada Atendimento, cada Mensagem com direção, tipo, horário em America/Sao_Paulo e texto, e cada PDF com o nome original e o caminho para o anexo. Os rótulos são descritivos ("Número de telefone do contato", "Nome informado", "Data e hora"). Todo valor é escapado.
- PDFs indisponíveis aparecem como "arquivo não disponível nesta versão".
- O ZIP fica em `FUNIL_DATA_DIR/exportacoes/` com permissão 0600. Ele é apagado após o download ou após 24 horas (**A confirmar**).
- Formato: HTML dentro de ZIP, legível em navegador após descompactar. Alternativa: um PDF gerado pelo funil, mais código para manter (D17).

### 11.6 Registro de auditoria: retenção

Padrão de 180 dias a partir de cada registro (**A confirmar**, Q9). Um job diário apaga registros mais antigos. A auditoria não guarda Dados_Pessoais (11.4), exceto o UUID de `acesso_dados`. Esse UUID também deixa de identificar alguém depois da eliminação, pois o Cliente é apagado. Q9 não está decidida; este padrão é provisório.

### 11.7 Itens bloqueantes

- **Q6** (base legal, responsável, canal do Titular): bloqueia a produção. A guarda da seção 2.3 impede a inicialização. O texto do Aviso fica em branco até a resposta.
- **Q9** (retenção do Registro_Auditoria): padrão provisório da seção 11.6.

## 12. Configuração

### 12.1 Arquivo `funil.json`

Os valores de ajuste ficam em `funil.json`, lido na partida (Requisito 13.4). Segredos e caminhos continuam no `.env` do wh-bot, lido por `loadConfig`. A escolha de arquivo separado é a decisão D24.

```json
{
  "intervaloEnvioSegundos": 3,
  "pdfTamanhoMaximoMB": 16,
  "codigosRestricao": [403],
  "janelaEventosOfflineMinutos": 10,
  "auditoriaRetencaoDias": 180,
  "aviso": {
    "texto": "[A DEFINIR - Q6]",
    "canalDireitos": "[A DEFINIR - Q6]",
    "responsavel": "[A DEFINIR - Q6]"
  },
  "portal": { "porta": 3000 }
}
```

| Chave | Padrão | Faixa aceita | Referência |
|-------|--------|--------------|------------|
| intervaloEnvioSegundos | 3 | Inteiro de 3 a 3600 | 13.1, 13.4, P19 |
| pdfTamanhoMaximoMB | 16 | Inteiro de 1 a 64 (**A confirmar**, P27) | 8.4 |
| codigosRestricao | [403] | Lista de códigos de desconexão | 13.7, R-1 (seção 2.4) |
| janelaEventosOfflineMinutos | 10 | Inteiro de 1 a 60 (**A confirmar**) | 12.7, seção 6.4 |
| auditoriaRetencaoDias | 180 | Inteiro de 30 a 1095 (**A confirmar**, Q9) | 11.6 |
| aviso.* | marcadores | Texto não vazio sem o marcador em produção | 14.1, Q6 |
| portal.porta | 3000 | Porta livre em 127.0.0.1 | 14.9 |

Constantes de código, sem configuração, porque são regras fixas de requisito: retenção de 180 dias (P10), reabertura em 24 horas (P5), sessão de 30 minutos (P11), confirmação de 30 segundos (P17), limite de 4.096 caracteres (P16), prazo de 15 dias para eliminação e exportação (14.5, 14.6).

### 12.2 Validação e comportamento inválido

- Validação estrita: tipo, faixa, presença. Valor fora da faixa, texto onde se espera número, chave desconhecida ou arquivo ausente são erros.
- Com erro: o processo sobe, o Portal fica disponível, o Gateway não envia (13.9). A mensagem de erro cita a chave com problema. As mensagens continuam na Fila_Saida como pendente.
- Mudança de configuração exige reinício. O requisito não define mudança em execução (C8).

## 13. Tratamento de erros

Cada falha ou situação de erro tem requisito de origem e comportamento definido. Ausência de linha nesta tabela significa erro não previsto, que o funil registra em log e trata como falha de processamento daquele evento, sem alterar o estado.

| Falha ou situação | Requisito | Comportamento do funil | Exibição no Portal |
|-------------------|-----------|------------------------|--------------------|
| Mensagem duplicada | 1.5 | Descarta. Nada muda | Nenhuma |
| Grupo, transmissão ou status | 1.6 | Descarta | Nenhuma |
| Eco do próprio envio | 16.1 | Descarta | Nenhuma |
| Texto de saída vazio ou acima de 4.096 | 4.12 | Recusa antes de gravar | Erro, texto mantido |
| Operador não responsável, ou Atendimento fora de estado de envio | 4.9 | Recusa antes de gravar | Erro, texto mantido |
| Atendimento encerrado com envio ou reenvio | 7.3 | Recusa antes de gravar | Aviso de Atendimento encerrado |
| Pedido de assumir com Atendimento já assumido | 2.4 | 409, sem nova atribuição | Erro com o nome do responsável |
| Pedido de assumir fora de Aguardando | 2.5 | 409, sem alteração | Erro com estado e responsável |
| Transição fora da tabela | 5.4 | Recusa, sem alteração | Erro de transição não permitida |
| Transferência para Operador inativo ou para si mesmo | 6.2 | Recusa, sem registro de auditoria | Erro com o motivo |
| Devolução ou transferência por quem não é responsável | 6.4 | Recusa | Erro com o motivo |
| Reabertura após 24 horas | 7.5 | Recusa | Aviso: a próxima mensagem cria novo Atendimento |
| Reabertura com outro Atendimento aberto | 7.6 | Recusa pelo índice único | Aviso: Cliente já tem Atendimento aberto |
| Falha ao gravar auditoria | 11.7 | ROLLBACK. Ação não aplicada | Erro de registro de auditoria |
| Falha ao gravar mensagem recebida | 15.2, 15.3 | Mensagem vai para spool em disco e é regravada. Nenhuma Mensagem de Cliente é descartada | Alerta de falha de gravação |
| Download de PDF falha | 8.2 (lacuna) | Registro `indisponivel` | "Arquivo não disponível" |
| PDF acima do limite ou que não é PDF | 8.4 | Só o tipo | "Conteúdo de mídia não disponível nesta versão" |
| Mídia de imagem, áudio, vídeo ou figurinha | 8.5 | Só o tipo | Idem |
| Recusa do Baileys na tentativa | 4.7 | Retentativa conforme 7.4 | Status pendente, depois falhou com motivo |
| Sem confirmação em 30 segundos | 4.7, P17 | Conta como recusa | Idem |
| Confirmação tardia após falhou | 4.11 (lacuna) | Não altera status. Registra em log | Nada |
| Evento de status de mensagem falhou | 4.11 (lacuna) | Não altera status | Nada |
| Evento de status com id desconhecido | 4.4 a 4.6 | Ignora | Nada |
| Evento de status que retrocede | 4.11 | Mantém o status atual | Nada |
| Queda da sessão | 12.4, 12.5 | Pausa. Nenhuma tentativa conta | Alerta de desconexão, pendente nas mensagens |
| Falha persistente por 300 segundos | 12.8 | Continua tentando | Alerta de falha persistente |
| Código de restrição | 13.7 | Pausa todos os envios | Alerta de bloqueio |
| Configuração inválida | 13.9 | Não envia | Alerta com a chave |
| Aviso não entregue após 4 tentativas | 14.7 | `falhou` | Erro de Aviso |
| Exclusão ou retenção sem confirmação | 14.8 | Repete a cada 1 hora, até 3 vezes | Exclusão pendente |
| Pedido de HTTP simples | 14.9 | Recusa | Conexão não segura |
| Requisição sem sessão válida | 10.2 | 401, sem dados | Tela de login |
| Sessão de 30 minutos sem uso | 10.3 | Encerra a sessão | Tela de login |
| Operador desativado | 10.5, 10.6 | Encerra sessões e devolve Atendimentos | Fluxo SSE fechado |
| Senha errada | 10.1 (padrão) | Erro genérico, contador de falhas | "Login ou senha inválidos" |
| Processo caiu com tentativa em andamento | 4.7 (lacuna) | Tentativa vira interrompida na partida | Nada extra |
| Banco indisponível na partida | 15.2 | Não sobe. Systemd reinicia | Portal fora do ar |
| Erro de Google ou Gemini nas funções pessoais | Funções pessoais | Mantém o tratamento do wh-bot | Mensagem ao Administrador |

## 14. Propriedades de corretude

Propriedades para testes baseados em propriedades (PBT). Cada uma é universal ("Para qualquer ...") e tem um teste. O PBT se aplica aqui porque as regras de transição, de ordem de envio, de limite, de retenção e de validação são funções de entrada e saída com muitos casos.

Não se aplicam PBT a: configuração do systemd, cabeçalhos HTTP fixos, layout do Portal e comunicação real com o WhatsApp. Esses ficam com testes de exemplo, de integração e manuais (seção 15).

### CP-1. Atendimento aberto único por Cliente

Para qualquer sequência de mensagens de Clientes e de ações de Operadores, após cada passo nenhum Cliente tem mais de um Atendimento fora do estado Encerrado.

*Valida: Requisitos 1.4, 1.1 a 1.3, 7.4 e 7.6.*

### CP-2. Atribuição única sob concorrência

Para qualquer conjunto de dois ou mais pedidos concorrentes de assumir o mesmo Atendimento em Aguardando, exatamente um pedido vence, os demais recebem recusa, o responsável final é o vencedor e existe um único registro `assumir`.

*Valida: Requisitos 2.3, 2.4 e 2.5.*

### CP-3. Transições só pela tabela

Para qualquer sequência de ações sobre Atendimentos, toda mudança de estado gravada corresponde a uma linha de `TRANSICOES`. Toda ação recusada deixa estado e responsável iguais aos anteriores.

*Valida: Requisitos 5.1, 5.4 e 6.6.*

### CP-4. Destino único da resposta

Para qualquer Mensagem de saída, o destino usado pelo Gateway é o `jid_contato` do Cliente do Atendimento ao qual a Mensagem pertence, e não outro número.

*Valida: Requisito 4.3.*

### CP-5. Intervalo mínimo entre tentativas

Para qualquer intervalo configurado entre 3 e 3.600 segundos e qualquer sequência de tentativas, duas tentativas consecutivas começam com diferença de pelo menos o intervalo.

*Valida: Requisitos 13.1, 4.7 e P7.*

### CP-6 (revisada). Contagem diária sem limite

Para qualquer sequência de envios, o contador de envios do dia civil corresponde ao número de tentativas registradas no dia, no fuso America/Sao_Paulo, e nenhum envio é recusado por causa do contador.

*Valida: Requisitos 13.2 e 13.5 (P8).*

### CP-7. Status de entrega monotônico

Para qualquer sequência de eventos de status aplicados a uma Mensagem de saída, o status final é o maior rank entre os eventos aceitos, e nenhum evento faz o status retroceder. A única exceção é falhou para pendente, que ocorre pelo reenvio do Operador.

*Valida: Requisitos 4.4, 4.5, 4.6 e 4.11.*

### CP-8. Ação do Operador gera um registro

Para qualquer sequência de ações de assumir, transferir, devolver, encerrar e reabrir que tenham sucesso, existe exatamente um registro de auditoria por ação, com o Operador, o nome da ação, o Atendimento e o instante, com diferença de até 1 segundo.

*Valida: Requisitos 11.1, 2.3, 6.3, 7.1, 7.2 e 7.4.*

### CP-9. Recusa não grava nada

Para qualquer ação recusada (assumir sem estado Aguardando, transferir para inativo ou para si mesmo, ação por quem não é responsável, envio fora de estado), o estado, o responsável, as Mensagens, a Fila_Saida e a auditoria ficam iguais aos anteriores.

*Valida: Requisitos 2.5, 4.9, 6.2, 6.4 e 7.3.*

### CP-10. Falha de auditoria é atômica

Para qualquer ação de Operador ou envio de resposta, se a gravação da auditoria falhar em qualquer ponto, nenhuma alteração de estado, atribuição, Mensagem ou item da Fila_Saida permanece.

*Valida: Requisitos 11.2 e 11.7.*

### CP-11. Mensagens pessoais e /ru não criam nada no funil

Para qualquer mensagem do Administrador, qualquer texto iniciado por /ru de qualquer remetente, e qualquer operação das funções pessoais, o número de linhas em `atendimento`, `mensagem`, `fila_saida` e `registro_auditoria` não muda.

*Valida: Requisitos 16.1, 16.2 e 16.3.*

### CP-12. Deduplicação por identificador do WhatsApp

Para qualquer sequência de eventos de entrada que inclua repetições do mesmo (chat, id), cada par gera no máximo uma Mensagem, e as repetições não alteram Atendimento nem Mensagem já gravados.

*Valida: Requisito 1.5.*

### CP-13. Fila em ordem de entrada e sem omissões

Para qualquer sequência de criações, devoluções, reaberturas e assumidas, a lista da Fila é exatamente o conjunto de Atendimentos em Aguardando, ordenada pelo `fila_seq` crescente.

*Valida: Requisitos 2.1, 2.2, 6.3, 7.4 e 15.3.*

### CP-14. Reabertura só em 24 horas e sem outro aberto

Para qualquer instante de encerramento e qualquer instante de reabertura, a reabertura tem sucesso se e somente se a diferença for de até 86.400.000 milissegundos e o Cliente não tiver outro Atendimento aberto.

*Valida: Requisitos 7.4, 7.5 e 7.6.*

### CP-15. Envio só de Atendimento em estado permitido, pelo responsável

Para qualquer pedido de envio, ele é aceito se e somente se o Operador é o responsável e o estado é Em atendimento ou Aguardando cliente. Pedido recusado não grava Mensagem nem item de Fila_Saida.

*Valida: Requisitos 4.1, 4.9, 7.3 e 13.6.*

### CP-16. Ordem de envio por Cliente e pela Fila_Saida

Para qualquer conjunto de itens na Fila_Saida, com pausas e reconexões entre eles, as tentativas para o mesmo destino seguem a ordem crescente de `ordem`. Entre itens elegíveis ao mesmo tempo, o menor `ordem` começa primeiro.

*Valida: Requisitos 12.6 e 4.1.*

### CP-17. Pausas não mudam status nem contam tentativa

Para qualquer período em que a sessão esteja fora de conectada, ou os envios estejam bloqueados ou com configuração inválida, nenhuma tentativa começa, nenhum item muda para falhou e nenhuma tentativa é registrada.

*Valida: Requisitos 12.4, 13.7, 13.9 e 13.10.*

### CP-18. Retenção remove exatamente o vencido

Para qualquer conjunto de Atendimentos encerrados com datas diversas, após a execução da retenção, todo Atendimento com `encerrado_em_ms <= agora - 180 dias` não tem mais linhas nem arquivos, e nenhum Atendimento mais recente é afetado.

*Valida: Requisitos 14.4 e 8.7.*

### CP-19. Eliminação remove todos os vestígios

Para qualquer Cliente com Mensagens, PDFs, itens na Fila_Saida e exportações, após a conclusão da eliminação nenhuma linha, arquivo ou item de fila referencia o Cliente, e nenhum registro de auditoria contém o número ou o nome do Cliente.

*Valida: Requisitos 14.5 e 11.4.*

### CP-20. PDF inválido não gera arquivo

Para qualquer documento recebido com tamanho acima do limite, mimetype diferente de PDF ou conteúdo sem cabeçalho `%PDF-`, nenhum arquivo é gravado, e a Mensagem guarda somente o tipo.

*Valida: Requisitos 8.2 e 8.4.*

### CP-21. Exportação completa

Para qualquer conjunto de Mensagens e PDFs retidos de um Titular, a exportação contém cada texto, cada registro e cada PDF retido, com rótulo descritivo, e nenhum item de outro Titular.

*Valida: Requisito 14.6.*

### CP-22. Validação de texto e de configuração

Para qualquer string, o Portal aceita o envio se e somente se a string, sem espaços nas bordas, tem de 1 a 4.096 caracteres. Para qualquer valor de configuração, ele é aceito se e somente se é inteiro e está na faixa da seção 12.1.

*Valida: Requisitos 4.1, 4.12, 13.4 e 13.9.*

### CP-23. Sessão expira e é revogada

Para qualquer sequência de requisições com intervalos entre elas, uma requisição com mais de 30 minutos desde a anterior recebe 401. Cada requisição autenticada reinicia o prazo. Desativar um Operador revoga todas as sessões dele.

*Valida: Requisitos 10.2, 10.3 e 10.5 e P11.*

### CP-24. Aviso_Privacidade uma vez por Cliente

Para qualquer sequência de primeiras mensagens de Clientes, cada Cliente que ainda existe recebe no máximo um Aviso_Privacidade enfileirado.

*Valida: Requisito 14.1.*

## 15. Estratégia de testes

### 15.1 Testes unitários

Ferramenta: `node:test` (sem dependência extra). Cobrem exemplos e casos de borda que não precisam de geração aleatória:

- Tabela `TRANSICOES`: um exemplo positivo e um negativo por linha.
- Validação de texto: vazio, só espaços, 4.096 e 4.097 caracteres.
- Validação de `funil.json`: cada chave com valor mínimo, máximo e fora da faixa.
- Dia civil de America/Sao_Paulo na virada da meia-noite.
- Ordem da escala de Status_Entrega e mapeamento dos eventos do Baileys.
- Formato de SSE e formato do cookie.
- Hash scrypt: senha correta, errada, formato corrompido.

### 15.2 Testes baseados em propriedades

Ferramenta: **fast-check**, com no mínimo 100 execuções por propriedade (padrão 100 ou mais). Cada propriedade da seção 14 tem exatamente um teste.

Formato da marcação em cada teste:

```js
// Feature: whatsapp-support-funnel, Property CP-5: intervalo mínimo entre tentativas
```

Os geradores seguem o modelo de domínio: sequências de comandos aplicados a um modelo em memória, com o banco SQLite temporário real. Para CP-2 (concorrência), o gerador produz interleavings de `await` entre pedidos concorrentes. Para CP-5 e CP-6, o relógio é falso e controlado pelo teste.

### 15.3 Testes de integração com conexão falsa

Uma classe `ConexaoFalsa` imita o contrato usado pelo funil:

- `ev`: EventEmitter com `connection.update`, `messages.upsert` e `messages.update`.
- `sendMessage(jid, conteudo)`: retorna `{ key: { id } }`, ou erro, ou demora configurável para testar o limite de 30 segundos.
- `user`: identidade do número do funil.
- `end()`: fecha a conexão e emite `close` com código configurável.

Cenários: entrada normal, duplicata, grupo, eco, `append` recente e antigo, envio com sucesso, recusa, timeout, confirmação tardia, queda com retomada, código 403 e pausa, configuração inválida na partida, Aviso com falha, eliminação com falha de arquivo.

### 15.4 Testes do Portal

- `app.inject` para todas as rotas: 401 sem sessão, 403 de papel, CSRF ausente, validação de corpo.
- Fluxos de navegador (Playwright) para assumir em duas abas em paralelo, alerta de nova entrada e reconexão do SSE. Esses fluxos não usam telefone.
- Medição de scrypt no servidor real, para confirmar o custo de login. O resultado vai para a decisão D23.

### 15.5 Testes manuais com telefone real

Estes testes não podem ser automatizados. Cada um precisa de uma conta de WhatsApp real.

1. Pareamento por QR e reinício do processo sem novo pareamento.
2. Recebimento de texto, link e PDF de um Cliente real, com conferência de download e do tamanho declarado.
3. Mensagem de grupo, transmissão e status, para confirmar que nada é criado.
4. Envio de resposta e conferência dos status pendente, enviada, entregue e lida com confirmações de leitura ativas e inativas (P14).
5. **Mensagens offline (R-2 e C12).** Desligar a conexão por alguns minutos, enviar mensagens do Cliente, religar e conferir quais chegaram e com que tipo `append` ou `notify`.
6. **Código 403 (D22).** Verificar se algum código de desconexão real corresponde a bloqueio. Essa verificação não pode ser simulada.
7. **LID (C11).** Conferir se o telefone do Cliente vem em `remoteJidAlt` ou `senderPn` para contatos com LID, e se o envio por `@s.whatsapp.net` funciona.
8. **Confirmação tardia.** Forçar atraso de rede para observar se a confirmação chega depois dos 30 segundos.
9. Tempo real: Aviso chegando em até 60 segundos, alerta de nova entrada em até 5 segundos, com 5 abas abertas.

### 15.6 Não automatizável

- Entrega, leitura e confirmações do WhatsApp: dependem do aparelho e da conta.
- Comportamento real de bloqueio pelo WhatsApp (R-1): só se observa com a conta real, e com risco.
- Reenvio de mensagens offline após reconexão (R-2): depende do servidor do WhatsApp.
- Qualidade da experiência, como legibilidade da Fila e clareza dos alertas, em uso real.
- Revisão jurídica do Aviso e das bases da LGPD (Q6).
- Restauração de backup no servidor real: é um teste operacional a ser feito uma vez por mês.

## 16. Implantação no servidor Ubuntu

### 16.1 Pré-requisitos

- Node 20 ou 22 LTS, instalado no servidor, com o binário usado pelo systemd.
- Domínio ou subdomínio apontado para o servidor, para o certificado automático (**A confirmar**).
- Commit de referência do wh-bot (D8).
- `wh-bot.service` parado e desabilitado antes de iniciar o funil. Os dois não podem rodar juntos (16.4).

### 16.2 Unit do systemd

Base: `deploy/wh-bot.service`, com ajustes para o processo único, reinício e isolamento.

```ini
[Unit]
Description=Funil de atendimento WhatsApp e Portal
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=SEU_USUARIO
WorkingDirectory=/CAMINHO/PARA/funil
EnvironmentFile=/CAMINHO/PARA/wh-bot/.env
Environment=FUNIL_DATA_DIR=/CAMINHO/PARA/funil-dados
Environment=FUNIL_AMBIENTE=producao
ExecStart=/usr/bin/node src/server.js
Restart=always
RestartSec=10
TimeoutStopSec=40
KillSignal=SIGTERM
NoNewPrivileges=yes
PrivateTmp=yes
ProtectSystem=strict
ProtectHome=read-only
ReadWritePaths=/CAMINHO/PARA/funil-dados /CAMINHO/PARA/wh-bot/data /CAMINHO/PARA/wh-bot/auth

[Install]
WantedBy=multi-user.target
```

Notas: o `.env` deve ter permissão 0600 e dono igual ao `User`. `FUNIL_AMBIENTE=producao` ativa a guarda do Q6. Os caminhos `wh-bot/data` e `wh-bot/auth` são os que o funil usa (seção 4.5).

### 16.3 Proxy HTTPS

Escolha: **Caddy**. Motivos: certificado automático e renovação sem tarefa manual, configuração curta, e encaminhamento de `X-Forwarded-Proto`. Para a rota `/eventos`, é preciso desligar o buffer de resposta (`flush_interval -1`). A alternativa é nginx com certbot, que também atende, com mais configuração (D7).

O Caddy redireciona HTTP para HTTPS e encaminha para `127.0.0.1:3000`. Esta versão do design não configura nenhum servidor real.

### 16.4 Migração do wh-bot

1. Commit de referência do wh-bot e cópia dos módulos para `vendor/` (D8).
2. Parar `wh-bot.service`. Confirmar que o processo saiu.
3. Desabilitar `wh-bot.service` (`systemctl disable`), para não voltar no boot.
4. Iniciar o funil. A sessão usa o mesmo `AUTH_DIR`, então não há novo pareamento.
5. Conferir o estado da Sessao_WhatsApp no Portal e uma mensagem de teste de cada tipo.

### 16.5 Backups

- Diário às 02:30 de America/Sao_Paulo, com `db.backup()` do better-sqlite3, sem parar o processo. A saída vai para `FUNIL_DATA_DIR/backups/`.
- PDFs e exportações: cópia incremental do diretório, na mesma rotina.
- Cópia de `AUTH_DIR` e do token Google, porque sem eles o funil precisa de novo pareamento e de nova autorização.
- Cifragem obrigatória com `age` ou `gpg`, porque os backups contêm Dados_Pessoais.
- Retenção de 14 dias (**A confirmar**, D19). Por isso a eliminação não atinge backups já feitos (seção 11.4).
- Teste de restauração mensal em ambiente separado.
- Permissão 0700 no diretório de backups.

### 16.6 Logs

- Logs vão para o journald, pelo systemd.
- Números de contato não são registrados em texto. Só os quatro últimos dígitos, quando necessário para diagnóstico.
- Conteúdo de mensagem nunca vai a log. Segredos continuam mascarados pelo `scrub` do logger.

### 16.7 Checklist de produção

- [ ] Q6 respondida, e texto do Aviso preenchido sem marcador.
- [ ] P27 confirmada.
- [ ] Q9 decidida, e `auditoriaRetencaoDias` ajustado.
- [ ] Códigos de restrição validados em laboratório (D22).
- [ ] Teste de mensagens offline concluído (C12).
- [ ] `wh-bot.service` desabilitado.
- [ ] Backup cifrado criado e restaurado com sucesso.
- [ ] `funil.json` válido, sem alerta de configuração no Portal.
- [ ] Administrador criado, com senha trocada.

## 17. Decisões e alternativas

Situação: **Assumida** = escolha técnica do design, sem impacto de negócio. **A confirmar** = depende de decisão ou validação do usuário.

| ID | Decisão | Alternativas | Motivo | Situação |
|----|---------|--------------|--------|----------|
| D1 | Um processo para WhatsApp, Portal, funções pessoais e agendadores | Dois processos (Portal separado) | Sessão única (16.4), sem IPC, alertas rápidos (seção 2.2) | Assumida |
| D2 | SQLite WAL com better-sqlite3 | PostgreSQL; node:sqlite | Um servidor, volume baixo, Node 20 (seção 4.1) | Assumida. Testar a instalação em Node 20 e 22 |
| D3 | PDFs em arquivo, fora do banco | BLOB no SQLite | Exclusão real e backup separado (seção 4.3) | Assumida |
| D4 | Fastify com HTML e JavaScript sem build | Express, React com Vite | Validação por esquema e pouca superfície (seção 9.1) | Assumida |
| D5 | SSE para alertas | WebSocket, polling | Fluxo só de servidor para cliente (seção 10.1) | Assumida |
| D6 | scrypt para senha | argon2id | Sem módulo nativo. argon2id é a alternativa mais recomendada pela OWASP | Assumida. Medir custo no servidor |
| D7 | Caddy como proxy HTTPS | nginx com certbot | Certificado automático e configuração curta (seção 16.3) | A confirmar: domínio e preferência |
| D8 | Copiar os módulos reutilizados para `vendor/` no commit de referência | Importar do caminho do wh-bot; extrair pacote compartilhado | Uma árvore de dependências. wh-bot intocado. Hoje o wh-bot não tem commit (seção 3.2, item 8) | A confirmar: commit de referência e destino de FEAT-001 a FEAT-003 |
| D9 | Lembretes continuam em `reminders.json` | Migrar para SQLite | Código reutilizado sem mudança (seção 4.5) | Assumida |
| D10 | Limitador cobre todos os envios da sessão no intervalo de 3 segundos. O contador diário conta todos, sem limite | Contar só mensagens do funil; reservar cota para funções pessoais | Uma só conta, risco de bloqueio (R-1). Ver C7. Parte sobre limite diário superada pela decisão do usuário (P8) | A confirmar para o intervalo (C7). Limite diário superado (P8) |
| D11 | 4 tentativas no total, com esperas de 3, 15 e 60 segundos | Esperas diferentes; 3 tentativas no total | P9 e P18 deixam a progressão aberta (seção 7.4) | A confirmar |
| D12 | Retentativa não bloqueia outros Clientes; ordem preservada por Cliente | Bloqueio de cabeça de fila | Aviso de 5 minutos não pode travar a fila (seção 7.2) | Assumida |
| D13 | Aviso com prioridade, 1 inicial e 3 reenvios de 5 minutos | Mesma política das demais | P20 e 14.7 (seção 7.4) | A confirmar |
| D14 | PDF, documento e mídia também abrem Atendimento | Só texto abre Atendimento | Requisitos 8.2, 8.5 e 14.1 (C4) | A confirmar |
| D15 | Eventos `append` processados por 10 minutos | Ignorar todos os `append`; processar histórico | R-2 e C12 (seção 6.4) | A confirmar |
| D16 | Conferir cabeçalho `%PDF-` após o download | Confiar no mimetype | Mimetype pode ser falsificado (seção 6.3) | Assumida |
| D17 | Exportação em ZIP com HTML | PDF gerado pelo funil | Legibilidade sem software especial (seção 11.5) | A confirmar |
| D18 | Registro de auditoria por 180 dias | Retenção indefinida; outro prazo | Q9 aberta (seção 11.6) | A confirmar (Q9) |
| D19 | Backups por 14 dias, cifrados | Outro prazo | Equilíbrio entre recuperação e exposição (seção 16.5) | A confirmar |
| D20 | Guardar o nome do perfil do WhatsApp como Dado_Pessoal | Não guardar nome | Requisito 14.5 cita nome (C16) | A confirmar |
| D21 | Administrador pode também atender como Operador | Perfis separados | Q2 deixa a dúvida (seção 9.2) | A confirmar |
| D22 | Código 403 como bloqueio suspeito; sem reconexão automática | Outros códigos | Baileys não documenta o significado (seção 2.4) | A confirmar em laboratório |
| D23 | Senha de 12 caracteres; bloqueio de 15 minutos após 5 falhas | Outros valores | Padrão de segurança; não há requisito (seção 9.3) | A confirmar |
| D24 | Ajustes em `funil.json`, segredos no `.env` | Tudo no `.env` | Validação com faixas e lista de códigos (seção 12) | Assumida |
| D25 | Eliminação só é concluída após verificação | Concluir após o DELETE | Requisito 14.8 pede confirmação (seção 11.4) | Assumida |
| D26 | Chave do contato é o telefone; LID só quando o telefone não vier | Sempre LID | Requisito 4.3 fala em número de telefone (C11) | A confirmar |
| D27 | Ordem da Fila pelo contador `fila_seq` | Pelo relógio | Um ajuste de relógio não embaralha a Fila (seção 4.2) | Assumida |
| D28 | Deduplicação pela chave (chat, id) | Só pelo id | O id não é garantido globalmente único (seção 4.2) | Assumida |

## 18. Conflitos, lacunas e impossibilidades nos requisitos

Esta seção reúne o que não fecha. Cada item diz o que o design fez e o que o usuário precisa decidir. Os itens de maior impacto estão no topo.

**C10. Volume de referência e limite diário (resolvido pela decisão do usuário, P8).** O usuário decidiu não ter limite diário de Mensagens de saída, e o volume é controlado pela operação humana dos Operadores. O volume de Atendimentos de P12 (100 novos por dia) segue como referência. Antes da decisão, o teto de 200 envios por dia não cabia em 100 Atendimentos com 2 envios cada. Agora o teto não existe, então nenhum envio é recusado nem adiado por cota. O intervalo de 3 segundos (P7) e a pausa por bloqueio (13.7) continuam valendo. O risco de bloqueio (R-1) cresce com o volume e fica sob controle humano.

**C18. Links: 10.4 contradiz 8.6.** O Requisito 10.4 diz que nenhuma Mensagem enviada ao Cliente contém link, salvo o canal de direitos. O Requisito 8.6 diz que links digitados como texto pelo Operador são permitidos. As duas regras não podem valer juntas. O design segue 8.6, porque o Operador escreve o texto. *Decisão necessária:* qual regra vale.

**C1. Registro de acesso versus proibição de Dados_Pessoais na auditoria.** O Requisito 14.2 exige identificar o Cliente no registro de acesso, enquanto 11.4 e 14.5 proíbem Dados_Pessoais no Registro_Auditoria. O design usa o UUID interno, que não contém número nem nome. Dado pseudonimizado ainda é dado pessoal pela LGPD. *Decisão necessária:* aceitar o UUID, junto com Q6.

**C2. Entrega exatamente uma vez não é garantida.** O Requisito 4.7 trata 30 segundos sem confirmação como recusa e manda reenviar. A mensagem pode já ter sido entregue, e o reenvio gera duplicata para o Cliente. O protocolo do WhatsApp não oferece confirmação definitiva nesse caso. O design registra confirmações tardias (seção 7.5), mas não elimina a duplicata. *Decisão necessária:* aceitar o risco, aumentar o prazo, ou não reenviar automaticamente.

**C3. Status falhou fora da ordem de 4.11.** A ordem do 4.11 não inclui falhou. Eventos de status para uma mensagem falhou não têm regra, e 4.8 e 7.7 permitem o caminho falhou para pendente. O design trata falhou como terminal, exceto pelo reenvio, e ignora eventos tardios (seção 5.6).

**C4. Mídia e PDF sem Atendimento aberto.** O Requisito 1 cria Atendimento só para texto. Os Requisitos 8.2, 8.5 e 14.1 tratam PDF, mídia e primeira Mensagem como se houvesse regra equivalente. O design abre Atendimento também para PDF, documento e mídia (D14).

**C5. Devolução automática fora da tabela de transições.** O Requisito 6.6 faz a devolução na desativação, mas a tabela do Requisito 5 só permite devolução pelo responsável. Sem uma linha nova, 5.4 recusaria a transição. O design adiciona duas linhas à tabela (seção 5.4).

**C6. Liberação de envios sem controle definido.** O Requisito 13.10 exige a liberação pelo Administrador, mas nenhum critério define o controle. O design cria uma ação de administração com auditoria (seção 9.2).

**C7. Escopo do Limitador.** O glossário define Mensagem de saída como resposta do Operador. As funções pessoais usam o mesmo número (16.4), e o requisito não diz se contam no intervalo de 3 segundos. O design conta tudo no intervalo (D10). Com o limite diário retirado (P8), essa dúvida não afeta mais teto. *Decisão necessária:* confirmar se as funções pessoais entram no intervalo.

**C8. Configuração em execução.** O Requisito 13.4 lê a configuração na partida. O 13.9 manda bloquear quando o valor é inválido. Não há regra para mudança durante a execução. O design exige reinício (seção 12.2).

**C9. O Aviso conta no intervalo?** Superado para o limite diário pela decisão P8, pois não há mais cota diária. O Aviso_Privacidade entra no intervalo de 3 segundos como qualquer Mensagem de saída (13.6).

**C11. Destino por LID.** O Requisito 4.3 fala em número de telefone do Cliente. O wh-bot já trata `remoteJidAlt` e `senderPn` (`identity.js`), o que indica que o Baileys pode identificar o contato por LID. Se o telefone não vier no evento, o funil não consegue confirmar o destino pelo número. O design guarda o tipo do contato (D26). *Decisão necessária:* aceitar o LID como destino, ou exigir o telefone. Teste real em 15.5.

**C12. Mensagens offline e o requisito 12.7.** O wh-bot processa só `notify`. No Baileys 6.7.24, mensagens offline são emitidas como `append` (seção 3.2, item 2). Sem tratamento, as mensagens recebidas na reconexão se perdem. O design aceita `append` recente (D15). Mesmo assim, o funil não recupera mensagens que o WhatsApp não reenviar (R-2). Isso só se confirma com teste real.

**C13. PDF visível em 1 segundo.** O Requisito 8.3 pede que o PDF apareça em até 1 segundo. O arquivo é baixado do WhatsApp, e o tempo depende do tamanho e da rede. O design mostra o registro em 1 segundo e o arquivo quando estiver pronto, com estado "baixando". *Decisão necessária:* aceitar essa leitura.

**C14. Contagem de 180 dias após reabertura.** O Requisito 14.4 conta a partir da transição para Encerrado. Se o Atendimento for reaberto e encerrado de novo, o texto não diz se a contagem recomeça. O design recomeça no último encerramento (seção 11.3).

**C15. Encerramento com tentativa em andamento.** O Requisito 7.7 manda marcar como falhou as mensagens pendentes do Atendimento encerrado. Uma tentativa já em curso pode ser confirmada depois. O design deixa o resultado real prevalecer (seção 5.3).

**C16. Nome do Cliente.** O Requisito 14.5 cita o nome do Titular, mas o requisito não manda coletar nome. O design guarda o nome do perfil do WhatsApp como Dado_Pessoal (D20). *Decisão necessária:* manter ou não guardar.

**C17. Aviso após eliminação.** Depois que os dados do Cliente são eliminados, um novo contato é um Cliente sem mensagens, e o Aviso volta a ser enviado. Isso segue 14.1, mas o usuário deve saber.

**C19. Granularidade do registro de acesso.** O Requisito 14.2 diz "cada acesso", mas não diz se é cada abertura de tela, cada atualização ou cada requisição. O design usa cada requisição de leitura que expõe Dados_Pessoais (seção 11.2).

**C20. Leitura de "tenta novamente até 3 vezes".** O Requisito 4.7 e o P9 podem ser lidos como 3 tentativas no total, ou como 1 inicial mais 3 repetições. O design usa a segunda leitura (D11).

**C21. Referências cruzadas incorretas.** O Requisito 12.1 cita o Requisito 16.4 como fonte de um prazo. O cabeçalho do Requisito 16 cita a numeração do Requisito 9 de forma confusa. São erros de redação, sem efeito sobre o design.

**C22. Comportamento atual do wh-bot.** O roteador do wh-bot responde `RU_AJUDA` a todo remetente que não é o Administrador. Isso não é um requisito, mas viola a decisão de não haver resposta automática na versão 1 (P13). O design corrige isso na cópia do funil (seção 3.2, item 1). O wh-bot continua com o comportamento atual até ser desativado.

## 19. Pontos a confirmar pelo usuário

Bloqueantes para produção:

1. **Q6.** Base legal, responsável pelo tratamento e canal do Titular. Sem isso, o texto do Aviso fica em marcador e o processo não inicia em produção (seções 2.3 e 11.7).
2. **C10.** Resolvido pela decisão do usuário (P8): sem limite diário. Nenhuma ação pendente.
3. **C18.** Regra de links: 10.4 ou 8.6.
4. **D22.** Comportamento real do código 403 e de outros códigos de desconexão, em laboratório.
5. **C12.** Entrega de mensagens offline após reconexão, em teste real.

Decisões que mudam o comportamento:

6. **Q9 e D18.** Prazo de retenção do Registro_Auditoria.
7. **P27 e D16/pdfTamanhoMaximoMB.** Tamanho máximo do PDF. O padrão de 16 MB é provisório.
8. **C1 e D26.** Aceitar UUID interno no registro de acesso, e aceitar LID como destino.
9. **C7 e D10.** Quais envios contam no intervalo de 3 segundos. O limite diário foi retirado (P8).
10. **D14 e C4.** Mídia e PDF abrem Atendimento.
11. **D21.** O Administrador pode atender?
12. **D8.** Commit de referência do wh-bot e destino de FEAT-001 a FEAT-003.
13. **D20 e C16.** Guardar o nome do perfil do WhatsApp.
14. **D23.** Política de senha e de bloqueio de login.
15. **D11 e D13.** Esperas de retentativa e política do Aviso.
16. **C2.** Aceitar o risco de duplicata no reenvio, ou mudar a regra.
17. **C13.** Mostrar o PDF só depois do download.
18. **D7.** Domínio para o HTTPS e preferência entre Caddy e nginx.
19. **D19.** Retenção de backups.

Confirmação de premissas usadas no design: P5 (reabertura de 24 horas), P5 e P25 (Atendimento curto), P14 (confirmações de leitura), P28 (proprietário do número).

Modo de operação recomendado para a primeira fase: rodar em teste, com telefone e Clientes de teste, até os itens 1 a 5 estarem resolvidos.
