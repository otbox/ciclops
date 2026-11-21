# Documento de Design: Ciclops

| Campo | Valor |
|-------|-------|
| Feature | ciclops |
| Fluxo | requirements-first (requisitos, depois design, depois tarefas) |
| Base | requirements.md — Requisitos 1 a 18, premissas P1 a P18, Ambiente verificado, Riscos R-1 a R-5 |
| Estado | Décima primeira iteração — decisões posteriores à oitava revisão incorporadas (Opção B, seção 25; Requisito 7.5 falado, Requisito 18 e operação, seção 26) |
| Idioma | Português. As palavras-chave EARS citadas de requirements.md permanecem em inglês, como no documento de requisitos |

Marcação usada neste documento: **A confirmar** indica uma decisão de design assumida que precisa de validação na implementação (normalmente porque o acesso de rede ao `crates.io` retornou HTTP 403 durante esta sessão, impedindo baixar e medir a crate real — ver "Ambiente verificado" em requirements.md). Nenhuma decisão de arquitetura fica em aberto: toda vez que isso ocorre, o texto registra a escolha final e o que falta confirmar, nunca "use X ou Y".

## 1. Visão geral

Ciclops é um daemon Rust de segundo plano (o **Núcleo**) que observa Serviços_Monitorados por meio de Coletores plugáveis, mantém o Estado_Ambiente em memória e em SQLite, classifica cada fato observado como um Evento e decide — por regras determinísticas, nunca por LLM — se e como avisar o Usuário. Duas superfícies adicionais (o ícone do Modo_Bordo e o Console_Pessoal) e dois processos sob demanda (a barra de comando rápida e o motor de STT) se comunicam com o Núcleo por um socket Unix local. O projeto `ciclops/` neste repositório está vazio hoje; este design define a estrutura inicial do workspace Cargo.

A arquitetura segue à risca o pipeline conceitual do requirements.md — `Sistema/serviços/ações → Coletores → Estado_Ambiente → Motor_Eventos → Política_Atenção → (Voz / Console / Ações) → Registro_Eventos` — sem reordenar ou pular etapas. O LLM só entra em dois pontos que ficam **fora** desse pipeline de decisão: interpretar uma pergunta em linguagem natural e formular a resposta a partir do Estado_Ambiente já coletado (Requisitos 3.4 e 5.4), e explicar dados já coletados no Chat_Contextual (Requisito 12). Para garantir isso estruturalmente e não só por convenção, **nenhum dos dois pontos roda dentro do processo `ciclops-core`**: quem fala com o provedor de LLM é sempre um processo cliente (`ciclops-quickbar` ou `ciclops-console`, seção 8.4), nunca o Núcleo. A garantia estrutural correta (corrigida nesta iteração — Achado 3 da revisão) é mais restrita do que "nenhum cliente HTTP": `ciclops-core` **pode** conter um cliente HTTP genérico (`reqwest`), usado só pelo Coletor HTTP para checagens de saúde de um Serviço_Monitorado (seção 10); o que o Núcleo nunca importa é um SDK ou cliente configurado para falar com um **provedor de LLM** — a crate `nlu-client` (seção 3.2). É essa distinção, não a ausência de qualquer biblioteca HTTP, que torna fisicamente impossível para um uso de LLM influenciar a Política_Atenção: o cliente HTTP do Coletor HTTP só fala com os endereços que o Usuário cadastrou como Serviço_Monitorado (Requisito 10.1), nunca com um provedor de LLM, e não tem nenhum caminho de código que alimente a Política_Atenção com uma resposta de LLM. A seção 8.4 detalha como a chamada de LLM funciona para o Requisito 3/5 (consulta e voz) sem contradizer essa garantia.

A decisão de usar Rust para o Núcleo já foi tomada no requirements.md e não é reavaliada aqui. Este documento decide **como** estruturar esse núcleo, com números de custo de RAM/CPU documentados onde há dado medido nesta máquina e, onde não há (crate ainda não instalada, rede bloqueada), com a ordem de grandeza publicada pelo próprio projeto da dependência, marcada como estimativa a confirmar.

### 1.1 Mapa de processos

| Processo | Binário | Ciclo de vida | Por quê |
|---|---|---|---|
| Núcleo | `ciclops-core` | Sempre ativo (serviço systemd de usuário) | Coletores, Motor_Eventos, Política_Atenção, persistência, IPC, tray (Modo_Bordo), wake word |
| STT | `ciclops-sttd` | Nasce quando a Janela_Escuta termina de capturar o Comando_Voz (Requisito 5.3), morre após 120 s de ociosidade (P7) | Isola o custo pesado da transcrição (seção 6) do orçamento do Núcleo (Requisito 14.3) |
| Barra rápida | `ciclops-quickbar` | Nasce ao atalho de teclado ou à detecção de wake word, morre ao enviar/cancelar | Entrada de comando visível em até 300 ms (Requisito 9.4) sem ficar residente; também é quem chama o LLM para interpretar/formular a resposta do Requisito 3/5 (seção 8.4), para o Núcleo nunca precisar de um cliente de LLM |
| Console | `ciclops-console` | Nasce ao abrir o Console, morre ao fechar a janela | Requisito 14.7: zero custo com a janela fechada; também chama o LLM para o Chat_Contextual (Requisito 12) e, quando usado para consulta de texto, para o Requisito 3 (seção 8.4) |
| TTS | `espeak-ng` (binário do sistema, não um crate do workspace) | Nasce via `spawn` ao emitir uma Resposta_Falada, morre ao terminar de falar (seção 6.5) | Processamento de fala de um Evento Crítico é um evento raro e breve, não algo que valha manter residente — mesmo padrão de "processo filho sob demanda" do STT, mas sem custo de carregar modelo |

Nenhum desses processos compartilha memória; todos conversam só por IPC (seção 8), por um canal de processo filho dedicado (STT, seção 6.3), ou por `spawn` sem canal de volta (TTS, seção 6.5). `ciclops-quickbar` e `ciclops-console` compartilham a crate `nlu-client` (chamadas HTTP ao provedor de LLM, seção 8.4) — essa crate nunca é compilada dentro de `ciclops-core`.

## 2. Diagramas

### 2.1 Fluxo de dados (observação vs. consulta)

```mermaid
flowchart LR
    subgraph OBS["Pipeline de observação (decide alertar — sem LLM, sem rede)"]
        SYS["Sistema, serviços, processos,<br/>systemd, HTTP, logs"] --> COL["Coletores<br/>(trait Coletor, seção 7)"]
        COL --> EST["Estado_Ambiente<br/>(cache em memória + SQLite)"]
        EST --> MOT["Motor_Eventos"]
        MOT --> POL["Política_Atenção<br/>(máquina de estados, seção 5)"]
        POL --> ACO["Notificação visual<br/>D-Bus Notifications"]
        POL --> FAL["Resposta_Falada<br/>(TTS básico)"]
        POL --> ICO["Ícone do Modo_Bordo<br/>(ksni/SNI)"]
        MOT --> REG[("Registro_Eventos<br/>SQLite append-only")]
        POL --> REG
    end
    subgraph CONS["Pipeline de consulta (LLM roda no cliente; Núcleo só devolve fatos, nunca decide alerta)"]
        USR["Usuário: texto, atalho<br/>ou Comando_Voz transcrito"] --> LLMI["LLM (em ciclops-quickbar/console):<br/>interpreta a pergunta (Req 3.4/5.4)<br/>— seção 8.4"]
        LLMI -->|"IPC: consultar_estado_estrutural"| QRY["Núcleo: busca fatos no<br/>Estado_Ambiente e Registro_Eventos<br/>(determinístico, sem LLM)"]
        QRY -->|"IPC: estado_estrutural"| LLMF["LLM (no mesmo cliente):<br/>formula a resposta em prosa<br/>a partir dos fatos recebidos"]
        LLMF --> RESP["Resposta em texto<br/>(Console_Pessoal / Modo_Bordo)"]
        LLMI -. "LLM indisponível" .-> FALLBACK["Fallback determinístico:<br/>parsing por padrão fixo + resposta<br/>em template (seção 8.4)"]
        FALLBACK --> RESP
        CHAT["Chat_Contextual<br/>(Console_Pessoal, mesmo processo cliente)"] -->|"lê via consulta_contexto"| QRY
        CHAT -->|"chamada HTTP direta,<br/>fora do Núcleo"| LLM2["Provedor de LLM<br/>(local ou remoto, configurável)"]
        LLMI -.->|"mesma chamada HTTP,<br/>fora do Núcleo"| LLM2
        LLMF -.->|"mesma chamada HTTP,<br/>fora do Núcleo"| LLM2
    end
    EST -. "leitura" .-> QRY
    REG -. "leitura" .-> QRY
```

### 2.2 Processos: sempre ativo vs. sob demanda

```mermaid
flowchart TB
    subgraph SEMPRE["Sempre ativo em background"]
        CORE["ciclops-core<br/>tokio · coletores · Motor_Eventos<br/>Política_Atenção · IPC · ksni (tray) · wake word (rustpotter)"]
    end
    subgraph DEMANDA["Sob demanda — nascem e morrem conforme o uso"]
        STTD["ciclops-sttd<br/>whisper-rs, modelo 'base'<br/>nasce quando a Janela_Escuta termina<br/>de capturar o Comando_Voz (Req 5.3)<br/>morre após 120 s ocioso (P7)"]
        QUICK["ciclops-quickbar<br/>egui/eframe + crate nlu-client<br/>nasce ao atalho ou wake word<br/>morre ao enviar/cancelar"]
        CONSOLE["ciclops-console<br/>Tauri + webview + crate nlu-client<br/>nasce ao abrir, morre ao fechar"]
        TTS["espeak-ng (binário do sistema)<br/>spawn one-shot por Resposta_Falada<br/>morre ao terminar de falar (seção 6.5)"]
    end
    CORE -- "stdin/stdout framed,<br/>processo filho" --> STTD
    CORE -- "socket Unix (IPC)" --> QUICK
    CORE -- "socket Unix (IPC)" --> CONSOLE
    CORE -- "spawn one-shot,<br/>sem IPC de volta" --> TTS
    QUICK -. "HTTP direto, fora do Núcleo<br/>(nlu-client, seção 8.4)" .-> LLMPROV["Provedor de LLM<br/>(local ou remoto, configurável)"]
    CONSOLE -. "HTTP direto, fora do Núcleo<br/>(nlu-client + Chat_Contextual)" .-> LLMPROV
```

## 3. Núcleo em Rust: crates e runtime

### 3.1 Tabela de decisões

| Área | Crate escolhida | Alternativa considerada | Por que a escolhida venceu |
|---|---|---|---|
| Runtime assíncrono | `tokio`, multi-thread com `worker_threads(2)` | `async-std`, `smol` | `tokio` é o runtime assíncrono dominante do ecossistema Rust (maior cobertura de crates compatíveis, inclusive `zbus` e `rusqlite`+`tokio::task::spawn_blocking`); limitar a 2 threads de worker evita reservar pilhas de thread ociosas além do necessário em repouso (seção 10) |
| D-Bus | `zbus` (assíncrona, pura Rust) | `dbus-rs` (bind FFI sobre libdbus-1, confirmada em `1.16.2` via `pkg-config`) | `zbus` não depende de FFI/linkagem com libdbus — menos pontos de falha de build — e integra nativamente com o runtime `tokio` já escolhido, em vez de precisar de uma thread dedicada ao loop de eventos do D-Bus como o `dbus-rs` exige |
| Tray/SNI (Modo_Bordo) | `ksni` | Implementar o protocolo StatusNotifierItem manualmente sobre `zbus` | `ksni` já implementa o protocolo StatusNotifierItem/DBusMenu confirmado ativo nesta sessão (`busctl --user list \| grep -i statusnotifier` mostra `org.kde.StatusNotifierWatcher`, fornecido pelo processo `kded6`; `busctl --user introspect org.kde.StatusNotifierWatcher /StatusNotifierWatcher` confirma a propriedade `RegisteredStatusNotifierItems` com 2 itens já registrados por outros apps nesta sessão) e tem variante de backend em `zbus`, evitando reimplementar um protocolo de terceiros |
| Captura de áudio | `cpal` | `libpulse-binding`, `pipewire-rs` | `cpal` é o padrão de fato do ecossistema Rust de áudio, abstrai ALSA/Pulse/PipeWire pelo backend ALSA já confirmado funcional nesta máquina (`pactl info` mostra PipeWire 1.6.9 por trás da compatibilidade Pulse); não exige vincular diretamente a uma API específica de PipeWire que pode mudar |
| Wake word | `rustpotter` | `openWakeWord`/ONNX via `ort`, Vosk pequeno, Porcupine | ver seção 4 |
| STT | `whisper-rs` (binding sobre whisper.cpp) + modelo multilíngue "base" | `sherpa-onnx`/Parakeet, Vosk pt | ver seção 6 |
| Persistência | `rusqlite` (feature `bundled`), modo WAL | `sled`, `sqlx` | ver seção 5 |
| IPC | socket Unix + mensagens NDJSON | gRPC (`tonic`), D-Bus próprio | ver seção 8 |
| Cliente HTTP do Coletor HTTP | `reqwest` (dentro de `ciclops-core`, só no módulo `coletores/http.rs`) | `ureq` (síncrono, bloqueante) | `reqwest` é assíncrono nativamente sobre `tokio` (já escolhido como runtime), com connection pooling/keep-alive embutido (seção 10) — `ureq` exigiria `tokio::task::spawn_blocking` para não bloquear o runtime a cada verificação, uma camada extra sem necessidade; o custo de trazer `reqwest` para dentro de `ciclops-core` é aceito explicitamente (ver seção 1) porque ele nunca fala com um provedor de LLM, só com os endereços cadastrados pelo Usuário como Serviço_Monitorado |
| Serialização | `serde` + `serde_json` | — | formato de troca único entre IPC, persistência (`dados_brutos_json`) e configuração; já citado como dependência madura e onipresente |
| Logs internos | `tracing` + `tracing-subscriber` | `log` | padrão atual para apps assíncronas em `tokio`; necessário para depurar o ciclo de vida do STT (Requisito 14.6/14.8) sem instrumentação ad-hoc |

Nenhuma dessas crates pôde ser baixada e compilada nesta sessão (`crates.io` respondeu HTTP 403, ver "Ambiente verificado" em requirements.md); a escolha é justificada pela arquitetura documentada de cada uma (ausência ou presença de FFI, modelo de concorrência, protocolo que já reimplementa) e pelos fatos confirmados do ambiente (D-Bus, PipeWire, SQLite, Qt6 todos presentes e ativos). A tarefa de implementação deve reconfirmar versões e compilar antes de prosseguir — já registrado como ressalva no requirements.md.

### 3.2 Estrutura do workspace

```
ciclops/
  Cargo.toml                     # workspace
  crates/
    core/                        # bin ciclops-core
      src/
        main.rs                  # bootstrap: config, SQLite, IPC, coletores, política
        coletores/                # trait Coletor + implementações (seção 7)
        eventos/                  # Motor_Eventos
        atencao/                  # Política_Atenção (seção 5)
        persistencia/             # rusqlite, migrações, repositórios (seção 9)
        voz/                      # wake word (rustpotter) + supervisor do processo filho STT (seção 6)
        dbus/                     # notificações (zbus) + tray (ksni) (seção 8.3)
        ipc/                      # servidor do socket Unix (seção 8)
        modelo/                   # tipos compartilhados: Evento, Alerta, EstadoServico, ...
    sttd/                         # bin ciclops-sttd — processo filho isolado de STT
    quickbar/                     # bin ciclops-quickbar — egui/eframe + nlu-client
    console/                      # ciclops-console — app Tauri (src-tauri/ + frontend web) + nlu-client
    ipc-proto/                    # lib compartilhada: tipos de mensagem IPC (serde) — SEM cliente HTTP nem LLM
    nlu-client/                   # lib compartilhada: chamadas HTTP ao provedor de LLM (seção 8.4) — só quickbar/console
  scripts/                        # instalar.sh / desinstalar.sh (seção 26)
```

`ipc-proto` é compartilhada entre o Núcleo e as duas superfícies — mantém o contrato de mensagens (seção 8.1) num só lugar, com testes de (de)serialização que não dependem de nenhum dos binários, e **não tem nenhuma dependência de cliente HTTP nem de LLM** (ela é compilada dentro de `ciclops-core`, então qualquer dependência ali vazaria para o Núcleo). `nlu-client` é a crate que de fato chama o provedor de LLM (sobre `reqwest`, com a URL/chave do provedor configurado); só `ciclops-quickbar` e `ciclops-console` a importam — nunca `ciclops-core` nem `ipc-proto`. `ciclops-core` importa `reqwest` diretamente (não via `nlu-client`) só para o Coletor HTTP (seção 3.1, seção 10), o que é uma dependência deliberada e documentada, distinta de importar um cliente de LLM. Essa separação em duas crates de rede (`reqwest` genérico de um lado, `nlu-client` específico de provedor de LLM do outro) é o que torna a garantia da seção 1 verificável por inspeção do grafo de dependências: o critério correto (corrigido nesta iteração, Achado 3) é `cargo tree -p ciclops-core` nunca listar `nlu-client` nem nenhum SDK de provedor de LLM (ex.: `async-openai`, `ollama-rs`) — não "nunca listar `reqwest`", porque o Coletor HTTP legitimamente o faz.

## 4. Motor de wake word (sempre ativo)

O motor precisa caber nos tetos de repouso do Requisito 14.2 (≤150 MiB de RSS, Motor_WakeWord incluso) e 14.4 (≤2% de CPU médio), operar inteiramente local (Requisito 15.1) e aceitar qualquer Palavra_Chave em qualquer idioma, já que P18 deixa isso em aberto para o Usuário escolher.

| Opção | Mecanismo | Custo estimado de RAM/CPU | Problema |
|---|---|---|---|
| openWakeWord (bindings ONNX, ex. crate `ort`) | Rede neural pequena (CNN) sobre espectrograma, modelos pré-treinados por palavra | Modelo em si é pequeno (poucos MiB), mas o runtime ONNX Runtime (biblioteca C++) soma dezenas de MiB de RSS quando carregado; `pacman -Qs onnxruntime` não retornou nada — não está instalado nesta máquina | FFI + dependência C++ pesada ausente do sistema; treinar uma palavra-chave nova em português exige pipeline Python externo ao binário final |
| Vosk pequeno usado só como keyword spotter | Motor Kaldi completo de STT, usado apenas para detectar uma palavra | Historicamente ~150–300 MiB de RSS carregado, já no limite ou acima do teto de 150 MiB do Requisito 14.2 **só com o wake word** | Usar um motor de STT completo para fazer só detecção de palavra-chave desperdiça a maior parte do orçamento de repouso |
| Porcupine (Picovoice) | Motor nativo em C, muito leve (poucos MiB, CPU muito baixo) | Baixo (ordem de poucos MiB) — mas não é o motivo da rejeição | Proprietário: exige `AccessKey` validada pela Picovoice e tem limitações de licença para palavras-chave customizadas fora do inglês; introduz uma dependência de fornecedor externo para uma função que o Risco R-1 exige ser inteiramente local e sob controle do Usuário |
| **`rustpotter` (escolhida)** | 100% Rust, sem FFI; extrai MFCC do áudio e compara com um modelo treinado a partir de 3–5 gravações da própria Palavra_Chave dita pelo Usuário — não é rede neural | **Estimado (a confirmar, seção 1) a partir do próprio mecanismo, não só qualitativo:** buffer de áudio circular para ~2s a 16 kHz mono PCM16 ≈ 64 KiB; janela de análise MFCC (frames de ~25ms com passo de ~10ms sobre esses 2s, ~13 coeficientes por frame) ≈ algumas dezenas de KiB de matriz de features; modelo de referência (3–5 gravações de 1–4s cada, já reduzidas a MFCC, não o áudio bruto) ≈ poucas centenas de KiB; somado ao overhead fixo do processo Rust (sem runtime de inferência) e ao buffer de captura do `cpal`, a estimativa de heap residente do motor fica na faixa de **~1–5 MiB**, muito abaixo do teto de 150 MiB (P9) mesmo somado aos ~25 MiB de base do Núcleo (P8). CPU por frame é extração de MFCC + distância vetorial (Dynamic Time Warping), não multiplicação de matrizes de uma rede — mais barato por frame que qualquer alternativa com rede neural. Número a confirmar por medição real na suíte do Requisito 14.8 assim que a crate puder ser compilada (rede bloqueada nesta sessão), no mesmo padrão de ressalva já usado no restante do documento | — |

**Decisão final: `rustpotter`.** Funciona com qualquer palavra e qualquer idioma porque é treinado a partir da própria voz do Usuário (resolve a Q1/P18 sem fixar idioma nem depender de um conjunto de modelos pré-treinados por idioma), não introduz nenhuma biblioteca C de inferência nem dependência de rede/fornecedor (atende Requisito 15.1 e Risco R-1 de forma estrutural, não só por configuração), e seu custo plausível de RAM/CPU deixa folga confortável sob os tetos de 150 MiB (P9) e 2% de CPU (P11) — a confirmar com medição real na suíte automatizada do Requisito 14.8, já que o download da crate foi bloqueado nesta sessão.

**Risco de manutenção (nota, no mesmo padrão do Risco R-3):** última publicação conhecida (não verificada nesta sessão por `crates.io` estar bloqueado — a confirmar na implementação): `3.0.2`, de 2023-10-01 — o que indicaria mais de dois anos sem nova versão até a data deste design. O mecanismo (MFCC + Dynamic Time Warping sobre gravações de referência, sem rede neural) é simples o bastante para não precisar de manutenção ativa frequente, e o repositório (`GiviMAD/rustpotter`) continua publicamente disponível; ainda assim, se o projeto for arquivado ou um bug bloqueador for encontrado, a análise desta seção (motor leve, sem FFI, baseado em comparação de features) serve como critério para escolher um substituto equivalente, não só o nome da crate.

**Fluxo de treino da Palavra_Chave (corrigido nesta rodada — Achado 4):** o Console_Pessoal pede ao Usuário 3 a 5 gravações curtas da palavra escolhida e envia os buffers ao Núcleo pelo mesmo socket NDJSON do IPC (seção 8.1) — nunca pelo canal binário por tamanho da seção 6.3, que é exclusivo do protocolo Núcleo↔`ciclops-sttd` e não tem a outra ponta (Console) conectada a ele. Para não reintroduzir o problema que a seção 6.3 evita (áudio binário dentro de um protocolo de texto), cada amostra é codificada em Base64 antes de entrar no JSON: `{"tipo":"treinar_palavra_chave","id":"<uuid>","amostras":["<base64 de PCM16 16kHz mono>", ...]}` (nova mensagem do catálogo, seção 8.1). Isso é aceitável aqui e não contradiz a razão de ser do framing binário da seção 6.3: o treino é um evento raro, de poucas amostras curtas (1–4s cada, ≈32–128 KiB de PCM por amostra, portanto algumas centenas de KiB mesmo com o acréscimo de ~33% do Base64), não o fluxo contínuo de áudio em tempo real que motivou o framing binário por tamanho para o STT. Ao receber `treinar_palavra_chave`, o Núcleo decodifica as amostras, treina o modelo com `rustpotter` e responde `{"tipo":"palavra_chave_treinada","id":"<uuid>"}` em caso de sucesso, ou `{"tipo":"erro","id":"<uuid>","mensagem":"..."}` em caso de áudio insuficiente/ruim (seção 11), persistindo o modelo treinado em `~/.local/share/ciclops/wakeword.model` (fora do SQLite, por ser um blob binário específico de um motor, não um dado relacional).

