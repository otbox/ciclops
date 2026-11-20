#!/usr/bin/env bash
# Desinstala a unidade de usuário do Ciclops Núcleo (design, seção 26.1).
# Uso: scripts/desinstalar.sh
#
# Os mesmos controles de prefixo/modo temporário de instalar.sh se aplicam:
# XDG_CONFIG_HOME, XDG_DATA_HOME, XDG_RUNTIME_DIR, CICLOPS_PREFIX e
# CICLOPS_SEM_SYSTEMD=1. Em modo temporário os comandos systemctl --user
# são ignorados e somente o arquivo da unidade é removido.
#
# ATENÇÃO: os dados do Usuário (banco SQLite e notas) NÃO são apagados.
set -euo pipefail

servico="ciclops-core"

# Diretórios base: variáveis XDG têm precedência; CICLOPS_PREFIX é a base
# alternativa; sem nada definido, usa os padrões do XDG.
prefixo="${CICLOPS_PREFIX:-}"
config_base="${XDG_CONFIG_HOME:-${prefixo:+$prefixo/config}}"
config_home="${config_base:-$HOME/.config}"

dir_destino="$config_home/systemd/user"
unidade_destino="$dir_destino/$servico.service"

# Modo real somente quando não há prefixo temporário nem solicitação explícita
# de "dry run".
modo_real=1
if [[ -n "$prefixo" ]]; then
  modo_real=0
fi
if [[ "${CICLOPS_SEM_SYSTEMD:-0}" == "1" ]]; then
  modo_real=0
fi
if [[ -n "${XDG_CONFIG_HOME:-}" && "${XDG_CONFIG_HOME:-}" != "$HOME/.config" ]]; then
  modo_real=0
fi

# 1. Para e desabilita o serviço. Falhas são esperadas quando o serviço já
#    estava parado/desabilitado, tornando a desinstalação idempotente.
if [[ "$modo_real" -eq 1 ]]; then
  if systemctl --user stop "$servico" 2>/dev/null; then
    echo "Serviço $servico parado."
  else
    echo "Serviço $servico não estava ativo (nada a parar)."
  fi

  if systemctl --user disable "$servico" 2>/dev/null; then
    echo "Serviço $servico desabilitado."
  else
    echo "Serviço $servico não estava habilitado (nada a desabilitar)."
  fi
else
  echo "Modo temporário: systemctl --user não foi chamado (smoke test 8.5)."
fi

# 2. Remove somente a unidade. Nunca apaga $XDG_DATA_HOME/ciclops (banco e
#    notas) nem $XDG_CONFIG_HOME/ciclops.
if [[ -f "$unidade_destino" ]]; then
  rm -- "$unidade_destino"
  echo "Unidade removida: $unidade_destino"
else
  echo "Unidade já não existia: $unidade_destino"
fi

echo "Dados do Usuário preservados (banco e notas não foram apagados)."
