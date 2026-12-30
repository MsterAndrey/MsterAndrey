use hpke::aead::AesGcm256;
use hpke::kdf::HkdfSha256;
use hpke::kem::X25519HkdfSha256;
use hpke::{Kem, OpModeR, OpModeS, Serializable};
use nexus_keyshare::{
    Context, DeviceKeyPair, Error, FolderKey, fingerprint, unwrap, valid_public_hex, wrap,
};
use serde_json::Value;

/// Generador que devuelve bytes fijos: reproduce el `ikmE` del vector oficial.
struct Fixed(Vec<u8>);
impl hpke::rand_core::TryRng for Fixed {
    type Error = core::convert::Infallible;
    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        unreachable!()
    }
    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        unreachable!()
    }
    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        dst.copy_from_slice(&self.0[..dst.len()]);
        Ok(())
    }
}
impl hpke::rand_core::TryCryptoRng for Fixed {}

fn h(v: &Value, k: &str) -> Vec<u8> {
    hex::decode(v[k].as_str().unwrap()).unwrap()
}

/// Vector oficial de RFC 9180 (CFRG) para la suite exacta que usamos: modo base, X25519, HKDF-SHA256, AES-256-GCM.
#[test]
fn coincide_con_el_vector_oficial_rfc9180() {
    let v: Value =
        serde_json::from_str(include_str!("rfc9180_x25519_sha256_aes256gcm.json")).unwrap();
    let (sk_r, pk_r) = X25519HkdfSha256::derive_keypair(&h(&v, "ikmR"));
    assert_eq!(pk_r.to_bytes().to_vec(), h(&v, "pkRm"));
    // hpke 0.15 serializa la privada X25519 ya "recortada" (clamping de RFC 7748): es la misma clave.
    let mut sk_ref = h(&v, "skRm");
    sk_ref[0] &= 248;
    sk_ref[31] &= 127;
    sk_ref[31] |= 64;
    assert_eq!(sk_r.to_bytes().to_vec(), sk_ref);
    let e0 = &v["encryptions"][0];
    let (enc, ct) = hpke::single_shot_seal_with_rng::<AesGcm256, HkdfSha256, X25519HkdfSha256>(
        &OpModeS::Base,
        &pk_r,
        &h(&v, "info"),
        &h(e0, "pt"),
        &h(e0, "aad"),
        &mut Fixed(h(&v, "ikmE")),
    )
    .unwrap();
    assert_eq!(enc.to_bytes().to_vec(), h(&v, "enc"));
    assert_eq!(ct, h(e0, "ct"));
    let pt = hpke::single_shot_open::<AesGcm256, HkdfSha256, X25519HkdfSha256>(
        &OpModeR::Base,
        &sk_r,
        &enc,
        &h(&v, "info"),
        &ct,
        &h(e0, "aad"),
    )
    .unwrap();
    assert_eq!(pt, h(e0, "pt"));
}

fn ctx<'a>(folder: &'a str, device: &'a str, epoch: u64) -> Context<'a> {
    Context {
        org: "bufete-demo",
        folder,
        device,
        epoch,
    }
}

#[test]
fn el_equipo_destinatario_recupera_la_misma_clave() {
    let andres = DeviceKeyPair::generate();
    let key = FolderKey::generate();
    let c = ctx("f-1", "d-4", 1);
    let w = wrap(&key, &andres.public_hex(), &c).unwrap();
    let got = unwrap(&w, &andres, &c, &key.commitment("f-1", 1)).unwrap();
    assert_eq!(got.as_bytes(), key.as_bytes());
    // La clave privada guardada reconstruye el mismo par.
    let again = DeviceKeyPair::from_private(&andres.private_bytes()).unwrap();
    assert_eq!(again.public(), andres.public());
    assert!(unwrap(&w, &again, &c, &key.commitment("f-1", 1)).is_ok());
}

#[test]
fn el_sobre_no_sirve_en_otro_contexto_ni_a_otro_equipo() {
    let andres = DeviceKeyPair::generate();
    let camila = DeviceKeyPair::generate();
    let key = FolderKey::generate();
    let c = ctx("f-1", "d-4", 1);
    let com = key.commitment("f-1", 1);
    let w = wrap(&key, &andres.public_hex(), &c).unwrap();
    assert_eq!(
        unwrap(&w, &camila, &c, &com).unwrap_err(),
        Error::Open,
        "otro equipo"
    );
    assert_eq!(
        unwrap(&w, &andres, &ctx("f-2", "d-4", 1), &com).unwrap_err(),
        Error::Open,
        "otra carpeta"
    );
    assert_eq!(
        unwrap(&w, &andres, &ctx("f-1", "d-9", 1), &com).unwrap_err(),
        Error::Open,
        "otro equipo en el contexto"
    );
    let mut w2 = w.clone();
    w2.epoca = 2;
    assert_eq!(
        unwrap(&w2, &andres, &ctx("f-1", "d-4", 2), &com).unwrap_err(),
        Error::Open,
        "otra época"
    );
    let mut w3 = w.clone();
    let mut ct =
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &w3.ct).unwrap();
    ct[0] ^= 1;
    w3.ct = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, ct);
    assert_eq!(
        unwrap(&w3, &andres, &c, &com).unwrap_err(),
        Error::Open,
        "alterado"
    );
    let mut w4 = w;
    w4.suite = 2;
    assert_eq!(
        unwrap(&w4, &andres, &c, &com).unwrap_err(),
        Error::UnsupportedSuite(2)
    );
}

#[test]
fn una_clave_distinta_de_la_comprometida_se_detecta() {
    // Un miembro malicioso entrega a Andrés una clave distinta de la que usa el resto.
    let andres = DeviceKeyPair::generate();
    let real = FolderKey::generate();
    let falsa = FolderKey::generate();
    let c = ctx("f-1", "d-4", 1);
    let w = wrap(&falsa, &andres.public_hex(), &c).unwrap();
    assert_eq!(
        unwrap(&w, &andres, &c, &real.commitment("f-1", 1)).unwrap_err(),
        Error::Commitment
    );
}

#[test]
fn utilidades_de_claves_publicas() {
    let k = DeviceKeyPair::generate();
    assert!(valid_public_hex(&k.public_hex()));
    assert!(!valid_public_hex("00"));
    assert!(!valid_public_hex("zz"));
    assert_eq!(fingerprint(&k.public()).split(' ').count(), 8);
    assert_ne!(
        FolderKey::generate().commitment("f-1", 1),
        FolderKey::generate().commitment("f-1", 1)
    );
    assert_eq!(format!("{:?}", FolderKey::generate()), "FolderKey(…)");
}
