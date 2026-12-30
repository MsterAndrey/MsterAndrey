use nexus_sentinel::{Accion, Config, Estado, Sentinel, Severidad, Tipo, analizar};

/// Bytes pseudoaleatorios deterministas (parecen cifrados).
fn azar(n: usize, semilla: u64) -> Vec<u8> {
    let mut x = semilla.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

fn docx(n: usize, s: u64) -> Vec<u8> {
    let mut v = b"PK\x03\x04".to_vec();
    v.extend(azar(n, s));
    v
}

fn texto(n: usize) -> Vec<u8> {
    "Contrato de prestación de servicios entre las partes. "
        .repeat(n / 50 + 1)
        .into_bytes()
}

#[test]
fn reconoce_formatos_y_entropia() {
    assert_eq!(analizar("a.pdf", b"%PDF-1.7\n...").tipo, Tipo::Pdf);
    assert_eq!(analizar("a.docx", &docx(10, 1)).tipo, Tipo::Zip);
    assert_eq!(
        analizar("a.jpg", &[0xFF, 0xD8, 0xFF, 0xE0, 1, 2]).tipo,
        Tipo::Jpeg
    );
    let t = analizar("notas.txt", &texto(8000));
    assert_eq!(t.tipo, Tipo::Texto);
    assert!(t.entropia < 5.0, "{}", t.entropia);
    let c = analizar("Informe.PDF.Locked", &azar(64 * 1024, 7));
    assert_eq!(
        (c.tipo, c.extension.as_str()),
        (Tipo::Desconocido, "locked")
    );
    assert!(c.entropia > 7.9, "{}", c.entropia);
    assert!(analizar("LEEME_PARA_DESCIFRAR.txt", b"x").nota_de_rescate);
    assert_eq!(analizar(".gitignore", b"x").extension, "");
}

#[test]
fn rafaga_de_archivos_cifrados_congela_la_carpeta() {
    let mut s = Sentinel::new(Config::default(), Estado::default());
    let mut alertas = Vec::new();
    for i in 0..12 {
        alertas.extend(s.observar(
            1000 + i,
            "c1",
            &format!("doc{i}.pdf.locked"),
            &analizar(&format!("doc{i}.pdf.locked"), &azar(20_000, i)),
        ));
    }
    assert_eq!(alertas.len(), 2, "{alertas:?}"); // aviso medio a la mitad y alerta alta al llegar al umbral
    assert_eq!(alertas[0].severidad, Severidad::Media);
    let a = &alertas[1];
    assert_eq!(
        (a.regla.as_str(), a.severidad, a.accion),
        ("cifrado_masivo", Severidad::Alta, Accion::Congelada)
    );
    assert_eq!(a.evidencia.parecen_cifradas, 10);
    assert_eq!(a.evidencia.extensiones.get("locked"), Some(&10));
    assert!(s.congelada("c1").is_some());
    assert!(s.congelada("c2").is_none(), "otras carpetas no se tocan");
    // Las alertas no contienen nombres de archivo.
    let json = serde_json::to_string(s.estado()).unwrap();
    assert!(!json.contains("doc3"), "{json}");
}

#[test]
fn uso_normal_no_alerta() {
    let mut s = Sentinel::new(Config::default(), Estado::default());
    for i in 0..200 {
        let (n, c) = match i % 4 {
            0 => (format!("contrato{i}.docx"), docx(30_000, i)),
            1 => (
                format!("foto{i}.jpg"),
                [vec![0xFF, 0xD8, 0xFF], azar(30_000, i)].concat(),
            ),
            2 => (
                format!("acta{i}.pdf"),
                [b"%PDF-1.7".to_vec(), azar(30_000, i)].concat(),
            ),
            _ => (format!("nota{i}.txt"), texto(5000)),
        };
        assert!(s.observar(i, "c1", &n, &analizar(&n, &c)).is_empty(), "{n}");
    }
    // Archivos pequeños aleatorios: su entropía estimada no es fiable y no cuentan.
    for i in 0..50 {
        assert!(
            s.observar(500 + i, "c1", "k.bin", &analizar("k.bin", &azar(512, i)))
                .is_empty()
        );
    }
}

#[test]
fn cambio_de_formato_alerta_antes_que_el_umbral() {
    let mut s = Sentinel::new(Config::default(), Estado::default());
    for i in 0..5 {
        s.observar(
            10,
            "c1",
            &format!("c{i}.docx"),
            &analizar("x.docx", &docx(20_000, i)),
        );
    }
    let mut alertas = Vec::new();
    for i in 0..3 {
        alertas.extend(s.observar(
            100 + i,
            "c1",
            &format!("c{i}.docx"),
            &analizar("x.docx", &azar(20_000, 50 + i)),
        ));
    }
    let alta: Vec<_> = alertas
        .iter()
        .filter(|a| a.severidad == Severidad::Alta)
        .collect();
    assert_eq!(alta.len(), 1, "{alertas:?}");
    assert_eq!(
        (alta[0].regla.as_str(), alta[0].evidencia.cambios_de_formato),
        ("cambio_de_formato", 3)
    );
}

#[test]
fn la_ventana_olvida_lo_antiguo() {
    let mut s = Sentinel::new(Config::default(), Estado::default());
    // 9 versiones cifradas cada 10 minutos nunca llenan una ventana de 5.
    for i in 0..40 {
        for a in s.observar(i * 600, "c1", "x.bin", &analizar("x.bin", &azar(20_000, i))) {
            assert_ne!(a.severidad, Severidad::Alta);
        }
    }
    assert!(s.congelada("c1").is_none());
}

#[test]
fn simulacion_disyuntor_y_supresion() {
    let rafaga = |s: &mut Sentinel, c: &str, t: u64| {
        (0..10)
            .flat_map(|i| s.observar(t + i, c, "x.enc", &analizar("x.enc", &azar(20_000, t + i))))
            .filter(|a| a.severidad == Severidad::Alta)
            .collect::<Vec<_>>()
    };
    let mut s = Sentinel::new(
        Config {
            simulacion: true,
            ..Config::default()
        },
        Estado::default(),
    );
    assert_eq!(rafaga(&mut s, "c1", 0)[0].accion, Accion::Simulada);
    assert!(s.congelada("c1").is_none());

    let mut s = Sentinel::new(Config::default(), Estado::default());
    for (n, c) in ["a", "b", "c"].iter().enumerate() {
        assert_eq!(
            rafaga(&mut s, c, n as u64 * 100)[0].accion,
            Accion::Congelada
        );
    }
    // Cuarta carpeta en la misma hora: el disyuntor sólo propone.
    assert_eq!(rafaga(&mut s, "d", 400)[0].accion, Accion::Propuesta);
    assert!(s.congelada("d").is_none());
    // Pasada la hora, vuelve a actuar.
    assert_eq!(rafaga(&mut s, "e", 5000)[0].accion, Accion::Congelada);

    let mut s = Sentinel::new(Config::default(), Estado::default());
    assert!(
        s.suprimir(0, "c1", 100 * 3600, "copia cifrada legítima", "Laura")
            .is_err()
    );
    assert!(s.suprimir(0, "c1", 3600, "  ", "Laura").is_err());
    s.suprimir(0, "c1", 3600, "Importo copias GPG del cliente", "Laura")
        .unwrap();
    assert_eq!(rafaga(&mut s, "c1", 10)[0].accion, Accion::Suprimida);
    assert!(s.congelada("c1").is_none());
    // Al caducar, vuelve la protección.
    assert_eq!(rafaga(&mut s, "c1", 7200)[0].accion, Accion::Congelada);
}

#[test]
fn descongelar_registra_la_inversa_y_persiste() {
    let mut s = Sentinel::new(Config::default(), Estado::default());
    for i in 0..10 {
        s.observar(i, "c1", "x.enc", &analizar("x.enc", &azar(20_000, i)));
    }
    assert!(s.congelada("c1").is_some());
    let guardado = serde_json::to_string(s.estado()).unwrap();
    // Tras reiniciar la aplicación sigue congelada.
    let mut s = Sentinel::new(Config::default(), serde_json::from_str(&guardado).unwrap());
    assert!(s.congelada("c1").is_some());
    s.descongelar(100, "c1", "Laura").unwrap();
    assert!(s.descongelar(100, "c1", "Laura").is_err());
    assert!(s.estado().alertas.iter().all(|a| a.atendida));
    let acciones: Vec<_> = s
        .estado()
        .registro
        .iter()
        .map(|r| (r.accion.as_str(), r.quien.as_str()))
        .collect();
    assert_eq!(
        acciones,
        [
            ("congelar (alerta #2)", "SENTINEL"),
            ("descongelar", "Laura")
        ]
    );
}

proptest::proptest! {
    #[test]
    fn analizar_nunca_falla(nombre in "\\PC{0,60}", datos in proptest::collection::vec(proptest::num::u8::ANY, 0..3000)) {
        let m = analizar(&nombre, &datos);
        proptest::prop_assert!((0.0..=8.0).contains(&m.entropia));
        proptest::prop_assert!(m.extension.len() <= 12);
    }
}
