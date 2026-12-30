//! `cipher check <archivo.cipher>` y `cipher eval <archivo.cipher> <peticion.json>`.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let leer =
        |p: &str| std::fs::read_to_string(p).map_err(|e| format!("no se pudo leer {p}: {e}"));
    let r = match (args.get(1).map(String::as_str), args.get(2), args.get(3)) {
        (Some("check"), Some(f), None) => leer(f).and_then(|src| {
            let p = nexus_cipher_lang::compile(&src).map_err(|e| format!("{f}: {e}"))?;
            println!(
                "{f}: correcto · módulo {} v{} · {} política(s)",
                p.module,
                p.version,
                p.policies.len()
            );
            for pol in &p.policies {
                println!("  {:?} {}", pol.kind, pol.name);
            }
            Ok(())
        }),
        (Some("eval"), Some(f), Some(r)) => leer(f).and_then(|src| {
            let p = nexus_cipher_lang::compile(&src).map_err(|e| format!("{f}: {e}"))?;
            let req: serde_json::Value =
                serde_json::from_str(&leer(r)?).map_err(|e| format!("{r}: JSON inválido: {e}"))?;
            let d = nexus_cipher_lang::evaluate(&p, &req);
            println!("{}", serde_json::to_string_pretty(&d).unwrap_or_default());
            Ok(())
        }),
        _ => Err(
            "uso: cipher check <archivo.cipher> | cipher eval <archivo.cipher> <peticion.json>"
                .into(),
        ),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
