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

## Instalação, primeiro uso e operação

Esta seção registra apenas comandos, caminhos e chaves que existem neste repositório nesta versão. O detalhamento normativo está em [`.kiro/specs/ciclops`](.kiro/specs/ciclops).

### Pré-requisitos (já presentes na máquina de referência)

Conforme a seção "Ambiente verificado" de `requirements.md`:

- **Manjaro Linux** (rolling, x86_64) com sessão **KDE Plasma sobre Wayland** (`XDG_SESSION_TYPE=wayland`). O Núcleo roda como serviço de **usuário**, não de sistema, porque precisa da sessão para D-Bus, notificações e ícone na bandeja.
- **Rust estável** (toolchain `stable` via rustup; `rustc` e `cargo` no `PATH`). Confira com `rustc --version` e `cargo --version`.
- **`espeak-ng`** instalado para a resposta falada (`command -v espeak-ng`).
- D-Bus de sessão e `systemd --user` ativos (fornecidos pelo Plasma).
- O SQLite é **embutido** no Núcleo (`rusqlite` com o recurso `bundled`): não é preciso instalar biblioteca do sistema. Para os passos manuais de configuração abaixo usa-se um cliente SQLite; os exemplos empregam o CLI `sqlite3`.

### 1. Compilar e disponibilizar os binários

```bash
cd /caminho/para/este/repositorio
cargo build --release
```

O workspace produz os binários `ciclops-core`, `ciclops-quickbar`, `ciclops-console` e `ciclops-sttd` em `target/release/`. A unidade systemd usa `ExecStart=%h/.cargo/bin/ciclops-core` e o Núcleo abre a entrada de comando com `Command::new("ciclops-quickbar")`, então `ciclops-core` e `ciclops-quickbar` precisam estar em `~/.cargo/bin` (diretório normalmente presente no `PATH`):

```bash
cargo install --path crates/core --locked
cargo install --path crates/quickbar --locked
```

### 2. Instalar o serviço de usuário

```bash
scripts/instalar.sh
systemctl --user is-active ciclops-core
```

`scripts/instalar.sh` cria `$XDG_DATA_HOME/ciclops` e `$XDG_CONFIG_HOME/ciclops`, copia `scripts/ciclops-core.service` para `~/.config/systemd/user/ciclops-core.service`, executa `systemctl --user daemon-reload` e `systemctl --user enable --now ciclops-core` e imprime o comando `busctl` de teste. A unidade tem `Type=simple`, `Restart=on-failure`, `RestartSec=5` e `WantedBy=default.target`.

Para testar sem tocar no serviço real da máquina, o script aceita `CICLOPS_SEM_SYSTEMD=1` ou um `CICLOPS_PREFIX` temporário (modo "dry run"; ver o cabeçalho do script).

Depois de atualizar os binários, recarregue e reinicie:

```bash
systemctl --user daemon-reload && systemctl --user restart ciclops-core
```

Para desinstalar, use `scripts/desinstalar.sh`: ele para e desabilita o serviço e remove somente a unidade. O banco SQLite e as notas **não** são apagados.

### 3. Cadastrar o primeiro Serviço_Monitorado

Nesta versão não existe o binário auxiliar `ciclops-seed` e o `ciclops-console` ainda é um esboço, sem tela de cadastro. O primeiro Serviço_Monitorado é cadastrado diretamente no SQLite. O Núcleo cria o banco em:

```
$XDG_DATA_HOME/ciclops/ciclops.db      # ou ~/.local/share/ciclops/ciclops.db se XDG_DATA_HOME não estiver definida
```

e aplica as migrações na primeira inicialização. Com o Núcleo parado (ou antes do primeiro `enable --now`), insira um serviço. Exemplo — acompanhar a própria unidade do Ciclops no systemd de usuário, com `alvo_json` no formato esperado pelo coletor `systemd`:

```bash
sqlite3 "${XDG_DATA_HOME:-$HOME/.local/share}/ciclops/ciclops.db" \
  "INSERT INTO servicos_monitorados (nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, ativo, criado_em) VALUES ('ciclops-core', 'systemd', '{\"tipo\":\"servico_systemd\",\"unidade\":\"ciclops-core.service\",\"escopo\":\"usuario\"}', 10, 10, 1, '2026-01-01T00:00:00Z');"
```

