use nexus_trust::Error;
use nexus_trust::log::TransparencyLog;
use nexus_trust::merkle::{
    consistency_proof, inclusion_proof, leaf_hash, root, verify_consistency, verify_inclusion,
};
use nexus_trust::note::{Checkpoint, NoteSigner, open_checkpoint, verify_with_witnesses};
use nexus_trust::witness::Witness;

fn leaves(n: usize) -> Vec<[u8; 32]> {
    (0..n)
        .map(|i| leaf_hash(format!("evento {i}").as_bytes()))
        .collect()
}

/// Todas las pruebas de inclusión verifican, para todos los tamaños hasta 70 y todos los índices.
#[test]
fn inclusion_exhaustiva() {
    let all = leaves(70);
    for n in 1..=70usize {
        let r = root(&all[..n]);
        for i in 0..n {
            let p = inclusion_proof(i, &all[..n]).unwrap();
            assert_eq!(
                verify_inclusion(&all[i], i as u64, n as u64, &p, &r),
                Ok(()),
                "i={i} n={n}"
            );
            // Otra hoja, otro índice u otra raíz: no verifica.
            let otra = leaf_hash(b"falsa");
            assert!(verify_inclusion(&otra, i as u64, n as u64, &p, &r).is_err());
            if n > 1 {
                assert!(verify_inclusion(&all[i], ((i + 1) % n) as u64, n as u64, &p, &r).is_err());
            }
        }
    }
}

/// Todas las pruebas de consistencia verifican, para todos los pares de tamaños hasta 70.
#[test]
fn consistencia_exhaustiva() {
    let all = leaves(70);
    for n in 1..=70usize {
        let rn = root(&all[..n]);
        for m in 1..=n {
            let rm = root(&all[..m]);
            let p = consistency_proof(m, &all[..n]).unwrap();
            assert_eq!(
                verify_consistency(m as u64, n as u64, &p, &rm, &rn),
                Ok(()),
                "m={m} n={n}"
            );
        }
    }
}

/// Si se reescribe una entrada antigua, ninguna prueba de consistencia une el árbol viejo con el nuevo.
#[test]
fn reescribir_el_pasado_se_detecta() {
    let original = leaves(20);
    let mut reescrito = original.clone();
    reescrito[3] = leaf_hash(b"evento alterado");
    let viejo = root(&original[..10]);
    for n in 10..=20 {
        let p = consistency_proof(10, &reescrito[..n]).unwrap();
        assert!(
            verify_consistency(10, n as u64, &p, &viejo, &root(&reescrito[..n])).is_err(),
            "n={n}"
        );
    }
}

