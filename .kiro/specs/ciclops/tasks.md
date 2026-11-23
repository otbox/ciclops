# Plano de Implementação: Ciclops

Documentos de origem: `requirements.md` e `design.md`, desta mesma spec. Este plano não altera nenhum dos dois. O design está aprovado (`design-gate.json`, verdict `APPROVED`).

Cada tarefa abaixo deve poder ser executada de forma independente por qualquer agente de código, sem depender de memória desta sessão. Por isso cada uma repete o número dos Requisitos que satisfaz, a seção do design que já decidiu o "como", os critérios de "pronto" (com os tetos de RAM/CPU da seção 10 do design quando aplicável) e os arquivos/crates envolvidos.

## Ordem de execução

A ordem segue exatamente a "Prioridade do MVP" de `requirements.md`: (1) verificação inicial honesta → (2) detecção de queda/recuperação sem repetir avisos → (3) resposta em texto a "qual o estado do ambiente" → (4) console com histórico → (5) wake word + STT de comando. O Grupo 1 é fundação de workspace, necessária antes de qualquer uma das 5 capacidades, mas não é uma capacidade em si. O Grupo 7 (desempenho) só pode ser medido de ponta a ponta depois que o wake word e o STT existirem (Grupo 6), por isso vem por último, embora vários dos seus tetos já estejam em vigor desde o Grupo 2.

1. Grupo 1 — Fundação do workspace Rust (sem requisito próprio; viabiliza os demais).
2. Grupo 2 — Capacidade 1: verificação honesta do ambiente ao iniciar (Requisito 1).
3. Grupo 3 — Capacidade 2: detecção de queda/recuperação sem avisos repetidos (Requisitos 2, 6, 7, 8, 17).
4. Grupo 4 — Capacidade 3: consulta em texto "qual é o estado do ambiente" (Requisitos 3, 9).
5. Grupo 5 — Capacidade 4: Console com histórico, gestão do monitorado, notas, chat e permissões (Requisitos 4, 10, 11, 12, 13).
6. Grupo 6 — Capacidade 5: wake word e STT sob demanda (Requisitos 5, 15).
7. Grupo 7 — Desempenho de ponta a ponta e garantia estrutural "sem rede/LLM" (Requisitos 14, 16).
8. Grupo 8 — Retenção, instalação e operação (Requisito 18, Q2, tiragem do produto até poder rodar).

## Observações sobre as fontes

1. **Tipos de Coletor do MVP vs. enum completo do design.** O Requisito 10.1 só exige cadastro de Serviço_Monitorado dos tipos `processo`, `systemd` e `http`. O `AlvoColeta` do design (seção 7) já modela 5 variantes, incluindo `PortaRede` e `ArquivoLog`. Este plano define o enum completo (tarefa 2.1, para não reabrir o tipo depois) mas só implementa `Coletor` para os 3 tipos exigidos pelo Requisito 10.1; `PortaRede`/`ArquivoLog` ficam com a variante definida e sem implementação, fora do escopo das 5 capacidades (Q4 do requirements.md já trata extensões de Coletor como fase futura).
2. **Cadastro de Serviço_Monitorado antes do Console existir.** A Capacidade 1 (Grupo 2) precisa de ao menos um Serviço_Monitorado cadastrado para ter algo a verificar, mas o CRUD completo de cadastro (Requisito 10) só é construído no Console, Capacidade 4 (Grupo 5). A tarefa 2.8 resolve isso com inserção direta na tabela `servicos_monitorados` (por teste de integração e por um comando de bootstrap), sem built-in de UI — o formulário de cadastro completo com validação (Requisito 10.1/10.4) é a tarefa 5.6.
3. **Modo_Bordo (ícone/tray) nasce na Capacidade 2, `ciclops-quickbar` nasce na Capacidade 3.** O ícone `ksni` só faz sentido depois que existe Alerta/Severidade para refletir (Requisito 17.2 depende do Requisito 2/6), por isso entra no Grupo 3. Já `ciclops-quickbar` é o cliente que faz a primeira pergunta em texto funcionar (Requisito 3/9), por isso nasce no Grupo 4 — e é reaproveitado sem mudança estrutural na Capacidade 5 (Grupo 6) para exibir o texto transcrito do Comando_Voz (Requisito 5.4), exatamente como o design 8.4 prevê.
4. **Entrega falada de resposta a pergunta explícita (Requisito 7.5) — decidida nesta revisão do plano.** A resposta é sempre entregue em texto; quando a voz estiver habilitada e o Modo_Operação permitir (resposta tratada como Relevante para fins de TTS), o cliente envia `falar_resposta` ao Núcleo, que usa a mesma fila `espeak-ng` da seção 6.5 (design 8.4). As tarefas 4.10 e 6.15 cobrem esse caminho; nenhuma outra tarefa fica fora de escopo por causa disso.
5. **Numeração dos Requisitos 6.1 a 6.5 (regras da Política_Atenção) e 2.1 a 2.4** aparecem repetidas em várias tarefas do Grupo 3 porque a implementação de cada regra é intencionalmente fatiada em tarefas pequenas e verificáveis (classificação, debounce, resolvido, modos) — não é duplicação de escopo.

---

## Grupo 1: Fundação do workspace Rust

- [x] 1. Fundação do workspace Rust
  - [x] 1.1 Criar o workspace Cargo e a árvore de crates
    - Requisito: nenhum requisito direto — viabiliza todos.
    - Design: seção 3.2 (estrutura do workspace completa: `crates/core`, `crates/sttd`, `crates/quickbar`, `crates/console` com `src-tauri/`, `crates/ipc-proto`, `crates/nlu-client`).
    - Arquivos: `ciclops/Cargo.toml` (workspace) e os `Cargo.toml` de cada crate acima, cada um só com o `[package]`/`[dependencies]` mínimo para compilar um `fn main() {}`/`lib.rs` vazio.
    - Pronto: `cargo build --workspace` conclui sem erro para os 6 crates (3 binários mínimos, `ipc-proto` e `nlu-client` como libs, `console` como bin Tauri vazio). `cargo tree -p ciclops-core` não lista `nlu-client` (checagem estrutural do Requisito 16, reforçada na tarefa 7.10).
  - [x] 1.2 Definir os tipos compartilhados do domínio em `crates/core/src/modelo/`
    - Requisito: base para 1, 2, 6, 10 — nenhum requisito testado isoladamente aqui.
    - Design: seção 5.1 (`ResultadoColeta`, `UltimoResultadoConhecido`, `EstadoServicos`, `AlertasAbertos`, `AlertaAberto`), seção 7 (`AlvoColeta` com as 5 variantes, `EstadoColetado`, `ErroColeta`, `Permissao`), seção 9.2 (enums que espelham as colunas `CHECK` de texto: `Severidade`, `ModoOperacao`, `EstadoServicoTexto`).
    - Arquivos: `crates/core/src/modelo/{evento.rs,coleta.rs,atencao.rs}`.
    - Pronto: os tipos compilam, com `derive(serde::Serialize, serde::Deserialize)` nos que cruzam o SQLite/IPC; um teste unitário por enum garante que a serialização de texto bate com os valores aceitos pelos `CHECK` da seção 9.2 (ex.: `Severidade::Critico` serializa como `"Critico"`, não `"Crítico"`, seguindo a grafia do esquema).
  - [x] 1.3 Configurar o runtime `tokio` e `tracing` no `ciclops-core`
    - Requisito: nenhum requisito direto. Origem: design seção 3.1 (runtime multi-thread com `worker_threads(2)`) e seção 10 (orçamento de RSS/CPU em repouso).
    - Design: seção 3.1, seção 10 (linha "RSS do Núcleo em repouso, sem voz").
    - Arquivos: `crates/core/src/main.rs`.
    - Pronto: `ciclops-core` inicia, registra um log `tracing::info!` de bootstrap e encerra de forma limpa em `Ctrl+C`/`SIGTERM`; o runtime é construído explicitamente com 2 threads de worker (não o padrão ligado a `num_cpus`).
  - [x] 1.4 Configurar `rusqlite` (`bundled`, modo WAL) e `rusqlite_migration`
    - Requisito: nenhum requisito direto. Origem: design seção 9.1 (WAL, `bundled`) e 9.3 (`rusqlite_migration`, `to_latest()`).
    - Design: seção 9.1, 9.3.
    - Arquivos: `crates/core/src/persistencia/{mod.rs,conexao.rs}`, `crates/core/migrations/` (pasta para os arquivos `.sql` numerados).
    - Pronto: ao iniciar, `ciclops-core` abre (ou cria) o banco em `$XDG_DATA_HOME/ciclops/ciclops.db` (ou equivalente de `dirs`/`directories`), aplica `PRAGMA journal_mode=WAL` e confirma por consulta (`PRAGMA journal_mode` devolve `wal`).
  - [x] 1.5 Escrever a migração inicial com o esquema completo da seção 9.2
    - Requisito: base de 1, 2, 4, 6, 10, 11, 13 — nenhum requisito testado isoladamente aqui.
    - Design: seção 9.2 (todas as `CREATE TABLE`/`CREATE INDEX`: `config_tipo_evento`, `integracoes_habilitadas`, `servicos_monitorados`, `estado_servico`, `eventos`, `alertas`, `notas`, `configuracoes`, mais os dois índices `idx_eventos_busca` e `idx_eventos_servico_recente` e o índice único parcial `ux_alerta_aberto`, da Opção B).
    - Arquivos: `crates/core/migrations/0001_inicial.sql`.
    - Pronto: `to_latest()` roda sem erro num banco novo; `sqlite_master` lista as 8 tabelas, os 2 índices de `eventos` e o `ux_alerta_aberto` com os nomes exatos da seção 9.2; aplicar a migração duas vezes não falha (idempotência de `rusqlite_migration`).
  - [x] 1.6 Semear `config_tipo_evento` e `integracoes_habilitadas` na migração inicial
    - Requisito: 6.6 (toda classificação de Evento precisa encontrar uma linha, sem fallback implícito em código), 13.2 (integrações habilitadas por padrão).
    - Design: seção 7 (nota sobre `config_tipo_evento` semeada, incluindo a linha `('falha_coleta', 'Relevante', 300, 'incrementa_unico', ...)`), seção 9.2.
    - Arquivos: mesma migração `0001_inicial.sql` (ou `0002_seed.sql`, a critério de quem implementar, desde que fique registrado nos comentários da migração).
    - Pronto: após `to_latest()`, `config_tipo_evento` tem uma linha para cada `tipo_evento` conhecido (`queda_servico`, `recuperacao_servico`, `falha_coleta`, `recuperacao_coleta`, `voz_tempo_esgotado`), todas com `debounce_segundos = 300` (P6) salvo `falha_coleta`; `integracoes_habilitadas` tem uma linha por `tipo_verificacao` (`processo`, `systemd`, `http`, `porta_rede`, `arquivo_log`) com `habilitado = 1`.
  - [x] 1.7 Testes de integração do esquema (CHECKs e índices)
    - Requisito: nenhum requisito direto — valida a fundação das tarefas seguintes.
    - Design: seção 9.2 (cada `CHECK` citado), seção 15 (linha "Persistência").
    - Arquivos: `crates/core/tests/esquema.rs`.
    - Pronto: um caso positivo e um negativo por `CHECK` das tabelas `servicos_monitorados`, `eventos`, `alertas`, `config_tipo_evento`, `integracoes_habilitadas` e `notas` (ex.: inserir `severidade_padrao = 'Grave'` em `config_tipo_evento` falha; `'Critico'` funciona). Um teste adicional cobre o índice `ux_alerta_aberto`: inserir dois Alertas com `resolvido_em IS NULL` para o mesmo `(servico_id, tipo_evento)` falha; depois de marcar o primeiro como resolvido, o segundo aberto é aceito; e Alertas abertos para pares diferentes coexistem. Todos os casos passam com `cargo test -p ciclops-core --test esquema`.
  - [x] 1.8 Checkpoint — garantir que todos os testes passam, perguntar ao usuário se houver dúvida.

---

## Grupo 2: Capacidade 1 — Verificação honesta do ambiente ao iniciar