Os outros coletores implementados são `processo` (`{"tipo":"processo","nome_ou_pid":"<nome_ou_pid>"}`) e `http` (`{"tipo":"requisicao_http","url":"<url>","metodo":"GET","codigo_esperado":null}`). As integrações `processo`, `systemd` e `http` já vêm habilitadas na migração `0002_seed.sql`.

Reinicie o Núcleo para que ele carregue a lista e faça a verificação inicial do novo serviço:

```bash
systemctl --user restart ciclops-core
```

Confira o estado observado (a linha aparece após a verificação inicial):

```bash
sqlite3 "${XDG_DATA_HOME:-$HOME/.local/share}/ciclops/ciclops.db" \
  "SELECT s.id, s.nome, e.estado, e.atualizado_em FROM servicos_monitorados s JOIN estado_servico e ON e.servico_id = s.id;"
```

> Nesta versão a verificação acontece no bootstrap do Núcleo — não há laço de re-verificação periódica. Depois de alterar a lista de serviços, reinicie o serviço.

### 4. Associar o atalho de teclado no Plasma

O Núcleo expõe o serviço D-Bus `org.ciclops.Core` em `/org/ciclops/Core`, com o método `AbrirEntradaComando()`, que faz spawn do `ciclops-quickbar`. A associação da tecla é feita uma vez pelo Usuário:

1. Configurações do Sistema → **Atalhos de teclado** → **Comando personalizado** → adicionar.
2. Como comando, informe exatamente:
   ```
   busctl --user call org.ciclops.Core /org/ciclops/Core org.ciclops.Core AbrirEntradaComando
   ```
3. Escolha a combinação de teclas desejada.

Teste no terminal, com o Núcleo ativo, antes de configurar o atalho:

```bash
busctl --user call org.ciclops.Core /org/ciclops/Core org.ciclops.Core AbrirEntradaComando
```

O log registra `Chamada D-Bus recebida: AbrirEntradaComando()` e a janela "Ciclops — comando rápido" deve abrir.

### 5. Consultar por texto

Com a janela do quickbar aberta, digite e pressione **Enter**. Sem LLM configurado, o fallback determinístico reconhece:

- `resumo` ou `estado geral` — todos os serviços com estado observado;
- `estado do <nome>`, `estado de <nome>` ou `estado <nome>` — um serviço específico;
- `o que está com problema` (ou `o que tá com problema`) — apenas os serviços em problema.

As respostas usam somente fatos já coletados e incluem a hora da última verificação (por exemplo, `ciclops-core está operacional desde 2026-11-21T10:00:00-03:00`). Serviço desconhecido recebe `não tenho esse dado: <nome>` — nunca um estado inferido. **Esc** fecha a janela.

O quickbar usa um provedor de LLM **opcional** para perguntas que não casam com esses padrões. São lidas do ambiente do processo as variáveis:

| Variável | Uso |
| --- | --- |
| `CICLOPS_LLM_ENDPOINT` | base da API compatível com OpenAI (ex.: `http://localhost:11434/v1`) |
| `CICLOPS_LLM_MODELO` | nome do modelo (ex.: `llama3`) |
| `CICLOPS_LLM_CHAVE_API` | chave opcional, enviada como `Bearer` |

`endpoint` e `modelo` são obrigatórios em conjunto; sem eles o fluxo roda apenas no caminho determinístico, sem nenhuma chamada de rede. Ao abrir o quickbar diretamente do terminal, exporte as variáveis antes; quando ele é aberto pelo atalho, o processo herda o ambiente do serviço `ciclops-core`.

### 6. Alternar o Modo_Operação

Os três modos — Normal, Concentração e Silencioso — controlam a supressão por severidade: Normal não suprime nada; Concentração suprime Relevante; Silencioso suprime Informativo e Relevante. Crítico nunca é suprimido. A troca vale para os eventos seguintes, sem efeito retroativo.

