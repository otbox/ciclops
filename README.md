# Ciclops

Ciclops é uma inteligência de bordo para o computador pessoal: ele conhece o estado dos serviços, processos e tarefas que o Usuário escolhe monitorar, acompanha isso continuamente em segundo plano e só interrompe quando uma regra determinística decide que vale a pena. A referência de comportamento é o submarino Cyclops e o PDA de Subnautica — a postura, não a aparência.

## Duas superfícies

- **Modo de Bordo**: presença discreta no sistema (ícone/indicador no painel), wake word para chamar e responder por voz, notificações com gravidade e origem explícitas, atalho de teclado, e modos normal/concentração/silencioso.
- **Console Pessoal**: janela para aprofundar — visão geral do ambiente, gestão do que é monitorado, histórico de eventos pesquisável, chat contextual com um LLM, e configurações/permissões.

## Política de atenção

Um Motor_Eventos classifica cada fato observado e uma Política_Atenção decide, por regras determinísticas (nunca por LLM), se e como avisar: Informativo só vai para o log, Relevante gera notificação visual, Crítico também fala. Duas regras evitam ruído: **Repetido** agrupa ocorrências do mesmo serviço e tipo dentro de uma janela de debounce (padrão 300s) em vez de reemitir o alerta, e **Resolvido** só avisa a recuperação de um problema se a queda original gerou alerta — senão a recuperação fica só registrada no histórico.

## Desempenho e núcleo em Rust

O núcleo (coletores, motor de eventos, política de atenção, IPC) é escrito em Rust para minimizar RAM e CPU em segundo plano. As superfícies pesadas (STT, barra de comando, console) são processos separados que nascem sob demanda e morrem quando não usados, para não pesar no orçamento do núcleo sempre ativo.

### Suíte de desempenho

A medição de RSS do Núcleo em repouso dura 10 minutos contínuos (teto de 25 MiB) e, por isso, fica marcada como `#[ignore]`: o `cargo test --workspace` do dia a dia não a executa. Um único comando roda toda a suíte de desempenho, sem acesso de rede, incluindo os testes ignorados:

```bash
scripts/suite_desempenho.sh
```

O script descobre automaticamente os alvos `crates/core/tests/desempenho_*.rs` e usa a janela padrão de 600 s com amostragem a cada 30 s. Para um smoke test curto, sem alterar os padrões do teste, exporte as variáveis antes de chamá-lo:

```bash
CICLOPS_TESTE_RSS_SEGUNDOS=30 CICLOPS_TESTE_RSS_INTERVALO_SEGUNDOS=10 scripts/suite_desempenho.sh
```

## Voz por wake word

O núcleo escuta continuamente, só localmente, por uma palavra-chave configurável. Ao detectá-la, abre uma janela de escuta, carrega o STT sob demanda para transcrever o comando, trata o texto no mesmo pipeline de consulta por texto, e descarrega o STT depois de um tempo de ociosidade — sem manter o motor de transcrição pesado residente fora de uso.

## MVP e ordem de entrega

1. Verificação honesta do ambiente ao iniciar, sem afirmar "tudo operacional" sem checagem real.
2. Detecção de queda e recuperação de um serviço, sem repetir avisos (política de atenção).
3. Resposta a "qual é o estado do ambiente?" por texto, usando só dados já coletados.
4. Console com histórico de eventos, detalhes e origem de cada um.
5. Wake word funcional: a palavra-chave ativa a escuta, o comando é transcrito e tratado como entrada de texto no mesmo pipeline da consulta.

## Fonte da verdade

Este README é um resumo de alto nível. A especificação completa e normativa está em [`.kiro/specs/ciclops`](../.kiro/specs/ciclops): `requirements.md` (requisitos EARS, premissas, riscos), `design.md` (arquitetura, crates, decisões técnicas) e `tasks.md` (plano de implementação).
