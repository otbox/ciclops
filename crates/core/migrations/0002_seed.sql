-- Sementeira de dados iniciais: config_tipo_evento e integracoes_habilitadas
-- Atende Tarefa 1.6 e Requisitos 6.6, 13.2

-- Semeia os tipos de evento conhecidos com os valores padrão da especificação
INSERT INTO config_tipo_evento (tipo_evento, severidade_padrao, debounce_segundos, regra_contagem, permite_notificacao_visual, permite_resposta_falada, atualizado_em) VALUES
('queda_servico', 'Relevante', 300, 'incrementa_unico', 1, 1, '1970-01-01T00:00:00Z'),
('recuperacao_servico', 'Informativo', 300, 'incrementa_unico', 1, 1, '1970-01-01T00:00:00Z'),
('falha_coleta', 'Relevante', 300, 'incrementa_unico', 1, 1, '1970-01-01T00:00:00Z'),
('recuperacao_coleta', 'Informativo', 300, 'incrementa_unico', 1, 1, '1970-01-01T00:00:00Z'),
('voz_tempo_esgotado', 'Informativo', 300, 'incrementa_unico', 1, 1, '1970-01-01T00:00:00Z');

-- Semeia as integrações conhecidas, habilitadas por padrão (habilitado = 1)
INSERT INTO integracoes_habilitadas (tipo_verificacao, habilitado) VALUES
('processo', 1),
('systemd', 1),
('http', 1),
('porta_rede', 1),
('arquivo_log', 1);

-- Janela de retenção do Registro_Eventos: 90 dias por padrão, alterável em runtime
-- sem reiniciar o Núcleo (Requisito 18.1, design seção 26.2).
INSERT INTO configuracoes (chave, valor_json) VALUES ('retencao_eventos_dias', '90');
