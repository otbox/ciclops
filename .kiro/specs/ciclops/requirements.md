# Documento de Requisitos: Ciclops

## Introdução

Ciclops é uma inteligência de bordo para o computador pessoal do Usuário. Ciclops não é um personagem que comenta tudo no canto da tela: ele conhece o estado dos serviços, processos e tarefas que o Usuário decide monitorar, acompanha isso continuamente em segundo plano, e só interrompe o Usuário quando uma regra determinística de atenção decide que vale a pena. Ciclops aceita comandos e consultas em linguagem natural sobre o estado já observado, por texto e por voz, desde a primeira entrega.

A referência de comportamento e UX é o submarino Cyclops e o PDA do jogo Subnautica — como o sistema se porta, não como ele se chama ou se parece. Este documento não copia texto, nomes nem recursos visuais do jogo.

Ciclops tem duas superfícies de uma mesma inteligência:

- **Modo de Bordo**: presença discreta no sistema (ícone/indicador de estado no painel do KDE), ativação e resposta por voz com uma palavra-chave de wake word, notificações do sistema com gravidade e origem explícitas, comandos por atalho de teclado, texto e voz, e modos de operação explícitos (normal, concentração, silencioso).
- **Console Pessoal**: janela que o Usuário abre para aprofundar — visão geral do ambiente monitorado, gestão do que é monitorado, base de conhecimento pessoal, histórico de eventos pesquisável, chat contextual com um LLM, e tela de permissões e configurações.

O núcleo (daemon de segundo plano: coletores, motor de eventos, política de atenção, IPC) é escrito em Rust. Essa decisão já foi tomada pelo Usuário e não é reavaliada neste documento; os requisitos de desempenho decorrem dela.

Os requisitos usam o padrão EARS. As palavras-chave (WHEN, IF, THEN, THE, SHALL, WHILE, WHERE) permanecem em inglês, como o padrão exige. O restante do texto está em português.

## Ambiente verificado

As afirmações abaixo foram confirmadas nesta máquina durante a escrita deste documento, por comando direto (não por suposição), e fundamentam os critérios mensuráveis do Requisito 14 e a escolha de integrações do Requisito 8.

- **Sistema operacional**: Manjaro Linux (rolling), kernel `7.2.9-1-MANJARO`, arquitetura `x86_64` (`uname -a`, `/etc/os-release`).
- **Sessão gráfica**: Wayland confirmado (`XDG_SESSION_TYPE=wayland`, `WAYLAND_DISPLAY=wayland-0`); KDE Plasma confirmado (`XDG_CURRENT_DESKTOP=KDE`, `plasmashell 6.7.5`, pacote `plasma-workspace 6.7.5`, `qt6-base 6.11.2`). A variável `HYPRLAND_INSTANCE_SIGNATURE` está ausente, confirmando que o ambiente não é Hyprland — qualquer biblioteca de notificação ou de estado de sessão que assuma Hyprland não se aplica aqui.
- **Notificações de sistema**: o serviço de sessão `org.freedesktop.Notifications` está ativo, fornecido pelo processo `plasmashell` (`busctl --user list`). A introspecção (`busctl --user introspect org.freedesktop.Notifications /org/freedesktop/Notifications`) expõe os métodos `Notify`, `GetCapabilities`, `GetServerInformation`, `CloseNotification`, `Inhibit`/`UnInhibit`, e os sinais `ActionInvoked`, `NotificationClosed`, `NotificationReplied`, `ActivationToken`. Também estão ativos `org.freedesktop.impl.portal.desktop.plasmanotify` (backend do XDG Desktop Portal de notificações) e `org.kde.NotificationManager`. Ciclops tem pelo menos dois caminhos equivalentes e já confirmados para emitir notificações nesta sessão.
- **Rust/Cargo**: `rustc 1.98.1`, `cargo 1.98.1`, `rustup 1.29.1`, toolchain `stable-x86_64-unknown-linux-gnu` ativa e padrão, target `x86_64-unknown-linux-gnu` instalado (`rustc --version`, `cargo --version`, `rustup show`). Não há nada a instalar para começar o núcleo em Rust.
- **Demais ferramentas instaladas e versionadas**: Node `v20.20.2`, Python `3.14.7` (sistema) e Python `3.11.17` (gerenciado por `uv`, usado no ambiente de outro projeto — ver abaixo), Docker `29.8.2`, Git `2.56.0`, Go `go1.27.1`, OpenJDK `17.0.20.1`, GCC `16.2.1`, CMake `4.4.4`, `uv 0.12.23`, `pkg-config` para `dbus-1 1.16.2`. Todas as ferramentas de propósito geral citadas no briefing do projeto já estão presentes; nenhuma instalação de base falta.
- **Hardware**: 8 CPUs lógicas (`nproc`, `lscpu`). RAM total ≈ 11,47 GiB (`MemTotal: 12032440 kB`). No momento da verificação (`free -h`): 6,8 GiB usados, 3,5 GiB livres, 4,7 GiB "disponível" — na mesma ordem de grandeza da faixa relatada pelo Usuário (1,5 a 4,5 GiB livres em uso normal), o que confirma a pressão de memória da máquina e justifica os tetos do Requisito 14.
- **sherpa-onnx (referência de custo, de outro projeto, não reutilizado)**: encontrados em `~/.config/Capri/ears/sherpa-onnx-v1.13.8-linux-x64-shared` (83 MiB em disco) e o modelo `parakeet-tdt-0.6b-ultra-int8` (640 MiB em disco) no mesmo diretório. Existe também um ambiente virtual Python 3.11.17 em `~/CapriEars/venv`, gerenciado por `uv`, de outro projeto. Nenhum dos dois foi executado ou reaproveitado nesta investigação. O custo de carga citado no briefing (~1,1 GiB de RSS ao carregar o Parakeet via sherpa-onnx, medido anteriormente nesta mesma máquina em outro projeto) é adotado aqui como referência numérica para o teto de STT completo carregado (Requisito 14.3), sem nova medição, exatamente para não carregar o modelo de outro projeto só para medir.
- **O que falta instalar**: nada do ferramental de propósito geral. O que ainda não existe é específico do Ciclops — crate de wake word, binding de D-Bus/notificações, framework de UI do Console — e fica para a fase de design/implementação. O acesso de rede ao `crates.io` retornou HTTP 403 durante esta investigação (possível restrição desta sessão de sandbox); a cache local do índice do Cargo já existe em `~/.cargo/registry`, mas a instalação de crates novas deve ser revalidada no ambiente real de desenvolvimento antes do design assumir disponibilidade de rede irrestrita.