- [x] 2. Capacidade 1 — Verificação honesta do ambiente ao iniciar
  - [x] 2.1 Definir a trait `Coletor` e os enums de alvo/estado/erro completos
    - Requisito: base de 1, 2, 10 (ver Observação 1 sobre o escopo das 5 variantes).
    - Design: seção 7 (trait `Coletor` com `async_trait`, `AlvoColeta` com as 5 variantes, `EstadoColetado`, `ErroColeta` com `AlvoIncompativel`, `Permissao`).
    - Arquivos: `crates/core/src/coletores/mod.rs` (trait e enums), `Cargo.toml` do `core` ganha `async-trait`.
    - Pronto: a trait compila como `dyn Coletor` dentro de `Vec<Box<dyn Coletor>>`; um teste unitário instancia um `Coletor` fake e confirma que `tipo()`/`permissoes()`/`verificar()` são chamáveis através do trait object.
  - [x] 2.2 Implementar o Coletor de processo (leitura de `/proc`)
    - Requisito: 10.1 (tipo de verificação "processo").
    - Design: seção 7 (contrato), seção 10 (custo: leitura de `/proc/<pid>/stat`/`/proc/<pid>/comm`, sem `ps`/`pgrep` externo).
    - Arquivos: `crates/core/src/coletores/processo.rs`.
    - Pronto: dado um `AlvoColeta::Processo { nome_ou_pid }`, devolve `EstadoColetado::Operacional` se o processo existe e responde, `Indisponivel` se não existe; teste de integração roda contra o próprio processo de teste (PID conhecido) e contra um PID certamente inexistente.
  - [x] 2.3 Implementar o Coletor systemd via `zbus`
    - Requisito: 10.1 (tipo de verificação "serviço systemd de sistema ou de usuário").
    - Design: seção 7, seção 10 (`GetUnit`/`LoadUnit` + propriedade `ActiveState` na interface `org.freedesktop.systemd1.Unit`), seção 3.1 (escolha de `zbus`).
    - Arquivos: `crates/core/src/coletores/systemd.rs`, `Cargo.toml` do `core` ganha `zbus`.
    - Pronto: dado um `AlvoColeta::ServicoSystemd { unidade, escopo }`, devolve `Operacional` quando `ActiveState == "active"`, `ComProblema`/`Indisponivel` para os demais estados conhecidos do systemd; teste de integração contra uma unidade `systemd --user` de teste criada só para o teste (ex.: um `.service` trivial), sem rede.
  - [x] 2.4 Implementar o Coletor HTTP via `reqwest`
    - Requisito: 10.1 (tipo de verificação "requisição HTTP").
    - Design: seção 3.1 (escolha de `reqwest` em vez de `ureq`, dentro do `ciclops-core` só para este Coletor — distinção da seção 1/8.4 em relação a `nlu-client`), seção 7, seção 10 (`reqwest::Client` único, compartilhado, com keep-alive).
    - Arquivos: `crates/core/src/coletores/http.rs`, `Cargo.toml` do `core` ganha `reqwest` (sem feature de LLM/SDK nenhuma).
    - Pronto: dado um `AlvoColeta::RequisicaoHttp { url, metodo, codigo_esperado }`, devolve `Operacional` se o código de resposta bate com `codigo_esperado` (ou 2xx por padrão), `ComProblema` para outros códigos, `Indisponivel` para erro de conexão; teste de integração contra um servidor HTTP local efêmero (sem rede externa). `cargo tree -p ciclops-core` continua sem `nlu-client`.
  - [x] 2.5 Implementar `RegistroColetores` com timeout uniforme e checagem de integração habilitada
    - Requisito: 1.3 (`ErroColeta::TempoEsgotado`), 13.2 (Coletor/Integração desabilitado não é despachado).
    - Design: seção 7 ("Timeout" e "Desabilitar um Coletor/Integração inteiro"), seção 9.2 (`servicos_monitorados.timeout_segundos`, padrão 10s; tabela `integracoes_habilitadas`).
    - Arquivos: `crates/core/src/coletores/registro.rs`.
    - Pronto: `RegistroColetores::despachar(servico)` consulta `integracoes_habilitadas` antes de agendar (pula o despacho se `habilitado = 0`, sem `tokio::spawn`), envolve a chamada ao `Coletor` certo com `tokio::time::timeout(timeout_segundos, ...)`, e converte timeout em `Err(ErroColeta::TempoEsgotado)` sem esperar a implementação cooperar. Teste de integração com um Coletor fake que nunca retorna confirma o timeout.
  - [x] 2.6 Implementar a tabela `estado_servico` em memória + persistida, com o estado "verificando"
    - Requisito: 1.2 (estado "verificando" antes de concluir, nunca "operacional").
    - Design: seção 9.2 (`estado_servico`), Requisito 1.2 citado literalmente.
    - Arquivos: `crates/core/src/eventos/estado_ambiente.rs`.
    - Pronto: ao agendar a primeira verificação de um `Serviço_Monitorado` recém-carregado, a linha correspondente em `estado_servico` é gravada/mantida como `'verificando'` até a primeira resposta do `RegistroColetores` chegar; nenhuma leitura concorrente desse estado observa um valor diferente de `'verificando'`, `'operacional'`, `'com_problema'`, `'indisponivel'` ou `'falha_verificar'`.
  - [x] 2.7 Implementar o fluxo de verificação inicial no bootstrap do `ciclops-core`
    - Requisito: 1.1, 1.4, 1.5.
    - Design: seção 1 (pipeline conceitual), Requisito 1 citado literalmente, P13 (até 50 Serviços_Monitorados).
    - Arquivos: `crates/core/src/main.rs` (chamada de bootstrap), `crates/core/src/eventos/verificacao_inicial.rs`.
    - Pronto: ao iniciar, o Núcleo despacha a verificação de todo `Serviço_Monitorado` com `ativo = 1` antes de aceitar qualquer pedido de resumo; um teste de integração com 50 Serviços_Monitorados sintéticos confirma que o resumo final (estrutura em memória, consultável por teste direto já que a superfície de texto só chega na Capacidade 3) fica disponível em até 5 segundos após a conclusão da última verificação (Requisito 1.4), e que nenhum Serviço_Monitorado aparece como `'operacional'` enquanto ainda está `'verificando'` ou terminou como `'falha_verificar'` (Requisito 1.2/1.3/1.5).
  - [x] 2.8 Cadastro mínimo de Serviço_Monitorado para viabilizar testes (sem UI)
    - Requisito: nenhum requisito direto — ver Observação 2.
    - Design: seção 9.2 (`servicos_monitorados`).
    - Arquivos: `crates/core/tests/apoio/servicos_teste.rs` (helper de inserção direta via SQL para os testes dos Grupos 2 e 3), mais um binário auxiliar opcional `crates/core/src/bin/ciclops-seed.rs` para inserir manualmente durante o desenvolvimento.
    - Pronto: o helper insere uma linha válida em `servicos_monitorados` respeitando os `CHECK` da tarefa 1.7; usado pelos testes de 2.7 e dos Grupos 3/4 sem exigir o Console (que só chega no Grupo 5).
  - [x] 2.9 Testes de integração da Capacidade 1 (Requisito 1 completo)
    - Requisito: 1.1, 1.2, 1.3, 1.4, 1.5.
    - Design: seção 15 (linha "Coletores").
    - Arquivos: `crates/core/tests/verificacao_inicial.rs`.
    - Pronto: casos cobertos — (a) Serviço_Monitorado que verifica com sucesso vira `'operacional'`; (b) Coletor que nunca responde (timeout) vira `'falha_verificar'` com o motivo do `ErroColeta`; (c) nenhum resumo é observável como "tudo operacional" enquanto houver item em `'verificando'` ou `'falha_verificar'`; (d) com 50 Serviços_Monitorados (P13), o resumo fica pronto em até 5s após a última verificação concluir.
  - [x] 2.10 Checkpoint — garantir que todos os testes passam, perguntar ao usuário se houver dúvida.

---

## Grupo 3: Capacidade 2 — Detecção de queda/recuperação sem avisos repetidos

