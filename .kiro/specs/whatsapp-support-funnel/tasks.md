# Plano de Implementação: Funil de Atendimento pelo WhatsApp

Documentos de origem: `requirements.md` e `design.md`, desta mesma spec. Este plano não altera nenhum dos dois.

## Aviso de execução

Tarefas marcadas com [PROVISÓRIO], [AGUARDA APROVAÇÃO] ou [LABORATÓRIO] não podem ser executadas até o usuário confirmar. O commit de referência no wh-bot (D-G) nunca pode ser executado sem a permissão explícita do usuário.

Sub-tarefas com `*` são de teste opcional e não são implementadas pelo executor. As demais sub-tarefas devem ser implementadas.

## Legenda das tags

- [DECIDIDO PELO USUÁRIO: sem teto diário de envios] Não há mais limite diário de Mensagens de saída (P8). O volume é controlado pela operação humana. O intervalo mínimo de 3 segundos (P7) permanece.
- [PROVISÓRIO: D-B] Links enviados pelo Operador: proibidos na versão 1 (10.4). Padrão de link: http://, https://, www. (a confirmar).
- [PROVISÓRIO: D-C] Mídia do Cliente abre Atendimento: SIM. Qualquer mensagem de Cliente sem Atendimento aberto abre um, inclusive só PDF.
- [PROVISÓRIO: D-D] Mensagens offline entregues após reconexão: processar eventos `append` de Clientes, com a janela de 10 minutos do design 6.4 e a mesma deduplicação de `notify`. Teste real depois.
- [PROVISÓRIO: D-E] Duplicata após o prazo de 30 segundos: aceitar o caso raro.
- [PROVISÓRIO: D-F] Q6 é adiada e bloqueia produção (aviso com marcador "[A DEFINIR - Q6]"; recusa de iniciar em modo produção). Q9: 180 dias, provisório.
- [AGUARDA APROVAÇÃO: D-G] Commit de referência no wh-bot (design D8). Ação de git: NUNCA executar sem permissão explícita do usuário.
- [LABORATÓRIO: D22] Código de desconexão 403 como restrição. Teste em laboratório antes de confiar.

## Local do projeto

- Projeto: `/home/otbox/CoisasSimples/funil/`
- Módulos copiados do wh-bot: `/home/otbox/CoisasSimples/funil/vendor/wh-bot/src/`
- O repositório wh-bot não é alterado. A cópia dos módulos (tarefa 1.3) lê o wh-bot somente a partir do commit de referência aprovado em D-G.

## Ordem de execução

1. Preparação: nada.
2. Persistência: grupo 1.
3. Domínio do Atendimento: grupo 2.
4. Entrada de mensagens: grupos 2 e 3.
5. Gateway e Limitador: grupos 3 e 6.
6. Conector WhatsApp: grupo 1.
7. LGPD: grupos 2 e 4.
8. Reuso do wh-bot e composição: grupos 1 a 7.
9. Funções pessoais: grupos 4 e 8.
10. Acesso e administração: grupo 2.
11. Portal, tempo real e integração: todos os anteriores.
12. Verificação final: grupo 11.

Tarefas com [PROVISÓRIO], [LABORATÓRIO] ou [AGUARDA APROVAÇÃO] não devem ser executadas antes da confirmação do usuário.

## Observações sobre as fontes

1. **Citação do Requisito 5.6 na tag D22.** A tag [LABORATÓRIO: D22] citou o Requisito 5.6, que não existe em `requirements.md`. As cláusulas de restrição da conta são os Requisitos 13.7 e 12.3. Este plano usa 13.7 e 12.3.
2. **Design 6.6 e Requisito 10.6.** A seção 6.6 do design (retorno automático à Fila na desativação de um Operador) corresponde ao Requisito 10.6. Este plano cita os dois juntos. Nenhum deles foi alterado.
3. **Design 11.6 e Requisito 11.6.** A seção 11.6 do design trata da retenção do Registro_Auditoria (Q9). Ela não é o Requisito 11.6, que trata da consulta de auditoria. Este plano cita "design 11.6" para retenção e "Requisito 11.6" somente para consulta.
4. **Tabela `schema_versao`.** Essa tabela foi pedida para o grupo 2, mas não consta do modelo de dados da seção 4.2 do design. O design também não define suas colunas. A tarefa 2.3 propõe colunas mínimas (`versao` e `aplicada_em_ms`), a confirmar pelo usuário. Nenhum requisito ou propriedade depende dela diretamente.
5. Limite diário de envios removido por decisão do usuário (P8). A tag [PROVISÓRIO: D-A] foi substituída pela decisão.

## Grupo 1: Preparação, configuração e portas locais