## Arquitetura conceitual (visão geral, não normativa)

O design detalha esta arquitetura; este documento só a descreve para dar contexto aos requisitos abaixo.

```
Sistema/serviços/ações do Usuário
  -> Coletores e integrações
  -> Estado_Ambiente (conhecido)
  -> Motor_Eventos (regras)
  -> Política_Atenção e Permissões
  -> ramifica em: Voz / Console_Pessoal / Ações
  -> Registro_Eventos (histórico, o "PDA"/log)
```

O LLM só participa em dois pontos, nunca na decisão de alertar: (a) interpretar pedidos em linguagem natural, de texto ou transcritos da voz (Requisitos 3 e 5); (b) explicar dados já coletados quando o Usuário pergunta "por que isso aconteceu" (Requisito 12). A decisão de avisar ou não é sempre do Motor_Eventos e da Política_Atenção, em Rust, sem rede e sem LLM (Requisito 16).

## Severidades e a Política de Atenção (visão geral)

| Severidade | Notificação visual | Resposta falada | Registro no log |
|---|---|---|---|
| Informativo | Não | Não | Sempre |
| Relevante | Sim | Não | Sempre |
| Crítico | Sim | Sim, se voz habilitada | Sempre |

Um Evento Repetido dentro da janela de debounce atualiza o Alerta já emitido em vez de gerar um novo. Um Evento Resolvido só gera Alerta de recuperação se o problema original gerou Alerta ao Usuário. O detalhamento normativo está no Requisito 6.

## Premissas adotadas

As premissas abaixo foram necessárias para escrever critérios de aceite mensuráveis onde o briefing não fixou um número ou um comportamento de borda. O Usuário deve confirmá-las ou ajustá-las; os requisitos que dependem de uma premissa citam o identificador entre parênteses.

| ID | Tema | Premissa adotada |
|----|------|------------------|
| P1 | Alcance da monitoria | Nesta versão, Ciclops monitora somente a máquina local onde ele roda (esta mesma máquina verificada). Múltiplas máquinas são fase futura (ver Fora de escopo). |
| P2 | O que é um Serviço_Monitorado | Um Serviço_Monitorado é um processo do sistema, um serviço systemd (de sistema ou de usuário) ou uma verificação HTTP, configurado pelo Usuário com um intervalo de verificação próprio. |
| P3 | Modo Concentração | Além do que o Requisito 6 já silencia por padrão (Informativo nunca interrompe), o Modo Concentração também silencia a notificação visual e a resposta falada de Eventos Relevantes, mantendo-os só no log; Eventos Críticos continuam notificando. Sem essa premissa, Concentração não teria efeito observável diferente do Normal. |
| P4 | Modo Silencioso | Silencia toda notificação visual e toda resposta falada de Eventos Informativos e Relevantes; mantém notificação visual e resposta falada de Eventos Críticos, conforme o texto literal do briefing ("silencia tudo exceto crítico"). |
| P5 | Resposta a pergunta explícita do Usuário | Uma pergunta feita diretamente pelo Usuário (texto, atalho ou voz) sempre recebe ao menos uma resposta em texto no Console ou no Modo de Bordo, em qualquer Modo de Operação; a entrega falada dessa resposta segue a mesma supressão por severidade que vale para os demais Eventos. |
| P6 | Debounce padrão da regra Repetido | Janela padrão de 300 segundos (5 minutos), agrupando por (Serviço_Monitorado, tipo de Evento); configurável por tipo de Evento (Requisito 6.6). |
| P7 | Tempo de ociosidade do STT | 120 segundos sem novo Comando_Voz antes de descarregar o STT da memória; configurável. |
| P8 | Teto de RSS em repouso, sem voz | 25 MiB para o processo principal do Núcleo sem Motor_WakeWord e sem STT carregados. |
| P9 | Teto de RSS em repouso, com Motor_WakeWord ativo | 150 MiB para o processo principal do Núcleo com o motor de wake word carregado e sem STT. |
| P10 | Teto de RSS com STT completo carregado | 1536 MiB (1,5 GiB), com margem sobre a referência medida nesta máquina de ~1,1 GiB de RSS para o modelo Parakeet via sherpa-onnx em outro projeto (ver Ambiente verificado). |
| P11 | Teto de CPU médio em repouso com voz ativa | 2% de uso médio de CPU do processo principal, medido em janela de 10 minutos, nesta máquina de referência de 8 núcleos. |
| P12 | Tempo de resposta da wake word | Até 300 ms (p95) entre o fim do áudio da palavra-chave e a abertura da janela de escuta do comando. |
| P13 | Carga de referência de Coletores | Até 50 Serviços_Monitorados cadastrados simultaneamente, com intervalo de verificação padrão de 10 segundos, configurável por Serviço_Monitorado. |
| P14 | Provedor do LLM do chat contextual | A escolha do provedor (local ou remoto) é decisão de design; este documento só exige que a ausência dele não afete o Motor_Eventos (Requisito 12.4, Requisito 16.2). |
| P15 | Stack de UI do Console | Pode ser diferente de Rust (decisão de design); este documento só exige que o processo de UI não continue pesado com a janela fechada (Requisito 14.7). |
| P16 | Janela de medição de "repouso" nos testes de desempenho | 10 minutos contínuos sem Evento novo e sem Comando_Voz. |
| P17 | Máquina de referência para os tetos numéricos | A máquina verificada neste documento (Manjaro Linux x86_64, 8 núcleos, ~11,47 GiB de RAM, KDE Plasma 6.7.5 sobre Wayland). Os tetos podem precisar de revisão em hardware mais limitado. |
| P18 | Nome e idioma da palavra-chave | A definir no design; este documento trata a Palavra_Chave como configurável, sem fixar a palavra nem o idioma do reconhecimento. |