- [ ] 3. Capacidade 2 — Detecção de queda/recuperação sem avisos repetidos
  - [ ] 3.1 Implementar o canal único `mpsc<ResultadoColeta>` e a tarefa de vida longa do Motor_Eventos
    - Requisito: base estrutural de 2 e 6 (exclusão mútua sem lock, Achado 1 do design-gate histórico).
    - Design: seção 5.1 ("Exclusão mútua sob até 50 Coletores concorrentes").
    - Arquivos: `crates/core/src/eventos/motor.rs`, `crates/core/src/main.rs` (criação do canal no bootstrap).
    - Pronto: todas as tarefas de Coletor (`RegistroColetores`, tarefa 2.5) só enviam `ResultadoColeta` ao canal, nunca tocam `AlertasAbertos`/SQLite diretamente; uma única tarefa `tokio::spawn` de vida longa consome o canal em ordem de chegada. Teste de integração com 50 produtores concorrentes confirma que o consumidor processa um item por vez sem `Mutex` sobre o mapa de Alertas abertos.
  - [ ] 3.2 Implementar `EstadoServicos` e sua reconstrução no bootstrap
    - Requisito: 2.2, 2.3 (recuperação correta mesmo após reinício do Núcleo).
    - Design: seção 5.1 ("Reconstrução de `EstadoServicos` na inicialização"), índice `idx_eventos_servico_recente` (tarefa 1.5).
    - Arquivos: `crates/core/src/eventos/motor.rs`.
    - Pronto: no bootstrap do Motor_Eventos, antes de consumir o canal, para cada Serviço_Monitorado cadastrado o Núcleo executa a consulta `SELECT tipo_evento FROM eventos WHERE servico_id = ? ORDER BY ocorrido_em DESC LIMIT 1` e traduz o resultado para `UltimoResultadoConhecido` conforme a tabela do design (`'falha_coleta'` → `UltimaFalhaColeta`; `'recuperacao_coleta'`/`'recuperacao_servico'` → `UltimoSucesso(Operacional)`; `'queda_servico'` → `UltimoSucesso(ComProblema)`; nenhuma linha → omitido/`SemDados`). Teste de integração nomeado `reconstrucao_estado_servicos_detecta_recuperacao_apos_restart` (já citado no design seção 15) semeia o SQLite com um último Evento `'queda_servico'`, reinicializa o Motor_Eventos e confirma que o próximo `ResultadoColeta` de sucesso classifica como `'recuperacao_servico'`, nunca `None`.
  - [ ] 3.3 Implementar a função pura `classificar`
    - Requisito: 2.1, 2.2 (classificação de transição), apoia o Requisito 6.7 (determinismo).
    - Design: seção 5.1 (assinatura `classificar(resultado, estado_anterior) -> Option<&'static str>` e os 5 casos da tabela `match`).
    - Arquivos: `crates/core/src/eventos/classificacao.rs`.
    - Pronto: função pura, sem I/O; teste unitário cobre os 5 casos exatos da tabela do design (`Err` → `'falha_coleta'`; `Ok(ComProblema|Indisponivel)` → `'queda_servico'`; sucesso após `UltimaFalhaColeta` → `'recuperacao_coleta'`; sucesso após `UltimoSucesso(ComProblema|Indisponivel)` → `'recuperacao_servico'`; sucesso sem problema anterior → `None`).
  - [ ] 3.4 Gravar todo Evento classificado em `eventos` (append-only), incluindo Informativo
    - Requisito: 4.4 (todo Evento registrado, mesmo sem Alerta), 6.1 (Informativo nunca gera notificação, mas sempre é registrado).
    - Design: seção 9.2 (`eventos`, coluna `gerou_alerta`), seção 5.2 (nó `LOG`, "logar primeiro, notificar depois").
    - Arquivos: `crates/core/src/eventos/persistencia_eventos.rs`.
    - Pronto: toda vez que `classificar` devolve `Some(tipo_evento)`, uma linha é inserida em `eventos` antes de qualquer decisão de Alerta/notificação; `gerou_alerta` começa em 0 e só é atualizado para 1 na mesma transação que cria o `Alerta` (tarefa 3.6). Teste de integração confirma que um Evento Informativo é gravado sem gerar nenhuma linha em `alertas`.
  - [ ] 3.5 Implementar `AlertasAbertos` e sua reconstrução no bootstrap
    - Requisito: 2.4, 6.4 (agrupamento e episódio aberto sobrevivem a reinício).
    - Design: seção 5.1 ("Esse mapa é reconstruído na inicialização a partir dos Alertas ainda não resolvidos no SQLite"), seção 25 (Opção B).
    - Arquivos: `crates/core/src/eventos/motor.rs`.
    - Pronto: no bootstrap, `AlertasAbertos` é populado a partir de `SELECT * FROM alertas WHERE resolvido_em IS NULL`, **sem** filtrar por `fim_janela_debounce` expirado, restaurando `contagem`, `manifestado` e o fim da janela de contagem; teste de integração confirma que um Evento repetido chegando logo após reiniciar o Núcleo ainda é agrupado no `Alerta` existente, sem duplicar — inclusive quando a janela de contagem já expirou (nesse caso a contagem não muda, mas nenhum Alerta novo é criado).
  - [ ] 3.6 Implementar a função pura `processar_evento` (gates `ALERTAVEL`/`EPISODIO`/`CONTAGEM`/`MANIF`/`MODOSUP`/`CFGTIPO`)
    - Requisito: 2.1, 2.4, 6.1, 6.2, 6.3, 6.4, 6.6, 7.1, 7.2, 7.3, 7.4, 13.3.
    - Design: seção 5.2 (fluxograma completo e os parágrafos de precedência: Severidade decide se existe `Alerta`, episódio aberto suprime novo `Alerta`, janela só limita a contagem, Modo_Operação decide `manifestado`, `config_tipo_evento` só restringe dentro do que a Severidade já permite), seção 25 (Opção B).
    - Arquivos: `crates/core/src/atencao/politica.rs`.
    - Pronto: assinatura `processar_evento(alertas_abertos, evento, config, modo_operacao, agora: Instant) -> (novo_estado, AcoesEmitir)`, pura, sem I/O (Requisito 16.3/6.7) — o relógio é injetado, sem leitura de relógio de parede nem `sleep`. O retorno é um **conjunto** de efeitos (`AcoesEmitir` com campos `notificacao_visual`, `resposta_falada`, `atualizacao_contagem`, `recuperacao`, todos `Option`), e não zero-ou-uma: o nó `MARCAV` pode determinar notificação visual **e** Resposta_Falada no mesmo Evento Crítico, o que um `Option<AcaoEmitir>` não conseguiria representar (design seção 5.4, corrigido na 11ª iteração). O contrato de campos e a suíte de testes TDD que o fixa estão em `crates/core/tests/politica_atencao.rs`. Teste unitário com timestamps controlados (`Instant` fake, sem `sleep` real) cobre: Informativo nunca cria `Alerta`; Relevante/Crítico criam `Alerta` com `manifestado` conforme o Modo_Operação; debounce (P6, 300s padrão) agrupa ocorrências na mesma janela sem criar novo `Alerta`; **depois de `fim_contagem`, com o serviço ainda fora, nenhum `Alerta` novo é criado, nenhuma notificação é emitida e a contagem fica congelada**; manifestação tardia: `Alerta` criado com `manifestado = false` sob Concentração é manifestado no próximo Evento após voltar ao modo Normal, atualizando o `Alerta` existente para `manifestado = true` sem criar outro; `config_tipo_evento.permite_notificacao_visual/permite_resposta_falada = 0` nunca estende o que a Severidade já não permitiria.
  - [ ] 3.7 Implementar a regra "Resolvido" (nós `ABERTO`/`LIMPA`/`MANI`)
    - Requisito: 2.3, 6.5.
    - Design: seção 5.3 (fluxograma, nó `LIMPA` encerrando o episódio imediatamente ao resolver).
    - Arquivos: `crates/core/src/atencao/politica.rs`.
    - Pronto: uma recuperação só gera Alerta se o `Alerta` original tinha `manifestado = true` (inclusive quando o `true` veio de manifestação tardia); a entrada `(ServicoId, TipoEvento)` é removida de `AlertasAbertos` na mesma transação que marca `resolvido_em`, independentemente do tempo restante até `fim_contagem`. Teste unitário reproduz o caso do design: queda em t=0 (Alerta A), recuperação em t=50s, nova queda em t=60s — a nova queda deve abrir um Alerta B novo, nunca incrementar o Alerta A já resolvido.
  - [ ] 3.8 Teste unitário cobrindo as 5 regras do Requisito 6 numa suíte única
    - Requisito: 6.1, 6.2, 6.3, 6.4, 6.5, 6.7, 16.3.
    - Design: seção 5.4 ("A Política_Atenção é uma função pura... testes unitários que alimentam sequências de Eventos com timestamps controlados").
    - Arquivos: `crates/core/tests/politica_atencao.rs` (ou `src/atencao/politica.rs` com `#[cfg(test)]`, a critério de quem implementar).
    - Pronto: a suíte roda sem SQLite, sem D-Bus e sem rede (Requisito 16.3), e cobre nominalmente as 5 regras: Informativo, Relevante, Crítico, Repetido, Resolvido. `cargo test -p ciclops-core politica_atencao` passa de forma determinística (mesma entrada, mesma saída, sempre).
  - [ ] 3.9 Implementar a trait `NotificationSink` e a implementação real sobre `zbus`
    - Requisito: 8.1, 8.2, 8.3.
    - Design: seção 7 ("`NotificationSink` e os parâmetros reais da chamada `Notify`"), com a struct `NotificacaoParams` completa.
    - Arquivos: `crates/core/src/dbus/notificacoes.rs`.
    - Pronto: `notificar()` chama `Notify` via `zbus` com `app_name = "Ciclops"`, `summary`/`body` montados como `"<Severidade>: <Serviço>"`/`"<motivo> — via <Coletor>"`, `expire_timeout_ms = 0` sempre que a Severidade for Crítico (nunca expira por tempo, Requisito 8.3) e `-1` para Relevante. Teste de integração contra a sessão D-Bus real desta máquina confirma que uma notificação Crítica não recebe `expire_timeout`.
  - [ ] 3.10 Implementar o fallback para o backend do portal XDG de notificações
    - Requisito: 8.2 (dois caminhos equivalentes confirmados em requirements.md).
    - Design: seção 11 (linha "Notificação D-Bus (`Notify`)": "se `GetCapabilities`/`org.freedesktop.Notifications` some do barramento, cai para o backend do portal XDG").
    - Arquivos: `crates/core/src/dbus/notificacoes.rs`.
    - Pronto: se a chamada a `org.freedesktop.Notifications` falhar (serviço ausente do barramento), o `NotificationSink` real tenta `org.freedesktop.impl.portal.desktop.plasmanotify` antes de desistir; se ambos falharem, a falha é só logada (`tracing::error!`), o Evento já foi persistido antes (ordem fixada na tarefa 3.4) e nenhum pânico ocorre.
  - [ ] 3.11 Implementar a atualização de notificação já manifestada (`replaces_id`) ao agrupar
    - Requisito: 2.4, 6.4 ("atualizando a contagem exibida").
    - Design: seção 5.2 (parágrafo "Onde o Usuário de fato vê a contagem atualizada", caminho 1).
    - Arquivos: `crates/core/src/atencao/politica.rs` (efeito colateral em torno da função pura), `crates/core/src/dbus/notificacoes.rs`.
    - Pronto: ao agrupar um Evento repetido (nó `AGRUPA`) num `Alerta` com `manifestado = true` e `notificacao_dbus_id` salvo, o Núcleo chama `Notify` de novo com `replaces_id = notificacao_dbus_id`, atualizando o texto do corpo com a nova contagem (ex.: "3ª ocorrência"); se `manifestado = false`, nenhuma chamada D-Bus é feita (a contagem só muda no banco, visível depois no Console, Grupo 5). Depois de `fim_contagem` (ramo `REGISTRA`), nenhuma chamada `Notify` é feita — nem atualização, nem notificação nova. Na manifestação tardia (seção 5.2), a emissão usa `replaces_id = 0` e grava o `notificacao_dbus_id` retornado no `Alerta` já existente.
  - [ ] 3.12 Implementar `config_tipo_evento` e a aplicação do gate `CFGTIPO`
    - Requisito: 6.6, 13.3.
    - Design: seção 5.2 (nó `CFGTIPO`), seção 9.2 (colunas `permite_notificacao_visual`/`permite_resposta_falada`).
    - Arquivos: `crates/core/src/atencao/configuracao.rs`.
    - Pronto: a Severidade/debounce/regra de contagem de um `tipo_evento` vêm de `config_tipo_evento`, com precedência de `servicos_monitorados.debounce_segundos` quando não-`NULL` (Requisito 10.3 sobre 6.6); a restrição de `permite_notificacao_visual`/`permite_resposta_falada` só pode reduzir o que a Severidade já permitiria, nunca estender — teste unitário confirma que `permite_resposta_falada = 1` num `tipo_evento` Informativo não produz fala (o gate `ALERTAVEL` já bloqueia antes).
  - [ ] 3.13 Implementar o Modo_Operação em memória e o gate `MODOSUP`
    - Requisito: 7.1, 7.2, 7.3, 7.4.
    - Design: seção 5.2 (nó `MODOSUP`), seção 9.2 (tabela `configuracoes` para persistir o modo atual).
    - Arquivos: `crates/core/src/atencao/modo_operacao.rs`.
    - Pronto: o Modo_Operação (Normal/Concentração/Silencioso) é lido de `configuracoes` no bootstrap (padrão Normal) e mantido em memória; mudar o modo se aplica aos Eventos seguintes em até 1 segundo (Requisito 7.4) e **não emite notificação por si só nem rebaixa `manifestado`** — o próximo Evento de um `(ServicoId, TipoEvento)` com Alerta ainda não manifestado pode manifestá-lo tardiamente se o novo modo permitir (seção 5.2, nó `MANIF`). Teste unitário cobre as 3 supressões: Normal sem supressão; Concentração suprime Relevante mantendo Crítico; Silencioso suprime Informativo/Relevante mantendo Crítico.
  - [ ] 3.14 Implementar o Modo_Bordo: ícone `ksni` refletindo a pior Severidade ativa
    - Requisito: 17.1, 17.2.
    - Design: seção 8.3 (consulta `SELECT MAX(severidade)... WHERE alertas.resolvido_em IS NULL`, independentemente de `manifestado`; 4 variantes de ícone: neutro/informativo/relevante/crítico).
    - Arquivos: `crates/core/src/dbus/tray.rs`, `Cargo.toml` do `core` ganha `ksni`.
    - Pronto: o ícone é registrado em `org.kde.StatusNotifierWatcher` ao iniciar o Núcleo; a cor/variante reflete a pior Severidade entre todo `Alerta` com `resolvido_em IS NULL` (inclusive os com `manifestado = false`); nunca exibe avatar/rosto (Requisito 17.1). Teste manual descrito no corpo da tarefa (detecção visual real de tray não é automatizável em CI, conforme design seção 15); teste de integração automatizado cobre só a consulta SQL que decide a variante.
  - [ ] 3.15 Implementar o DBusMenu do Modo_Bordo (resumo rápido + atalho + seletor de modo)
    - Requisito: 17.3, 7.6 (Modo_Operação visível).
    - Design: seção 8.3 (`ItemIsMenu = true`, menu com resumo não clicável + ações "Abrir Console"/"Modo: ...").
    - Arquivos: `crates/core/src/dbus/tray.rs`.
    - Pronto: clicar no ícone abre o `DBusMenu` diretamente (sem `Activate`); o primeiro item mostra a pior Severidade e a contagem de Serviços_Monitorados com problema; os itens seguintes trocam o Modo_Operação (reaproveitando a tarefa 3.13) e abrem o Console (`spawn` de `ciclops-console`, mesmo que o binário completo só chegue no Grupo 5 — a ação já existe e falha de forma registrada em log se o binário ainda não existir nesta fase do desenvolvimento).
  - [ ] 3.16 Implementar o serviço D-Bus próprio `org.ciclops.Core` com `AbrirEntradaComando()`
    - Requisito: 9.1 (preparação; o atalho em si é testado na Capacidade 3).
    - Design: seção 8.3 ("Atalho de teclado... o Núcleo expõe um serviço D-Bus próprio e simples, `org.ciclops.Core`").
    - Arquivos: `crates/core/src/dbus/servico_core.rs`.
    - Pronto: `busctl --user call org.ciclops.Core /org/ciclops/Core org.ciclops.Core AbrirEntradaComando` funciona nesta máquina e, nesta fase, só loga que a chamada chegou (o `spawn` real do `ciclops-quickbar` é cabo da tarefa 4.8, Capacidade 3, já que o binário não existe ainda).
  - [ ] 3.17 Teste de integração ponta a ponta: queda → Alerta → recuperação sem duplicar
    - Requisito: 2.1, 2.2, 2.3, 2.4, 6.5.
    - Design: seção 14 ("Reinicialização do Núcleo com um episódio de Alerta em andamento" e "Serviço continua fora depois do fim da janela de debounce").
    - Arquivos: `crates/core/tests/queda_recuperacao_e2e.rs`.
    - Pronto: com um Coletor fake controlado pelo teste, simula: queda → Alerta emitido → 3 ocorrências repetidas dentro dos 300s de debounce (P6) agrupadas sem novo Alerta → **serviço continua fora além dos 300s: exatamente um Alerta aberto no banco, nenhuma notificação nova e contagem congelada no valor do fim da janela** → recuperação → Alerta de recuperação emitido uma única vez; depois, uma nova queda não reaproveita o episódio já resolvido (cobre a tarefa 3.7).
  - [ ] 3.18 Teste de integração do `NotificationSink` falso cobrindo o Requisito 8.3
    - Requisito: 8.3.
    - Design: seção 15 (linha "Notificação D-Bus", teste dedicado citado no design).
    - Arquivos: `crates/core/tests/notificacao_critica.rs`.
    - Pronto: gera um Evento Crítico sintético, captura o `NotificacaoParams` recebido por um `NotificationSink` de teste (grava, não chama D-Bus real) e falha o teste se `expire_timeout_ms != 0`.
  - [ ] 3.19 Ligar a Política_Atenção ao Motor_Eventos (persistência do Alerta e entrega dos efeitos)
    - Requisito: 2.1, 2.2, 2.3, 2.4, 6.1, 6.2, 6.3, 6.5, 8.1, 8.3.
    - Design: seção 5.2 (fluxograma completo), seção 5.3 (Resolvido), seção 5.4 (a função pura NÃO faz I/O — "quem persiste o Alerta e entrega os efeitos é o chamador"), seção 7 (`NotificationSink`), seção 9.2 (`alertas`).
    - Origem: tarefa acrescentada durante a execução — as Tasks 3.4/3.5/3.6/3.7 construíram as peças (persistência do Evento, `AlertasAbertos`, `processar_evento` pura, regra Resolvido), mas **nenhuma tarefa conecta a política ao motor**: `processar_evento` não é chamada por ninguém, a linha em `alertas` nunca é criada, `eventos.gerou_alerta` nunca passa a 1 e nenhum efeito (notificação visual, fala) é emitido. A Capacidade 2 só fecha com esta ligação.
    - Arquivos: `crates/core/src/eventos/motor.rs` (o `ProcessadorResultado`/`processar` que hoje só registra o Evento e agrupa a contagem), `crates/core/src/persistencia/` (gravar a linha de `alertas` e marcar `gerou_alerta` na mesma transação), `crates/core/src/dbus/notificacoes.rs` (efeitos via `notificar_em_tarefa`/`fechar_em_tarefa`, NUNCA a chamada bloqueante direta).
    - Pronto: para cada Evento classificado, o motor chama `processar_evento` com o `Modo_Operacao` vigente e o relógio injetado, e então (1) grava a linha em `alertas` quando a política decidiu abrir um episódio, marcando `eventos.gerou_alerta = 1` **na mesma transação**; (2) incrementa a contagem quando a política decidiu agrupar; (3) entrega os efeitos: `notificacao_visual` via `notificar_em_tarefa` (com `replaces_id` no caso de `atualizacao_contagem`), `resposta_falada` para a fila de TTS, e o fechamento da notificação original na recuperação. Ordem garantida: **persistir antes de notificar**. Nenhum efeito pode abortar o loop do motor (falha de notificação é logada, não fática). Teste de integração de ponta a ponta pela fila real do motor: queda → Alerta gravado + notificação emitida; repetição dentro da janela → contagem incrementada e notificação ATUALIZADA (não nova); serviço fora além da janela → nenhum Alerta novo, nenhuma notificação; recuperação → Alerta resolvido e notificação fechada.
  - [ ] 3.21 Ligar o efeito falado da Política_Atenção à fila real do `espeak-ng`
    - Requisito: 6.3 (Evento Crítico com voz habilitada gera Resposta_Falada), 13.4, 15.5.
    - Design: seção 6.5 (a fila `espeak-ng` com consumidor único), seção 5.2 (nó `MARCAV`).
    - Origem: tarefa acrescentada durante a execução — a Task 3.19 entregou o efeito falado pela seam `SumidouroFala` (definida em `crates/core/src/eventos/motor.rs`), porque a fila da Task 6.12 ainda não existia na base daquela tarefa. A seam é a fronteira certa (o motor decide, a entrega é abstraída), mas ela precisa ser ligada ao `FilaFala` real, e não a uma implementação nula.
    - Arquivos: `crates/core/src/main.rs` (ligar o `FilaFala` da 6.12 ao `EfeitosMotor.fala`), `crates/core/src/eventos/motor.rs` (seam), `crates/core/src/voz/tts.rs` (a fila).
    - Pronto: um Evento Crítico com voz habilitada **fala de verdade** pelo `espeak-ng` (verificável: a fila recebe o texto e um `espeak-ng` real é executado com `--stdin`); com a voz desabilitada, nada é falado e a resposta em texto permanece intacta (Req 15.5); a fila continua serializando (dois Eventos Críticos simultâneos não sobrepõem a fala, seção 6.5).
  - [ ] 3.22 Persistir a troca de Modo_Operação em `configuracoes`
    - Requisito: 7.4 (a troca se aplica aos Eventos seguintes em até 1 segundo, sem reiniciar o Núcleo), 7.6 (o modo atual é exibido no Console e no Modo_Bordo).
    - Design: seção 5.2 (nó `MODOSUP`), seção 8.3 (menu da bandeja com "Modo: Normal/Concentração/Silencioso").
    - Origem: tarefa acrescentada durante a execução — o `ModoOperacaoMemoria` (Task 3.13) carrega o modo de `configuracoes` no bootstrap, mas `definir()` altera só a memória; a troca feita pelo menu da bandeja (Task 3.15) portanto se perde ao reiniciar o Núcleo. O README da Task 8.4 documentou essa limitação.
    - Arquivos: `crates/core/src/atencao/modo_operacao.rs` (persistir na chave `modo_operacao`), `crates/core/src/dbus/tray.rs` (o menu da bandeja passa a persistir), `crates/core/src/main.rs` (ligação).
    - Pronto: trocar o modo pelo menu da bandeja grava `configuracoes.modo_operacao`; um reinício do Núcleo recarrega o modo persistido; a troca continua valendo para os Eventos seguintes em até 1 segundo, sem reiniciar (Req 7.4); o `modo_operacao` inválido ou ausente continua caindo em Normal.
  - [ ] 3.23 Checkpoint — garantir que todos os testes passam, perguntar ao usuário se houver dúvida.

