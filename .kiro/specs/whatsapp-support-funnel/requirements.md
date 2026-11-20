# Documento de Requisitos: Funil de Atendimento pelo WhatsApp

## Introdução

O Funil de Atendimento transforma mensagens recebidas no Numero_WhatsApp em Atendimentos. Cada Atendimento aparece no Portal, uma interface web onde Operadores autenticados assumem, respondem e encerram os atendimentos. O Portal é uma aplicação web hospedada no servidor do usuário. As respostas dos Operadores seguem para o Cliente pelo WhatsApp. As mensagens seguintes do mesmo Cliente voltam para o Atendimento aberto.

Este documento descreve o funil em si. As funções do bot pessoal wh-bot (tarefas, lembretes, cardápio do RU e sincronização ICS) continuam ativas no mesmo Numero_WhatsApp. A convivência entre as duas partes está no Requisito 16. O conflito estava registrado como Q3 e Q4, ambas resolvidas.

Os requisitos usam o padrão EARS. As palavras-chave (WHEN, IF, THEN, THE, SHALL, WHILE, WHERE) permanecem em inglês, como o padrão exige. O restante do texto está em português.

## Premissas adotadas

As premissas abaixo são padrões escolhidos para permitir a escrita dos requisitos. O usuário deve confirmá-las ou alterá-las. Os requisitos que dependem de uma premissa citam o identificador entre parênteses.

| ID | Tema | Premissa adotada |
|----|------|------------------|
| P1 | Atendimento por Cliente | Um Cliente tem no máximo um Atendimento aberto. Uma nova Mensagem após o encerramento cria um novo Atendimento. |
| P2 | Atribuição | A atribuição é manual. O primeiro Operador que pede assume o Atendimento. Não há atribuição automática na versão 1. |
| P3 | Modelo de equipe | Todos os Operadores veem todos os Atendimentos abertos. Não há perfis de permissão diferentes, exceto o perfil Administrador, que cria e desativa logins. |
| P4 | Mídia na versão 1 | Cliente pode enviar documentos PDF e links; o Funil armazena o PDF e a URL. Imagem, áudio, vídeo e figurinha são registrados só pelo tipo, sem conteúdo. Operador responde somente com texto (P26). |
| P5 | Reabertura | Um Atendimento encerrado pode ser reaberto em até 24 horas após o encerramento. Assumido, a confirmar pelo usuário. |
| P6 | Encerramento na Fila | Qualquer Operador pode encerrar um Atendimento que ainda não foi assumido, por exemplo uma mensagem indevida. |
| P7 | Ritmo de envio | Intervalo mínimo de 3 segundos entre duas Mensagens de saída do mesmo Numero_WhatsApp. |
| P8 | Limite diário de envios (decidida pelo usuário) | Sem limite diário de Mensagens de saída. O volume é controlado pela operação humana dos Operadores. Ver P7 para o intervalo mínimo entre envios. |
| P9 | Tentativas de envio | Após uma falha de envio, o Funil tenta novamente até 3 vezes. |
| P10 | Retenção | Mensagens e Dados_Pessoais de um Atendimento encerrado são mantidos por 180 dias. A eliminação a pedido do Titular ocorre em até 15 dias corridos. |
| P11 | Sessão do Operador | A sessão do Operador expira após 30 minutos sem atividade. |
| P12 | Volume de referência | 100 Atendimentos novos por dia e 5 Operadores conectados ao mesmo tempo. |
| P13 | Recursos opcionais | Resposta automática e horário de expediente estão desabilitados e fora da versão 1 (ver Fora do escopo). |
| P14 | Confirmação de leitura | O status lida depende de o Cliente manter as confirmações de leitura ativas no WhatsApp. |
| P15 | Janela de inatividade | Um Atendimento aberto não é encerrado automaticamente por inatividade. |
| P16 | Tamanho da Mensagem de saída | Mínimo de 1 e máximo de 4.096 caracteres, contados após remover espaços no início e no fim (Requisitos 4.1 e 4.12). |
| P17 | Tempo sem confirmação de envio | 30 segundos. Um envio sem confirmação nesse prazo conta como tentativa recusada (Requisito 4.7). |
| P18 | Intervalo entre retentativas | Até 3 retentativas, com intervalo mínimo de 3 segundos antes da primeira repetição e intervalo crescente nas seguintes. Complementa P9, que fixa o número de tentativas (Requisito 4.7). |
| P19 | Faixas configuráveis | Intervalo entre envios de 3 a 3.600 segundos (Requisito 13.4). |
| P20 | Aviso_Privacidade | Enviado em até 60 segundos após a primeira Mensagem do Cliente. Em caso de falha de entrega, até 3 tentativas com intervalo de 5 minutos entre elas (Requisitos 14.1 e 14.7). |
| P21 | Repetição de exclusão | Exclusão que falha é repetida a cada 1 hora, por até 3 tentativas (Requisito 14.8). |
| P22 | Limite de texto automático | Não aplicável à versão 1 (funcionalidade fora do escopo). Mensagem de resposta automática ou de expediente com no máximo 1.000 caracteres (Requisito 9.6, preservado em Fora do escopo). |
| P23 | Desconexão persistente | Alerta de falha persistente após 300 segundos contínuos fora do estado conectada (Requisito 12.8). |
| P24 | Número compartilhado | Numero_WhatsApp compartilhado entre o funil e as funções comuns; uma única sessão de WhatsApp. |
| P25 | Natureza do Atendimento | Atendimentos são curtos e pontuais: cada solicitação tende a ser resolvida em uma única conversa. A regra de reabertura (P5) continua valendo como exceção, a confirmar. |
| P26 | Documentos PDF e links do Cliente | Resposta do usuário ao Q7. Cliente pode enviar PDF e links. O Funil recebe automaticamente, registra no Atendimento e mostra ao Operador no Portal, sem etapa manual. O conteúdo do PDF é mantido com as mesmas regras de retenção e acesso das Mensagens (P10, Requisito 14). Demais mídias do Cliente ficam só com o tipo. Operador responde somente com texto. |
| P27 | Tamanho máximo do PDF recebido | A definir na configuração; padrão de 16 MB, a confirmar. PDF acima do limite é registrado só pelo tipo (Requisito 8.4). |
| P28 | Administrador e proprietário do número | Administrador é o proprietário do número, assumido, a confirmar. |

## Riscos

