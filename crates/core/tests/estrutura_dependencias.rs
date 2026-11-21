//! Verificação estrutural dos Requisitos 16.1/16.2 (design seções 1 e 3.2).
//!
//! O caminho de decisão `Coletores → Estado_Ambiente → Motor_Eventos → Política_Atenção`
//! nunca pode depender de rede nem de LLM. O critério correto, registrado na seção 3.2, é
//! **`cargo tree -p ciclops-core` nunca listar `nlu-client` nem nenhum SDK de provedor de
//! LLM** — e não "nunca listar `reqwest`", porque o Coletor HTTP usa legitimamente um
//! cliente HTTP **genérico**. Como `ipc-proto` é compilada dentro do Núcleo, qualquer
//! dependência que ela ganhar também aparece no grafo do Núcleo; por isso o grafo de
//! `ciclops-ipc-proto` é verificado junto com o de `ciclops-core`.
//!
//! A checagem roda **como teste** (e não como passo manual) para que uma tarefa futura não
//! possa introduzir a dependência proibida sem quebrar a suíte. Cada comando é executado com
//! `--offline` e `CARGO_NET_OFFLINE=true`: dentro de `cargo test`, uma chamada recursiva ao
//! cargo pode disputar o lock do cache de pacotes; o modo offline evita acesso à rede e
//! mantém a verificação determinística.
//!
//! A saída de `cargo tree` de cada pacote é resolvida **uma única vez** por execução do
//! teste (memoizada com `OnceLock`) e compartilhada entre os casos: cada resolução monta o
//! grafo inteiro do workspace, então repetir o mesmo comando por asserção só encarece a
//! checagem sem acrescentar garantia.

use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

/// Nomes **`exatos`** de pacotes proibidos no grafo do Núcleo.
///
/// São os nomes pedidos pela tarefa (`nlu-client`, `async-openai`, `ollama-rs`, `genai`,
/// `anthropic`, `openai`, `langchain`, `llm`) mais o nome real da crate do projeto
/// (`ciclops-nlu-client`) e algumas variantes de SDK com o mesmo propósito. Também estão
/// aqui `candle`/`candle-core`/`candle-nn`, `half` e `rand_distr`: o Núcleo usa apenas
/// DTW/MFCC (design seção 4) e o rustpotter é vendorizado sem o backend `candle`
/// (Task 6.2), então nenhum deles pode voltar ao grafo. A comparação é de igualdade exata
/// contra o **nome do pacote** extraído da saída do `cargo tree`, nunca uma substring de
/// uma linha qualquer — assim um pacote inocente cujo nome apenas contenha essas letras
/// (por exemplo `llvm`) não é acusado.
const PACOTES_PROIBIDOS_EXATOS: &[&str] = &[
    "nlu-client",
    "ciclops-nlu-client",
    "async-openai",
    "openai",
    "openai-api",
    "ollama-rs",
    "genai",
    "anthropic",
    "anthropic-sdk",
    "langchain",
    "langchain-rust",
    "llm",
    "llm-chain",
    "candle",
    "candle-core",
    "candle-nn",
    "half",
    "rand_distr",
];

/// Segmentos separados por hífen que identificam um cliente/SDK de provedor de LLM.
///
/// Complementa a lista exata para cobrir nomes ainda não previstos (por exemplo
/// `llm-chain-openai` ou `meu-provedor-anthropic-adapter`). O casamento é por **segmento
/// inteiro** do nome do pacote, não por substring: `llvm` tem segmento `llvm` (não `llm`),
/// `reqwest` não tem nenhum desses segmentos e segue permitido. Nenhum dos 467 pacotes do
/// `Cargo.lock` atual casa com estes segmentos, a não ser o próprio `ciclops-nlu-client`.
const SEGMENTOS_SUSPEITOS: &[&str] = &[
    "nlu", "llm", "openai", "ollama", "anthropic", "langchain", "genai", "gpt", "claude",
    "gemini",
];

