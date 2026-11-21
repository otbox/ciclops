#!/usr/bin/env bash
# Suíte de desempenho do Ciclops: UM único comando roda todas as medições, sem rede.
#
# Uso (de qualquer diretório):
#   scripts/suite_desempenho.sh
#
# Roda TODOS os alvos de teste de desempenho de ciclops-core, incluindo os marcados
# com #[ignore] (medições longas, como os 10 minutos de RSS em repouso). Os alvos são
# descobertos automaticamente em crates/core/tests/desempenho_*.rs, então novos alvos
# (desempenho_stt, desempenho_latencia_wakeword, ...) entram sem editar este script.
#
# A janela padrão NÃO é alterada: 600 s (10 min) e intervalo de 30 s. Para um smoke
# test curto, exporte as variáveis antes de chamar o script — elas são repassadas
# intactas ao cargo/teste:
#   CICLOPS_TESTE_RSS_SEGUNDOS=30 CICLOPS_TESTE_RSS_INTERVALO_SEGUNDOS=10 scripts/suite_desempenho.sh
#
# Nenhuma medição desta suíte usa rede: o RSS é lido diretamente de /proc. Cada teste
# imprime as amostras, o pico e o teto (--nocapture); os cabeçalhos abaixo identificam
# o alvo e a configuração efetiva usada.
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
raiz="$script_dir/.."
testes_dir="$raiz/crates/core/tests"

# nullglob: se não houver alvos, o array fica vazio em vez de conter o padrão literal.
shopt -s nullglob
arquivos=("$testes_dir"/desempenho_*.rs)
shopt -u nullglob

if (( ${#arquivos[@]} == 0 )); then
    echo "ERRO: nenhum alvo desempenho_*.rs em $testes_dir" >&2
    exit 1
fi

echo "=== Suíte de desempenho Ciclops (sem acesso de rede) ==="
echo "Janela RSS: ${CICLOPS_TESTE_RSS_SEGUNDOS:-600}s (padrão 600) | intervalo: ${CICLOPS_TESTE_RSS_INTERVALO_SEGUNDOS:-30}s (padrão 30)"
echo "Valores medidos (amostras, pico e teto) são impressos por cada teste abaixo."

alvos=()
for arquivo in "${arquivos[@]}"; do
    alvo="$(basename -- "$arquivo" .rs)"
    alvos+=("$alvo")

    echo
    echo "===== Alvo de desempenho: $alvo ====="
    echo "[1/2] testes padrão do alvo $alvo:"
    cargo test --manifest-path "$raiz/Cargo.toml" -p ciclops-core --test "$alvo" -- --nocapture

    echo "[2/2] testes ignorados do alvo $alvo (medições longas):"
    cargo test --manifest-path "$raiz/Cargo.toml" -p ciclops-core --test "$alvo" -- --ignored --nocapture
done

echo
echo "=== Suíte de desempenho concluída. Alvos executados: ${alvos[*]} ==="