- **R-1, bloqueio do Numero_WhatsApp (risco principal).** O Conector_WhatsApp usa a biblioteca Baileys, que acessa o protocolo do WhatsApp Web e não é uma API oficial. O usuário já aceitou esse risco. Um funil de atendimento, porém, envia e recebe mensagens de muitos números diferentes, e isso aumenta a chance de o WhatsApp bloquear a conta por padrão automatizado. Os requisitos R13 e R14 reduzem esse risco com o intervalo mínimo de 3 segundos entre envios (P7), com a pausa automática em caso de alerta de bloqueio (Requisito 13.7) e com o envio apenas em resposta. Não há limite diário (P8). O outro controle é o volume de envios, que a operação humana dos Operadores determina. Mesmo assim, o risco cresce com o volume de Clientes.
- **R-2, mensagens perdidas durante queda.** Se a Sessao_WhatsApp cair, o Funil não consegue receber mensagens enquanto estiver desconectado. Depende do WhatsApp reenviar essas mensagens após a reconexão. O requisito R12.5 exige o processamento do que chegar, mas o Funil não garante a entrega de mensagens que o WhatsApp não reenviar. Isso deve ser validado em teste real.
- **R-3, base legal não definida.** Sem base legal definida, o tratamento de Dados_Pessoais não pode ser justificado perante a LGPD (ver Q6).
- **R-4, conflito com o wh-bot.** O wh-bot hoje atende somente o número do dono para tarefas e lembretes, e outros números só consultam o cardápio do RU. O funil exige que muitos números sejam atendidos. Além disso, o wh-bot tem features em implementação (FEAT-001 a FEAT-003, ainda sem commit). Como o Numero_WhatsApp é compartilhado (Q3 e Q4 resolvidas), as duas partes usam a mesma conexão. O Requisito 16.4 exige uma única sessão para evitar disputa entre elas.

## Fora do escopo (versão 1)

- Envio de anexos pelo Operador ao Cliente (somente texto na versão 1).
- Recebimento de imagem, áudio, vídeo e figurinha com conteúdo (somente o tipo é registrado).
- Transcrição de áudio e análise automática de conteúdo.
- Relatórios gerenciais e indicadores de atendimento.
- Integrações com outros canais (Telegram, e-mail) e com sistemas de CRM.
- Suporte a mais de um Numero_WhatsApp no mesmo Funil.
- Resposta automática e horário de expediente. Estava no antigo Requisito 9 e saiu da versão 1 por decisão do usuário: "não vamos utilizar de qualquer resposta automatizada por enquanto". O texto abaixo é preservado para retomada futura, sem efeito na versão 1 (P13, P22).

### Texto preservado: resposta automática e horário de expediente (antigo Requisito 9)

**User Story:** Como Administrador, quero configurar uma resposta automática e um horário de expediente, para informar o Cliente quando não há Operador disponível. Este recurso está desabilitado por padrão (P13) e não se aplica à versão 1.

#### Critérios de Aceitação (preservados, não se aplicam à versão 1)

1. WHERE a resposta automática estiver habilitada, WHEN um Atendimento é criado a partir de uma Mensagem de texto de um Cliente (R1.1 ou R1.3), THE Funil SHALL enviar ao Cliente, uma única vez, a mensagem de confirmação configurada pelo Administrador, e nunca na reabertura de um Atendimento.
2. WHERE o horário de expediente estiver habilitado, WHEN o Conector_WhatsApp recebe uma Mensagem de texto de um Cliente com horário de recebimento fora do expediente configurado (critério 3 deste requisito), THE Funil SHALL enviar ao Cliente a mensagem de fora de expediente configurada pelo Administrador, no máximo uma vez por Atendimento. Mensagens descartadas pelo Requisito 1, critérios 5 e 6, não disparam este critério.
3. WHERE o horário de expediente estiver habilitado, THE Funil SHALL avaliar o horário configurado, definido por dia da semana com horário de início e horário de fim em horas e minutos, contra o horário de recebimento de cada Mensagem no fuso America/Sao_Paulo, independentemente do fuso do servidor, considerando dentro do expediente o horário igual ou posterior ao início e anterior ao fim.
4. WHERE a resposta automática ou a mensagem de fora de expediente estiver habilitada, THE Funil SHALL enviar cada uma dessas mensagens pelo Limitador_Envio, registrando-a como Mensagem de saída com Status_Entrega pendente na Fila_Saida, sujeita aos mesmos limites das demais Mensagens de saída: intervalo mínimo de 3 segundos (P7), até 3 tentativas (P9) e pausa por bloqueio (R13.7) (ver R-1).
5. THE Funil SHALL manter a resposta automática e o horário de expediente desabilitados até que o Administrador (perfil Administrador, que cria e desativa logins) os habilite no Portal (P13).
6. IF o Administrador salva uma configuração de resposta automática ou de horário de expediente com mensagem vazia, com mensagem de mais de 1.000 caracteres, com horário de início que não é anterior ao horário de fim, ou com horas fora do intervalo de 00:00 a 23:59, THEN THE Portal SHALL recusar o salvamento, exibir mensagem de erro indicando o campo inválido e manter a configuração anterior sem alteração.

## Glossário

- **Funil**: Sistema descrito neste documento. Recebe Mensagens pelo Conector_WhatsApp, cria e atualiza Atendimentos e envia ao Cliente as respostas dos Operadores.
- **Portal**: Interface web, acessada pelo navegador, onde Operadores veem a Fila e atendem os Atendimentos. É hospedada no servidor do usuário.
- **Conector_WhatsApp**: Componente do Funil que envia e recebe Mensagens pela Sessao_WhatsApp, usando a biblioteca Baileys.
- **Sessao_WhatsApp**: Conexão entre o Conector_WhatsApp e o WhatsApp. Possui três estados: conectada, desconectada e reconectando.
- **Numero_WhatsApp**: Número de telefone que o Funil usa para receber e enviar Mensagens. É compartilhado com as Funções comuns (Requisito 16).
- **Funções comuns**: Funções do bot pessoal wh-bot que continuam ativas no Numero_WhatsApp: comandos do cardápio RU, tarefas e lembretes do proprietário e sincronização ICS com Google Calendar e Google Tasks.
- **Cliente**: Pessoa que envia Mensagens ao Numero_WhatsApp. O Cliente não tem acesso ao Portal.
- **Operador**: Usuário autenticado no Portal que atende Atendimentos. É cadastrado e ativado pelo Administrador.
- **Administrador**: Único perfil de gestão do Portal na versão 1. Cria, ativa, desativa e redefine o login dos Operadores.
- **Operador responsável**: Operador ao qual um Atendimento está atribuído no momento.
- **Atendimento**: Registro que reúne as Mensagens trocadas com um Cliente em uma solicitação. Possui estado, Operador responsável e histórico de ações.
- **Fila**: Conjunto dos Atendimentos no estado Aguardando, ordenado do mais antigo para o mais recente.
- **Mensagem**: Conteúdo trocado em um Atendimento. Possui direção (entrada do Cliente ou saída do Operador), tipo, horário e, nas mensagens de saída, Status_Entrega.
- **Fila_Saida**: Lista persistente de Mensagens de saída aguardando envio ao Cliente.
- **Status_Entrega**: Situação de uma Mensagem de saída. Valores: pendente, enviada, entregue, lida e falhou.
- **Limitador_Envio**: Componente que controla o intervalo entre envios de Mensagens de saída e pausa os envios em caso de bloqueio da conta. Não aplica limite diário (P8).
- **Registro_Auditoria**: Conjunto de registros de ações feitas por Operadores ou pelo próprio Funil nos Atendimentos. Os registros não podem ser editados nem excluídos pelo Portal.
- **Dados_Pessoais**: Informações de pessoa natural identificada ou identificável, como o número de telefone e o conteúdo das Mensagens (LGPD).
- **Titular**: Pessoa natural a quem se referem os Dados_Pessoais. No funil, o Titular é o Cliente.
- **Periodo_Retencao**: Tempo máximo de guarda de Mensagens e Dados_Pessoais de um Atendimento encerrado (P10).
- **Aviso_Privacidade**: Mensagem automática enviada ao Cliente no primeiro contato. Informa a finalidade do tratamento, o canal para exercer direitos e o responsável pelo tratamento.