/// Exceção documentada: cliente HTTP **genérico** do Coletor HTTP (seção 10). Não é um SDK
/// de provedor de LLM e por isso deve continuar aparecendo no grafo do Núcleo sem falhar.
const PACOTE_HTTP_GENERICO_PERMITIDO: &str = "reqwest";

/// Superfícies que consomem o Núcleo, nunca o contrário (seção 3.2).
const SUPERFICIES_CLIENTE: &[&str] = &["ciclops-quickbar", "ciclops-console"];

/// Encontra a raiz do workspace a partir do diretório do manifesto deste teste, que é
/// `crates/core` independentemente do CWD com que o cargo invoca o binário de teste.
fn raiz_workspace() -> PathBuf {
    let inicio = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for candidato in inicio.ancestors() {
        let manifesto = candidato.join("Cargo.toml");
        if let Ok(conteudo) = std::fs::read_to_string(&manifesto) {
            if conteudo.contains("[workspace]") {
                return candidato.to_path_buf();
            }
        }
    }
    panic!(
        "não foi possível localizar a raiz do workspace a partir de {}",
        inicio.display()
    );
}

/// Executa `cargo tree -p <pacote>` na raiz do workspace e devolve a saída padrão.
///
/// Falha com mensagem explícita (status, stdout e stderr) se o cargo não puder ser executado
/// ou se o comando terminar com erro — nunca com um `unwrap` opaco.
fn executar_cargo_tree(pacote: &str) -> String {
    let raiz = raiz_workspace();
    let resultado = Command::new("cargo")
        .arg("tree")
        .arg("-p")
        .arg(pacote)
        .arg("--prefix")
        .arg("none")
        .arg("--offline")
        .current_dir(&raiz)
        .env("CARGO_NET_OFFLINE", "true")
        .output();

    match resultado {
        Ok(saida) if saida.status.success() => {
            String::from_utf8(saida.stdout).unwrap_or_else(|erro| {
                panic!(
                    "`cargo tree -p {pacote}` produziu saída não UTF-8: {erro}"
                )
            })
        }
        Ok(saida) => panic!(
            "`cargo tree -p {pacote}` falhou (status {}) na raiz {}.\n\
             stdout:\n{}\nstderr:\n{}",
            saida.status,
            raiz.display(),
            String::from_utf8_lossy(&saida.stdout),
            String::from_utf8_lossy(&saida.stderr)
        ),
        Err(erro) => panic!(
            "não foi possível executar `cargo tree -p {pacote}` na raiz {}: {erro}",
            raiz.display()
        ),
    }
}

/// Árvores de dependências resolvidas **uma única vez** por execução do teste.
///
/// Os casos de teste rodam em paralelo e consultam a mesma resolução por pacote: o
/// `get_or_init` faz a primeira chamada executar o `cargo tree` e as demais esperarem o
/// resultado, em vez de cada asserção resolver o grafo do workspace de novo. Se a
/// resolução falhar, o `panic` de `executar_cargo_tree` se propaga com a mensagem
/// explícita e o cache permanece vazio — nenhum caso passa no vazio.
static ARVORE_CORE: OnceLock<String> = OnceLock::new();
static ARVORE_IPC_PROTO: OnceLock<String> = OnceLock::new();
static ARVORE_QUICKBAR: OnceLock<String> = OnceLock::new();