## 5. Política de atenção: máquina de estados determinística

Nenhuma etapa desta seção chama rede ou LLM — é puro Rust síncrono sobre dados em memória, testável por testes unitários alimentando sequências sintéticas de Evento (atende Requisito 6.7 e Requisito 16.3 diretamente).

### 5.1 Estado em memória

```rust
/// Um episódio aberto por (ServicoId, TipoEvento): a entrada vive até o Alerta ser
/// resolvido (seção 5.3) — NUNCA é removida quando `fim_contagem` passa.
struct AlertaAberto {
    alerta_id: AlertaId,
    contagem: u32,
    inicio_contagem: Instant,
    fim_contagem: Instant,   // inicio_contagem + debounce_segundos configurado; limita SÓ a contagem
    manifestado: bool,       // este Alerta já interrompeu o Usuário alguma vez? (pode virar true depois, seção 5.2)
}

// chave: (ServicoId, TipoEvento) -> Alerta aberto, se houver (no máximo um por par, seção 9.2)
type AlertasAbertos = HashMap<(ServicoId, TipoEvento), AlertaAberto>;
```

Esse mapa é reconstruído na inicialização a partir dos Alertas ainda não resolvidos no SQLite (`SELECT * FROM alertas WHERE resolvido_em IS NULL`, seção 9.2), para sobreviver a uma reinicialização do Núcleo sem perder o episódio em andamento — **inclusive quando `fim_contagem` já passou**, porque o que impede um Alerta novo é o episódio aberto, não a janela de contagem (seção 5.2). `contagem`, `manifestado` e o fim da janela são restaurados das colunas `contagem`, `manifestado` e `fim_janela_debounce` da linha.

**Exclusão mútua sob até 50 Coletores concorrentes (corrigido nesta rodada — Achado 1):** `processar_evento` (seção 5.4) é pura e determinística isoladamente, mas nada no texto anterior garantia que só uma execução dela estivesse em andamento por vez — com até 50 verificações concorrentes (`tokio::spawn`, 2 `worker_threads`, seção 10) chegando a qualquer momento, duas tarefas de Coletor poderiam ler e escrever `AlertasAbertos`/o SQLite ao mesmo tempo, quebrando o determinismo exigido pelo Requisito 6.7 em runtime, mesmo com a função sendo testável de forma determinística quando isolada em teste unitário (seção 5.4). Este design resolve isso no mesmo padrão já usado para `espeak-ng` (fila `tokio::sync::mpsc`, seção 6.5): as tarefas de Coletor, geridas pelo `RegistroColetores` (seção 7), nunca tocam `AlertasAbertos` nem chamam `processar_evento`/escrevem no SQLite diretamente — elas só produzem um

```rust
pub struct ResultadoColeta {
    pub servico_id: ServicoId,
    pub tipo_verificacao: &'static str, // 'processo' | 'systemd' | 'http' | 'porta_rede' | 'arquivo_log' — o que foi checado, não o tipo de Evento
    pub resultado: Result<EstadoColetado, ErroColeta>,
    pub coletado_em: Instant,
}
```

e o enviam a um único `tokio::sync::mpsc::channel<ResultadoColeta>`, criado no bootstrap do `ciclops-core`. Do outro lado do canal, uma única tarefa de vida longa (`tokio::spawn`, criada uma vez) — o **Motor_Eventos** — consome os itens em ordem de chegada, um por vez: para cada `ResultadoColeta`, ela primeiro classifica o `TipoEvento` (parágrafo seguinte), depois chama `processar_evento` (seção 5.4) sobre o `AlertasAbertos` que só ela possui e muta, persiste o resultado no SQLite e, se for o caso, dispara os efeitos (notificação visual, fila de TTS da seção 6.5). Como só essa tarefa jamais lê ou escreve `AlertasAbertos` ou as tabelas `eventos`/`alertas`, não há necessidade de `Mutex`/`RwLock` sobre esse estado — a exclusividade vem de ser o único consumidor do canal, não de um lock disputado por até 50 produtores. Isso estende ao caminho de Coletores a mesma garantia estrutural que a seção 6.5 já dava à fila de TTS: um único ponto de serialização por recurso compartilhado, nunca acesso concorrente direto.

**Classificação de `TipoEvento` dentro do Motor_Eventos, não na tarefa produtora (corrigido na 5ª rodada — Finding 1 da 5ª revisão; assinatura de `classificar` corrigida na 6ª rodada — Finding 1 do `design-gate.json`):** `ResultadoColeta` não carrega `tipo_evento` porque classificá-lo corretamente (`'queda_servico'` vs. `'recuperacao_servico'`, `'falha_coleta'` vs. `'recuperacao_coleta'`, seção 7) exige comparar o resultado atual com o estado anterior do Serviço_Monitorado — e esse estado é, pela própria garantia acima, exclusividade do Motor_Eventos. Se a tarefa produtora de Coletor precisasse ler esse estado para preencher o campo, reabriria a condição de corrida entre até 50 produtores que esta seção resolve.

Esse estado anterior vive num mapa novo, mantido só pelo Motor_Eventos — não uma leitura de `estado_servico` (tabela SQLite com 5 valores textuais, seção 9.2) nem uma releitura de `AlertasAbertos` (que só tem entrada quando a Severidade já abriu um Alerta, gate `ALERTAVEL` da seção 5.2, um critério diferente de "houve um resultado anterior para este Serviço"):

```rust
/// Mantido só pelo Motor_Eventos, atualizado a cada ResultadoColeta processado — nunca lido do
/// SQLite durante a operação normal, exceto a leitura única de inicialização (ver abaixo).
enum UltimoResultadoConhecido {
    SemDados,
    UltimoSucesso(EstadoColetado),
    UltimaFalhaColeta,
}

type EstadoServicos = HashMap<ServicoId, UltimoResultadoConhecido>;
```

**Reconstrução de `EstadoServicos` na inicialização (corrigido nesta rodada — achado único da 7ª revisão):** assim como `AlertasAbertos` acima, `EstadoServicos` também precisa sobreviver a uma reinicialização do Núcleo — sem isso, todo reinício (planejado ou via `Restart=on-failure`, seção 11) que coincida com uma recuperação real de um Serviço_Monitorado faria o primeiro `ResultadoColeta` pós-reinício casar com `(Ok(Operacional), SemDados)` em `classificar`, que devolve `None`: nenhum Evento `recuperacao_servico` é criado, o `Alerta` original fica para sempre com `resolvido_em IS NULL`, e o ícone do Modo_Bordo (seção 8.3) continua mostrando a pior Severidade mesmo com o serviço de fato operacional — quebra silenciosa do Requisito 2.2/2.3/6.5. A fonte de reconstrução é a tabela `eventos` (seção 9.2), não `estado_servico`: esta última não tem, em nenhuma outra parte deste design, um caminho de escrita documentado, então não é uma fonte confiável para reconstruir estado. No bootstrap do Motor_Eventos, antes de começar a consumir o canal, para cada Serviço_Monitorado cadastrado (`servicos_monitorados`) o Núcleo executa `SELECT tipo_evento FROM eventos WHERE servico_id = ? ORDER BY ocorrido_em DESC LIMIT 1` (apoiado por `idx_eventos_servico_recente`, seção 9.2 — `idx_eventos_busca` não sustenta esta consulta: tipo_evento/severidade ficam sem restrição de igualdade entre servico_id e ocorrido_em, então não entrega as linhas de um servico_id já ordenadas globalmente por ocorrido_em; corrigido nesta rodada — Achado 2) e traduz o `tipo_evento` da linha mais recente: `'falha_coleta'` → `UltimaFalhaColeta`; `'recuperacao_coleta'` ou `'recuperacao_servico'` → `UltimoSucesso(EstadoColetado::Operacional { detalhe: None })` (a última coleta conhecida teve sucesso); `'queda_servico'` → `UltimoSucesso(EstadoColetado::ComProblema { motivo: "reconstruído na inicialização".to_string() })` — a escolha entre `ComProblema`/`Indisponivel` não importa aqui porque `classificar` trata as duas variantes de forma idêntica em todos os seus braços (sempre agrupadas como `ComProblema { .. } | Indisponivel { .. }`); nenhuma linha encontrada → a entrada nem é inserida no mapa, o que `classificar` já trata como `SemDados` por omissão. Essa leitura é única por inicialização (não por evento), preservando a propriedade "sem I/O" de `processar_evento`/`classificar` durante a operação normal — no mesmo espírito já usado para `EstadoDebounce` ("reconstruído na inicialização... para sobreviver a uma reinicialização do Núcleo sem perder [o estado necessário para detectar recuperação]").

Por isso a classificação é o primeiro passo do loop consumidor, antes de montar o `Evento` que alimenta `processar_evento` (seção 5.4):

```rust
fn classificar(
    resultado: &Result<EstadoColetado, ErroColeta>,
    estado_anterior: &UltimoResultadoConhecido,
) -> Option<&'static str> {
    match (resultado, estado_anterior) {
        (Err(_), _) => Some("falha_coleta"),
        (Ok(EstadoColetado::ComProblema { .. } | EstadoColetado::Indisponivel { .. }), _) => Some("queda_servico"),
        (Ok(EstadoColetado::Operacional { .. }), UltimoResultadoConhecido::UltimaFalhaColeta) => Some("recuperacao_coleta"),
        (Ok(EstadoColetado::Operacional { .. }), UltimoResultadoConhecido::UltimoSucesso(EstadoColetado::ComProblema { .. } | EstadoColetado::Indisponivel { .. })) => Some("recuperacao_servico"),
        (Ok(EstadoColetado::Operacional { .. }), _) => None, // sem problema anterior — nenhum Evento
    }
}
```

chamada só pelo Motor_Eventos, com o `EstadoServicos` que só ele possui e muta. O retorno `Option<&'static str>` resolve o quinto caso da regra, que a assinatura anterior (`&'static str` fixo) não conseguia representar: um `Ok` de sucesso sem nenhum problema anterior devolve `None` e não produz Evento algum (nenhuma transição a registrar) — o Motor_Eventos só monta e persiste um `Evento` quando `classificar` devolve `Some`. Os outros quatro casos: `Err(ErroColeta::_)` classifica como `'falha_coleta'`; `Ok(EstadoColetado::ComProblema | Indisponivel)` classifica como `'queda_servico'`; um `Ok` de sucesso que sucede `UltimoResultadoConhecido::UltimaFalhaColeta` classifica como `'recuperacao_coleta'`; um `Ok` de sucesso que sucede um `UltimoResultadoConhecido::UltimoSucesso` com `ComProblema`/`Indisponivel` classifica como `'recuperacao_servico'`. Depois de cada chamada, o Motor_Eventos atualiza a entrada do `ServicoId` em `EstadoServicos` para refletir o `resultado` recém-processado (`UltimaFalhaColeta` se `Err`, `UltimoSucesso(estado)` se `Ok`) — `EstadoServicos` é um `HashMap` em memória do Motor_Eventos, nunca uma leitura de SQLite durante a operação normal (a única leitura de SQLite acontece uma vez, no bootstrap, para reconstruir o mapa — parágrafo acima), preservando a propriedade "sem I/O" que a seção 5.4 atribui à Política_Atenção. `ResultadoColeta.tipo_verificacao` não participa dessa classificação — serve só para o Motor_Eventos resolver qual Coletor originou o resultado (ex.: para compor o `body` da notificação, seção 7), nunca para decidir o `tipo_evento`.

### 5.2 Regra de decisão para um Evento novo

```mermaid
flowchart TD
    EVT["Evento recebido do Coletor"] --> CLS["Classificar Severidade<br/>= config_tipo_evento.severidade_padrao<br/>do tipo_evento (Req 6.6, seção 9.2)"]
    CLS --> RESOLVDEB["Resolver debounce_segundos efetivo:<br/>servicos_monitorados.debounce_segundos<br/>se não-NULL (override, Req 10.3),<br/>senão config_tipo_evento.debounce_segundos (Req 6.6)"]
    RESOLVDEB --> LOG["Registrar em Registro_Eventos<br/>(sempre — Req 4.4 / 6.1)"]
    LOG --> ALERTAVEL{"A Severidade por si só<br/>alertaria?<br/>(Informativo = não; Relevante/Crítico = sim)<br/>Req 6.1–6.3"}
    ALERTAVEL -- "não (Informativo)" --> FIM1["Fim: sem Alerta<br/>nenhuma linha criada em alertas<br/>(Req 6.1)"]
    ALERTAVEL -- "sim" --> EPISODIO{"Existe AlertaAberto para<br/>(Serviço, Tipo)?<br/>(resolvido_em IS NULL)"}
    EPISODIO -- "não" --> NOVO["Cria novo Alerta, contagem=1<br/>Abre a janela de contagem<br/>(fim_contagem = agora + debounce_segundos)<br/>Insere em AlertasAbertos"]
    EPISODIO -- "sim" --> CONTAGEM{"agora <= fim_contagem?"}
    CONTAGEM -- "sim" --> AGRUPA["Incrementa contagem do Alerta aberto<br/>(Req 2.4/6.4) — nunca cria novo Alerta"]
    CONTAGEM -- "não" --> REGISTRA["Só o Evento fica registrado<br/>contagem congelada, nada mais muda<br/>(o episódio continua aberto)"]
    AGRUPA --> MANIF{"Esse Alerta já foi<br/>manifestado alguma vez?"}
    REGISTRA --> MANIF
    MANIF -- "sim" --> ATUALIZA["Se veio de AGRUPA: reemite Notify com<br/>replaces_id = notificacao_dbus_id<br/>e a nova contagem no corpo (Req 2.4/6.4)"]
    MANIF -- "não" --> MODOSUP
    NOVO --> MODOSUP{"Modo_Operação suprime esta<br/>Severidade agora?<br/>(Concentração suprime Relevante, Req 7.2;<br/>Silencioso suprime Informativo/Relevante, Req 7.3)"}
    MODOSUP -- "sim" --> MARCAF["manifestado = false (ou permanece false)<br/>registra só no log, sem notificar<br/>(Req 7.2/7.3)"]
    MODOSUP -- "não" --> CFGTIPO{"config_tipo_evento permite<br/>visual/fala para este tipo?<br/>(Req 13.3 — só restringe,<br/>nunca estende a Severidade)"}
    CFGTIPO --> MARCAV["manifestado = true<br/>emite notificação visual se<br/>permite_notificacao_visual=1,<br/>Resposta_Falada se permite_resposta_falada=1<br/>(Req 6.2/6.3/13.3)<br/>— na manifestação tardia, atualiza o Alerta<br/>existente em vez de criar outro"]
    ATUALIZA --> FIM2["Fim"]
    MARCAF --> FIM2
    MARCAV --> FIM2
```

**Decisão de design: um Alerta por episódio, com a janela de debounce limitando só a contagem (Opção B).** Dois conceitos ficam explicitamente separados nesta seção: o **episódio** (um `Alerta` com `resolvido_em IS NULL` para um par `(ServicoId, TipoEvento)`, representado em memória por `AlertasAbertos`) e a **janela de debounce** (`inicio_contagem`..`fim_contagem`). Um novo `Alerta` só nasce no ramo `NOVO`, que exige **não existir episódio aberto** para o par — o fim da janela nunca abre outro Alerta. Sem essa separação, um serviço que continua fora geraria um Alerta e uma notificação novos a cada `debounce_segundos`, repetindo o aviso indefinidamente e contradizendo o Requisito 2 ("sem repetir avisos"). Enquanto o episódio está aberto, cada ocorrência continua gerando sua linha em `eventos` (nó `LOG`), mas depois de `fim_contagem` a `contagem` fica **congelada** no valor atingido ao fim da janela: ela significa "ocorrências dentro da janela de debounce", exatamente o agrupamento pedido pelos Requisitos 2.4/6.4, e o comportamento permanece determinístico. A recuperação (seção 5.3) é o único encerramento do episódio; só uma queda **depois** dela abre um episódio novo.

A janela de contagem **não é reiniciada** a cada nova ocorrência dentro dela — fica fixa a partir da primeira ocorrência (`inicio_contagem`). Com janela fixa, o comportamento é previsível e testável (dado N eventos com timestamps conhecidos, o resultado é determinístico), e a contagem exibida ao Usuário tem um significado estável em vez de depender de quando a última ocorrência chegou.

O gate único da iteração anterior deste design ("Severidade + Modo_Operação permitem Alerta?") misturava dois critérios de natureza diferente e por isso contradizia a seção 5.3/9.2 (Achado 1 da revisão): a Severidade decide se existe um `Alerta` (uma linha na tabela, Req 6.1), enquanto o Modo_Operação decide se esse `Alerta` é `manifestado` (se o Usuário de fato é interrompido, Req 7.1–7.3). Separar os dois gates torna as duas perguntas independentes e consistentes com o comentário da coluna `manifestado` no esquema (seção 9.2): um Evento Relevante suprimido pelo Modo Concentração **cria** um `Alerta` com `manifestado = false` (não "sem Alerta nenhum"), e é essa linha que a regra "Resolvido" (seção 5.3) consulta depois.

**Restrição adicional por tipo de Evento no nó `MARCAV` (corrigido nesta rodada — Achado 2, Requisito 13.3; gate `CFGTIPO` adicionado ao diagrama acima na 5ª rodada, Finding 2):** ao chegar no nó `MARCAV` (Modo_Operação não suprimiu), o Núcleo consulta `config_tipo_evento.permite_notificacao_visual`/`permite_resposta_falada` (seção 9.2) do `tipo_evento` sendo classificado e aplica um AND lógico sobre o que a Severidade já decidiu: a notificação visual só é emitida se `permite_notificacao_visual = 1` **e** a Severidade a exigiria (Relevante/Crítico); a Resposta_Falada só é emitida se `permite_resposta_falada = 1` **e** a Severidade a exigiria (Crítico, Req 6.3) **e** a voz estiver habilitada (Req 13.4). Nenhuma combinação dessas colunas pode fazer um Evento Informativo notificar ou um Evento Relevante falar — elas só restringem dentro do que o Requisito 6 já permite, nunca estendem, conforme o texto literal do Requisito 13.3. O `Alerta` continua sendo criado com `manifestado = true` nesse caso (a restrição é sobre o canal de entrega, não sobre a existência do `Alerta`); se ambas as colunas forem 0, o efeito observável é equivalente a `manifestado = false` (só log), mas o valor de `manifestado` em si reflete a decisão do Modo_Operação (gate `MODOSUP`), não a de `config_tipo_evento` — são restrições independentes, documentadas separadamente para não confundir a causa de um Alerta silencioso. **O mesmo nó `MARCAV` atende a manifestação tardia** (caminho `MANIF -- não`): nesse caso nenhum `Alerta` novo é criado — o Núcleo só atualiza `manifestado` para `1` na linha do episódio já aberto e emite os efeitos (notificação com `replaces_id = 0`, pois não há notificação na tela, salvando o `notificacao_dbus_id` retornado; Resposta_Falada se for o caso).

**Mudança de Modo_Operação com um episódio aberto (Req 7.4) e manifestação tardia:** o Requisito 7.4 pede que o novo modo se aplique "aos Eventos **seguintes**", não retroativamente — por isso trocar o modo **nunca emite notificação por si só** nem rebaixa `manifestado` de um `Alerta` já manifestado. O que acontece é no **próximo Evento** do par `(Serviço, Tipo)`: se o episódio aberto ainda tem `manifestado = false` (foi suprimido na criação pelo Modo Concentração/Silencioso) e o modo **atual** permite notificar aquela Severidade, o fluxo cai em `MANIF -- não` → `MODOSUP -- não` → `MARCAV`, que manifesta **tardiamente o Alerta existente**, sem criar outro episódio. Assim, `manifestado` deixa de significar "o modo no instante da criação" e passa a significar "**este Alerta já interrompeu o Usuário alguma vez?**" — é monotônico (`0 → 1`, nunca volta a `0`) e é exatamente o campo que a regra "Resolvido" (seção 5.3) consulta para decidir se a recuperação também gera Alerta. Isso evita os dois extremos indesejados: notificar retroativamente no instante da troca de modo, e perder para sempre o aviso de um problema que continua ativo depois que o Usuário saiu da Concentração.

**Onde o Usuário de fato vê a contagem atualizada (corrigido nesta iteração — Achado 3 da revisão):** os Requisitos 2.4/6.4 pedem "agrupar ocorrências, atualizando a contagem exibida" — a coluna `alertas.contagem` (seção 9.2) guarda o número, mas isso só satisfaz o requisito se o Usuário efetivamente a vê em algum lugar. Este design decide os dois caminhos abaixo, não mutuamente exclusivos:

1. **Notificação visual já manifestada:** se o `Alerta` do nó `AGRUPA` já tinha `manifestado = true` (uma notificação `Notify` já está na tela, com `notificacao_dbus_id` salvo), o Núcleo chama `Notify` de novo com `replaces_id = notificacao_dbus_id` e um corpo de texto que inclui a nova contagem (ex.: *"nginx indisponível (3ª ocorrência)"*), atualizando `notificacao_dbus_id` se o servidor de notificações devolver um id diferente (nó `ATUALIZA` do fluxograma). Se o `Alerta` tinha `manifestado = false` (suprimido pelo Modo_Operação), não há notificação na tela para atualizar — o incremento só muda o banco, o caminho 2 abaixo é quem o torna visível, e a notificação só aparece se/quando houver manifestação tardia (nó `MARCAV`). **Depois de `fim_contagem`** (ramo `REGISTRA`), nenhuma chamada `Notify` é feita: a contagem congelada não muda o texto, e a indicação contínua de que o problema segue ativo fica no ícone do Modo_Bordo (seção 8.3, que considera todo Alerta não resolvido) e no Console — nunca numa notificação repetida.
2. **Registro_Eventos no Console (Requisito 4.1):** a visão de Evento exibida pelo Console_Pessoal (seção 4 de requirements.md) passa a incluir a coluna `contagem`, obtida por `JOIN` entre `eventos` e `alertas` (via `alertas.evento_origem_id = eventos.id`, seção 9.2) — para o Evento que abriu o Alerta (`NOVO`, seção 5.2), a contagem exibida é a do `Alerta` associado no momento da consulta, não um valor fixo capturado na criação. Eventos agrupados por debounce que não abriram o próprio Alerta (os que só incrementaram, nó `AGRUPA`) continuam listados individualmente no Registro_Eventos (ele é append-only, cada ocorrência tem sua própria linha), mas a contagem mostrada em qualquer um deles aponta para o mesmo `Alerta` agrupador, deixando claro ao Usuário que fazem parte do mesmo grupo.