- [x] 1. Preparação, configuração e portas locais
  - [x] 1.1 Criar a estrutura de pastas e o package.json de `funil/`
    - Requisito: 16.4 (uma única sessão Baileys para todas as funções).
    - Design: 1.2 (processo único), 3.3 (estrutura de pastas), 4.1 (better-sqlite3).
    - CP-*: nenhuma. Tarefa de estrutura.
    - Entradas: árvore de pastas da seção 3.3. Dependências de produção: better-sqlite3, fastify, @fastify/rate-limit. Dependência de desenvolvimento: fast-check.
    - Saídas: `funil/package.json` e as pastas `src/`, `test/` e `vendor/`, sem arquivos de código.
    - Aceite: `npm install` conclui sem erro no Node 20 e no Node 22 (a confirmar, design 4.1).

  - [x] 1.2 [AGUARDA APROVAÇÃO: D-G] Preparar a proposta de commit de referência no wh-bot
    - Requisito: nenhum requisito direto. Origem: design 3.2 (item 8) e 16.1 (D8).
    - Design: 3.2, item 8, e 16.1.
    - CP-*: nenhuma.
    - Entradas: estado de trabalho do wh-bot. Os arquivos das funções FEAT-001 a FEAT-003 ainda não têm commit (R-4).
    - Saídas: lista dos arquivos a incluir no commit, enviada ao usuário, com a decisão do usuário sobre incluir ou não FEAT-001 a FEAT-003.
    - Aceite: nenhuma ação de git é executada sem permissão explícita do usuário. Após a aprovação, o hash do commit é anotado nesta tarefa.

  - [x] 1.3 [AGUARDA APROVAÇÃO: D-G] Copiar os módulos reutilizados para `vendor/wh-bot/src/`
    - Requisito: 16.4 (o funil reutiliza os módulos sem criar outra conexão).
    - Design: 3.1 (linhas "Reutilizado"), 3.3.
    - CP-*: nenhuma.
    - Dependência: 1.2 aprovada pelo usuário.
    - Entradas: 16 arquivos marcados como Reutilizado na tabela 3.1: `config.js`, `logger.js`, `time.js`, `whatsapp/identity.js`, `ru/cardapio.js`, `ru/comandos.js`, `ai/intent.js`, `reminders/store.js`, `reminders/scheduler.js`, `google/auth.js`, `google/tasks.js`, `google/calendar.js`, `ics/fetch.js`, `ics/parse.js`, `ics/classify.js` e `ics/sync.js`. Não copiar `connection.js`, `outbox.js`, `router.js` nem `index.js`, porque são adaptados ou substituídos.
    - Saídas: 16 arquivos copiados sem alteração, com a mesma estrutura de pastas do wh-bot.
    - Aceite: comparação byte a byte com o commit de referência sem diferença alguma.

  - [x] 1.4 [PROVISÓRIO: D-D] [LABORATÓRIO: D22] [PROVISÓRIO: D-F] Criar o `funil.json` de exemplo com os valores padrão
    - Requisito: 13.4 (faixas de ajuste), 13.7 (códigos de restrição), 12.7 (janela de mensagens offline), 8.4 (tamanho do PDF), 14.1 (Aviso_Privacidade).
    - Design: 12.1 (tabela de chaves e padrões), 12.2.
    - CP-*: nenhuma. A validação é testada em 1.6.
    - Entradas: tabela 12.1 do design, sem a chave de limite diário (removida por decisão do usuário, P8), com os sete campos de topo: `intervaloEnvioSegundos` (3), `pdfTamanhoMaximoMB` (16), `codigosRestricao` ([403]), `janelaEventosOfflineMinutos` (10), `auditoriaRetencaoDias` (180), `aviso` (marcadores) e `portal` (porta 3000).
    - Saídas: `funil.json` de exemplo na raiz de `funil/` (local a confirmar). Os campos do aviso recebem `[A DEFINIR - Q6]`.
    - Aceite: o arquivo é JSON válido e contém exatamente as sete chaves de topo listadas em Entradas, com os padrões da tabela 12.1 e sem `limiteDiarioEnvios`.

  - [x] 1.5 [PROVISÓRIO: D-D] [PROVISÓRIO: D-F] Implementar o validador de `funil.json` em `src/config/funil-config.js`
    - Requisito: 13.4 (faixas), 13.9 (configuração inválida bloqueia envios).
    - Design: 12.2 (validação estrita e comportamento inválido), 3.3.
    - CP-*: CP-22 (parte de configuração), testada em 1.6.
    - Entradas: objeto lido de `funil.json`. Faixas da tabela 12.1, incluindo as faixas marcadas "a confirmar": janela offline de 1 a 60 minutos (D-D), auditoria de 30 a 1.095 dias (D-F, Q9) e PDF de 1 a 64 MB (P27).
    - Saídas: objeto `{ valido, config }` ou uma lista de erros. Cada erro cita a chave com problema. Erros cobertos: tipo errado, valor fora da faixa, chave ausente, chave desconhecida e arquivo ausente.
    - Aceite: cada caso de erro da seção 12.2 devolve um erro com a chave citada, sem lançar exceção não tratada.

  - [x] 1.6 Escrever teste de propriedade para a validação de configuração
    - **Property CP-22: Validação de texto e de configuração (parte de configuração)**
    - **Validates: Requisitos 13.4 e 13.9**
    - Entradas: geradores fast-check de valores inteiros e não inteiros, dentro e fora da faixa da seção 12.1, com no mínimo 100 execuções.
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-22: validação de configuração`.
    - Aceite: o teste aceita um valor se e somente se ele é inteiro e está na faixa.

  - [x] 1.7 [PROVISÓRIO: D-F] Implementar a guarda de produção do Aviso_Privacidade
    - Requisito: 14.1 (Aviso_Privacidade) e Q6 (bloqueio de produção).
    - Design: 2.3 (guarda de produção), 11.1 (conteúdo do Aviso).
    - CP-*: nenhuma.
    - Entradas: variável `FUNIL_AMBIENTE` e os campos `aviso.texto`, `aviso.canalDireitos` e `aviso.responsavel`.
    - Saídas: se `FUNIL_AMBIENTE=producao` e algum campo contém `[A DEFINIR`, o processo encerra antes de iniciar o Conector. A mensagem cita o campo e a Q6.
    - Aceite: a guarda é aplicada no código de inicialização, não só na documentação.
    - Ajuste confirmado pelo usuário: guarda fail-closed.

  - [x] 1.8 Escrever testes de exemplo para a guarda de produção
    - Casos: desenvolvimento com marcador (inicia), produção com marcador (recusa), produção sem marcador (inicia).
    - **Validates: Requisito 14.1 e Q6**
    - Entradas: três combinações de `FUNIL_AMBIENTE` e campos do aviso.
    - Saídas: testes com `node:test`.
    - Aceite: os três casos passam.

  - [x] 1.9 Carregar a configuração do ambiente sobre `loadConfig` do wh-bot
    - Requisito: nenhum requisito direto. Origem: design 2.3 (passo 1) e 12.1 (segredos no `.env`).
    - Design: 2.3, 4.5, 12.1.
    - CP-*: nenhuma.
    - Entradas: `.env` apontado pela unit do systemd (caminho a confirmar, design 16.2), `FUNIL_DATA_DIR`, `FUNIL_AMBIENTE` e as variáveis de Google e Gemini herdadas do wh-bot.
    - Saídas: objeto de configuração do funil, com caminhos de dados, ambiente, `ADMIN_NUMBER` e a configuração validada em 1.5.
    - Aceite: os valores do `.env` chegam ao objeto e o caminho do `.env` é o informado pela unit do systemd.

  - [x] 1.10 Manter o `scrub` de segredos somente nos logs
    - Requisito: nenhum requisito direto. Origem: design 3.2 (item 4), que corrige o `outbox.js` do wh-bot.
    - Design: 3.2, item 4, e 3.1 (`logger.js`).
    - CP-*: nenhuma.
    - Entradas: `logger.js` reutilizado e a lista de valores secretos (URL do ICS, chave do Gemini, tokens do Google).
    - Saídas: logger que troca segredos por `***` apenas nos registros de log. O texto enviado ao Cliente não passa pelo `scrub`.
    - Aceite: teste de exemplo em que o segredo sai como `***` no log e o texto de saída chega igual ao original.

  - [x] 1.11 Definir as portas locais: Portal em 127.0.0.1 na porta `portal.porta`
    - Requisito: 14.9 (conexão HTTPS ou WSS para dados pessoais; o Portal não fica exposto diretamente).
    - Design: 2.3 (passo 4), 12.1 (`portal.porta`), 16 (Caddy na frente).
    - CP-*: nenhuma. Comportamento fixo de rede, testado por exemplo em 1.12.
    - Entradas: `portal.porta` de `funil.json` (padrão 3000) e endereço fixo `127.0.0.1`.
    - Saídas: função que devolve o endereço de escuta, sempre `127.0.0.1`. Se a porta estiver ocupada, a função devolve um erro que cita a porta.
    - Aceite: o endereço de escuta nunca é `0.0.0.0` nem outro endereço público.

  - [x] 1.12 Escrever testes de exemplo das portas locais
    - Casos: endereço de escuta igual a `127.0.0.1`, porta ocupada gera erro com o número da porta.
    - **Validates: Requisito 14.9**
    - Entradas: porta livre e porta ocupada por um servidor de teste.
    - Saídas: testes com `node:test`.
    - Aceite: os dois casos passam.

  - [x] 1.13 Configurar o runner de testes e a marcação das propriedades
    - Requisito: nenhum requisito direto.
    - Design: 15.1 (`node:test`), 15.2 (fast-check e marcação `Feature: whatsapp-support-funnel, Property CP-n`).
    - CP-*: nenhuma.
    - Entradas: `package.json` de 1.1.
    - Saídas: script de testes que executa `node:test` sobre `test/`, com um teste de fumaça.
    - Aceite: o comando de testes roda e reporta o teste de fumaça como aprovado.

  - [x] 1.14 Checkpoint - Ensure all tests pass, ask the user if questions arise.

- [x] 2. Persistência

  - [x] 2.1 Abrir o banco SQLite com os PRAGMAs do design
    - Requisito: 14.4 e 14.5 (exclusão real: `secure_delete`).
    - Design: 4.1 (SQLite em WAL, better-sqlite3), 4.2 (bloco de PRAGMAs), 5.1.
    - CP-*: nenhuma diretamente. Os PRAGMAs são verificados em 2.14.
    - Entradas: caminho do banco dentro de `FUNIL_DATA_DIR` (nome do arquivo a definir).
    - Saídas: conexão better-sqlite3 com `journal_mode = WAL`, `foreign_keys = ON`, `secure_delete = ON` e `busy_timeout = 5000`.
    - Aceite: as consultas aos PRAGMAs devolvem `wal`, `1`, `1` e `5000`.

  - [x] 2.2 Criar o helper de transação com `BEGIN IMMEDIATE` e ROLLBACK completo
    - Requisito: 11.7 (ação não aplicada quando a auditoria não é gravada).
    - Design: 5.1 (`db.transaction(fn).immediate()`, nenhum `await` dentro da transação).
    - CP-*: CP-10 (base). A propriedade completa é testada quando as ações de Operador existirem.
    - Entradas: função síncrona `fn` que recebe a conexão.
    - Saídas: helper que abre a transação com `BEGIN IMMEDIATE`, faz COMMIT se `fn` concluir e ROLLBACK inteiro se `fn` lançar erro. O helper recusa `fn` que devolva uma Promise.
    - Aceite: teste de exemplo em que um erro após duas inserções não deixa nenhuma linha gravada.

  - [x] 2.3 Criar a tabela `schema_versao` e a aplicação de migrações
    - Requisito: nenhum requisito direto. Origem: design 2.3 (passo 2, aplicar migrações).
    - Design: 2.3, 3.3 (`persistencia/db.js` e `migracoes/`). Ver a observação 4.
    - CP-*: nenhuma.
    - Entradas: pasta `persistencia/migracoes/` com arquivos numerados (por exemplo `001-inicial.sql`).
    - Saídas: tabela `schema_versao` com colunas propostas `versao INTEGER PRIMARY KEY` e `aplicada_em_ms INTEGER NOT NULL` (a confirmar). Cada migração roda em uma transação junto com o registro da versão. Migração já aplicada é pulada.
    - Aceite: aplicar as migrações duas vezes não altera o banco. Falha no meio de uma migração reverte a migração e não registra a versão.

  - [x] 2.4 Criar a migração `001-inicial.sql` com as tabelas de configuração, operador e sessão
    - Requisito: 10.2 (401 sem sessão válida), 10.3 (expiração de sessão), 10.5 (desativação de Operador); P11 (30 minutos sem atividade).
    - Design: 4.2 (`configuracao`, `operador`, `sessao`, índice `ix_sessao_ativa`), 9.3 (hash de senha em scrypt).
    - CP-*: CP-23 (base). A propriedade completa é testada no grupo do Portal.
    - Entradas: trechos SQL da seção 4.2 para `configuracao`, `operador`, `sessao` e o índice parcial `ix_sessao_ativa`.
    - Saídas: as três tabelas com CHECKs e padrões da seção 4.2, e o índice parcial.
    - Aceite: `sqlite_master` lista as três tabelas e o índice.

  - [x] 2.5 Criar as tabelas `cliente` e `atendimento`, com CHECKs e índices de Atendimento aberto e Fila
    - Requisito: 1.4 (no máximo um Atendimento não encerrado por Cliente), 1.1 a 1.3 (criação e anexação), 2.1 (entrada na Fila); P1.
    - Design: 4.2 (`cliente`, `atendimento`, `ux_atendimento_aberto`, `ix_atendimento_fila`, `ix_atendimento_operador`, `ix_atendimento_encerrado`), 6.2.
    - CP-*: CP-1 (base do índice único). A propriedade é testada em 2.12.
    - Entradas: trechos SQL da seção 4.2. Os CHECKs cobrem: estado entre os quatro valores; Operador obrigatório em Em atendimento e Aguardando cliente; `fila_seq` e `entrou_fila_em_ms` obrigatórios em Aguardando; `encerrado_em_ms` obrigatório só em Encerrado.
    - Saídas: as duas tabelas e os índices, incluindo o índice único parcial `ux_atendimento_aberto`.
    - Aceite: dois Atendimentos abertos para o mesmo Cliente são recusados pelo índice. Um Atendimento em Aguardando sem `fila_seq` é recusado pelo CHECK.

  - [x] 2.6 Criar a tabela `mensagem` com CHECKs de direção e de status e a deduplicação por (chat_jid, whatsapp_id)
    - Requisito: 1.5 (descarte de duplicata); 8.2 (PDF com metadados); 4.11 (ordem de Status_Entrega); P26 (PDF e links do Cliente).
    - Design: 4.2 (`mensagem`, `ix_mensagem_atendimento`, `ix_mensagem_pdf`), 6.3 (tipos de mensagem).
    - CP-*: CP-12 (base do `UNIQUE`). A propriedade é testada em 2.13.
    - Entradas: trecho SQL da seção 4.2. O CHECK exige `status_entrega` somente em mensagens de saída. O `UNIQUE (chat_jid, whatsapp_id)` vale para entradas.
    - Saídas: tabela `mensagem` com os tipos `texto`, `pdf`, `midia`, `documento`, `outro` e `aviso`, e seus índices.
    - Aceite: um segundo registro com o mesmo par (chat, id) é recusado. Uma mensagem de entrada com `status_entrega` é recusada pelo CHECK.

  - [x] 2.7 Criar as tabelas `fila_saida`, `tentativa_envio`, `limitador_estado` e `envio_diario`
    - Requisito: 4.1 e 4.3 (Fila_Saida e destino), 4.7 (tentativas), 13.1 (intervalo entre envios), 13.5 (contagem diária para o Portal); P7, P8, P9.
    - Design: 4.2 (`fila_saida`, `tentativa_envio`, `limitador_estado`, `envio_diario`), 7.2 (ordem e elegibilidade).
    - CP-*: CP-16 (base da coluna `ordem UNIQUE`) e CP-6 (revisada): contagem diária sem limite. O contador de envios do dia civil corresponde às tentativas registradas no dia, e nenhum envio é recusado por causa do contador.
    - Entradas: trechos SQL da seção 4.2.
    - Saídas: as quatro tabelas. `limitador_estado` aceita somente `id = 1`. `envio_diario` usa a chave `AAAA-MM-DD` no fuso America/Sao_Paulo e é só um contador para o relatório diário, sem teto.
    - Aceite: `fila_saida` recusa dois itens com a mesma `ordem`. `limitador_estado` recusa `id = 2`.

  - [x] 2.8 Criar as tabelas `solicitacao_titular` e `arquivo_pendente_exclusao`
    - Requisito: 14.5 (eliminação em até 15 dias corridos), 14.6 (exportação), 14.8 (repetição de exclusão que falha); P10, P21.
    - Design: 4.2 (`solicitacao_titular`, `arquivo_pendente_exclusao`), 11.4 (eliminação), 11.5 (exportação).
    - CP-*: CP-19 (base) e CP-21 (base). Ambas são testadas nos grupos de LGPD.
    - Entradas: trechos SQL da seção 4.2. Os CHECKs cobrem os tipos `eliminacao` e `acesso` e os estados `pendente`, `concluida` e `exclusao_pendente`.
    - Saídas: as duas tabelas com seus CHECKs.
    - Aceite: um tipo fora de `eliminacao` e `acesso` é recusado pelo CHECK.

  - [x] 2.9 [PROVISÓRIO: D-F] Criar a tabela `registro_auditoria` e seus índices, sem chave estrangeira para Atendimento e Mensagem
    - Requisito: 11.1 (ações de Operador), 11.2 (acesso a dados pessoais), 11.3 (mudanças automáticas de estado), 11.4 (eliminação não deixa número ou nome na auditoria).
    - Design: 4.2 (`registro_auditoria`, `ix_auditoria_atendimento`), 5.5 (auditoria na mesma transação), 11.6 (retenção do registro, Q9, provisório).
    - CP-*: CP-8 (base) e CP-19 (base).
    - Entradas: trecho SQL da seção 4.2, com a lista de ações permitidas e o CHECK `(origem = 'operador') = (operador_id IS NOT NULL)`.
    - Saídas: tabela sem chave estrangeira em `atendimento_id` e `mensagem_id`, para que o registro sobreviva à retenção (Q9).
    - Aceite: origem `operador` sem `operador_id` é recusada. Um `atendimento_id` inexistente é aceito.

  - [x] 2.10 Inserir as linhas iniciais das tabelas de controle
    - Requisito: 2.2 (ordem da Fila) e 13.1 (ponto de partida do intervalo entre envios).
    - Design: 4.2 (`sequencia` com `fila` e `numero_atendimento`; `limitador_estado` com `id = 1`).
    - CP-*: CP-13 (base) e CP-5 (base).
    - Entradas: nomes de sequência `fila` e `numero_atendimento` com valor 0. Linha `limitador_estado` com `id = 1` e `envios_liberados = 1`.
    - Saídas: duas linhas em `sequencia` e uma linha em `limitador_estado`.
    - Aceite: a inserção usa `INSERT OR IGNORE`, então reaplicar a migração não duplica nenhuma linha.

  - [x] 2.11 Criar a função de contador monotônico para `fila` e `numero_atendimento`
    - Requisito: 2.1 e 2.2 (ordem da Fila pelo contador, não pelo relógio).
    - Design: 4.2 ("Ordem da Fila" nos pontos de atenção do modelo).
    - CP-*: CP-13 (base).
    - Entradas: nome da sequência, dentro de uma transação de 2.2.
    - Saídas: função que incrementa o valor e devolve o novo número. Um valor não é reutilizado nem repetido.
    - Aceite: chamadas sucessivas devolvem valores estritamente crescentes.

  - [x] 2.12 Escrever teste de propriedade para CP-1 sobre o índice de Atendimento aberto
    - **Property CP-1: Atendimento aberto único por Cliente**
    - **Validates: Requisitos 1.4, 1.1 a 1.3, 7.4 e 7.6**
    - Entradas: sequências geradas de inserções e atualizações de `atendimento` no banco SQLite temporário real, com tentativas de abrir um segundo Atendimento para o mesmo Cliente. A versão completa, com ações de Operador, fica no grupo de domínio.
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-1: Atendimento aberto único por Cliente`.
    - Aceite: no mínimo 100 execuções. Após cada passo, nenhum Cliente tem mais de um Atendimento fora de Encerrado.

  - [x] 2.13 Escrever teste de propriedade para CP-12 sobre a deduplicação
    - **Property CP-12: Deduplicação por identificador do WhatsApp**
    - **Validates: Requisito 1.5**
    - Entradas: sequências de inserções de mensagens de entrada com repetições do mesmo par (chat, id). A versão completa, com Atendimento e Mensagem já gravados, fica no grupo de entrada.
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-12: Deduplicação por identificador do WhatsApp`.
    - Aceite: no mínimo 100 execuções. Cada par (chat, id) gera no máximo uma linha.

  - [x] 2.14 Escrever testes de exemplo para os PRAGMAs e os CHECKs
    - Casos: cada PRAGMA da tarefa 2.1; um exemplo positivo e um negativo para os CHECKs de `atendimento`, `mensagem`, `fila_saida`, `limitador_estado`, `solicitacao_titular` e `registro_auditoria`.
    - **Validates: Requisitos 1.4, 14.4 e 14.5**
    - Entradas: banco temporário com as migrações aplicadas.
    - Saídas: testes com `node:test`, em `test/persistencia/`.
    - Aceite: todos os casos passam.

  - [x] 2.15 Implementar o backup diário do banco com `db.backup()`
    - Requisito: nenhum requisito direto. Origem: design 16.5 (backup diário às 02:30).
    - Design: 16.5, 4.1 (`db.backup()` online).
    - CP-*: nenhuma.
    - Entradas: horário de 02:30 no fuso America/Sao_Paulo, pasta `FUNIL_DATA_DIR/backups/`. A chamada é feita pelo agendador, que é tratado em outro grupo.
    - Saídas: arquivo de backup com data no nome, gerado sem parar o processo.
    - Aceite: o backup gerado passa em `PRAGMA integrity_check` e é aberto sem erro.

  - [x] 2.16 Escrever testes de exemplo do backup
    - Casos: `integrity_check` retorna `ok`; o backup contém as mesmas linhas do banco de origem; a restauração em banco temporário funciona.
    - **Validates: nenhum requisito direto (design 16.5)**
    - Nota: a restauração no servidor real é teste operacional manual (design 15.6) e não faz parte desta tarefa.
    - Entradas: banco temporário com dados de exemplo.
    - Saídas: testes com `node:test`.
    - Aceite: os três casos passam.

  - [x] 2.17 Checkpoint - Ensure all tests pass, ask the user if questions arise.

## Grupo 3: Domínio do Atendimento

- [ ] 3. Domínio do Atendimento
  - [x] 3.1 Criar a tabela TRANSICOES e a função `proximaTransicao` em `src/dominio/transicoes.js`
    - Requisito: 5.1, 5.4 e 10.6 (duas linhas incluídas pelo Requisito 10.6, ver Entradas).
    - Design: 5.4 e 18 (item C5).
    - CP-*: CP-3 (base, propriedade em 3.15).
    - Entradas: as 12 linhas da tabela do Requisito 5, com `de`, `para`, `papel` e `gatilho`, incluindo a criação (`de: null`, gatilho `mensagem_cliente_sem_atendimento`). Mais 2 linhas que não constam da tabela do Requisito 5, incluídas pelo Requisito 10.6 (C5): `em_atendimento` para `aguardando` e `aguardando_cliente` para `aguardando`, ambas com papel `funil` e gatilho `operador_desativado`. Essas duas linhas devem ter o comentário "incluída pelo Requisito 10.6". O comentário do design 5.4 cita "Requisito 6.6", mas a referência correta é 10.6.
    - Saídas: constante `TRANSICOES` com 14 linhas e função `proximaTransicao(de, para, gatilho)`, que devolve a linha correspondente ou um erro. Um par fora da lista devolve erro, sem exceção não tratada.
    - Aceite: a lista tem 14 linhas, sendo 12 do Requisito 5 e 2 do Requisito 10.6. Um par fora da lista é recusado.

  - [x] 3.2 Escrever testes de exemplo da tabela de transições
    - Requisito: 5.4.
    - Design: 15.1 (tabela TRANSICOES).
    - CP-*: nenhuma. Teste de exemplo, não de propriedade.
    - Entradas: um caso positivo e um negativo por linha de TRANSICOES, mais pares vizinhos (por exemplo, `aguardando` para `em_atendimento` sem o gatilho `assumir`).
    - Saídas: testes com `node:test` em `test/dominio/transicoes.test.js`.
    - Aceite: todos os casos passam.

  - [x] 3.3 Implementar o registro de auditoria dentro da transação
    - Requisito: 11.1, 11.2, 11.3, 11.4 e 11.7.
    - Design: 5.5, 4.2 (tabela `registro_auditoria` e seus CHECKs).
    - CP-*: CP-8 (base, propriedade em 3.16) e CP-10 (base, propriedade em 3.17).
    - Entradas: conexão da transação aberta pelo helper de 2.2, `origem` (`operador` ou `funil`), `operador_id` (obrigatório só quando a origem é operador), `acao` (um dos valores do CHECK), `atendimento_id`, `mensagem_id`, `estado_novo` e `ocorrido_em_ms`.
    - Saídas: função `registrarAuditoria(tx, dados)` que faz um INSERT e propaga qualquer erro, para que a transação chamadora faça ROLLBACK. O registro nunca recebe conteúdo de Mensagem, número ou nome do Cliente.
    - Aceite: origem `funil` com `operador_id` preenchido é recusada pelo CHECK. Ação de Operador sem `operador_id` é recusada. Erro de INSERT é propagado.

  - [x] 3.4 Implementar o aplicador de transição com condição de estado e de responsável
    - Requisito: 5.1, 5.4 e 11.7.
    - Design: 5.1 (BEGIN IMMEDIATE e ROLLBACK), 5.3 (padrão de UPDATE com condição), 5.4 (uso de proximaTransicao).
    - CP-*: CP-3 (base, propriedade em 3.15) e CP-9 (base, propriedade em 3.29).
    - Entradas: id do Atendimento, `de` esperado, `para`, gatilho, responsável esperado (opcional), `agora` e a ação de auditoria a gravar.
    - Saídas: função `aplicarTransicao(tx, ...)`. Ela (1) valida a linha com `proximaTransicao`, (2) faz UPDATE com `WHERE id = :id AND estado = :de` e, quando informado, `AND operador_id = :op`, (3) se nenhuma linha mudou, lança erro de recusa com o estado e o responsável atuais, e (4) grava a auditoria pelo 3.3 na mesma transação. Ajusta os campos exigidos pelos CHECKs de `atendimento`: `operador_id` nulo em Aguardando e em Encerrado, `fila_seq` e `entrou_fila_em_ms` somente em Aguardando, `encerrado_em_ms` somente em Encerrado.
    - Aceite: transição fora da tabela não altera nenhuma linha. UPDATE sem linha casada gera erro com o estado atual. Erro na auditoria desfaz o UPDATE.

  - [x] 3.5 Implementar assumir com atribuição atômica
    - Requisito: 2.3, 2.4, 2.5 e P2. O pedido deve responder em até 1 segundo (2.3).
    - Design: 5.2 (SQL com condição de estado), 5.3.
    - CP-*: CP-2 (propriedade em 3.6).
    - Entradas: id do Atendimento e id do Operador solicitante.
    - Saídas: função `assumir(id, operadorId, agora)`. Em uma transação, confere se o Operador existe e está ativo, aplica o 3.4 com `de = aguardando`, `para = em_atendimento` e o novo responsável, e grava auditoria `assumir` com origem operador. Se a condição falhar, devolve recusa com o estado e o nome do responsável atual (2.4 e 2.5), sem nova atribuição e sem registro.
    - Aceite: Operador inativo é recusado. Pedido sobre Atendimento fora de Aguardando devolve estado e nome do responsável. Sucesso deixa o Atendimento em `em_atendimento`, com o Operador, e com `fila_seq` e `entrou_fila_em_ms` nulos.

  - [x] 3.6 Escrever teste de propriedade para CP-2 sobre atribuição concorrente
    - Requisito: 2.3, 2.4 e 2.5.
    - Design: 14 (CP-2) e 15.2 (intercalação de passos).
    - CP-*: **Property CP-2: Atribuição única sob concorrência**
    - Entradas: geradores de dois ou mais pedidos concorrentes de Operadores ativos sobre um Atendimento em Aguardando, em banco SQLite temporário com as migrações aplicadas. A transação é síncrona, então a concorrência é simulada pela ordem em que cada pedido entra na transação, com intercalação dos passos fora dela.
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-2: Atribuição única sob concorrência`.
    - Aceite: no mínimo 100 execuções. Em todas, um pedido vence, o responsável final é o vencedor e existe exatamente um registro `assumir`.

  - [x] 3.7 Implementar transferir entre Operadores
    - Requisito: 6.1, 6.2 e 6.4.
    - Design: 5.3 (condição de responsável e de estado; destinatário ativo e diferente do atual).
    - CP-*: CP-9 (base, propriedade em 3.29) e CP-8 (base, propriedade em 3.16).
    - Entradas: id do Atendimento, Operador solicitante e Operador destinatário.
    - Saídas: função `transferir(id, solicitanteId, destinoId, agora)`. Recusa, sem auditoria, quando o solicitante não é o responsável, quando o estado não é Em atendimento ou Aguardando cliente, e quando o destinatário está inativo ou é o próprio responsável. Se aceita, troca o responsável pelo 3.4, mantém o estado e grava auditoria `transferir` com origem operador.
    - Aceite: transferência válida troca o responsável e mantém o estado. Cada recusa deixa linhas e auditoria iguais às anteriores.

  - [x] 3.8 Implementar devolver à Fila
    - Requisito: 6.3, 2.1, 2.2 e P2.
    - Design: 5.3 (novo `fila_seq` pela sequência `fila`), 4.2.
    - CP-*: CP-13 (propriedade em 3.19) e CP-8 (base, propriedade em 3.16).
    - Entradas: id do Atendimento, Operador solicitante (deve ser o responsável) e `agora`.
    - Saídas: função `devolverAFila(id, solicitanteId, agora)`. Recusa quem não é responsável e estados fora de Em atendimento ou Aguardando cliente. Se aceita: `operador_id` nulo, estado Aguardando, `fila_seq` novo do contador `fila` (2.11), `entrou_fila_em_ms = agora` e auditoria `devolver_fila` com origem operador.
    - Aceite: o Atendimento devolvido ocupa a última posição da Fila. Recusas não alteram nada.

  - [x] 3.9 Implementar a devolução automática na desativação de Operador
    - Requisito: 10.6, 10.5 e 11.3.
    - Design: 9.4 (passo 3), 5.4 (duas linhas incluídas pelo Requisito 10.6) e 18 (item C5).
    - CP-*: CP-3 (base, propriedade em 3.15).
    - Entradas: id do Operador desativado, `agora` e a transação aberta pela desativação (9.4).
    - Saídas: função `devolverAtendimentosDoOperador(tx, operadorId, agora)`. Para cada Atendimento em Em atendimento ou Aguardando cliente cujo responsável é esse Operador, aplica o 3.4 com gatilho `operador_desativado` e papel `funil`, e grava auditoria `devolver_fila` com origem `funil` e `operador_id` nulo. Encerrados e Atendimentos de outros Operadores não mudam.
    - Aceite: depois da função, nenhum Atendimento não encerrado tem o Operador desativado. Cada devolvido entra na Fila com novo `fila_seq`. A reativação posterior não devolve Atendimentos (9.4).

  - [x] 3.10 Implementar encerrar
    - Requisito: 7.1, 7.2 e P6.
    - Design: 5.3 (linhas de encerramento a partir de Aguardando, Em atendimento e Aguardando cliente).
    - CP-*: CP-8 (base, propriedade em 3.16) e CP-9 (base, propriedade em 3.29).
    - Entradas: id do Atendimento, Operador solicitante e `agora`.
    - Saídas: função `encerrar(id, solicitanteId, agora)`. Se o estado é Aguardando, qualquer Operador ativo pode encerrar. Se é Em atendimento ou Aguardando cliente, só o responsável pode. O UPDATE grava `estado = 'encerrado'`, `encerrado_em_ms = agora`, e zera `fila_seq`, `entrou_fila_em_ms` e `operador_id`, porque o CHECK exige `operador_id` nulo em Encerrado. O Operador que encerrou fica registrado na auditoria `encerrar`. Depois, chama o 3.11.
    - Aceite: encerrar Aguardando remove o Atendimento da Fila. Encerrar Em atendimento por quem não é responsável é recusado. A auditoria guarda o Operador que encerrou.

  - [x] 3.11 Retirar da Fila_Saida as mensagens pendentes ao encerrar
    - Requisito: 7.7 (com R4.7 e R13.6 como origem).
    - Design: 5.3 (efeito de encerramento), 7.5 (confirmação tardia) e 18 (item C15).
    - CP-*: nenhuma propriedade. Testes de exemplo em 3.12.
    - Entradas: id do Atendimento sendo encerrado, dentro da mesma transação do 3.10. Mensagens de saída com `status_entrega = 'pendente'` e os itens de `fila_saida` desse Atendimento.
    - Saídas: função `cancelarPendentesDoAtendimento(tx, atendimentoId, agora)`. Remove de `fila_saida` os itens sem envio em andamento (`em_envio = 0`) e grava `status_entrega = 'falhou'` com `motivo_falha = 'Atendimento encerrado antes do envio'`. Item com `em_envio = 1` permanece até o resultado da tentativa. Se o resultado for confirmado, a mensagem fica `enviada`, porque o fato prevalece (C15). Se for recusado, vira `falhou` sem nova tentativa. O registro desse resultado é do Gateway, em grupo posterior.
    - Aceite: após o commit, nenhum item sem envio em andamento do Atendimento permanece na Fila_Saida. O item em envio não é removido antes do resultado.

  - [x] 3.12 Escrever testes de exemplo para o encerramento com mensagens pendentes
    - Requisito: 7.7.
    - Design: 5.3 e 7.5.
    - CP-*: nenhuma.
    - Entradas: Atendimento com duas mensagens pendentes, uma com item sem envio e outra com item em envio. Casos: sem item em envio; item em envio com resultado confirmado; item em envio com resultado recusado. O resultado é simulado diretamente no banco.
    - Saídas: testes com `node:test` em `test/dominio/encerramento.test.js`.
    - Aceite: os três casos passam.

  - [x] 3.13 Implementar reabrir em até 24 horas
    - Requisito: 7.4, 7.5, 7.6 e P5 (a confirmar pelo usuário).
    - Design: 5.3 (condição de 86 400 000 ms e tradução do erro do índice único).
    - CP-*: CP-14 (propriedade em 3.14) e CP-1 (base, índice `ux_atendimento_aberto`).
    - Entradas: id do Atendimento encerrado, Operador solicitante ativo e `agora`.
    - Saídas: função `reabrir(id, solicitanteId, agora)`. Em uma transação, UPDATE com `estado = 'encerrado' AND encerrado_em_ms >= :agora - 86400000`. Se o UPDATE não casa, recusa com o aviso de prazo vencido (7.5), que informa que a próxima Mensagem criará um novo Atendimento. Se o índice único recusa porque o Cliente tem outro Atendimento aberto, traduz para o aviso do 7.6, sem gravar nada. Se aceita, grava `estado = 'aguardando'`, `operador_id` nulo, `fila_seq` novo do contador `fila`, `entrou_fila_em_ms = agora`, `encerrado_em_ms` nulo e auditoria `reabrir` com origem operador. O histórico de Mensagens permanece.
    - Aceite: reabertura com exatamente 86 400 000 ms é aceita. Com 1 ms a mais, é recusada. Com outro Atendimento aberto, é recusada com aviso e sem alteração.

  - [x] 3.14 Escrever teste de propriedade para CP-14 sobre reabertura
    - Requisito: 7.4, 7.5 e 7.6.
    - Design: 14 (CP-14) e 15.2 (relógio falso).
    - CP-*: **Property CP-14: Reabertura só em 24 horas e sem outro aberto**
    - Entradas: pares gerados de instante de encerramento e instante de reabertura, com casos de borda em 86 400 000 ms e 86 400 001 ms, e cenários com e sem outro Atendimento aberto do Cliente. O relógio é falso e controlado pelo teste.
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-14: Reabertura só em 24 horas e sem outro aberto`.
    - Aceite: no mínimo 100 execuções. A reabertura tem sucesso se e somente se a diferença é de até 86 400 000 ms e o Cliente não tem outro Atendimento aberto.

  - [x] 3.15 Escrever teste de propriedade para CP-3 sobre transições só pela tabela
    - Requisito: 5.1, 5.4 e 10.6.
    - Design: 14 (CP-3) e 5.4.
    - CP-*: **Property CP-3: Transições só pela tabela**
    - Entradas: sequências geradas de ações (assumir, transferir, devolver, encerrar, reabrir, mensagem de saída, mensagem de Cliente e desativação de Operador), aplicadas a um banco SQLite temporário.
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-3: Transições só pela tabela`.
    - Aceite: no mínimo 100 execuções. Após cada passo, toda mudança de estado gravada corresponde a uma linha de TRANSICOES, e toda ação recusada deixa estado e responsável iguais aos anteriores.

  - [x] 3.16 Escrever teste de propriedade para CP-8 sobre o registro de ações
    - Requisito: 11.1, 2.3, 6.3, 7.1, 7.2 e 7.4.
    - Design: 14 (CP-8) e 5.5.
    - CP-*: **Property CP-8: Ação do Operador gera um registro**
    - Entradas: sequências de ações bem-sucedidas de assumir, transferir, devolver, encerrar e reabrir.
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-8: Ação do Operador gera um registro`.
    - Aceite: no mínimo 100 execuções. Existe exatamente um registro por ação, com o Operador, o nome da ação, o Atendimento e o instante, com diferença de até 1 segundo.

  - [x] 3.17 Escrever teste de propriedade para CP-10 sobre atomicidade da auditoria
    - Requisito: 11.2 e 11.7.
    - Design: 14 (CP-10), 5.1 e 5.5.
    - CP-*: **Property CP-10: Falha de auditoria é atômica**
    - Entradas: sequências de ações de Operador e de envio de resposta, com falha injetada no INSERT de auditoria em um ponto escolhido pelo gerador. O teste compara snapshots de estado, responsável, Mensagens e `fila_saida` antes e depois.
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-10: Falha de auditoria é atômica`.
    - Aceite: no mínimo 100 execuções. Após qualquer falha de auditoria, nenhuma alteração de estado, atribuição, Mensagem ou item da Fila_Saida permanece.

  - [x] 3.18 Implementar a listagem da Fila em ordem de entrada
    - Requisito: 2.1 e 2.2.
    - Design: 4.2 (índice `ix_atendimento_fila`) e 17 (D27).
    - CP-*: CP-13 (propriedade em 3.19).
    - Entradas: conexão do banco.
    - Saídas: função `listarFila()` que devolve todos os Atendimentos em Aguardando, ordenados por `fila_seq` crescente, com número de exibição, nome informado e `entrou_fila_em_ms`. Não há limite de página.
    - Aceite: a ordem segue `fila_seq`, nunca o relógio. Nenhum Atendimento é omitido.

  - [x] 3.19 Escrever teste de propriedade para CP-13 sobre a Fila
    - Requisito: 2.1, 2.2, 6.3, 7.4 e 15.3.
    - Design: 14 (CP-13).
    - CP-*: **Property CP-13: Fila em ordem de entrada e sem omissões**
    - Entradas: sequências geradas de criações, devoluções, reaberturas e assumidas, em banco SQLite temporário.
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-13: Fila em ordem de entrada e sem omissões`.
    - Aceite: no mínimo 100 execuções. A lista da Fila é exatamente o conjunto de Atendimentos em Aguardando, ordenado por `fila_seq` crescente.

  - [x] 3.20 [PROVISÓRIO: D-C] Abrir Atendimento a partir de mensagem de Cliente de qualquer tipo
    - Requisito: 1.1, 1.3, 1.7, 8.2 e 8.5. A transição sem Atendimento aberto para Aguardando segue a linha de 5.4.
    - Design: 6.2, 6.3 (mídia abre Atendimento), 5.5 (auditoria de origem funil), 17 (D14) e 18 (item C4).
    - CP-*: CP-1 (base, índice `ux_atendimento_aberto`, testado em 2.12).
    - Entradas: id do Cliente, tipo da Mensagem (texto, pdf, midia, documento ou outro), `agora`. Só é chamada quando o Cliente não tem Atendimento não encerrado.
    - Saídas: função `abrirAtendimento(tx, clienteId, agora)`. Cria o Atendimento em Aguardando, com `numero_exibicao` da sequência `numero_atendimento`, `fila_seq` da sequência `fila` e `entrou_fila_em_ms = agora`. Grava auditoria `criar_atendimento` com origem funil e `operador_id` nulo. O tipo da Mensagem não impede a abertura.
    - Aceite: Mensagem só de PDF, imagem ou outra mídia abre Atendimento. A criação gera exatamente um registro de auditoria com origem funil. O novo Atendimento aparece na Fila.

  - [x] 3.21 Mudar para Em atendimento com a nova mensagem do Cliente
    - Requisito: 5.3, 5.5 e 11.3. PDF e mídia também disparam a transição (8.2 e 8.5).
    - Design: 5.4 (linha de Cliente em Aguardando cliente), 5.5.
    - CP-*: nenhuma. Coberto por CP-3 (3.15).
    - Entradas: id do Atendimento, tipo da Mensagem e `agora`.
    - Saídas: função `registrarMensagemDeCliente(tx, atendimentoId, agora)`. Se o estado é Aguardando cliente, aplica o 3.4 para Em atendimento com gatilho `mensagem_cliente`, mantém o responsável e grava auditoria `mudanca_estado` com origem funil e `estado_novo`. Nos demais estados não muda nada. Não é chamada para Encerrado, porque nesse caso a Mensagem cria um novo Atendimento (4.8).
    - Aceite: texto, link, PDF e mídia causam a mesma transição. O responsável não muda. Em Aguardando e Em atendimento não há mudança nem auditoria.

  - [ ] 3.22 [PROVISÓRIO: D-B] Validar o texto da resposta e isolar a regra de link
    - Requisito: 4.1, 4.12, 8.6, P16 e P26. A regra de link do Operador conflita entre 8.6 e 10.4 (C18) e não foi decidida.
    - Design: 3.3 (`texto.js`), 7.1 (passo 1) e 18 (item C18).
    - CP-*: CP-22 (parte de texto). A propriedade fica para o grupo que implementa o envio pelo Portal.
    - Entradas: texto digitado pelo Operador. Padrão provisório de link: `http://`, `https://` e `www.` (a confirmar, D-B).
    - Saídas: `src/dominio/texto.js` com `validarTexto(texto)`, que remove espaços nas bordas e recusa texto vazio ou com mais de 4.096 caracteres, informando o motivo. Função separada `contemLink(texto)` que aplica o padrão provisório. A proibição de links (10.4) não é aplicada aqui. Quando o usuário decidir D-B, a mudança fica restrita a esta função de validação.
    - Aceite: texto de 1 a 4.096 caracteres é aceito após remover as bordas. Vazio e acima do limite são recusados com motivo. `contemLink` reconhece os três padrões.

  - [x] 3.23 Escrever testes de exemplo para a validação de texto
    - Requisito: 4.1 e 4.12.
    - Design: 15.1 (validação de texto).
    - CP-*: nenhuma.
    - Entradas: texto vazio, só espaços, 1 caractere, 4.096 caracteres, 4.097 caracteres, texto com link e texto sem link.
    - Saídas: testes com `node:test` em `test/dominio/texto.test.js`.
    - Aceite: todos os casos passam.

  - [x] 3.24 Registrar mensagem de saída com verificação de estado e de responsável
    - Requisito: 4.1, 4.9, 5.2, 11.2 e 11.3. As recusas de 4.9 e 7.3 valem antes de qualquer gravação.
    - Design: 7.1 (passos 3 a 8), 5.2 (primeira resposta) e 5.5.
    - CP-*: CP-15 (propriedade em 3.28), CP-4 (base: destino copiado de `cliente.jid_contato`, propriedade no grupo de envio) e CP-10 (base, propriedade em 3.17).
    - Entradas: id do Atendimento, Operador solicitante, texto já validado (3.22) e `agora`.
    - Saídas: função `registrarSaida(id, solicitanteId, texto, agora)`. Em uma transação com BEGIN IMMEDIATE, relê o Atendimento e exige que o solicitante seja o responsável e que o estado seja Em atendimento ou Aguardando cliente. Grava a Mensagem de saída (`direcao = saida`, `tipo = texto`, `status_entrega = pendente`, `operador_id`) e o item em `fila_saida` (`ordem` da sequência `fila`, `destino_jid` copiado de `cliente.jid_contato`, `politica = padrao`, `proxima_em_ms = agora`, `em_envio = 0`). Se o estado era Em atendimento, aplica o 3.4 para Aguardando cliente, com auditoria `mudanca_estado`. Grava auditoria `registrar_mensagem_saida`. Se algum passo falha, nada é gravado.
    - Aceite: envio válido resulta em Mensagem pendente e item na Fila_Saida. Em atendimento passa para Aguardando cliente. Aguardando cliente permanece assim. Recusa não grava nada.

  - [ ] 3.25 Reenviar mensagem com Status_Entrega falhou
    - Requisito: 4.8, 4.9 e 7.3.
    - Design: 7.4 (reenvio pelo Operador) e 5.6.
    - CP-*: CP-15 (propriedade em 3.28) e CP-9 (propriedade em 3.29), como bases.
    - Entradas: id da Mensagem, Operador solicitante e estado do Atendimento. O design não define auditoria para o reenvio, então esta tarefa não grava auditoria até o usuário decidir (ponto a confirmar).
    - Saídas: função `reenviarMensagem(mensagemId, solicitanteId, agora)`. Aceita só Mensagem de saída com `status_entrega = 'falhou'`, em Atendimento Em atendimento ou Aguardando cliente, pedida pelo responsável. Grava `status_entrega = 'pendente'`, zera `motivo_falha` e cria novo item em `fila_saida` com `ordem` nova, `tentativas = 0` e `proxima_em_ms = agora`.
    - Aceite: o reenvio entra no fim da Fila_Saida. Atendimento Encerrado recusa com erro. Pedido de quem não é responsável é recusado.

  - [ ] 3.26 Aplicar o Status_Entrega monotônico
    - Requisito: 4.4, 4.5, 4.6 e 4.11 (P14 para o status lida).
    - Design: 5.6 (SQL com postos da ordem). O mapeamento dos eventos do Baileys (7.6) fica para o grupo do Conector.
    - CP-*: CP-7 (propriedade em 3.27).
    - Entradas: id da Mensagem de saída e novo status (`enviada`, `entregue` ou `lida`).
    - Saídas: função `aplicarStatusEntrega(mensagemId, novoStatus)`, que executa o UPDATE do design 5.6 e devolve se a linha mudou. Não grava auditoria, porque não é ação de Operador.
    - Aceite: status igual ou menor não altera a linha (4.11). Evento para Mensagem `falhou` não altera (C3). Avanço válido altera a linha.

  - [ ] 3.27 Escrever teste de propriedade para CP-7 sobre status monotônico
    - Requisito: 4.4, 4.5, 4.6 e 4.11.
    - Design: 14 (CP-7) e 5.6.
    - CP-*: **Property CP-7: Status de entrega monotônico**
    - Entradas: sequências geradas de eventos de status (enviada, entregue e lida, em ordem qualquer, com repetições), aplicadas a Mensagens de saída. Reenvios pelo 3.25 entram na sequência como única exceção.
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-7: Status de entrega monotônico`.
    - Aceite: no mínimo 100 execuções. O status final é o maior posto entre os eventos aceitos, e nenhum evento faz o status retroceder, exceto o reenvio de falhou para pendente.

  - [ ] 3.28 Escrever teste de propriedade para CP-15 sobre envio permitido
    - Requisito: 4.1, 4.9, 7.3 e 13.6.
    - Design: 14 (CP-15) e 7.1.
    - CP-*: **Property CP-15: Envio só de Atendimento em estado permitido, pelo responsável**
    - Entradas: pedidos de envio gerados com Operador responsável ou não, em cada estado do Atendimento, com textos válidos.
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-15: Envio só de Atendimento em estado permitido, pelo responsável`.
    - Aceite: no mínimo 100 execuções. O envio é aceito se e somente se o solicitante é o responsável e o estado é Em atendimento ou Aguardando cliente. Pedido recusado não grava Mensagem nem item de Fila_Saida.

  - [ ] 3.29 Escrever teste de propriedade para CP-9 sobre recusas sem efeito
    - Requisito: 2.5, 4.9, 6.2, 6.4 e 7.3.
    - Design: 14 (CP-9).
    - CP-*: **Property CP-9: Recusa não grava nada**
    - Entradas: sequências geradas de ações recusadas: assumir fora de Aguardando, transferir para Operador inativo ou para o próprio responsável, ação por quem não é responsável, envio fora de estado, reenvio em Encerrado e reabertura recusada. O teste compara snapshots de estado, responsável, Mensagens, Fila_Saida e auditoria antes e depois.
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-9: Recusa não grava nada`.
    - Aceite: no mínimo 100 execuções. Em toda recusa, os snapshots antes e depois são iguais.

  - [ ] 3.30 Checkpoint - Ensure all tests pass, ask the user if questions arise.

## Grupo 4: Entrada de mensagens

- [ ] 4. Entrada de mensagens
  - [ ] 4.1 Implementar os passos 0a a 0c da ordem de decisão
    - Requisito: 1.6, 12.7 e 16.1.
    - Design: 6.1 (passos 0a, 0b e 0c) e 6.4.
    - CP-*: nenhuma.
    - Entradas: evento `messages.upsert` do Conector. Os passos 0a (eco do próprio número, fora do chat do Administrador, pelo `fromMe`) e 0b (tipo sem conteúdo: protocolo, reação, distribuição de chave) são decididos antes de qualquer consulta ao banco. O passo 0c descarta evento `append` que não é recente (6.4).
    - Saídas: módulo `src/entrada/roteador.js`, com função de decisão que devolve o destino: descartar, seguir para o passo 1, ou seguir para a classificação. Usa `isSelfChat` e `isAdminMessage` de `identity.js`.
    - Aceite: eco e tipo sem conteúdo são descartados sem consulta ao banco. Evento `append` antigo é descartado sem tratamento.

  - [ ] 4.2 Implementar o passo 1: deduplicação por (chat_jid, whatsapp_id)
    - Requisito: 1.5.
    - Design: 6.1 (passo 1), 4.2 (`UNIQUE (chat_jid, whatsapp_id)`) e 17 (D28).
    - CP-*: CP-12 (propriedade em 4.7).
    - Entradas: `chat_jid` e `whatsapp_id` do evento.
    - Saídas: consulta somente de leitura. Se a Mensagem já existe, o roteador descarta o evento sem alterar nada.
    - Aceite: duplicata não cria Mensagem, Atendimento nem alteração. A consulta não grava nada.

  - [ ] 4.3 Implementar o passo 2: filtro de grupo, transmissão, newsletter e status
    - Requisito: 1.6.
    - Design: 6.1 (passo 2) e 3.1 (`isIgnoredChat` reutilizado).
    - CP-*: nenhuma. Coberto por CP-11 (4.6) para a ausência de gravação.
    - Entradas: JID do chat do evento (`@g.us`, `@broadcast`, `@newsletter`).
    - Saídas: descarte sem criação de nada, usando `isIgnoredChat` do wh-bot.
    - Aceite: mensagem de grupo, lista de transmissão, newsletter e atualização de status são descartadas sem criar Mensagem nem Atendimento.

  - [ ] 4.4 Implementar o passo 3: encaminhar mensagens do Administrador às funções pessoais
    - Requisito: 16.1 e 16.4. A sessão Baileys é única. Este grupo não abre conexão e recebe o evento do Conector.
    - Design: 6.1 (passo 3), 3.1 (`isAdminMessage`), 3.3 (`src/pessoal/roteamento.js`).
    - CP-*: CP-11 (propriedade em 4.6).
    - Entradas: evento cujo remetente é o Administrador (P28).
    - Saídas: entrega ao roteamento pessoal, adaptado do ramo do Administrador em `router.js`. Não grava nada no funil.
    - Aceite: a mensagem do Administrador chega às funções pessoais e não gera Atendimento, Mensagem, Fila_Saida nem auditoria.

  - [ ] 4.5 Implementar o passo 4: responder /ru de qualquer remetente sem gravar nada
    - Requisito: 16.2.
    - Design: 6.1 (passo 4) e 3.1 (`parseRuCommand` e `responderRu` reutilizados).
    - CP-*: CP-11 (propriedade em 4.6).
    - Entradas: texto do evento que começa com `/ru`, de qualquer remetente.
    - Saídas: chamada a `responderRu` do módulo RU reutilizado. Nenhuma gravação no funil.
    - Aceite: /ru não cria, altera nem registra Atendimento, Mensagem, Fila nem auditoria. O passo 1 é apenas leitura e não grava nada para /ru.

  - [ ] 4.6 Escrever teste de propriedade para CP-11 sobre mensagens pessoais e /ru
    - Requisito: 16.1, 16.2 e 16.3.
    - Design: 14 (CP-11).
    - CP-*: **Property CP-11: Mensagens pessoais e /ru não criam nada no funil**
    - Entradas: sequências geradas de mensagens do Administrador, textos iniciados por /ru de qualquer remetente e operações das funções pessoais (com as funções pessoais substituídas por dublês).
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-11: Mensagens pessoais e /ru não criam nada no funil`.
    - Aceite: no mínimo 100 execuções. Os números de linhas de `atendimento`, `mensagem`, `fila_saida` e `registro_auditoria` não mudam.

  - [ ] 4.7 Escrever teste de propriedade para CP-12 no nível de domínio
    - Requisito: 1.5.
    - Design: 14 (CP-12) e 6.1.
    - CP-*: **Property CP-12: Deduplicação por identificador do WhatsApp**
    - Entradas: sequências de eventos de entrada com repetições do mesmo (chat, id), em que o Atendimento e a Mensagem já estão gravados pelo roteador.
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-12: Deduplicação por identificador do WhatsApp`.
    - Aceite: no mínimo 100 execuções. Cada par (chat, id) gera no máximo uma Mensagem. As repetições não alteram estado, responsável, `fila_seq`, conteúdo nem `criada_em_ms` do Atendimento e da Mensagem já gravados.

  - [ ] 4.8 Criar ou anexar Atendimento a partir da mensagem do Cliente (passo 5)
    - Requisito: 1.1, 1.2, 1.3, 1.4, 1.7 e 16.3.
    - Design: 6.2 (tabela de situações), 6.5 (sequência), 5.1 (transação curta, sem `await`).
    - CP-*: CP-1 (no nível de domínio). Não há propriedade de domínio para CP-1 nesta lista. O invariante de banco está testado em 2.12.
    - Entradas: evento de Cliente que passou pelos passos 0 a 4. Cria a linha de `cliente` na primeira mensagem, com UUID interno, `jid_contato` e `tipo_contato` (`telefone` quando o número vier, D26).
    - Saídas: em uma transação `BEGIN IMMEDIATE`, o roteador decide: sem Atendimento não encerrado, ou último Atendimento encerrado, chama `abrirAtendimento` (3.20). Atendimento em Aguardando ou Em atendimento: só anexa a Mensagem. Atendimento em Aguardando cliente: anexa e chama `registrarMensagemDeCliente` (3.21). Grava a Mensagem de entrada com `chat_jid` e `whatsapp_id`. Publicação no barramento fica para o grupo do Portal.
    - Aceite: dois eventos do mesmo Cliente não geram dois Atendimentos abertos. Mensagem de Cliente com Atendimento encerrado há mais de 24 horas cria um novo Atendimento (1.3).

  - [ ] 4.9 [PROVISÓRIO: D-C] Classificar o tipo da mensagem e abrir Atendimento para mídia
    - Requisito: 8.2, 8.5 e 16.3.
    - Design: 6.3 (tabela de tipos), 17 (D14) e 18 (item C4).
    - CP-*: nenhuma. Coberto pela propriedade CP-20 em 4.14 para PDF.
    - Entradas: mensagem recebida do Baileys. `conversation` e `extendedTextMessage` viram `texto`. `documentMessage` vira `pdf` ou `documento`. `imageMessage`, `audioMessage`, `videoMessage` e `stickerMessage` viram `midia`. `contactMessage`, `locationMessage` e enquetes viram `outro`.
    - Saídas: função `classificarMensagem(msg)` que devolve `tipo` e `tipo_detalhe`. Todo tipo que passou pelo passo 0b segue para o fluxo do Atendimento, inclusive PDF, documento, mídia e `outro`.
    - Aceite: Mensagem só de mídia abre Atendimento (3.20). Tipos do passo 0b não chegam a esta função.

  - [ ] 4.10 Registrar só o tipo para PDF acima do limite, documento que não é PDF e mídia
    - Requisito: 8.4 e 8.5.
    - Design: 6.3 (linhas de `documento` e `midia`).
    - CP-*: CP-20 (propriedade em 4.14).
    - Entradas: mensagem classificada como `documento`, `midia` ou `outro`, ou `pdf` acima do limite de `pdfTamanhoMaximoMB`.
    - Saídas: registro com o tipo e `tipo_detalhe` (por exemplo `imagem`, `audio`, `video`, `figurinha`, `pdf_acima_do_limite`). Sem conteúdo, sem legenda e sem nome de arquivo. Não baixa o arquivo. A indicação "conteúdo de mídia não disponível nesta versão" fica para o Portal.
    - Aceite: nenhum arquivo é baixado para esses tipos. O registro não tem conteúdo.

  - [ ] 4.11 Validar o PDF antes e depois do download
    - Requisito: 8.2, 8.4 e P27 (padrão de 16 MB, a confirmar).
    - Design: 6.3 (verificação do PDF), 17 (D16, a confirmar) e 12.1 (`pdfTamanhoMaximoMB`).
    - CP-*: CP-20 (propriedade em 4.14).
    - Entradas: `fileLength` e `mimetype` declarados, antes do download. Depois do download, os bytes do arquivo.
    - Saídas: função `validarPdf(metadados, bytes)`. Antes do download, recusa tamanho acima do limite ou mimetype diferente de `application/pdf`. Depois, recusa conteúdo que não começa com `%PDF-`. Recusa vira classificação `documento`, e o arquivo temporário é apagado.
    - Aceite: PDF válido passa. Os três casos de recusa resultam em registro só pelo tipo.

  - [ ] 4.12 Armazenar PDF em disco com as regras do design 4.3
    - Requisito: 8.2 e 8.7.
    - Design: 4.3 (caminho, permissões e nomes), 5.7 (temporário, fsync e rename) e 3.3 (`src/arquivos/pdfs.js`).
    - CP-*: nenhuma. Coberto por CP-20 (4.14), que exige que nenhum arquivo definitivo seja gravado para entradas inválidas.
    - Entradas: bytes validados, `mensagem_id` e ano da criação.
    - Saídas: função `gravarPdf(mensagemId, bytes, ano)` que grava em `FUNIL_DATA_DIR/pdfs/AAAA/<mensagem_id>.pdf`. Usa o id da Mensagem no nome, sem nome de Cliente nem nome original. Cria diretórios com `chmod` 0700, porque o `mode` do `mkdir` sofre efeito do umask. Grava em arquivo temporário, faz fsync e renomeia. O arquivo final fica com 0600. Retorna o caminho relativo.
    - Aceite: o caminho não contém nome de Cliente nem nome original. As permissões são 0700 nos diretórios e 0600 nos arquivos.

  - [ ] 4.13 Montar o fluxo do PDF: metadados, download, armazenamento e estado final
    - Requisito: 8.2, 8.3 (exibição fica para o Portal), 15.2 (gravação dos metadados em até 2 segundos, sem contar os bytes).
    - Design: 5.7 (ordem das operações), 6.3, 13 (falha de download, registro `indisponivel`) e 4.3.
    - CP-*: nenhuma. Coberto por CP-20 (4.14) e pelo teste de exemplo 4.15.
    - Entradas: mensagem `pdf` aceita pelo 4.11 e pelo 4.10.
    - Saídas: (1) grava a Mensagem na transação de 4.8, com `pdf_estado = 'pendente_download'`, `pdf_nome` e `pdf_bytes` como metadados. (2) Depois do commit, baixa o arquivo fora de transação. (3) Valida e grava com 4.11 e 4.12. (4) Em outra transação, grava `pdf_estado = 'disponivel'`, `pdf_caminho` e `pdf_bytes`. Se o download falha, grava `indisponivel` com `pdf_motivo`. Na partida, registros em `pendente_download` com mais de 5 minutos viram `indisponivel`.
    - Aceite: o registro do PDF existe antes do download. Falha de download deixa a Mensagem visível como `indisponivel`, sem derrubar o processo.

  - [ ] 4.14 Escrever teste de propriedade para CP-20 sobre PDF inválido
    - Requisito: 8.2 e 8.4.
    - Design: 14 (CP-20) e 6.3.
    - CP-*: **Property CP-20: PDF inválido não gera arquivo**
    - Entradas: documentos gerados com tamanho acima do limite, mimetype diferente de PDF ou conteúdo sem cabeçalho `%PDF-`, em diretório temporário de PDFs.
    - Saídas: teste marcado com `// Feature: whatsapp-support-funnel, Property CP-20: PDF inválido não gera arquivo`.
    - Aceite: no mínimo 100 execuções. Nenhum arquivo definitivo é gravado no diretório de PDFs, e a Mensagem guarda somente o tipo.

  - [ ] 4.15 Escrever testes de exemplo para o fluxo do PDF
    - Requisito: 8.2 e 8.4.
    - Design: 6.3 e 5.7.
    - CP-*: nenhuma.
    - Entradas: PDF válido com cabeçalho `%PDF-`; mimetype `application/pdf` sem cabeçalho; PDF acima do limite, sem download; falha de download, com registro `indisponivel`.
    - Saídas: testes com `node:test` em `test/entrada/pdf.test.js`.
    - Aceite: os quatro casos passam.

  - [ ] 4.16 [PROVISÓRIO: D-B] Tratar link do Cliente como texto
    - Requisito: 8.1 e P26.
    - Design: 6.3 (`conversation` e `extendedTextMessage` são texto, incluindo link) e 17 (D-B está no escopo do Operador, ver 3.22).
    - CP-*: nenhuma.
    - Entradas: texto do Cliente que contém URL. Padrão provisório de detecção: `http://`, `https://` e `www.` (a confirmar).
    - Saídas: a Mensagem é registrada como `tipo = texto`, com o conteúdo original. A função `contemLink` de 3.22 é reaproveitada para marcar o link no Portal. A proibição de links do Operador (D-B, 10.4) é tratada em 3.22, não aqui.
    - Aceite: link do Cliente é gravado como texto comum, sem transformação. A detecção reconhece os três padrões.

  - [ ] 4.17 [PROVISÓRIO: D-D] Processar eventos `append` de Clientes dentro da janela de 10 minutos
    - Requisito: 12.7 e 1.5.
    - Design: 6.4, 17 (D15), 12.1 (`janelaEventosOfflineMinutos`) e 3.2 (item 2).
    - CP-*: nenhuma. Usa a deduplicação de 4.2.
    - Entradas: evento `append` de Cliente, com timestamp da mensagem em segundos Unix, convertido para milissegundos. Janela de `janelaEventosOfflineMinutos` (padrão 10, de 1 a 60 minutos, a confirmar).
    - Saídas: processa o evento como `notify` se o timestamp está dentro da janela e a Mensagem ainda não existe. Descarta os demais. Eventos `append` do Administrador não entram nesta regra. O Baileys não expõe a flag de offline, então a regra por timestamp é aproximação. O teste real está em 15.5.
    - Aceite: `append` recente e não gravado segue o fluxo normal. `append` fora da janela é descartado. `append` repetido não cria duplicata.

  - [ ] 4.18 [PROVISÓRIO: D-F] Enviar o Aviso_Privacidade no primeiro contato
    - Requisito: 14.1 e P20 (envio em até 60 segundos, uma vez por Cliente). Este item é o gatilho LGPD do primeiro contato.
    - Design: 11.1 (gatilho e conteúdo), 6.2 (criação com Aviso na mesma transação), 7.2 (prioridade do Aviso) e 17 (D13).
    - CP-*: CP-24 (uma vez por Cliente, base; propriedade no grupo de envio).
    - Entradas: Cliente com `aviso_estado = 'nao_enviado'` e sem nenhuma Mensagem gravada. Texto de `funil.json` (`aviso.texto`, `aviso.canalDireitos`, `aviso.responsavel`). Os valores com o marcador `[A DEFINIR - Q6]` bloqueiam produção pela guarda de 1.7.
    - Saídas: na transação de criação de 4.8, grava uma Mensagem `tipo = aviso`, `direcao = saida`, `status_entrega = pendente`, vinculada ao primeiro Atendimento, e um item em `fila_saida` com `politica = aviso` e `destino_jid` do Cliente. Marca `cliente.aviso_estado = 'em_envio'`. O Aviso não muda o estado do Atendimento e não tem Operador responsável.
    - Aceite: o Aviso entra na Fila_Saida na mesma transação da criação. Cliente que já tem Mensagens não recebe Aviso. O Aviso não é enfileirado duas vezes para o mesmo Cliente.

  - [ ] 4.19 Checkpoint - Ensure all tests pass, ask the user if questions arise.

## Grupo 5: Gateway de envio e Limitador

- [ ] 5. Gateway de envio e Limitador

  - [ ] 5.1 Despachar a Fila_Saida em ordem, por Cliente
    - Requisito: 12.6, 4.1 e 4.3.
    - Design: 7.2 (ordem e elegibilidade) e 7.3 (laço de despacho), em `src/envio/gateway.js`.
    - CP-*: CP-16 (propriedade, obrigatória).
    - Entradas: itens da Fila_Saida com `ordem`, `destino_jid`, `em_envio` e `proxima_em_ms`, com pausas e reconexões simuladas. O teste cobre só itens `padrao`, porque a prioridade do Aviso (7.2) conflita com CP-16.
    - Saídas: função `proximoElegivel(agora)`, que aplica a elegibilidade de 7.2 e devolve o menor `ordem`. Teste marcado com `// Feature: whatsapp-support-funnel, Property CP-16: Ordem de envio por Cliente e pela Fila_Saida`.
    - Aceite: no mínimo 100 execuções. As tentativas para o mesmo destino seguem a ordem crescente. `node --test test/envio/despacho.test.js` passa.

  - [ ] 5.2 Aplicar o intervalo mínimo entre inícios de tentativa
    - Requisito: 13.1 e 13.4 (intervalo de 3 a 3.600 segundos), com P7.
    - Design: 7.3 (regra R1) e 4.2 (`limitador_estado.ultimo_inicio_ms`), em `src/envio/limitador.js`.
    - CP-*: CP-5 (propriedade, obrigatória).
    - Entradas: intervalo configurado entre 3 e 3.600 segundos, sequências de inícios de tentativa (retentativas incluídas) e relógio falso.
    - Saídas: função `podeIniciar(agora)`, que devolve permitido ou a espera em milissegundos. Teste marcado com `// Feature: whatsapp-support-funnel, Property CP-5: Intervalo mínimo entre tentativas`.
    - Aceite: no mínimo 100 execuções. Duas tentativas consecutivas começam com diferença de pelo menos o intervalo configurado.

  - [ ] 5.3 [DECIDIDO PELO USUÁRIO: sem teto diário de envios] Contar as tentativas do dia para o relatório, sem limite
    - Requisito: 13.2 e 13.5 (P8). A contagem inclui retentativas (4.7) e reenvios (4.8).
    - Design: 7.3 (regra R2) e 4.2 (`envio_diario`), em `src/envio/limitador.js`.
    - CP-*: CP-6 revisada (propriedade, obrigatória).
    - Entradas: sequências de tentativas, retentativas e reenvios, incluindo instantes perto da meia-noite de America/Sao_Paulo.
    - Saídas: incremento de `envio_diario.tentativas` na transação de início de tentativa (5.8). Nenhuma função recusa envio por causa do contador. Teste marcado com `// Feature: whatsapp-support-funnel, Property CP-6: Contagem diária sem limite`.
    - Aceite: no mínimo 100 execuções. O contador do dia civil é igual às tentativas registradas no dia, e nenhum envio é recusado.

  - [ ] 5.4 [LABORATÓRIO: D22] Pausar envios por código de restrição e liberar só pelo Administrador
    - Requisito: 13.7 e 13.10, com 12.4 (sem falha e sem tentativa durante a pausa).
    - Design: 7.3 (regra R4), 7.7 (pausas e liberação), 2.4 (lista de códigos) e 9.2 (liberação na área de administração).
    - CP-*: CP-17 (propriedade, obrigatória).
    - Entradas: períodos fora de conectada; código recebido que está em `codigosRestricao` (padrão [403], parte marcada com LABORATÓRIO D22); configuração inválida; pedido de liberação por um Operador comum e por um Administrador.
    - Saídas: `limitador_estado` com `envios_liberados = 0`, `restricao_motivo` e `restricao_em_ms`. A liberação grava `envios_liberados = 1` com auditoria (7.7), e só o Administrador pode fazê-la. Teste marcado com `// Feature: whatsapp-support-funnel, Property CP-17: Pausas não mudam status nem contam tentativa`.
    - Aceite: no mínimo 100 execuções. Durante uma pausa, nenhuma tentativa começa, nenhum item vira falhou e nenhuma tentativa é gravada. O pedido de liberação de um Operador comum é recusado.

  - [ ] 5.5 [PROVISÓRIO: D-E] Aplicar a política de tentativas: 30 segundos, até 3 retentativas e intervalos crescentes
    - Requisito: 4.7 (P9, P17, P18), 4.8 (o reenvio zera a contagem) e 14.7 (política do Aviso, P20).
    - Design: 7.4 (situações, política padrão D11 e política do Aviso) e 12.1 (constante de 30 segundos).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: resultados simulados do Conector em sequências de 1 a 4 tentativas: erro, silêncio por 30 segundos e confirmação. Política padrão e política `aviso`.
    - Saídas: função `decidirAposTentativa(politica, tentativa, resultado)`, que devolve retentativa com espera (no padrão, 3, 15 e 60 segundos; no `aviso`, 5 minutos fixos) ou falhou com o motivo. Silêncio de 30 segundos conta como recusada.
    - Aceite: os testes de `test/envio/tentativas.test.js` passam. A primeira repetição espera pelo menos 3 segundos. No padrão, cada espera é maior que a anterior. A quarta falha termina em falhou com motivo. O reenvio de 4.8 reinicia a contagem.

  - [ ] 5.6 [PROVISÓRIO: D-E] Registrar o resultado de cada tentativa
    - Requisito: 4.4 e 4.7 (motivo da falha e confirmação tardia tratada como envio).
    - Design: 7.5 (confirmação tardia), 4.2 (`tentativa_envio`) e 5.7 (gravação antes e depois da chamada).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: resultados possíveis `confirmada`, `recusada`, `sem_confirmacao`, `confirmacao_tardia` e `interrompida`. Confirmação que chega depois dos 30 segundos. O caso em que a próxima tentativa já está em andamento não é definido no design e precisa de decisão antes deste item.
    - Saídas: linha de `tentativa_envio` com `resultado`, `encerrada_em_ms` e `motivo`. A confirmação tardia troca `sem_confirmacao` por `confirmacao_tardia`, marca a mensagem como enviada e remove a retentativa agendada, sem nova tentativa. Se a mensagem já estiver falhou, o status não muda e o caso vai para o log.
    - Aceite: os testes de `test/envio/resultados.test.js` passam. Confirmação tardia de mensagem pendente vira enviada sem nova tentativa. Confirmação tardia de mensagem falhou mantém falhou e gera registro em log.

  - [ ] 5.7 Gravar o Status_Entrega a partir dos eventos de envio
    - Requisito: 4.4, 4.5, 4.6 e 4.11 (P14 para o status lida).
    - Design: 7.6 (eventos de status) e 5.6 (SQL monotônico, implementado em 3.26).
    - CP-*: nenhuma. A propriedade de monotonicidade (CP-7) já está em 3.27.
    - Entradas: eventos `messages.update` com `destino_jid`, `key.id` e status, mapeados por `mapearStatus` (6.7).
    - Saídas: chama o aplicador de 3.26 com o status alvo. PLAYED não altera nada, ERROR vai para o log, e um id desconhecido é ignorado.
    - Aceite: os testes de `test/envio/status.test.js` passam. SERVER_ACK grava enviada, DELIVERY_ACK grava entregue, READ grava lida, e um evento para mensagem falhou não altera a linha.

  - [ ] 5.8 Ordenar a gravação em torno da chamada ao WhatsApp e recuperar tentativas após queda
    - Requisito: 4.7 (tentativas registradas) e 4.4 (status muda só após confirmação).
    - Design: 5.7 (operações fora do banco), 2.3 (passo 3 da partida) e 7.5 (reinício).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: início de tentativa gravado sem resultado, simulando queda; chamadas simuladas com sucesso, com erro e sem resposta em 30 segundos.
    - Saídas: transação curta de início (contagem, `ultimo_inicio_ms`, `em_envio = 1`), depois a chamada fora de transação, e por fim transação curta com o resultado. Na partida, itens com `em_envio = 1` viram `interrompida`, contam como falha e seguem a política de 5.5.
    - Aceite: os testes de `test/envio/recuperacao.test.js`, com banco temporário, passam. Nenhuma transação fica aberta durante a chamada, e após a simulação de queda a tentativa vira `interrompida`.

  - [ ] 5.9 Checkpoint - Ensure all tests pass, ask the user if questions arise.

## Grupo 6: Conector WhatsApp

- [ ] 6. Conector WhatsApp

  - [ ] 6.1 Expor os três estados da Sessao_WhatsApp por callback
    - Requisito: 12.1, 12.2 e 12.3.
    - Design: 2.4 (diagrama de estados), 3.1 (`connection.js`, adaptado) e 3.2 (item 6).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: eventos `connection.update` do Baileys. Estado inicial reconectando (2.3, passo 6).
    - Saídas: `src/whatsapp/conexao.js` chama `aoMudarEstado({ estado, desde_ms })` com conectada, desconectada ou reconectando. O bloqueio suspeito é um indicador separado, não um quarto estado.
    - Aceite: com `ConexaoFalsa` (15.3), cada transição do diagrama 2.4 emite o estado correto, e nenhum outro valor é emitido. `node --test test/whatsapp/estados.test.js` passa.

  - [ ] 6.2 [LABORATÓRIO: D22] Tratar os códigos de desconexão da tabela do design
    - Requisito: 12.3 e 13.7.
    - Design: 2.4 (tabela de códigos) e 12.1 (`codigosRestricao`, padrão [403]).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: códigos 408, 428, 500, 503, 515, 401, 403, 411 e 440. O tratamento de 500 depende de confirmar se exige novo pareamento (a confirmar, 2.4).
    - Saídas: função `tratarDesconexao(codigo, codigosRestricao)`, que devolve um de quatro tratamentos: recuperável com backoff (408, 428, 503); recuperável e imediata (515); desconectada sem reconexão automática (500, 401, 411, 440); desconectada com bloqueio suspeito (403 ou qualquer código de `codigosRestricao`).
    - Aceite: o teste de exemplo com os nove códigos devolve o tratamento da tabela. O tratamento de 403 só é confiado depois do teste de laboratório (15.5, item 6).

  - [ ] 6.3 Aplicar o backoff de reconexão
    - Requisito: 12.1 e 12.5 (envios pendentes enquanto reconectando).
    - Design: 2.4 (backoff de 2 a 60 segundos).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: sequência de quedas recuperáveis com relógio falso, um código 515 e uma conexão confirmada.
    - Saídas: atrasos de 2, 4, 8, 16, 32 e 60 segundos, com teto de 60. O código 515 reconecta sem atraso. O atraso volta a 2 segundos só depois de uma conexão confirmada.
    - Aceite: o teste de exemplo confirma a sequência 2, 4, 8, 16, 32, 60, 60 e o reinício após conexão confirmada.

  - [ ] 6.4 Trocar a saída do processo por estado e alerta na desconexão
    - Requisito: 12.3 e 12.8 (alerta após 300 segundos, P23).
    - Design: 3.2 (item 5), 2.4 e 8 (alertas e contador de 300 segundos).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: código 401 (pareamento necessário) e código 440 (sessão substituída).
    - Saídas: nenhuma chamada a `process.exit`. O estado vira desconectada com `desde_ms`, instante usado pelo contador de 300 segundos da seção 8. O Portal recebe a mudança pelo callback de 6.1 e exibe o alerta.
    - Aceite: o teste de exemplo, com spy, confirma zero chamadas a `process.exit`, e o processo segue ativo com estado desconectada.

  - [ ] 6.5 Garantir uma única sessão Baileys
    - Requisito: 16.4.
    - Design: 3.2 (item 7) e 1.2.
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: duas chamadas para iniciar o Conector.
    - Saídas: a segunda chamada não cria socket. `conexao.js` é o único módulo que cria a sessão Baileys do funil.
    - Aceite: o teste de exemplo com `ConexaoFalsa` registra um único socket criado depois de duas chamadas. A desativação do `wh-bot.service` fica na implantação (seção 16).

  - [ ] 6.6 [PROVISÓRIO: D-D] Encaminhar eventos `append` ao Roteador
    - Requisito: 12.7 e 1.5 (deduplicação).
    - Design: 6.4 (regra da janela), 3.2 (item 2) e 3.1 (filtro de `append` em `connection.js`).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: eventos `messages.upsert` do tipo `append` e do tipo `notify`.
    - Saídas: o Conector entrega os dois tipos ao Roteador, com o tipo informado e sem descartar nada. A janela de `janelaEventosOfflineMinutos` e a deduplicação ficam no passo 0c (4.1) e em 4.17, para existir uma só regra.
    - Aceite: o teste de exemplo confirma que os dois tipos chegam ao Roteador. O teste com telefone real está em 15.5 (item 5).

  - [ ] 6.7 Mapear tipos de mensagem e status do Baileys para os tipos do domínio
    - Requisito: 1.1, 8.1, 8.2, 8.4 e 8.5 (tipos); 4.4, 4.5 e 4.6 (status).
    - Design: 6.3 (tabela de tipos), 7.6 (tabela de status) e 3.3 (`src/whatsapp/eventos.js`).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: uma mensagem de cada tipo da tabela 6.3, com PDF dentro e acima de `pdfTamanhoMaximoMB`; status SERVER_ACK, DELIVERY_ACK, READ, PLAYED e ERROR.
    - Saídas: `mapearTipo(mensagem, limitePdf)` devolve `{ tipo, tipo_detalhe }` ou `descartar`. `mapearStatus(status)` devolve o status alvo ou `null`. A função `mapearStatus` é usada por 5.7.
    - Aceite: o teste de exemplo de `test/whatsapp/eventos.test.js` cobre uma linha de cada tabela e passa.

  - [ ] 6.8 Tratar contato sem telefone conhecido (LID)
    - Requisito: 4.3 e 1.1.
    - Design: 18 (item C11), 17 (D26, a confirmar) e 4.2 (`cliente.tipo_contato`).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: mensagem de contato com `@lid` e `remoteJidAlt` ou `senderPn` preenchido; a mesma mensagem sem nenhum dos dois.
    - Saídas: com telefone, `jid_contato` em `@s.whatsapp.net` e `tipo_contato = telefone`. Sem telefone, `jid_contato` em `@lid` e `tipo_contato = lid`.
    - Aceite: o teste de exemplo nos dois casos passa. Que o envio a um `@lid` funciona não é verificado por teste automatizado (15.5, item 7).

  - [ ] 6.9 Iniciar e desligar o Conector na ordem do design
    - Requisito: nenhum requisito direto (design 2.3).
    - Design: 2.3 (passo 6 da partida e desligamento por SIGTERM) e 5.7.
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: SIGTERM com envio em andamento que termina em 2 segundos; SIGTERM com envio que não termina.
    - Saídas: `desligar()` espera até 30 segundos o envio em andamento, fecha o socket e devolve o controle ao servidor. A recusa de escritas no Portal (HTTP 503) fica no grupo do Portal, e o `TimeoutStopSec=40` fica na implantação.
    - Aceite: no envio de 2 segundos, `desligar()` espera e fecha. Sem término, encerra em até 30 segundos e deixa a tentativa sem resultado, que vira `interrompida` na partida (5.8).

  - [ ] 6.10 Checkpoint - Ensure all tests pass, ask the user if questions arise.

## Grupo 7: LGPD (Aviso, acesso, retenção, eliminação e exportação)

- [ ] 7. LGPD (Aviso, acesso, retenção, eliminação e exportação)

  - [ ] 7.1 [PROVISÓRIO: D-F] Enviar o Aviso_Privacidade uma vez por Cliente, em até 60 segundos, com nova tentativa em caso de falha
    - Requisito: 14.1, 14.7 e P20.
    - Design: 11.1 (gatilho, prazo e falha), 7.4 (política do Aviso) e 2.3 (guarda de produção, tarefa 1.7).
    - CP-*: CP-24 (propriedade obrigatória: no máximo um Aviso enfileirado por Cliente existente).
    - Entradas: Cliente sem Mensagens e com `aviso_estado = 'nao_enviado'`; falhas de entrega do Aviso.
    - Saídas: nova tentativa 5 minutos após cada falha, até 3 tentativas; `aviso_estado = falhou` e erro no Portal após a última falha.
    - Aceite: CP-24 passa com no mínimo 100 execuções. Com o marcador `[A DEFINIR - Q6]` no texto, a inicialização em produção é recusada (tarefa 1.7). Divergência a confirmar: P20 diz até 3 tentativas, e o design 7.4 diz 1 inicial mais 3 reenvios.

  - [ ] 7.2 Registrar cada acesso a Dados_Pessoais com Operador, instante e UUID do Cliente
    - Requisito: 14.2.
    - Design: 11.2 (leituras que geram registro) e 4.2 (`acao = 'acesso_dados'` e `cliente_ref` em `registro_auditoria`).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: as cinco leituras que expõem Dados_Pessoais (abrir Atendimento, baixar PDF, buscar Cliente, gerar exportação e ver a auditoria de um Cliente), feitas por Operador autenticado.
    - Saídas: uma linha `acesso_dados` por requisição, com `operador_id`, instante em UTC, `atendimento_id` e `cliente_ref` (UUID de `cliente.id`).
    - Aceite: o teste de exemplo confirma uma linha para cada uma das cinco leituras, e nenhuma linha contém número ou nome do Cliente.

  - [ ] 7.3 Recusar Mensagens e Dados_Pessoais transmitidos sem HTTPS ou WSS
    - Requisito: 14.3 e 14.9.
    - Design: 16.3 (Caddy e `X-Forwarded-Proto`) e 1.11 (Portal somente em 127.0.0.1).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: pedido de Mensagens ao Portal com `X-Forwarded-Proto: http`; o mesmo pedido com `https`.
    - Saídas: o pedido sem HTTPS recebe erro de conexão não segura, sem Mensagem nem Dado_Pessoal no corpo. O pedido com HTTPS segue normalmente.
    - Aceite: o teste de exemplo confirma os dois casos. O código HTTP da recusa não é fixado no design e fica a definir.

  - [ ] 7.4 [PROVISÓRIO: D-F] Excluir Mensagens, PDFs e Dados_Pessoais 180 dias após o encerramento do Atendimento
    - Requisito: 14.4 e P10.
    - Design: 11.3 (job de retenção), 4.3 (remoção de PDFs), 4.2 (auditoria sem chave estrangeira) e 11.6 (retenção da auditoria, Q9).
    - CP-*: CP-18 (propriedade obrigatória: remove exatamente os Atendimentos vencidos).
    - Entradas: Atendimentos com `estado = 'encerrado'` e `encerrado_em_ms <= agora - 180 dias`, com relógio injetado.
    - Saídas: em `src/lgpd/retencao.js`, remove as linhas com `secure_delete` (tarefa 2.1), apaga os PDFs e grava os caminhos em `arquivo_pendente_exclusao`, em até 24 horas após o vencimento. Um job diário também apaga registros de auditoria com mais de 180 dias (padrão de Q9).
    - Aceite: CP-18 passa com no mínimo 100 execuções. Nenhum Atendimento mais recente é afetado. Nenhuma chave estrangeira liga a auditoria a Atendimento ou Mensagem.

  - [ ] 7.5 [PROVISÓRIO: D-F] Eliminar os dados do Titular a pedido, em até 15 dias corridos
    - Requisito: 14.5 e P10.
    - Design: 11.4 (registro e execução), 4.2 (`solicitacao_titular`) e 3.3 (`src/lgpd/exclusao.js`).
    - CP-*: CP-19 (propriedade obrigatória: nenhum vestígio do Cliente após a conclusão).
    - Entradas: pedido registrado por Operador, de um Cliente com Mensagens, PDFs, itens na Fila_Saida e exportações.
    - Saídas: remove os itens da fila (após até 30 segundos de espera por envio em andamento), Mensagens, PDFs, Atendimentos, Cliente e ZIPs. A solicitação vira `concluida` com `cliente_id` zerado, e a auditoria recebe `exclusao_concluida` com o id da solicitação. O prazo de 15 dias corridos fica em `prazo_em_ms`.
    - Aceite: CP-19 passa com no mínimo 100 execuções. A parte de auditoria depende do padrão provisório de Q9 (design 11.6).

  - [ ] 7.6 [PROVISÓRIO: D-F] Repetir a eliminação que falha a cada 1 hora, em até 3 tentativas
    - Requisito: 14.8 e P21.
    - Design: 11.4 (passo 4, repetição) e 4.2 (`arquivo_pendente_exclusao`).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: verificação de eliminação que falha, com linha ou arquivo ainda presente.
    - Saídas: os dados ficam sem alteração até a exclusão concluir. A exclusão é repetida a cada hora. Após a 3ª falha, a solicitação vira `exclusao_pendente`, o Portal mostra erro de exclusão pendente e a auditoria registra `exclusao_pendente` sem Dados_Pessoais.
    - Aceite: o teste de exemplo, com relógio falso, confirma a repetição de hora em hora e a parada na 3ª tentativa. A tag D-F vale enquanto o padrão de Q9 for usado na auditoria.

  - [ ] 7.7 Instalar a dependência de ZIP para a exportação (escolha a confirmar)
    - Requisito: 14.6.
    - Design: 11.5 (ZIP com `index.html` e pasta `anexos/`) e 1.1 (`funil/package.json`).
    - CP-*: nenhuma. Tarefa de dependência.
    - Entradas: escolha a confirmar. Candidato: `archiver`, que grava em fluxo e evita carregar os PDFs na memória.
    - Saídas: dependência de produção em `funil/package.json`, sem código de exportação.
    - Aceite: `npm install` conclui sem erro e a dependência aparece em `dependencies`.

  - [ ] 7.8 Gerar a exportação do Titular em ZIP legível, com os PDFs
    - Requisito: 14.6.
    - Design: 11.5 (formato, rótulos e permissões), 4.3 (PDFs) e 3.3 (`src/lgpd/exportacao.js`).
    - CP-*: CP-21 (propriedade obrigatória: cada texto, registro e PDF retido aparece com rótulo, e nenhum item de outro Titular).
    - Entradas: Mensagens, registros e PDFs retidos de um Titular, e PDFs já indisponíveis.
    - Saídas: `index.html` com rótulos descritivos e valores escapados, pasta `anexos/` e ZIP em `FUNIL_DATA_DIR/exportacoes/` com permissão 0600. PDF indisponível aparece como "arquivo não disponível nesta versão". A auditoria recebe `exportacao_gerada`.
    - Aceite: CP-21 passa com no mínimo 100 execuções. O ZIP é apagado após o download ou em 24 horas (a confirmar, design 11.5).

  - [ ] 7.9 Manter a auditoria sem conteúdo, número e nome do Cliente
    - Requisito: 11.4 e 14.5 (busca pelo número e pelo nome não retorna registros).
    - Design: 11.4 (registro sem o Cliente) e 11.2 (UUID como único identificador do Cliente).
    - CP-*: CP-19 (parte de auditoria, já coberta em 7.5). Sem propriedade adicional. Teste de exemplo.
    - Entradas: registros de acesso, exportação, pedido, exclusão concluída e exclusão pendente de um Cliente com número e nome conhecidos.
    - Saídas: nenhum registro contém número, nome, conteúdo de Mensagem ou texto de PDF.
    - Aceite: o teste de exemplo confirma zero ocorrências do número e do nome em `registro_auditoria`, e a busca pelos dois não retorna linhas.

  - [ ] 7.10 Checkpoint - Ensure all tests pass, ask the user if questions arise.

## Grupo 8: Reuso do wh-bot e composição do serviço

- [ ] 8. Reuso do wh-bot e composição do serviço

  - [ ] 8.1 Copiar os 16 módulos reutilizados do wh-bot a partir do commit 67d86ac
    - Requisito: 16.4.
    - Design: 3.1 (linhas "Reutilizado") e 3.3 (`vendor/wh-bot/`).
    - CP-*: nenhuma. Verificação por hash.
    - Entradas: commit de referência 67d86ac já existe (aprovado pelo usuário), com os 16 arquivos da tabela 3.1. É a mesma cópia da tarefa 1.3, então deve ser executada uma só vez.
    - Saídas: 16 arquivos em `funil/vendor/wh-bot/src/`, com a mesma estrutura de pastas e sem alteração de conteúdo.
    - Aceite: o hash SHA-256 de cada arquivo copiado é igual ao do arquivo no commit 67d86ac, conferido por leitura do commit.

  - [ ] 8.2 Ligar as portas aos módulos copiados, sem editar o conteúdo deles
    - Requisito: 16.4.
    - Design: 3.1 (uso no funil) e 3.3 (módulos novos que chamam os copiados).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: portas de tempo, logger, identidade, RU, configuração, lembretes, Google, ICS e intent do Gemini.
    - Saídas: adaptadores em `funil/src/` que expõem cada porta. Nenhum arquivo de `vendor/` é editado.
    - Aceite: o teste de exemplo confirma que cada porta chama o módulo copiado correspondente. O intent só recebe texto do Administrador (design 3.1, item 10).

  - [ ] 8.3 Ligar a sincronização do ICS ao Gateway, com `notify` injetado
    - Requisito: 16.1 e 16.4.
    - Design: 3.1 (`ics/sync.js`, com os Achados 11 e 12 mantidos).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: ICS com evento de DTEND literal e ICS com duas ocorrências do mesmo evento.
    - Saídas: `notify` injetado em `sync.js`, que envia o aviso pelo Gateway (grupo 5) como mensagem pessoal ao Administrador.
    - Aceite: a saída de `sync.js` é igual à da cópia original nos dois ICS. O aviso passa pelo Gateway e não abre conexão própria.

  - [ ] 8.4 Ligar o agendador de lembretes ao Gateway, como mensagem pessoal
    - Requisito: 16.1 e 16.4.
    - Design: 3.1 (`reminders/store.js` e `reminders/scheduler.js`), 4.5 (`reminders.json` com um só escritor) e 7.3 (classe pessoal).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: lembrete vencido em `reminders.json` do Administrador.
    - Saídas: o agendador envia o lembrete ao Administrador pelo Gateway, como mensagem pessoal. O processo do funil é o único escritor de `reminders.json`.
    - Aceite: o teste de exemplo confirma o envio pelo Gateway e que nenhuma conexão nova é aberta.

  - [ ] 8.5 Compor o servidor em `src/server.js` com as ordens de partida e de desligamento
    - Requisito: 16.4.
    - Design: 2.3 (ordem de partida e de desligamento) e 3.3 (`src/server.js`).
    - CP-*: CP-11 (propriedade obrigatória: funções pessoais não criam registros do funil).
    - Entradas: configuração, banco com migrações, limpeza de órfãos, Portal, agendador e Limitador, Conector e sinal SIGTERM.
    - Saídas: partida nas seis etapas do design 2.3, com a guarda de produção (tarefa 1.7) e a recuperação de tentativas (tarefa 5.8) no passo 3. Desligamento: o Portal recusa escritas (HTTP 503), o processo espera até 30 segundos o envio em andamento, encerra as conexões SSE e fecha o banco.
    - Aceite: CP-11 passa com no mínimo 100 execuções. O teste de exemplo confirma a ordem de partida e a de desligamento com spies.

  - [ ] 8.6 Substituir o entrypoint do wh-bot por `src/server.js`
    - Requisito: 16.4.
    - Design: 3.1 (`src/index.js` substituído) e 16.4 (migração).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: árvore `vendor/wh-bot/src/` de 8.1 e a inicialização do processo do funil.
    - Saídas: o processo do funil sobe por `src/server.js`, e nenhum módulo do funil carrega o `src/index.js` do wh-bot.
    - Aceite: o teste de exemplo confirma que `index.js` não está na cópia de 8.1 e que o processo do funil não o carrega, sem abrir segunda conexão ao WhatsApp.

  - [ ] 8.7 Checkpoint - Ensure all tests pass, ask the user if questions arise.

## Grupo 9: Funções pessoais

- [ ] 9. Funções pessoais do Administrador e comando /ru

  - [ ] 9.1 Encaminhar mensagens do Administrador às funções pessoais
    - Requisito: 16.1.
    - Design: 3.3 (`src/pessoal/roteamento.js`, adaptado do ramo do Administrador em `router.js`) e 3.1.
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: mensagens enviadas pelo número do Administrador, com e sem texto.
    - Saídas: as mensagens seguem para o roteamento pessoal, e não para o pipeline de entrada (6.1). Nenhum registro do funil é criado.
    - Aceite: o teste de exemplo confirma que `atendimento`, `mensagem` e `fila_saida` não mudam.

  - [ ] 9.2 Implementar /ajuda, /tarefas, /lembretes, /sync e texto livre do Administrador
    - Requisito: 16.1.
    - Design: 3.1 (`src/ai/intent.js`, uso restrito ao Administrador), 3.2 (item 10) e 3.3.
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: os quatro comandos e um texto livre do Administrador, com o Gemini simulado. Mensagens de outros remetentes.
    - Saídas: os comandos respondem como em `router.js`. O texto livre passa por `intent.js` com `validarIntencao`.
    - Aceite: o teste de exemplo confirma que o Gemini é chamado só para o Administrador, nunca para Cliente ou outro remetente.

  - [ ] 9.3 Implementar os comandos de tarefas e lembretes do Administrador
    - Requisito: 16.1.
    - Design: 3.1 (`src/google/tasks.js` e `src/reminders/store.js`, reutilizados) e 4.5.
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: intenções `criar_tarefa`, `criar_lembrete`, `listar_tarefas` e `listar_lembretes` do Administrador, com Google Tasks e store simulados.
    - Saídas: os módulos existentes executam cada ação. Nenhum registro do funil é criado.
    - Aceite: o teste de exemplo confirma a criação e a listagem, e que `atendimento`, `mensagem` e `fila_saida` não mudam.

  - [ ] 9.4 Encaminhar /ru de qualquer remetente só ao módulo RU
    - Requisito: 16.2.
    - Design: 3.1 (`src/ru/comandos.js`, reutilizado) e 7.3 (resposta pessoal pelo Limitador, em memória).
    - CP-*: CP-11 (propriedade obrigatória), testada na tarefa 4.6 e referenciada aqui.
    - Entradas: `/ru` e `/ru ajuda` enviados pelo Administrador e por um Cliente.
    - Saídas: `responderRu` responde. A resposta sai pelo Limitador, sem passar por `fila_saida`, e nenhum Atendimento muda.
    - Aceite: o teste de exemplo confirma que nenhum estado de Atendimento muda e que `fila_saida` não ganha linhas.

  - [ ] 9.5 Remover a resposta RU_AJUDA a remetentes que não são o Administrador
    - Requisito: 1.1, 16.3 e P13.
    - Design: 3.2 (item 1) e 3.1 (o ramo `if (!admin)` de `router.js` não é portado).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: texto de Cliente que não é `/ru`.
    - Saídas: as funções pessoais não respondem. A mensagem segue as regras do Requisito 1.
    - Aceite: o teste de exemplo confirma que nenhum `RU_AJUDA` é enviado e que o Atendimento é criado pelo Requisito 1.1.

  - [ ] 9.6 Checkpoint - Ensure all tests pass, ask the user if questions arise.

## Grupo 10: Acesso e administração no Portal

- [ ] 10. Acesso e administração no Portal

  - [ ] 10.1 Implementar login com senha em scrypt e bloqueio temporário
    - Requisito: 10.1 e 10.2.
    - Design: 9.3 (scrypt, formato `scrypt$N$r$p$sal$hash`, bloqueio) e 4.2 (`operador.falhas_login` e `bloqueado_ate_ms`).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: senha certa, senha errada, login inexistente e cinco falhas seguidas. Limites de 9.3 (D23, a confirmar).
    - Saídas: login inexistente e senha errada recebem a mesma resposta. Cinco falhas bloqueiam o login por 15 minutos. A comparação usa `timingSafeEqual`.
    - Aceite: o teste de exemplo confirma as respostas iguais, o bloqueio e a liberação ao fim do prazo.

  - [ ] 10.2 Implementar sessões com expiração de 30 minutos sem atividade
    - Requisito: 10.2, 10.3 e P11.
    - Design: 9.3 (expiração e 401 sem dados) e 4.2 (`sessao.ultima_requisicao_ms`).
    - CP-*: CP-23 (propriedade obrigatória): a sessão expira após 30 minutos, e a desativação a revoga.
    - Entradas: sequências de requisições com intervalos simulados, e requisição sem sessão válida.
    - Saídas: cada requisição autenticada renova o prazo. Sem sessão válida, 401 com `{"erro":"autenticacao_necessaria"}`, sem dados de Atendimento, Mensagem, Fila ou auditoria.
    - Aceite: CP-23 passa com no mínimo 100 execuções. O teste de exemplo confirma o corpo 401 sem dados.

  - [ ] 10.3 Exigir token CSRF em toda requisição de escrita do Portal
    - Requisito: 10.2 (sem critério próprio para CSRF).
    - Design: 9.3 (CSRF com `csrf_hash`) e 9.2 (rotas de escrita).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: escrita sem o cabeçalho `X-CSRF-Token`, com token errado e com token válido.
    - Saídas: sem token válido, a escrita é recusada e nada muda. O servidor compara o token com `csrf_hash`.
    - Aceite: o teste de exemplo confirma a recusa nos dois casos inválidos e a aceitação do token válido.

  - [ ] 10.4 Criar, ativar, desativar e redefinir logins de Operador, só pelo Administrador
    - Requisito: 10.5 e 6.1 (o Administrador desativa).
    - Design: 9.2 (rotas `/api/administracao/operadores`), 9.3 (senha temporária) e Q2 (resolvida).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: as quatro ações feitas pelo Administrador e por um Operador comum.
    - Saídas: só o Administrador executa. Reativar não restaura atribuições (9.2).
    - Aceite: o teste de exemplo confirma a recusa ao Operador comum e uma linha de auditoria por ação de criar, desativar e redefinir.

  - [ ] 10.5 Revogar as sessões do Operador desativado e recusar novos logins
    - Requisito: 10.5.
    - Design: 9.4 (passos 1, 2 e 5).
    - CP-*: nenhuma. A revogação também está em CP-23 (tarefa 10.2). Teste de exemplo.
    - Entradas: Operador com duas sessões ativas, desativado em relógio simulado, e uma tentativa de login depois.
    - Saídas: as sessões são encerradas com `motivo = desativacao` no mesmo instante. Os fluxos SSE são fechados. O login recebe a resposta genérica de 9.3.
    - Aceite: o teste de exemplo confirma a revogação em até 1 minuto e a recusa do login.

  - [ ] 10.6 Devolver à Fila os Atendimentos abertos do Operador desativado
    - Requisito: 10.6 e 11.3 (origem funil).
    - Design: 9.4 (passo 3), 6.6 e tarefa 3.9, reutilizada sem duplicar a regra.
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: Atendimentos do Operador em Em atendimento e Aguardando cliente, mais um Encerrado, em relógio simulado.
    - Saídas: os abertos voltam a Aguardando, sem responsável, com novo `fila_seq`. Roda na mesma transação da desativação (9.4, passos 1 a 4).
    - Aceite: o teste de exemplo confirma a devolução em até 1 minuto, que o Encerrado não muda e que há uma auditoria `devolver_fila` por Atendimento devolvido.

  - [ ] 10.7 Listar a toda a equipe os Atendimentos abertos de todos os Operadores
    - Requisito: 10.7 (P3).
    - Design: 9.2 (rota `GET /api/fila`, com a lista de estados de 10.7).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: Atendimentos em Aguardando, Em atendimento e Aguardando cliente, de dois Operadores, mais Encerrados.
    - Saídas: qualquer Operador autenticado recebe todos os abertos, inclusive os de outros Operadores. Os Encerrados ficam fora.
    - Aceite: o teste de exemplo confirma a mesma lista para dois Operadores diferentes.

  - [ ] 10.8 Checkpoint - Ensure all tests pass, ask the user if questions arise.

## Grupo 11: Portal, tempo real, integração e checklist manual

- [ ] 11. Portal, tempo real, integração e checklist manual

  - [ ] 11.1 Implementar o servidor do Portal em Fastify, com telas HTML e JavaScript sem build
    - Requisito: 10.1.
    - Design: 9.1 (stack), 9.2 (rotas) e 9.5 (escuta só em 127.0.0.1).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: rotas da tabela 9.2 chamadas com `app.inject`, e a configuração de escuta.
    - Saídas: servidor Fastify com as rotas da 9.2 e as telas estáticas, escutando somente em 127.0.0.1.
    - Aceite: o teste de exemplo confirma a escuta só em 127.0.0.1 e que `GET /login` responde sem sessão.

  - [ ] 11.2 Implementar o barramento de eventos em memória e o endpoint SSE `GET /eventos`
    - Requisito: 3.1, 2.6, 5.5 e 4.10.
    - Design: 10.1 (SSE) e 10.2 (tipos de evento e prazos).
    - CP-*: nenhuma. Teste de exemplo com cliente SSE falso.
    - Entradas: eventos de cada tipo da 10.2 publicados depois do COMMIT, e um cliente SSE falso conectado a `GET /eventos`.
    - Saídas: cada evento chega ao cliente em até 5 segundos (1 segundo para mensagem nova), com heartbeat a cada 15 segundos.
    - Aceite: o teste de exemplo confirma a entrega de cada tipo dentro do prazo e que nenhum evento sai antes do COMMIT.

  - [ ] 11.3 Implementar alertas de conexão: 10 segundos após a mudança e 300 segundos de falha persistente
    - Requisito: 12.2, 12.3 e 12.8.
    - Design: 10.2 (evento `whatsapp`, prazo de 10 segundos) e 2.4 (estados da Sessao_WhatsApp).
    - CP-*: nenhuma. Teste de exemplo com relógio falso.
    - Entradas: mudança de estado da Sessao_WhatsApp e permanência fora de conectada por 301 segundos.
    - Saídas: evento `whatsapp` em até 10 segundos após a mudança. Alerta de falha persistente após 300 segundos contínuos fora de conectada.
    - Aceite: o teste de exemplo confirma o alerta dentro de 10 segundos e o alerta persistente aos 300 segundos.

  - [ ] 11.4 [PROVISÓRIO: D-F] Endpoints do Portal para pedidos de acesso e eliminação do Titular, com prazo de 15 dias exibido
    - Requisito: 14.5 e 14.6.
    - Design: 9.2 (`POST /api/titulares/solicitacoes` e `GET /api/solicitacoes/:id/exportacao`) e 11.4 e 11.5 (prazo de 15 dias corridos).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: pedidos de eliminação e de acesso registrados por um Operador autenticado, em relógio falso.
    - Saídas: a tela mostra o prazo de 15 dias corridos contado do registro. O canal do Titular fica em branco até a resposta de Q6 (D-F).
    - Aceite: o teste de exemplo confirma o prazo exibido e que o pedido fica registrado com o instante do registro.

  - [ ] 11.5 Tela de auditoria somente leitura por Atendimento
    - Requisito: 11.5 e 11.6.
    - Design: 9.2 (`GET /api/atendimentos/:id/auditoria` e `GET /api/auditoria`) e 5.5 (origem `funil` ou `operador`).
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: registros de auditoria de um Atendimento com ações de Operador e do funil, e um Atendimento sem registros.
    - Saídas: lista do mais novo para o mais antigo, com origem (`operador` ou `Funil`), ação e instante em UTC. Sem controles de edição. Sem registros, a tela mostra mensagem de estado vazio.
    - Aceite: o teste de exemplo confirma a ordem decrescente, os campos exibidos e a mensagem de estado vazio.

  - [ ] 11.6 [PROVISÓRIO: D-B] Formulário de resposta do Operador, só com texto
    - Requisito: 8.6, 4.1 e 10.4.
    - Design: 9.2 (`POST /api/atendimentos/:id/mensagens`, sem rota de upload) e 9.5 (texto com `textContent`, links com `rel="noopener noreferrer"`).
    - CP-*: CP-15 e CP-22.
    - Entradas: textos vazio, de 4.096 caracteres e de 4.097 caracteres, e um texto com link `https://`.
    - Saídas: campo de texto e botão, sem controle de anexo. A regra de links segue D-B, a confirmar.
    - Aceite: o teste de exemplo confirma a recusa do vazio e de 4.097 caracteres, a aceitação de 4.096 e a ausência de qualquer campo de arquivo na tela.

  - [ ] 11.7 Teste de integração do fluxo principal com conexão falsa
    - Requisito: 1.1, 2.3, 4.4 a 4.6 e 7.1.
    - Design: 15.3 (`ConexaoFalsa`).
    - CP-*: CP-1, CP-3 e CP-7, como exemplo do fluxo. Cada propriedade tem seu próprio teste (seção 15.2).
    - Entradas: mensagem de Cliente pela `ConexaoFalsa`, assunção pelo Operador, resposta, confirmações `enviada`, `entregue` e `lida`, e relógio falso.
    - Saídas: o Atendimento passa por Aguardando, Em atendimento, Aguardando cliente e Encerrado. O Status_Entrega da resposta termina em lida.
    - Aceite: o teste de exemplo confirma essa sequência de estados e o status final lida.

  - [ ] 11.8 Teste de integração de queda e reconexão com envios na fila
    - Requisito: 12.4 e 12.6.
    - Design: 15.3 (cenário de queda com retomada) e 2.4 (reconexão).
    - CP-*: CP-16 e CP-17, como exemplo.
    - Entradas: três respostas na Fila_Saida para o mesmo Cliente, queda da `ConexaoFalsa` depois do segundo envio e reconexão.
    - Saídas: o terceiro envio sai depois da reconexão, e a ordem de envio é 1, 2, 3.
    - Aceite: o teste de exemplo confirma a ordem 1, 2, 3 e que nenhum item vira falhou durante a queda.

  - [ ] 11.9 Teste de navegador do login, da Fila e do formulário de resposta
    - Requisito: 10.1, 10.7 e 4.1.
    - Design: 15.4 (testes do Portal). Ferramenta de navegador: **a confirmar**, pois o `package.json` do wh-bot não tem Playwright nem Puppeteer.
    - CP-*: nenhuma. Teste de exemplo.
    - Entradas: login com senha certa e com senha errada, Fila com dois Atendimentos e envio de texto pelo formulário.
    - Saídas: a tela de login leva à Fila, e a resposta enviada aparece no Atendimento.
    - Aceite: o teste de exemplo confirma o login, a lista da Fila e o envio pelo formulário no navegador escolhido.

  - [ ] 11.10 [LABORATÓRIO: D22] Teste de laboratório do código de desconexão 403 com número de teste
    - Requisito: 13.7 e 12.3 (ver Observações sobre as fontes, item 1).
    - Design: 15.5, item 6 (teste manual com o usuário).
    - CP-*: CP-17. Teste manual, fora da automação.
    - Entradas: número de teste do WhatsApp e presença do usuário durante a observação do código 403.
    - Saídas: registro do comportamento real do código 403 e da pausa de envios que ele dispara.
    - Aceite: o usuário registra o resultado. Sem esse registro, a regra de pausa para o código 403 não é tomada como confiável.

  - [ ] 11.11 Checklist manual com telefone real (não automatizado)
    - Requisito: 1.1, 4.6, 6.8, 12.5, P26, R-2 e D-D.
    - Design: 15.5 (testes manuais com telefone real).
    - CP-*: nenhuma. CHECKLIST MANUAL, não automatizado.
    - Entradas: telefone real com conta de WhatsApp de teste e o Portal aberto em um navegador.
    - Saídas: o usuário marca cada item: pareamento por QR code; mensagem real do Cliente chega à Fila; resposta chega ao Cliente; status lida no Portal; envio a contato LID (6.8); mensagens offline após reinício (R-2, D-D); PDF real do Cliente para download.
    - Aceite: o usuário marca os sete itens. Qualquer item não marcado é tratado como falha a investigar.

  - [ ] 11.12 Checkpoint - Ensure all tests pass, ask the user if questions arise.

## Grupo 12: Verificação final

- [ ] 12. Verificação final
  - [ ] 12.1 Executar a suíte de testes automatizados e registrar quais passam e quais são pulados
    - Requisito: todos.
    - Design: 15 (estratégia de testes).
    - CP-*: CP-1 a CP-24, pelos testes de propriedade de cada grupo.
    - Entradas: suíte completa de `funil/test/`, executada com `node:test`.
    - Saídas: relatório com os testes aprovados, com falha e pulados, e o motivo de cada falha ou pulo.
    - Confirmar que nenhum teste de propriedade está marcado com `*`.
    - Aceite: a suíte passa, ou cada falha tem um motivo nomeado.

  - [ ] 12.2 Confirmar que cada propriedade CP-1 a CP-24 tem pelo menos um teste obrigatório no arquivo
    - Requisito: todos.
    - Design: 14 (propriedades de correção) e 15.2 (marcação dos testes de propriedade).
    - CP-*: CP-1 a CP-24.
    - Entradas: a seção de propriedades do design e as sub-tarefas de teste de propriedade de `tasks.md`.
    - Saídas: lista das propriedades sem teste obrigatório.
    - Aceite: a lista está vazia, ou cada lacuna está nomeada.

  - [ ] 12.3 Repetir a verificação byte a byte dos módulos reutilizados contra o commit 67d86ac (tarefa 8.1)
    - Requisito: 16.4.
    - Design: 3.1 (módulos reutilizados) e 3.3 (estrutura de pastas).
    - CP-*: nenhuma.
    - Entradas: os 16 arquivos de `funil/vendor/wh-bot/src/` e os mesmos caminhos no commit 67d86ac do wh-bot, lidos sem alterar o repositório.
    - Saídas: resultado da comparação byte a byte de cada arquivo.
    - Aceite: nenhuma diferença.

  - [ ] 12.4 Confirmar que nenhum segredo aparece no repositório e que o .gitignore cobre os arquivos sensíveis
    - Requisito: nenhum requisito direto.
    - Design: 12.1 (segredos no `.env`).
    - CP-*: nenhuma.
    - Entradas: o repositório e o arquivo `.gitignore`. Usar grep e imprimir somente contagens para o número do Administrador, o token do ICS e a chave do Gemini.
    - Saídas: contagens de ocorrência dos três segredos e a confirmação de que o .gitignore exclui `.env`, `auth/`, `data/`, `token.json`, `credentials.json` e `.agents/`.
    - Aceite: todas as contagens são zero e o .gitignore exclui os seis caminhos.

  - [ ] 12.5 Checkpoint - A funcionalidade está pronta para revisão do usuário.

## Checklist do usuário

- Confirmar os marcadores provisórios: D-B (links enviados pelo Operador), D-C (mídia abre Atendimento), D-D (mensagens offline), D-E (duplicata rara após o prazo de 30 segundos), D-F (Q6 adiada, Q9 em 180 dias).
- Responder a Q6 (base legal, responsável e canal do Titular) antes de colocar em produção.
- Confirmar P27 (limite de 16 MB para PDF), P28 (Administrador é o dono do número) e P5 (reabertura em 24 horas).
- Escolher a biblioteca de ZIP (tarefa 7.7) e a ferramenta de teste de navegador (tarefa 11.9).
- Decidir se a auditoria é exibida em UTC ou em America/Sao_Paulo (conflito entre 11.5 e o design 4.4).
- Passos no servidor: desativar o wh-bot.service antes de ativar o serviço do funil; definir FUNIL_AMBIENTE; apontar o .env na unit; informar o domínio HTTPS para o Caddy; confirmar a criptografia de backup (age, a confirmar).
- Fazer o teste de laboratório do código 403 com um número de teste (tarefa 11.10).
- Verificar a instalação em Node 20 e Node 22 no servidor (design 4.1).