## Riscos

- **R-1, privacidade da captação contínua de áudio.** O Motor_WakeWord escuta continuamente para detectar a Palavra_Chave (Requisito 15.1). Esse áudio deve ser processado só localmente e nunca enviado a rede; um vazamento de design aqui comprometeria a confiança do Usuário no produto inteiro.
- **R-2, falsos positivos/negativos de wake word.** Um motor de wake word muito sensível aciona o STT sem necessidade (gasta o orçamento de memória do Requisito 14.3 à toa); um motor pouco sensível ignora chamadas reais do Usuário. O Requisito 5 e o Requisito 14 exigem medição explícita da taxa de acionamento e do tempo de resposta para controlar esse risco no design.
- **R-3, dependência da API de notificação do KDE/Wayland.** `org.freedesktop.Notifications`, o portal XDG e `org.kde.NotificationManager` estão confirmados nesta versão do Plasma (Requisito 8.2), mas uma mudança de versão do Plasma pode alterar nomes de interface ou comportamento. O design deve isolar essa chamada detrás de uma interface própria do Coletor de notificações.
- **R-4, custo de CPU proporcional ao número de Serviços_Monitorados.** Cada Serviço_Monitorado cadastrado pelo Usuário (Requisito 10) consome CPU na sua verificação periódica; sem limite, o teto do Requisito 14.4 pode ser violado só por excesso de cadastro. O design deve medir o custo sob a carga de referência de P13.
- **R-5, STT não descarregar quando deveria.** Se o temporizador de ociosidade (P7) falhar, o processo fica preso no teto de 1,5 GiB (Requisito 14.3) indefinidamente, violando o requisito central de baixo consumo. O Requisito 14.6 e o Requisito 14.8 exigem teste automatizado desse caminho.

## Fora de escopo (versão 1, fase futura)

- Avatar, personagem visual ou rosto animado de qualquer tipo (o Modo de Bordo é um ícone/indicador, Requisito 17.1).
- Automações complexas do tipo "blueprints" (regras encadeadas definidas visualmente pelo Usuário).
- Monitoramento de múltiplas máquinas (Ciclops cobre só a máquina local nesta versão, P1).
- Resposta falada com voz expressiva ou TTS de alta qualidade. Um TTS básico (robótico, inteligível, sem entonação elaborada) pode ser citado como fase futura próxima, mas não é detalhado neste documento nem faz parte dos critérios do Requisito 14 ou 15.

## Prioridade do MVP (ordem fixa)

A ordem abaixo é a ordem de entrega, não uma lista reordenável pelo time de implementação:

1. Ao iniciar, verificar os Serviços_Monitorados configurados e apresentar um resumo honesto do estado, nunca "tudo operacional" sem checagem real (Requisito 1).
2. Detectar queda e recuperação de um Serviço_Monitorado, sem repetir avisos, aplicando a Política_Atenção (Requisito 2, apoiado no Requisito 6).
3. Responder "qual é o estado do ambiente?" por texto, usando só dados já coletados, sem inventar (Requisito 3).
4. Console com histórico de Eventos, detalhes de cada Evento e o Coletor de origem (Requisito 4).
5. Wake word funcional: a Palavra_Chave ativa a escuta, o Comando_Voz é transcrito e tratado como entrada de texto no mesmo pipeline do item 3; a resposta é sempre em texto e, quando a voz estiver habilitada e o Modo_Operação permitir, também falada com a mesma supressão por Severidade (Requisito 5, apoiado no Requisito 15 e no Requisito 7.5).

## Glossário