### 5.3 Regra "Resolvido"

```mermaid
flowchart TD
    REC["Evento de recuperação do Coletor"] --> LOGR["Registrar em Registro_Eventos"]
    LOGR --> ABERTO{"Existe Alerta aberto (não resolvido)<br/>para este Serviço + tipo de queda?"}
    ABERTO -- "não" --> FIMR1["Fim: sem Alerta de recuperação"]
    ABERTO -- "sim" --> LIMPA["Remove a entrada (ServicoId, TipoEvento)<br/>de AlertasAbertos AGORA, encerrando o episódio,<br/>mesmo que fim_contagem ainda não tenha passado"]
    LIMPA --> MANI{"Esse Alerta tinha<br/>manifestado = true?"}
    MANI -- "não" --> FIMR2["Fim: só log<br/>(o problema original foi suprimido — Req 6.5)<br/>Marca resolvido_em = agora"]
    MANI -- "sim" --> ALERTAR["Emite Alerta de recuperação<br/>Fecha a notificação original via CloseNotification<br/>Marca resolvido_em = agora"]
```

O campo `manifestado` (não a Severidade por si só) é a chave da regra: um Evento Relevante suprimido pelo Modo Concentração (Requisito 7.2) ainda cria um `Alerta` (seção 5.2, gate `ALERTAVEL`), mas com `manifestado = false` (gate `MODOSUP`), então sua recuperação também não gera Alerta — exatamente o texto literal do Requisito 6.5 ("somente quando o Alerta do problema original foi emitido ao Usuário"), e não uma aproximação por severidade. Com os dois gates separados (seção 5.2), o ramo `MANI -- não` deste fluxograma é alcançável: é exatamente o caso de um `Alerta` existente que **nunca** chegou a ser manifestado — nem na criação nem tardiamente. Se a manifestação tardia já ocorreu (`manifestado = 1`), a recuperação gera Alerta normalmente, mesmo que a notificação original só tenha aparecido bem depois da queda.

**Liberação do episódio ao resolver:** o nó `LIMPA` remove a entrada de `AlertasAbertos` para aquele `(ServicoId, TipoEvento)` imediatamente ao resolver, seja `manifestado` `true` ou `false`, independentemente de quanto tempo resta até `fim_contagem`. É a única operação que tira uma entrada do mapa: o fim da janela de contagem não remove nada (seção 5.2, gate `CONTAGEM`). Sem o `LIMPA`, uma queda em t=0 (Alerta A, janela até t=300s), seguida de recuperação em t=50s e de uma nova queda em t=60s cairia incorretamente no ramo `AGRUPA`, incrementando a contagem de um Alerta A já resolvido em vez de abrir um Alerta B novo — o Usuário não seria avisado da queda nova. Com o `LIMPA`, a próxima ocorrência depois de uma recuperação sempre cai no ramo `NOVO` do gate `EPISODIO` (seção 5.2) e abre um Alerta novo — nunca reaproveita o episódio de um problema já marcado como resolvido. Essa remoção é parte da mesma transação de persistência que marca `resolvido_em` (seção 9.2), para o estado em memória e o SQLite nunca divergirem sobre se o episódio ainda está aberto.

### 5.4 Testabilidade

A Política_Atenção é uma função pura `processar_evento(alertas_abertos, evento, config, modo_operacao, agora) -> (novo_estado, AcoesEmitir)`, sem I/O. Isso permite testes unitários que alimentam sequências de Eventos com timestamps controlados (sem `sleep` real) e verificam as ações resultantes — cobre as 5 regras do Requisito 6 sem precisar de SQLite, D-Bus nem rede, satisfazendo o Requisito 16.3 diretamente. Os efeitos colaterais (persistir, notificar) ficam numa camada fina em volta dessa função, testada separadamente por integração com um SQLite temporário e um `NotificationSink` falso (seção 11).

**Forma do retorno (corrigido na 11ª iteração, a partir da suíte de testes TDD escrita antes da implementação):** o retorno é um **conjunto** de ações, não zero-ou-uma. O nó `MARCAV` da seção 5.2 pode determinar **dois** efeitos no mesmo Evento — notificação visual **e** Resposta_Falada (Evento Crítico com `permite_notificacao_visual = 1` e `permite_resposta_falada = 1`) — e um `Option<AcaoEmitir>` seria incapaz de representar os dois simultaneamente, obrigando a implementação a mentir sobre um dos canais. O contrato fica:

```rust
/// Conjunto de efeitos a entregar ao Usuário por um Evento.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AcoesEmitir {
    /// Notificação visual a emitir (Req 6.2/6.3) — com `replaces_id` quando substitui uma
    /// notificação já em tela (nó `ATUALIZA`).
    pub notificacao_visual: Option<NotificacaoVisual>,
    /// Resposta_Falada a falar (Req 6.3, só Crítico).
    pub resposta_falada: Option<String>,
    /// Atualização da contagem exibida de um Alerta já manifestado (Req 2.4/6.4, nó `ATUALIZA`).
    /// **Não carrega `replaces_id`**: a função pura não conhece o id de notificação em tela —
    /// quem persiste o Alerta é quem preenche o `notificacao_dbus_id` e usa esse valor como
    /// `replaces_id` ao reemitir o `Notify` (reconciliado na 11ª iteração, observação do revisor
    /// da Task 3.6; o fluxograma da seção 5.2 descreve o efeito, o contrato da 5.4 define quem
    /// carrega o id). O texto do corpo da notificação é montado nessa camada de persistência.
    pub atualizacao_contagem: Option<AtualizacaoContagem>,
    /// Alerta de recuperação a emitir (Req 6.5, nó `ALERTAR`).
    pub recuperacao: Option<Recuperacao>,
}
```

Com essa forma, "nenhuma ação" é `AcoesEmitir::default()` (todos os campos `None`), e cada canal é independente — o que também deixa explícito que a decisão de notificar e a de falar são **restrições separadas** (nó `CFGTIPO`, Requisito 13.3): um Evento Crítico pode notificar visualmente sem falar (`permite_resposta_falada = 0`), falar sem notificar, ou fazer ambos. O `agora: Instant` entra como parâmetro explícito (o relógio é injetado) para que a função permaneça pura e determinística — nenhuma leitura de relógio de parede e nenhum `sleep` (Requisito 6.7/16.3).

## 6. Subsistema de voz: STT sob demanda em processo filho isolado

### 6.1 Por que processo filho, não só "descarregar da memória"

O Requisito 14.6 exige que o RSS do Núcleo volte à faixa de repouso em até 10 segundos após o STT ficar ocioso. Descarregar um runtime de inferência (ONNX Runtime, whisper.cpp) dinamicamente dentro do mesmo processo via `dlclose`/`drop` não garante devolução de memória ao sistema operacional de forma confiável — fragmentação do alocador e páginas que a biblioteca C nunca libera de volta ao kernel são um risco documentado desse padrão. Rodar o STT como **processo filho separado** resolve isso de forma determinística: matar o processo devolve 100% da sua memória ao kernel imediatamente, sem depender do comportamento interno de nenhuma biblioteca C. É exatamente o padrão pedido no prompt de design ("processo filho isolado carregado só quando necessário e descarregado após idle") e o único que torna o Requisito 14.6 verificável sem incerteza.

### 6.2 Comparação de motores de STT

| Opção | RSS estimado carregado | Base da estimativa | Adequação ao idioma |
|---|---|---|---|
| `sherpa-onnx` + Parakeet-TDT-0.6B int8 | **~1,1 GiB (medido nesta máquina, em outro projeto)** | Medição real citada em requirements.md ("Ambiente verificado") | Parakeet é majoritariamente treinado para inglês — inadequado para comandos em português, que é o idioma esperado do Usuário e do produto |
| whisper.cpp "small" multilíngue (via `whisper-rs`) | ~600–1000 MiB | Tamanho do modelo em disco publicado em `ggerganov/whisper.cpp`, `models/README.md` (modelo "small" ≈ 466 MiB em disco); RSS carregado tipicamente excede o tamanho em disco por fatores de alinhamento/buffers de inferência — ordem de grandeza, não medida nesta máquina (build bloqueado por falta de acesso de rede) | Multilíngue, inclui português |
| **whisper.cpp "base" multilíngue (via `whisper-rs`) — escolhida** | ~210–350 MiB | Idem, para o modelo "base" (≈ 142 MiB em disco, `models/README.md` do mesmo repositório) | Multilíngue, inclui português; adequado para comandos curtos (poucos segundos), não ditado longo |
| whisper.cpp "tiny" multilíngue | ~125–200 MiB | Idem, modelo "tiny" (≈ 75 MiB em disco, `models/README.md` do mesmo repositório) | Multilíngue, mas qualidade de transcrição sensivelmente inferior em português |
| Vosk modelo pt pequeno | ~300–500 MiB | Ordem de grandeza publicada pelo projeto Vosk/Kaldi (`alphacep/vosk-api`, página de modelos) | Suporta português, mas depende de `libvosk` pré-compilada (binário C++ Kaldi) sem ganho claro sobre whisper.cpp, e com precisão historicamente inferior em fala conversacional |

**Decisão final:** whisper.cpp, modelo multilíngue "base", via `whisper-rs`, rodando dentro de `ciclops-sttd`. Fica com grande margem sob o teto de 1536 MiB do Requisito 14.3 (referência de 1,1 GiB do Parakeet) mesmo somando o RSS do próprio Núcleo (seção 10.3 explica como a medição soma os dois processos). Se a precisão em português se mostrar insuficiente nos testes manuais da Prioridade 5 do MVP, o caminho de ajuste é troca de modelo (ex.: "small") via configuração, sem mudança de arquitetura — registrado como ajuste de implementação, não decisão de design pendente.

### 6.3 Protocolo entre Núcleo e `ciclops-sttd`

- O Núcleo inicia `ciclops-sttd` via `std::process::Command`, redirecionando `stdin`/`stdout` como pipes.
- Protocolo: mensagens enquadradas por tamanho (`u32` little-endian + payload) — áudio PCM 16 kHz mono para o filho, texto transcrito (ou erro) de volta. Enquadrar por tamanho, em vez de NDJSON, evita qualquer ambiguidade com dados binários de áudio no mesmo canal.
- Carregamento do modelo acontece uma vez, na inicialização do filho, antes de aceitar o primeiro frame de áudio — o Núcleo só considera "STT pronto" após o filho confirmar isso (mensagem de handshake), e é esse instante que importa para a UX, não o instante do `spawn`.
- Ociosidade: o Núcleo mede o tempo desde o último Comando_Voz. Ao atingir 120 s (P7), envia um pedido de encerramento gracioso pelo pipe; se o filho não sair em 2 segundos, o Núcleo envia `SIGKILL`. Isso garante o teto de 10 segundos do Requisito 14.6 mesmo se o filho travar.
- Se o filho morrer inesperadamente (pane do modelo, OOM) enquanto uma transcrição está em andamento, o Núcleo trata isso como falha recuperável: registra um Evento Informativo de "STT indisponível", responde ao Usuário em texto informando a falha (nunca inventa uma transcrição), e volta ao estado `WakeWordAtivo` sem o filho — a próxima detecção de Palavra_Chave tenta um novo `spawn`.

### 6.4 Ciclo de vida completo

```mermaid
stateDiagram-v2
    [*] --> SemVoz: voz desabilitada (Req 13.4)
    SemVoz --> WakeWordAtivo: voz habilitada
    WakeWordAtivo --> JanelaEscuta: Palavra_Chave detectada (<=300ms p95, P12)
    JanelaEscuta --> WakeWordAtivo: tempo esgotado sem fala (8s, Req 5.5) — STT nunca chega a ser acionado
    JanelaEscuta --> SttCarregando: áudio de Comando_Voz capturado
    SttCarregando --> SttAtivo: ciclops-sttd confirma modelo carregado
    SttAtivo --> SttAtivo: novo Comando_Voz dentro de 120s — reinicia o temporizador de ociosidade
    SttAtivo --> SttDescarregando: 120s sem novo Comando_Voz (P7)
    SttDescarregando --> WakeWordAtivo: processo filho terminado, RSS liberado em até 10s (Req 14.6)
    WakeWordAtivo --> SemVoz: voz desabilitada (Req 13.4) — libera recursos de áudio em até 5s
    SttAtivo --> SemVoz: voz desabilitada — encerra ciclops-sttd imediatamente
```

### 6.5 Resposta_Falada: TTS básico via `espeak-ng` (Requisito 6.3)

A Resposta_Falada é um nó obrigatório do pipeline de decisão (Requisito 6.3: todo Evento Crítico com voz habilitada deve gerar Resposta_Falada, sem ressalva de fase) desde a Prioridade 5 do MVP, mas o Fora de Escopo de requirements.md só exclui "voz expressiva ou TTS de alta qualidade" — um TTS básico, robótico e inteligível está dentro do que o Requisito 6.3 exige e o Fora de Escopo permite. Esta seção toma essa decisão com o mesmo rigor usado para wake word (seção 4) e STT (seção 6.2), resolvendo o Achado 4 da revisão.

**Fatos verificados nesta máquina:** `espeak-ng 1.52.0-1` e `speech-dispatcher 0.12.1-3` já estão instalados (`pacman -Q espeak-ng`, `pacman -Q speech-dispatcher`); `espeak-ng --voices=pt` lista as vozes `pt` (Portugal) e `pt-br` (Brasil) disponíveis sem instalar nada adicional. **Correção desta iteração (Achado 2 da revisão):** a invocação com `-f -` (texto via argumento `-f` apontando para `-`) foi testada diretamente nesta máquina e falha — `Failed to stat() file '-'`, código de saída 1 — porque `-f` espera um caminho de arquivo real, não a convenção `-` de stdin; a flag correta, confirmada funcional (`man espeak-ng`, testada), é `--stdin`. A medição de custo foi refeita com a invocação real decidida abaixo: `echo "teste de sintese de voz para o ciclops em portugues" | espeak-ng -v pt-br --stdin -w /tmp/test.wav`, amostrada via `/proc/<pid>/status` (`VmRSS`) a cada 50 ms durante a execução, em 3 repetições (2.940 kB, 2.996 kB, 2.952 kB de pico) — pico consistente de **~2,95 MiB de RSS** para o processo inteiro, terminando sozinho ao fim da síntese (processo de vida de poucos décimos de segundo para uma frase curta). Esse número substitui a medição anterior (~10 MiB, feita com o texto como argumento de linha de comando direto, uma invocação diferente da decidida); o custo real pela via `--stdin` é ainda menor do que o já reportado, então a conclusão de orçamento (seção 10) permanece válida com folga maior.

| Opção | Mecanismo | Por quê |
|---|---|---|
| **`espeak-ng`, processo filho one-shot (escolhida)** | Binário já instalado nesta máquina, síntese formante (não rede neural, por isso robótica — exatamente o "TTS básico" do requirements.md), com voz `pt-br` nativa | ~10 MiB de RSS só durante a fala (medido acima), zero custo fora disso; nasce e morre no mesmo padrão já adotado para `ciclops-sttd` — nenhuma dependência nova, nenhuma crate Rust a avaliar |
| `speech-dispatcher` (mesmo binário já usa `espeak-ng` por trás) | Daemon D-Bus/socket que fica residente para atender pedidos de fala de várias aplicações | Rejeitado: é feito para ficar residente (igual ao motivo de não usar Vosk completo só para wake word, seção 4) — pressiona o orçamento de repouso (Requisito 14.1/14.2) por um recurso que só é usado em rajadas raras (Eventos Críticos) |
| Crate Rust de TTS (`tts` crate, abstrai `speech-dispatcher`/`espeak`) | Biblioteca Rust que chama os mesmos backends acima por FFI | Rejeitado: adiciona uma dependência FFI nova só para reimplementar o que um `std::process::Command` direto já faz com o binário que já está instalado — sem ganho mensurável de custo ou de simplicidade |

**Decisão final:** o Núcleo, ao decidir emitir Resposta_Falada (seção 5.2, nó `MARCAV`), executa `tokio::process::Command::new("espeak-ng").arg("-v").arg("pt-br").arg("--stdin")` com o texto escrito no `stdin` do processo filho, nunca como argumento de linha de comando bruto — evita qualquer problema de escaping de texto gerado a partir de dados de Evento, e usa a flag correta confirmada acima (`--stdin`, não `-f -`). O processo herda o áudio padrão da sessão (mesma pilha PipeWire/Pulse já confirmada ativa em requirements.md) e termina por conta própria ao fim da fala; o Núcleo não espera o processo terminar de forma bloqueante, só registra se o `spawn` falhou ou se o código de saída foi diferente de zero (ver seção 11, nova linha de tratamento de erro para esta operação).

**Serialização de Respostas_Falada concorrentes (corrigido nesta iteração — Achado 7 da revisão):** dois Eventos Críticos quase simultâneos (ex.: dois Serviços_Monitorados caindo com poucos segundos de diferença) poderiam, sem nenhuma coordenação, disparar dois `spawn` de `espeak-ng` sobrepostos, falando por cima um do outro no mesmo dispositivo de áudio — o que piora a inteligibilidade exatamente da funcionalidade que existe para ser inteligível num momento crítico. O Núcleo resolve isso com uma fila simples: o nó `MARCAV` nunca chama `spawn` diretamente, nem o handler de `falar_resposta` (seção 8.4, Requisito 7.5) — ambos só enviam a Resposta_Falada a um `tokio::sync::mpsc::channel` consumido por uma única tarefa (`tokio::spawn` de vida longa, criada no bootstrap); essa tarefa processa um item por vez, chamando `espeak-ng` e só avançando para o próximo item da fila depois que o processo anterior terminar (via `.wait()` assíncrono do `tokio::process::Child`). A fila não tem limite de tamanho artificial além do crescimento natural do canal — na prática, o volume de Eventos Críticos é baixo o bastante (Severidade mais rara da Política_Atenção) para nunca acumular uma fila longa.

**Por que isso não entra na tabela do orçamento de repouso (seção 10):** a Premissa P16 define "repouso" como "sem Evento novo"; uma Resposta_Falada só ocorre associada a um Evento Crítico, que por definição não é um instante de repouso. O custo de ~10 MiB/poucas centenas de ms de CPU é transitório e correlacionado com um Evento real, não um custo de fundo — por isso não compete com os tetos do Requisito 14.1/14.2/14.4, que medem especificamente a ausência de atividade.

## 7. Contrato do Coletor plugável

```rust
/// Identifica o alvo de uma verificação: o que checar e com que parâmetros.
pub enum AlvoColeta {
    Processo { nome_ou_pid: String },
    ServicoSystemd { unidade: String, escopo: EscopoSystemd }, // Sistema ou Usuario
    RequisicaoHttp { url: String, metodo: String, codigo_esperado: Option<u16> },
    PortaRede { host: String, porta: u16 },
    ArquivoLog { caminho: PathBuf, padrao: Option<Regex> },
}

pub enum EstadoColetado {
    Operacional { detalhe: Option<String> },
    ComProblema { motivo: String },
    Indisponivel { motivo: String },
}

pub enum ErroColeta {
    TempoEsgotado,
    ColetorIndisponivel(String),
    ErroVerificacao(String),
    AlvoIncompativel,
}

pub struct Permissao {
    pub descricao: &'static str, // ex.: "ler estado de processo", "acessar rede"
}

#[async_trait::async_trait]
pub trait Coletor: Send + Sync {
    /// Identificador estável do tipo (ex.: "processo", "systemd", "http", "porta_rede", "arquivo_log").
    fn tipo(&self) -> &'static str;

    /// Executa uma verificação pontual.
    async fn verificar(&self, alvo: &AlvoColeta) -> Result<EstadoColetado, ErroColeta>;

    /// Permissões exigidas por este Coletor (tela de Permissões, Requisito 13.1).
    fn permissoes(&self) -> &[Permissao];
}
```

`async_trait` é usado porque `dyn Coletor` precisa ser objeto-seguro (uma `Vec<Box<dyn Coletor>>` no registro de coletores do Motor_Eventos) e o suporte nativo a `async fn` em traits do Rust atual não resolve object-safety sem essa macro ou um boxing manual equivalente — é o idioma padrão do ecossistema para este caso. Um `RegistroColetores` mapeia a string `tipo_verificacao` de cada Serviço_Monitorado cadastrado (Requisito 10.1) para a implementação correta. Adicionar um novo tipo de Coletor (ex.: contêiner Docker, fora de escopo nesta versão por Q4) significa só implementar essa trait e registrar o `tipo()` — não toca no Motor_Eventos nem na Política_Atenção.

**Desabilitar um Coletor/Integração inteiro (corrigido nesta rodada — Achado 2, Requisito 13.2):** antes de despachar qualquer verificação de um `tipo_verificacao`, o `RegistroColetores` consulta `SELECT habilitado FROM integracoes_habilitadas WHERE tipo_verificacao = ?` (seção 9.2); se `habilitado = 0`, a verificação daquele tipo inteiro é pulada (nenhum `tokio::spawn` nasce para ela) até o Usuário reabilitar pela tela de Permissões (Requisito 13.1), o que atende o teto de 10 segundos do Requisito 13.2 porque o próximo ciclo de `tokio::time::interval` já não despacha a verificação. Isso é distinto do campo `servicos_monitorados.ativo` (Requisito 10.2): `ativo` desliga um Serviço_Monitorado individual, enquanto `integracoes_habilitadas` desliga o `tipo_verificacao` (o Coletor/Integração) para todos os Serviços_Monitorados cadastrados daquele tipo de uma vez.

**Timeout (Requisito 1.3, `ErroColeta::TempoEsgotado`):** nenhuma implementação de `Coletor` se autoimpõe timeout. O `RegistroColetores` envolve toda chamada a `Coletor::verificar` com `tokio::time::timeout(Duration::from_secs(servico.timeout_segundos), coletor.verificar(&alvo))`; se o `Future` não resolver dentro do prazo, o `RegistroColetores` mesmo converte isso em `Err(ErroColeta::TempoEsgotado)` sem esperar a implementação cooperar. `timeout_segundos` é a nova coluna de `servicos_monitorados` (seção 9.2), configurável por Serviço_Monitorado, com padrão de 10 segundos — escolhido por ser folgado o bastante para uma requisição HTTP lenta ou uma chamada D-Bus a um systemd ocupado, sem deixar uma verificação travada consumir um `tokio::spawn` por tempo indefinido. Isso garante timeout uniforme para as cinco variantes de `AlvoColeta` sem duplicar lógica em cada `impl Coletor`.

