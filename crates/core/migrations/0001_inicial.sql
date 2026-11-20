-- Migração inicial: criação das 8 tabelas do esquema Ciclops e índices
-- Conforme especificação em design.md (seção 9.2)

-- 1. Configuração global por tipo de Evento (Requisito 6.6)
CREATE TABLE config_tipo_evento (
    tipo_evento TEXT PRIMARY KEY,
    severidade_padrao TEXT NOT NULL CHECK (severidade_padrao IN ('Informativo', 'Relevante', 'Critico')),
    debounce_segundos INTEGER NOT NULL DEFAULT 300 CHECK (debounce_segundos >= 0),
    regra_contagem TEXT NOT NULL DEFAULT 'incrementa_unico' CHECK (regra_contagem IN ('incrementa_unico')),
    permite_notificacao_visual INTEGER NOT NULL DEFAULT 1 CHECK (permite_notificacao_visual IN (0, 1)),
    permite_resposta_falada INTEGER NOT NULL DEFAULT 1 CHECK (permite_resposta_falada IN (0, 1)),
    atualizado_em TEXT NOT NULL
);

-- 2. Habilitação de integrações / coletores por tipo (Requisito 13.2)
CREATE TABLE integracoes_habilitadas (
    tipo_verificacao TEXT PRIMARY KEY,
    habilitado INTEGER NOT NULL DEFAULT 1 CHECK (habilitado IN (0, 1))
);

-- 3. Serviços Monitorados (Requisito 10)
CREATE TABLE servicos_monitorados (
    id INTEGER PRIMARY KEY,
    nome TEXT NOT NULL,
    tipo_verificacao TEXT NOT NULL,
    alvo_json TEXT NOT NULL,
    intervalo_segundos INTEGER NOT NULL CHECK (intervalo_segundos >= 1),
    timeout_segundos INTEGER NOT NULL DEFAULT 10 CHECK (timeout_segundos >= 1),
    debounce_segundos INTEGER CHECK (debounce_segundos IS NULL OR debounce_segundos >= 0),
    ativo INTEGER NOT NULL DEFAULT 1 CHECK (ativo IN (0, 1)),
    criado_em TEXT NOT NULL
);

-- 4. Estado_Ambiente (última leitura conhecida, mutável)
CREATE TABLE estado_servico (
    servico_id INTEGER PRIMARY KEY REFERENCES servicos_monitorados(id),
    estado TEXT NOT NULL CHECK (estado IN ('verificando', 'operacional', 'com_problema', 'indisponivel', 'falha_verificar')),
    motivo TEXT,
    atualizado_em TEXT NOT NULL
);

-- 5. Registro_Eventos (append-only)
CREATE TABLE eventos (
    id INTEGER PRIMARY KEY,
    servico_id INTEGER REFERENCES servicos_monitorados(id),
    coletor_tipo TEXT,
    tipo_evento TEXT NOT NULL,
    severidade TEXT NOT NULL CHECK (severidade IN ('Informativo', 'Relevante', 'Critico')),
    dados_brutos_json TEXT NOT NULL,
    ocorrido_em TEXT NOT NULL,
    gerou_alerta INTEGER NOT NULL DEFAULT 0 CHECK (gerou_alerta IN (0, 1))
);

CREATE INDEX idx_eventos_busca ON eventos(servico_id, tipo_evento, severidade, ocorrido_em);
CREATE INDEX idx_eventos_servico_recente ON eventos(servico_id, ocorrido_em DESC);

-- 6. Alertas: um episódio por (servico_id, tipo_evento).
-- A vida do Alerta vai até resolvido_em; fim_janela_debounce limita SÓ a contagem
-- de ocorrências (design seção 5.2, Opção B).
CREATE TABLE alertas (
    id INTEGER PRIMARY KEY,
    evento_origem_id INTEGER NOT NULL REFERENCES eventos(id),
    servico_id INTEGER REFERENCES servicos_monitorados(id),
    tipo_evento TEXT NOT NULL,
    contagem INTEGER NOT NULL DEFAULT 1 CHECK (contagem >= 1),
    manifestado INTEGER NOT NULL CHECK (manifestado IN (0, 1)),
    notificacao_dbus_id INTEGER,
    aberto_em TEXT NOT NULL,
    fim_janela_debounce TEXT NOT NULL,
    resolvido_em TEXT
);

-- Opção B: no máximo UM Alerta aberto por (servico_id, tipo_evento).
CREATE UNIQUE INDEX ux_alerta_aberto ON alertas(servico_id, tipo_evento) WHERE resolvido_em IS NULL;

-- 7. Base de conhecimento pessoal / Notas (Requisito 11)
CREATE TABLE notas (
    id INTEGER PRIMARY KEY,
    texto TEXT NOT NULL CHECK (length(texto) <= 2000),
    evento_id INTEGER REFERENCES eventos(id),
    servico_id INTEGER REFERENCES servicos_monitorados(id),
    caminho_arquivo TEXT,
    criado_em TEXT NOT NULL,
    atualizado_em TEXT NOT NULL
);

-- 8. Configuração editável em runtime (Requisito 6.6, 7, 13)
CREATE TABLE configuracoes (
    chave TEXT PRIMARY KEY,
    valor_json TEXT NOT NULL
);