- **Núcleo**: processo de segundo plano escrito em Rust que executa os Coletores, o Motor_Eventos, a Política_Atenção e o IPC com as demais superfícies do Ciclops.
- **Coletor**: componente que observa um Serviço_Monitorado ou integração e reporta seu estado ao Núcleo.
- **Evento**: fato observado por um Coletor e registrado pelo Motor_Eventos (por exemplo, uma transição de estado de um Serviço_Monitorado).
- **Estado_Ambiente**: conjunto de dados conhecidos no momento sobre os Serviços_Monitorados, construído a partir dos Eventos coletados.
- **Serviço_Monitorado**: processo, serviço systemd ou verificação HTTP que o Usuário decidiu acompanhar (P2).
- **Motor_Eventos**: componente do Núcleo que recebe relatos dos Coletores, registra Eventos e aplica a Política_Atenção.
- **Política_Atenção**: conjunto das 5 regras determinísticas (Informativo, Relevante, Crítico, Repetido, Resolvido) que decidem se e como um Evento gera um Alerta (Requisito 6).
- **Severidade**: classificação de um Evento como Informativo, Relevante ou Crítico.
- **Alerta**: manifestação de um Evento ao Usuário (notificação visual e/ou Resposta_Falada), decidida pela Política_Atenção.
- **Debounce**: agrupamento de Eventos repetidos do mesmo tipo e origem dentro de uma janela de tempo configurada, para não gerar um Alerta por ocorrência.
- **Modo_Operação**: Normal, Concentração ou Silencioso; controla quanto de supressão adicional a Política_Atenção aplica (Requisito 7).
- **Modo_Bordo**: superfície discreta do Ciclops no sistema (ícone/indicador, voz, notificações, atalho).
- **Console_Pessoal**: janela que o Usuário abre para visão geral, gestão do monitorado, histórico, notas e chat.
- **Motor_WakeWord**: componente sempre ativo (quando a voz está habilitada) que escuta o áudio localmente em busca da Palavra_Chave.
- **Palavra_Chave**: wake word configurada pelo Usuário para acionar a escuta de um comando.
- **Janela_Escuta**: período em que o Núcleo captura o áudio do Comando_Voz após detectar a Palavra_Chave.
- **STT**: motor de transcrição de voz para texto (speech-to-text), carregado sob demanda.
- **Comando_Voz**: áudio capturado na Janela_Escuta, depois de transcrito pelo STT.
- **Resposta_Falada**: saída de voz do Ciclops (TTS básico), sujeita à Política_Atenção e ao Modo_Operação.
- **Registro_Eventos**: histórico pesquisável de Eventos, comandos e resultados, exibido no Console_Pessoal; é o "PDA"/log do Ciclops.
- **Chat_Contextual**: conversa no Console_Pessoal com um LLM que tem acesso de leitura ao Estado_Ambiente e ao Registro_Eventos.
- **Integração**: ponto de extensão do Núcleo que fornece um ou mais Coletores.
- **IPC**: mecanismo de comunicação entre o Núcleo e as demais superfícies (Modo_Bordo, Console_Pessoal).

## Requisitos

### Requisito 1: Verificação honesta do ambiente ao iniciar

**User Story:** Como Usuário, quero que o Ciclops verifique de fato os Serviços_Monitorados configurados logo que inicia, para saber o estado real do meu ambiente sem confiar em uma suposição.

#### Critérios de Aceitação

1. WHEN o Núcleo inicia, THE Núcleo SHALL executar a verificação configurada de cada Serviço_Monitorado cadastrado antes de apresentar qualquer resumo de estado ao Usuário.
2. WHILE a verificação inicial de um Serviço_Monitorado ainda não terminou, THE Núcleo SHALL apresentar o estado desse Serviço_Monitorado como "verificando", e nunca como "operacional".
3. IF a verificação de um Serviço_Monitorado falhar (erro de coleta, tempo esgotado ou Coletor indisponível), THEN THE Núcleo SHALL apresentar o estado desse Serviço_Monitorado como "falha ao verificar", com o motivo retornado pelo Coletor, e nunca como "operacional".
4. WHEN todos os Serviços_Monitorados concluem a verificação inicial, THE Núcleo SHALL apresentar um resumo com o estado individual de cada um (operacional, com problema ou falha ao verificar) e a hora da verificação, em até 5 segundos após a conclusão da última verificação, para até 50 Serviços_Monitorados cadastrados (P13).
5. THE Núcleo SHALL NOT apresentar a frase "tudo operacional" nem equivalente enquanto houver ao menos um Serviço_Monitorado em estado "verificando" ou "falha ao verificar".

### Requisito 2: Detecção de queda e recuperação sem avisos repetidos

**User Story:** Como Usuário, quero ser avisado quando um Serviço_Monitorado cai e quando ele volta, sem receber o mesmo aviso repetidas vezes, para confiar nos alertas sem precisar filtrá-los eu mesmo.

#### Critérios de Aceitação

1. WHEN o Coletor de um Serviço_Monitorado reporta uma transição de operacional para com problema ou indisponível, THE Motor_Eventos SHALL registrar um Evento de queda e aplicar a Política_Atenção (Requisito 6) para decidir a emissão de Alerta.
2. WHEN o Coletor de um Serviço_Monitorado reporta uma transição de com problema ou indisponível para operacional, THE Motor_Eventos SHALL registrar um Evento de recuperação.
3. THE Motor_Eventos SHALL emitir Alerta de recuperação de um Serviço_Monitorado somente se o Usuário recebeu Alerta do Evento de queda correspondente (regra Resolvido, Requisito 6.5); caso contrário, THE Motor_Eventos SHALL apenas registrar a recuperação no Registro_Eventos, sem Alerta.
4. IF o Coletor de um mesmo Serviço_Monitorado reporta novas ocorrências do mesmo tipo de queda dentro da janela de debounce configurada (padrão 300 segundos, P6), THEN THE Motor_Eventos SHALL agrupar essas ocorrências no Alerta já emitido, atualizando a contagem exibida, sem emitir um novo Alerta.
5. THE Núcleo SHALL avaliar os critérios 1 a 4 por regra determinística local, sem depender de rede nem de LLM.

### Requisito 3: Consulta em linguagem natural por texto sobre o estado

**User Story:** Como Usuário, quero perguntar em linguagem natural, por texto, qual é o estado do meu ambiente, para obter uma resposta baseada só no que o Ciclops já observou.

#### Critérios de Aceitação