## Estados do Atendimento e transições

Um Atendimento está sempre em um dos quatro estados: **Aguardando**, **Em atendimento**, **Aguardando cliente** e **Encerrado**. A tabela abaixo define as únicas transições permitidas (requisito R5).

| Estado atual | Novo estado | Quem pode disparar | Gatilho |
|--------------|-------------|--------------------|---------|
| (sem Atendimento aberto) | Aguardando | Funil | Mensagem de Cliente sem Atendimento aberto |
| Aguardando | Em atendimento | Qualquer Operador | Operador assume o Atendimento (P2) |
| Em atendimento | Aguardando cliente | Funil | Mensagem de saída registrada pelo Operador responsável |
| Aguardando cliente | Em atendimento | Funil | Mensagem de Cliente recebida |
| Em atendimento | Aguardando | Operador responsável | Devolver à Fila |
| Aguardando cliente | Aguardando | Operador responsável | Devolver à Fila |
| Em atendimento | Em atendimento | Operador responsável | Transferir para outro Operador ativo |
| Aguardando cliente | Aguardando cliente | Operador responsável | Transferir para outro Operador ativo |
| Aguardando | Encerrado | Qualquer Operador | Encerrar (P6) |
| Em atendimento | Encerrado | Operador responsável | Encerrar |
| Aguardando cliente | Encerrado | Operador responsável | Encerrar |
| Encerrado | Aguardando | Qualquer Operador, em até 24 horas (P5) | Reabrir, sem outro Atendimento aberto do mesmo Cliente |

## Requisitos

### Requisito 1: Recebimento de mensagens do Cliente

**User Story:** Como Cliente, quero enviar uma mensagem ao Numero_WhatsApp, para que minha solicitação seja registrada e encaminhada a um Operador.

#### Critérios de Aceitação

1. WHEN o Conector_WhatsApp recebe uma Mensagem de texto de um Cliente, IF o Cliente não possui Atendimento não encerrado (Atendimento nos estados Aguardando, Em atendimento ou Aguardando cliente), THEN THE Funil SHALL criar um Atendimento no estado Aguardando e registrar a Mensagem nele.
2. WHEN o Conector_WhatsApp recebe uma Mensagem de texto de um Cliente, IF o Cliente possui um Atendimento não encerrado, THEN THE Funil SHALL registrar a Mensagem nesse Atendimento e não criar outro Atendimento.
3. WHEN o Conector_WhatsApp recebe uma Mensagem de texto de um Cliente, IF o último Atendimento do Cliente está no estado Encerrado e o Cliente não possui Atendimento não encerrado, THEN THE Funil SHALL criar um novo Atendimento no estado Aguardando e registrar a Mensagem nele (P1).
4. THE Funil SHALL manter, a qualquer momento, no máximo um Atendimento não encerrado para cada Cliente.
5. IF o Conector_WhatsApp recebe uma Mensagem cujo identificador atribuído pelo WhatsApp já está registrado no Funil, THEN THE Funil SHALL descartar a Mensagem duplicada, sem criar nova Mensagem, sem criar Atendimento e sem alterar a Mensagem ou o Atendimento já registrados.
6. IF o Conector_WhatsApp recebe uma Mensagem enviada por grupo, por lista de transmissão ou uma atualização de status, THEN THE Funil SHALL descartar o evento, sem criar Mensagem nem Atendimento.
7. WHEN o Funil cria um Atendimento, THE Funil SHALL incluir o Atendimento na Fila para atendimento por um Operador.

### Requisito 16: Roteamento de mensagens no Numero_WhatsApp compartilhado

*Número 16, o próximo livre. Fica logo após o Requisito 1 porque trata do mesmo recebimento de Mensagens.*

**User Story:** Como Administrador, quero que o Numero_WhatsApp continue servindo às funções pessoais e ao funil, para que um único número atenda os Clientes sem interromper as Funções comuns.

#### Critérios de Aceitação

1. WHEN o Conector_WhatsApp recebe uma Mensagem enviada pelo número do Administrador (o proprietário do bot, P28), THE Funil SHALL encaminhá-la às funções pessoais (tarefas, lembretes, sincronização), e não a um Atendimento.
2. WHEN o Conector_WhatsApp recebe um comando /ru de qualquer remetente, THE Funil SHALL deixá-lo para as funções comuns, sem criar, alterar ou registrar Atendimento, Mensagem nem Fila, e sem efeito sobre os estados do funil.
3. WHEN o Conector_WhatsApp recebe qualquer outra Mensagem de texto de um Cliente, THE Funil SHALL aplicar o Requisito 1.
4. THE Funil SHALL manter uma única sessão Baileys para o Numero_WhatsApp, usada por todas essas funções, de modo que nenhum componente abra uma segunda conexão ao mesmo número.

### Requisito 2: Fila e assunção de atendimentos

**User Story:** Como Operador, quero ver a Fila e assumir um Atendimento, para atender um Cliente sem que outro Operador faça o mesmo trabalho.

#### Critérios de Aceitação

1. WHEN um Atendimento passa ao estado Aguardando por criação, por reabertura (Requisito 7.4) ou por devolução à Fila (Requisito 6.3), THE Funil SHALL incluí-lo na Fila e registrar como data e hora de entrada o instante dessa mudança de estado, em UTC e com precisão de segundo.
2. THE Portal SHALL exibir a todo Operador autenticado a Fila, composta somente pelos Atendimentos em estado Aguardando, sem omitir nenhum Atendimento, mesmo com a carga de P12 (100 Atendimentos novos por dia), com o Atendimento de entrada mais antiga no topo, seguido pelos demais em ordem crescente de data e hora de entrada; em caso de empate, o Atendimento registrado primeiro no Funil fica acima (P3, P12).
3. WHEN um Operador autenticado e ativo pede para assumir um Atendimento em estado Aguardando, THE Funil SHALL atribuí-lo a esse Operador e alterar o estado para Em atendimento, em até 1 segundo após o pedido (P2).
4. IF dois Operadores pedem para assumir o mesmo Atendimento em estado Aguardando e os dois pedidos são enviados antes de qualquer resposta ser recebida, THEN THE Funil SHALL atribuir o Atendimento somente ao Operador do primeiro pedido processado, recusar o segundo pedido sem registrar uma segunda atribuição, informar ao segundo Operador, por mensagem de erro indicando que o Atendimento já foi assumido, e exibir o nome do Operador responsável, mantendo o estado Em atendimento.
5. IF um Operador pede para assumir um Atendimento que não está em estado Aguardando, THEN THE Funil SHALL recusar o pedido, manter o estado e a atribuição atuais, e exibir ao Operador, por mensagem de erro indicando a recusa, o estado atual do Atendimento e, quando houver, o nome do Operador responsável.
6. WHEN um Atendimento entra na Fila ou sai dela, THE Portal SHALL atualizar a Fila exibida a todos os Operadores autenticados em até 5 segundos.