---

## Grupo 4: Capacidade 3 — Consulta em texto "qual é o estado do ambiente"

- [ ] 4. Capacidade 3 — Consulta em texto sobre o estado do ambiente
  - [ ] 4.1 Definir a crate `ipc-proto` com o catálogo de mensagens NDJSON
    - Requisito: base de 3, 4, 5, 9, 12 — nenhum requisito testado isoladamente aqui.
    - Design: seção 8.1 (catálogo completo de mensagens: `comando_texto`, `resposta`, `evento_novo`, `estado_servico_mudou`, `modo_operacao_mudou`, `comando_voz_transcrito`, `consultar_estado_estrutural`/`estado_estrutural`, `consulta_contexto`/`contexto_evento`, `treinar_palavra_chave`/`palavra_chave_treinada`, `erro`).
    - Arquivos: `crates/ipc-proto/src/lib.rs` (um enum `Mensagem` com `#[serde(tag = "tipo")]` ou equivalente).
    - Pronto: `cargo tree -p ciclops-core` continua sem `nlu-client` nem SDK de LLM mesmo depois de `core` depender de `ipc-proto` (checagem estrutural do Requisito 16, já que `ipc-proto` em si não pode ter essas dependências). Teste de serialização/deserialização para cada variante do catálogo, sem depender de nenhum binário.
  - [ ] 4.2 Implementar o servidor do socket Unix no `ciclops-core`
    - Requisito: base de 3, 4, 5, 9, 12.
    - Design: seção 8.1 (`$XDG_RUNTIME_DIR/ciclops/core.sock`, `tokio::net::UnixListener`, mensagens NDJSON).
    - Arquivos: `crates/core/src/ipc/servidor.rs`.
    - Pronto: o Núcleo aceita múltiplas conexões simultâneas; cada linha recebida é um JSON `ipc-proto::Mensagem` válido processado de forma assíncrona; uma mensagem malformada ou com `tipo` desconhecido gera `{"tipo":"erro", ...}` para aquele `id` sem derrubar a conexão nem o processo (Requisito citado na seção 12 do design, tabela "Mensagens IPC recebidas pelo Núcleo"). Teste de integração com `tokio::net::UnixStream` real contra um socket temporário.
  - [ ] 4.3 Implementar o handler `consultar_estado_estrutural`/`estado_estrutural`
    - Requisito: 3.1, 3.2, 3.3.
    - Design: seção 8.1 (regra do campo `filtro`: `{"servico_nome": ...}` ou `{"todos": true}`, resposta com `nao_encontrado`).
    - Arquivos: `crates/core/src/ipc/consultas.rs`.
    - Pronto: para `filtro.servico_nome`, a busca é por nome case-insensitive e pode casar mais de um serviço; quando nada casa, `servicos` vem vazio e `nao_encontrado` lista o nome pedido (nunca um estado inferido, Requisito 3.2); a resposta inclui a hora da última verificação de cada serviço citado (Requisito 3.3). Teste de integração cobre ambos os filtros e o caso sem correspondência.
  - [ ] 4.4 Criar o binário `ciclops-quickbar` (egui/eframe) conectando ao socket ao nascer
    - Requisito: base de 9.1, 9.4; parte 1 de 3.4/5.4 (ver tarefa 6.11 para reaproveitamento na voz).
    - Design: seção 13.1 (stack `egui`/`eframe`, escolhida pelo tempo de inicialização), seção 8.2.
    - Arquivos: `crates/quickbar/src/main.rs`.
    - Pronto: ao `spawn`, o processo conecta ao socket Unix do Núcleo, desenha um campo de texto único e fecha ao enviar, cancelar (Esc) ou perder o foco; `Cargo.toml` do `quickbar` depende de `ipc-proto`, nunca o inverso.
  - [ ] 4.5 Implementar o fallback determinístico por padrão fixo (sem LLM) no quickbar
    - Requisito: 3.1, 3.2 (garantir que funciona mesmo sem LLM), 16 (não depende de rede).
    - Design: seção 8.4 ("Fallback sem LLM"): regex `estado (d[eo] )?(?P<nome>.+)`, `resumo|estado geral`, `o que (está|tá) com problema`, sintaxe `(?P<nome>...)` da crate `regex` padrão.
    - Arquivos: `crates/quickbar/src/fallback.rs`.
    - Pronto: as 3 intenções do catálogo fechado (estado de um serviço nomeado, resumo geral, lista do que está com problema) são reconhecidas por regex sem chamar nenhum provedor de LLM; se nenhum padrão casar, a resposta fixa é "não entendi a pergunta e o LLM está indisponível; tente 'estado de <serviço>' ou 'resumo'" (texto do design). Teste unitário cobre as 3 intenções e o caso de não-casamento, sem rede.
  - [ ] 4.6 Criar a crate `nlu-client` e integrá-la só em `ciclops-quickbar`
    - Requisito: 3.4 (LLM interpreta e formula a resposta), 16.1 (Núcleo nunca ganha dependência de LLM).
    - Design: seção 3.2 (`nlu-client`, "só quickbar/console a importam"), seção 8.4 (fluxo com LLM disponível, passos 1-2 e 5).
    - Arquivos: `crates/nlu-client/src/lib.rs`, `Cargo.toml` do `quickbar` ganha `nlu-client`.
    - Pronto: `nlu-client` faz 2 chamadas HTTP (`reqwest`) ao provedor configurado — classificar a intenção, depois formular a resposta a partir dos fatos recebidos; se o fallback da tarefa 4.5 já casou um padrão, o quickbar não chama `nlu-client` (o fallback é tentado primeiro, conforme a ordem do design). `cargo tree -p ciclops-core` continua sem `nlu-client` depois desta tarefa.
  - [ ] 4.7 Implementar o fluxo completo de pergunta por texto no quickbar
    - Requisito: 3.1, 3.2, 3.3, 3.4, 9.2, 9.3.
    - Design: seção 8.4 (os 6 passos do fluxo com LLM disponível), seção 8.2.
    - Arquivos: `crates/quickbar/src/fluxo_consulta.rs`.
    - Pronto: o Usuário digita um texto → fallback por regex tentado primeiro → se não casar e LLM disponível, `nlu-client` classifica a intenção → quickbar envia `consultar_estado_estrutural` ao Núcleo → recebe `estado_estrutural` → formula a resposta (template fixo no caminho de fallback, ou segunda chamada de LLM no caminho com LLM) → exibe na mesma janela. Teste de integração de ponta a ponta com o `ciclops-core` real escutando em socket temporário e sem nenhum provedor de LLM configurado (só o caminho de fallback).
  - [ ] 4.8 Ligar o atalho de teclado ao `spawn` real do quickbar
    - Requisito: 9.1, 9.4.
    - Design: seção 8.3 (atalho via `org.ciclops.Core`/`kglobalaccel`, configuração manual do Usuário na tela "Atalhos de teclado" do Plasma).
    - Arquivos: `crates/core/src/dbus/servico_core.rs` (completa a tarefa 3.16: agora faz `spawn` de `ciclops-quickbar` de fato).
    - Pronto: `AbrirEntradaComando()` faz `std::process::Command::new("ciclops-quickbar").spawn()`; medição manual (ou teste de integração com `Instant` ao redor da chamada) confirma que a janela aparece em até 300 ms (Requisito 9.4) — se a medição real mostrar que não é atingível de forma confiável por spawn a frio, aplicar o Plano B do design (seção 13.1: manter o processo residente e oculto, com o teto próprio de ≤ 40 MiB RSS / ≤ 0,5% CPU) e registrar a decisão nesta tarefa.
  - [ ] 4.9 Testes de integração da Capacidade 3 (Requisito 3 completo)
    - Requisito: 3.1, 3.2, 3.3, 3.4.
    - Design: seção 15 (linha "Interpretação por LLM e fallback").
    - Arquivos: `crates/quickbar/tests/consulta_estado.rs`.
    - Pronto: pergunta sobre serviço cadastrado → resposta cita hora da última verificação; pergunta sobre serviço inexistente → "não tenho esse dado", nunca um estado inventado (Requisito 3.2); fallback funciona com o provedor de LLM indisponível (servidor HTTP de teste que recusa a conexão), sem travar a resposta.
  - [ ] 4.10 Definir `falar_resposta` no catálogo IPC e handler no Núcleo
    - Requisito: 7.5, 16.1 (o cliente só pede; a decisão de falar fica no Núcleo).
    - Design: seção 8.1 (catálogo NDJSON, nova mensagem `{"tipo":"falar_resposta","id":"<uuid>","texto":"..."}` enviada do cliente ao Núcleo), seção 8.4 (passos 6–7), seção 6.5 (fila `espeak-ng` compartilhada).
    - Arquivos: `crates/ipc-proto/src/lib.rs` (nova variante `Mensagem::FalarResposta`), `crates/core/src/ipc/servidor.rs` (handler).
    - Pronto: teste de serialização da nova mensagem e teste de integração com `UnixStream` real: ao receber `falar_resposta`, o Núcleo consulta o `Modo_Operação` vigente e produz o efeito `AcaoEmitir::FalarTexto(texto)` — Normal com voz habilitada produz o efeito, Concentração/Silencioso não; em nenhum caso cria `Evento`, `Alerta` ou notificação visual. **A ligação desse efeito à fila real de `espeak-ng` acontece na tarefa 6.15, depois que a fila existir (tarefa 6.12); até lá o teste usa um coletor de efeitos falso.** `cargo tree -p ciclops-core` continua sem `nlu-client`.
  - [ ] 4.11 Ligar o fluxo de pergunta à janela do quickbar (exibir a resposta)
    - Requisito: 3.1, 3.2, 3.3, 3.4, 9.2, 9.3.
    - Design: seção 8.4 (passos 1–6: o cliente exibe a resposta na MESMA janela), seção 8.2.
    - Origem: tarefa acrescentada durante a execução — a Task 4.7 implementou `fluxo_consulta.rs` mas o `main.rs` da janela (Task 4.4) continua só enviando `comando_texto` ao Núcleo e descartando a conexão, sem exibir a resposta. Sem este ligamento, o Requisito 9.2/9.3 não é atendido (a resposta existe, mas o Usuário não a vê).
    - Arquivos: `crates/quickbar/src/main.rs` (a janela egui/eframe), `crates/quickbar/src/fluxo_consulta.rs` (o fluxo já implementado).
    - Pronto: ao enviar, a janela executa o fluxo da tarefa 4.7 (fallback por regex primeiro; `nlu-client` só se não casar; `consultar_estado_estrutural` ao Núcleo; formulação; e `falar_resposta` quando a voz estiver habilitada e o modo permitir — este último passo é da tarefa 6.15) e **exibe o texto resultante na mesma janela**, em vez de fechar. A janela continua fechando em cancelar (Esc) ou perder o foco. O texto exibido é exatamente o que seria falado. Teste de integração: pergunta sobre serviço cadastrado → a resposta aparece com a hora da última verificação; pergunta sobre serviço inexistente → "não tenho esse dado", nunca um estado inventado (Req 3.2); provedor de LLM indisponível → o caminho de fallback responde sem rede.
  - [ ] 4.13 Unificar os helpers de caminho do socket em `ipc-proto`
    - Requisito: base de 3.1, 4.1, 9.1 (o socket é o contrato entre o Núcleo e as superfícies).
    - Design: seção 8.1 (o socket vive em `$XDG_RUNTIME_DIR/ciclops/core.sock`).
    - Origem: tarefa acrescentada durante a execução — o revisor da Task 4.4/5.1 pointed out that `diretorio_runtime`, `caminho_socket_em` e `caminho_socket` estão **duplicados** em `crates/quickbar/src/main.rs` e `crates/console/src-tauri/src/main.rs`, com risco de divergirem (o quickbar e o Console passariam a procurar o socket em lugares diferentes).
    - Arquivos: `crates/ipc-proto/src/lib.rs` (os helpers canônicos), `crates/quickbar/src/main.rs` e `crates/console/src-tauri/src/main.rs` (passam a usar os canônicos; remover as cópias).
    - Pronto: existe **uma** implementação dos helpers, usada pelo quickbar, pelo Console e pelo Núcleo; os três resolvedem o mesmo caminho para o mesmo `$XDG_RUNTIME_DIR`; teste cobrindo o caminho canônico e o fallback (sem `XDG_RUNTIME_DIR`) prova que as três superfícies concordam.
  - [ ] 4.14 Checkpoint — garantir que todos os testes passam, perguntar ao usuário se houver dúvida.