1. WHEN o Usuário envia uma pergunta por texto sobre o estado do ambiente, THE Núcleo SHALL responder usando somente o Estado_Ambiente já coletado pelos Coletores, sem inventar informação não observada.
2. IF a pergunta do Usuário se refere a um Serviço_Monitorado ou dado que o Núcleo não tem registrado, THEN THE Núcleo SHALL responder informando que não tem esse dado, e SHALL NOT apresentar um estado inferido como se fosse observado.
3. WHEN o Núcleo responde a uma pergunta sobre o estado do ambiente, THE Núcleo SHALL incluir a hora da última verificação de cada Serviço_Monitorado citado na resposta.
4. THE Núcleo SHALL usar um LLM somente para interpretar a pergunta em linguagem natural e formular a resposta a partir do Estado_Ambiente já coletado, e SHALL NOT usar o LLM para decidir se um Evento deveria ter gerado Alerta.

### Requisito 4: Console - histórico de eventos

**User Story:** Como Usuário, quero abrir o Console e ver o histórico de eventos com os detalhes de cada um, para investigar o que aconteceu e qual Coletor gerou cada Evento.

#### Critérios de Aceitação

1. THE Console_Pessoal SHALL exibir o Registro_Eventos com, para cada Evento, o Serviço_Monitorado ou origem, o Coletor que o gerou, o tipo de Evento, a Severidade atribuída, a hora em que ocorreu e se gerou Alerta.
2. THE Console_Pessoal SHALL permitir buscar o Registro_Eventos por Serviço_Monitorado, por tipo de Evento, por Severidade e por intervalo de tempo.
3. WHEN o Usuário seleciona um Evento no Registro_Eventos, THE Console_Pessoal SHALL exibir os detalhes completos desse Evento, incluindo os dados brutos reportados pelo Coletor de origem.
4. THE Núcleo SHALL registrar todo Evento no Registro_Eventos, incluindo os Eventos classificados como Informativo que por isso não geraram Alerta (Requisito 6.1).

### Requisito 5: Wake word e captura/transcrição do comando de voz

**User Story:** Como Usuário, quero dizer a Palavra_Chave e falar um comando, para que o Ciclops trate esse comando como uma entrada de texto no mesmo pipeline de consulta.

#### Critérios de Aceitação

1. WHILE a entrada por voz está habilitada (Requisito 13.4), THE Motor_WakeWord SHALL permanecer ativo, escutando continuamente em busca da Palavra_Chave, sem exigir o STT carregado.
2. WHEN o Motor_WakeWord detecta a Palavra_Chave, THE Núcleo SHALL abrir uma Janela_Escuta para capturar o Comando_Voz seguinte.
3. WHEN a Janela_Escuta captura o áudio do Comando_Voz, THE Núcleo SHALL carregar o STT sob demanda, se ainda não estiver carregado, e transcrever o Comando_Voz.
4. WHEN a transcrição do Comando_Voz é concluída, THE Núcleo SHALL tratar o texto transcrito como uma entrada de texto no mesmo pipeline do Requisito 3, e SHALL apresentar a resposta ao menos em texto no Console_Pessoal ou no Modo_Bordo.
5. IF nenhum Comando_Voz é capturado dentro do tempo configurado após a detecção da Palavra_Chave (padrão 8 segundos), THEN THE Núcleo SHALL encerrar a Janela_Escuta sem acionar o STT e SHALL registrar um Evento Informativo de tempo esgotado.
6. WHILE o STT permanece sem novo Comando_Voz por mais que o tempo de ociosidade configurado (padrão 120 segundos, P7), THE Núcleo SHALL descarregar o STT da memória.

### Requisito 6: Política de atenção (regras determinísticas)

**User Story:** Como Usuário, quero que o Ciclops decida sozinho, com regras claras e sem rede nem LLM, quando um Evento deve me interromper, para não ser inundado de avisos nem perder um aviso importante.

#### Critérios de Aceitação

1. (Informativo) WHEN um Evento é classificado como Informativo, THE Motor_Eventos SHALL registrá-lo no Registro_Eventos e SHALL NOT emitir notificação visual nem Resposta_Falada para esse Evento.
2. (Relevante) WHEN um Evento é classificado como Relevante, THE Motor_Eventos SHALL emitir uma notificação visual do sistema com a gravidade e a origem do Evento, e SHALL NOT emitir Resposta_Falada para esse Evento.
3. (Crítico) WHEN um Evento é classificado como Crítico, THE Motor_Eventos SHALL emitir uma notificação visual do sistema e, IF a voz estiver habilitada (Requisito 13.4), THEN THE Motor_Eventos SHALL emitir também uma Resposta_Falada, independentemente do Modo_Operação.
4. (Repetido) IF dois ou mais Eventos do mesmo Serviço_Monitorado e do mesmo tipo ocorrem dentro da janela de debounce configurada para esse tipo de Evento (padrão 300 segundos, P6), THEN THE Motor_Eventos SHALL agrupar essas ocorrências em um único Alerta, atualizando a contagem exibida, e SHALL NOT emitir um novo Alerta para cada ocorrência dentro da janela.
5. (Resolvido) THE Motor_Eventos SHALL emitir Alerta de recuperação de um problema somente quando o Alerta do problema original foi emitido ao Usuário; IF o problema original não gerou Alerta, THEN THE Motor_Eventos SHALL registrar a recuperação apenas no Registro_Eventos, sem Alerta.
6. THE Console_Pessoal SHALL permitir configurar, por tipo de Evento, a Severidade atribuída, a janela de debounce em segundos e a regra de contagem, aplicando a mudança sem exigir reinício do Núcleo.
7. THE Núcleo SHALL avaliar os critérios 1 a 6 por regras determinísticas locais, sem chamar um LLM nem depender de conectividade de rede, produzindo o mesmo resultado de classificação para a mesma sequência de Eventos e configuração, de forma verificável por teste automatizado sem rede.