**O que o `RegistroColetores` faz com o resultado (corrigido nesta rodada — Achado 1, ver seção 5.1):** depois do `timeout` acima resolver em `Ok(EstadoColetado)` ou `Err(ErroColeta)`, o `RegistroColetores` **não** chama `processar_evento`, não toca `AlertasAbertos`/o SQLite, e não decide o `tipo_evento` — ele só empacota o que sabe localmente (`servico_id`, `tipo_verificacao`, o `resultado`, `coletado_em`) num `ResultadoColeta` (seção 5.1) e o envia ao `tokio::sync::mpsc::channel` consumido pela única tarefa de vida longa do Motor_Eventos. A classificação em `tipo_evento` (seção 5.1, com a assinatura de `classificar` refinada na 6ª rodada — Finding 1 do `design-gate.json`) só acontece depois, dentro do Motor_Eventos, que é quem tem o `EstadoServicos` (seção 5.1) necessário para fazê-la corretamente. Isso vale igualmente para o caminho de sucesso (`EstadoColetado`) e o de falha (`ErroColeta`): ambos chegam ao Motor_Eventos pelo mesmo canal, nunca por uma chamada direta de uma tarefa de Coletor.

**Alvo incompatível:** `verificar` recebe `&AlvoColeta` com as cinco variantes possíveis, mas cada implementação só sabe tratar a sua. O enum `ErroColeta` ganha a variante `AlvoIncompativel`, retornada (não um `panic!`) se o `RegistroColetores` chamar um Coletor com a variante errada — cenário só possível por bug de registro (o cadastro do Requisito 10.1 já amarra `tipo_verificacao` ao `AlvoColeta` certo), mas que fica coberto em vez de ser um caminho silenciosamente indefinido.

**Tipo de Evento e Severidade de um `ErroColeta` (corrigido nesta iteração — Achado 4 da revisão; classificação movida para o Motor_Eventos na 5ª rodada, seção 5.1):** pela função `classificar` (seção 5.1), o Motor_Eventos trata qualquer uma das quatro variantes de `ErroColeta` (`TempoEsgotado`, `ColetorIndisponivel`, `ErroVerificacao`, `AlvoIncompativel`) como `tipo_evento = 'falha_coleta'` — um tipo **distinto** de `'queda_servico'` (usado quando o próprio Coletor responde com sucesso, mas reporta `EstadoColetado::ComProblema`/`Indisponivel`). A distinção importa porque debounce e a regra Resolvido (seção 5) operam por `(ServicoId, TipoEvento)`: uma falha ao verificar não é logicamente a mesma coisa que o serviço confirmadamente fora do ar, e misturar os dois tipos faria uma sequência de "timeout, depois indisponível confirmado, depois timeout de novo" produzir contagens de debounce sem sentido para o Usuário. `config_tipo_evento` (seção 9.2) é semeada com uma linha `('falha_coleta', 'Relevante', 300, 'incrementa_unico', ...)` — Relevante porque uma falha de coleta repetida significa que o Ciclops não sabe o estado real do Serviço_Monitorado, o que por si só já é digno de notificação visual, mesmo sem confirmar um problema real (Requisito 1.3: nunca mostrar "operacional" nesse caso). **Recuperação de uma falha de coleta:** quando uma verificação volta a ter sucesso (`Ok(EstadoColetado::_)`) depois de uma sequência de `ErroColeta`, o Motor_Eventos registra um Evento `tipo_evento = 'recuperacao_coleta'` e aplica a mesma regra "Resolvido" da seção 5.3 (só gera Alerta de recuperação se a falha original tinha `manifestado = true`) — tratado como um par (`falha_coleta`/`recuperacao_coleta`) independente do par (`queda_servico`/`recuperacao_servico`), nunca cruzado entre si.

Isolamento do Risco R-3 (mudança de versão do Plasma): a emissão de notificação (`org.freedesktop.Notifications`) **não** é um `Coletor` — é um sumidouro (`NotificationSink`, logo abaixo) do lado da Política_Atenção. Ambos seguem o mesmo princípio de isolar uma dependência externa de ambiente detrás de uma trait própria, para que uma mudança de API do Plasma ou do systemd exija alterar só a implementação, nunca os chamadores.

**`NotificationSink` e os parâmetros reais da chamada `Notify` (corrigido nesta rodada — Achado 3, Requisitos 8.1/8.3):** o texto anterior citava `Notify`/`replaces_id`/`CloseNotification` em várias seções (5.2, 11, 15) sem nunca fixar os parâmetros reais da chamada D-Bus, o que deixava o Requisito 8.3 (notificação Crítica não pode desaparecer só por tempo) sem garantia verificável. A trait é:

```rust
pub trait NotificationSink: Send + Sync {
    /// Retorna o id da notificação (para replaces_id/CloseNotification futuros).
    fn notificar(&self, params: NotificacaoParams) -> Result<u32, ErroNotificacao>;
    fn fechar(&self, id: u32);
}

pub struct NotificacaoParams {
    pub app_name: &'static str,       // sempre "Ciclops"
    pub replaces_id: u32,             // 0 = nova notificação; notificacao_dbus_id anterior = atualiza (seção 5.2)
    pub app_icon: &'static str,       // mesma variante por Severidade do ícone do Modo_Bordo (seção 8.3): relevante/critico (Informativo nunca chega ao NotificationSink — gate ALERTAVEL, seção 5.2, já bloqueia a notificação antes)
    pub summary: String,              // "<Severidade>: <Serviço>", ex.: "Crítico: nginx"
    pub body: String,                 // "<motivo> — via <Coletor>", ex.: "processo não responde — via Coletor systemd"
    pub actions: Vec<&'static str>,   // [] nesta versão — nenhuma ação customizada no MVP
    pub urgency: u8,                  // 1 (normal) para Relevante, 2 (critical) para Crítico — hint "urgency" do protocolo
    pub expire_timeout_ms: i32,       // 0 se Severidade == Crítico (nunca expira por tempo, Req 8.3); -1 (padrão do servidor) para Relevante
}
```

A implementação real sobre `zbus` chama `Notify(app_name, replaces_id, app_icon, summary, body, actions, hints={"urgency": urgency}, expire_timeout=expire_timeout_ms)` com esses campos — o mapeamento do Requisito 8.1 (Severidade, origem/Serviço_Monitorado, Coletor) para `summary`/`body` é exatamente o descrito acima, e `expire_timeout_ms = 0` para todo Evento Crítico é o que torna o Requisito 8.3 garantido por construção, não por convenção do servidor de notificações. A implementação de teste (`NotificationSink` falso, seção 15) grava os `NotificacaoParams` recebidos para o teste de integração poder inspecioná-los.

## 8. IPC entre o Núcleo e as superfícies

### 8.1 Transporte e protocolo

Socket Unix em `$XDG_RUNTIME_DIR/ciclops/core.sock`, aberto pelo Núcleo na inicialização (`tokio::net::UnixListener`). Mensagens são objetos JSON delimitados por `\n` (NDJSON) — seguro porque `serde_json` escapa qualquer `\n` literal dentro de strings, então um objeto nunca é dividido por um `\n` não controlado. Esse padrão é o mesmo usado por protocolos de IPC de daemons de desktop Linux conhecidos (ex.: o protocolo do `sway`/`i3`), o que facilita depuração manual com ferramentas como `socat` ou `nc -U` durante o desenvolvimento.

**Regra de caminho (uma só).** O caminho do socket é resolvido por uma única implementação, em `ciclops-ipc-proto` (`caminho_socket`), usada pelo Núcleo, pelo `ciclops-quickbar` e pelo `ciclops-console` — assim os três procuram o socket exatamente no mesmo lugar e nunca divergem. A regra é `$XDG_RUNTIME_DIR/ciclops/core.sock`. **Fallback documentado:** quando `XDG_RUNTIME_DIR` não está definida ou está vazia (por exemplo, num shell de desenvolvimento fora da sessão gráfica), o diretório de runtime é o diretório temporário (`$TMPDIR`, ou `/tmp`), e o socket fica em `<diretório temporário>/ciclops/core.sock`. A ausência da variável não é um erro: o IPC continua acessível, desde que Núcleo e superfícies compartilhem a mesma resolução.

Cada mensagem tem um campo discriminador `tipo`:

```json
{"tipo":"comando_texto","id":"<uuid>","texto":"qual é o estado do nginx?"}
{"tipo":"resposta","id":"<uuid>","texto":"nginx está operacional desde 14:03"}
{"tipo":"evento_novo","evento":{"id":123,"servico":"nginx","severidade":"Relevante", "..." :"..."}}
{"tipo":"estado_servico_mudou","servico_id":7,"estado":"com_problema"}
{"tipo":"modo_operacao_mudou","modo":"concentracao"}
{"tipo":"comando_voz_transcrito","id":"<uuid>","texto":"qual é o estado do nginx?"}
{"tipo":"falar_resposta","id":"<uuid>","texto":"nginx está operacional desde 14:03"}
{"tipo":"consultar_estado_estrutural","id":"<uuid>","filtro":{"servico_nome":"nginx"}}
{"tipo":"consultar_estado_estrutural","id":"<uuid>","filtro":{"todos":true}}
{"tipo":"estado_estrutural","id":"<uuid>","servicos":[{"servico_id":7,"nome":"nginx","estado":"operacional","motivo":null,"atualizado_em":"2025-01-10T14:03:00-03:00"}],"nao_encontrado":[]}
{"tipo":"consulta_contexto","id":"<uuid>","evento_id":123}
{"tipo":"contexto_evento","id":"<uuid>","evento":{"id":123,"servico":"nginx","..." :"..."},"relacionados":[{"id":119,"..." :"..."},{"id":131,"..." :"..."}]}
{"tipo":"treinar_palavra_chave","id":"<uuid>","amostras":["<base64 de PCM16 16kHz mono, 1-4s>", "..."]}
{"tipo":"palavra_chave_treinada","id":"<uuid>"}
{"tipo":"erro","id":"<uuid>","mensagem":"serviço não encontrado"}
```

**`comando_voz_transcrito`** (Núcleo → `ciclops-quickbar`): empurrado pelo Núcleo depois que `ciclops-sttd` termina de transcrever o Comando_Voz (Requisito 5.4). Como o wake word já faz o Núcleo dar `spawn` em `ciclops-quickbar` para mostrar o feedback visual "ouvindo" (seção 13.1), o quickbar já está conectado quando a transcrição termina — o Núcleo só empurra o texto pela mesma conexão, e o quickbar trata esse texto exatamente como se o Usuário o tivesse digitado (Requisito 9.3), entrando no mesmo fluxo de interpretação da seção 8.4.

**`consultar_estado_estrutural` / `estado_estrutural`:** par pedido/resposta usado pela seção 8.4 para obter fatos do Estado_Ambiente sem LLM nenhum do lado do Núcleo. O campo `filtro` aceita `{"servico_nome": "<texto>"}` (busca por nome, case-insensitive, pode casar mais de um serviço) ou `{"todos": true}` (resumo geral). A resposta `estado_estrutural` traz só fatos já observados (nunca inferidos) e, quando `filtro.servico_nome` não casa com nenhum Serviço_Monitorado cadastrado, `servicos` vem vazio e `nao_encontrado` lista os nomes pedidos que não foram achados — é esse campo que sustenta o Requisito 3.2 (nunca apresentar um estado inferido como observado).

**`consulta_contexto` / `contexto_evento`:** regra de seleção dos "Eventos relacionados" (Requisito 12.2): mesmo `servico_id` do Evento consultado, até 10 Eventos anteriores e 10 posteriores a `ocorrido_em` (ordenados por `ocorrido_em`), limitado a 20 Eventos no total. Se o Evento consultado não tiver `servico_id` (ex.: Evento de tempo esgotado de voz, sem Serviço_Monitorado associado), "relacionados" vem vazio — não há critério de relação sem um `servico_id` em comum.

**`treinar_palavra_chave` / `palavra_chave_treinada` (corrigido nesta rodada — Achado 4):** par pedido/resposta usado pelo fluxo de treino da Palavra_Chave (seção 4). O campo `amostras` traz de 3 a 5 gravações, cada uma o áudio PCM16 16 kHz mono inteiro de 1 a 4 segundos codificado em Base64 — nunca o framing binário por tamanho da seção 6.3, que é exclusivo do canal de processo filho Núcleo↔`ciclops-sttd` e não existe no socket do Console. O Núcleo responde `palavra_chave_treinada` em caso de sucesso, ou `erro` (catálogo acima) com o motivo se o áudio for insuficiente/ruim (seção 11), nunca salvando um modelo de baixa qualidade.

Cada cliente mantém a conexão aberta; o Núcleo intercala respostas a pedidos (`id` correlaciona pedido/resposta) com mensagens empurradas de forma assíncrona (`evento_novo`, `estado_servico_mudou`, `modo_operacao_mudou`) — necessário para o Console atualizar o histórico em tempo real (Requisito 10.5) e o Modo_Bordo refletir a pior Severidade ativa (Requisito 17.2) sem sondagem.

### 8.2 Como cada superfície usa o IPC

- **Modo_Bordo (ícone):** vive dentro do próprio processo do Núcleo (seção 8.3) — não usa IPC, lê o estado diretamente em memória.
- **`ciclops-quickbar`:** conecta ao socket ao nascer. Quando o Usuário confirma um texto (digitado ou recebido como `comando_voz_transcrito`), o quickbar executa o fluxo da seção 8.4 — chama o LLM (via `nlu-client`) para interpretar a pergunta, troca `consultar_estado_estrutural`/`estado_estrutural` com o Núcleo, chama o LLM de novo para formular a resposta — e exibe o resultado localmente. Fecha a conexão e sai ao enviar/cancelar. A mensagem `resposta` do protocolo (tabela da seção 8.1) é, neste caminho, produzida pelo cliente, não pelo Núcleo; ela continua existindo no protocolo para o caso de comandos de gestão sem LLM (ex.: "pausar modo concentração"), tratados diretamente pelo Núcleo sem rodada de LLM.
- **`ciclops-console`:** conecta ao socket ao abrir e mantém a conexão enquanto a janela está aberta, recebendo o fluxo de `evento_novo`/`estado_servico_mudou` para o histórico em tempo real e enviando `consulta_contexto` (Chat_Contextual), `consultar_estado_estrutural` (quando o campo de texto do Console é usado para uma consulta do Requisito 3, mesmo fluxo do quickbar), e os comandos de gestão (cadastrar/remover Serviço_Monitorado, criar/editar nota, mudar Modo_Operação, configurar permissões). Fecha a conexão ao sair.

### 8.3 Modo_Bordo: ícone via `ksni`, sem processo nem IPC próprios

O Modo_Bordo roda **dentro do Núcleo**, não como processo separado: `ksni` registra um StatusNotifierItem diretamente no `org.kde.StatusNotifierWatcher` já confirmado ativo nesta sessão (fornecido por `kded6`). Isso é possível porque o custo de manter um item de tray é essencialmente uma conexão D-Bus e algumas propriedades (ícone, título, menu) — não envolve nenhuma superfície gráfica própria renderizada pelo Ciclops (o painel do Plasma desenha o ícone a partir do nome/pixmap fornecido). Fica trivialmente dentro do teto de 150 MiB do Requisito 14.2.

A interação do Requisito 17.3 ("resumo rápido e atalho para abrir o Console, sem abrir o Console completo") é implementada com a propriedade `ItemIsMenu = true` do protocolo SNI: o clique no ícone abre diretamente o menu DBusMenu (sem emitir `Activate`), cujo primeiro item é um texto não clicável com o resumo do Estado_Ambiente (pior Severidade, contagem de Serviços_Monitorados com problema) e os itens seguintes são ações: "Abrir Console", "Modo: Normal/Concentração/Silencioso". O ícone em si (Requisito 17.2) é escolhido entre 4 variantes pré-desenhadas (neutro, informativo, relevante, crítico) de acordo com a pior Severidade entre os Eventos ativos não resolvidos — nunca um avatar ou rosto, conforme o Requisito 17.1.

**Consulta da "pior Severidade ativa" (corrigido nesta iteração — Achado 6 da revisão):** a cor do ícone vem de `SELECT MAX(severidade) FROM alertas JOIN eventos ON alertas.evento_origem_id = eventos.id WHERE alertas.resolvido_em IS NULL` (com `Critico > Relevante > Informativo` mapeado para uma ordenação numérica na consulta real, já que `MAX` sobre texto não ordena por gravidade). Essa consulta considera **todo** Alerta não resolvido, **independentemente de `manifestado`** — um Alerta com `manifestado = false` (Evento suprimido pelo Modo_Operação, seção 5.2) ainda representa um problema real e não resolvido no Estado_Ambiente, e o Requisito 17.2 fala da "pior Severidade entre os Eventos ativos não resolvidos", não "entre os Eventos que geraram notificação". Deixar de contar um Alerta suprimido subestimaria a cor do ícone justamente no caso em que o Usuário mais precisa de um sinal visual passivo (já que a notificação ativa foi deliberadamente suprimida pelo próprio Modo_Operação que ele escolheu).

Atalho de teclado (Requisito 9.1/9.4): em vez de implementar o protocolo de registro de ação do `org.kde.kglobalaccel` (confirmado ativo via `busctl --user list | grep -i kglobalaccel`, fornecido pelo processo `kwin_wayland` nesta sessão Wayland) diretamente sobre `zbus` — o que exigiria reproduzir um protocolo de componente/ação do KDE não documentado publicamente em detalhe suficiente para especificar aqui com segurança —, o Núcleo expõe um serviço D-Bus próprio e simples, `org.ciclops.Core`, com um método `AbrirEntradaComando()`. O Usuário associa esse atalho pela tela padrão do KDE Plasma ("Atalhos de teclado" → "Comando personalizado"), que já sabe disparar uma chamada D-Bus a partir de uma combinação de tecla — um recurso padrão do Plasma, não algo que o Ciclops precisa implementar. Essa escolha reduz risco de implementação (reaproveita um mecanismo já estável da plataforma, em vez de reimplementar um protocolo de terceiro) ao custo de exigir uma configuração manual única do Usuário na primeira vez — aceitável para uma ferramenta pessoal de um único usuário. Ao receber a chamada, o Núcleo faz `spawn` do `ciclops-quickbar`.

### 8.4 Onde a interpretação por LLM acontece (Requisitos 3.4, 5.4, 12)

O Requisito 3.4 exige que "um LLM" interprete a pergunta em linguagem natural e formule a resposta a partir do Estado_Ambiente; o Requisito 16 exige que o caminho Coletores→Estado_Ambiente→Motor_Eventos→Política_Atenção nunca dependa de rede nem de LLM. Essas duas exigências só convivem se a chamada de LLM e a decisão de Alerta acontecem em processos diferentes — é por isso que `ciclops-core` nunca importa `nlu-client` nem nenhum SDK de provedor de LLM (seção 1, seção 3.2) — o `reqwest` que `ciclops-core` importa para o Coletor HTTP não é esse caminho, já que só fala com endereços cadastrados pelo Usuário como Serviço_Monitorado, nunca com um provedor de LLM. O processo que fala com o provedor de LLM é sempre o mesmo processo que já recebeu o texto do Usuário: `ciclops-quickbar` para o atalho/wake word, `ciclops-console` para o campo de texto do Console.

**Fluxo com LLM disponível:**
1. O Usuário digita um texto (ou o Núcleo empurra `comando_voz_transcrito`, seção 8.1) no cliente (`quickbar`/`console`).
2. O cliente chama o provedor de LLM configurado (via `nlu-client`) pedindo para classificar a pergunta num de um pequeno catálogo fechado de intenções que o Ciclops sabe responder: *estado de um Serviço_Monitorado nomeado*, *resumo geral do Estado_Ambiente*, *lista do que está com problema agora*. Perguntas fora desse catálogo (ex.: "por que o nginx caiu ontem?") são redirecionadas pelo próprio cliente para o Chat_Contextual (Requisito 12), que já é feito para perguntas abertas — o catálogo do Requisito 3 é deliberadamente pequeno, porque Req 3.1 só promete responder "qual é o estado do ambiente", não explicar causas.
3. O cliente envia `consultar_estado_estrutural` ao Núcleo com o filtro derivado da intenção reconhecida.
4. O Núcleo responde `estado_estrutural` com os fatos já observados — sem formatação em prosa, sem LLM, sem inferência (é a mesma leitura do Estado_Ambiente que alimenta o Console, Requisito 4).
5. O cliente chama o LLM de novo (segunda chamada HTTP, mesma `nlu-client`) para transformar os fatos recebidos em uma frase em português, incluindo a hora da última verificação de cada Serviço_Monitorado citado (Requisito 3.3) — o prompt dessa chamada inclui uma instrução explícita para nunca afirmar um estado que não esteja nos fatos recebidos.
6. O cliente exibe a resposta (Console_Pessoal ou Modo_Bordo via quickbar, Requisito 5.4/9.3) e envia ao Núcleo `{"tipo":"falar_resposta","id":"<uuid>","texto":"<texto exibido>"}` pela mesma conexão. A resposta **em texto já foi entregue neste ponto**, independentemente do Modo_Operação (Requisito 7.5/P5); o passo 7 só decide se ela também é falada.
7. O Núcleo recebe `falar_resposta`, aplica a supressão do Modo_Operação vigente tratando a resposta direta como Severidade **Relevante** para fins de TTS (decisão registrada abaixo) e, se o modo permitir, envia o texto para a **mesma fila `espeak-ng`** da seção 6.5. Nenhum `Evento`, `Alerta` ou notificação visual é criado por `falar_resposta` — a resposta em texto continua sendo a entrega primária, e o TTS é apenas a camada opcional.

**Entrega falada de resposta a pergunta explícita (Requisito 7.5) — decisão posterior:** a lacuna registrada na iteração anterior é fechada tratando toda resposta direta (texto, atalho ou voz) como **Relevante** **somente para fins de TTS**. Isso dá ao Requisito 7.5 o critério de Severidade que faltava sem inventar um `Evento` nem gravar `severidade` no Registro_Eventos: no Modo Normal a resposta é falada (se a voz estiver habilitada, Requisito 13.4); nos Modos Concentração e Silencioso a fala é suprimida (critérios 7.2/7.3), mas o texto continua entregue. A fala usa a fila serializada da seção 6.5, com o mesmo `spawn` de `espeak-ng -v pt-br --stdin`, e a checagem de modo é feita no Núcleo no instante do pedido, nunca no cliente — o cliente só pede, não decide. Se a voz estiver desabilitada, `falar_resposta` é descartado com log `tracing::debug!` e a resposta em texto permanece intacta (Requisito 15.5).

