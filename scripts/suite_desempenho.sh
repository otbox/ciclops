#!/usr/bin/env bash
# Suite de desempenho do Ciclops (tarefa 7.8).
#
# Roda TODOS os alvos de teste de desempenho do Núcleo, INCLUINDO os testes
# marcados com #[ignore] — como a medição de 10 minutos de RSS em repouso
# (Requisito 14.1 / P16, teto 25 MiB), que fica de fora da suíte padrão para não
# bloquear `cargo test --workspace`. Nenhuma janela/teto é alterado por este script.
#
# Uso (a partir da raiz da workspace, ou de qualquer diretório):
#   scripts/suite_desempenho.sh
#
# A janela NÃO é encurtada por padrão: cada teste usa seus valores de design
# (RSS em repouso: janela 600 s, intervalo 30 s). Para um smoke-test rápido,
# defina as variáveis ANTES de chamar o script — elas são repassadas INTACTAS,
# sem valores padrão impostos por aqui:
#   CICLOPS_TESTE_RSS_SEGUNDOS=30 CICLOPS_TESTE_RSS_INTERVALO_SEGUNDOS=10 \
#     scripts/suite_desempenho.sh
#
# Os alvos são descobertos por glob de crates/core/tests/desempenho_*.rs, de modo
# que novos testes de desempenho passam a ser incluídos automaticamente. Cada
# alvo é executado com `--include-ignored --nocapture`: o comando reporta qual
# alvo está rodando e os testes imprimem os valores medidos (amostras/pico).
set -euo pipefail

# Raiz da workspace (pai de scripts/), para funcionar independente do cwd.
script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
raiz="$(cd -- "$script_dir/.." && pwd)"
cd -- "$raiz"

# Descobre os alvos pelo nome do arquivo (sem a extensão .rs). Com `nullglob`,
# um glob sem correspondências expande para nada em vez de ficar literal.
shopt -s nullglob
alvos=()
for arquivo in crates/core/tests/desempenho_*.rs; do
  alvos+=("$(basename -- "$arquivo" .rs)")
done
shopt -u nullglob

if (( ${#alvos[@]} == 0 )); then
  echo "Erro: nenhum alvo crates/core/tests/desempenho_*.rs encontrado." >&2
  exit 1
fi

# Repassa os overrides intactos (o script não define nem sobrescreve nenhum).
# Apenas os relata, para deixar explícito quando a janela foi encurtada de fora.
for var in CICLOPS_TESTE_RSS_SEGUNDOS CICLOPS_TESTE_RSS_INTERVALO_SEGUNDOS; do
  if [[ -n "${!var+x}" ]]; then
    echo "override ativo: $var=${!var}"
  fi
done

for alvo in "${alvos[@]}"; do
  echo "==> Alvo de desempenho: $alvo (incluindo testes ignorados; sem encurtar a janela por padrão)"
  cargo test -p ciclops-core --test "$alvo" -- --include-ignored --nocapture
done