### Requisito 3: Notificação de novos atendimentos

**User Story:** Como Operador, quero ser avisado quando chega um Atendimento, para responder ao Cliente sem demora.

#### Critérios de Aceitação

1. WHEN um Atendimento é incluído na Fila por criação ou reabertura (Requisitos 2.1 e 7.4), THE Portal SHALL exibir a cada Operador autenticado com sessão ativa no Portal (P11) um alerta visível que identifica o Atendimento pelo mesmo identificador exibido na Fila, em até 5 segundos após a inclusão (P12), alerta que permanece na tela até o Operador dispensá-lo ou o Atendimento sair da Fila.
2. THE Portal SHALL exibir a todo Operador autenticado o número de Atendimentos na Fila, incluindo 0 quando a Fila está vazia, e atualizar esse número em até 5 segundos após cada entrada ou saída de Atendimento da Fila (P3).
3. WHILE nenhum Operador está conectado (sem sessão ativa no Portal, P11), THE Funil SHALL manter cada Atendimento da Fila no estado Aguardando, sem Operador responsável, com sua data e hora de entrada, até que um Operador o assuma, sem encerrá-lo por inatividade (P15), inclusive após reinício do Funil.
4. WHEN um Operador inicia uma sessão no Portal, THE Portal SHALL exibir a esse Operador um alerta para cada Atendimento que está na Fila naquele momento, em até 5 segundos após o início da sessão, inclusive os Atendimentos que entraram na Fila enquanto ele não estava conectado (P2).

### Requisito 4: Resposta do Operador e entrega ao Cliente

**User Story:** Como Operador responsável, quero responder ao Cliente pelo Portal, para que a resposta chegue pelo WhatsApp e eu acompanhe a entrega.

#### Critérios de Aceitação

1. WHILE o Atendimento está em estado Em atendimento ou Aguardando cliente, WHEN o Operador responsável envia um texto de 1 a 4.096 caracteres (P4, Q7), THE Funil SHALL registrar a Mensagem de saída com Status_Entrega pendente e incluí-la ao fim da Fila_Saida.
2. WHEN uma Mensagem de saída é registrada, THE Portal SHALL exibir a Mensagem com Status_Entrega pendente no histórico do Atendimento para todos os Operadores autenticados que visualizam o Atendimento (P3), em até 1 segundo após o registro.
3. THE Funil SHALL enviar cada Mensagem da Fila_Saida pelo Numero_WhatsApp, por meio do Limitador_Envio (P7), somente ao número de telefone do Cliente do Atendimento ao qual a Mensagem pertence, e a nenhum outro número.
4. WHEN o Conector_WhatsApp confirma o envio ao WhatsApp, THE Funil SHALL alterar o Status_Entrega da Mensagem de pendente para enviada.
5. WHEN o WhatsApp confirma a entrega ao dispositivo do Cliente, THE Funil SHALL alterar o Status_Entrega da Mensagem para entregue.
6. WHEN o WhatsApp informa a leitura pelo Cliente, THE Funil SHALL alterar o Status_Entrega da Mensagem para lida, e nenhum outro evento define esse status (P14).
7. IF uma tentativa de envio de uma Mensagem é recusada pelo Conector_WhatsApp ou não recebe confirmação de envio em até 30 segundos, THEN THE Funil SHALL repetir o envio até 3 vezes (P9, R-1), com intervalo de no mínimo 3 segundos antes da primeira repetição (P7) e intervalo maior que o anterior a cada repetição seguinte; e, se a última repetição também falhar, THE Funil SHALL alterar o Status_Entrega da Mensagem para falhou e registrar o motivo da falha informado pelo Conector_WhatsApp.
8. WHILE o Atendimento está em estado Em atendimento ou Aguardando cliente, WHEN o Operador responsável pede o reenvio de uma Mensagem com Status_Entrega falhou, THE Funil SHALL alterar o Status_Entrega da Mensagem para pendente, reiniciar a contagem de tentativas e incluí-la ao fim da Fila_Saida.
9. IF um Operador que não é o Operador responsável (P2) tenta enviar uma Mensagem, ou o Atendimento não está em estado Em atendimento ou Aguardando cliente, THEN THE Funil SHALL recusar o envio, sem registrar a Mensagem nem incluí-la na Fila_Saida, e THE Portal SHALL exibir ao Operador um erro indicando que o envio foi recusado, mantendo o texto digitado no campo de resposta.
10. WHEN o Status_Entrega de uma Mensagem de saída muda, THE Portal SHALL exibir o novo Status_Entrega ao Operador responsável e aos demais Operadores autenticados que visualizam o Atendimento, em até 5 segundos, com o motivo da falha quando o status for falhou.
11. IF um evento do WhatsApp ou do Conector_WhatsApp informa um Status_Entrega anterior ao Status_Entrega atual da Mensagem na ordem pendente, enviada, entregue, lida, THEN THE Funil SHALL manter o Status_Entrega atual.
12. IF o texto informado pelo Operador responsável está vazio ou tem mais de 4.096 caracteres, contados após remover espaços no início e no fim, THEN THE Portal SHALL recusar o envio, sem registrar a Mensagem nem incluí-la na Fila_Saida, exibir um erro indicando o motivo da recusa e manter o texto digitado no campo de resposta.

### Requisito 5: Estados e transições do Atendimento

**User Story:** Como Operador, quero que o estado de cada Atendimento seja previsível, para saber em que etapa o Cliente está.

#### Critérios de Aceitação

1. THE Funil SHALL manter cada Atendimento, em todo momento, em exatamente um dos quatro estados Aguardando, Em atendimento, Aguardando cliente ou Encerrado.
2. WHEN o Operador responsável registra uma Mensagem de saída (conforme 4.1) em um Atendimento em estado Em atendimento ou Aguardando cliente, THE Funil SHALL alterar o estado para Aguardando cliente, ou mantê-lo se ele já for Aguardando cliente, independentemente do Status_Entrega da Mensagem.
3. WHEN o Conector_WhatsApp recebe uma Mensagem de Cliente nova (não descartada conforme 1.5 e 1.6; de texto, link, PDF ou outra mídia, conforme o Requisito 8 e P4) em um Atendimento em estado Aguardando cliente, THE Funil SHALL alterar o estado para Em atendimento, mantendo o Operador responsável atual.
4. IF uma mudança de estado não consta na tabela de transições do Atendimento, THEN THE Funil SHALL recusar a mudança, manter sem alteração o estado atual e a atribuição do Atendimento e, quando a mudança foi solicitada por um Operador, exibir a esse Operador uma mensagem de erro indicando que a transição não é permitida.
5. WHEN o estado de um Atendimento muda, THE Portal SHALL atualizar, sem ação do Operador, o estado exibido para todos os Operadores com sessão ativa (P3, P11) em até 5 segundos contados a partir do registro da mudança pelo Funil.