**Fallback sem LLM (provedor indisponível, sem rede, ou erro HTTP):** o cliente tenta primeiro um reconhecimento de intenção por padrão fixo (ex.: regex `estado (d[eo] )?(?P<nome>.+)` — sintaxe de grupo nomeado `(?P<nome>...)` da crate `regex` padrão do Rust, não `(?<nome>...)`, que essa crate não aceita —, `resumo|estado geral`, `o que (está|tá) com problema`) sobre o texto recebido, sem chamar o LLM. Se um padrão casar, segue os passos 3–4 normalmente e formula a resposta por um template fixo em português (ex.: `"{nome} está {estado} desde {atualizado_em}"`), sem chamada de LLM nenhuma. Se nenhum padrão casar e o LLM estiver indisponível, o cliente responde **exatamente** `não entendi a pergunta e o LLM está indisponível; tente 'estado de <serviço>' ou 'resumo'` — as aspas simples internas fazem parte da mensagem; **as aspas duplas que a redação deste documento usava em torno da frase são citação de prosa e NÃO fazem parte do texto exibido** (reconciliado na 11ª iteração a partir do achado do revisor da Task 4.5, que leu a citação literalmente). Nunca inventa um estado (mantém o Requisito 3.2 mesmo sem LLM). Esse fallback é o que garante que o Requisito 3/5 continuam funcionando mesmo offline, apesar do caminho principal (com LLM) poder depender de um provedor remoto — ver decisão de provedor abaixo.

**Decisão de provedor para este uso (distinta da escolha de Q3 só documentar o Chat_Contextual na seção 13.2 original):** o mesmo provedor configurado para o Chat_Contextual (Requisito 12) é reaproveitado aqui — remoto por padrão, local se o Usuário apontar para um endpoint compatível com a API da OpenAI rodando na própria máquina. Isso significa que, com a configuração padrão, o caminho "com LLM" do Requisito 3/5 depende de rede; o fallback determinístico do parágrafo anterior é o que impede essa dependência de quebrar o requisito, e é obrigatório implementá-lo (não é um extra) justamente por essa razão. Um Usuário que prioriza funcionamento 100% offline pode apontar o provedor para um LLM local — decisão dele, já suportada pela mesma configuração do Q3.

Essa arquitetura responde ao Achado 2 da revisão: o Núcleo nunca ganha dependência de LLM/HTTP (continua estruturalmente impossível ela influenciar a Política_Atenção), e o Requisito 3 (Prioridade 3 do MVP) não fica bloqueado pela existência do Console (Prioridade 4) porque `ciclops-quickbar` — que já existe desde a Prioridade 1/2 como parte do Modo_Bordo (Requisito 9) — implementa o mesmo fluxo de forma independente.

## 9. Persistência

### 9.1 Escolha e custo

`rusqlite` com a feature `bundled` (compila o próprio amálgama C do SQLite, evitando depender da versão exata instalada no sistema — `3.53.4-1` nesta máquina, confirmado via `pacman -Q sqlite` — e garantindo reprodutibilidade de build independente dessa versão do sistema), em modo `WAL` (melhor latência de escrita e tolerância a leituras concorrentes do Console enquanto o Núcleo escreve). SQLite embarcado é a opção mais leve possível para este volume: até 50 Serviços_Monitorados (P13) verificados a cada 10 segundos geram, no pior caso, 5 escritas por segundo — muito abaixo do que até o modo síncrono mais conservador do SQLite sustenta. Custo de RSS de uma conexão SQLite aberta com cache de página padrão: tipicamente 1–3 MiB — folga grande dentro do teto de 25 MiB do Requisito 14.1. Esta escolha segue o mesmo padrão já adotado no projeto-irmão deste repositório (`whatsapp-support-funnel`: SQLite em modo WAL para volume baixo e um único servidor), mantendo consistência de convenção.

O Registro_Eventos (tabela `eventos`) é **append-only**: nenhuma linha de Evento é alterada depois de inserida. Já a tabela `alertas` é mutável por natureza — o Requisito 2.4/6.4 pede explicitamente "atualizando a contagem exibida" durante o debounce, e o Requisito 6.5 pede marcar a resolução —, mas isso não contradiz o "append-only" do histórico: o que é imutável é o fato observado (o Evento), não o resumo derivado dele (o Alerta).

### 9.2 Esquema

**Configuração por tipo de Evento vs. override por Serviço_Monitorado (corrigido nesta iteração — Achado 1 da revisão):** o Requisito 6.6 pede configurar, **por tipo de Evento**, a Severidade atribuída, a janela de debounce e a "regra de contagem" — um nível global, independente de qualquer Serviço_Monitorado específico (ex.: todo `tipo_evento = 'queda_servico'` tem debounce de 300s por padrão). O Requisito 10.3 pede, separadamente, um override **por Serviço_Monitorado** da janela de debounce (ex.: um serviço particularmente instável pode precisar de uma janela maior que o padrão global do seu tipo de Evento). A tabela `config_tipo_evento` abaixo resolve o primeiro nível; a coluna `servicos_monitorados.debounce_segundos`, agora `NULL`-ável, resolve o segundo. **Precedência:** se `servicos_monitorados.debounce_segundos` não for `NULL`, ele vence (override explícito do Usuário para aquele Serviço); caso contrário, usa-se `config_tipo_evento.debounce_segundos` do `tipo_evento` do Evento sendo classificado. Severidade segue a mesma fonte única, `config_tipo_evento.severidade_padrao` — não há override de Severidade por Serviço_Monitorado no Requisito 10.3 (que só cita debounce), então não há coluna equivalente em `servicos_monitorados`.

**Restrição por Coletor/Integração e por tipo de Evento (corrigido nesta rodada — Achado 2, Requisitos 13.2/13.3):** o Requisito 13.2 pede desabilitar um Coletor/Integração inteiro (não um Serviço_Monitorado individual — conceito já resolvido por `servicos_monitorados.ativo`, Requisito 10.2) e o Requisito 13.3 pede restringir, por tipo de Evento, se ele dispara Resposta_Falada, notificação visual ou só registro, **dentro dos limites já definidos pela Severidade** (Requisito 6) — ou seja, só pode restringir o que a Severidade já permitiria, nunca estender (ex.: não é possível fazer um Evento Informativo notificar visualmente). A tabela `integracoes_habilitadas` abaixo resolve o Requisito 13.2; as colunas `permite_notificacao_visual`/`permite_resposta_falada` em `config_tipo_evento` resolvem o Requisito 13.3 — ambas ausentes do esquema até esta rodada, o que deixava os dois requisitos sem lugar para serem persistidos.

**"Regra de contagem" (Requisito 6.6), definida explicitamente:** o briefing não descreve nenhuma variante concreta de contagem além da já especificada nos Requisitos 2.4/6.4 ("agrupar ocorrências, atualizando a contagem exibida, sem emitir um novo Alerta por ocorrência"). Nesta versão, `regra_contagem` tem um único valor válido, `'incrementa_unico'` — incrementar o contador do Alerta já aberto, sem variante configurável. A coluna existe desde já (em vez de ser omitida) para que o Requisito 6.6 tenha onde ser armazenado e para a tela de configuração (Requisito 6.6) ter um campo a exibir, mesmo com uma única opção selecionável no MVP; uma `CHECK` garante que nenhum outro valor seja gravado por engano. Se uma segunda regra de contagem for necessária no futuro (ex.: "contar só ocorrências com motivo distinto"), a mudança é um novo valor aceito pela `CHECK` e uma nova ramificação no nó `AGRUPA` da seção 5.2, não uma mudança de esquema.

```sql
-- Configuração global por tipo de Evento (Requisito 6.6) — nível padrão, antes de qualquer override
CREATE TABLE config_tipo_evento (
    tipo_evento TEXT PRIMARY KEY,         -- ex.: 'queda_servico' | 'recuperacao_servico' | 'falha_coleta' | 'recuperacao_coleta' | 'voz_tempo_esgotado'
    severidade_padrao TEXT NOT NULL CHECK (severidade_padrao IN ('Informativo', 'Relevante', 'Critico')),
    debounce_segundos INTEGER NOT NULL DEFAULT 300 CHECK (debounce_segundos >= 0),
    regra_contagem TEXT NOT NULL DEFAULT 'incrementa_unico' CHECK (regra_contagem IN ('incrementa_unico')),
    -- Requisito 13.3 (corrigido nesta rodada — Achado 2): só podem RESTRINGIR o que a Severidade já
    -- permite (Requisito 6), nunca estender — ex.: permite_resposta_falada = 0 num tipo_evento cuja
    -- severidade_padrao é 'Critico' impede a fala mesmo assim, mas permite_resposta_falada = 1 num
    -- tipo_evento 'Informativo' NÃO cria fala, porque o gate ALERTAVEL (seção 5.2) já a bloqueia antes.
    -- Consultadas no nó MARCAV (seção 5.2) com um AND lógico sobre a decisão já tomada pela Severidade.
    permite_notificacao_visual INTEGER NOT NULL DEFAULT 1 CHECK (permite_notificacao_visual IN (0, 1)),
    permite_resposta_falada INTEGER NOT NULL DEFAULT 1 CHECK (permite_resposta_falada IN (0, 1)),
    atualizado_em TEXT NOT NULL
);
-- Semeada na migração inicial com uma linha por tipo_evento conhecido (seção 7/11), para toda
-- classificação de Evento (nó CLS, seção 5.2) sempre encontrar uma linha, sem fallback implícito em código.

-- Requisito 13.2 (corrigido nesta rodada — Achado 2): desabilita um Coletor/Integração inteiro
-- (todos os Serviços_Monitorados daquele tipo_verificacao), distinto de servicos_monitorados.ativo
-- (Requisito 10.2, que desabilita um Serviço_Monitorado individual). Consultada pelo RegistroColetores
-- (seção 7) antes de despachar qualquer verificação daquele tipo.
CREATE TABLE integracoes_habilitadas (
    tipo_verificacao TEXT PRIMARY KEY,   -- 'processo' | 'systemd' | 'http' | 'porta_rede' | 'arquivo_log'
    habilitado INTEGER NOT NULL DEFAULT 1 CHECK (habilitado IN (0, 1))
);
-- Semeada na migração inicial com uma linha por tipo_verificacao conhecido, habilitado = 1 por padrão.

-- O que o Usuário decidiu monitorar (Requisito 10)
CREATE TABLE servicos_monitorados (
    id INTEGER PRIMARY KEY,
    nome TEXT NOT NULL,
    tipo_verificacao TEXT NOT NULL,     -- 'processo' | 'systemd' | 'http' | 'porta_rede' | 'arquivo_log'
    alvo_json TEXT NOT NULL,            -- serialização de AlvoColeta
    intervalo_segundos INTEGER NOT NULL CHECK (intervalo_segundos >= 1),
    timeout_segundos INTEGER NOT NULL DEFAULT 10 CHECK (timeout_segundos >= 1),
    debounce_segundos INTEGER CHECK (debounce_segundos IS NULL OR debounce_segundos >= 0),  -- NULL = usa config_tipo_evento.debounce_segundos do tipo de Evento (Req 10.3 x Req 6.6, ver acima); não-NULL = override explícito deste Serviço
    ativo INTEGER NOT NULL DEFAULT 1,
    criado_em TEXT NOT NULL
);

-- Estado_Ambiente: a última leitura conhecida, mutável (cache, não histórico)
CREATE TABLE estado_servico (
    servico_id INTEGER PRIMARY KEY REFERENCES servicos_monitorados(id),
    estado TEXT NOT NULL,                -- 'verificando' | 'operacional' | 'com_problema' | 'indisponivel' | 'falha_verificar'
    motivo TEXT,
    atualizado_em TEXT NOT NULL
);

-- Registro_Eventos: append-only, nunca alterado após inserido
CREATE TABLE eventos (
    id INTEGER PRIMARY KEY,
    servico_id INTEGER REFERENCES servicos_monitorados(id),  -- NULL para eventos sem serviço (ex.: tempo esgotado de voz)
    coletor_tipo TEXT,
    tipo_evento TEXT NOT NULL,
    severidade TEXT NOT NULL,            -- 'Informativo' | 'Relevante' | 'Critico'
    dados_brutos_json TEXT NOT NULL,
    ocorrido_em TEXT NOT NULL,
    -- gerou_alerta = 1 sempre que existir uma linha correspondente em `alertas` para este Evento
    -- (gate ALERTAVEL = sim, seção 5.2), INDEPENDENTEMENTE de `manifestado` — ou seja, é 1 também
    -- para um Evento Relevante suprimido pelo Modo Concentração.
    -- SEMANTICA DE ESCRITA (reconciliada na 10ª iteração, Achado da revisão da Task 3.4): o INSERT
    -- do Evento grava `gerou_alerta = 0`; o valor passa a 1 na MESMA transação que cria a linha
    -- em `alertas` (tarefa 3.6). Isso NÃO reescreve o histórico do Evento — `eventos` continua
    -- append-only no sentido de que nenhuma linha de Evento é removida e nenhum dado observado
    -- (severidade, tipo, dados_brutos_json, ocorrido_em) é alterado; apenas esta flag derivada é
    -- corrigida para refletir o Alerta que passou a existir.
    -- O Console (Requisito 4.1) usa este campo para a coluna "gerou Alerta"; para distinguir alerta
    -- silenciado de alerta notificado, o Console faz JOIN com `alertas.manifestado` (ver seção "Onde
    -- o Usuário de fato vê a contagem", seção 5.2).
    gerou_alerta INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_eventos_busca ON eventos(servico_id, tipo_evento, severidade, ocorrido_em);
-- idx_eventos_busca não sustenta a consulta de reconstrução de EstadoServicos na inicialização (seção 5.1):
-- tipo_evento/severidade ficam sem restrição de igualdade entre servico_id e ocorrido_em, então não entrega
-- as linhas de um servico_id já ordenadas globalmente por ocorrido_em. O índice abaixo sustenta essa consulta
-- especificamente (corrigido na 8ª rodada — Achado 2).
CREATE INDEX idx_eventos_servico_recente ON eventos(servico_id, ocorrido_em DESC);

-- Alertas: um episódio por (servico_id, tipo_evento) — resumo mutável das ocorrências
-- agrupadas na janela de debounce (seção 5.2, Opção B). A vida do Alerta vai até
-- resolvido_em; a janela de debounce limita SÓ a contagem.
CREATE TABLE alertas (
    id INTEGER PRIMARY KEY,
    evento_origem_id INTEGER NOT NULL REFERENCES eventos(id),
    servico_id INTEGER REFERENCES servicos_monitorados(id),
    tipo_evento TEXT NOT NULL,
    contagem INTEGER NOT NULL DEFAULT 1,
    manifestado INTEGER NOT NULL,        -- 1 se este Alerta já interrompeu o Usuário alguma vez (na criação ou tardiamente, nó MARCAV da seção 5.2); 0 enquanto suprimido pelo Modo_Operação (Req 7.1-7.3). Monotônico: 0 -> 1, nunca volta. A linha sempre existe para toda Severidade Relevante/Crítica (Req 6.1-6.3), suprimida ou não — ver seção 5.2/5.3
    notificacao_dbus_id INTEGER,         -- id retornado por Notify, para replaces_id/CloseNotification
    aberto_em TEXT NOT NULL,
    fim_janela_debounce TEXT NOT NULL,   -- fim da janela de CONTAGEM de ocorrências (NÃO é o fim do Alerta: o episódio continua aberto até resolvido_em, e a contagem congela ao passar deste instante — seção 5.2)
    resolvido_em TEXT
);

-- Opção B (seção 5.2): no máximo UM Alerta aberto por (servico_id, tipo_evento).
-- Garantia no banco, além do mapa AlertasAbertos em memória: mesmo um bug no Motor_Eventos
-- não consegue abrir um segundo episódio para o mesmo par. servico_id NULL (eventos sem
-- serviço) não é afetado — o SQLite trata NULLs como distintos em índices únicos.
CREATE UNIQUE INDEX ux_alerta_aberto ON alertas(servico_id, tipo_evento) WHERE resolvido_em IS NULL;

-- Base de conhecimento pessoal (Requisito 11)
CREATE TABLE notas (
    id INTEGER PRIMARY KEY,
    texto TEXT NOT NULL CHECK (length(texto) <= 2000),
    evento_id INTEGER REFERENCES eventos(id),
    servico_id INTEGER REFERENCES servicos_monitorados(id),
    caminho_arquivo TEXT,
    criado_em TEXT NOT NULL,
    atualizado_em TEXT NOT NULL
);

-- Configuração editável em runtime (Requisito 6.6, 7, 13)
CREATE TABLE configuracoes (
    chave TEXT PRIMARY KEY,
    valor_json TEXT NOT NULL
);
```

### 9.3 Migrações

**Decisão final: `rusqlite_migration`.** Migrações em arquivos SQL numerados (`migrations/0001_inicial.sql`, ...), aplicadas na inicialização por essa crate, que já mantém a tabela de versão do schema internamente e expõe `to_latest()` para aplicar tudo o que falta num só ponto de chamada no `main.rs` do `ciclops-core`. A alternativa de uma tabela `schema_versao` e execução manual sequencial foi descartada: ela reimplementaria, à mão e sem testes próprios, exatamente o que `rusqlite_migration` já resolve com uma dependência adicional mínima (sem FFI, sem runtime próprio) sobre o `rusqlite` já escolhido — não há vantagem em reescrever esse mecanismo.

## 10. Orçamento de desempenho

Esta seção fixa os números-alvo e amarra cada decisão de stack ao teto que ela precisa respeitar. Os valores numéricos vêm diretamente das premissas P8–P12 do requirements.md; aqui eles passam de premissa para meta de design com a justificativa de como cada escolha de stack contribui para alcançá-la.

| Alvo | Valor | Requisito | Quem/o que garante |
|---|---|---|---|
| RSS do Núcleo em repouso, sem voz | ≤ 25 MiB | 14.1 | `tokio` com 2 threads de worker (não 8, o padrão ligado a `num_cpus`), uma conexão `rusqlite` com cache de página padrão (1–3 MiB), uma conexão `zbus` ociosa (poucos KB) |
| RSS do Núcleo em repouso, com wake word ativo | ≤ 150 MiB | 14.2 | Os 25 MiB acima + `rustpotter` (sem FFI, sem runtime de inferência — seção 4) + buffers de áudio do `cpal` (ring buffer de alguns segundos a 16 kHz mono ≈ centenas de KiB) |
| RSS total com STT carregado | ≤ 1536 MiB | 14.3 | whisper.cpp "base" multilíngue em `ciclops-sttd` (~210–350 MiB estimados) + RSS do Núcleo (linha acima) — ver nota de escopo de medição abaixo |
| CPU médio em repouso, com wake word ativo | ≤ 2% (janela de 10 min) | 14.4 | `rustpotter` processa MFCC + distância vetorial por frame, não inferência de rede neural; `cpal` entrega áudio por callback/canal assíncrono, sem busy-loop |
| CPU de polling de até 50 Serviços_Monitorados (P13) a 10s de intervalo | Soma-se ao mesmo teto de ≤ 2% (14.4) — não é um orçamento separado | 14.4, Risco R-4 | Ver análise abaixo; cada verificação é uma tarefa `tokio::spawn` cooperativa (sem thread própria por Coletor), com as mitigações da seção 7 |
| Latência de abertura da Janela_Escuta | ≤ 300 ms (p95) após o fim do áudio da Palavra_Chave | 14.5 | Detecção e abertura da janela ocorrem no mesmo processo e no mesmo fluxo de áudio já em captura — é só redirecionamento de buffer, sem IPC nem D-Bus no caminho crítico |
| Tempo até devolver RSS após ociosidade do STT | ≤ 10 s após 120 s ocioso | 14.6 | `SIGKILL` do processo filho `ciclops-sttd` após 2 s sem resposta ao pedido gracioso — devolução de memória garantida pelo kernel, não por comportamento de biblioteca C (seção 6.1) |
| RSS/CPU do Console com a janela fechada | ~0 (processo não existe) | 14.7 | `ciclops-console` (Tauri) é iniciado e finalizado pelo sistema de janelas normal — nenhuma opção de "minimizar para a bandeja" é habilitada; fechar a janela encerra o processo |
| RSS/CPU de `ciclops-quickbar` residente, **só se o Plano B da seção 13.1 for necessário** | ≤ 40 MiB de RSS, ≤ 0,5% de CPU médio em repouso oculto | Não é um critério numérico do Requisito 14 (que só cobre o Núcleo e o Console) — orçamento adicional deste design, para o Plano B não introduzir um segundo processo sempre ativo sem teto | `egui`/`eframe` ocioso e oculto (sem redesenhar a cada frame, só ao receber um evento de ativação) soma pouco mais que o heap base do `wgpu`/contexto gráfico já inicializado; teto fixado por analogia ao mesmo raciocínio da linha de wake word (sem runtime de inferência, sem rede), não por medição (crate não compilada nesta sessão) |

**Análise de custo de CPU do polling de Coletores (Risco R-4):** a Premissa P16 define "repouso" como "sem Evento novo e sem Comando_Voz" — não como "sem Coletores rodando". Na carga de referência P13 (50 Serviços_Monitorados a 10s de intervalo), isso significa, no pior caso, 5 verificações por segundo em média (mesma conta já usada na seção 9.1 para o volume de escrita no SQLite), mesmo durante a janela medida pelo Requisito 14.2/14.4. Esse custo não tem linha própria no orçamento porque ele soma ao mesmo teto de 2% do wake word (14.4 não distingue a origem do uso de CPU), mas precisa ser estimado explicitamente para não ser descoberto só na medição real:

- **Coletor de processo:** lê `/proc/<pid>/stat` ou `/proc/<pid>/comm` diretamente — nenhum processo externo (`ps`/`pgrep`) é iniciado por verificação; custo de CPU por verificação é da ordem de uma leitura de arquivo em `/proc` (syscall + parse de poucas linhas), sub-milissegundo.
- **Coletor de systemd:** uma chamada `zbus` a `org.freedesktop.systemd1` (`GetUnit`/`LoadUnit` para obter o caminho do objeto da unidade, seguida da leitura da propriedade `ActiveState` na interface `org.freedesktop.systemd1.Unit`) — trabalho de CPU do lado do cliente é serializar/desserializar uma mensagem D-Bus pequena; o grosso do tempo é espera de I/O (assíncrona, não CPU) pela resposta do `systemd`, não computação.
- **Coletor HTTP:** usa uma única instância de `reqwest::Client` compartilhada (connection pooling/keep-alive) por Serviço_Monitorado, para não pagar o custo de um handshake TCP/TLS novo a cada verificação — depois da primeira conexão, uma verificação HTTP é parsing de uma requisição/resposta pequena, não negociação de TLS repetida.
- **Agendamento:** as 50 tarefas de verificação são `tokio::time::interval` cooperativas despachadas nos mesmos 2 `worker_threads` do runtime (seção 3.1) — não há 50 threads de sistema operacional, então não há custo de troca de contexto do kernel proporcional ao número de Serviços_Monitorados.
- **Verificação de Integração habilitada:** uma leitura de `integracoes_habilitadas` por chave primária, antes de cada despacho (seção 7) — mesma ordem de grandeza de uma leitura `/proc`, dentro da margem já coberta pela estimativa bem abaixo de 1%.

