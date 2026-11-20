# Revisão de design — Ciclops (rodada de verificação dos 4 achados da 8ª rodada)

## Escopo desta rodada

Esta revisão é **estritamente limitada** aos 4 achados do `design-gate.json` anterior (reproduzidos abaixo) e a qualquer inconsistência que a correção deles tenha introduzido no restante do documento. As rodadas 1–7 não foram reabertas. Nenhuma auditoria geral foi feita.

| # | Severidade | Achado |
|---|---|---|
| 1 | MEDIUM | `EstadoServicos` sem entrada simétrica a `EstadoDebounce` na seção 14 e sem teste nomeado na seção 15 |
| 2 | NIT | `idx_eventos_busca` citado como suporte de uma consulta que ele não sustenta |
| 3 | NIT | Comentário de `app_icon` em `NotificacaoParams` lista "informativo" como variante alcançável |
| 4 | NIT | Seção 10 não lista o custo de CPU da leitura de `integracoes_habilitadas` antes de cada despacho |

## Verificação achado por achado

### Achado 1 (MEDIUM) — entrada simétrica + teste nomeado

**Seção 14:** nova entrada confirmada, logo após a entrada de `EstadoDebounce`:

> "Reinicialização do Núcleo coincidindo com a recuperação de um Serviço_Monitorado: o `EstadoServicos` em memória (seção 5.1) é reconstruído a partir do último `tipo_evento` registrado em `eventos` para cada Serviço_Monitorado — simétrico à reconstrução de `EstadoDebounce` acima — para que uma recuperação real ocorrida com o Núcleo fora do ar não seja perdida: o primeiro `ResultadoColeta` de sucesso recebido após o reinício ainda casa com um estado anterior de `ComProblema`/`Indisponivel` (não com `SemDados`) e `classificar` produz `'recuperacao_servico'` normalmente."

Estrutura e conteúdo espelham a entrada de `EstadoDebounce` já existente (mesmo padrão de frase, mesma seção). **Correto.**

**Seção 15 (linha "Persistência"):** teste nomeado confirmado — `reconstrucao_estado_servicos_detecta_recuperacao_apos_restart`:
- semeia o SQLite temporário com o último Evento `'queda_servico'` para um `servico_id` — ✓ igual ao fix pedido;
- inicializa o Motor_Eventos, exercitando a reconstrução de `EstadoServicos` — ✓;
- alimenta um `ResultadoColeta` de sucesso — ✓;
- falha se o `tipo_evento` classificado não for `'recuperacao_servico'` (explicitamente "nunca `None`") — ✓ exatamente o assert pedido.

Os três pontos do fix sugerido (semear, inicializar, assert) estão todos presentes, com o mesmo nome de cenário que a resposta da seção 24 declara. **Achado 1 corretamente endereçado.**

### Achado 2 (NIT) — índice de suporte à consulta de reconstrução

Seção 9.2 confirma a criação de `CREATE INDEX idx_eventos_servico_recente ON eventos(servico_id, ocorrido_em DESC);`, com comentário explicando por que `idx_eventos_busca` (servico_id, tipo_evento, severidade, ocorrido_em) não serve a essa consulta — a mesma razão apontada no achado original (tipo_evento/severidade entre servico_id e ocorrido_em impedem ordenação global por ocorrido_em dentro de um servico_id).

Seção 5.1 confirma que a referência à consulta `SELECT tipo_evento FROM eventos WHERE servico_id = ? ORDER BY ocorrido_em DESC LIMIT 1` agora cita `idx_eventos_servico_recente`, não mais `idx_eventos_busca`. A opção escolhida foi a segunda sugerida pelo fix (criar e citar o índice correto), aplicada em ambos os lugares onde a consulta é mencionada. **Achado 2 corretamente endereçado.**

Inconsistência cosmética introduzida por esta própria correção, registrada como NIT novo abaixo (ver seção "Novos achados").

### Achado 3 (NIT) — comentário de `app_icon`

Seção 7, `NotificacaoParams.app_icon`, confirma o texto exato pedido pelo fix: `"relevante/critico (Informativo nunca chega ao NotificationSink — gate ALERTAVEL, seção 5.2, já bloqueia a notificação antes)"`.

Verificado contra a seção 5.2: o nó `ALERTAVEL` do fluxograma tem o ramo `"não (Informativo)" --> FIM1["Fim: sem Alerta, nenhuma linha criada em alertas"]` — confirma que um Evento Informativo nunca chega a existir como `Alerta`, logo nunca aciona `NotificationSink::notificar`. A afirmação do comentário é sustentada pelo restante do documento, não é uma alegação nova desacompanhada. **Achado 3 corretamente endereçado, sem inconsistência introduzida.**

### Achado 4 (NIT) — custo de CPU de `integracoes_habilitadas`