- **Imediato (somente na sessão corrente):** clique no ícone do Ciclops na bandeja do Plasma e escolha `Modo: Normal`, `Modo: Concentração` ou `Modo: Silencioso`. Essa escolha fica apenas em memória e volta ao valor persistido quando o Núcleo reinicia.
- **Persistido:** a chave `modo_operacao` da tabela `configuracoes` é lida no bootstrap. Os valores JSON válidos são `"normal"`, `"concentracao"` e `"silencioso"`.

```bash
sqlite3 "${XDG_DATA_HOME:-$HOME/.local/share}/ciclops/ciclops.db" \
  "INSERT INTO configuracoes (chave, valor_json) VALUES ('modo_operacao', '\"concentracao\"') ON CONFLICT(chave) DO UPDATE SET valor_json=excluded.valor_json;"
systemctl --user restart ciclops-core
```

### 7. Retenção de 90 dias (Requisito 18)

O Registro_Eventos é compactado uma vez por dia por uma tarefa do Núcleo. O padrão de 90 dias vem semeado na migração `0003_retencao.sql`, na tabela `configuracoes`, chave `retencao_eventos_dias` (valor JSON numérico `90`). Eventos com nota associada ou que são origem de alerta ainda aberto são preservados; alertas resolvidos órfãos são removidos; as quantidades removidas são registradas no log. A chave é relida a cada execução do job, portanto alterá-la **não exige reinício**:

```bash
sqlite3 "${XDG_DATA_HOME:-$HOME/.local/share}/ciclops/ciclops.db" \
  "SELECT valor_json FROM configuracoes WHERE chave='retencao_eventos_dias';"

sqlite3 "${XDG_DATA_HOME:-$HOME/.local/share}/ciclops/ciclops.db" \
  "INSERT INTO configuracoes (chave, valor_json) VALUES ('retencao_eventos_dias','30') ON CONFLICT(chave) DO UPDATE SET valor_json=excluded.valor_json;"
```

### 8. Logs e verificação

```bash
journalctl --user -u ciclops-core -f
systemctl --user status ciclops-core
systemctl --user is-active ciclops-core
```

Na inicialização, procure por `Resumo inicial do Estado_Ambiente pronto`, `Serviço D-Bus org.ciclops.Core registrado em /org/ciclops/Core`, `Servidor do socket Unix do IPC iniciado` (o socket fica em `$XDG_RUNTIME_DIR/ciclops/core.sock`) e `Job diário de compactação do Registro_Eventos iniciado`. Cada compactação registra `Compactação diária do Registro_Eventos executada`.

O caminho do socket tem **uma** regra só, em `ciclops-ipc-proto` (`caminho_socket`), usada pelo Núcleo, pelo quickbar e pelo Console — assim os três procuram o socket no mesmo lugar. A regra é `$XDG_RUNTIME_DIR/ciclops/core.sock`; quando `XDG_RUNTIME_DIR` não está definida (ou está vazia), o fallback é o diretório temporário (`$TMPDIR`, ou `/tmp`), o que mantém o IPC acessível em shells de desenvolvimento fora da sessão gráfica.

### Estado implementado nesta base

Para não confundir o plano com o que realmente está disponível:

- `ciclops-console` ainda é apenas um binário de esboço (`println!("ciclops-console")`): o item "Abrir Console" da bandeja o inicia, mas não há interface de histórico nem de cadastro nesta versão.
- Não há binário `ciclops-seed` nem treino de palavra-chave implementado; `~/.local/share/ciclops/wakeword.model` é o caminho previsto no design para o modelo, ainda sem comando que o produza.
- Os canais de voz (wake word/STT) e a entrega falada da resposta não são iniciados pelo Núcleo nesta base; o atalho de teclado e a consulta por texto são os caminhos disponíveis. O único handler de domínio do IPC é `consultar_estado_estrutural`.

## Fonte da verdade

Este README é um resumo de alto nível com o passo a passo operacional. A especificação completa e normativa está em [`.kiro/specs/ciclops`](.kiro/specs/ciclops): `requirements.md` (requisitos EARS, premissas, riscos), `design.md` (arquitetura, crates, decisões técnicas) e `tasks.md` (plano de implementação).
