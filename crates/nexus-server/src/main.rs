use std::net::SocketAddr;
use std::path::PathBuf;

use nexus_server::api::{AppState, router};
use nexus_server::org::Org;
use nexus_server::store::Store;

const HELP: &str = "\
nexus-server — servidor de organización de NEXUS CUBE (prototipo).

USO:
  nexus-server init  --datos <carpeta> --organizacion <nombre> --origen <id> \\
                     --admin <nombre> --correo <correo> --equipo <nombre> --clave <P-256 SEC1 hex>
  nexus-server serve --datos <carpeta> [--escuchar 127.0.0.1:8443]

Debe publicarse detrás de TLS (proxy inverso). No exponga el puerto sin cifrar.
";

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let req = |n: &str| {
        arg(&args, n).unwrap_or_else(|| {
            eprintln!("Falta {n}\n\n{HELP}");
            std::process::exit(2)
        })
    };
    match args.first().map(String::as_str) {
        Some("init") => {
            if !nexus_server::auth::valid_public_key(&req("--clave")) {
                eprintln!("Error: --clave no es una clave pública P-256 válida (SEC1 en hex).");
                std::process::exit(2)
            }
            let org = Org::bootstrap(
                &req("--organizacion"),
                &req("--admin"),
                &req("--correo"),
                &req("--equipo"),
                &req("--clave"),
            );
            match Store::init(PathBuf::from(req("--datos")), &req("--origen"), org) {
                Ok(_) => println!(
                    "Organización creada. Clave de firma de checkpoints de DESARROLLO en trust-signing-key.dev."
                ),
                Err(e) => {
                    eprintln!("Error: {e:?}");
                    std::process::exit(1)
                }
            }
        }
        Some("serve") => {
            let store = Store::open(PathBuf::from(req("--datos"))).unwrap_or_else(|e| {
                eprintln!("Error al abrir: {e:?}");
                std::process::exit(1)
            });
            let addr: SocketAddr = arg(&args, "--escuchar")
                .unwrap_or_else(|| "127.0.0.1:8443".into())
                .parse()
                .expect("dirección inválida");
            let listener = tokio::net::TcpListener::bind(addr)
                .await
                .expect("no se pudo escuchar");
            println!("NEXUS Server escuchando en http://{addr} (publicar detrás de TLS)");
            axum::serve(listener, router(AppState::new(store)))
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await
                .expect("error del servidor");
        }
        _ => print!("{HELP}"),
    }
}