Seção 10, bloco "Análise de custo de CPU do polling de Coletores", confirma o bullet novo: `"Verificação de Integração habilitada: uma leitura de integracoes_habilitadas por chave primária, antes de cada despacho (seção 7) — mesma ordem de grandeza de uma leitura /proc, dentro da margem já coberta pela estimativa bem abaixo de 1%."` — mesma lista das demais mitigações (Coletor de processo/systemd/HTTP, Agendamento), texto igual ao sugerido pelo fix. **Achado 4 corretamente endereçado.**

## Novos achados (só inconsistências introduzidas pela correção desta rodada)

1. **[NIT] Seções 5.1 e 9.2 — rótulo inconsistente para a mesma correção do Achado 2.** A correção do Achado 2 foi aplicada em dois lugares, mas com rótulos de autorreferência diferentes para o mesmo evento: a seção 5.1 marca a mudança como `"corrigido nesta rodada — Achado 2"`, enquanto a seção 9.2 marca a mesma mudança como `"corrigido na 8ª rodada — Achado 2"`. Como o cabeçalho do documento já identifica a rodada corrente como a 8ª, as duas frases descrevem o mesmo evento — não é um erro factual —, mas a variação de redação ("nesta rodada" vs. "na 8ª rodada") entre as duas menções da mesma correção, a poucas seções de distância, é o tipo de inconsistência textual que uma rodada futura de revisão poderia interpretar erroneamente como duas correções em momentos diferentes. **Fix:** uniformizar as duas menções para a mesma frase, por exemplo ambas como `"corrigido nesta rodada — Achado 2"` (seguindo o padrão predominante no restante do documento, que usa "nesta rodada"/"nesta iteração" sem repetir o número da rodada).

Nenhuma outra inconsistência foi encontrada nas seções tocadas por esta rodada (5.1, 7, 9.2, 10, 14, 15) nem na seção de resposta (24). A seção 24 ("Respostas à revisão — oitava rodada") descreve corretamente os quatro fixes aplicados, com texto consistente com o que está de fato no corpo do documento, e a tabela de resumo no rodapé da seção ("Nenhuma das quatro correções altera o comportamento observável...") é compatível com o que foi verificado acima.

## Achados fora de escopo — não avaliados

Por instrução explícita desta rodada, nenhum achado das rodadas 1–7 foi reaberto, e nenhuma auditoria geral do documento (além das seções tocadas pelos 4 achados em revisão) foi realizada.

## Verified Assumptions

- Seção 5.2, nó `ALERTAVEL`: confirmado que Evento Informativo nunca gera `Alerta` (ramo `FIM1`, "sem Alerta, nenhuma linha criada em alertas"), o que sustenta a correção do Achado 3.
- Seção 9.2: confirmado que `idx_eventos_busca` é `(servico_id, tipo_evento, severidade, ocorrido_em)` e que o novo `idx_eventos_servico_recente` é `(servico_id, ocorrido_em DESC)` — a composição de colunas do primeiro índice de fato não sustenta `ORDER BY ocorrido_em DESC` para um `servico_id` fixo sem passar por `tipo_evento`/`severidade`, confirmando o raciocínio do achado 2 original.
- Seção 15: confirmado que o teste nomeado `reconstrucao_estado_servicos_detecta_recuperacao_apos_restart` cobre exatamente os quatro passos pedidos pelo fix do Achado 1 (semear, inicializar, alimentar, assert).
- Seção 14: confirmado que a nova entrada de caso de borda usa a mesma estrutura de frase da entrada já existente de `EstadoDebounce`, cumprindo o requisito de simetria do Achado 1.
- Seção 10: confirmado que o bullet novo sobre `integracoes_habilitadas` está na mesma lista de mitigações citada pela seção 7 (Achado 2 de uma rodada anterior, já resolvido), sem introduzir um número ou teto novo que contradiga a conclusão de "bem abaixo de 1%" da seção.

## Unverified/Wrong Assumptions

Nenhuma. Os 4 achados sob revisão nesta rodada foram todos confirmados como corrigidos de forma consistente com o restante do documento, sem necessidade de assumir nada não verificável no próprio texto (não há dependência de medição externa ou de código ainda não escrito para avaliar esses 4 pontos — são mudanças de texto/esquema/comentário, verificáveis por leitura).

## Veredito

Achados dentro do escopo desta rodada, por severidade: 0 HIGH, 0 MEDIUM, 1 NIT (rótulo inconsistente entre seções 5.1/9.2). Nenhum achado MEDIUM ou HIGH permanece aberto — os 4 achados herdados (1 MEDIUM + 3 NIT) foram corrigidos corretamente, e a única inconsistência nova encontrada é cosmética (NIT).

**Veredito mecânico: contagem de HIGH+MEDIUM = 0 → APPROVED.**
