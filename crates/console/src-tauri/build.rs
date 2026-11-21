//! Build script do Tauri v2: gera o contexto da aplicação a partir do
//! `tauri.conf.json` e embute os arquivos do frontend (`../dist`).

fn main() {
    tauri_build::build()
}