---

## Grupo 5: Capacidade 4 — Console com histórico, gestão, notas, chat e permissões

- [ ] 5. Capacidade 4 — Console_Pessoal
  - [ ] 5.1 Criar o esqueleto do `ciclops-console` (Tauri) sem bandeja
    - Requisito: 14.7 (zero custo com a janela fechada).
    - Design: seção 13.2 (Tauri, `webkit2gtk-4.1`, desabilitar qualquer comportamento de bandeja).
    - Arquivos: `crates/console/src-tauri/src/main.rs`, `crates/console/` (frontend HTML/CSS/JS mínimo).
    - Pronto: o processo conecta ao socket Unix ao abrir e termina por completo ao fechar a janela (nenhum processo remanescente, verificável por `pgrep ciclops-console` após fechar); nenhuma opção de "minimizar para a bandeja" habilitada.
  - [ ] 5.2 Tela de histórico: listar o Registro_Eventos com os campos do Requisito 4.1
    - Requisito: 4.1.
    - Design: seção 9.2 (`JOIN eventos`/`alertas` para a coluna `contagem`), seção 5.2 ("Onde o Usuário de fato vê a contagem atualizada", caminho 2).
    - Arquivos: `crates/console/src-tauri/src/historico.rs`, tela correspondente no frontend.
    - Pronto: cada linha mostra Serviço/origem, Coletor, tipo de Evento, Severidade, hora e se gerou Alerta (`eventos.gerou_alerta`), com a contagem do `Alerta` agrupador via `JOIN`. Teste de integração popula eventos de teste e confirma os campos exibidos.
  - [ ] 5.3 Busca/filtro do Registro_Eventos
    - Requisito: 4.2.
    - Design: seção 9.2 (índice `idx_eventos_busca`, já cobre `servico_id, tipo_evento, severidade, ocorrido_em`).
    - Arquivos: `crates/console/src-tauri/src/historico.rs`.
    - Pronto: filtros combináveis por Serviço_Monitorado, tipo de Evento, Severidade e intervalo de tempo, usando o índice já existente (sem nova migração). Teste de integração cobre cada filtro isoladamente e combinado.
  - [ ] 5.4 Detalhe de Evento selecionado
    - Requisito: 4.3.
    - Design: seção 9.2 (`eventos.dados_brutos_json`).
    - Arquivos: tela de detalhe no frontend, handler correspondente no backend Tauri.
    - Pronto: selecionar um Evento exibe `dados_brutos_json` por completo, sem truncar, mais os campos já listados na tarefa 5.2.
  - [ ] 5.5 IPC em tempo real: assinar `evento_novo`/`estado_servico_mudou`/`modo_operacao_mudou`
    - Requisito: 10.5 (atualização em até 5s), 7.6 (Modo_Operação visível).
    - Design: seção 8.2 ("`ciclops-console`: conecta ao socket ao abrir e mantém a conexão... recebendo o fluxo de `evento_novo`/`estado_servico_mudou`").
    - Arquivos: `crates/console/src-tauri/src/assinatura.rs`.
    - Pronto: o histórico (tarefa 5.2) e a lista de Serviços_Monitorados (tarefa 5.9) atualizam a UI em até 5 segundos após o Núcleo emitir a mensagem correspondente, sem sondagem (poll) — a conexão IPC já aberta empurra a atualização.
  - [ ] 5.6 Formulário de cadastro de Serviço_Monitorado com validação
    - Requisito: 10.1, 10.4.
    - Design: seção 12 (tabela de validação: identificador não vazio, tipo válido, intervalo ≥ 1s, `timeout_segundos` ≥ 1s, `url`/`metodo`/`porta`/`padrao` de regex por tipo).
    - Arquivos: `crates/core/src/ipc/gestao_servicos.rs` (handler de cadastro), tela de formulário no frontend.
    - Pronto: cadastro válido grava em `servicos_monitorados` e começa a ser verificado no próximo ciclo; cadastro inválido (qualquer um dos 4 casos do Requisito 10.4) é recusado com o motivo, mantendo os dados digitados no formulário (responsabilidade do frontend). Teste de integração cobre os 3 tipos permitidos (processo/systemd/http, ver Observação 1) e cada caso de recusa.
  - [ ] 5.7 Remover Serviço_Monitorado
    - Requisito: 10.2.
    - Design: seção 7 (`integracoes_habilitadas` é diferente disto — aqui é por Serviço_Monitorado individual, coluna `ativo`).
    - Arquivos: `crates/core/src/ipc/gestao_servicos.rs`.
    - Pronto: marcar `ativo = 0` interrompe a verificação periódica em até 10 segundos (o próximo ciclo de `tokio::time::interval` já não despacha); os Eventos já registrados desse Serviço_Monitorado permanecem no Registro_Eventos (não há `DELETE` em `eventos`).
  - [ ] 5.8 Editar intervalo, debounce (override) e configuração por tipo de Evento de um Serviço_Monitorado
    - Requisito: 10.3.
    - Design: seção 9.2 (precedência de `servicos_monitorados.debounce_segundos` sobre `config_tipo_evento.debounce_segundos`).
    - Arquivos: `crates/core/src/ipc/gestao_servicos.rs`.
    - Pronto: alterar `intervalo_segundos`/`debounce_segundos` (ou limpar o override gravando `NULL` explicitamente) aplica-se às verificações seguintes sem reiniciar o Núcleo; teste de integração confirma a precedência (override não-`NULL` vence; `NULL` usa o valor global do tipo).
  - [ ] 5.9 Listar Serviços_Monitorados com estado atual e hora da última verificação
    - Requisito: 10.5.
    - Design: seção 9.2 (`estado_servico`), tarefa 5.5 (tempo real).
    - Arquivos: tela de lista no frontend, handler de leitura no backend Tauri.
    - Pronto: a lista reflete `estado_servico` atualizado em até 5 segundos após cada nova verificação (reusa a assinatura da tarefa 5.5).
  - [ ] 5.10 Notas: criar, visualizar, editar e excluir
    - Requisito: 11.1, 11.2, 11.3.
    - Design: seção 9.2 (tabela `notas`, `CHECK (length(texto) <= 2000)`).
    - Arquivos: `crates/core/src/ipc/notas.rs`, tela de notas no frontend.
    - Pronto: uma nota pode ser associada a um Evento, um Serviço_Monitorado ou um caminho de arquivo; ao visualizar qualquer um dos três com nota associada, a nota aparece junto; editar/excluir mantém a associação original até alteração explícita. Teste de integração cobre os 3 tipos de associação e o limite de 2000 caracteres (seção 12 do design).
  - [ ] 5.11 Tela de permissões: listar permissões por Coletor/Integração e desabilitar
    - Requisito: 13.1, 13.2.
    - Design: seção 7 (`Permissao` por Coletor), seção 9.2 (`integracoes_habilitadas`).
    - Arquivos: `crates/core/src/ipc/permissoes.rs`, tela de permissões no frontend.
    - Pronto: cada Coletor/Integração habilitado lista as permissões que `Coletor::permissoes()` declara (ex.: "ler estado de processo", "acessar rede"); desabilitar um tipo inteiro interrompe sua execução em até 10 segundos (reusa a tarefa 2.5, gate já implementado no `RegistroColetores`).
  - [ ] 5.12 Tela de configuração por tipo de Evento (Severidade, debounce, visual/fala)
    - Requisito: 6.6, 13.3.
    - Design: seção 9.2 (`config_tipo_evento`), seção 12 (faixas válidas).
    - Arquivos: `crates/core/src/ipc/configuracao_tipo_evento.rs`, tela correspondente no frontend.
    - Pronto: alterar Severidade/debounce/`permite_notificacao_visual`/`permite_resposta_falada` de um `tipo_evento` aplica-se sem reiniciar o Núcleo (lido a cada classificação, não em cache de bootstrap); o formulário só oferece os valores válidos de `regra_contagem` (hoje só `'incrementa_unico'`) e de Severidade (3 valores), sem caminho para enviar um valor inválido por IPC (o `CHECK` do esquema é a salvaguarda final).
  - [ ] 5.13 Toggle de voz no Console (preparação para a Capacidade 5)
    - Requisito: 13.4.
    - Design: seção 6.4 (transições `SemVoz`↔`WakeWordAtivo`), caso de borda da seção 14 ("Usuário desabilita a voz enquanto o STT está carregado").
    - Arquivos: `crates/core/src/ipc/config_voz.rs`, controle no frontend do Console.
    - Pronto: nesta fase (antes do Grupo 6 existir de fato), o toggle grava a preferência em `configuracoes` e expõe o método/mensagem IPC que o Grupo 6 vai consumir; teste de integração confirma que a preferência persiste e é lida no bootstrap. A integração real com o Motor_WakeWord/STT (liberar recursos em até 5s) é concluída na tarefa 6.13.
  - [ ] 5.14 Implementar o Chat_Contextual
    - Requisito: 12.1, 12.2, 12.3, 12.4.
    - Design: seção 8.1 (`consulta_contexto`/`contexto_evento`, regra de seleção: mesmo `servico_id`, até 10 antes/10 depois, limite de 20), seção 13.2 ("Chat_Contextual roda dentro do processo do Console").
    - Arquivos: `crates/console/src-tauri/src/chat.rs`, `Cargo.toml` do `console` ganha `nlu-client`, tela de chat no frontend.
    - Pronto: o Console pede `consulta_contexto` ao Núcleo (fatos puros, sem LLM do lado do Núcleo) e só então chama `nlu-client` para formular a explicação; se o provedor estiver indisponível, o Console exibe que o chat está indisponível sem afetar o Modo_Bordo nem o Motor_Eventos (Requisito 12.4) — teste de integração derruba o servidor HTTP de teste do LLM e confirma que o Núcleo continua respondendo normalmente a `consultar_estado_estrutural` ao mesmo tempo.
  - [ ] 5.15 Exibir e trocar o Modo_Operação no Console
    - Requisito: 7.6.
    - Design: seção 8.3 (mesmo conceito do menu do tray, tarefa 3.15, agora na superfície do Console).
    - Arquivos: tela de configurações no frontend, handler compartilhado com a tarefa 3.13.
    - Pronto: o Console mostra o Modo_Operação atual sempre que a tela é aberta e permite trocá-lo, reusando o mesmo handler em memória da tarefa 3.13 (sem duplicar estado).
  - [ ] 5.16 Testes de integração de ponta a ponta do Console
    - Requisito: 4, 10, 11, 12, 13 (cobertura cumulativa).
    - Design: seção 15 (linha "IPC").
    - Arquivos: `crates/console/tests/console_e2e.rs`.
    - Pronto: com o `ciclops-core` real escutando num socket temporário, cobre: cadastro → aparecimento na lista em até 5s; criação de nota → aparece ao reabrir o Evento associado; desabilitar uma integração → Coletor para de rodar em até 10s; chat indisponível não afeta consulta de estado simultânea.
  - [ ] 5.17 Checkpoint — garantir que todos os testes passam, perguntar ao usuário se houver dúvida.

---

## Grupo 6: Capacidade 5 — Wake word e STT sob demanda

