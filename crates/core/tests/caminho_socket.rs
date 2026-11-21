//! Prova de que o Núcleo resolve o caminho do socket pela **regra canônica** de
//! `ciclops-ipc-proto` (design seção 8.1, Task 4.13).
//!
//! O arquivo tem **um único** teste de propósito: `XDG_RUNTIME_DIR` é manipulado
//! dentro dele, e cada arquivo de teste de integração é um processo próprio — assim
//! a mudança da variável de ambiente não corre para o lado de nenhum outro teste
//! (nem de outro binário de teste) da suíte.

use ciclops_core::ipc::servidor::{caminho_socket, caminho_socket_em};
use ciclops_ipc_proto::diretorio_runtime_de;
use std::path::PathBuf;

#[test]
fn o_nucleo_resolve_o_socket_pela_regra_canonica_e_no_fallback() {
    // 1. Caminho canônico: com `XDG_RUNTIME_DIR` definido, o socket vive em
    //    `<XDG_RUNTIME_DIR>/ciclops/core.sock` (design seção 8.1).
    let runtime = PathBuf::from("/run/user/1000");
    std::env::set_var("XDG_RUNTIME_DIR", &runtime);
    assert_eq!(caminho_socket(), PathBuf::from("/run/user/1000/ciclops/core.sock"));
    assert_eq!(caminho_socket_em(&runtime), caminho_socket());
    assert_eq!(
        diretorio_runtime_de(Some(std::ffi::OsStr::new("/run/user/1000"))),
        runtime
    );

    // 2. Fallback: sem `XDG_RUNTIME_DIR`, o socket vai para o diretório
    //    temporário — a mesma regra vale para o quickbar e para o Console.
    std::env::remove_var("XDG_RUNTIME_DIR");
    assert_eq!(
        caminho_socket(),
        std::env::temp_dir().join("ciclops").join("core.sock")
    );
    assert_eq!(diretorio_runtime_de(None), std::env::temp_dir());

    // 3. `XDG_RUNTIME_DIR` vazia é tratada como ausente (não como um caminho
    //    relativo dentro do diretório atual).
    std::env::set_var("XDG_RUNTIME_DIR", "");
    assert_eq!(
        caminho_socket(),
        std::env::temp_dir().join("ciclops").join("core.sock")
    );
}