Com essas mitigações, a estimativa é que o custo total de CPU do polling na carga de referência P13 fique **bem abaixo de 1% de um núcleo em média** (dominado por syscalls e I/O assíncrono, não por computação), deixando folga sob o teto combinado de 2% do Requisito 14.4 junto com o custo do wake word. Esta é uma estimativa de arquitetura, não uma medição — a seção 10.1 estende o harness automatizado para confirmar o número real sob essa carga.

**Nota de escopo de medição do Requisito 14.3:** o texto fala em "RSS total do processo" no singular, mas a arquitetura deste design usa dois processos (Núcleo + `ciclops-sttd`) exatamente enquanto o STT está carregado. Este design resolve essa ambiguidade definindo a medição como a **soma do RSS de `ciclops-core` e `ciclops-sttd` naquele instante** — é essa soma que a suíte de testes de desempenho (Requisito 14.8) deve comparar ao teto de 1536 MiB, e não o RSS de um processo isolado.

Como cada escolha de stack contribui para o orçamento, resumido:

- **Rust + `tokio` com poucas threads** evita o custo de pilhas de thread ociosas que um runtime dimensionado para 8 núcleos reservaria por padrão.
- **`zbus` em vez de `dbus-rs`** evita uma thread dedicada ao loop de eventos D-Bus e a dependência FFI de `libdbus-1`.
- **`rustpotter` em vez de qualquer solução baseada em rede neural (openWakeWord/Vosk)** evita carregar um runtime de inferência (ONNX Runtime ou Kaldi) só para detectar uma palavra, que por si só já pressionaria ou estouraria o teto de 150 MiB.
- **STT em processo filho isolado** separa o pico de memória da transcrição (ordem de centenas de MiB) do orçamento apertado de repouso do Núcleo, e garante que esse pico desaparece de forma determinística ao matar o processo.
- **SQLite embarcado** evita qualquer processo de banco de dados separado e seu próprio custo de RSS/CPU residente.
- **`ksni` dentro do próprio Núcleo** evita um processo de bandeja separado — o ícone do Modo_Bordo não soma RSS/CPU de processo algum além do já contabilizado no Núcleo.
- **Tauri (webview do sistema) para o Console, sem modo de bandeja** garante que o único custo do Console é existir enquanto a janela está aberta — zero quando fechada.

### 10.1 Como medir (Requisito 14.8)

A suíte de testes de desempenho roda inteiramente em Linux, sem rede e sem depender de hardware diferente da máquina de referência (P17), lendo diretamente de `/proc/<pid>/status` (campo `VmRSS`) para RSS e de `/proc/<pid>/stat` (campos `utime`+`stime`, convertidos por `sysconf(_SC_CLK_TCK)`) para CPU — não é necessária nenhuma crate de profiling, só leitura de `/proc`, o que também torna o teste portátil entre máquinas Linux sem reconfiguração. O harness inicia os binários reais (`ciclops-core`, e `ciclops-sttd` quando aplicável), aguarda a janela de medição de 10 minutos (P16) ou dispara os eventos sintéticos necessários (detecção de wake word, comando de voz, ociosidade), amostra os tetos nos intervalos definidos pelos próprios critérios (30 s para RSS, 5 s para CPU) e falha o teste se qualquer amostra estourar o teto.

Os testes dos critérios 14.2 e 14.4 (RSS/CPU em repouso com wake word ativo) rodam em **duas variantes**, não só uma: (a) sem nenhum Serviço_Monitorado cadastrado (isola o custo do wake word) e (b) com 50 Serviços_Monitorados sintéticos cadastrados e ativamente verificando a cada 10 segundos — um misto de processo local, um `systemd --user` de teste e um servidor HTTP local efêmero repetidos até somar 50 — durante a mesma janela de 10 minutos (P16, que não exclui polling, seção 10). A variante (b) é a que de fato cobre o Risco R-4 e confirma (ou refuta) a estimativa de "bem abaixo de 1%" acima; a variante (a) continua existindo para isolar regressões específicas do motor de wake word sem ruído do polling.

## 11. Tratamento de erros

| Operação | Falha possível | Recuperável? | O que o chamador recebe | Log |
|---|---|---|---|---|
| `Coletor::verificar` | Timeout, serviço/processo inexistente, erro de rede (HTTP) | Sim — é o resultado esperado de um serviço fora do ar | `EstadoColetado::Indisponivel`/`ComProblema` (vira Evento `tipo_evento = 'queda_servico'`) ou `ErroColeta` (vira Evento `tipo_evento = 'falha_coleta'`, seção 7), nunca um pânico; ambos são tratados como Evento normal (Requisito 1.3) | `tracing::warn!` com o tipo de Coletor e o alvo |
| Notificação D-Bus (`Notify`) | Serviço de notificação indisponível, chamada D-Bus falha | Sim — a notificação visual falha, mas o Evento já foi persistido antes da tentativa de notificar (ordem fixada na seção 5.2: logar primeiro, notificar depois) | Nenhum — é melhor esforço; o Evento continua visível no Registro_Eventos mesmo sem notificação visual | `tracing::error!`; se `GetCapabilities`/`org.freedesktop.Notifications` some do barramento, cai para o backend do portal XDG (`org.freedesktop.impl.portal.desktop.plasmanotify`, Requisito 8.2), que é a segunda via já confirmada ativa |
| Escrita no SQLite | Disco cheio, banco corrompido, lock | Disco cheio/lock: recuperável com retry limitado; banco corrompido: fatal para o processo | Em caso fatal, o Núcleo registra o erro e termina (systemd reinicia, `Restart=on-failure`); em caso recuperável, a escrita é reenfileirada | `tracing::error!` sempre; fatal também grava em `journalctl` antes de sair |
| `ciclops-sttd` morre inesperadamente | Pane do modelo, OOM do processo filho | Sim — ver seção 6.3 | Usuário recebe resposta em texto informando que a transcrição falhou, nunca uma transcrição inventada | `tracing::error!` no Núcleo, com o código de saída do filho |
| Treino de Palavra_Chave com áudio insuficiente/ruim | Gravações muito curtas, silenciosas ou inconsistentes entre si | Sim | Console informa o motivo e pede novas gravações, sem salvar um modelo de baixa qualidade | `tracing::warn!` |
| Conexão IPC cai (Console/quickbar) | Processo cliente encerrado abruptamente, socket fechado | Sim — não afeta o Núcleo | O Núcleo descarta a conexão; a próxima conexão do mesmo cliente é tratada como nova sessão, sem estado pendente | `tracing::debug!` |
| Provedor de LLM indisponível (Chat_Contextual) | Erro de rede, chave inválida, serviço fora do ar | Sim, e por construção não afeta o Núcleo (seção 1) | Console exibe mensagem de chat indisponível (Requisito 12.4); Motor_Eventos e Política_Atenção continuam sem alteração | Log só no processo do Console, nunca no Núcleo |
| Provedor de LLM indisponível para interpretar/formular consulta (Requisito 3.4/5.4, seção 8.4) | Erro de rede, chave inválida, serviço fora do ar | Sim, e por construção não afeta o Núcleo (quem chama o LLM é `quickbar`/`console`, nunca `ciclops-core`) | O cliente cai para o fallback determinístico (parsing por padrão fixo + template, seção 8.4); se nenhum padrão casar, resposta fixa informando que não entendeu e que o LLM está indisponível — nunca um estado inventado | `tracing::warn!` no processo cliente (`quickbar`/`console`), nunca no Núcleo |
| `consultar_estado_estrutural` para um `filtro.servico_nome` sem Serviço_Monitorado cadastrado | Nome digitado não casa com nenhum `servicos_monitorados.nome` | Sim — resultado esperado de uma busca sem correspondência, não um erro de protocolo | Núcleo responde `estado_estrutural` com `servicos: []` e `nao_encontrado` listando o nome pedido (Requisito 3.2); o cliente formula "não tenho esse dado" em vez de inventar um estado | `tracing::debug!` no Núcleo |
| `spawn` de `espeak-ng` para Resposta_Falada (seção 6.5) | Binário ausente (`ENOENT`), ou processo termina com código de saída diferente de zero | Sim — a Resposta_Falada falha, mas a notificação visual do Evento Crítico (já emitida antes, ordem fixada na seção 5.2) permanece de pé | Nenhum — é melhor esforço; o Evento Crítico continua visível e notificado visualmente mesmo sem a fala. A tarefa consumidora da fila (nó anterior) descarta o item e segue para o próximo, sem travar a fila | `tracing::warn!` com o código de saída ou o erro de `spawn` |

## 12. Validação de entradas externas

| Entrada | Obrigatório? | Tipo/limite | Comportamento na falha |
|---|---|---|---|
| Cadastro de Serviço_Monitorado: identificador | Sim | String não vazia | Recusa o cadastro, mantém os dados digitados no formulário (Requisito 10.4) |
| Cadastro de Serviço_Monitorado: tipo de verificação | Sim | Um de `processo`/`systemd`/`http`/`porta_rede`/`arquivo_log` | Recusa o cadastro com o motivo (Requisito 10.4) |
| Cadastro de Serviço_Monitorado: intervalo | Sim | Inteiro ≥ 1 segundo | Recusa o cadastro com o motivo (Requisito 10.4) |
| Cadastro de Serviço_Monitorado: `timeout_segundos` | Não (padrão 10 s, seção 7) | Inteiro ≥ 1 segundo | Recusa o cadastro com o motivo, mesmo padrão do Requisito 10.4 |
| `AlvoColeta::RequisicaoHttp.url` | Sim, quando tipo = `http` | String, esquema `http://` ou `https://`, URL sintaticamente válida (`url::Url::parse`) | Recusa o cadastro com o motivo, mantém os dados digitados (mesma política do Requisito 10.4) |
| `AlvoColeta::RequisicaoHttp.metodo` | Sim, quando tipo = `http` | Um de `GET`/`HEAD`/`POST` | Recusa o cadastro com o motivo |
| `AlvoColeta::PortaRede.porta` | Sim, quando tipo = `porta_rede` | Inteiro no intervalo 1–65535 | Recusa o cadastro com o motivo |
| `AlvoColeta::ArquivoLog.padrao` | Não (sem padrão = reporta só existência/alteração do arquivo) | Regex válida (compilada com `regex::Regex::new` no momento do cadastro, não só no momento da verificação) | Recusa o cadastro informando o erro de compilação da regex, mantém os dados digitados |
| Debounce global por tipo de Evento (`config_tipo_evento.debounce_segundos`, Req 6.6) | Não (usa padrão de 300 s, P6, semeado na migração inicial) | Inteiro ≥ 0 segundos | Valor negativo ou não numérico é rejeitado pela validação do formulário, mantém o valor anterior |
| Severidade padrão por tipo de Evento (`config_tipo_evento.severidade_padrao`, Req 6.6) | Sim (sempre semeada; o formulário só permite trocar entre as 3 válidas) | Um de `Informativo`/`Relevante`/`Critico` | Formulário não oferece outro valor; não há caminho para enviar um valor inválido |
| Regra de contagem por tipo de Evento (`config_tipo_evento.regra_contagem`, Req 6.6) | Sim (semeada; único valor válido `'incrementa_unico'` no MVP, seção 9.2) | Um de `'incrementa_unico'` (único valor hoje) | Formulário não oferece outro valor; `CHECK` no esquema impede gravação de valor diferente mesmo por chamada direta de IPC |
| Override de debounce por Serviço_Monitorado (`servicos_monitorados.debounce_segundos`, Req 10.3) | Não — `NULL` significa "usar o valor global do tipo de Evento" (seção 9.2) | `NULL` ou inteiro ≥ 0 segundos | Valor negativo ou não numérico é rejeitado; "limpar override" grava `NULL` explicitamente, nunca 0 como sinônimo de "sem override" |
| Texto de comando (atalho/texto/voz transcrita) | Sim | String, até 2000 caracteres | Comando vazio não é enviado; comando muito longo é truncado com aviso ao Usuário, nunca descartado silenciosamente |
| Texto de nota | Sim | Até 2000 caracteres (ver `CHECK` no esquema) | Formulário recusa salvar e mostra o limite |
| Gravações de treino da Palavra_Chave | Sim (3 a 5 amostras) | Áudio PCM, 1–4 segundos cada | Ver seção 11 (treino com áudio insuficiente) |
| Mensagens IPC recebidas pelo Núcleo | Sim | JSON válido, campo `tipo` reconhecido | Mensagem malformada ou `tipo` desconhecido gera uma resposta `{"tipo":"erro", ...}` para aquele `id`, sem derrubar a conexão nem o Núcleo |

## 13. Superfícies: Modo_Bordo e Console_Pessoal

### 13.1 Modo_Bordo

Já detalhado na seção 8.3 (vive dentro do Núcleo via `ksni`). A barra de comando rápida (`ciclops-quickbar`) é a parte visível e interativa do Modo_Bordo para entrada de texto — nasce via `spawn` do Núcleo (atalho de teclado, seção 8.3, ou ao detectar a Palavra_Chave para mostrar feedback visual do que foi transcrito) e morre ao enviar o comando, cancelar (Esc) ou perder o foco.

**Stack do quickbar:** `egui`/`eframe` (GUI em modo imediato, 100% Rust, sem motor de navegador nem toolkit C pesado). Decisão justificada pelo próprio Requisito 9.4 (exibir a entrada em até 300 ms do atalho): um processo que precisa nascer, desenhar uma janela e responder dentro de 300 ms não pode pagar o custo de inicialização de um motor de webview completo (`WebKitGTK`, confirmado instalado nesta máquina mas não residente em nenhum processo do ambiente Qt/KDE atual, portanto sem páginas de biblioteca já "aquecidas" para compartilhar) nem de um toolkit C grande. `egui`/`eframe` tem histórico de inicialização rápida justamente por não carregar nenhum motor de layout HTML/CSS. Isso é marcado como estimativa a confirmar (seção "A confirmar" no topo): o número exato de milissegundos de cold-start nesta máquina só pode ser medido depois que a crate for compilada, já que o download foi bloqueado nesta sessão; se a medição real mostrar que 300 ms não é atingível de forma confiável por spawn a frio, o plano B documentado aqui é manter esse processo residente e oculto entre usos — uma mudança de configuração do processo, não de arquitetura. Se o Plano B for adotado, `ciclops-quickbar` residente passa a ter o teto próprio de orçamento definido na seção 10 (≤ 40 MiB de RSS, ≤ 0,5% de CPU em repouso oculto), verificado pelo mesmo harness de `/proc` da seção 10.1, para não se tornar um segundo processo sempre ativo sem nenhum limite documentado.

### 13.2 Console_Pessoal

**Stack: Tauri** (backend Rust + webview do sistema — `webkit2gtk-4.1 2.52.6-1`, confirmado instalado via `pacman -Q webkit2gtk-4.1`). Comparação com as duas alternativas consideradas:

| Stack | A favor | Contra |
|---|---|---|
| **Tauri (escolhida)** | Backend em Rust (reusa `ipc-proto` e o cliente IPC sem FFI), ecossistema maduro para construir listas, filtros, chat e formulários com HTML/CSS/JS, processo termina por completo ao fechar a janela (sem modo de bandeja) — atende o Requisito 14.7 diretamente | `WebKitGTK` não está "aquecido" por nenhum outro processo desta sessão KDE/Qt — paga o custo total de carregar o motor a cada abertura |
| Qt6/QML com Kirigami, via `cxx-qt` | Visual nativo do Plasma de fábrica; Qt6 já está residente em praticamente todo processo desta sessão (`plasmashell`, `kwin_wayland`, etc.), então as páginas de biblioteca compartilhadas reduzem o custo marginal de abrir mais um processo Qt | `cxx-qt` é uma integração Rust↔Qt mais nova e com ferramental de build mais frágil (exige CMake + ferramentas de build Qt no `build.rs`, camada adicional de risco de build) para uma vantagem que só se manifesta com a janela aberta — e não há nenhum requisito numérico sobre custo do Console com a janela aberta, só fechada (Requisito 14.7) |
| Pure Rust (`egui`/`iced`) | Menor footprint possível, zero biblioteca C grande | Construir busca com filtros, histórico pesquisável, chat com streaming e telas de configuração em modo imediato é bem mais trabalho de implementação do que com HTML/CSS/JS, sem ganho exigido por nenhum requisito (que só bloqueia custo com a janela fechada) |

**Decisão final:** Tauri. O único critério numérico exigido (Requisito 14.7, P15) é custo zero com a janela fechada, que as três opções atendem igualmente bem (nenhuma delas fica residente em segundo plano); entre as que atendem esse critério, Tauri tem o menor risco de implementação e a maior produtividade para as telas exigidas pelos Requisitos 4, 10, 11, 12 e 13, sem exigir aprender uma integração Rust↔Qt ainda imatura. Configuração obrigatória: desabilitar explicitamente qualquer comportamento de "continuar em segundo plano"/bandeja do Tauri — a aplicação deve finalizar o processo por completo ao fechar a janela.

**Chat_Contextual roda dentro do processo do Console**, não do Núcleo: a chamada HTTP ao provedor de LLM (local ou remoto, Q3) parte do próprio `ciclops-console`, depois de montar o contexto com uma consulta de leitura ao Núcleo (`consulta_contexto` no protocolo da seção 8.1). Isso significa que o Núcleo **não tem nenhuma dependência de cliente de LLM** (o `reqwest` que o Núcleo importa serve só o Coletor HTTP, seção 1/3.1) — reforça estruturalmente o Requisito 16 (o caminho de decisão de Alerta nunca pode depender de rede/LLM, porque o único processo que fala com um provedor de LLM não é o processo que decide Alertas) e mantém o Requisito 12.4 trivial de satisfazer: se o provedor cai, só o Console percebe, o Núcleo nunca soube que ele existia.

**Decisão sobre Q3 (provedor do Chat_Contextual):** remoto por padrão, com endpoint compatível com a API da OpenAI configurável pelo Usuário (podendo apontar para um servidor local tipo `llama.cpp`/Ollama se o Usuário já rodar um por fora do Ciclops) — porque um LLM local de qualidade razoável custaria gigabytes de RAM residentes sempre que o Chat_Contextual estivesse em uso, brigando pelo mesmo orçamento de memória que todo o resto deste design existe para preservar. Isso só afeta o Chat_Contextual (Requisito 12); não é uma dependência do MVP (Prioridades 1 a 5 da entrega não incluem o chat).

## 14. Casos de borda

- **Reinicialização do Núcleo com um episódio de Alerta em andamento:** o estado em memória (seção 5.1) é reconstruído a partir de **todos** os Alertas com `resolvido_em IS NULL` no SQLite, mesmo os cuja `fim_janela_debounce` já expirou — um Evento repetido chegando logo após o reinício nunca gera um Alerta duplicado; se a janela de contagem ainda estiver vigente, ele também incrementa a contagem normalmente.
- **Serviço continua fora depois do fim da janela de debounce (Opção B):** as verificações seguintes continuam gerando linhas em `eventos`, mas nenhum Alerta novo é criado, nenhuma notificação é reemitida e a `contagem` fica congelada no valor do fim da janela (seção 5.2, ramo `REGISTRA`). A indicação contínua do problema fica no ícone do Modo_Bordo (seção 8.3) e no Console, até a recuperação resolver o episódio.
- **Palavra_Chave detectada enquanto o STT de uma transcrição anterior ainda está ativo:** a nova detecção durante `SttAtivo` (seção 6.4) reinicia o temporizador de ociosidade e abre uma nova Janela_Escuta normalmente — o processo `ciclops-sttd` já está pronto, então não há custo adicional de carregamento.
- **Usuário desabilita a voz enquanto o STT está carregado:** transição direta `SttAtivo → SemVoz` (seção 6.4): o Núcleo encerra `ciclops-sttd` imediatamente (sem esperar os 120 s de ociosidade) e libera o `cpal` stream, cumprindo o teto de 5 segundos do Requisito 13.4.
- **Dois Serviços_Monitorados do mesmo tipo e nome cadastrados pelo Usuário:** cada Serviço_Monitorado tem seu próprio `id` (chave primária); nome duplicado é permitido (não há unicidade exigida pelo Requisito 10), mas o Console deve exibir o `id` ou outro desambiguador na lista para o Usuário não confundir os dois.
- **Evento Crítico cuja notificação já foi dispensada manualmente pelo Usuário antes da recuperação:** o Requisito 8.3 exige que ela não desapareça só por tempo, mas o Usuário pode dispensá-la manualmente (`CloseNotification` emitido pelo próprio servidor de notificações, sinal `NotificationClosed`). Se isso acontecer, o Alerta permanece `manifestado = true` no banco — a recuperação ainda gera Alerta (o Usuário viu o aviso original, mesmo tendo dispensado a notificação depois), só não tenta fechar de novo uma notificação que já não existe (`CloseNotification` em um id inexistente é ignorado pelo protocolo).
- **Relógio do sistema muda (NTP, suspensão/retomada) durante uma janela de debounce:** janelas usam `Instant` (monotônico, não afetado por ajuste de relógio de parede) para os cálculos internos de `fim_contagem`, evitando que uma correção de hora feche ou prorrogue uma janela de forma inesperada; só os timestamps persistidos (`ocorrido_em`, exibidos ao Usuário) usam hora de parede.
- **Reinicialização do Núcleo coincidindo com a recuperação de um Serviço_Monitorado:** o `EstadoServicos` em memória (seção 5.1) é reconstruído a partir do último `tipo_evento` registrado em `eventos` para cada Serviço_Monitorado — simétrico à reconstrução de `AlertasAbertos` acima — para que uma recuperação real ocorrida com o Núcleo fora do ar não seja perdida: o primeiro `ResultadoColeta` de sucesso recebido após o reinício ainda casa com um estado anterior de `ComProblema`/`Indisponivel` (não com `SemDados`) e `classificar` produz `'recuperacao_servico'` normalmente.

## 15. Testabilidade