### Requisito 6: Transferência entre Operadores

**User Story:** Como Operador responsável, quero transferir um Atendimento para outro Operador ou devolvê-lo à Fila, para que o Cliente seja atendido por quem tem melhor condição de responder.

#### Critérios de Aceitação

1. WHILE o Atendimento está em estado Em atendimento ou Aguardando cliente, WHEN o Operador responsável transfere o Atendimento para outro Operador ativo (cadastrado e não desativado pelo Administrador, conectado ou não ao Portal; ver Requisito 10.5 e perfil Administrador, que cria e desativa logins), THE Funil SHALL substituir o Operador responsável pelo Operador destinatário e manter o estado atual do Atendimento (P2).
2. IF o Operador destinatário não é um Operador ativo ou é o próprio Operador responsável, THEN THE Funil SHALL recusar a transferência, manter o Operador responsável e o estado atuais, exibir ao Operador responsável uma mensagem de erro indicando o motivo da recusa e não gravar transferência no Registro_Auditoria.
3. WHILE o Atendimento está em estado Em atendimento ou Aguardando cliente, WHEN o Operador responsável devolve o Atendimento à Fila, THE Funil SHALL remover a atribuição, alterar o estado para Aguardando e incluir o Atendimento na Fila como nova entrada, com a data e a hora da devolução, de modo que ele ocupe a última posição da Fila (Requisito 2.1).
4. IF um Operador que não é o Operador responsável pelo Atendimento tenta transferi-lo ou devolvê-lo à Fila, ou IF o Atendimento não está em estado Em atendimento ou Aguardando cliente, THEN THE Funil SHALL recusar a ação, manter a atribuição e o estado atuais e exibir ao Operador que fez a solicitação uma mensagem de erro indicando o motivo da recusa.

### Requisito 7: Encerramento e reabertura

**User Story:** Como Operador, quero encerrar um Atendimento concluído e reabri-lo se o Cliente voltar logo, para manter o histórico correto da conversa.

#### Critérios de Aceitação

1. WHEN o Operador responsável encerra um Atendimento em estado Em atendimento ou Aguardando cliente, THE Funil SHALL alterar o estado do Atendimento para Encerrado e registrar o encerramento no Registro_Auditoria (R11.1).
2. WHEN um Operador encerra um Atendimento em estado Aguardando, THE Funil SHALL alterar o estado para Encerrado, remover o Atendimento da Fila e registrar no Registro_Auditoria o identificador do Operador que encerrou (P6, R11.1).
3. WHILE um Atendimento está em estado Encerrado, THE Funil SHALL recusar qualquer nova Mensagem de saída desse Atendimento, incluindo o reenvio de Mensagem com Status_Entrega falhou (R4.8, R13.6), e exibir ao Operador um aviso de erro indicando que o Atendimento está encerrado, sem registrar a Mensagem nem incluí-la na Fila_Saida.
4. WHEN um Operador solicita a reabertura de um Atendimento em estado Encerrado, IF o encerramento foi registrado há no máximo 24 horas (86 400 segundos) no momento da solicitação e o Cliente não tem outro Atendimento aberto (qualquer estado diferente de Encerrado), THEN THE Funil SHALL, em uma única operação, alterar o estado para Aguardando, remover a atribuição do Operador responsável e incluir o Atendimento na Fila com a data e a hora da reabertura como horário de entrada, mantendo as Mensagens e o histórico anteriores, de modo que o Cliente nunca tenha dois Atendimentos abertos (P5, P1, R1.4, R2.1).
5. IF um Operador tenta reabrir um Atendimento em estado Encerrado cujo encerramento foi registrado há mais de 24 horas (86 400 segundos), THEN THE Funil SHALL recusar a reabertura, manter o estado Encerrado e exibir ao Operador um aviso de erro indicando que a próxima Mensagem do Cliente criará um novo Atendimento (P1, R1.3).
6. IF um Operador tenta reabrir um Atendimento em estado Encerrado e o Cliente tem outro Atendimento aberto, THEN THE Funil SHALL recusar a reabertura, manter o estado Encerrado e exibir ao Operador um aviso de erro indicando que o Cliente já tem Atendimento aberto (R1.4).
7. WHEN um Atendimento é encerrado, THE Funil SHALL retirar da Fila_Saida as Mensagens de saída desse Atendimento que estejam com Status_Entrega pendente e alterar o Status_Entrega dessas Mensagens para falhou, registrando como motivo que o Atendimento foi encerrado antes do envio (R4.7, R13.6).

### Requisito 8: Mídia na versão 1

**User Story:** Como Operador, quero ver os PDFs e links enviados pelo Cliente e saber quando ele enviou outro tipo de mídia, para responder sem depender de pedir o arquivo novamente.

#### Critérios de Aceitação

1. THE Funil SHALL registrar Mensagens de texto de Clientes e Operadores; a Mensagem de texto contendo uma URL é um link, registrado como Mensagem de texto (P4, P26).
2. WHEN o Conector_WhatsApp recebe um documento PDF de um Cliente, THE Funil SHALL armazenar o arquivo com a Mensagem, vinculá-lo ao Atendimento conforme o Requisito 1, aplicar a transição do Requisito 5.3 e registrar o nome do arquivo e o tamanho apenas como metadados da Mensagem (P4, P26).
3. WHEN uma Mensagem de PDF é registrada, THE Portal SHALL exibir o arquivo para download ao Operador autenticado que acessa o Atendimento, em até 1 segundo após o registro, e SHALL exibir o link como clicável quando a Mensagem contém uma URL (P26).
4. IF o Conector_WhatsApp recebe um PDF que excede o tamanho máximo configurado (P27), OU recebe um documento que não é PDF, THEN THE Funil SHALL registrar a Mensagem apenas pelo tipo, e THE Portal SHALL exibir, em até 1 segundo após o registro, a indicação "conteúdo de mídia não disponível nesta versão" junto ao tipo recebido, a todo Operador autenticado que acessa o Atendimento (P3, P27).
5. WHEN o Conector_WhatsApp recebe imagem, áudio (inclusive mensagem de voz), vídeo ou figurinha de um Cliente, THE Funil SHALL registrar a Mensagem só com o tipo, a data e a hora de recebimento em UTC e o identificador da Mensagem, sem conteúdo, sem legenda e sem nome do arquivo, e THE Portal SHALL exibir, em até 1 segundo após o registro, a indicação "conteúdo de mídia não disponível nesta versão" junto ao tipo recebido, a todo Operador autenticado que acessa o Atendimento (P3, P4).
6. THE Portal SHALL oferecer para a resposta do Operador somente um campo de entrada de texto, sem controle para anexar arquivos, PDFs ou outras mídias, figurinhas ou áudios (sem alteração em relação ao texto atual); links digitados como texto são permitidos (P4, P26).
7. THE Funil SHALL armazenar os PDFs e os metadados somente enquanto as Mensagens do Atendimento forem mantidas, e SHALL excluí-los junto com as Mensagens do Atendimento, nos mesmos prazos dos Requisitos 14.4 e 14.5 (P10, P26).

