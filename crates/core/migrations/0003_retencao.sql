-- Sementeira da janela de retenção do Registro_Eventos: 90 dias por padrão, alterável em runtime
-- sem reiniciar o Núcleo (Requisito 18.1, design seção 26.2).

INSERT INTO configuracoes (chave, valor_json) VALUES ('retencao_eventos_dias', '90');