- [ ] 6. Capacidade 5 — Wake word e STT sob demanda
  - [ ] 6.1 Integrar `cpal` para captura contínua de áudio no `ciclops-core`
    - Requisito: base de 5.1, 15.1.
    - Design: seção 3.1 (escolha de `cpal`, abstrai ALSA/Pulse/PipeWire), seção 10 (buffer de ring de poucos segundos a 16 kHz mono, centenas de KiB).
    - Arquivos: `crates/core/src/voz/captura.rs`, `Cargo.toml` do `core` ganha `cpal`.
    - Pronto: um stream `cpal` é aberto ao habilitar a voz (Requisito 13.4) e entrega frames PCM16 16 kHz mono por canal assíncrono (sem busy-loop, conforme a análise de CPU da seção 10 do design); teste manual de captura (microfone real) documentado na tarefa, já que áudio real não é determinístico em CI (seção 15 do design).
  - [ ] 6.2 Integrar `rustpotter`: treino a partir de amostras e carregamento do modelo
    - Requisito: 5.1, 15.1, P18 (palavra configurável pelo Usuário).
    - Design: seção 4 (decisão final `rustpotter`), "Fluxo de treino da Palavra_Chave" (persistência em `~/.local/share/ciclops/wakeword.model`).
    - Arquivos: `crates/core/src/voz/wakeword.rs`, `Cargo.toml` do `core` ganha `rustpotter`.
    - Pronto: a partir de 3 a 5 amostras de áudio (PCM16, 1-4s cada), o modelo é treinado e persistido fora do SQLite; ao iniciar com um modelo já treinado presente, o Motor_WakeWord carrega esse modelo automaticamente. Teste de integração usa amostras sintéticas (tom gravado) para validar o fluxo de treino sem depender da voz real do desenvolvedor.
  - [ ] 6.3 Implementar `treinar_palavra_chave`/`palavra_chave_treinada` no IPC, acionado pelo Console
    - Requisito: P18 (fluxo de treino), 13.4 (voz é recurso opcional configurável).
    - Design: seção 4 ("Fluxo de treino da Palavra_Chave"), seção 8.1 (mensagens Base64, distintas do framing binário da seção 6.3).
    - Arquivos: `crates/core/src/ipc/treino_palavra_chave.rs`, tela de treino no Console (`crates/console`).
    - Pronto: o Console grava 3-5 amostras curtas, envia Base64 pelo socket NDJSON (nunca pelo canal do `ciclops-sttd`); o Núcleo decodifica, treina com `rustpotter` (tarefa 6.2) e responde `palavra_chave_treinada` ou `erro` com o motivo se o áudio for insuficiente/ruim, sem salvar um modelo de baixa qualidade.
  - [ ] 6.4 Loop de detecção contínua da Palavra_Chave sem exigir STT carregado
    - Requisito: 5.1, 15.1.
    - Design: seção 6.4 (estado `WakeWordAtivo`), Requisito 5.1 citado literalmente.
    - Arquivos: `crates/core/src/voz/wakeword.rs`.
    - Pronto: enquanto a voz está habilitada, o Motor_WakeWord processa os frames do stream `cpal` continuamente, sem nunca carregar nem fazer `spawn` do `ciclops-sttd`; verificado por teste de integração que confirma a ausência do processo `ciclops-sttd` durante toda a janela de escuta passiva.
  - [ ] 6.5 Abrir a Janela_Escuta ao detectar a Palavra_Chave
    - Requisito: 5.2, 14.5 (latência p95 ≤ 300 ms, P12).
    - Design: seção 6.4 (transição `WakeWordAtivo → JanelaEscuta`), seção 10 (justificativa da latência: "é só redirecionamento de buffer, sem IPC nem D-Bus no caminho crítico").
    - Arquivos: `crates/core/src/voz/janela_escuta.rs`.
    - Pronto: ao detectar a Palavra_Chave, a captura do Comando_Voz começa redirecionando o mesmo buffer de áudio já em captura, sem round-trip de IPC; um registro de tempo interno (`Instant`) entre a detecção e a abertura da Janela_Escuta alimenta a medição do Requisito 14.5 (consolidada na tarefa 7.5).
  - [ ] 6.6 Timeout de 8 segundos sem fala na Janela_Escuta
    - Requisito: 5.5.
    - Design: seção 6.4 (transição `JanelaEscuta → WakeWordAtivo`, "tempo esgotado sem fala — STT nunca chega a ser acionado").
    - Arquivos: `crates/core/src/voz/janela_escuta.rs`.
    - Pronto: se nenhum Comando_Voz é capturado em 8 segundos (padrão), a Janela_Escuta encerra sem acionar o STT e um Evento Informativo `'voz_tempo_esgotado'` é registrado (já semeado em `config_tipo_evento`, tarefa 1.6). Teste de integração confirma que `ciclops-sttd` nunca é `spawn`ado nesse caminho.
  - [ ] 6.7 Criar `ciclops-sttd`: protocolo enquadrado por tamanho e `whisper-rs`
    - Requisito: 5.3, 15.2, 15.3.
    - Design: seção 6.1 (por que processo filho), seção 6.2 (decisão: whisper.cpp "base" multilíngue), seção 6.3 (framing `u32` little-endian + payload, handshake de modelo carregado).
    - Arquivos: `crates/sttd/src/main.rs`, `Cargo.toml` do `sttd` ganha `whisper-rs`.
    - Pronto: `ciclops-sttd` lê frames de áudio enquadrados por tamanho do `stdin`, carrega o modelo "base" multilíngue uma única vez na inicialização, confirma "pronto" por mensagem de handshake, transcreve e devolve o texto (ou erro) enquadrado por tamanho no `stdout`. Teste de integração usa um áudio de referência curto e confirma uma transcrição não vazia em português.
  - [ ] 6.8 Supervisor do `ciclops-sttd` no Núcleo (spawn, envio de áudio, recepção de texto)
    - Requisito: 5.3.
    - Design: seção 6.3 (`std::process::Command`, pipes), seção 6.4 (`JanelaEscuta → SttCarregando → SttAtivo`).
    - Arquivos: `crates/core/src/voz/supervisor_sttd.rs`.
    - Pronto: ao a Janela_Escuta terminar de capturar o Comando_Voz (não antes), o Núcleo faz `spawn` de `ciclops-sttd`, aguarda o handshake de modelo carregado, envia o áudio capturado e recebe a transcrição; a UX considera "STT pronto" só a partir do handshake, nunca do instante do `spawn` (texto literal do design 6.3).
  - [ ] 6.9 Encerramento gracioso com `SIGKILL` de reforço por ociosidade (120s, P7)
    - Requisito: 5.6, 14.6.
    - Design: seção 6.3 ("Ociosidade: ... envia um pedido de encerramento gracioso pelo pipe; se o filho não sair em 2 segundos, o Núcleo envia `SIGKILL`"), seção 6.1 (devolução de memória garantida pelo kernel).
    - Arquivos: `crates/core/src/voz/supervisor_sttd.rs`.
    - Pronto: sem novo Comando_Voz por 120 segundos (P7, configurável), o Núcleo envia o pedido gracioso; se o processo não sair em 2 segundos, recebe `SIGKILL`; o RSS do Núcleo volta à faixa de repouso com wake word (tarefa 7.3) em até 10 segundos após o limite de 120s (Requisito 14.6) — teste de integração mede o tempo total do ciclo.
  - [ ] 6.10 Tratar morte inesperada do `ciclops-sttd`
    - Requisito: 5.3 (nunca inventar transcrição).
    - Design: seção 6.3 ("Se o filho morrer inesperadamente... registra um Evento Informativo de 'STT indisponível', responde ao Usuário em texto informando a falha").
    - Arquivos: `crates/core/src/voz/supervisor_sttd.rs`.
    - Pronto: se `ciclops-sttd` morre com uma transcrição em andamento, o Núcleo trata como falha recuperável — Evento Informativo registrado, resposta em texto ao Usuário informando a falha (nunca uma transcrição inventada), e volta ao estado `WakeWordAtivo` sem o filho; a próxima detecção de Palavra_Chave tenta um novo `spawn`. Teste de integração mata o processo filho de teste no meio de uma transcrição simulada.
  - [ ] 6.11 Encaminhar `comando_voz_transcrito` ao `ciclops-quickbar`, reaproveitando o pipeline da Capacidade 3
    - Requisito: 5.4, 9.3.
    - Design: seção 8.1 ("`comando_voz_transcrito`... o quickbar já está conectado quando a transcrição termina"), seção 8.2.
    - Arquivos: `crates/core/src/voz/supervisor_sttd.rs` (empurra a mensagem), `crates/quickbar/src/fluxo_consulta.rs` (trata o texto recebido exatamente como texto digitado, reusando a tarefa 4.7).
    - Pronto: ao detectar a Palavra_Chave, o Núcleo já fez `spawn` de `ciclops-quickbar` para feedback visual "ouvindo"; quando a transcrição termina, o texto chega por essa mesma conexão e entra no fluxo da tarefa 4.7 sem nenhum caminho de decisão diferente de um comando digitado (Requisito 9.3). Teste de integração de ponta a ponta: Palavra_Chave sintética → áudio de Comando_Voz sintético → resposta em texto no quickbar.
  - [ ] 6.12 Implementar a Resposta_Falada via `espeak-ng` com fila de serialização
    - Requisito: 6.3 (Evento Crítico com voz habilitada gera Resposta_Falada).
    - Design: seção 6.5 (invocação `--stdin`, não `-f -`; fila `tokio::sync::mpsc` consumida por uma única tarefa, `.wait()` entre itens).
    - Arquivos: `crates/core/src/voz/tts.rs`.
    - Pronto: ao decidir emitir Resposta_Falada (nó `MARCAV` da tarefa 3.6), o Núcleo nunca chama `spawn` diretamente — envia a um canal `mpsc` consumido por uma tarefa única que chama `tokio::process::Command::new("espeak-ng").arg("-v").arg("pt-br").arg("--stdin")` com o texto escrito no `stdin`, nunca como argumento de linha de comando bruto; dois Eventos Críticos quase simultâneos nunca sobrepõem fala (teste de integração dispara 2 Eventos Críticos em sequência rápida e confirma que o segundo só começa depois que o primeiro processo termina).
  - [ ] 6.13 Concluir o toggle de voz: liberar recursos em até 5 segundos
    - Requisito: 13.4, 15.5.
    - Design: seção 14 ("Usuário desabilita a voz enquanto o STT está carregado: transição direta `SttAtivo → SemVoz`"), seção 6.4.
    - Arquivos: `crates/core/src/voz/wakeword.rs`, `crates/core/src/voz/supervisor_sttd.rs` (consomem a preferência gravada na tarefa 5.13).
    - Pronto: desabilitar a voz encerra `ciclops-sttd` imediatamente (sem esperar os 120s de ociosidade) se estiver ativo, e libera o stream `cpal`, tudo em até 5 segundos (Requisito 13.4); desabilitar a voz nunca impede os Requisitos 3/9 (comando por texto continua funcionando, Requisito 15.5) — teste de integração confirma a consulta por texto funcionando com a voz desabilitada no meio do teste.
  - [ ] 6.14 Testes de ciclo de vida completo da voz (Requisito 5/15 completos)
    - Requisito: 5.1, 5.2, 5.3, 5.4, 5.5, 5.6, 15.1, 15.2, 15.3, 15.4, 15.5.
    - Design: seção 6.4 (diagrama de estados completo), seção 15 (linha "Wake word / STT").
    - Arquivos: `crates/core/tests/ciclo_de_vida_voz.rs`, usando um `ciclops-sttd` de teste que devolve texto fixo (conforme o design recomenda para determinismo em CI).
    - Pronto: cobre as transições do diagrama de estados da seção 6.4 de ponta a ponta: `SemVoz → WakeWordAtivo → JanelaEscuta → SttCarregando → SttAtivo → SttDescarregando → WakeWordAtivo`, incluindo o atalho `JanelaEscuta → WakeWordAtivo` (timeout de 8s) e `WakeWordAtivo/SttAtivo → SemVoz` (desabilitar voz).
  - [ ] 6.15 Ligar a entrega falada da resposta ao `falar_resposta` no quickbar e no Console
    - Requisito: 7.5, 5.4, 9.3, 13.4, 15.5.
    - Design: seção 8.4 (passos 6–7: texto primeiro, fala opcional), seção 6.5 (fila de TTS), seção 26 (decisão posterior).
    - Arquivos: `crates/quickbar/src/fluxo_consulta.rs`, `crates/console/src-tauri/src/historico.rs` ou handler equivalente da resposta, testes em ambos.
    - Pronto: depois de exibir o texto da resposta (passo 6), o cliente envia `falar_resposta` com **exatamente** o texto exibido, pelo mesmo socket já aberto; a resposta continua visível mesmo se a fala for suprimida pelo modo (Concentração/Silencioso) ou pela voz desabilitada. Teste de integração com o Núcleo real e `NotificationSink`/TTS falsos cobre: Normal + voz habilitada → texto exibido e um item na fila de TTS; Concentração → texto exibido e nenhum item na fila; voz desabilitada → texto exibido e nenhum item na fila; comando por voz (Requisito 5.4) usa o mesmo caminho do comando digitado (Requisito 9.3).
  - [ ] 6.16 Ligar o supervisor do `ciclops-sttd` ao fluxo de voz do Núcleo
    - Requisito: 5.3, 5.4, 14.6 (o RSS volta à faixa de repouso em até 10 s após o fim do comando).
    - Design: seção 6.3 (o `spawn` do filho, o handshake como sinal de "pronto"), seção 6.4 (as transições `JanelaEscuta → SttCarregando → SttAtivo → SttDescarregando → WakeWordAtivo`).
    - Origem: tarefa acrescentada durante a execução — o supervisor (Task 6.8) e o laço de detecção (Task 6.4) existem, mas o **Núcleo ainda não faz `spawn` do `ciclops-sttd` por conta própria**: o teste da Task 7.4 precisou enviar o comando sintético direto ao binário real pelo protocolo real, porque não existe caminho no Núcleo que dispare o spawn a partir da captura do comando de voz.
    - Arquivos: `crates/core/src/voz/supervisor_sttd.rs`, `crates/core/src/voz/janela_escuta.rs` (o disparo), `crates/core/src/main.rs` (a ligação).
    - Pronto: ao fim da janela de escuta com comando capturado, o **Núcleo** faz `spawn` do `ciclops-sttd`, aguarda o handshake (o "pronto" é o handshake, nunca o instante do `spawn`), envia o áudio capturado e recebe a transcrição; a transcrição entra no mesmo fluxo de texto do quickbar (Requisito 5.4); sem comando capturado, **nenhum** `spawn` acontece; o encerramento por ociosidade (Task 6.9) devolve o RSS à faixa de repouso em até 10 s (Req 14.6). Teste de integração: um comando sintético percorre o caminho real do Núcleo (captura → spawn → handshake → áudio → texto), com o `ciclops-sttd` de teste devolvendo texto fixo.
  - [ ] 6.17 Ligar o laço de detecção ao bootstrap do Núcleo
    - Requisito: 5.1 (a Palavra_Chave ativa a escuta), 13.4 (o laço só roda com a voz habilitada), 14.2/14.4 (o motor do wake word entra no orçamento de RSS/CPU em repouso).
    - Design: seção 6.4 (as transições `SemVoz → WakeWordAtivo → JanelaEscuta`), seção 4 (o motor de wake word fica dentro do Núcleo), seção 10 (o orçamento do motor ativo).
    - Origem: tarefa acrescentada durante a execução — a Task 6.4 entregou o laço de detecção contínua (`wakeword::LoopDeteccao`, com os 5 testes de integração) e o agente de merge registrou explicitamente que **o laço ainda não está ligado ao bootstrap do Núcleo**: nada inicia a captura nem o laço quando a voz é habilitada.
    - Arquivos: `crates/core/src/main.rs` (bootstrap: criar o `ModoOperacaoMemoria`/`VozHabilitadaMemoria`, abrir a captura e iniciar o laço quando a voz estiver habilitada), `crates/core/src/voz/wakeword.rs`, `crates/core/src/voz/captura.rs`.
    - Pronto: com a voz habilitada, o Núcleo abre a captura e roda o laço de detecção; com a voz desabilitada, nenhum quadro é capturado nem processado (Req 13.4); a detecção abre a Janela_Escuta (Task 6.5) pelo mesmo caminho que os testes da 6.4 exercitam; desabilitar a voz durante a operação libera o dispositivo de áudio em até 5 segundos (Req 13.4). Teste de integração: com a voz habilitada e um Evento de detecção sintético, o laço processa o quadro e dispara a abertura da janela; com a voz desabilitada, nada é capturado.
  - [ ] 6.18 Checkpoint — garantir que todos os testes passam, perguntar ao usuário se houver dúvida.