> **Requisito 9:** não existe na versão 1. Resposta automática e horário de expediente estão fora do escopo (ver seção Fora do escopo). A numeração dos demais requisitos foi mantida.

### Requisito 10: Controle de acesso

**User Story:** Como Administrador, quero que somente Operadores autenticados vejam os Atendimentos, para proteger os dados dos Clientes.

#### Critérios de Aceitação

1. WHEN uma requisição pede a Fila, um Atendimento, uma Mensagem ou o Registro_Auditoria, THE Portal SHALL exigir uma sessão autenticada de Operador antes de exibir qualquer desses dados (Portal hospedado no servidor do usuário).
2. IF uma requisição chega ao Portal sem sessão autenticada válida, THEN THE Portal SHALL recusar a requisição com status 401, exibir indicação de que é necessário autenticar-se, não retornar nenhum dado de Atendimento, Mensagem, Fila ou Registro_Auditoria e não alterar nenhum Atendimento (sessão válida: iniciada por autenticação bem-sucedida de um Operador ativo e ainda não encerrada pelos critérios 3 ou 5).
3. WHEN uma sessão de Operador completa 30 minutos sem nenhuma requisição ao Portal feita com ela, THE Portal SHALL encerrar essa sessão, e as requisições seguintes com ela são tratadas conforme o critério 2. Cada requisição feita com a sessão reinicia a contagem de 30 minutos (P11).
4. THE Funil SHALL enviar aos Clientes somente Mensagens de atendimento, que são o texto escrito pelo Operador responsável e o Aviso_Privacidade (Requisito 14.1). Nenhuma Mensagem enviada ao Cliente contém link, credencial ou acesso ao Portal, salvo o canal para exercer direitos do Titular, cuja forma é definida em Q6.
5. WHEN o Administrador desativa um Operador, THE Portal SHALL encerrar todas as sessões ativas desse Operador em até 1 minuto após a desativação e recusar novas sessões desse Operador enquanto ele estiver desativado (perfil Administrador, que cria e desativa logins).
6. WHEN um Operador é desativado, THE Funil SHALL, no mesmo prazo de 1 minuto do critério 5, devolver à Fila cada Atendimento não encerrado cujo Operador responsável é esse Operador. Cada Atendimento devolvido passa para o estado Aguardando, perde a atribuição e entra na Fila com a data e a hora da devolução. Essa transição é automática, exceção ao disparo pelo Operador responsável previsto na tabela do Requisito 5, e a devolução é registrada no Registro_Auditoria com o Funil como origem (Requisito 11.3).
7. THE Portal SHALL exibir a todo Operador autenticado todos os Atendimentos não encerrados da equipe, nos estados Aguardando, Em atendimento e Aguardando cliente, inclusive os atribuídos a outros Operadores (P3).

### Requisito 11: Auditoria

**User Story:** Como Administrador, quero saber quem assumiu, respondeu, transferiu, encerrou ou reabriu cada Atendimento e quando, para investigar falhas e cobrar responsabilidades.

#### Critérios de Aceitação

1. WHEN um Operador assume, transfere, devolve à Fila, encerra ou reabre um Atendimento, THE Funil SHALL gravar no Registro_Auditoria um registro contendo o identificador interno do Operador, o nome da ação realizada (assumir, transferir, devolver à Fila, encerrar ou reabrir), o identificador interno do Atendimento e a data e hora da ação em UTC, com diferença máxima de 1 segundo em relação ao instante em que a ação foi concluída.
2. WHEN um Operador registra uma Mensagem de saída em um Atendimento, THE Funil SHALL gravar no Registro_Auditoria um registro contendo o identificador interno do Operador, o identificador interno do Atendimento, o identificador interno da Mensagem, o nome da ação (registrar Mensagem de saída) e a data e hora em UTC, com diferença máxima de 1 segundo em relação ao instante do registro.
3. WHEN o Funil altera o estado de um Atendimento por evento do WhatsApp ou por regra automática, THE Funil SHALL gravar no Registro_Auditoria um registro com o Funil como origem da ação, sem identificador de Operador, contendo o identificador interno do Atendimento, a nova situação do Atendimento (Aguardando, Em atendimento, Aguardando cliente ou Encerrado) e a data e hora em UTC, com diferença máxima de 1 segundo em relação ao instante da alteração.
4. THE Funil SHALL gravar no Registro_Auditoria apenas identificadores internos, nomes de ações e datas e horas em UTC, e SHALL NOT gravar conteúdo de Mensagem, Numero_WhatsApp nem Dados_Pessoais do Cliente.
5. THE Portal SHALL oferecer o Registro_Auditoria somente para leitura, sem controles para criar, editar ou excluir registros, para todos os perfis de usuário, incluindo Administrador.
6. WHEN um Operador consulta um Atendimento, THE Portal SHALL exibir todos os registros do Registro_Auditoria desse Atendimento, ordenados da data e hora mais recente para a mais antiga, mostrando para cada registro o identificador do Operador ou a origem Funil, o nome da ação e a data e hora em UTC; IF o Atendimento não tiver registros, THEN THE Portal SHALL exibir indicação de que não há ações registradas.
7. IF a gravação no Registro_Auditoria de uma ação descrita nos critérios 1 ou 2 não for concluída, THEN THE Funil SHALL não aplicar a ação nem registrar a Mensagem de saída, E SHALL manter o estado do Atendimento sem alteração, E SHALL exibir ao Operador mensagem de erro indicando falha no registro de auditoria.

### Requisito 12: Saúde da conexão com o WhatsApp

**User Story:** Como Operador, quero saber quando o WhatsApp está desconectado, para não achar que a resposta foi entregue quando não foi.

#### Critérios de Aceitação

