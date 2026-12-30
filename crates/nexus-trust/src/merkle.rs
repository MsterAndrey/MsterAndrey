//! Árbol de Merkle de RFC 9162 §2.1.
//!
//! `hoja = SHA-256(0x00 ‖ dato)` y `nodo = SHA-256(0x01 ‖ izquierda ‖ derecha)`: los prefijos impiden
//! confundir una hoja con un nodo interno (ataque de segunda preimagen).

use sha2::{Digest, Sha256};

use crate::{Error, Hash};

/// Hash de una hoja.
#[must_use]
pub fn leaf_hash(data: &[u8]) -> Hash {
    let mut h = Sha256::new();
    h.update([0x00]);
    h.update(data);
    h.finalize().into()
}

/// Hash de un nodo interno.
#[must_use]
pub fn node_hash(left: &Hash, right: &Hash) -> Hash {
    let mut h = Sha256::new();
    h.update([0x01]);
    h.update(left);
    h.update(right);
    h.finalize().into()
}

/// Mayor potencia de dos estrictamente menor que `n` (n ≥ 2).
fn split(n: usize) -> usize {
    let mut k = 1;
    while k << 1 < n {
        k <<= 1;
    }
    k
}

/// Raíz (MTH) de una secuencia de hashes de hoja.
#[must_use]
pub fn root(leaves: &[Hash]) -> Hash {
    match leaves.len() {
        0 => Sha256::digest([]).into(),
        1 => leaves[0],
        n => {
            let k = split(n);
            node_hash(&root(&leaves[..k]), &root(&leaves[k..]))
        }
    }
}

/// Prueba de inclusión de la hoja `index` en el árbol formado por `leaves`.
///
/// # Errors
/// [`Error::OutOfRange`] si `index` no existe.
pub fn inclusion_proof(index: usize, leaves: &[Hash]) -> Result<Vec<Hash>, Error> {
    if index >= leaves.len() {
        return Err(Error::OutOfRange);
    }
    fn path(m: usize, d: &[Hash], out: &mut Vec<Hash>) {
        if d.len() <= 1 {
            return;
        }
        let k = split(d.len());
        if m < k {
            path(m, &d[..k], out);
            out.push(root(&d[k..]));
        } else {
            path(m - k, &d[k..], out);
            out.push(root(&d[..k]));
        }
    }
    let mut out = Vec::new();
    path(index, leaves, &mut out);
    Ok(out)
}

/// Verifica una prueba de inclusión (RFC 9162 §2.1.3.2).
///
/// # Errors
/// [`Error::InvalidProof`] si no verifica.
pub fn verify_inclusion(
    leaf: &Hash,
    index: u64,
    size: u64,
    proof: &[Hash],
    root: &Hash,
) -> Result<(), Error> {
    if index >= size {
        return Err(Error::InvalidProof);
    }
    let (mut fnn, mut sn, mut r) = (index, size - 1, *leaf);
    for p in proof {
        if sn == 0 {
            return Err(Error::InvalidProof);
        }
        if fnn & 1 == 1 || fnn == sn {
            r = node_hash(p, &r);
            while fnn & 1 == 0 && fnn != 0 {
                fnn >>= 1;
                sn >>= 1;
            }
        } else {
            r = node_hash(&r, p);
        }
        fnn >>= 1;
        sn >>= 1;
    }
    if sn == 0 && &r == root {
        Ok(())
    } else {
        Err(Error::InvalidProof)
    }
}

/// Prueba de consistencia entre el árbol de tamaño `old` y el de `leaves.len()`.
///
/// # Errors
/// [`Error::OutOfRange`] si `old` es 0 o mayor que el tamaño actual.
pub fn consistency_proof(old: usize, leaves: &[Hash]) -> Result<Vec<Hash>, Error> {
    if old == 0 || old > leaves.len() {
        return Err(Error::OutOfRange);
    }
    fn sub(m: usize, d: &[Hash], b: bool, out: &mut Vec<Hash>) {
        let n = d.len();
        if m == n {
            if !b {
                out.push(root(d));
            }
            return;
        }
        let k = split(n);
        if m <= k {
            sub(m, &d[..k], b, out);
            out.push(root(&d[k..]));
        } else {
            sub(m - k, &d[k..], false, out);
            out.push(root(&d[..k]));
        }
    }
    let mut out = Vec::new();
    sub(old, leaves, true, &mut out);
    Ok(out)
}

/// Verifica una prueba de consistencia (RFC 9162 §2.1.4.2): el árbol nuevo extiende al antiguo.
///
/// # Errors
/// [`Error::InvalidProof`] si no verifica.
pub fn verify_consistency(
    old_size: u64,
    new_size: u64,
    proof: &[Hash],
    old_root: &Hash,
    new_root: &Hash,
) -> Result<(), Error> {
    if old_size == 0 || old_size > new_size {
        return Err(Error::InvalidProof);
    }
    if old_size == new_size {
        return if proof.is_empty() && old_root == new_root {
            Ok(())
        } else {
            Err(Error::InvalidProof)
        };
    }
    if proof.is_empty() {
        return Err(Error::InvalidProof);
    }
    let mut path: Vec<Hash> = Vec::with_capacity(proof.len() + 1);
    if old_size.is_power_of_two() {
        path.push(*old_root);
    }
    path.extend_from_slice(proof);

    let (mut fnn, mut sn) = (old_size - 1, new_size - 1);
    while fnn & 1 == 1 {
        fnn >>= 1;
        sn >>= 1;
    }
    let (mut fr, mut sr) = (path[0], path[0]);
    for c in &path[1..] {
        if sn == 0 {
            return Err(Error::InvalidProof);
        }
        if fnn & 1 == 1 || fnn == sn {
            fr = node_hash(c, &fr);
            sr = node_hash(c, &sr);
            while fnn & 1 == 0 && fnn != 0 {
                fnn >>= 1;
                sn >>= 1;
            }
        } else {
            sr = node_hash(&sr, c);
        }
        fnn >>= 1;
        sn >>= 1;
    }
    if &fr == old_root && &sr == new_root && sn == 0 {
        Ok(())
    } else {
        Err(Error::InvalidProof)
    }
}