### Requisito 7: Modos de operação

**User Story:** Como Usuário, quero alternar entre os modos normal, concentração e silencioso, para controlar quanto o Ciclops pode me interromper em cada momento.

#### Critérios de Aceitação

1. WHILE o Modo_Operação é Normal, THE Núcleo SHALL aplicar a Política_Atenção (Requisito 6) sem nenhuma supressão adicional.
2. WHILE o Modo_Operação é Concentração, THE Núcleo SHALL suprimir a notificação visual e a Resposta_Falada dos Eventos classificados como Relevante, registrando-os apenas no Registro_Eventos, e SHALL manter a notificação visual e a Resposta_Falada dos Eventos classificados como Crítico (P3).
3. WHILE o Modo_Operação é Silencioso, THE Núcleo SHALL suprimir toda notificação visual e toda Resposta_Falada dos Eventos classificados como Informativo ou Relevante, e SHALL manter apenas a notificação visual e a Resposta_Falada dos Eventos classificados como Crítico (P4).
4. WHEN o Usuário troca o Modo_Operação, THE Núcleo SHALL aplicar o novo modo aos Eventos seguintes em até 1 segundo, sem reiniciar o Núcleo.
5. WHEN o Usuário faz uma pergunta explícita por texto, atalho ou voz (Requisitos 3, 5 e 9), THE Núcleo SHALL responder em texto no Console_Pessoal ou no Modo_Bordo independentemente do Modo_Operação; a entrega falada dessa resposta segue a mesma supressão por Severidade dos critérios 1 a 3 (P5).
6. THE Console_Pessoal e o Modo_Bordo SHALL exibir o Modo_Operação atual de forma visível sempre que consultados.

### Requisito 8: Notificações do sistema com gravidade e origem

**User Story:** Como Usuário, quero que cada notificação mostre a gravidade e de onde ela veio, para decidir rapidamente se preciso agir.

#### Critérios de Aceitação

1. WHEN o Núcleo emite uma notificação visual, THE Núcleo SHALL incluir nela a Severidade do Evento, o nome do Serviço_Monitorado ou origem, e o Coletor que gerou o Evento.
2. THE Núcleo SHALL emitir a notificação visual por meio do serviço de notificações da sessão (`org.freedesktop.Notifications`, confirmado ativo nesta máquina via `plasmashell`) ou do backend do XDG Desktop Portal de notificações (`org.freedesktop.impl.portal.desktop.plasmanotify`, também confirmado), sem exigir nenhuma dependência de Hyprland.
3. WHEN um Evento Crítico gera notificação visual, THE notificação SHALL permanecer visível até o Usuário dispensá-la ou até o Evento ser marcado como resolvido (Requisito 6.5), e SHALL NOT desaparecer só por tempo.

### Requisito 9: Entrada multi-canal de comandos (atalho, texto e voz)

**User Story:** Como Usuário, quero acionar o Ciclops por atalho de teclado, por texto ou por voz, para escolher o canal mais conveniente em cada momento.

#### Critérios de Aceitação

1. THE Modo_Bordo SHALL oferecer um atalho de teclado configurável que abre a entrada de comando por texto.
2. THE Console_Pessoal SHALL oferecer um campo de entrada de texto para comandos e consultas, tratado pelo mesmo pipeline do Requisito 3.
3. THE Núcleo SHALL tratar um comando recebido por atalho/texto e um Comando_Voz transcrito (Requisito 5) de forma equivalente a partir do momento em que ambos se tornam texto, sem caminho de decisão diferente entre os dois.
4. WHEN o Usuário aciona o atalho de teclado, THE Modo_Bordo SHALL exibir a entrada de comando em até 300 milissegundos.

### Requisito 10: Console - gestão do que é monitorado

**User Story:** Como Usuário, quero adicionar, remover e configurar os serviços e processos que o Ciclops observa, para manter a lista de Serviços_Monitorados de acordo com o que realmente me importa.

#### Critérios de Aceitação

1. THE Console_Pessoal SHALL permitir ao Usuário cadastrar um novo Serviço_Monitorado informando o tipo de verificação (processo, serviço systemd de sistema ou de usuário, ou requisição HTTP), o identificador ou endereço a verificar e o intervalo de verificação (P2).
2. THE Console_Pessoal SHALL permitir ao Usuário remover um Serviço_Monitorado cadastrado, SHALL interromper sua verificação periódica em até 10 segundos após a remoção, e SHALL preservar os Eventos já registrados desse Serviço_Monitorado no Registro_Eventos.
3. THE Console_Pessoal SHALL permitir ao Usuário alterar o intervalo de verificação, a Severidade padrão por tipo de Evento e a janela de debounce de um Serviço_Monitorado já cadastrado, aplicando a alteração às verificações seguintes sem reiniciar o Núcleo.
4. IF o Usuário tenta cadastrar um Serviço_Monitorado com identificador vazio, tipo de verificação inválido ou intervalo de verificação menor que 1 segundo, THEN THE Console_Pessoal SHALL recusar o cadastro, exibir o motivo da recusa e manter os dados digitados no formulário.
5. THE Console_Pessoal SHALL exibir, para cada Serviço_Monitorado cadastrado, o estado atual e a hora da última verificação, atualizados em até 5 segundos após cada nova verificação do Coletor correspondente.

### Requisito 11: Base de conhecimento pessoal

**User Story:** Como Usuário, quero anotar informações curtas sobre meus projetos e ligá-las a eventos ou arquivos, para lembrar o contexto quando revisitar um problema.

#### Critérios de Aceitação

