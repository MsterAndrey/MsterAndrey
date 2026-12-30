//! Vectores de referencia de terceros.
//! - Árbol de Merkle: transparency-dev/merkle, `testonly/constants.go` (Apache-2.0), los de RFC 6962.
//! - Signed note: golang.org/x/mod/sumdb/note, `note_test.go` (BSD-3-Clause).

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use nexus_trust::merkle::{leaf_hash, root};
use nexus_trust::note::{NoteSigner, NoteVerifier};

const LEAF_INPUTS: [&str; 8] = [
    "",
    "00",
    "10",
    "2021",
    "3031",
    "40414243",
    "5051525354555657",
    "606162636465666768696a6b6c6d6e6f",
];

const ROOTS: [&str; 9] = [
    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    "6e340b9cffb37a989ca544e6bb780a2c78901d3fb33738768511a30617afa01d",
    "fac54203e7cc696cf0dfcb42c92a1d9dbaf70ad9e621f4bd8d98662f00e3c125",
    "aeb6bcfe274b70a14fb067a5e5578264db0fa9b51af5e0ba159158f329e06e77",
    "d37ee418976dd95753c1c73862b9398fa2a2cf9b4ff0fdfe8b30cd95209614b7",
    "4e3bbb1f7b478dcfe71fb631631519a3bca12c9aefca1612bfce4c13a86264d4",
    "76e67dadbcdf1e10e1b74ddc608abd2f98dfb16fbce75277b5232a127f2087ef",
    "ddb89be403809e325750d3d263cd78929c2942b7942a34b77e122c9594a74c8c",
    "5dc9da79a70659a9ad559cb701ded9a2ab9d823aad2f4960cfe370eff4604328",
];

const LEAF_HASHES: [&str; 8] = [
    "6e340b9cffb37a989ca544e6bb780a2c78901d3fb33738768511a30617afa01d",
    "96a296d224f285c67bee93c30f8a309157f0daa35dc5b87e410b78630a09cfc7",
    "0298d122906dcfc10892cb53a73992fc5b9f493ea4c9badb27b791b4127a7fe7",
    "07506a85fd9dd2f120eb694f86011e5bb4662e5c415a62917033d4a9624487e7",
    "bc1a0643b12e4d2d7c77918f44e0f4f79a838b6cf9ec5b5c283e1f4d88599e6b",
    "4271a26be0d8a84f0bd54c8c302e7cb3a3b5d1fa6780a40bcce2873477dab658",
    "b08693ec2e721597130641e8211e7eedccb4c26413963eee6c1e2ed16ffb1a5f",
    "46f6ffadd3d06a09ff3c5860d2755c8b9819db7df44251788c7d8e3180de8eb1",
];

#[test]
fn hojas_y_raices_rfc6962() {
    let leaves: Vec<[u8; 32]> = LEAF_INPUTS
        .iter()
        .map(|h| leaf_hash(&hex::decode(h).unwrap()))
        .collect();
    for (i, l) in leaves.iter().enumerate() {
        assert_eq!(hex::encode(l), LEAF_HASHES[i], "hoja {i}");
    }
    for n in 0..=8 {
        assert_eq!(
            hex::encode(root(&leaves[..n])),
            ROOTS[n],
            "raíz de tamaño {n}"
        );
    }
}

/// La firma debe coincidir byte a byte con la de la implementación de referencia de Go.
#[test]
fn signed_note_compatible_con_go() {
    let skey = B64
        .decode("AYEKFALVFGyNhPJEMzD1QIDr+Y7hfZx09iUvxdXHKDFz")
        .unwrap();
    assert_eq!(skey[0], 0x01, "algoritmo Ed25519");
    let seed: [u8; 32] = skey[1..].try_into().unwrap();
    let signer = NoteSigner::from_seed("PeterNeumann", &seed).unwrap();
    let text = "If you think cryptography is the answer to your problem,\nthen you don't know what your problem is.\n";
    assert_eq!(
        signer.sign_line(text),
        "— PeterNeumann x08go/ZJkuBS9UG/SffcvIAQxVBtiFupLLr8pAcElZInNIuGUgYN1FFYC2pZSNXgKvqfqdngotpRZb6KE6RyyBwJnAM=\n"
    );

    // Verificación con la clave pública publicada (vkey "PeterNeumann+c74f20a3+ARpc…").
    let vkey = B64
        .decode("ARpc2QcUPDhMQegwxbzhKqiBfsVkmqq/LDE4izWy10TW")
        .unwrap();
    let public: [u8; 32] = vkey[1..].try_into().unwrap();
    let v = NoteVerifier::from_public("PeterNeumann", &public).unwrap();
    assert_eq!(v.public(), signer.verifier().public());
    let line = "— PeterNeumann x08go/ZJkuBS9UG/SffcvIAQxVBtiFupLLr8pAcElZInNIuGUgYN1FFYC2pZSNXgKvqfqdngotpRZb6KE6RyyBwJnAM=";
    assert!(v.verifies(text, &[line]));
    // Con otro nombre o texto alterado, no verifica.
    assert!(!v.verifies(text, &[&line.replace("PeterNeumann", "CarmenSandiego")]));
    assert!(!v.verifies(&text.replace("answer", "answers"), &[line]));
}