---

## Grupo 7: Desempenho de ponta a ponta e garantia estrutural "sem rede/LLM"

- [ ] 7. Desempenho de ponta a ponta e garantia estrutural
  - [ ] 7.1 Implementar o harness de medição via `/proc`
    - Requisito: base de 14.1 a 14.6, 14.8.
    - Design: seção 10.1 (leitura de `VmRSS` em `/proc/<pid>/status`, `utime`+`stime` em `/proc/<pid>/stat` convertidos por `sysconf(_SC_CLK_TCK)`).
    - Arquivos: `crates/core/tests/apoio/medicao_proc.rs` (ou crate de teste compartilhada entre `core` e `sttd`, a critério de quem implementar).
    - Pronto: funções `ler_rss_kib(pid)` e `ler_cpu_percentual(pid, janela)` testadas contra o próprio processo de teste, sem nenhuma crate de profiling, só leitura de `/proc` (portátil entre máquinas Linux).
  - [ ] 7.2 Teste automatizado: RSS em repouso sem voz ≤ 25 MiB (Requisito 14.1, P8)
    - Requisito: 14.1.
    - Design: seção 10 (linha "RSS do Núcleo em repouso, sem voz"), P16 (janela de 10 minutos), P8.
    - Arquivos: `crates/core/tests/desempenho_repouso.rs`.
    - Pronto: inicia `ciclops-core` real sem Motor_WakeWord carregado e sem STT, amostra `VmRSS` a cada 30 segundos por 10 minutos contínuos (P16), falha se qualquer amostra exceder 25 MiB. Roda sem rede, nesta máquina de referência (P17).
  - [ ] 7.3 Teste automatizado: RSS/CPU em repouso com wake word ativo, 2 variantes (Requisito 14.2/14.4, P9/P11)
    - Requisito: 14.2, 14.4.
    - Design: seção 10.1 ("Os testes dos critérios 14.2 e 14.4... rodam em duas variantes: (a) sem nenhum Serviço_Monitorado... (b) com 50 Serviços_Monitorados sintéticos").
    - Arquivos: `crates/core/tests/desempenho_wakeword.rs`.
    - Pronto: variante (a) mede RSS ≤ 150 MiB e CPU médio ≤ 2% (janela de amostras de 5s, 10 minutos) com o Motor_WakeWord ativo e nenhum Serviço_Monitorado; variante (b) repete a mesma medição com 50 Serviços_Monitorados sintéticos (processo local + `systemd --user` de teste + servidor HTTP efêmero, repetidos até somar 50) verificando a cada 10 segundos, confirmando (ou refutando, Risco R-4) a estimativa de "bem abaixo de 1%" do design para o custo de polling.
  - [ ] 7.4 Teste automatizado: RSS total com STT carregado ≤ 1536 MiB (Requisito 14.3, P10)
    - Requisito: 14.3.
    - Design: seção 10 ("Nota de escopo de medição do Requisito 14.3": soma do RSS de `ciclops-core` e `ciclops-sttd`).
    - Arquivos: `crates/core/tests/desempenho_stt.rs`.
    - Pronto: dispara um Comando_Voz sintético de ponta a ponta (reaproveitando o `ciclops-sttd` real, modelo "base" carregado) e mede a soma de `VmRSS` dos dois processos enquanto o STT está carregado, falhando se exceder 1536 MiB.
  - [ ] 7.5 Teste automatizado: latência da Janela_Escuta p95 ≤ 300 ms (Requisito 14.5, P12)
    - Requisito: 14.5.
    - Design: tarefa 6.5 (registro de tempo interno já instrumentado).
    - Arquivos: `crates/core/tests/desempenho_latencia_wakeword.rs`.
    - Pronto: dispara N detecções sintéticas da Palavra_Chave (N suficiente para um p95 estável, ex. ≥ 100) e calcula o percentil 95 do tempo registrado na tarefa 6.5 entre a detecção e a abertura da Janela_Escuta, falhando se exceder 300 ms.
  - [ ] 7.6 Teste automatizado: devolução de RSS após ociosidade do STT em até 10s (Requisito 14.6, P7)
    - Requisito: 14.6.
    - Design: tarefa 6.9 (`SIGKILL` de reforço).
    - Arquivos: `crates/core/tests/desempenho_descarregamento_stt.rs`.
    - Pronto: carrega o STT, aguarda 120s de ociosidade (ou usa um tempo de ociosidade configurado menor só para o teste, documentado na tarefa), mede o tempo até o RSS total voltar à faixa da tarefa 7.3, falhando se exceder 10 segundos — cobre também o Risco R-5 do requirements.md.
  - [ ] 7.7 Teste automatizado: Console sem custo com a janela fechada (Requisito 14.7)
    - Requisito: 14.7.
    - Design: seção 10 (linha "RSS/CPU do Console com a janela fechada").
    - Arquivos: `crates/console/tests/desempenho_fechamento.rs`.
    - Pronto: abre e fecha `ciclops-console`, confirma por `/proc`/`pgrep` que nenhum processo do Console permanece rodando depois de fechar a janela.
  - [ ] 7.8 Consolidar a suíte de desempenho como um alvo único, sem rede
    - Requisito: 14.8.
    - Design: seção 10.1 (harness completo).
    - Arquivos: script/alvo de `cargo test` ou `xtask` dedicado (a critério de quem implementar) que agrega as tarefas 7.2 a 7.7.
    - Pronto: um único comando roda toda a suíte de desempenho sem acesso de rede e sem depender de hardware diferente da máquina de referência (P17), reportando falha clara (qual teto, qual valor medido) quando qualquer um dos critérios 14.1 a 14.6 for excedido.
  - [ ] 7.9 Reexecutar e consolidar a suíte da Política_Atenção sem rede/LLM (Requisito 16.3)
    - Requisito: 16.1, 16.2, 16.3.
    - Design: seção 5.4, tarefa 3.8 (já implementada) — esta tarefa é a checagem final de cobertura, não uma reimplementação.
    - Arquivos: revisão da tarefa 3.8 e 3.6/3.7, sem arquivo novo necessariamente.
    - Pronto: confirma que `cargo test -p ciclops-core politica_atencao` roda isolado, sem variável de ambiente de rede/API key nenhuma definida, e cobre as 5 regras do Requisito 6; se a cobertura de qualquer regra estiver incompleta, completar nesta tarefa (não reabrir o Grupo 3).
  - [ ] 7.10 Verificação estrutural: `cargo tree -p ciclops-core` nunca lista `nlu-client`/SDK de LLM
    - Requisito: 16.1, 16.2.
    - Design: seção 3.2 ("o critério correto... é `cargo tree -p ciclops-core` nunca listar `nlu-client` nem nenhum SDK de provedor de LLM").
    - Arquivos: script de CI ou teste que executa `cargo tree -p ciclops-core` e falha se a saída contiver `nlu-client`, `async-openai`, `ollama-rs` ou qualquer dependência equivalente.
    - Pronto: o comando roda como parte da suíte de testes (não só uma checagem manual) e falha de forma explícita se alguma tarefa futura introduzir a dependência proibida por engano.
  - [ ] 7.12 Tornar a checagem estrutural de dependências rápida (uma resolução por execução)
    - Requisito: 16.1, 16.2 (a garantia estrutural continua valendo — o que muda é o custo de verificar).
    - Design: seção 3.2 (o critério `cargo tree -p ciclops-core` nunca listar `nlu-client` nem SDK de LLM), seção 15 (linha "Persistência").
    - Origem: tarefa acrescentada durante a execução — o agente da Task 8.4 mediu que a suíte padrão ficou em ~270 s, dos quais **~129 s vêm do teste `estrutura_dependencias` (Task 7.10)**: ele invoca `cargo tree` uma vez por teste, e cada invocação resolve o grafo inteiro do workspace (com `whisper.cpp`, `tauri` e `eframe` no meio). São ~25 s por invocação × 5.
    - Arquivos: `crates/core/tests/estrutura_dependencias.rs`.
    - Pronto: a saída de `cargo tree` por pacote é resolvida **uma única vez** por execução do teste (memoizada com `OnceLock`, ou os testes são fundidos em um único caso que consulta os dois pacotes), preservando **todas** as asserções: o core sem `nlu-client`/SDK de LLM nem `candle`/`half`/`rand_distr`, o `reqwest` permitido como cliente HTTP genérico, o `ciclops-nlu-client` presente no quickbar, e o core sem depender de `quickbar`/`console`. A checagem continua falhando de forma explícita e nomeando o pacote proibido. O tempo da suíte padrão cai de ~270 s para a faixa de ~140 s, e a execução isolada do teste (`cargo test -p ciclops-core --test estrutura_dependencias`) deixa de custar minutos.
  - [ ] 7.13 Checkpoint final — garantir que todos os testes passam; revisar a cobertura dos 18 Requisitos de requirements.md contra as tarefas executadas; perguntar ao usuário se houver dúvida.

---

## Grupo 8: Retenção, instalação e operação