| Camada | Tipo de teste | Como |
|---|---|---|
| Política_Atenção (seção 5) | Unitário | Função pura, sequências sintéticas de Evento com timestamps controlados, sem I/O — cobre as 5 regras do Requisito 6 e o Requisito 16.3. Inclui os cenários da Opção B (seção 5.2): serviço que continua fora **além** de `fim_contagem` não gera Alerta novo nem notificação nova e tem a contagem congelada; e Alerta suprimido na criação que é manifestado tardiamente quando o modo volta a permitir (sem criar outro Alerta) |
| Coletores (seção 7) | Unitário + integração | Unitário: parsing/validação de `AlvoColeta`. Integração: um serviço `systemd --user` de teste, um servidor HTTP local efêmero, um processo filho de teste — sem rede externa |
| Persistência (seção 9) | Integração | SQLite em arquivo temporário por teste, migrações aplicadas do zero, repositórios testados contra o esquema real. **Corrigido nesta rodada (Achado 1):** inclui o teste nomeado `reconstrucao_estado_servicos_detecta_recuperacao_apos_restart` — semeia o SQLite temporário com o último Evento `'queda_servico'` para um `servico_id`, inicializa o Motor_Eventos (exercitando a reconstrução de `EstadoServicos`, seção 5.1), alimenta um `ResultadoColeta` de sucesso e falha se o `tipo_evento` classificado não for `'recuperacao_servico'` (nunca `None`) |
| Notificação D-Bus | Integração com fake | `NotificationSink` como trait (análoga ao `Coletor`), implementação real sobre `zbus` e uma implementação de teste que só grava as chamadas recebidas — testa o Motor_Eventos sem precisar de uma sessão D-Bus real em CI. **Corrigido nesta rodada (Achado 3):** inclui um teste de integração dedicado que gera um Evento Crítico sintético, captura o `NotificacaoParams` (seção 7) recebido pelo `NotificationSink` falso e falha se `expire_timeout_ms != 0`, cobrindo o Requisito 8.3 de forma automatizada em vez de só por leitura do design |
| IPC (seção 8) | Integração | Testes de protocolo contra `ipc-proto` (serialização/deserialização) e um teste de ponta a ponta com o `ciclops-core` real escutando em um socket temporário |
| Wake word / STT (seção 4, 6) | Manual + integração limitada | Detecção acústica real depende de hardware de áudio e não é determinística o bastante para CI puro; o que é testável automaticamente é o protocolo entre Núcleo e `ciclops-sttd` (seção 6.3) com um processo filho de teste que devolve texto fixo, e o ciclo de vida de spawn/kill por ociosidade |
| Interpretação por LLM e fallback (seção 8.4, `nlu-client`) | Unitário + integração com fake HTTP | Unitário: os padrões fixos do fallback (regex de intenção) contra um conjunto de perguntas de exemplo, sem rede. Integração: `nlu-client` contra um servidor HTTP local de teste que simula o provedor de LLM (respostas fixas e também timeout/erro, para exercitar o caminho de fallback) — nunca contra um provedor real em CI |
| Resposta_Falada / TTS (seção 6.5) | Integração com binário real + fake | O `spawn` de `espeak-ng` é testável de ponta a ponta nesta máquina (binário já instalado) verificando código de saída e que o processo termina sozinho; o Motor_Eventos/Política_Atenção são testados com um `NotificationSink`/sintetizador de voz falso (mesma abordagem da notificação D-Bus), para não depender de áudio real na suíte principal |
| Desempenho (Requisito 14.8) | Integração automatizada | Seção 10.1 — leitura de `/proc`, sem rede, roda nesta máquina de referência; inclui a variante com 50 Serviços_Monitorados cadastrados (seção 10.1) para cobrir o Risco R-4 |

## 16. Fora de escopo deste design

Conforme o requirements.md e a instrução deste documento: avatar/personagem visual, automações tipo "blueprints", monitoramento de múltiplas máquinas, e TTS de voz expressiva/alta qualidade (o TTS básico/robótico exigido pelo Requisito 6.3 desde a Prioridade 5 do MVP está decidido e detalhado na seção 6.5, não fica fora de escopo). Contêineres Docker e verificações customizadas por script como novos tipos de Coletor (Q4) ficam fora desta versão, mas a trait da seção 7 já os acomodaria sem mudança estrutural quando chegar a hora.

## 17. Respostas à revisão — primeira rodada (histórico)

Cada achado da primeira rodada de revisão foi endereçado na segunda iteração deste documento. Nenhum foi ignorado ou colocado em backlog — todos tinham correção viável dentro do escopo já aprovado em requirements.md. Esta seção é mantida como histórico; a seção 18 documenta a rodada seguinte de revisão, feita sobre o resultado desta.

| # | Severidade | Achado | Resposta |
|---|---|---|---|
| 1 | HIGH | Regra "Resolvido" contradizia a criação de Alerta quando o Modo_Operação suprime um Evento | **Endereçado.** Seção 5.2 agora separa o gate `ALERTAVEL` (Severidade decide se existe um `Alerta`) do gate `MODOSUP` (Modo_Operação decide se `manifestado` é `true`/`false`), consistente com a seção 5.3 e o comentário da coluna `manifestado` em 9.2. Documentado também o comportamento quando o Modo_Operação muda em meio a uma janela de debounce aberta (aplica-se só a Eventos seguintes, Requisito 7.4). |
| 2 | HIGH | Não estava definido qual processo chama o LLM para o Requisito 3.4/5.4; Seção 1 afirmava algo que isso contradizia | **Endereçado**, pela opção (b) sugerida na revisão. Nova seção 8.4 define que `ciclops-quickbar` e `ciclops-console` (via a nova crate `nlu-client`) chamam o LLM para interpretar a pergunta e formular a resposta, trocando fatos estruturados com o Núcleo por `consultar_estado_estrutural`/`estado_estrutural` (novas mensagens IPC, seção 8.1). O Núcleo nunca ganha dependência de HTTP/LLM. Um fallback determinístico (parsing por padrão fixo) garante que o Requisito 3/5 funcionam mesmo com o provedor de LLM indisponível, e que a Prioridade 3 do MVP não fica bloqueada pela Prioridade 4 (Console), porque o quickbar já existe desde antes. Referência quebrada "(seção 9.4)" removida (também resolve o Achado 13). |
| 3 | HIGH | Orçamento de desempenho não contabilizava o custo de polling de Coletores (Risco R-4) | **Endereçado.** Seção 10 ganhou uma análise explícita de custo de CPU do polling sob a carga de referência P13 (mitigações: leitura direta de `/proc` para o Coletor de processo, `zbus` assíncrono para systemd, `reqwest::Client` com keep-alive para HTTP, tarefas cooperativas em vez de threads por Coletor), estimando "bem abaixo de 1%" de CPU. A seção 10.1 agora roda o harness de RSS/CPU em repouso também com 50 Serviços_Monitorados cadastrados e ativos, não só com o wake word isolado. |
| 4 | MEDIUM | Resposta_Falada (TTS) sem nenhuma decisão de engenharia | **Endereçado.** Nova seção 6.5 decide `espeak-ng` (já instalado nesta máquina, voz `pt-br` confirmada) via `spawn` one-shot, com custo medido nesta sessão (~10 MiB de RSS de pico, processo de vida curta), no mesmo padrão de rigor da seção 4 (wake word) e 6.2 (STT). Seção 16 corrigida para não mais sugerir que TTS básico ficou fora do design. |
| 5 | MEDIUM | Fatos de ambiente citados sem comando de verificação | **Endereçado.** As quatro afirmações apontadas (contagem de itens do `StatusNotifierWatcher`, `kglobalaccel` fornecido por `kwin_wayland`, versão do `webkit2gtk-4.1`, versão do `sqlite`) foram reverificadas nesta sessão com os comandos exatos citados na revisão (`busctl --user introspect org.kde.StatusNotifierWatcher /StatusNotifierWatcher`, `busctl --user list \| grep -i kglobalaccel`, `pacman -Q webkit2gtk-4.1`, `pacman -Q sqlite`) e os resultados batem exatamente com o que o design já afirmava; os comandos agora aparecem no texto. |
| 6 | MEDIUM | Decisão de migração deixada como "use X ou Y" | **Endereçado.** Seção 9.3 agora decide `rusqlite_migration` como escolha final, com a razão de não reimplementar à mão o que a crate já resolve. |
| 7 | MEDIUM | `ErroColeta::TempoEsgotado` sem valor de timeout nem definição de quem o aplica | **Endereçado.** Seção 7 especifica que o `RegistroColetores` envolve toda chamada a `Coletor::verificar` com `tokio::time::timeout`, usando a nova coluna `timeout_segundos` de `servicos_monitorados` (padrão 10s, seção 9.2), e a seção 12 valida esse campo no cadastro. |
| 8 | MEDIUM | `consulta_contexto` sem critério de seleção de "relacionados" nem formato de resposta | **Endereçado.** Seção 8.1 define a regra de seleção (mesmo `servico_id`, até 10 Eventos antes/depois, limite de 20) e adiciona a mensagem de resposta `contexto_evento` ao catálogo. |
| 9 | MEDIUM | Validação de campos específicos de `AlvoColeta` não especificada | **Endereçado.** Seção 12 ganhou uma linha por campo (`url`, `metodo`, `porta`, `padrao` de regex), com a mesma política de recusa do Requisito 10.4. |
| 10 | NIT | `rustpotter` sem publicação há mais de dois anos | **Endereçado.** Nota de risco de manutenção adicionada ao lado da decisão na seção 4, no padrão do Risco R-3. |
| 11 | NIT | `Coletor::verificar` sem tratamento para alvo incompatível | **Endereçado.** `ErroColeta::AlvoIncompativel` adicionado ao enum da seção 7, com a explicação de quando ele pode ocorrer. |
| 12 | NIT | Estimativas de RSS do whisper.cpp sem link/comando citado | **Endereçado.** Seção 6.2 agora cita o tamanho em disco de cada modelo publicado em `ggerganov/whisper.cpp`, `models/README.md`, como base da estimativa de RSS. |
| 13 | NIT | Referência cruzada quebrada "(seção 9.4)" | **Endereçado** como parte da resposta ao Achado 2 — a seção 1 não cita mais essa referência; a garantia estrutural agora aponta para a seção 8.4, que existe. |

## 18. Respostas à revisão — segunda rodada (`design-review.json`/`design-review.md`)

Cada achado desta segunda rodada foi endereçado nesta iteração. Nenhum foi ignorado ou colocado em backlog — todos tinham correção viável dentro do escopo já aprovado em requirements.md.

| # | Severidade | Achado | Resposta |
|---|---|---|---|
| 1 | HIGH | Requisito 6.6 (configuração por tipo de Evento) e Requisito 10.3 (override por Serviço) não tinham estrutura própria no esquema; "regra de contagem" não existia no design | **Endereçado.** Seção 9.2 ganhou a tabela `config_tipo_evento` (nível global por tipo de Evento: Severidade padrão, debounce, regra de contagem) e `servicos_monitorados.debounce_segundos` passou a ser `NULL`-ável (override por Serviço, Req 10.3), com precedência explícita (override vence quando não-`NULL`, senão usa o valor global do tipo). "Regra de contagem" foi definida como tendo um único valor válido no MVP, `'incrementa_unico'`, já com `CHECK` e coluna prontos para uma segunda variante futura. Seção 5.2 (nó `CLS`) e seção 12 (validação) atualizadas para refletir a nova fonte de Severidade/debounce. |
| 2 | HIGH | Janela de debounce em memória não era liberada quando o Alerta era resolvido antes do fim natural da janela, permitindo uma queda nova incrementar um Alerta já resolvido | **Endereçado.** Seção 5.3 ganhou o nó `LIMPA`, que remove a entrada `(ServicoId, TipoEvento)` de `EstadoDebounce` imediatamente ao resolver um Alerta (`manifestado` `true` ou `false`), na mesma transação que marca `resolvido_em`, independentemente do tempo restante até `fim_janela`. Isso garante que a próxima ocorrência depois de uma recuperação sempre abra um Alerta novo. |
| 3 | HIGH | Seção 1/3.2 afirmava que `ciclops-core` nunca importa `reqwest`, mas a seção 10 descreve o Coletor HTTP usando `reqwest::Client` dentro do próprio `ciclops-core` | **Endereçado.** A garantia estrutural foi reescrita nas seções 1, 3.2 e 8.4 para o que é realmente verdadeiro: `ciclops-core` pode conter um cliente HTTP genérico (`reqwest`) usado só pelo Coletor HTTP, mas nunca importa `nlu-client` nem nenhum SDK de provedor de LLM. O critério de verificação por `cargo tree -p ciclops-core` foi corrigido de "nunca lista `reqwest`" para "nunca lista `nlu-client` nem SDK de LLM". A seção 3.1 ganhou uma linha própria de comparação de alternativas (`reqwest` vs. `ureq`) para a crate HTTP do Coletor. |
| 4 | MEDIUM | Severidade e `tipo_evento` de falhas do próprio Coletor (`ErroColeta`) não eram especificados, nem como/se uma falha de coleta "se resolve" | **Endereçado.** Seção 7 define `tipo_evento = 'falha_coleta'` (distinto de `'queda_servico'`) para as quatro variantes de `ErroColeta`, com Severidade padrão `Relevante` semeada em `config_tipo_evento`, e define a recuperação como um Evento `'recuperacao_coleta'` sujeito à mesma regra Resolvido da seção 5.3, nunca cruzado com o par `queda_servico`/`recuperacao_servico`. Seção 11 atualizada para refletir a distinção. |
| 5 | MEDIUM | `rustpotter` (motor escolhido) não tinha nenhuma estimativa numérica de RAM/CPU, só descrição qualitativa, ao contrário das alternativas rejeitadas | **Endereçado.** Seção 4 ganhou uma estimativa numérica derivada do próprio mecanismo (buffer de áudio circular, matriz de features MFCC, modelo de referência a partir de gravações reduzidas a MFCC), chegando a uma faixa de ~1–5 MiB de heap residente, marcada como "a confirmar" no mesmo padrão já usado no restante do documento. |
| 6 | NIT | Não estava especificado se a "pior Severidade" do ícone do Modo_Bordo inclui Alertas suprimidos (`manifestado = false`) | **Endereçado.** Seção 8.3 ganhou a consulta explícita (`JOIN alertas`/`eventos` por `resolvido_em IS NULL`) e a decisão de incluir todo Alerta não resolvido independentemente de `manifestado`, com a justificativa de que um Alerta suprimido ainda é um problema real não resolvido. |
| 7 | NIT | Entrega falada de resposta a pergunta explícita (Req 7.5) não tinha Severidade nem caminho de TTS definido | **Endereçado.** Seção 8.4 registra explicitamente que a entrega falada de respostas a perguntas explícitas fica fora desta iteração (só texto, consistente com a Prioridade 5 do MVP e a Premissa P5), no mesmo padrão de transparência já usado na seção 16 para outras lacunas de fase. |
| 8 | NIT | Plano B do `ciclops-quickbar` residente (seção 13.1) não tinha teto de RSS/CPU definido | **Endereçado.** Seção 10 ganhou uma linha de orçamento específica para `ciclops-quickbar` residente (≤ 40 MiB de RSS, ≤ 0,5% de CPU em repouso oculto), usada só se o Plano B da seção 13.1 for necessário, com referência cruzada adicionada na própria seção 13.1. |

## 19. Respostas à revisão — terceira rodada (`design-review.json`/`design-review.md`)

Cada achado desta terceira rodada foi endereçado nesta iteração. Nenhum foi ignorado ou colocado em backlog — todos tinham correção viável dentro do escopo já aprovado em requirements.md. Dois achados (2 e 2-TTS) foram reverificados diretamente nesta máquina (não só corrigidos no texto), porque a própria revisão apontou um comando testável.

| # | Severidade | Achado | Resposta |
|---|---|---|---|
| 1 | HIGH | Seção 1.1 ("STT nasce ao detectar a Palavra_Chave") contradizia a seção 6.4/Requisito 5.3 ("STT carrega só depois que a Janela_Escuta captura o áudio") | **Endereçado, pela Opção A** (a que a seção 6.4/Requisito 5.3 já descreviam, texto literal do requisito). A seção 1.1 e o diagrama da seção 2.2 foram corrigidos para "nasce quando a Janela_Escuta termina de capturar o Comando_Voz (Requisito 5.3)" — nenhuma mudança na seção 6.3/6.4, que já estavam certas. Não antecipei o `spawn` para a detecção da Palavra_Chave (Opção B) porque isso exigiria justificar uma leitura não literal do Requisito 5.3 só para ganhar um tempo de carregamento que não foi medido nem pedido por nenhum requisito; a Opção A é a leitura mais direta do texto aprovado e não introduz uma decisão nova sem lastro. |
| 2 | MEDIUM | `espeak-ng -f -` (decisão da seção 6.5) não funciona; a flag correta é `--stdin` | **Endereçado e reverificado nesta máquina.** Testei diretamente: `espeak-ng -f -` falha (`Failed to stat() file '-'`, código de saída 1); `espeak-ng --stdin` funciona. A decisão da seção 6.5 foi corrigida para `.arg("--stdin")`, a medição de custo foi refeita com a invocação real (3 execuções, pico consistente de ~2,95 MiB de RSS — mais baixo que o número anterior de ~10 MiB, que usava uma invocação diferente), e a seção 11 ganhou uma linha de tratamento de erro para falha de `spawn`/código de saída não-zero do `espeak-ng` (recuperável, a notificação visual do Evento Crítico permanece, log `tracing::warn!`). Também endereçado, no mesmo parágrafo da seção 6.5, o NIT 7 da mesma rodada (fila `tokio::sync::mpsc` para serializar Respostas_Falada concorrentes). |
| 3 | MEDIUM | "Atualizando a contagem exibida" (Requisitos 2.4/6.4) sem mecanismo definido de onde o Usuário a vê | **Endereçado pelos dois caminhos sugeridos, não mutuamente exclusivos.** Novo parágrafo na seção 5.2: (a) ao incrementar no nó `AGRUPA` com `manifestado = true`, o Núcleo reemite `Notify` com `replaces_id = notificacao_dbus_id` incluindo a nova contagem no texto; (b) a visão de Evento do Console (Requisito 4.1) passa a incluir `contagem` via `JOIN` com `alertas`. |
| 4 | MEDIUM | `eventos.gerou_alerta` sem semântica de escrita especificada | **Endereçado.** Comentário SQL explícito na definição da coluna (seção 9.2, `CREATE TABLE eventos`): `gerou_alerta = 1` sempre que existir uma linha em `alertas` (gate `ALERTAVEL`, seção 5.2), independentemente de `manifestado`; para distinguir alerta silenciado de notificado, o Console faz `JOIN` com `alertas.manifestado`. |
| 5 | NIT | `regra_contagem` ausente da tabela de validação (seção 12) | **Endereçado.** Linha acrescentada à seção 12, mesmo padrão das demais colunas de valor único/semeado (`CHECK` no esquema como salvaguarda). |
| 6 | NIT | Regex de exemplo do fallback usa `(?<nome>...)`, sintaxe que a crate `regex` do Rust não aceita | **Endereçado.** Exemplo da seção 8.4 corrigido para `(?P<nome>.+)`, com nota explícita de que é a sintaxe exigida pela crate `regex` padrão. |
| 7 | NIT | Eventos Críticos quase simultâneos podem gerar `espeak-ng` sobrepostos, sem fila | **Endereçado.** Novo parágrafo na seção 6.5: fila `tokio::sync::mpsc` consumida por uma única tarefa de vida longa, que só inicia o próximo `espeak-ng` depois que o anterior termina (`.wait()` assíncrono). |
| 8 | NIT | `GetUnitByInvocationID` citado como método para ler `ActiveState`, uso não convencional | **Endereçado.** Exemplo da seção 10 corrigido para `GetUnit`/`LoadUnit` + leitura da propriedade `ActiveState` na interface `org.freedesktop.systemd1.Unit`. |

## 20. Respostas à revisão — quarta rodada (`design-review.json`/`design-review.md`)

Cada achado desta quarta rodada foi endereçado nesta iteração. Nenhum foi ignorado ou colocado em backlog — todos tinham correção viável dentro do escopo já aprovado em requirements.md, sem reabrir nenhum assunto fora dos 5 achados abaixo.

| # | Severidade | Achado | Resposta |
|---|---|---|---|
| 1 | HIGH | Sem mecanismo de exclusão mútua/serialização para o Motor_Eventos sob até 50 Coletores concorrentes (`tokio::spawn`), arriscando o determinismo da Política_Atenção (Req 6.7) em runtime | **Endereçado, pela opção sugerida na revisão.** Seção 5.1 ganhou a definição de `ResultadoColeta` e a decisão de um único `tokio::sync::mpsc::channel<ResultadoColeta>` consumido por uma única tarefa de vida longa (o Motor_Eventos), no mesmo padrão já usado pela fila de TTS (seção 6.5): as tarefas de Coletor nunca tocam `EstadoDebounce` nem o SQLite diretamente, só enviam o resultado ao canal. Seção 7 (`RegistroColetores`) atualizada para explicitar que, depois do `tokio::time::timeout`, o resultado (sucesso ou `ErroColeta`) é só empacotado e enviado ao canal, nunca processado ali mesmo. |
| 2 | MEDIUM | Requisitos 13.2 (desabilitar um Coletor/Integração inteiro) e 13.3 (restringir por tipo de Evento o disparo de fala/visual/log, dentro dos limites da Severidade) sem estrutura de dados correspondente | **Endereçado, pelo fix sugerido na revisão.** Seção 9.2 ganhou a tabela `integracoes_habilitadas` (`tipo_verificacao` PK, `habilitado`), consultada pelo `RegistroColetores` (seção 7, novo parágrafo) antes de despachar qualquer verificação daquele tipo — resolve o Requisito 13.2, distinto de `servicos_monitorados.ativo` (Requisito 10.2). `config_tipo_evento` ganhou as colunas `permite_notificacao_visual`/`permite_resposta_falada` (ambas `DEFAULT 1`), consultadas no nó `MARCAV` (seção 5.2, novo parágrafo) com um AND lógico sobre a decisão já tomada pela Severidade — documentado explicitamente que elas só podem restringir, nunca estender, o que o Requisito 6 já permite. |
| 3 | MEDIUM | Parâmetros reais da chamada `Notify` (D-Bus) nunca especificados, apesar do Requisito 8.3 (notificação Crítica não pode desaparecer só por tempo) depender exatamente deles | **Endereçado, pelo fix sugerido na revisão.** Seção 7 ganhou a trait `NotificationSink` e a struct `NotificacaoParams` com a assinatura real (`app_name`, `replaces_id`, `app_icon` por Severidade reaproveitando as variantes da seção 8.3, `summary`, `body`, `actions`, `urgency` e `expire_timeout_ms`), com `expire_timeout_ms = 0` fixado para todo Evento Crítico — é essa decisão que garante o Requisito 8.3 por construção. Seção 15 (Testabilidade) ganhou um teste de integração dedicado que verifica `expire_timeout_ms == 0` para todo Evento Crítico via `NotificationSink` falso. |
| 4 | MEDIUM | Transporte do áudio de treino da Palavra_Chave ("ao Núcleo por IPC", seção 4) contradizia a razão de ser do framing binário do STT (seção 6.3) e não estava no catálogo de mensagens IPC (seção 8.1) | **Endereçado pela opção (a) sugerida na revisão** (Base64 dentro de uma mensagem JSON nova), por reaproveitar o socket NDJSON já existente entre Console e Núcleo sem abrir um segundo canal só para um fluxo raro e de poucas centenas de KiB por vez. Seção 4 (parágrafo "Fluxo de treino da Palavra_Chave") corrigida para descrever esse transporte explicitamente, com a justificativa de por que Base64/NDJSON não contradiz a razão de ser do framing binário da seção 6.3 (que é exclusivo do fluxo contínuo Núcleo↔`ciclops-sttd`, não do treino, raro e pequeno). Seção 8.1 ganhou as mensagens `treinar_palavra_chave`/`palavra_chave_treinada` no catálogo, com um parágrafo explicativo no mesmo padrão das demais mensagens da seção. |
| 5 | NIT | Data/versão de última publicação do `rustpotter` (3.0.2, 2023-10-01) apresentada como fato, sem a marcação "a confirmar" usada no resto do documento | **Endereçado.** Parágrafo "Risco de manutenção" da seção 4 corrigido para "última publicação conhecida (não verificada nesta sessão por `crates.io` estar bloqueado — a confirmar na implementação): 3.0.2, 2023-10-01", no mesmo padrão de marcação já usado no restante do documento. |