#[test]
fn checkpoint_firmado_y_persistencia() {
    let dir = std::env::temp_dir().join(format!("nexus-trust-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("log.txt");
    let _ = std::fs::remove_file(&path);
    let signer = NoteSigner::from_seed("nexuscube.com.co/trust", &[7u8; 32]).unwrap();
    {
        let mut log = TransparencyLog::open("nexuscube.com.co/trust/demo", &path).unwrap();
        for i in 0..5 {
            assert_eq!(log.append(format!("evento {i}").as_bytes()).unwrap(), i);
        }
    }
    let log = TransparencyLog::open("nexuscube.com.co/trust/demo", &path).unwrap();
    assert_eq!(log.size(), 5);
    let note = log.checkpoint(&signer).unwrap();
    let (cp, _) = open_checkpoint(&note, &signer.verifier()).unwrap();
    assert_eq!(
        cp,
        Checkpoint {
            origin: "nexuscube.com.co/trust/demo".into(),
            size: 5,
            root: log.root_at(5).unwrap()
        }
    );
    // Recibo: la entrada 2 está incluida en el checkpoint.
    let p = log.prove_inclusion(2, 5).unwrap();
    assert_eq!(
        verify_inclusion(&leaf_hash(b"evento 2"), 2, 5, &p, &cp.root),
        Ok(())
    );
    // Alterar el cuerpo invalida la firma.
    let falsa = note.replacen("\n5\n", "\n6\n", 1);
    assert_eq!(
        open_checkpoint(&falsa, &signer.verifier()).unwrap_err(),
        Error::BadSignature
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Escenario completo: el operador intenta reescribir y mostrar historias distintas; los testigos lo detectan.
#[test]
fn testigos_detectan_rollback_reescritura_y_vista_dividida() {
    let origin = "nexuscube.com.co/trust/bufete-demo";
    let log_key = NoteSigner::from_seed("nexuscube.com.co/trust", &[1u8; 32]).unwrap();
    let mut cliente = Witness::new(NoteSigner::from_seed("testigo.cliente", &[2u8; 32]).unwrap());
    let mut tercero = Witness::new(NoteSigner::from_seed("testigo.tercero", &[3u8; 32]).unwrap());
    cliente.watch(origin, log_key.verifier());
    tercero.watch(origin, log_key.verifier());

    let mut log = TransparencyLog::in_memory(origin);
    for i in 0..4 {
        log.append(format!("acceso {i}").as_bytes()).unwrap();
    }
    let n4 = log.checkpoint(&log_key).unwrap();
    let n4 = cliente.cosign(&n4, &[]).unwrap();
    let n4 = tercero.cosign(&n4, &[]).unwrap();
    let witnesses = [cliente.verifier(), tercero.verifier()];
    assert_eq!(
        verify_with_witnesses(&n4, &log_key.verifier(), &witnesses, 2)
            .unwrap()
            .size,
        4
    );

    // Crecimiento legítimo: con prueba de consistencia, los testigos co-firman.
    for i in 4..9 {
        log.append(format!("acceso {i}").as_bytes()).unwrap();
    }
    let p = log.prove_consistency(4, 9).unwrap();
    let n9 = cliente
        .cosign(&log.checkpoint(&log_key).unwrap(), &p)
        .unwrap();
    assert!(n9.contains("— testigo.cliente "));

    // Rollback: volver a presentar el checkpoint de 4 entradas.
    let mut corto = TransparencyLog::in_memory(origin);
    for i in 0..4 {
        corto.append(format!("acceso {i}").as_bytes()).unwrap();
    }
    assert_eq!(
        cliente
            .cosign(&corto.checkpoint(&log_key).unwrap(), &[])
            .unwrap_err(),
        Error::Rollback {
            visto: 9,
            recibido: 4
        }
    );

    // Reescritura: un registro de 9 entradas con la entrada 1 cambiada no puede probar consistencia con 4.
    let mut falso = TransparencyLog::in_memory(origin);
    for i in 0..9 {
        let e = if i == 1 {
            "acceso borrado".to_string()
        } else {
            format!("acceso {i}")
        };
        falso.append(e.as_bytes()).unwrap();
    }
    let pf = falso.prove_consistency(4, 9).unwrap();
    assert_eq!(
        tercero
            .cosign(&falso.checkpoint(&log_key).unwrap(), &pf)
            .unwrap_err(),
        Error::InvalidProof
    );

    // Vista dividida: mismo tamaño (9) que el cliente ya vio, pero raíz distinta.
    assert_eq!(
        cliente
            .cosign(&falso.checkpoint(&log_key).unwrap(), &[])
            .unwrap_err(),
        Error::SplitView
    );

    // Sin suficientes testigos, el checkpoint falso no se acepta.
    let solo_log = falso.checkpoint(&log_key).unwrap();
    assert!(matches!(
        verify_with_witnesses(&solo_log, &log_key.verifier(), &witnesses, 1),
        Err(Error::NotEnoughWitnesses {
            requeridos: 1,
            validos: 0
        })
    ));

    // Una firma de un registro desconocido no se co-firma.
    let impostor = NoteSigner::from_seed("nexuscube.com.co/trust", &[9u8; 32]).unwrap();
    assert_eq!(
        cliente
            .cosign(&log.checkpoint(&impostor).unwrap(), &[])
            .unwrap_err(),
        Error::BadSignature
    );
}

/// Los nombres de clave con `+`, espacios o vacíos se rechazan (reservados por el formato signed note).
#[test]
fn nombres_de_clave_invalidos() {
    for bad in ["", "con espacio", "con+mas", "linea\nnueva"] {
        assert!(NoteSigner::from_seed(bad, &[0u8; 32]).is_err(), "{bad:?}");
    }
}