1. WHEN a Sessao_WhatsApp muda de estado, THE Portal SHALL exibir o novo estado (conectada, desconectada ou reconectando) a todos os Operadores autenticados em até 10 segundos (Requisito 16.4).
2. WHEN um Operador se autentica no Portal, THE Portal SHALL exibir o estado atual da Sessao_WhatsApp em até 10 segundos após a autenticação.
3. WHEN a Sessao_WhatsApp muda para desconectada, THE Portal SHALL exibir a todos os Operadores autenticados, em até 10 segundos, um alerta visível de desconexão do WhatsApp, e mantê-lo até a Sessao_WhatsApp mudar para conectada.
4. WHILE a Sessao_WhatsApp está desconectada ou reconectando, THE Funil SHALL manter as Mensagens de saída que aguardam envio na Fila_Saida com Status_Entrega pendente, sem alterá-lo para falhou e sem registrar tentativas de envio (P9).
5. WHILE a Sessao_WhatsApp está desconectada ou reconectando, THE Portal SHALL exibir Status_Entrega pendente nas Mensagens de saída que aguardam envio na Fila_Saida, sem exibir enviada, entregue, lida ou falhou para essas Mensagens.
6. WHEN a Sessao_WhatsApp é restabelecida, isto é, muda para conectada a partir de desconectada ou reconectando, THE Funil SHALL enviar as Mensagens da Fila_Saida na ordem em que foram registradas, respeitando o intervalo mínimo de 3 segundos entre envios (P7).
7. WHEN a Sessao_WhatsApp é restabelecida, THE Funil SHALL registrar, conforme o Requisito 1, as Mensagens de Clientes que o WhatsApp reenviar ao Conector_WhatsApp, descartando as que tenham identificador já registrado (Requisito 1.5), sem exigir a recuperação de Mensagens que o WhatsApp não reenviar (R-2).
8. IF a Sessao_WhatsApp permanece fora do estado conectada por mais de 300 segundos (5 minutos) contínuos, THEN THE Portal SHALL exibir a todos os Operadores autenticados, em até 10 segundos após esse limite, um alerta de falha persistente, e mantê-lo até a Sessao_WhatsApp ser restabelecida.

### Requisito 13: Limitação de envio e proteção contra bloqueio

**User Story:** Como Administrador, quero que o Funil limite o ritmo de envios e pause os envios em caso de bloqueio, para reduzir o risco de bloqueio do Numero_WhatsApp.

#### Critérios de Aceitação

1. THE Funil SHALL aguardar, entre o horário de início de cada tentativa de envio de Mensagem de saída e o horário de início da tentativa seguinte pelo mesmo Numero_WhatsApp, pelo menos o intervalo configurado conforme o Requisito 13.4, cujo valor mínimo é de 3 segundos (P7).
2. THE Funil SHALL NOT aplicar limite diário à quantidade de Mensagens de saída, sendo o volume controlado pela operação humana dos Operadores (P8).
3. Não utilizado. O limite diário foi retirado (P8).
4. THE Funil SHALL ler, ao iniciar, o valor do intervalo mínimo entre envios, em segundos, de um arquivo de configuração, sem exigir alteração de código, aceitando somente números inteiros de 3 a 3600 segundos para o intervalo.
5. THE Portal SHALL exibir aos Operadores autenticados a quantidade de Mensagens de saída enviadas no dia civil corrente, no fuso America/Sao_Paulo, contando as retentativas (Requisito 4.7) e os reenvios (Requisito 4.8), atualizando a quantidade em até 5 segundos após cada tentativa de envio.
6. THE Funil SHALL enviar ao Cliente somente Mensagens de saída registradas por Operador responsável em Atendimento em estado Em atendimento ou Aguardando cliente (Requisito 4.1), incluindo suas retentativas e reenvios (Requisitos 4.7 e 4.8), e o Aviso_Privacidade (Requisito 14.1).
7. IF o Conector_WhatsApp recebe um motivo de desconexão, informado pelo WhatsApp, que indica bloqueio ou restrição da conta do Numero_WhatsApp (R-1), THEN THE Funil SHALL pausar todos os envios de Mensagens de saída, sem iniciar nenhum envio a partir desse momento, e informar o alerta de bloqueio ao Portal para exibição a todos os Operadores autenticados em até 10 segundos.
8. Não utilizado. O alerta de limite diário foi retirado (P8).
9. IF o valor do intervalo mínimo entre envios está ausente, não é número inteiro ou está fora da faixa definida no Requisito 13.4, THEN THE Funil SHALL não enviar nenhuma Mensagem de saída, manter as Mensagens na Fila_Saida com Status_Entrega pendente e informar a configuração inválida a todos os Operadores autenticados, pelo Portal, em até 10 segundos.
10. WHILE os envios estão pausados por bloqueio ou restrição da conta (Requisito 13.7), THE Funil SHALL manter todas as Mensagens de saída na Fila_Saida com Status_Entrega pendente, sem enviar nenhuma delas e sem marcá-las como falhou, mesmo após a Sessao_WhatsApp ser restabelecida, até que um Administrador libere os envios pelo Portal, e então retomar o envio respeitando o Requisito 13.1.

### Requisito 14: Proteção de dados pessoais (LGPD)

**User Story:** Como Titular, quero saber como meus dados são tratados e poder pedir acesso ou eliminação deles, para exercer meus direitos previstos na LGPD.

#### Critérios de Aceitação

1. WHEN um Cliente sem Mensagens registradas no Funil envia a primeira Mensagem, THE Funil SHALL enviar ao Cliente, em até 60 segundos após o recebimento dessa Mensagem, o Aviso_Privacidade, uma única vez por Cliente. O conteúdo do Aviso_Privacidade, que inclui a finalidade do tratamento, o canal para exercer direitos do Titular e a identificação do responsável pelo tratamento, depende da definição pendente em Q6. Esta é a única mensagem automática da versão 1, mantida por decisão do usuário.
2. THE Funil SHALL permitir o acesso aos Dados_Pessoais somente a Operadores autenticados e somente para o atendimento ao Cliente, e SHALL registrar no Registro_Auditoria cada acesso com a identificação do Operador, a data e a hora do acesso e a identificação do Cliente acessado.
3. THE Funil SHALL transmitir Mensagens e Dados_Pessoais entre o Portal e o servidor somente por conexão criptografada HTTPS ou WSS.
4. WHEN 180 dias corridos se passam desde a transição de um Atendimento para o estado Encerrado (Periodo_Retencao), THE Funil SHALL excluir as Mensagens e os Dados_Pessoais desse Atendimento, incluindo os PDFs recebidos, que integram as Mensagens e os Dados_Pessoais, em até 24 horas após esse vencimento, de modo que o Portal não consiga mais exibi-los ou exportá-los (P10).
5. WHEN um Operador registra um pedido de eliminação de Dados_Pessoais feito pelo Titular, THE Funil SHALL excluir as Mensagens e os Dados_Pessoais do Titular, incluindo os PDFs recebidos, que integram as Mensagens e os Dados_Pessoais, em até 15 dias corridos contados do registro do pedido, de modo que o Portal não consiga mais exibi-los ou exportá-los, e SHALL manter no Registro_Auditoria somente identificadores que não identifiquem o Titular, de modo que uma busca pelo Numero_WhatsApp do Titular e, quando houver, pelo nome do Titular não retorne nenhum registro do Registro_Auditoria (P10).
6. WHEN um Operador registra um pedido de acesso feito pelo Titular, THE Portal SHALL gerar, em até 15 dias corridos contados do registro do pedido, a exportação dos Dados_Pessoais do Titular em formato de documento que possa ser aberto e lido sem software especializado, com cada dado identificado por rótulo descritivo, incluindo os PDFs recebidos do Titular, em forma legível.
7. IF o Status_Entrega do Aviso_Privacidade for falhou, THEN THE Funil SHALL reenviar o Aviso_Privacidade ao Cliente em até 3 tentativas, com intervalo de 5 minutos entre elas, e SHALL exibir no Portal mensagem de erro indicando que o Aviso_Privacidade não foi entregue ao Cliente, caso todas as tentativas falhem.
8. IF a exclusão exigida pelos critérios 4 ou 5 retornar falha ou não confirmar a remoção dos dados, THEN THE Funil SHALL manter os Dados_Pessoais e as Mensagens afetados sem alteração, repetir a exclusão a cada 1 hora por até 3 tentativas, exibir no Portal mensagem de erro indicando exclusão pendente e registrar a falha no Registro_Auditoria sem incluir Dados_Pessoais.
9. IF o Portal solicitar Mensagens ou Dados_Pessoais por conexão diferente de HTTPS ou WSS, THEN THE Funil SHALL recusar a transmissão, não retornar nenhuma Mensagem nem Dado_Pessoal e exibir mensagem de erro indicando conexão não segura.