1. THE Console_Pessoal SHALL permitir ao Usuário criar uma nota curta de texto associada a um Evento do Registro_Eventos, a um Serviço_Monitorado ou a um caminho de arquivo do sistema.
2. WHEN o Usuário visualiza um Evento, um Serviço_Monitorado ou um caminho de arquivo que tem nota associada, THE Console_Pessoal SHALL exibir essa nota junto à visualização.
3. THE Console_Pessoal SHALL permitir editar e excluir uma nota já criada, mantendo a associação original até que o Usuário a altere explicitamente.

### Requisito 12: Chat contextual com LLM

**User Story:** Como Usuário, quero conversar no Console com um LLM que conhece o estado já coletado, para entender por que algo aconteceu sem precisar garimpar o log manualmente.

#### Critérios de Aceitação

1. THE Console_Pessoal SHALL oferecer uma conversa de Chat_Contextual em que o LLM tem acesso de leitura ao Estado_Ambiente e ao Registro_Eventos já coletados pelo Núcleo.
2. WHEN o Usuário pergunta ao Chat_Contextual por que um Evento aconteceu, THE Console_Pessoal SHALL fornecer ao LLM os dados desse Evento e dos Eventos relacionados do Registro_Eventos como contexto, sem que o LLM precise reconsultar os Coletores diretamente.
3. THE Núcleo SHALL manter o Motor_Eventos e a Política_Atenção funcionando de forma idêntica estando o Chat_Contextual em uso ou não, de modo que o chat nunca seja uma etapa obrigatória do caminho de decisão de Alerta (Requisito 16.1).
4. IF o Chat_Contextual estiver indisponível (sem acesso ao provedor de LLM configurado, P14), THEN THE Núcleo SHALL continuar coletando, avaliando e alertando normalmente, e THE Console_Pessoal SHALL informar ao Usuário que o chat está indisponível, sem afetar o Modo_Bordo.

### Requisito 13: Permissões e configurações

**User Story:** Como Usuário, quero controlar o que cada integração pode fazer e o que cada tipo de Evento dispara, para decidir conscientemente onde a voz, a notificação e o log entram.

#### Critérios de Aceitação

1. THE Console_Pessoal SHALL exibir, para cada Coletor/Integração habilitada, as permissões concedidas a ela (por exemplo: ler estado de processo, executar comando de verificação, acessar rede).
2. THE Console_Pessoal SHALL permitir ao Usuário desabilitar um Coletor/Integração, interrompendo sua execução em até 10 segundos após a desabilitação.
3. THE Console_Pessoal SHALL permitir ao Usuário configurar, por tipo de Evento, se ele pode disparar Resposta_Falada, notificação visual, ou somente registro no Registro_Eventos, dentro dos limites já definidos pela Severidade do Evento (Requisito 6).
4. THE Console_Pessoal SHALL permitir ao Usuário desabilitar completamente a entrada por voz (Motor_WakeWord e STT), e, WHEN desabilitada, THE Núcleo SHALL encerrar o Motor_WakeWord e liberar os recursos de áudio associados em até 5 segundos.

### Requisito 14: Desempenho e consumo em segundo plano

**User Story:** Como Usuário, quero que o Ciclops use pouca memória e pouca CPU quando não há nada para fazer, para não notar sua presença no desempenho da máquina.

#### Critérios de Aceitação

1. WHILE o Núcleo está em repouso (nenhum Evento novo, sem Motor_WakeWord carregado, sem STT carregado) por 10 minutos contínuos (P16), THE Núcleo SHALL manter o uso de memória residente (RSS) do seu processo principal igual ou abaixo de 25 MiB (P8), medido por amostragem do RSS a cada 30 segundos.
2. WHILE o Núcleo está em repouso com o Motor_WakeWord ativo e sem STT carregado, por 10 minutos contínuos, THE Núcleo SHALL manter o RSS do seu processo principal (incluindo o Motor_WakeWord) igual ou abaixo de 150 MiB (P9), medido pela mesma amostragem do critério 1.
3. WHILE o STT está carregado para atender um Comando_Voz, THE Núcleo SHALL manter o RSS total do processo igual ou abaixo de 1536 MiB (P10, referência medida nesta máquina de ~1,1 GiB de RSS para um modelo Parakeet via sherpa-onnx em outro projeto, ver Ambiente verificado).
4. WHILE o Núcleo está em repouso com o Motor_WakeWord ativo e sem STT carregado, por 10 minutos contínuos, THE Núcleo SHALL manter o uso médio de CPU do seu processo principal igual ou abaixo de 2% (P11), medido como média de amostras de uso de CPU a cada 5 segundos nessa janela, na máquina de referência de 8 núcleos (P17).
5. WHEN o Motor_WakeWord detecta a Palavra_Chave, THE Núcleo SHALL abrir a Janela_Escuta (Requisito 5.2) em até 300 milissegundos (p95) após o fim do áudio da Palavra_Chave, medido pelo registro de tempo interno entre a detecção e a abertura da Janela_Escuta (P12).
6. WHEN não há novo Comando_Voz por mais que o tempo de ociosidade configurado (padrão 120 segundos, P7), THE Núcleo SHALL descarregar o STT da memória em até 10 segundos após esse limite, retornando o RSS do processo à faixa do critério 2.
7. THE processo de interface do Console_Pessoal SHALL NOT permanecer em execução consumindo CPU ou memória relevante quando a janela do Console_Pessoal está fechada.
8. THE suíte de testes de desempenho do Núcleo SHALL verificar os critérios 1 a 5 de forma automatizada, sem depender de rede nem de hardware diferente da referência declarada (P17), reportando falha quando qualquer teto for excedido.

### Requisito 15: Voz sempre disponível com STT sob demanda

