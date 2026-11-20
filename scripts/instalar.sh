#!/usr/bin/env bash
# Instala a unidade de usuário do Ciclops Núcleo (design, seção 26.1).
# Uso: scripts/instalar.sh
#
# Prefixo temporário / modo de teste (smoke test da tarefa 8.5):
#   - XDG_CONFIG_HOME e XDG_DATA_HOME definem unidade e dados; XDG_RUNTIME_DIR
#     é o do smoke test/Núcleo (não é alterado por estes scripts);
#   - CICLOPS_PREFIX serve como base única quando as variáveis XDG não vêm definidas;
#   - CICLOPS_SEM_SYSTEMD=1 força o modo "dry run" (sem chamar systemctl).
# Quando qualquer um desses aponta para um prefixo temporário, os comandos
# systemctl --user são ignorados para não mexer no serviço real da máquina.
set -euo pipefail

servico="ciclops-core"

# Diretório onde este_script está, para localizar a unidade modelo.
script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
unidade_modelo="$script_dir/$servico.service"

if [[ ! -f "$unidade_modelo" ]]; then
  echo "Erro: unidade modelo não encontrada em '$unidade_modelo'." >&2
  exit 1
fi

# Diretórios base: variáveis XDG têm precedência; CICLOPS_PREFIX é a base
# alternativa; sem nada definido, usa os padrões do XDG.
prefixo="${CICLOPS_PREFIX:-}"
config_base="${XDG_CONFIG_HOME:-${prefixo:+$prefixo/config}}"
config_home="${config_base:-$HOME/.config}"
data_base="${XDG_DATA_HOME:-${prefixo:+$prefixo/data}}"
data_home="${data_base:-$HOME/.local/share}"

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

# 1. Diretórios de dados e configuração do Ciclops.
mkdir -p -- "$data_home/ciclops" "$config_home/ciclops"

# 2. Instala a unidade no diretório de serviços de usuário.
mkdir -p -- "$dir_destino"
cp -- "$unidade_modelo" "$unidade_destino"
echo "Unidade instalada em: $unidade_destino"

# 3. Recarrega o systemd de usuário e habilita/inicia o serviço.
if [[ "$modo_real" -eq 1 ]]; then
  systemctl --user daemon-reload
  systemctl --user enable --now "$servico"
  echo "Serviço $servico habilitado e iniciado."
else
  echo "Modo temporário: systemctl --user não foi chamado (smoke test 8.5)."
fi

# 4. Comando de teste do D-Bus (design, seção 8.3).
echo "Para testar o atalho/D-Bus, execute:"
echo "  busctl --user call org.ciclops.Core /org/ciclops/Core org.ciclops.Core AbrirEntradaComando"
