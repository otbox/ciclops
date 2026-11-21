# ciclops-rustpotter (cópia vendorizada de `rustpotter`)

Esta crate é uma cópia de `rustpotter` 3.0.2 (https://github.com/GiviMAD/rustpotter,
autor Miguel Álvarez Díez, licença Apache-2.0 — ver `LICENSE`) com o backend de
rede neural (`candle-core`/`candle-nn` e todo o módulo `src/wakewords/nn/`) removido.

A motivação é o conflito de versões de `half` entre `candle-core 0.2.2` (que exige
`half <= 2.4`) e a pilha `eframe`/`naga` do `ciclops-quickbar` (que exige `half ^2.5`).
O mecanismo de detecção usado pelo Ciclops é justamente o de **Wakeword References**:
MFCC + Dynamic Time Warping sobre 3–5 gravações de referência, descrito no design do
Ciclops (seção 4) como "não é rede neural". Esse caminho é 100% puro Rust e não
depende de `candle`; remover o caminho neural elimina o conflito e a dependência
de inferência morta, sem alterar a API de treinar → persistir → carregar → comparar.

## Alterações em relação ao upstream

- Nome do pacote alterado para `ciclops-rustpotter` (evita colisão com a crate do registry).
- Dependências `candle-core`, `candle-nn` removidas; módulo `wakewords/nn/` removido.
- Tipos exclusivos da rede neural (`WakewordModel`, `ModelType`, `ModelWeights`,
  `TensorData`, `WakewordModelTrain`, `WakewordModelTrainOptions`) removidos da API pública.
- `Rustpotter::add_wakeword_model` removido; `add_wakeword_from_buffer`/`add_wakeword_from_file`
  agora carregam apenas referências DTW (com compatibilidade com o formato v2).
- Constante `NN_NONE_LABEL` (órfã) removida.
- Serialização CBOR (`ciborium`) substituída por `bincode`: `ciborium-ll` puxava `half`
  (o mesmo `half` do conflito com `naga`/`eframe`), então mantê-la deixaria `half` no
  grafo mesmo sem `candle`. O formato do arquivo `.model` muda de CBOR para bincode.
- Testes unitários upstream que dependiam de WAVs de `tests/resources/` (não incluídos
  no pacote publicado no registry) removidos; a cobertura de treino/carregamento/comparação
  vive nos testes de integração do `ciclops-core`.
- Todo o resto (MFCC, DTW, filtros de áudio, configuração) permanece como código upstream,
  com o estilo original preservado.

O código vendorizado mantém o estilo e a autoria originais; as alterações acima são
as únicas diferenças funcionais.