**User Story:** Como Usuário, quero poder chamar o Ciclops pela Palavra_Chave em qualquer momento sem ele pesar enquanto espera, e só pagar o custo pesado da transcrição quando eu realmente falar um comando.

#### Critérios de Aceitação

1. THE Motor_WakeWord SHALL operar inteiramente em processamento local, sem enviar áudio a nenhum serviço de rede, para a detecção da Palavra_Chave.
2. THE Núcleo SHALL carregar o STT somente após a detecção da Palavra_Chave (Requisito 5.2) ou mediante acionamento explícito equivalente, e nunca de forma permanente em segundo plano.
3. THE STT utilizado para transcrever o Comando_Voz SHALL operar em processamento local nesta máquina, sem depender de serviço de transcrição em nuvem, de modo que o comando de voz funcione sem conectividade de rede.
4. THE voz (Motor_WakeWord e STT) SHALL ser um recurso do escopo inicial do Ciclops: a ausência de voz habilitada não impede nenhum dos demais requisitos deste documento, mas a presença de voz segue os Requisitos 5 e 14 desde a primeira entrega do MVP, e não como fase futura.
5. IF o Usuário desabilita a voz (Requisito 13.4), THEN THE Núcleo SHALL continuar aceitando comandos por texto (Requisitos 3 e 9) sem nenhuma perda de funcionalidade de consulta ao Estado_Ambiente.

### Requisito 16: Caminho de decisão de Alerta sem rede e sem LLM

**User Story:** Como Usuário, quero ter certeza de que a decisão de me avisar ou não nunca depende de uma rede ou de um LLM, para que o Ciclops continue confiável mesmo offline ou com o provedor de LLM fora do ar.

#### Critérios de Aceitação

1. THE pipeline Coletores → Estado_Ambiente → Motor_Eventos → Política_Atenção SHALL executar inteiramente no Núcleo em Rust, sem chamada de rede nem de LLM em nenhuma etapa entre a coleta de um dado e a decisão de emitir ou não um Alerta.
2. IF o provedor de LLM configurado para o Chat_Contextual (Requisito 12) estiver indisponível ou a máquina estiver sem acesso à rede, THEN THE Motor_Eventos e a Política_Atenção SHALL continuar operando sem nenhuma alteração de comportamento.
3. THE suíte de testes do Motor_Eventos e da Política_Atenção SHALL executar sem acesso à rede e sem nenhum LLM configurado, e SHALL cobrir as 5 regras do Requisito 6.

### Requisito 17: Modo de bordo - presença discreta sem personagem

**User Story:** Como Usuário, quero um indicador discreto no painel do KDE em vez de um personagem na tela, para ter presença sem distração visual.

#### Critérios de Aceitação

1. THE Modo_Bordo SHALL apresentar-se como um ícone/indicador de estado no painel do sistema KDE Plasma, e SHALL NOT exibir avatar, personagem ou rosto animado.
2. THE ícone do Modo_Bordo SHALL refletir visualmente a pior Severidade entre os Eventos ativos não resolvidos (Requisito 6.5) e o Modo_Operação atual.
3. WHEN o Usuário interage com o ícone do Modo_Bordo (clique ou atalho), THE Modo_Bordo SHALL exibir um resumo rápido do Estado_Ambiente e um atalho para abrir o Console_Pessoal, sem abrir o Console_Pessoal completo automaticamente.

### Requisito 18: Retenção e compactação do Registro_Eventos

**User Story:** Como Usuário, quero que o histórico não cresça sem limite, sem perder minhas notas nem os problemas que ainda estão ativos.

#### Critérios de Aceitação

1. THE Núcleo SHALL manter o Registro_Eventos por 90 dias por padrão, com o prazo persistido em `configuracoes` sob a chave `retencao_eventos_dias` e configurável sem reinício.
2. WHILE o Núcleo está ativo, THE Núcleo SHALL executar a compactação uma vez por dia, removendo os Eventos com `ocorrido_em` anterior a 90 dias, exceto os que possuem nota associada ou são `evento_origem_id` de um Alerta com `resolvido_em IS NULL`.
3. WHEN um Evento é removido pela compactação, THE Núcleo SHALL remover também os Alertas resolvidos cujo `evento_origem_id` aponta para ele; THE Núcleo SHALL NOT remover notas, Eventos com nota associada, nem Alertas não resolvidos.
4. THE compactação SHALL NOT alterar a Política_Atenção, o estado dos Serviços_Monitorados nem a decisão de emitir Alertas — ela atua somente sobre o Registro_Eventos e os Alertas resolvidos órfãos.
5. THE Núcleo SHALL registrar em log o número de Eventos e Alertas removidos a cada execução da compactação, para que a operação seja auditável.

## Perguntas e decisões em aberto

- **Q1. Nome e idioma da Palavra_Chave.** Qual palavra e qual idioma de reconhecimento (P18)? Afeta a escolha do motor de wake word no design.
- **Q2. Retenção do Registro_Eventos — RESOLVIDA (decisão posterior).** 90 dias, com compactação diária; Eventos com nota e Eventos origem de Alerta não resolvido são preservados. Critérios em "Requisito 18".
- **Q3. Provedor do Chat_Contextual.** LLM local (menor custo de rede, mas concorre por RAM/CPU com o restante do sistema) ou remoto (sem concorrência de recursos locais, mas depende de rede e de uma chave de API)? Decisão de design, registrada como P14.
- **Q4. Alcance inicial dos tipos de Serviço_Monitorado.** O MVP cobre processo, serviço systemd e HTTP (P2); contêineres Docker e verificações customizadas por script ficam para avaliação em versão posterior.