- [ ] 8. Capacidade final — o sistema pode ser instalado, operado e mantido
  - [ ] 8.1 Implementar a compactação do Registro_Eventos (Requisito 18)
    - Requisito: 18.1, 18.2, 18.3, 18.4, 18.5.
    - Design: seção 26.2 (job diário, ordem da transação, chave `retencao_eventos_dias` em `configuracoes`), seção 9.2 (`eventos`, `alertas`, `notas`).
    - Arquivos: `crates/core/src/persistencia/retencao.rs`, `crates/core/src/main.rs` (spawn da tarefa), `crates/core/migrations/0002_seed.sql` (chave padrão `retencao_eventos_dias = 90` em `configuracoes`).
    - Pronto: a função `compactar(conn: &Connection, agora: DateTime<Utc>, dias: u32) -> Result<ContagemCompactacao>` faz tudo numa única transação: (1) apaga `alertas` resolvidos cujo `evento_origem_id` está no conjunto de Eventos antigos que serão apagados; (2) apaga os Eventos com `ocorrido_em < agora - dias` **exceto** os que têm nota (`EXISTS SELECT 1 FROM notas WHERE notas.evento_id = eventos.id`) ou são origem de Alerta com `resolvido_em IS NULL`; (3) registra `tracing::info!` com as duas contagens. A tarefa no bootstrap acorda uma vez por dia e lê a chave de configuração a cada execução (sem reinício para aplicar mudança). A compactação nunca chama `processar_evento`, não toca `EstadoServicos`/`AlertasAbertos` e não emite notificação ou fala (Requisito 16).
  - [ ] 8.2 Testes de integração da retenção com relógio controlado
    - Requisito: 18.1 a 18.5.
    - Design: seção 15 (linha "Persistência"), seção 26.2 (último parágrafo, "Teste").
    - Arquivos: `crates/core/tests/retencao.rs`.
    - Pronto: SQLite temporário com migrações aplicadas e `agora` fixo, semeado com: (a) Evento antigo comum; (b) Evento antigo com nota; (c) Evento antigo que é origem de Alerta não resolvido; (d) Evento antigo com Alerta resolvido; (e) Evento recente. Depois de `compactar`, (a) e o Alerta resolvido de (d) foram removidos, (b), (c) e (e) permanecem, as notas permanecem, e o log de contagem registra 2 Eventos e 1 Alerta (ou os números exatos do seed). Teste adicional confirma que alterar `retencao_eventos_dias` de 90 para 30 muda o corte na mesma execução, sem reinício. Nenhum teste usa `sleep`; o tempo é parâmetro da função.
  - [ ] 8.3 Unidade systemd de usuário e scripts de instalação/desinstalação
    - Requisito: base para operar o sistema em sessão KDE/Wayland (Requisito 17, seção 26.1).
    - Design: seção 26.1 (conteúdo exato da unidade e comportamento dos scripts).
    - Arquivos: `scripts/ciclops-core.service`, `scripts/instalar.sh`, `scripts/desinstalar.sh`.
    - Pronto: a unidade tem `Type=simple`, `ExecStart=%h/.cargo/bin/ciclops-core`, `Restart=on-failure`, `RestartSec=5`, `WantedBy=default.target`; `instalar.sh` cria `$XDG_DATA_HOME/ciclops` e `$XDG_CONFIG_HOME/ciclops`, copia a unidade para `~/.config/systemd/user/`, roda `systemctl --user daemon-reload && systemctl --user enable --now ciclops-core` e imprime o comando `busctl` de teste; `desinstalar.sh` para/desabilita/remove a unidade **sem** apagar banco nem notas; ambos os scripts usam `set -euo pipefail` e aceitam um prefixo temporário via variável de ambiente para o smoke test da tarefa 8.5 não afetar o serviço real.
  - [ ] 8.4 README de instalação, primeiro uso e operação
    - Requisito: documentação de operação (seção 26.1), Requisitos 1/9/13/17.
    - Design: seção 26.1 (lista de tópicos do README), requirements.md ("Ambiente verificado").
    - Arquivos: `README.md`.
    - Pronto: o README cobre pré-requisitos já presentes na máquina de referência, `cargo build --release`, instalação pelos scripts da tarefa 8.3, cadastro do primeiro Serviço_Monitorado por `ciclops-seed` (tarefa 2.8) ou Console, associação do atalho do Plasma ao comando `busctl --user call org.ciclops.Core /org/ciclops/Core org.ciclops.Core AbrirEntradaComando`, troca de Modo_Operação, consulta por texto, retenção de 90 dias (Requisito 18) e `journalctl --user -u ciclops-core -f` para logs. Nenhum passo inventa comando que não exista no código implementado pelas tarefas anteriores.
  - [ ] 8.5 Smoke test de instalação em prefixo temporário + checkpoint final
    - Requisito: 18 (operação auditável), 17.1 (presença no painel), 9.1 (atalho).
    - Design: seção 26.1 (último bullet), seção 8.3 (atalho via `org.ciclops.Core`).
    - Arquivos: `crates/core/tests/instalacao_smoke.rs` (teste que valida o texto da unidade e executa os scripts em modo temporário), `README.md` (registro do resultado manual quando aplicável).
    - Pronto: com `XDG_CONFIG_HOME`/`XDG_DATA_HOME`/`XDG_RUNTIME_DIR` temporários, `instalar.sh` termina com código 0, a unidade copiada contém as 4 diretivas exatas da tarefa 8.3 e `desinstalar.sh` remove apenas a unidade (o banco temporário continua existindo). O teste não chama `systemctl --user` na máquina real — a checagem de `is-active` e do `busctl` fica documentada como passo manual no README. `cargo test --workspace` passa ao final do Grupo 8.

---

## Grupo 9: Extensibilidade por plugins (fase futura — NÃO faz parte desta execução)

Pedido explícito do Usuário, registrado durante a execução do MVP: o Ciclops deve ser **facilmente extensível, quase como um sistema de plugins**, para que novas funções possam ser adicionadas depois sem reescrever o Núcleo. Este grupo **não é executado agora** — ele documenta o caminho já previsto pela arquitetura, para que as decisões do MVP não fechem a porta.

### Base que já existe (verificada na execução do MVP)

- `trait Coletor` (seção 7) + `AlvoColeta` com variantes — o ponto de extensão mais próximo de "plugin" já é uma trait doRust.
- `trait NotificationSink` (seção 7) — abstração do canal de saída, com implementação real e fake de teste.
- `config_tipo_evento` (seção 9.2) — configuração por tipo de Evento, com Severidade, janela de debounce e flags de canal; o catálogo de tipos é **dado**, não código.
- `integracoes_habilitadas` (seção 9.2) — habilitação por `tipo_verificacao`, já é um registro de "módulos ativos".
- IPC por catálogo de mensagens NDJSON (seção 8.1) — contratos de dados estáveis entre Núcleo e superfícies.
- O LLM já é plugado por fora do Núcleo (seção 1): `nlu-client` é uma crate separada, importada só por `quickbar`/`console`.

### Tasks (para a fase futura)

- [ ] 9.1 Especificar o contrato de plugin: o que é registrado, como declara o que faz e como é habilitado
  - Requisito: base para o pedido de extensibilidade do Usuário (fase futura).
  - Design: seção 26 (a registrar) + as extensões já existentes (seções 7, 8.1, 9.2).
  - Pronto: documento que define a **unidade de extensão** (um novo tipo de Coletor? um novo tipo de Evento com Severidade própria? um novo módulo de saída?), o **manifesto** que o plugin declara (nome, versão, tipos de Evento que produz, permissões/integrações que exige) e o **ciclo de vida** (registro → habilitação → execução → desregistro). A decisão central a tomar: plugin **estático** (crate do workspace, compilado dentro do binário, como `AlvoColeta`) vs. plugin **dinâmico** (carregado em runtime via `dlopen`/WASM).
- [ ] 9.2 Registrar o catálogo de plugins em banco e no IPC
  - Requisito: coerente com `integracoes_habilitadas` e `config_tipo_evento`.
  - Design: seção 9.2 (novas tabelas/colunas a decidir), seção 8.1 (mensagens de listar/habilitar plugin).
  - Pronto: o banco guarda os plugins registrados (nome, versão, origem, habilitado) e o Console/Modo_Bordo conseguem listar e habilitar cada um, sem reiniciar o Núcleo, no mesmo padrão de `integracoes_habilitadas`.
- [ ] 9.3 Carregar e executar plugins segundo o contrato da 9.1
  - Requisito: execução isolada de um plugin (falha de um plugin não derruba o Núcleo).
  - Design: seção 5.1 (exclusão mútua: o Motor_Eventos é o único consumidor do canal — um plugin **não** escreve em `eventos`/`alertas` diretamente, ele produz resultados que passam pelo mesmo canal).
  - Pronto: um plugin registrado e habilitado produz resultados consumidos pelo Motor_Eventos pelo mesmo caminho dos Coletores nativos; um plugin que falha (erro, timeout, panic) é isolado, registrado em log e desabilitado, sem derrubar o daemon nem perder o estado dos demais.
- [ ] 9.4 Testes da extensibilidade
  - Requisito: cobertura de registro, habilitação, isolamento de falha e compatibilidade de contrato.
  - Design: seção 15 (novas linhas de testabilidade).
  - Pronto: um plugin de teste é registrado em tempo de execução e participa do pipeline como qualquer Coletor; o teste de falha garante que o Motor_Eventos continua consumindo o canal e que o Alerta do serviço nativo não é afetado.

### Restrições que a fase futura deve respeitar

- O caminho de decisão de Alerta continua **inteiramente no Núcleo, sem rede e sem LLM** (Requisito 16) — um plugin local não pode introduzir dependência de rede na decisão.
- Um plugin não escreve em `eventos`/`alertas` nem em `configuracoes` diretamente: passa pelo Núcleo (seção 5.1).
- Nenhuma permissão é concedida a um plugin sem que o Usuário a habilite explicitamente (mesmo modelo de `integracoes_habilitadas` e das permissões do Coletor, seção 7).
- O custo de repouso do Núcleo (Requisito 14.1/14.2) não pode crescer por causa de plugins carregados — a fase futura deve decidir e documentar esse orçamento.

---

## Grupo 10: Presença sobreposta "estilo JARVIS" (fase futura — NÃO faz parte desta execução)

Pedido do Usuário, registrado durante a execução do MVP: um **elemento flutuante no canto da tela**, pequeno, com **animação de fala e de processamento**, que traga **os avisos e notificações do próprio Ciclops** e funcione como **assistente sobreposto à tela**; e, **via plugins**, que possa **ler a tela** e **conectar a MCPs** de programação e outros programas.

Este grupo **não é executado agora**. Ele documenta o caminho, porque a ideia **contradiz decisões já aprovadas** e precisa de revisão explícita antes de existir:

- **Requisito 17.1** ("SHALL NOT exibir avatar, personagem ou rosto animado") e o **Fora de Escopo** do `requirements.md` (linha 92) excluem hoje avatar/personagem.
- O `design.md` §16 ("Fora de escopo deste design") lista "avatar/personagem visual" como excluído.
- O `design.md` §16 exige que a decisão final seja registrada **com a razão** — logo, a entrada precisa dizer o que muda e por quê.
- O orçamento de repouso (Requisito 14.1: ≤ 25 MiB sem voz; 14.2: ≤ 150 MiB com wake word) e o Plano B do quickbar (≤ 40 MiB, §13.1) são apertados: uma presença **sempre visível** é, por definição, um custo de repouso que o MVP não tem.

### Tasks (para a fase futura)

- [ ] 10.1 Decidir a revisão do requisito e o formato da presença sobreposta
  - Requisito: escreve o novo critério (Requisito 19, ou revisão do 17.1) — decide se o Requisito 17.1 continua valendo **para o ícone da bandeja** (um painel, um ícone) e se passa a valer apenas para o **elemento flutuante** (que, segundo a decisão do Usuário, é geométrico/abstrato e não um rosto), ou se o 17.1 é relaxado de todo.
  - Design: seção a criar, com a mesma estrutura das decisões existentes (alternativas consideradas, custo medido, escolha final).
  - Pronto: o texto do requisito e o do design dizem **exatamente** o que é permitido e o que não é, sem "avatar" ambíguo; a justificativa da mudança (o Usuário quer um assistente presente) fica registrada.
- [ ] 10.2 Implementar o processo da presença sobreposta (elemento flutuante no canto)
  - Requisito: base para os demais; Requisito 14.1/14.2 (o custo em repouso entra no orçamento).
  - Design: seção a criar — janela always-on-top, sem tomar foco, ancorada no canto, SQLite-free; e a decisão de **dentro do núcleo** (overlay do próprio processo) vs. **processo separado** vs. **aproveitar o Plano B do quickbar** (que já é um processo residente com orçamento de ≤ 40 MiB — a opção mais barata em background, coerente com a decisão tomada para a wake word).
  - Pronto: o elemento flutuante aparece no canto com a geometria definida, não rouba o foco do teclado, e o custo medido de RAM/CPU em repouso está **dentro do orçamento aprovado** e registrado na seção 10 do design.
- [ ] 10.3 Canal de avisos próprio da presença sobreposta
  - Requisito: exibe os avisos do Ciclops além (ou em vez) das notificações do desktop.
  - Design: seção a criar + seção 5.2 (as ações `AcoesEmitir` que a presença reage: `notificacao_visual`, `resposta_falada`, `recuperacao`).
  - Pronto: um Evento Crítico chega à presença sobreposta com prioridade sobre um Relevante; a hierarquia e o tempo de vida de cada aviso na tela são definidos e testados; as notificações do desktop (Req 8) continuam funcionando — a presença é um canal **adicional**, não uma substituição silenciosa.
- [ ] 10.4 Animação de fala e de processamento ligada à fala real
  - Requisito: sincronia a animação com a Resposta_Falada.
  - Design: seção 6.5 (a fila `espeak-ng`) — a fila passa a emitir eventos de início e fim de fala; a presença reage a eles, sem cronometrar nem adivinhar.
  - Pronto: ao falar, a presença mostra a animação de fala; ao término, volta ao estado ocioso; um Evento sem fala mostra a animação de "processando" apenas enquanto houver trabalho pendente.
- [ ] 10.5 Leitura de tela como capacidade de plugin (com privacidade explícita)
  - Requisito: o Usuário Citedor cit. Plugin que **lê a tela**.
  - Design: seção a criar; Requisito 16 (o caminho de decisão de Alerta nunca depende de rede nem de LLM — a leitura de tela é uma **capacidade de plugin**, jamais parte do caminho de alerta).
  - Pronto: a leitura de tela é **opt-in por plugin e por sessão**, nunca habilitada por padrão, com registro em log de cada leitura e um interruptor explícito no Console; um plugin que tries ler a tela sem autorização é recusado e registrado.
- [ ] 10.6 Ponte MCP para ferramentas de programação
  - Requisito: expor o estado do ambiente e as ações do Ciclops a agentes externos via MCP.
  - Design: seção a criar; seção 8.4 (o LLM é sempre do lado do cliente — a ponte MCP também deve ser, para não introduzir dependência de rede no Núcleo).
  - Pronto: o Ciclops expõe (ou consome) via MCP o estado do ambiente, o histórico de Eventos e as ações permitidas; **o Núcleo não ganha cliente de rede por causa disso** (`cargo tree -p ciclops-core` continua sem SDK de LLM/MCP); a ponte roda no processo cliente, como o `nlu-client`.
- [ ] 10.7 Testes, orçamento e documentação da fase
  - Requisito: Requisito 14 (orçamento), 16 (garantia estrutural), 17 (presença).
  - Design: seção 15 (novas linhas de testabilidade) e seção 10 (orçamento).
  - Pronto: testes cobrem a prioridade dos avisos, a sincronia da animação com a fala, a recusa da leitura de tela sem autorização, e o consumo do MCP; o custo em repouso da presença sobreposta está medido e dentro do teto; o README documenta como habilitar/desabilitar cada capacidade.

### Restrições que a fase futura deve respeitar

- O caminho de decisão de Alerta continua **inteiramente no Núcleo, sem rede e sem LLM** (Requisito 16) — nenhuma capacidade de plugin pode entrar nesse caminho.
- Nenhuma leitura de tela ocorre sem autorização explícita e registrada.
- O custo de repouso é medido antes da implementação, não depois (a lição da wake word: a decisão veio cedo e evitou retrabalho).