/// Devolve a saída de `cargo tree -p <pacote>`, executando o comando só na primeira
/// chamada da execução corrente do teste.
fn arvore_memoizada(cache: &'static OnceLock<String>, pacote: &str) -> &'static str {
    cache.get_or_init(|| executar_cargo_tree(pacote))
}

/// Extrai os nomes de pacotes da saída do `cargo tree --prefix none`.
///
/// Cada linha tem a forma `<nome> v<versão> ...`; o nome é o primeiro token. Linhas de
/// cabeçalho (como `[build-dependencies]`) são ignoradas por não começarem com um nome.
fn nomes_pacotes(saida: &str) -> Vec<&str> {
    saida
        .lines()
        .map(str::trim)
        .filter(|linha| !linha.is_empty())
        .filter_map(|linha| linha.split_whitespace().next())
        .filter(|nome| nome.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
        .collect()
}

/// Um pacote é proibido se o nome exato estiver na lista ou se algum segmento separado por
/// hífen for um identificador típico de cliente/SDK de LLM.
fn eh_proibido(nome: &str) -> bool {
    PACOTES_PROIBIDOS_EXATOS.contains(&nome)
        || nome
            .split('-')
            .any(|segmento| SEGMENTOS_SUSPEITOS.contains(&segmento.to_ascii_lowercase().as_str()))
}

/// Núcleo e `ipc-proto` (compilada dentro dele) não podem listar cliente de LLM nem SDK.
#[test]
fn grafo_do_core_nao_tem_cliente_nem_sdk_de_llm() {
    for (cache, pacote) in [
        (&ARVORE_CORE, "ciclops-core"),
        (&ARVORE_IPC_PROTO, "ciclops-ipc-proto"),
    ] {
        let saida = arvore_memoizada(cache, pacote);
        let nomes = nomes_pacotes(saida);
        assert!(
            !nomes.is_empty(),
            "`cargo tree -p {pacote}` não retornou pacotes; a verificação estrutural \
             não pode ser considerada válida"
        );

        let infratores: Vec<&str> = nomes
            .iter()
            .copied()
            .filter(|nome| eh_proibido(nome))
            .collect();
        assert!(
            infratores.is_empty(),
            "`cargo tree -p {pacote}` lista cliente de LLM/SDK proibido pela garantia \
             estrutural (design 3.2, Requisitos 16.1/16.2): {:?}. O caminho \
             Coletores → Estado_Ambiente → Motor_Eventos → Política_Atenção deve \
             permanecer livre de LLM e de rede",
            infratores
        );
    }
}

/// `reqwest` é a exceção permitida: cliente HTTP genérico do Coletor HTTP (seção 10), que
/// só fala com endereços cadastrados pelo Usuário, nunca com um provedor de LLM.
#[test]
fn reqwest_e_permitido_como_cliente_http_generico() {
    let nomes = nomes_pacotes(arvore_memoizada(&ARVORE_CORE, "ciclops-core"));
    assert!(
        nomes.contains(&PACOTE_HTTP_GENERICO_PERMITIDO),
        "`{PACOTE_HTTP_GENERICO_PERMITIDO}` deveria aparecer no grafo de `ciclops-core` \
         (Coletor HTTP, seção 10); se o Coletor HTTP deixou de usá-lo, revise esta \
         exceção documentada em vez de silenciá-la"
    );
    assert!(
        !eh_proibido(PACOTE_HTTP_GENERICO_PERMITIDO),
        "o cliente HTTP genérico `{PACOTE_HTTP_GENERICO_PERMITIDO}` não pode ser tratado \
         como SDK de LLM"
    );
}

/// Direção inversa: quem fala com o provedor de LLM é o processo cliente (seção 8.4).
#[test]
fn quickbar_importa_o_cliente_de_llm() {
    let nomes = nomes_pacotes(arvore_memoizada(&ARVORE_QUICKBAR, "ciclops-quickbar"));
    assert!(
        nomes.contains(&"ciclops-nlu-client"),
        "`ciclops-nlu-client` deve aparecer em `cargo tree -p ciclops-quickbar`: é o \
         cliente que interpreta a pergunta e formula a resposta fora do Núcleo (seção 8.4)"
    );
}

/// O Núcleo é servidor do protocolo; nunca depende das superfícies que o consomem.
#[test]
fn core_nao_depende_das_superficies_cliente() {
    let nomes = nomes_pacotes(arvore_memoizada(&ARVORE_CORE, "ciclops-core"));
    for superficie in SUPERFICIES_CLIENTE {
        assert!(
            !nomes.contains(&superficie),
            "`ciclops-core` não pode depender de `{superficie}` (design seção 3.2): a \
            superfície cliente nasce ao atalho/abertura e morre ao enviar/fechar, enquanto o \
            Núcleo é o único servidor do socket IPC"
        );
    }
}
