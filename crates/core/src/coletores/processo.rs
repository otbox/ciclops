use super::Coletor;
use crate::modelo::{AlvoColeta, ErroColeta, EstadoColetado, Permissao};
use async_trait::async_trait;
use std::fs;
use std::path::Path;

pub struct ColetorProcesso;

impl Default for ColetorProcesso {
    fn default() -> Self {
        Self
    }
}

impl ColetorProcesso {
    pub fn new() -> Self {
        Self
    }

    fn verificar_pid(&self, pid: u32) -> EstadoColetado {
        let proc_path = format!("/proc/{}", pid);
        if !Path::new(&proc_path).exists() {
            return EstadoColetado::Indisponivel {
                motivo: format!("Processo com PID {} inexistente", pid),
            };
        }

        // Tenta ler /proc/<pid>/comm ou stat
        let comm_path = format!("{}/comm", proc_path);
        match fs::read_to_string(&comm_path) {
            Ok(comm) => EstadoColetado::Operacional {
                detalhe: Some(format!("PID {} ({}) ativo", pid, comm.trim())),
            },
            Err(e) => EstadoColetado::Indisponivel {
                motivo: format!("Não foi possível ler status do PID {}: {}", pid, e),
            },
        }
    }

    fn verificar_nome(&self, nome: &str) -> EstadoColetado {
        let proc_dir = match fs::read_dir("/proc") {
            Ok(d) => d,
            Err(e) => {
                return EstadoColetado::Indisponivel {
                    motivo: format!("Falha ao acessar /proc: {}", e),
                }
            }
        };

        let mut pids_encontrados = Vec::new();
        for entry in proc_dir.flatten() {
            let file_name = entry.file_name();
            let s = file_name.to_string_lossy();
            if let Ok(pid) = s.parse::<u32>() {
                let comm_path = entry.path().join("comm");
                if let Ok(comm) = fs::read_to_string(&comm_path) {
                    if comm.trim().eq_ignore_ascii_case(nome) {
                        pids_encontrados.push(pid);
                    }
                }
            }
        }

        if !pids_encontrados.is_empty() {
            EstadoColetado::Operacional {
                detalhe: Some(format!(
                    "Processo '{}' ativo (PIDs: {:?})",
                    nome, pids_encontrados
                )),
            }
        } else {
            EstadoColetado::Indisponivel {
                motivo: format!("Nenhum processo com nome '{}' encontrado", nome),
            }
        }
    }
}

#[async_trait]
impl Coletor for ColetorProcesso {
    fn tipo(&self) -> &'static str {
        "processo"
    }

    async fn verificar(&self, alvo: &AlvoColeta) -> Result<EstadoColetado, ErroColeta> {
        let nome_ou_pid = match alvo {
            AlvoColeta::Processo { nome_ou_pid } => nome_ou_pid,
            _ => return Err(ErroColeta::AlvoIncompativel),
        };

        if let Ok(pid) = nome_ou_pid.parse::<u32>() {
            Ok(self.verificar_pid(pid))
        } else {
            Ok(self.verificar_nome(nome_ou_pid))
        }
    }

    fn permissoes(&self) -> &[Permissao] {
        const PERMS: &[Permissao] = &[Permissao {
            descricao: "ler estado de processos em /proc",
        }];
        PERMS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_coletor_processo_pid_existente_e_inexistente() {
        let coletor = ColetorProcesso::new();

        // 1. PID do próprio processo atual (deve existir)
        let meu_pid = std::process::id();
        let alvo_existente = AlvoColeta::Processo {
            nome_ou_pid: meu_pid.to_string(),
        };
        let res_ok = coletor.verificar(&alvo_existente).await.unwrap();
        assert!(matches!(res_ok, EstadoColetado::Operacional { .. }));

        // 2. PID certamente inexistente (ex.: 99999999)
        let alvo_inexistente = AlvoColeta::Processo {
            nome_ou_pid: "99999999".to_string(),
        };
        let res_nok = coletor.verificar(&alvo_inexistente).await.unwrap();
        assert!(matches!(res_nok, EstadoColetado::Indisponivel { .. }));

        // 3. Alvo incompatível
        let alvo_invalido = AlvoColeta::PortaRede {
            host: "localhost".into(),
            porta: 80,
        };
        assert!(matches!(
            coletor.verificar(&alvo_invalido).await,
            Err(ErroColeta::AlvoIncompativel)
        ));
    }
}