### Requisito 15: Volume e desempenho

**User Story:** Como Administrador, quero que o Funil continue cumprindo os prazos de alerta com o volume previsto, para que nenhum Cliente fique sem resposta por sobrecarga.

#### Critérios de Aceitação

1. WHILE a carga estiver dentro da carga de referência, isto é, até 100 Atendimentos criados em um dia civil no fuso America/Sao_Paulo e até 5 Operadores com sessão autenticada ativa no Portal ao mesmo tempo (P12), WHEN um Atendimento entra na Fila, THE Portal SHALL exibir o alerta a todos os Operadores autenticados e conectados em até 5 segundos, independentemente da distribuição dos Atendimentos ao longo do dia (Requisito 3.1).
2. WHILE a carga estiver dentro da carga de referência do critério 1, WHEN o Conector_WhatsApp recebe uma Mensagem, THE Funil SHALL gravar a Mensagem no armazenamento persistente em até 2 segundos, contados do recebimento pelo Conector_WhatsApp até a conclusão da gravação, incluindo Mensagens de mídia registradas pelo tipo (Requisitos 8.4 e 8.5). Para Mensagens de PDF (Requisito 8.2), o prazo deste critério vale somente para a gravação dos metadados, sem contar a gravação dos bytes do arquivo. O limite de tamanho do PDF é P27, a confirmar.
3. IF o volume de Atendimentos ultrapassar a carga de referência do critério 1, isto é, mais de 100 Atendimentos criados em um dia civil ou mais de 5 Operadores com sessão autenticada ativa ao mesmo tempo (R-1), THEN THE Funil SHALL manter os Atendimentos na Fila na ordem de data e hora de entrada (Requisito 2.1) e não descartar nenhum Atendimento nem nenhuma Mensagem de Cliente.
4. WHILE a carga estiver dentro da carga de referência do critério 1, WHEN uma Mensagem de saída é registrada, THE Portal SHALL exibir a Mensagem no histórico do Atendimento em até 1 segundo (Requisito 4.2).
5. WHILE a carga estiver dentro da carga de referência do critério 1, WHEN a Sessao_WhatsApp muda para desconectada, THE Portal SHALL exibir o alerta de desconexão a todos os Operadores autenticados em até 10 segundos (Requisito 12.2).

## Questões em aberto

Cada item indica o status atual. Os itens sem status indicado estão em aberto e nenhum deles foi decidido neste documento. Quando a resposta divergir de uma premissa, o requisito correspondente deve ser revisado.

- **Q1. Tecnologia e hospedagem do Portal.** O Portal será um novo aplicativo web ou um módulo dentro do LibreChat (/home/otbox/CoisasSimples/LibreChat)? A decisão afeta a autenticação (Requisito 10), o armazenamento e o design. Não bloqueia os requisitos, mas bloqueia o design. **Status: resolvida. O Portal é uma aplicação web hospedada no servidor do usuário. A escolha de framework fica para o design.**
- **Q2. Operadores e papéis.** Quantos Operadores vão atender? Existe papel de Administrador separado, ou o dono acumula o papel? Define P3 e o Requisito 10.5. **Status: resolvida. Há um único Administrador, que cria, ativa, desativa e redefine logins dos Operadores. Operadores usam o funil. Não há outros papéis.**
- **Q3. Conflito com o wh-bot.** O modelo atual do wh-bot é administrado pelo dono, com tarefas e lembretes só para o número do dono, e consulta ao cardápio do RU para outros números. O funil exige atendimento a muitos números. As funções pessoais continuam ativas ao lado do funil, ou são substituídas por ele? **Status: resolvida: /ru independente (Requisito 16.2). O número é compartilhado (Requisito 16.4).**
- **Q4. Número dedicado ou compartilhado.** O Numero_WhatsApp será dedicado ao funil ou continuará sendo usado pelo wh-bot? Se for compartilhado, a Sessao_WhatsApp é uma só e o Requisito 12 precisa de revisão. **Status: resolvida: número compartilhado. Aviso de privacidade mantido por decisão do usuário (Requisito 14.1).**
- **Q5. Volume real.** O volume de referência de P12 (100 Atendimentos novos por dia) está correto? Quanto maior o volume, mais o risco de bloqueio (R-1) cresce. **Status: resolvida: sem limite diário de envios (P8), volume de Atendimentos mantido como referência (P12).**
- **Q6. Base legal e responsável pelo tratamento.** Qual base legal da LGPD (art. 7º) justifica o tratamento? Quem é o encarregado e qual é o canal para o Titular? Esses dados preenchem o Aviso_Privacidade (Requisito 14.1). **Status: adiada pelo usuário; bloqueante antes da entrada em produção.**
- **Q7. Mídia na versão 1.** Confirma-se o texto somente (P4)? Fotos de problemas costumam ser pedidas no atendimento. Se entrarem na versão 1, o Requisito 8 e a retenção de arquivos mudam. **Status: resolvida: cliente envia PDF e links; operador somente texto; ver P26 e Requisito 8.**
- **Q8. Resposta automática e expediente.** Esses recursos entram na versão 1 ou ficam para depois? Hoje estão desabilitados por padrão (P13). **Status: resolvida: nenhuma resposta automatizada na versão 1. O antigo Requisito 9 passou para Fora do escopo.**
- **Q9. Retenção do Registro_Auditoria.** Por quanto tempo o Registro_Auditoria deve ser mantido? Não há prazo definido. A regra de eliminação de Dados_Pessoais (Requisito 14) não cobre os registros de auditoria.