## 21. Respostas à revisão — quinta rodada (`design-gate.json`/`design-review.md`)

A 5ª rodada confirmou os achados 2, 3, 4 e 5 da 4ª rodada como corrigidos e consistentes, sem reabri-los. Ela levantou 2 novos findings, ambos decorrentes diretamente da própria correção do Achado 1 (não um assunto novo): a correção estrutural (canal único + consumidor único) estava certa, mas o campo `tipo_evento` de `ResultadoColeta` não podia ser preenchido pela tarefa produtora sem reabrir a condição de corrida que a correção deveria eliminar.

| # | Severidade | Achado | Resposta |
|---|---|---|---|
| 1 | HIGH | `ResultadoColeta.tipo_evento` (seção 5.1) não pode ser corretamente preenchido pela tarefa produtora de Coletor sem ler o estado anterior do Serviço_Monitorado — estado que a própria correção do Achado 1 (4ª rodada) reserva exclusivamente ao Motor_Eventos, reabrindo a condição de corrida entre até 50 produtores que aquela correção deveria eliminar | **Endereçado, pelo fix sugerido na revisão.** Seção 5.1: `ResultadoColeta` perdeu o campo `tipo_evento` e ganhou `tipo_verificacao: &'static str` (o tipo de checagem que o Coletor sabe localmente, não o tipo de Evento). A classificação em `tipo_evento` (`'queda_servico'`/`'recuperacao_servico'`/`'falha_coleta'`/`'recuperacao_coleta'`) foi movida para dentro do loop do Motor_Eventos, como primeiro passo ao consumir cada `ResultadoColeta` do canal, via a nova função `classificar(resultado, estado_anterior) -> &'static str` — único lugar onde o estado anterior (`estado_servico`/`EstadoDebounce`) está disponível sem concorrência. Seção 7 (parágrafos "O que o `RegistroColetores` faz com o resultado" e "Tipo de Evento e Severidade de um `ErroColeta`") atualizada para refletir que a tarefa produtora nunca decide `tipo_evento` — só o Motor_Eventos o faz, depois de receber o `ResultadoColeta` pelo canal. |
| 2 | NIT | Fluxograma mermaid da seção 5.2 não refletia visualmente o gate de `permite_notificacao_visual`/`permite_resposta_falada` no nó `MARCAV`, descrito só em prosa (correção do Achado 2 da 4ª rodada) | **Endereçado, pelo fix sugerido na revisão.** Diagrama da seção 5.2 ganhou o nó de decisão `CFGTIPO` entre `MODOSUP -- "não"` e `MARCAV`, e o rótulo de `MARCAV` passou a citar explicitamente as duas colunas (`permite_notificacao_visual`/`permite_resposta_falada`) condicionando cada canal de entrega. O parágrafo de prosa que já descrevia esse gate agora referencia o nó `CFGTIPO` do diagrama. |

## 22. Respostas à revisão — sexta rodada (`design-gate.json`/`design-review.md`)

A 6ª rodada confirmou os achados 2, 3, 4 e 5 da 4ª rodada como permanecendo corrigidos, e identificou que a correção do Achado 1 (introduzida na 5ª rodada) tinha um furo de tipos na própria função `classificar` que ela acrescentou — não um assunto novo, mas uma inconsistência interna ao refinamento anterior. Levantou também um achado de metadados (NIT) sobre o campo "Estado" do cabeçalho não acompanhar a seção 21 já existente no documento.

| # | Severidade | Achado | Resposta |
|---|---|---|---|
| 1 | HIGH | `classificar(resultado: &Result<EstadoColetado, ErroColeta>, estado_anterior: Option<&EstadoColetado>) -> &'static str` (seção 5.1, introduzida na 5ª rodada) não conseguia implementar a própria regra ao lado dela: `EstadoColetado` não representa "a verificação anterior terminou em erro" (necessário para distinguir `'recuperacao_coleta'` de `'recuperacao_servico'`); o retorno fixo `&'static str` não representa "nenhum Evento deve ser produzido" (caso de sucesso sem problema anterior); e a fonte de `estado_anterior` ficava ambígua como "`estado_servico`/`EstadoDebounce`" (duas fontes de dados incompatíveis, não escolhidas) | **Endereçado, pelo fix sugerido na revisão.** Seção 5.1 ganhou um tipo novo mantido só pelo Motor_Eventos — `enum UltimoResultadoConhecido { SemDados, UltimoSucesso(EstadoColetado), UltimaFalhaColeta }` num mapa em memória `EstadoServicos = HashMap<ServicoId, UltimoResultadoConhecido>`, nunca lido do SQLite, substituindo a referência ambígua a `estado_servico`/`EstadoDebounce`. A assinatura de `classificar` passou a `fn classificar(resultado: &Result<EstadoColetado, ErroColeta>, estado_anterior: &UltimoResultadoConhecido) -> Option<&'static str>`, com `None` representando explicitamente "nenhum Evento" (sucesso sem problema anterior) e os quatro casos restantes expressos por `match` sobre o par `(resultado, estado_anterior)`. O texto documenta que o Motor_Eventos atualiza `EstadoServicos` depois de cada classificação, preservando a propriedade "sem I/O" da seção 5.4. Seção 7 (parágrafo "O que o `RegistroColetores` faz com o resultado") atualizada para citar `EstadoServicos` em vez da referência ambígua anterior. |
| 2 | NIT | Campo "Estado" do cabeçalho do documento ainda citava a "quarta rodada... (ver seção 20)", sem mencionar a seção 21 ("quinta rodada") já existente no documento | **Endereçado, pelo fix sugerido na revisão.** Linha "Estado" do cabeçalho atualizada para "Sétima iteração — sexta rodada de revisão... (ver seção 22; as cinco rodadas anteriores estão registradas nas seções 17, 18, 19, 20 e 21)". |

## 23. Respostas à revisão — sétima rodada (`design-gate.json`/`design-review.md`)

A 7ª rodada confirmou os 5 achados originais da 4ª rodada (e seus refinamentos nas rodadas 5/6) como permanecendo corrigidos, sem reabrir nenhum deles, e levantou 1 novo finding: a própria correção do Achado 1 (canal único + consumidor único, introduzida na 4ª rodada e refinada nas 5ª/6ª) criou `EstadoServicos` como estado em memória nunca lido do SQLite, mas sem reconstruí-lo na inicialização como já era feito para `EstadoDebounce` — uma inconsistência interna ao refinamento anterior, não um assunto novo.

| # | Severidade | Achado | Resposta |
|---|---|---|---|
| 1 | HIGH | `EstadoServicos` (seção 5.1, introduzido na 6ª rodada) começa vazio (`SemDados` para todo `ServicoId`) a cada reinício do Núcleo, diferente de `EstadoDebounce` na mesma seção, que já é reconstruído na inicialização a partir do SQLite. Um Serviço_Monitorado que se recupera enquanto o Núcleo está fora do ar faz o primeiro `ResultadoColeta` pós-reinício casar com `(Ok(Operacional), SemDados)` em `classificar`, que devolve `None`: nenhum Evento `recuperacao_servico`, `Alerta` nunca resolvido, ícone do Modo_Bordo preso na pior Severidade — quebra silenciosa do Requisito 2.2/2.3/6.5 em qualquer reinício (rotineiro com `Restart=on-failure`, seção 11) que coincida com uma recuperação real | **Endereçado, pelo fix sugerido na revisão (opção B: reconstrução a partir de `eventos`, não de `estado_servico`).** Seção 5.1 ganhou um novo parágrafo, "Reconstrução de `EstadoServicos` na inicialização", no mesmo ponto (bootstrap do Motor_Eventos) e com o mesmo espírito de garantia já dado a `EstadoDebounce`. A fonte escolhida é `eventos` (não `estado_servico`, que não tem caminho de escrita documentado em nenhuma outra parte deste design — confirmei a ausência antes de decidir): para cada Serviço_Monitorado cadastrado, `SELECT tipo_evento FROM eventos WHERE servico_id = ? ORDER BY ocorrido_em DESC LIMIT 1` (apoiado por `idx_eventos_busca`), traduzindo o `tipo_evento` da linha mais recente para a variante de `UltimoResultadoConhecido` correspondente (`'falha_coleta'` → `UltimaFalhaColeta`; `'recuperacao_coleta'`/`'recuperacao_servico'` → `UltimoSucesso(Operacional)`; `'queda_servico'` → `UltimoSucesso(ComProblema)`, variante escolhida arbitrariamente porque `classificar` trata `ComProblema`/`Indisponivel` de forma idêntica em todos os seus braços; nenhuma linha → `SemDados` implícito). O comentário acima do `enum UltimoResultadoConhecido` e a frase posterior ("nunca uma leitura de SQLite") foram ajustados para ressalvar essa única leitura de inicialização, preservando a propriedade "sem I/O" de `classificar`/`processar_evento` durante a operação normal (seção 5.4). Nenhuma outra seção foi tocada: a estrutura de serialização (canal único/consumidor único), a assinatura de `classificar` e as tabelas `integracoes_habilitadas`/`config_tipo_evento`/`NotificacaoParams`/o catálogo de `treinar_palavra_chave` permanecem exatamente como nas rodadas 4–6. |

## 24. Respostas à revisão — oitava rodada (`design-gate.json`/`design-review.md`)

A 8ª rodada não levantou nenhum achado HIGH e confirmou a correção da 7ª rodada (reconstrução de `EstadoServicos` a partir de `eventos`) como estruturalmente correta — os 4 achados abaixo são de redação/consistência do texto já existente, sem mudança de comportamento do sistema.

| # | Severidade | Achado | Resposta |
|---|---|---|---|
| 1 | MEDIUM | A reconstrução de `EstadoServicos` no restart (seção 5.1, corrigida na 7ª rodada) não tinha "caso de borda" simétrico ao de `EstadoDebounce` (seção 14) nem teste nomeado dedicado (seção 15), apesar de cobrir exatamente o mesmo tipo de cenário | **Endereçado, pelo fix sugerido na revisão.** Seção 14 ganhou a entrada "Reinicialização do Núcleo coincidindo com a recuperação de um Serviço_Monitorado", simétrica à entrada já existente para `EstadoDebounce`. Seção 15 (linha "Persistência") ganhou o teste de integração nomeado `reconstrucao_estado_servicos_detecta_recuperacao_apos_restart`: semeia um SQLite temporário com o último Evento `'queda_servico'` para um `servico_id`, inicializa o Motor_Eventos (exercitando a reconstrução), alimenta um `ResultadoColeta` de sucesso e falha se o resultado classificado não for `'recuperacao_servico'` (nunca `None`). |
| 2 | NIT | `idx_eventos_busca` (seção 9.2) era citado como suporte da consulta de reconstrução de `EstadoServicos` (seção 5.1), mas esse índice é `(servico_id, tipo_evento, severidade, ocorrido_em)` e não sustenta ordenação por `ocorrido_em` para um `servico_id` fixo — resultado continua correto, só a afirmação de suporte de índice era imprecisa | **Endereçado, pela segunda opção sugerida na revisão (criar e citar o índice correto, em vez de só remover a afirmação).** Seção 9.2 ganhou `CREATE INDEX idx_eventos_servico_recente ON eventos(servico_id, ocorrido_em DESC);`, com comentário explicando por que `idx_eventos_busca` não serve a essa consulta. A referência na seção 5.1 foi corrigida para citar `idx_eventos_servico_recente` em vez de `idx_eventos_busca`, com a mesma justificativa resumida no texto. |
| 3 | NIT | O comentário do campo `app_icon` em `NotificacaoParams` (seção 7) listava "informativo/relevante/critico" como variantes alcançáveis, mas o gate `ALERTAVEL` (seção 5.2) já impede qualquer Evento Informativo de chegar a gerar notificação — `informativo` nunca ocorre numa chamada `Notify` real | **Endereçado, exatamente pelo fix sugerido na revisão.** Comentário do campo `app_icon` corrigido para "relevante/critico (Informativo nunca chega ao NotificationSink — gate ALERTAVEL, seção 5.2, já bloqueia a notificação antes)". |
| 4 | NIT | A lista de contribuintes de custo de CPU do polling (seção 10) não mencionava a consulta a `integracoes_habilitadas` antes de cada despacho de verificação, decidida na seção 7 (correção do Achado 2 da 4ª rodada) | **Endereçado, exatamente pelo fix sugerido na revisão.** Seção 10 ganhou o bullet "Verificação de Integração habilitada: uma leitura de `integracoes_habilitadas` por chave primária, antes de cada despacho (seção 7) — mesma ordem de grandeza de uma leitura `/proc`, dentro da margem já coberta pela estimativa bem abaixo de 1%", na mesma lista das demais mitigações de custo (Coletor de processo/systemd/HTTP, Agendamento). |

Nenhuma das quatro correções altera o comportamento observável do sistema ou do Usuário — são, respectivamente: um caso de borda e um teste já cobertos pela arquitetura existente agora documentados explicitamente, a troca de qual índice SQLite é citado como suporte de uma consulta que já era executada da mesma forma, a correção de um comentário de código, e a documentação de um custo de CPU já pago desde a 4ª rodada. Nenhuma outra seção foi tocada.

## 25. Decisão posterior à oitava revisão — Opção B: um Alerta por episódio

Decisão de produto tomada com o Usuário depois da aprovação do `design-gate.json`. **Problema:** a combinação da classificação por poll (seção 5.1, `classificar` devolve `'queda_servico'` para toda coleta `ComProblema`/`Indisponivel`) com uma janela de debounce finita fazia um serviço que continua fora gerar um `Alerta` e uma notificação novos a cada `debounce_segundos` — um lembrete automático a cada 300 s, com fala repetida no caso Crítico, que nenhum requisito pede e que contradiz o Requisito 2 ("sem repetir avisos"). **Decisão (Opção B):** o que controla "posso notificar de novo?" deixa de ser a janela e passa a ser o **episódio aberto**; a janela controla **apenas a contagem**. Alternativas rejeitadas: classificar só na transição (perde o histórico das ocorrências repetidas) e lembrete periódico configurável (escopo novo, não pedido por nenhum requisito).

| Conceito | Antes | Com a Opção B |
|---|---|---|
| Janela de debounce | Controlava agrupamento **e** criação de novo Alerta | Controla **apenas** a contagem de ocorrências |
| Alerta aberto | Consequência da janela | Unidade principal de supressão (um por `(ServicoId, TipoEvento)`) |
| Novo Alerta | Criado quando a janela expirava | Criado apenas quando não existe Alerta aberto para o par (gate `EPISODIO`) |
| Recuperação | Resolvia o Alerta e limpava a janela | Resolve o episódio inteiro (único ponto que remove a entrada do mapa) |
| Serviço fora por horas | Notificava a cada 300 s | Notifica uma vez, até recuperar |

Mudanças aplicadas neste documento (as seções 17–24 permanecem como histórico, com a nomenclatura antiga):

1. **Seção 5.1:** `JanelaDebounce`/`EstadoDebounce` renomeados para `AlertaAberto`/`AlertasAbertos`, com os campos `alerta_id`, `contagem`, `inicio_contagem`, `fim_contagem` e `manifestado`. A entrada só sai do mapa na resolução; a reconstrução no bootstrap usa `SELECT * FROM alertas WHERE resolvido_em IS NULL` **sem** filtrar por janela expirada.
2. **Seção 5.2:** o gate `JAN` foi dividido em `EPISODIO` (existe Alerta aberto?) e `CONTAGEM` (ainda dentro da janela?); o ramo `REGISTRA` documenta que depois de `fim_contagem` o Evento só é registrado, com a contagem **congelada**; os nós `MANIF`/`ATUALIZA` e a manifestação tardia em `MARCAV` foram adicionados.
3. **Seção 5.2 (Req 7.4):** `manifestado` passa a significar "este Alerta já interrompeu o Usuário alguma vez?" — monotônico (`0 → 1`), podendo virar `1` tardiamente quando o Modo_Operação volta a permitir, no próximo Evento, sem criar outro Alerta.
4. **Seção 5.3:** o nó `LIMPA` encerra o episódio; a janela não governa mais a remoção da entrada.
5. **Seção 9.2:** novo índice único parcial `ux_alerta_aberto ON alertas(servico_id, tipo_evento) WHERE resolvido_em IS NULL`, garantindo no banco o invariante "no máximo um episódio aberto por par"; comentários de `fim_janela_debounce` e `manifestado` ajustados às novas semânticas.
6. **Seções 14 e 15:** novos casos de borda e testes para "serviço continua fora além da janela" e para a manifestação tardia.

Nenhum requisito foi alterado: os Requisitos 2.4/6.4 continuam sendo atendidos literalmente (agrupamento e atualização da contagem **dentro da janela**), e a contagem congelada ao fim da janela é a leitura mais estrita deles — ela não vira um contador de episódio inteiro.

## 26. Decisões posteriores: instalação, operação e retenção (Requisito 18)

Esta seção fecha as três lacunas apontadas no feedback ao plano: não havia tarefas de instalação/operação, o Requisito 7.5 não tinha caminho de TTS (resolvido na seção 8.4) e Q2 não tinha decisão (resolvida abaixo).

### 26.1 Instalação e operação

- **Unidade systemd de usuário:** `scripts/ciclops-core.service`, instalada em `~/.config/systemd/user/ciclops-core.service`, com `Type=simple`, `ExecStart=%h/.cargo/bin/ciclops-core`, `Restart=on-failure`, `RestartSec=5` e `WantedBy=default.target`. O Núcleo roda como serviço de usuário (não de sistema) porque precisa da sessão Wayland/KDE para D-Bus, notificações e tray (seção 8.3). O comando de recarga após atualização é `systemctl --user daemon-reload && systemctl --user restart ciclops-core`.
- **Scripts:** `scripts/instalar.sh` cria os diretórios `$XDG_DATA_HOME/ciclops` e `$XDG_CONFIG_HOME/ciclops`, instala a unidade, habilita com `systemctl --user enable --now ciclops-core` e imprime o comando `busctl` para testar `org.ciclops.Core.AbrirEntradaComando` (seção 8.3). `scripts/desinstalar.sh` para e desabilita o serviço, remove a unidade e **não** apaga o banco nem as notas (desinstalação preserva dados do Usuário).
- **README:** documenta pré-requisitos já verificados em requirements.md (Manjaro, Plasma/Wayland, Rust estável, `espeak-ng`), `cargo build --release`, instalação, primeiro Serviço_Monitorado (via binário `ciclops-seed` da tarefa 2.8 ou pelo Console, quando existir), associação do atalho do Plasma a `busctl --user call org.ciclops.Core /org/ciclops/Core org.ciclops.Core AbrirEntradaComando` (seção 8.3), troca de Modo_Operação e comandos de log (`journalctl --user -u ciclops-core -f`).
- **Smoke test:** após instalar a unidade num ambiente de teste com `XDG_RUNTIME_DIR` temporário, `systemctl --user is-active ciclops-core` devolve `active` e `busctl` recebe `AbrirEntradaComando` sem erro — a verificação automatizada cobre o arquivo de unidade e os scripts em modo "dry run" (sem mexer no serviço real da máquina de desenvolvimento).

### 26.2 Retenção do Registro_Eventos (Q2 → Requisito 18)

- **Configuração:** chave `retencao_eventos_dias` em `configuracoes` (seção 9.2), valor JSON numérico `90` semeado na migração; o Usuário pode alterar pelo mesmo mecanismo de configuração das demais chaves, sem reiniciar o Núcleo.
- **Job:** uma tarefa `tokio::spawn` de vida longa no bootstrap acorda uma vez por dia (com um primeiro disparo imediato apenas para fins de teste em SQLite temporário) e executa a compactação numa única transação:
  1. calcula o corte `ocorrido_em < agora - retencao_eventos_dias`;
  2. apaga `alertas` com `resolvido_em IS NOT NULL` cujo `evento_origem_id` esteja entre os Eventos antigos que serão removidos;
  3. apaga `eventos` antigos **exceto** os que têm linha em `notas.evento_id` ou que são `evento_origem_id` de um `alertas.resolvido_em IS NULL`;
  4. registra `tracing::info!` com a quantidade de Eventos e Alertas removidos.
- **Ordem da transação é load-bearing:** apagar Alertas resolvidos órfãos **antes** dos Eventos evita violar a FK `alertas.evento_origem_id → eventos.id`; apagar só os Alertas cujo Evento realmente será removido preserva o histórico de um Alerta resolvido cujo Evento originou uma nota ou ainda é necessário a outro Alerta aberto.
- **Independência da Política_Atenção (Requisito 16):** o job só escreve em `eventos`/`alertas` e não chama `processar_evento`, não altera `EstadoServicos`, `AlertasAbertos` nem emite efeitos (notificação/fala). Ele corre no mesmo consumidor serializado do Motor_Eventos ou em tarefa separada que só toca SQLite após aquele consumidor terminar a escrita corrente — nunca em paralelo com `processar_evento` sobre as mesmas tabelas.
- **Teste:** SQLite temporário semeado com Eventos antigos/recentes, um Evento antigo com nota, um Evento antigo que é origem de Alerta não resolvido e um Alerta resolvido antigo; após a compactação, só os Eventos antigos sem nota e sem Alerta aberto e o Alerta resolvido órfão desaparecem. Nenhum teste depende de relógio real: o corte é passado como parâmetro (`agora: DateTime`) para a função pura que monta o `DELETE`.
